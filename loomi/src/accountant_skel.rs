use accountant::{Accountant, AccountingError};
use bincode::{deserialize, serialize};
use entry::Entry;
use hash::Hash;
use rayon::prelude::*;
use result::Result;
use serde_json;
use signature::{PublicKey, Signature};
use std::default::Default;
use std::io::{ErrorKind, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::{spawn, JoinHandle};
use std::time::Duration;
use streamer;
use transaction::Transaction;

pub struct AccountantSkel<W: Write + Send + 'static> {
    pub acc: Accountant,
    pub last_id: Hash,
    writer: W,
    subscribers: Vec<TcpStream>,
}

#[cfg_attr(feature = "cargo-clippy", allow(large_enum_variant))]
#[derive(Serialize, Deserialize, Debug)]
pub enum Request {
    Transaction(Transaction),
    GetBalance { key: PublicKey },
    GetId { is_last: bool },
    /// Which of these transactions have been accepted?
    GetAccepted { sigs: Vec<Signature> },
}

impl Request {
    /// Check the parts that don't depend on anyone's balance. Questions have none.
    fn verify(&self) -> bool {
        match *self {
            Request::Transaction(ref tr) => tr.verify(),
            Request::GetBalance { .. }
            | Request::GetId { .. }
            | Request::GetAccepted { .. } => true,
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Response {
    Balance { key: PublicKey, val: Option<i64> },
    Entries { entries: Vec<Entry> },
    Id { id: Hash, is_last: bool },
    /// The ones that were accepted, and the ones that never arrived or were refused. Both are
    /// named, so that a late answer can't be mistaken for one about something else.
    Accepted {
        sigs: Vec<Signature>,
        missing: Vec<Signature>,
    },
}

impl<W: Write + Send + 'static> AccountantSkel<W> {
    pub fn new(acc: Accountant, w: W) -> Self {
        let last_id = acc.first_id;
        AccountantSkel {
            acc,
            last_id,
            writer: w,
            subscribers: vec![],
        }
    }

    pub fn sync(&mut self) -> Hash {
        while let Ok(entry) = self.acc.historian.receiver.try_recv() {
            self.last_id = entry.id;
            writeln!(self.writer, "{}", serde_json::to_string(&entry).unwrap()).unwrap();

            let buf = serialize(&entry).expect("serialize");
            self.subscribers
                .retain(|ref mut subscriber| match subscriber.write(&buf) {
                    Err(err) => err.kind() != ErrorKind::BrokenPipe,
                    _ => true,
                });
        }
        self.last_id
    }

    pub fn process_request(self: &mut Self, msg: Request) -> Option<Response> {
        self.process_requests(vec![msg]).pop().unwrap_or(None)
    }

    /// Handle a batch of requests, with one place in the result for each of them.
    ///
    /// Checking a signature is most of the work of a payment, and no signature depends on
    /// another, so all of them are checked first, on every core. The balances do depend on what
    /// came before, so after that everything happens one by one in the order it arrived.
    /// Solana's pipeline has a signature stage ahead of its bank for the same reason.
    pub fn process_requests(&mut self, msgs: Vec<Request>) -> Vec<Option<Response>> {
        let valid: Vec<bool> = msgs.par_iter().map(|msg| msg.verify()).collect();
        msgs.into_iter()
            .zip(valid)
            .map(|(msg, valid)| {
                if valid {
                    self.process_checked_request(msg)
                } else {
                    eprintln!("Transaction error: {:?}", AccountingError::InvalidTransfer);
                    None
                }
            })
            .collect()
    }

    fn process_checked_request(&mut self, msg: Request) -> Option<Response> {
        match msg {
            Request::Transaction(tr) => {
                if let Err(err) = self.acc.process_checked_transaction(tr) {
                    eprintln!("Transaction error: {:?}", err);
                }
                None
            }
            Request::GetBalance { key } => {
                let val = self.acc.get_balance(&key);
                Some(Response::Balance { key, val })
            }
            Request::GetId { is_last } => Some(Response::Id {
                id: if is_last {
                    self.sync()
                } else {
                    self.acc.first_id
                },
                is_last,
            }),
            Request::GetAccepted { sigs } => {
                let accepted = &self.acc.historian.signatures;
                let (sigs, missing) = sigs.into_iter().partition(|sig| accepted.contains(sig));
                Some(Response::Accepted { sigs, missing })
            }
        }
    }

    fn process(
        obj: &Arc<Mutex<AccountantSkel<W>>>,
        r_reader: &streamer::Receiver,
        s_responder: &streamer::Responder,
        packet_recycler: &streamer::PacketRecycler,
        response_recycler: &streamer::ResponseRecycler,
    ) -> Result<()> {
        let timer = Duration::new(1, 0);
        let msgs = r_reader.recv_timeout(timer)?;
        let msgs_ = msgs.clone();
        let rsps = streamer::allocate(response_recycler);
        let rsps_ = rsps.clone();
        {
            let mut num = 0;
            let mut ursps = rsps.write().unwrap();
            let mut reqs = vec![];
            let mut addrs = vec![];
            for packet in &msgs.read().unwrap().packets {
                let sz = packet.meta.size;
                if let Ok(req) = deserialize(&packet.data[0..sz]) {
                    reqs.push(req);
                    addrs.push(packet.meta.get_addr());
                }
            }
            let resps = obj.lock().unwrap().process_requests(reqs);
            for (resp, addr) in resps.into_iter().zip(addrs) {
                if let Some(resp) = resp {
                    if ursps.responses.len() <= num {
                        ursps
                            .responses
                            .resize((num + 1) * 2, streamer::Response::default());
                    }
                    let rsp = &mut ursps.responses[num];
                    let v = serialize(&resp)?;
                    let len = v.len();
                    rsp.data[..len].copy_from_slice(&v);
                    rsp.meta.size = len;
                    rsp.meta.set_addr(&addr);
                    num += 1;
                }
            }
            ursps.responses.resize(num, streamer::Response::default());
        }
        s_responder.send(rsps_)?;
        streamer::recycle(packet_recycler, msgs_);
        Ok(())
    }

    /// UDP Server that forwards messages to Accountant methods.
    pub fn serve(
        obj: Arc<Mutex<AccountantSkel<W>>>,
        addr: &str,
        exit: Arc<AtomicBool>,
    ) -> Result<Vec<JoinHandle<()>>> {
        let read = UdpSocket::bind(addr)?;
        // make sure we are on the same interface
        let mut local = read.local_addr()?;
        local.set_port(0);
        let write = UdpSocket::bind(local)?;

        let packet_recycler = Arc::new(Mutex::new(Vec::new()));
        let response_recycler = Arc::new(Mutex::new(Vec::new()));
        let (s_reader, r_reader) = channel();
        let t_receiver = streamer::receiver(read, exit.clone(), packet_recycler.clone(), s_reader)?;

        let (s_responder, r_responder) = channel();
        let t_responder =
            streamer::responder(write, exit.clone(), response_recycler.clone(), r_responder);

        let skel = obj.clone();
        let t_server = spawn(move || loop {
            let e = AccountantSkel::process(
                &skel,
                &r_reader,
                &s_responder,
                &packet_recycler,
                &response_recycler,
            );
            if e.is_err() && exit.load(Ordering::Relaxed) {
                break;
            }
        });

        let listener = TcpListener::bind(addr)?;
        let t_listener = spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => obj.lock().unwrap().subscribers.push(stream),
                    Err(_) => break,
                }
            }
        });

        Ok(vec![t_receiver, t_responder, t_server, t_listener])
    }
}