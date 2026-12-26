//! The `wallet` crate is how a person uses the network. It has their key and no copy of the
//! ledger, so it asks the machines, and believes nothing that it can't check.
//!
//! It hands a payment to every machine, since any of them may write next, and then asks one
//! after another for a `Proof`. It has to be told the machines and their stakes by somebody
//! it trusts.

use bincode::{deserialize, serialize};
use event::Event;
use hash::Hash;
use machine::Message;
use proof::Proof;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};
use transaction::Transaction;

/// More than the biggest UDP packet there can be.
const MAX_PACKET: usize = 64 * 1024;

/// How long to wait for one machine before asking the next.
const WAIT: Duration = Duration::from_millis(200);

pub struct Wallet {
    keypair: KeyPair,
    /// The id of the ledger, which goes into everything that is signed.
    seed: Hash,
    stakes: HashMap<PublicKey, i64>,
    machines: Vec<SocketAddr>,
    socket: UdpSocket,
    /// The slot of the newest history that anything was proven for. The wallet never goes back.
    newest: Cell<u64>,
}

impl Wallet {
    pub fn new(
        keypair: KeyPair,
        seed: Hash,
        stakes: HashMap<PublicKey, i64>,
        machines: &[SocketAddr],
    ) -> io::Result<Self> {
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_read_timeout(Some(WAIT))?;
        Ok(Wallet {
            keypair,
            seed,
            stakes,
            machines: machines.to_vec(),
            socket,
            newest: Cell::new(0),
        })
    }

    pub fn pubkey(&self) -> PublicKey {
        self.keypair.pubkey()
    }

    /// Sign a payment and hand it in. Nothing has happened until `prove` says so.
    pub fn pay(&self, to: PublicKey, tokens: i64) -> Event {
        let payment = Transaction::new(&self.keypair, to, tokens, self.seed);
        let event = Event::Transaction(payment);
        self.hand_in(&event);
        event
    }

    /// Give this to every machine. Doing it twice is harmless, because the accountant takes the
    /// same signature only once.
    pub fn hand_in(&self, event: &Event) {
        for machine in &self.machines {
            self.send(&Message::Event(event.clone()), machine);
        }
    }

    /// Ask one machine after another until there is proof that `event` was written down. It
    /// may have been lost, so hand it in again each time that all of them were asked.
    ///
    /// None doesn't mean that it won't happen. Somebody may still write it down later.
    pub fn prove(&self, event: &Event, patience: Duration) -> Option<Proof> {
        let start = Instant::now();
        for (asked, machine) in self.machines.iter().cycle().enumerate() {
            if start.elapsed() > patience {
                break;
            }
            if asked > 0 && asked % self.machines.len() == 0 {
                self.hand_in(event);
            }
            self.send(&Message::Find(event.seal()), machine);
            let proof = self.listen(event);
            if proof.is_some() {
                return proof;
            }
        }
        None
    }

    /// Wait a moment for a proof. It is checked, so it doesn't matter who it comes from.
    fn listen(&self, event: &Event) -> Option<Proof> {
        let start = Instant::now();
        while let Some((message, _)) = self.receive(start) {
            if let Message::Found(proof) = message {
                let slot = proof.verify(&self.stakes).map(|vote| vote.slot);
                if let Some(slot) = slot.filter(|_| proof.receipt.event == *event) {
                    self.newest.set(self.newest.get().max(slot));
                    return Some(proof);
                }
            }
        }
        None
    }

    /// What does this person have? The newest answer counts, and anything older than what this
    /// wallet has seen doesn't. So after `prove`, the payment is in the balance too.
    ///
    /// One machine can't lie about it, but it can give an answer that was true before. That is
    /// why everyone is asked. It takes one honest machine that is up to date to notice. None if
    /// nobody could prove anything in time.
    pub fn balance_of(&self, owner: &PublicKey, patience: Duration) -> Option<i64> {
        let start = Instant::now();
        while start.elapsed() <= patience {
            for machine in &self.machines {
                self.send(&Message::Balance(*owner), machine);
            }
            let (asked, mut answered) = (Instant::now(), HashSet::new());
            let mut best = None;
            while answered.len() < self.machines.len() {
                let (statement, from) = match self.receive(asked) {
                    Some((Message::Statement(statement), from)) => (statement, from),
                    Some(_) => continue,
                    None => break,
                };
                if let Some((tokens, vote)) = statement.verify(owner, &self.stakes) {
                    if vote.slot >= self.newest.get() {
                        self.newest.set(vote.slot);
                        best = Some(tokens);
                    }
                    if self.machines.contains(&from) {
                        answered.insert(from);
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
        None
    }

    /// The next message that makes sense, if it comes within `WAIT` after `start`.
    fn receive(&self, start: Instant) -> Option<(Message, SocketAddr)> {
        let mut buffer = vec![0; MAX_PACKET];
        while start.elapsed() < WAIT {
            if let Ok((len, from)) = self.socket.recv_from(&mut buffer) {
                if let Ok(message) = deserialize(&buffer[..len]) {
                    return Some((message, from));
                }
            }
        }
        None
    }

    fn send(&self, message: &Message, machine: &SocketAddr) {
        // It may be switched off. There are others to ask.
        if let Err(err) = self.socket.send_to(&serialize(message).unwrap(), machine) {
            debug!("could not send to {}: {}", machine, err);
        }
    }
}
