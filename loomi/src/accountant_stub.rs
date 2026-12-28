//! The `accountant` is a client of the `historian`. It uses the historian's
//! event log to record transactions. Its users can deposit funds and
//! transfer funds to other users.

use accountant_skel::{Request, Response};
use bincode::{deserialize, serialize, serialized_size};
use entry::Entry;
use hash::Hash;
use signature::{KeyPair, PublicKey, Signature};
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind, Read};
use std::net::{TcpStream, UdpSocket};
use std::time::Duration;
use streamer::PACKET_SIZE;
use transaction::Transaction;

/// How many payments to send before asking what happened to them. Sending more at once
/// fills the server's inbox faster than it is emptied, and the rest is dropped.
const WINDOW: usize = 64;

/// How many signatures fit in one question. Each takes 72 bytes, 64 of its own and 8 for its
/// length, and a packet holds 512.
const SIGS_PER_QUESTION: usize = 6;

/// Give up on a payment when the server said this many times that it doesn't have it.
const TRIES: usize = 16;

/// How long to wait for an answer before treating it as lost.
const ANSWER_TIMEOUT_MS: u64 = 300;

/// The wait doubles after each silence, up to this.
const MAX_TIMEOUT_MS: u64 = 2_400;

/// Give up on everything after this many silences in a row. That takes about 45 seconds.
const MAX_SILENCES: usize = 20;

/// Whoever is at that address can send anything.
fn no_answer<E: ToString>(why: E) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why.to_string())
}

pub struct AccountantStub {
    pub addr: String,
    pub socket: UdpSocket,
    pub stream: TcpStream,
}

impl AccountantStub {
    pub fn new(addr: &str, socket: UdpSocket, stream: TcpStream) -> Self {
        AccountantStub {
            addr: addr.to_string(),
            socket,
            stream,
        }
    }

    pub fn transfer_signed(&self, tr: Transaction) -> io::Result<usize> {
        let req = Request::Transaction(tr);
        let data = serialize(&req).unwrap();
        self.socket.send_to(&data, &self.addr)
    }

    /// Send many payments over a connection that may lose some. After each window of them, ask
    /// which were accepted and send the others again. A repeat is harmless, because the
    /// accountant takes each signature only once. Returns the signatures it gave up on. After a
    /// long silence those may still go through, if the server was only slow.
    ///
    /// Stopping to hear back before sending more is the sliding window idea from TCP, in its
    /// simplest form. Waiting longer after each silence is from TCP too. A busy server only
    /// gets further behind if everything is sent again before it could answer.
    pub fn transfer_all(&self, trs: &[Transaction]) -> io::Result<Vec<Signature>> {
        let timeout = self.socket.read_timeout()?;
        let result = self.send_windows(trs);
        self.socket.set_read_timeout(timeout)?;
        result
    }

    fn send_windows(&self, trs: &[Transaction]) -> io::Result<Vec<Signature>> {
        let mut gave_up = vec![];
        let mut silences = 0;
        for (i, window) in trs.chunks(WINDOW).enumerate() {
            let mut waiting: Vec<&Transaction> = window.iter().collect();
            let mut refusals: HashMap<Signature, usize> = HashMap::new();
            while !waiting.is_empty() {
                for tr in &waiting {
                    self.transfer_signed((*tr).clone())?;
                }
                let sigs: Vec<Signature> = waiting.iter().map(|tr| tr.sig).collect();
                let timeout = (ANSWER_TIMEOUT_MS << silences).min(MAX_TIMEOUT_MS);
                self.socket.set_read_timeout(Some(Duration::from_millis(timeout)))?;
                let (accepted, missing) = self.get_accepted(&sigs)?;

                if accepted.is_empty() && missing.is_empty() {
                    silences += 1;
                    if silences >= MAX_SILENCES {
                        // Nobody is there, so don't try the other windows either.
                        gave_up.extend(waiting.iter().map(|tr| tr.sig));
                        let rest = trs.chunks(WINDOW).skip(i + 1).flat_map(|window| window);
                        gave_up.extend(rest.map(|tr| tr.sig));
                        return Ok(gave_up);
                    }
                    continue;
                }
                silences = 0;
                for sig in missing {
                    *refusals.entry(sig).or_insert(0) += 1;
                }
                waiting.retain(|tr| !accepted.contains(&tr.sig));
                let is_refused = |tr: &&Transaction| refusals.get(&tr.sig) >= Some(&TRIES);
                gave_up.extend(waiting.iter().filter(|tr| is_refused(tr)).map(|tr| tr.sig));
                waiting.retain(|tr| !is_refused(tr));
            }
        }
        Ok(gave_up)
    }

