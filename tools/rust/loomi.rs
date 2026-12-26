//! Run against the 2018 code twice: as it was left, and with Loomi's changes.
//! Every test here should fail on the first and pass on the second.
extern crate bincode;
extern crate chrono;
extern crate solana;

use bincode::{deserialize, serialize};
use chrono::prelude::*;
use solana::accountant::Accountant;
use solana::accountant_skel::{AccountantSkel, Request, Response};
use solana::entry::{create_entry, next_tick, Entry};
use solana::event::Event;
use solana::hash::{hash, Hash};
use solana::ledger::verify_slice;
use solana::mint::Mint;
use solana::recorder::Signal;
use solana::signature::{KeyPair, KeyPairUtil, Signature};
use solana::streamer::{self, PACKET_SIZE};
use solana::transaction::Transaction;
use std::io::sink;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::Duration;

#[test]
fn negative_transfer_is_rejected() {
    let alice = Mint::new(10_000);
    let bob = KeyPair::new().pubkey();
    let mut acc = Accountant::new(&alice, None);
    acc.transfer(1_000, &alice.keypair(), bob, alice.seed()).unwrap();
    let theft = acc.transfer(-500, &alice.keypair(), bob, alice.seed());
    assert_eq!(acc.get_balance(&bob), Some(1_000), "bob's balance changed");
    assert!(theft.is_err());
}

#[test]
fn deleting_a_timestamp_is_caught() {
    let zero = Hash::default();
    let mut entry = create_entry(&zero, 0, vec![Event::new_timestamp(&KeyPair::new(), Utc::now())]);
    assert!(entry.verify(&zero));
    entry.events.clear();
    assert!(!entry.verify(&zero));
}

#[test]
fn deleting_a_cancellation_is_caught() {
    let zero = Hash::default();
    let key = KeyPair::new();
    let tx_sig = Signature::default();
    let sig = Signature::clone_from_slice(key.sign(&tx_sig).as_ref());
    let mut entry = create_entry(&zero, 0, vec![Event::Signature { from: key.pubkey(), tx_sig, sig }]);
    assert!(entry.verify(&zero));
    entry.events.clear();
    assert!(!entry.verify(&zero));
}

#[test]
fn an_empty_tick_counts_every_hash() {
    let zero = Hash::default();
    assert_eq!(next_tick(&zero, 1).id, hash(&zero));
}

fn record(acc: Accountant, ledger: &mut Vec<Entry>) {
    acc.historian.sender.send(Signal::Tick).unwrap();
    drop(acc.historian.sender);
    ledger.extend(acc.historian.receiver.iter());
}

#[test]
fn ledger_still_verifies_after_a_restart() {
    let alice = Mint::new(10_000);
    let bob = KeyPair::new().pubkey();
    let mut ledger = alice.create_entries();

    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer(100, &alice.keypair(), bob, alice.seed()).unwrap();
    record(acc, &mut ledger);

    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    assert_eq!(acc.get_balance(&bob), Some(100));
    acc.transfer(200, &alice.keypair(), bob, alice.seed()).unwrap();
    record(acc, &mut ledger);

    assert_eq!(ledger.len(), 4);
    assert!(verify_slice(&ledger, &alice.seed()));
}

/// A real server on a real socket, and a client to talk to it.
fn serve(alice: &Mint, addr: &str) -> (UdpSocket, Arc<AtomicBool>) {
    let exit = Arc::new(AtomicBool::new(false));
    let skel = AccountantSkel::new(Accountant::new(alice, None), sink());
    AccountantSkel::serve(Arc::new(Mutex::new(skel)), addr, exit.clone()).unwrap();
    sleep(Duration::from_millis(200));
    let client = UdpSocket::bind("127.0.0.1:0").unwrap();
    client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    (client, exit)
}

fn balance(buf: &[u8]) -> Option<i64> {
    match deserialize(buf).unwrap() {
        Response::Balance { val, .. } => val,
        _ => panic!("not a balance"),
    }
}

#[test]
fn a_cancelable_payment_arrives() {
    let (alice, addr) = (Mint::new(10_000), "127.0.0.1:9100");
    let (client, exit) = serve(&alice, addr);
    let bob = KeyPair::new().pubkey();
    let promise = Transaction::new_on_date(&alice.keypair(), bob, Utc::now(), 700, alice.seed());
    let data = serialize(&Request::Transaction(promise)).unwrap();
    println!("a cancelable payment is {} bytes, a packet holds {}", data.len(), PACKET_SIZE);
    client.send_to(&data, addr).unwrap();
    sleep(Duration::from_millis(300));

    client.send_to(&serialize(&Request::GetBalance { key: alice.pubkey() }).unwrap(), addr).unwrap();
    let mut buf = [0u8; 1024];
    let (n, _) = client.recv_from(&mut buf).unwrap();
    exit.store(true, Ordering::Relaxed);
    assert_eq!(balance(&buf[..n]), Some(9_300));
}

#[test]
fn garbage_does_not_silence_the_next_question() {
    let (alice, addr) = (Mint::new(10_000), "127.0.0.1:9101");
    let (client, exit) = serve(&alice, addr);
    let question = serialize(&Request::GetBalance { key: alice.pubkey() }).unwrap();
    let mut answers = 0;
    let mut buf = [0u8; 1024];
    // Garbage only hurts questions read in the same batch, so ask in many small bursts.
    for _ in 0..20 {
        for _ in 0..4 {
            client.send_to(&[255u8; 40], addr).unwrap();
            client.send_to(&question, addr).unwrap();
        }
        client.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
        for _ in 0..4 {
            match client.recv_from(&mut buf) {
                Ok((n, _)) => {
                    assert_eq!(balance(&buf[..n]), Some(10_000));
                    answers += 1;
                }
                Err(_) => break,
            }
        }
    }
    exit.store(true, Ordering::Relaxed);
    assert_eq!(answers, 80);
}

#[test]
fn one_bad_address_does_not_cost_the_next_reply() {
    let reader = UdpSocket::bind("127.0.0.1:0").unwrap();
    reader.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let exit = Arc::new(AtomicBool::new(false));
    let recycler = Arc::new(Mutex::new(Vec::new()));
    let (sender, receiver) = channel();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let thread = streamer::responder(socket, exit.clone(), recycler.clone(), receiver);

    let replies: streamer::SharedResponses = streamer::allocate(&recycler);
    {
        let mut r = replies.write().unwrap();
        r.responses.resize(2, streamer::Response::default());
        r.responses[0].meta.size = 1; // addressed to 0.0.0.0:0, which nobody can deliver to
        r.responses[1].meta.size = 1;
        r.responses[1].data[0] = 42;
        r.responses[1].meta.set_addr(&reader.local_addr().unwrap());
    }
    sender.send(replies).unwrap();
    let mut buf = [0u8; 8];
    let got = reader.recv_from(&mut buf);
    exit.store(true, Ordering::Relaxed);
    drop(sender);
    thread.join().unwrap();
    assert!(got.is_ok(), "the second reply never came");
    assert_eq!(buf[0], 42);
}
