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
        let mut buffer = vec![0; MAX_PACKET];
        while start.elapsed() < WAIT {
            let len = match self.socket.recv_from(&mut buffer) {
                Ok((len, _)) => len,
                Err(_) => continue,
            };
            if let Ok(Message::Found(proof)) = deserialize(&buffer[..len]) {
                if proof.receipt.event == *event && proof.verify(&self.stakes).is_some() {
                    return Some(proof);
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