    /// Ask which transactions were accepted. Returns those, and the ones that the server says it
    /// doesn't have. If a question or an answer got lost, its transactions are in neither.
    fn get_accepted(&self, sigs: &[Signature]) -> io::Result<(HashSet<Signature>, Vec<Signature>)> {
        let questions = sigs.chunks(SIGS_PER_QUESTION);
        let mut unanswered = questions.len();
        for sigs in questions {
            let req = Request::GetAccepted {
                sigs: sigs.to_vec(),
            };
            let data = serialize(&req).expect("serialize GetAccepted");
            debug_assert!(data.len() <= PACKET_SIZE, "the question would be cut off");
            self.socket.send_to(&data, &self.addr)?;
        }

        let (mut accepted, mut missing) = (HashSet::new(), vec![]);
        let mut buf = vec![0u8; 1024];
        while unanswered > 0 {
            let size = match self.socket.recv_from(&mut buf) {
                Ok((size, _)) => size,
                // Nothing came for a while, so the rest must be lost.
                Err(ref err)
                    if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::TimedOut =>
                {
                    break
                }
                Err(err) => return Err(err),
            };
            // An answer names its signatures, so a late one from before does no harm.
            if let Ok(Response::Accepted { sigs, missing: not_there }) = deserialize(&buf[..size]) {
                accepted.extend(sigs);
                missing.extend(not_there);
                unanswered -= 1;
            }
        }
        Ok((accepted, missing))
    }

    pub fn transfer(
        &self,
        n: i64,
        keypair: &KeyPair,
        to: PublicKey,
        last_id: &Hash,
    ) -> io::Result<Signature> {
        let tr = Transaction::new(keypair, to, n, *last_id);
        let sig = tr.sig;
        self.transfer_signed(tr).map(|_| sig)
    }

    pub fn get_balance(&self, pubkey: &PublicKey) -> io::Result<Option<i64>> {
        let req = Request::GetBalance { key: *pubkey };
        let data = serialize(&req).expect("serialize GetBalance");
        self.socket.send_to(&data, &self.addr)?;
        let mut buf = vec![0u8; 1024];
        self.socket.recv_from(&mut buf)?;
        let resp = deserialize(&buf).map_err(no_answer)?;
        if let Response::Balance { key, val } = resp {
            // The answer to another question says nothing about this one.
            return if key == *pubkey { Ok(val) } else { Err(no_answer("it is about somebody else")) };
        }
        Ok(None)
    }

    fn get_id(&self, is_last: bool) -> io::Result<Hash> {
        let req = Request::GetId { is_last };
        let data = serialize(&req).expect("serialize GetId");
        self.socket.send_to(&data, &self.addr)?;
        let mut buf = vec![0u8; 1024];
        self.socket.recv_from(&mut buf)?;
        let resp = deserialize(&buf).map_err(no_answer)?;
        if let Response::Id { id, .. } = resp {
            return Ok(id);
        }
        Ok(Default::default())
    }

    pub fn get_last_id(&self) -> io::Result<Hash> {
        self.get_id(true)
    }

    pub fn check_on_signature(
        &mut self,
        wait_sig: &Signature,
        last_id: &Hash,
    ) -> io::Result<(bool, Hash)> {
        let mut last_id = *last_id;
        let mut buf = vec![0u8; 65_535];
        let mut buf_offset = 0;
        let mut found = false;
        if let Ok(_bytes) = self.stream.read(&mut buf) {
            loop {
                match deserialize::<Entry>(buf.get(buf_offset..).unwrap_or(&[])) {
                    Ok(entry) => {
                        buf_offset += serialized_size(&entry).unwrap() as usize;
                        last_id = entry.id;
                        if !found {
                            for event in entry.events {
                                if let Some(sig) = event.get_signature() {
                                    if sig == *wait_sig {
                                        found = true;
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        }

        Ok((found, last_id))
    }

    pub fn wait_on_signature(&mut self, wait_sig: &Signature, last_id: &Hash) -> io::Result<Hash> {
        let mut found = false;
        let mut last_id = *last_id;
        while !found {
            let ret = self.check_on_signature(wait_sig, &last_id)?;
            found = ret.0;
            last_id = ret.1;

            // Clunky way to force a sync in the skel.
            self.get_last_id()?;
        }
        Ok(last_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accountant::Accountant;
    use accountant_skel::AccountantSkel;
    use mint::Mint;
    use signature::{KeyPair, KeyPairUtil};
    use std::io::sink;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::sleep;
    use std::time::Duration;

    // TODO: Figure out why this test sometimes hangs on TravisCI.
    #[test]
    fn test_accountant_stub() {
        let addr = "127.0.0.1:9000";
        let send_addr = "127.0.0.1:9001";
        let alice = Mint::new(10_000);
        let acc = Accountant::new(&alice, Some(30));
        let bob_pubkey = KeyPair::new().pubkey();
        let exit = Arc::new(AtomicBool::new(false));
        let acc = Arc::new(Mutex::new(AccountantSkel::new(acc, sink())));
        let _threads = AccountantSkel::serve(acc, addr, exit.clone()).unwrap();
        sleep(Duration::from_millis(300));

        let socket = UdpSocket::bind(send_addr).unwrap();
        let stream = TcpStream::connect(addr).expect("tcp connect");
        stream.set_nonblocking(true).expect("nonblocking");

        //let mut acc = AccountantStub::new(addr, socket, stream);
        let acc = AccountantStub::new(addr, socket, stream);
        let last_id = acc.get_last_id().unwrap();
        let _sig = acc.transfer(500, &alice.keypair(), bob_pubkey, &last_id)
            .unwrap();
        //acc.wait_on_signature(&sig, &last_id).unwrap();
        assert_eq!(acc.get_balance(&bob_pubkey).unwrap().unwrap(), 500);
        exit.store(true, Ordering::Relaxed);
    }
}