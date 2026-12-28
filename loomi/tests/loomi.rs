//! Run against the 2018 code twice: as it was left, and with Loomi's changes.
//! Every test here should fail on the first and pass on the second.
extern crate bincode;
extern crate chrono;
extern crate curve25519_dalek;
extern crate rayon;
extern crate sha2;
extern crate solana;
extern crate untrusted;

use bincode::{deserialize, serialize};
use chrono::prelude::*;
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::CompressedRistretto;
use curve25519_dalek::scalar::Scalar;
use solana::accountant::{Accountant, AccountingError};
use solana::accountant_skel::{AccountantSkel, Request, Response};
use solana::accountant_stub::AccountantStub;
use solana::addressed_payment::AddressedPayment;
use solana::agreement::{agreed, SignedVote};
use solana::auction;
use solana::balance_proof::BalanceProof;
use solana::balance_tree::BalanceTree;
use solana::balances::Balances;
use solana::branches::Branches;
use solana::breaker::{every_event, every_message, Breaker};
use solana::chart::{cap, About, Candle, Candles, Chart};
use solana::checked::{Checked, Signatures};
use solana::coin_card::CoinCard;
use solana::coin_finder;
use solana::coin_look::{CoinLook, Picture, COLORS, DOTS};
use solana::coin_name::CoinName;
use solana::coin_note::CoinNote;
use solana::coin_record::{CoinError, CoinRecord};
use solana::coin_ring::CoinRing;
use solana::commitment::{Blinding, Commitment};
use solana::entry::{create_entry, next_hash, next_tick, Entry};
use solana::event::Event;
use solana::fee;
use solana::crowd::Crowd;
use solana::cutter::{cut_in_line, Elsewhere};
use solana::finding::{self, Finding};
use solana::giver::{self, Giver};
use solana::hard_day::{Crash, Plan as HardDay, Split};
use solana::explorer::{explain, explain_person, explain_turns};
use solana::hash::{hash, Hash};
use solana::hidden_deposit::HiddenDeposit;
use solana::hidden_payment::{Coin, HiddenOutput, HiddenPayment};
use solana::hidden_withdrawal::HiddenWithdrawal;
use solana::holding::{self, Holding};
use solana::home::{Card, Home, Invitation};
use solana::inbox::{Inbox, MAX_PILE_BYTES};
use solana::jar;
use solana::liar::lie_once;
use solana::judge::{coins_in, judge, who_counts, Claim, Evidence, Question, Sighting, Verdict};
use solana::key_file;
use solana::leader_schedule::LeaderSchedule;
use solana::ledger::{next_ticks, verify_hashes, verify_slice};
use solana::ledger_file::{LedgerFile, SavedTurn};
use solana::machine::{Machine, Message};
use solana::market::{Market, MarketPart, TradeError, COUNTED, OPENING, ROUND, SPARE};
use solana::market_card::Prices;
use solana::members;
use solana::meter::{Meter, Work, ALL_WORK};
use solana::mint::Mint;
use solana::noise::{self, Handshake, Me};
use solana::neighbours::{Letters, News, SignedCard, GONE, MAX_GUESTS};
use solana::network_file::Network;
use solana::node::{Clock, Node};
use solana::one_time_address::{Address, OneTimeAddress, OneTimeSignature, ReceiverKeys};
use solana::packed::{self, pack, unpack, Packed};
use solana::page::Page;
use solana::password::{chacha20, hmac, scrypt};
use solana::piece::{join, split, split_bytes, Piece};
use solana::plan::{Payment, Plan};
use solana::purse::Purse;
use solana::preview::Preview;
use solana::squeeze::{squeeze, squeeze_with, Squeeze};
use solana::program::{run, Call, Op, ProgramError, Value, MAX_CODE_BYTES, MAX_INPUTS, MAX_NOTES,
                      MEMORY_SLOTS};
use solana::program_book::{ProgramAction, ProgramBook};
use solana::program_text;
use solana::promises::PromiseFile;
use solana::proof::{Proof, Statement};
use solana::range_proof::RangeProof;
use solana::receipt::{history_root, Receipt, Step};
use solana::recorder::Signal;
use solana::ring_payment::{Payout, RingPayment, RING_SIZE};
use solana::ring_signature::RingSignature;
use solana::road::{BadLine, Line, Road, Router, PART_BYTES};
use solana::sealed;
use solana::second_books::SecondBooks;
use solana::second_market::SecondMarket;
use solana::settled::{Settled, SettledFile};
use solana::shop;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey, Signature};
use solana::spelled;
use solana::stake_book::{stakes_in, StakeAction};
use solana::stamp::{last_turn, Stamps, PERIOD};
use solana::stranger::Stranger;
use solana::streamer::{self, PACKET_SIZE};
use solana::tally::{self, Run};
use solana::tap::Tap;
use solana::test_network::guide;
use solana::threads::{self, test_threads, threads};
use solana::trades::{decimal, Trades};
use solana::transaction::Transaction;
use solana::turn::{SignedTurn, Turn, TurnError, TurnPiece, TurnRules};
use solana::two_stories::TwoStories;
use solana::two_views::{explain_to_owner, explain_to_stranger};
use solana::unsent::Unsent;
use solana::pool::{Order, Pool, Side, FIRST_THREADS, FIRST_THREADS_BEFORE, SUPPLY};
use solana::user_coin::{CoinAction, CoinBook};
use solana::versions::{self, Ready, EVERY_TURN, MARKETS, NAMED_COINS, NOTICE, SHORT_TURNS, VERSION};
use solana::visitor::Visitor;
use solana::vote_tower::{Tower, VoteError};
use solana::waiting::Waiting;
use solana::wallet::{market_key, Wallet};
use solana::weather::Weather;
use solana::wish::{Wish, LEAST_WORK};
use solana::wire::{Lines, Packets, Sender, Wire, MAX_STRANGERS, RENEW};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{sink, ErrorKind};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant, SystemTime};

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

#[test]
fn a_hidden_amount_still_adds_up() {
    let (rent_key, food_key) = (Blinding::random(), Blinding::random());
    let rent = Commitment::new(700, &rent_key);
    let food = Commitment::new(42, &food_key);

    // Whoever adds these two sees neither number.
    let total = rent.plus(&food).unwrap();
    let total_key = rent_key.plus(&food_key);
    assert!(total.opens_to(742, &total_key));
    assert!(!total.opens_to(743, &total_key), "opened to a wrong total");
    assert!(!total.opens_to(742, &rent_key), "opened with the wrong secret");
}

#[test]
fn equal_hidden_amounts_look_different() {
    let one = Commitment::new(700, &Blinding::random());
    let other = Commitment::new(700, &Blinding::random());
    assert_ne!(one, other);
}

#[test]
fn a_hidden_amount_survives_the_trip() {
    let key = Blinding::random();
    let sent = Commitment::new(700, &key);
    let data = serialize(&sent).unwrap();
    assert_eq!(data.len(), 32);
    let received: Commitment = deserialize(&data).unwrap();
    assert!(received.opens_to(700, &key));

    // Bytes that are not a commitment are refused, on either side of the sum.
    let junk: Commitment = deserialize(&[255u8; 32]).unwrap();
    assert!(sent.plus(&junk).is_none());
    assert!(junk.plus(&sent).is_none());
}

#[test]
fn a_hidden_payment_proves_it_balances() {
    let (coin_key, pay_key, change_key) = (Blinding::random(), Blinding::random(), Blinding::random());
    let coin = Commitment::new(1_000, &coin_key);
    let pay = Commitment::new(300, &pay_key);
    let change = Commitment::new(700, &change_key);
    let secret = coin_key.minus(&pay_key.plus(&change_key));
    let proof = BalanceProof::new(&[coin], &[pay, change], &secret, b"rent");

    // It still checks out after a trip over the wire, with only hidden amounts in view.
    let proof: BalanceProof = deserialize(&serialize(&proof).unwrap()).unwrap();
    assert!(proof.verify(&[coin], &[pay, change], b"rent"));

    // It is good for this payment only.
    assert!(!proof.verify(&[coin], &[pay, change], b"food"), "moved to another message");
    assert!(!proof.verify(&[coin], &[change, pay], b"rent"), "outputs were swapped");
    assert!(!proof.verify(&[coin], &[pay], b"rent"), "an output was dropped");
    let junk: Commitment = deserialize(&[255u8; 32]).unwrap();
    assert!(!proof.verify(&[coin], &[pay, junk], b"rent"), "accepted a broken commitment");
}

#[test]
fn made_up_money_is_caught_while_hidden() {
    let (coin_key, pay_key, change_key) = (Blinding::random(), Blinding::random(), Blinding::random());
    let secret = coin_key.minus(&pay_key.plus(&change_key));
    let coin = Commitment::new(1_000, &coin_key);
    let pay = Commitment::new(300, &pay_key);

    // One token too many, then one too few. The sender knows every secret and still can't prove it.
    for tokens in &[701, 699] {
        let change = Commitment::new(*tokens, &change_key);
        let proof = BalanceProof::new(&[coin], &[pay, change], &secret, b"rent");
        assert!(!proof.verify(&[coin], &[pay, change], b"rent"));
    }
}

/// Hide an amount below zero. Commitment::new won't, but a cheater can do the arithmetic.
fn hide_negative(tokens: u64, key: &Blinding) -> Commitment {
    let zero = serialize(&Commitment::new(0, key)).unwrap();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&zero);
    let point = CompressedRistretto(bytes).decompress().unwrap();
    let below = point - RISTRETTO_BASEPOINT_POINT * Scalar::from(tokens);
    deserialize(below.compress().as_bytes()).unwrap()
}

#[test]
fn a_hidden_negative_amount_is_caught() {
    let (coin_key, pay_key, change_key) = (Blinding::random(), Blinding::random(), Blinding::random());
    let coin = Commitment::new(1_000, &coin_key);
    let pay = Commitment::new(1_500, &pay_key);
    let change = hide_negative(500, &change_key);

    // 1000 = 1500 - 500, so the balance proof alone lets this through.
    let secret = coin_key.minus(&pay_key.plus(&change_key));
    let balance = BalanceProof::new(&[coin], &[pay, change], &secret, b"rent");
    assert!(balance.verify(&[coin], &[pay, change], b"rent"));

    // The honest output has a range proof. No amount the sender claims gives the other one its own.
    assert!(RangeProof::new(1_500, &pay_key).verify(&pay));
    for claim in &[0, 500, 0u64.wrapping_sub(500)] {
        assert!(!RangeProof::new(*claim, &change_key).verify(&change));
    }
}

#[test]
fn a_range_proof_covers_every_amount_we_can_hide() {
    for tokens in &[0, 1, 700, u64::max_value()] {
        let key = Blinding::random();
        let proof = RangeProof::new(*tokens, &key);
        assert!(proof.verify(&Commitment::new(*tokens, &key)), "refused {}", tokens);
    }
}

#[test]
fn a_changed_range_proof_is_refused() {
    let key = Blinding::random();
    let hidden = Commitment::new(700, &key);
    let data = serialize(&RangeProof::new(700, &key)).unwrap();
    println!("a range proof is {} bytes", data.len());
    let proof: RangeProof = deserialize(&data).unwrap();
    assert!(proof.verify(&hidden));
    assert!(!proof.verify(&Commitment::new(700, &Blinding::random())), "moved to another amount");

    // Nine parts of 32 bytes, a count, then two parts for each of six folds. Touch all of them.
    assert_eq!(data.len(), 9 * 32 + 8 + 6 * 64);
    for position in (0..9).map(|i| i * 32).chain((0..12).map(|i| 296 + i * 32)) {
        let mut changed = data.clone();
        changed[position + 1] ^= 1;
        let proof: RangeProof = deserialize(&changed).unwrap();
        assert!(!proof.verify(&hidden), "byte {} was not checked", position + 1);
    }

    // Leave out the last fold.
    let mut short = data.clone();
    short[288] = 5;
    short.truncate(data.len() - 64);
    let proof: RangeProof = deserialize(&short).unwrap();
    assert!(!proof.verify(&hidden), "a fold was dropped");
}

#[test]
fn a_hidden_payment_checks_out_as_a_whole() {
    let coin = Coin::new(1_000);
    let (pay, change) = (Coin::new(300), Coin::new(700));
    let payment = HiddenPayment::new(&[coin.clone()], &[pay, change], b"rent").unwrap();

    let data = serialize(&payment).unwrap();
    println!("a hidden payment with change is {} bytes", data.len());
    let payment: HiddenPayment = deserialize(&data).unwrap();
    assert!(payment.verify(b"rent"));
    assert!(!payment.verify(b"food"), "moved to another message");

    // An honest sender is told about a mistake instead of getting a payment that won't verify.
    assert!(HiddenPayment::new(&[coin.clone()], &[Coin::new(1_001)], b"rent").is_none());
    assert!(HiddenPayment::new(&[coin.clone(), coin], &[Coin::new(2_000)], b"rent").is_none());
}

#[test]
fn a_hidden_payment_with_a_negative_output_is_refused() {
    let coin = Coin::new(1_000);
    let (pay_key, change_key) = (Blinding::random(), Blinding::random());
    let pay = Commitment::new(1_500, &pay_key);
    let change = hide_negative(500, &change_key);
    let secret = coin.blinding.minus(&pay_key.plus(&change_key));
    let balance = BalanceProof::new(&[coin.commitment()], &[pay, change], &secret, b"rent");
    assert!(balance.verify(&[coin.commitment()], &[pay, change], b"rent"));

    let payment = HiddenPayment {
        inputs: vec![coin.commitment()],
        outputs: vec![
            HiddenOutput { amount: pay, range: RangeProof::new(1_500, &pay_key) },
            HiddenOutput { amount: change, range: RangeProof::new(500, &change_key) },
        ],
        balance,
    };
    assert!(!payment.verify(b"rent"));
}

#[test]
fn a_hidden_coin_cannot_be_counted_twice() {
    let coin = Coin::new(1_000);
    let double = Coin::new(2_000);
    let inputs = vec![coin.commitment(), coin.commitment()];
    let secret = coin.blinding.plus(&coin.blinding).minus(&double.blinding);
    let balance = BalanceProof::new(&inputs, &[double.commitment()], &secret, b"rent");

    // 1000 + 1000 = 2000, so both kinds of proof are happy.
    assert!(balance.verify(&inputs, &[double.commitment()], b"rent"));
    let range = RangeProof::new(2_000, &double.blinding);
    assert!(range.verify(&double.commitment()));

    let outputs = vec![HiddenOutput { amount: double.commitment(), range }];
    let payment = HiddenPayment { inputs, outputs, balance };
    assert!(!payment.verify(b"rent"));
}

#[test]
fn a_hidden_coin_can_only_be_spent_once() {
    let coin = Coin::new(1_000);
    let (pay, change) = (Coin::new(300), Coin::new(700));
    let mut record = CoinRecord::new(&[coin.commitment()]);
    let first = HiddenPayment::new(&[coin.clone()], &[pay.clone(), change.clone()], b"rent").unwrap();
    assert_eq!(record.process_payment(&first, b"rent"), Ok(()));
    assert!(!record.is_unspent(&coin.commitment()));
    assert!(record.is_unspent(&pay.commitment()));
    assert!(record.is_unspent(&change.commitment()));

    // The second payment is fine on its own. Only the record knows the coin is gone.
    let other = Coin::new(1_000);
    let second = HiddenPayment::new(&[coin], &[other.clone()], b"food").unwrap();
    assert!(second.verify(b"food"));
    assert_eq!(record.process_payment(&second, b"food"), Err(CoinError::AlreadySpent));
    assert!(!record.is_unspent(&other.commitment()));

    // Sending the first one again doesn't work either, but the new coins can be spent.
    assert_eq!(record.process_payment(&first, b"rent"), Err(CoinError::AlreadySpent));
    let next = HiddenPayment::new(&[pay], &[Coin::new(300)], b"tea").unwrap();
    assert_eq!(record.process_payment(&next, b"tea"), Ok(()));
}

#[test]
fn a_refused_hidden_payment_changes_nothing() {
    let coin = Coin::new(1_000);
    let mut record = CoinRecord::new(&[coin.commitment()]);

    // One real coin and one that was never created.
    let made_up = Coin::new(5_000);
    let output = Coin::new(6_000);
    let payment = HiddenPayment::new(&[coin.clone(), made_up], &[output.clone()], b"rent").unwrap();
    assert!(payment.verify(b"rent"));
    assert_eq!(record.process_payment(&payment, b"rent"), Err(CoinError::UnknownCoin));
    assert!(!record.is_unspent(&output.commitment()));

    // A real coin, but the proof was made for another message.
    let output = Coin::new(1_000);
    let payment = HiddenPayment::new(&[coin.clone()], &[output.clone()], b"rent").unwrap();
    assert_eq!(record.process_payment(&payment, b"food"), Err(CoinError::InvalidPayment));
    assert!(record.is_unspent(&coin.commitment()));
    assert!(!record.is_unspent(&output.commitment()));

    // The coin is still there for the honest payment.
    assert_eq!(record.process_payment(&payment, b"rent"), Ok(()));
}

#[test]
fn a_hidden_coin_can_only_be_created_once() {
    let (coin, next) = (Coin::new(1_000), Coin::new(1_000));
    let mut record = CoinRecord::new(&[coin.commitment()]);
    let there = HiddenPayment::new(&[coin.clone()], &[next.clone()], b"rent").unwrap();
    assert_eq!(record.process_payment(&there, b"rent"), Ok(()));

    // If a spent coin could come back, anyone could send the old payment again and spend it.
    let back = HiddenPayment::new(&[next.clone()], &[coin], b"back").unwrap();
    assert!(back.verify(b"back"));
    assert_eq!(record.process_payment(&back, b"back"), Err(CoinError::AlreadyCreated));

    // Two equal coins in one payment would be recorded as one, and the other would be lost.
    let half = Coin::new(500);
    let twins = HiddenPayment::new(&[next.clone()], &[half.clone(), half], b"twins").unwrap();
    assert!(twins.verify(b"twins"));
    assert_eq!(record.process_payment(&twins, b"twins"), Err(CoinError::AlreadyCreated));
    assert!(record.is_unspent(&next.commitment()));
}

#[test]
fn a_hidden_payment_is_sealed_into_the_ledger() {
    let zero = Hash::default();
    let coin = Coin::new(1_000);
    let created = [Coin::new(300), Coin::new(700)];
    let event = Event::new_hidden_payment(&[coin.clone()], &created, zero).unwrap();
    let entry = create_entry(&zero, 0, vec![event]);
    let tick = next_tick(&entry.id, 1);
    let ledger = vec![entry, tick];

    // Someone who only has the bytes can still check it.
    let ledger: Vec<Entry> = deserialize(&serialize(&ledger).unwrap()).unwrap();
    assert!(verify_slice(&ledger, &zero));

    let mut deleted = ledger.clone();
    deleted[0].events.clear();
    assert!(!verify_slice(&deleted, &zero), "the payment was deleted");

    // The same coins with new proofs. The event is fine on its own, but it isn't the one we sealed.
    let again = Event::new_hidden_payment(&[coin], &created, zero).unwrap();
    assert!(again.verify());
    let mut swapped = ledger.clone();
    swapped[0].events[0] = again;
    assert!(!verify_slice(&swapped, &zero), "the proofs were swapped");
}

#[test]
fn an_entry_with_a_bad_hidden_payment_is_refused() {
    let zero = Hash::default();
    let event = Event::new_hidden_payment(&[Coin::new(1_000)], &[Coin::new(1_000)], zero).unwrap();
    let payment = match event {
        Event::HiddenPayment { payment, .. } => payment,
        _ => panic!("not a hidden payment"),
    };

    // Whoever writes the entry can seal anything, so the proofs have to be checked too.
    let moved = Event::HiddenPayment { payment, last_id: hash(&zero) };
    assert!(!create_entry(&zero, 0, vec![moved]).verify(&zero));
}

#[test]
fn public_money_can_become_a_hidden_coin() {
    let alice = Mint::new(10_000);
    let me = alice.keypair().pubkey();
    let coin = Coin::new(1_000);
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let deposit = HiddenDeposit::new(&alice.keypair(), &coin, alice.seed());
    assert_eq!(acc.process_hidden_deposit(deposit.clone()), Ok(()));
    assert_eq!(acc.get_balance(&me), Some(9_000));
    assert!(acc.hidden_coins.is_unspent(&coin.commitment()));

    // Sending it again must not take the money twice.
    let again = acc.process_hidden_deposit(deposit);
    assert_eq!(again, Err(AccountingError::HiddenCoin(CoinError::AlreadyCreated)));

    // Nobody can hide more than they have, even an amount that doesn't fit in a balance.
    for tokens in &[9_001, u64::max_value()] {
        let big = Coin::new(*tokens);
        let deposit = HiddenDeposit::new(&alice.keypair(), &big, alice.seed());
        assert_eq!(acc.process_hidden_deposit(deposit), Err(AccountingError::InsufficientFunds));
        assert!(!acc.hidden_coins.is_unspent(&big.commitment()));
    }
    assert_eq!(acc.get_balance(&me), Some(9_000));

    // A stranger with no money is refused, and doesn't get an account out of it.
    let stranger = KeyPair::new();
    let deposit = HiddenDeposit::new(&stranger, &Coin::new(1), alice.seed());
    assert_eq!(acc.process_hidden_deposit(deposit), Err(AccountingError::InsufficientFunds));
    assert_eq!(acc.get_balance(&stranger.pubkey()), None);

    // The ledger alone is enough to get back to the same place.
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &alice.seed()));
    let acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.get_balance(&me), Some(9_000));
    assert!(acc.hidden_coins.is_unspent(&coin.commitment()));
}

#[test]
fn a_hidden_deposit_cannot_lie_about_its_coin() {
    let alice = Mint::new(10_000);
    let mut acc = Accountant::new(&alice, None);
    let coin = Coin::new(5_000);
    let honest = HiddenDeposit::new(&alice.keypair(), &coin, alice.seed());
    assert!(honest.verify());

    // Pay 1000 for a coin worth 5000. The signature is good, so only the proof can catch it.
    let mut cheap = honest.clone();
    cheap.tokens = 1_000;
    cheap.sign(&alice.keypair());
    assert_eq!(acc.process_hidden_deposit(cheap), Err(AccountingError::InvalidTransfer));
    assert_eq!(acc.get_balance(&alice.keypair().pubkey()), Some(10_000));
    assert!(!acc.hidden_coins.is_unspent(&coin.commitment()));

    // Someone else can't put their name on a copy and get the coin recorded first.
    let mallory = KeyPair::new();
    let mut copied = honest.clone();
    copied.from = mallory.pubkey();
    copied.sign(&mallory);
    assert!(!copied.verify());

    // And without a new signature, nothing in it can be changed.
    let mut changed = honest;
    changed.last_id = hash(&changed.last_id);
    assert!(!changed.verify());
}

#[test]
fn the_accountant_can_move_hidden_coins() {
    let alice = Mint::new(10_000);
    let (me, seed) = (alice.keypair().pubkey(), alice.seed());
    let coin = Coin::new(1_000);
    let (pay, change) = (Coin::new(300), Coin::new(700));
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let payment = HiddenPayment::new(&[coin.clone()], &[pay.clone(), change.clone()], &seed).unwrap();

    // The payment adds up, but nobody has paid for its coin yet.
    let early = acc.process_hidden_payment(payment.clone(), seed);
    assert_eq!(early, Err(AccountingError::HiddenCoin(CoinError::UnknownCoin)));

    acc.process_hidden_deposit(HiddenDeposit::new(&alice.keypair(), &coin, seed)).unwrap();
    let moved = acc.process_hidden_payment(payment.clone(), hash(&seed));
    assert_eq!(moved, Err(AccountingError::HiddenCoin(CoinError::InvalidPayment)));
    assert_eq!(acc.process_hidden_payment(payment.clone(), seed), Ok(()));
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &seed));

    // Only the deposit and the good payment were written down.
    let events: Vec<_> = ledger.iter().skip(2).flat_map(|entry| entry.events.clone()).collect();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1], Event::HiddenPayment { payment: payment.clone(), last_id: seed });

    // After a restart the old coin is still spent, and the new ones can be used.
    let mut acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.get_balance(&me), Some(9_000));
    assert!(acc.hidden_coins.is_unspent(&pay.commitment()));
    let again = acc.process_hidden_payment(payment, seed);
    assert_eq!(again, Err(AccountingError::HiddenCoin(CoinError::AlreadySpent)));
    let next = HiddenPayment::new(&[change], &[Coin::new(700)], &seed).unwrap();
    assert_eq!(acc.process_hidden_payment(next, seed), Ok(()));
}

#[test]
fn only_the_receiver_recognises_a_one_time_address() {
    let (bob, carol) = (ReceiverKeys::new(), ReceiverKeys::new());

    // Bob hands out one address. The sender only ever has these bytes.
    let data = serialize(&bob.address()).unwrap();
    let address: Address = deserialize(&data).unwrap();
    let first = OneTimeAddress::new(&address).unwrap();
    let second = OneTimeAddress::new(&address).unwrap();

    // What gets written down has no part in common with his address, or with each other.
    let (one, two) = (serialize(&first).unwrap(), serialize(&second).unwrap());
    for (i, part) in one.chunks(32).enumerate() {
        assert!(data.chunks(32).all(|known| known != part), "part {} gives bob away", i);
        assert!(two.chunks(32).all(|other| other != part), "part {} links the two", i);
    }

    // Bob finds both and gets a different key for each. Carol finds neither.
    let first: OneTimeAddress = deserialize(&one).unwrap();
    let key = bob.key_for(&first).expect("bob missed his payment");
    assert!(key.opens(&first));
    assert!(!key.opens(&second), "one key opened both");
    assert!(bob.key_for(&second).unwrap().opens(&second));
    assert!(carol.key_for(&first).is_none());
    assert!(carol.key_for(&second).is_none());
}

#[test]
fn a_damaged_one_time_address_belongs_to_nobody() {
    let bob = ReceiverKeys::new();
    let good = serialize(&OneTimeAddress::new(&bob.address()).unwrap()).unwrap();
    let other = serialize(&OneTimeAddress::new(&bob.address()).unwrap()).unwrap();

    // Two halves that are fine by themselves, but come from different payments.
    let mixed: OneTimeAddress = deserialize(&[&good[..32], &other[32..]].concat()).unwrap();
    assert!(bob.key_for(&mixed).is_none());

    // Bytes that aren't a point at all are refused without a panic.
    let junk: OneTimeAddress = deserialize(&[&good[..32], &[255u8; 32][..]].concat()).unwrap();
    assert!(bob.key_for(&junk).is_none());
    let nobody: Address = deserialize(&[255u8; 64]).unwrap();
    assert!(OneTimeAddress::new(&nobody).is_none());
}

#[test]
fn the_receiver_can_sign_for_a_one_time_address() {
    let bob = ReceiverKeys::new();
    let first = OneTimeAddress::new(&bob.address()).unwrap();
    let second = OneTimeAddress::new(&bob.address()).unwrap();
    let key = bob.key_for(&first).unwrap();
    let data = serialize(&key.sign(b"rent")).unwrap();
    let sig: OneTimeSignature = deserialize(&data).unwrap();
    assert!(first.verify(b"rent", &sig));

    // It is good for this message and this address only.
    assert!(!first.verify(b"food", &sig), "moved to another message");
    assert!(!second.verify(b"rent", &sig), "moved to another address");
    let wrong_key = bob.key_for(&second).unwrap().sign(b"rent");
    assert!(!first.verify(b"rent", &wrong_key), "signed with another key");

    // Touch the nonce point, then the response.
    for position in &[0, 32] {
        let mut changed = data.clone();
        changed[*position] ^= 1;
        let sig: OneTimeSignature = deserialize(&changed).unwrap();
        assert!(!first.verify(b"rent", &sig), "byte {} was not checked", position);
    }

    // Signing the same thing again must use a new nonce, or the two would give the key away.
    let again = serialize(&key.sign(b"rent")).unwrap();
    assert!(again[..32] != data[..32], "the nonce was used twice");

    // Bytes that aren't a point or a number are refused without a panic.
    let junk: OneTimeSignature = deserialize(&[255u8; 64]).unwrap();
    assert!(!first.verify(b"rent", &junk));
    let nowhere: OneTimeAddress = deserialize(&[255u8; 64]).unwrap();
    assert!(!nowhere.verify(b"rent", &sig));
}

#[test]
fn only_the_receiver_can_read_a_coin_note() {
    let (bob, carol) = (ReceiverKeys::new(), ReceiverKeys::new());
    let (coin, note) = CoinNote::new(&bob.address(), 300).unwrap();
    let (other_coin, other_note) = CoinNote::new(&bob.address(), 300).unwrap();
    let commitment = coin.commitment();

    // The same amount looks different every time, and isn't there to read.
    let (data, other) = (serialize(&note).unwrap(), serialize(&other_note).unwrap());
    assert!(data[64..] != other[64..], "two equal amounts look the same");
    assert!(data[64..] != serialize(&300u64).unwrap()[..], "the amount is in the open");

    // Bob needs only the note and the commitment. Carol gets nothing from them.
    let note: CoinNote = deserialize(&data).unwrap();
    let (found, key) = note.open(&bob, &commitment).expect("bob can't read his note");
    assert_eq!(found.tokens, 300);
    assert!(key.opens(&note.to));
    assert!(note.open(&carol, &commitment).is_none());

    // What he found is enough to use the coin.
    let payment = HiddenPayment::new(&[found], &[Coin::new(300)], b"rent").unwrap();
    assert_eq!(payment.inputs, vec![commitment]);
    assert!(payment.verify(b"rent"));

    // A note that doesn't match its coin is refused, whichever part is wrong.
    assert!(note.open(&bob, &other_coin.commitment()).is_none());
    let richer = Commitment::new(301, &coin.blinding);
    assert!(note.open(&bob, &richer).is_none(), "the amount was not checked");
    for position in &[0, 32, 64] {
        let mut changed = data.clone();
        changed[*position] ^= 1;
        let changed: CoinNote = deserialize(&changed).unwrap();
        assert!(changed.open(&bob, &commitment).is_none(), "byte {} was not checked", position);
    }
}

#[test]
fn a_hidden_payment_can_carry_its_notes() {
    let (alice, bob, carol) = (ReceiverKeys::new(), ReceiverKeys::new(), ReceiverKeys::new());
    let coin = Coin::new(1_000);
    let to = [(bob.address(), 300), (alice.address(), 700)];
    let sent = AddressedPayment::new(&[coin.clone()], &to, b"rent").unwrap();

    // Everyone gets the same bytes. Bob finds his coin, Alice her change, Carol nothing.
    let sent: AddressedPayment = deserialize(&serialize(&sent).unwrap()).unwrap();
    assert!(sent.verify(b"rent"));
    assert!(!sent.verify(b"food"), "moved to another message");
    let amounts = |keys| -> Vec<u64> {
        sent.coins_for(keys).iter().map(|&(ref coin, _)| coin.tokens).collect()
    };
    assert_eq!(amounts(&bob), vec![300]);
    assert_eq!(amounts(&alice), vec![700]);
    assert_eq!(amounts(&carol), Vec::<u64>::new());

    // Bob can pay Carol with what he found, and she finds that.
    let (found, key) = sent.coins_for(&bob).pop().unwrap();
    assert!(key.opens(&sent.notes[0].to));
    let next = AddressedPayment::new(&[found], &[(carol.address(), 300)], b"tea").unwrap();
    assert_eq!(next.payment.inputs, vec![sent.payment.outputs[0].amount]);
    assert!(next.verify(b"tea"));
    assert_eq!(next.coins_for(&carol).len(), 1);

    // Nobody along the way can replace, swap, drop or add a note.
    let mut changed = sent.clone();
    changed.notes[0] = CoinNote::new(&carol.address(), 300).unwrap().1;
    assert!(!changed.verify(b"rent"), "a note was replaced");
    let mut changed = sent.clone();
    changed.notes.swap(0, 1);
    assert!(!changed.verify(b"rent"), "the notes were swapped");
    let mut changed = sent.clone();
    changed.notes.pop();
    assert!(!changed.verify(b"rent"), "a note was dropped");
    let mut changed = sent.clone();
    changed.notes.push(next.notes[0]);
    assert!(!changed.verify(b"rent"), "a note was added");
    assert!(!sent.payment.verify(b"rent"), "all notes were taken off");

    // Even the sender can't leave a coin without a note.
    let short = AddressedPayment::with_notes(&[coin.clone()], &[Coin::new(1_000)], vec![], b"rent");
    assert!(!short.unwrap().verify(b"rent"), "a coin has no note");

    // A sender is told about a sum that's wrong or an address that isn't one.
    assert!(AddressedPayment::new(&[coin.clone()], &[(bob.address(), 999)], b"rent").is_none());
    let nobody: Address = deserialize(&[255u8; 64]).unwrap();
    assert!(AddressedPayment::new(&[coin], &[(nobody, 1_000)], b"rent").is_none());
}

#[test]
fn a_receiver_can_find_their_coin_in_the_ledger() {
    let alice = Mint::new(10_000);
    let seed = alice.seed();
    let (me, bob, carol) = (ReceiverKeys::new(), ReceiverKeys::new(), ReceiverKeys::new());
    let coin = Coin::new(1_000);
    let to = [(bob.address(), 300), (me.address(), 700)];
    let payment = AddressedPayment::new(&[coin.clone()], &to, &seed).unwrap();
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.process_hidden_deposit(HiddenDeposit::new(&alice.keypair(), &coin, seed)).unwrap();

    // A payment with a missing or swapped note is refused, and the coin stays unspent.
    let mut missing = payment.clone();
    missing.notes.pop();
    let mut swapped = payment.clone();
    swapped.notes.swap(0, 1);
    for bad in vec![missing, swapped] {
        let refused = acc.process_addressed_payment(bad.clone(), seed);
        assert_eq!(refused, Err(AccountingError::HiddenCoin(CoinError::InvalidPayment)));
        assert!(acc.hidden_coins.is_unspent(&coin.commitment()));

        // Whoever writes an entry can seal anything, so checking the ledger has to catch it too.
        let event = Event::AddressedPayment { payment: bad, last_id: seed };
        assert!(!create_entry(&seed, 0, vec![event]).verify(&seed));
    }
    assert_eq!(acc.process_addressed_payment(payment.clone(), seed), Ok(()));
    record(acc, &mut ledger);

    // From here on there are only the bytes of the ledger, and each receiver's own keys.
    let ledger: Vec<Entry> = deserialize(&serialize(&ledger).unwrap()).unwrap();
    assert!(verify_slice(&ledger, &seed));
    let find = |keys: &ReceiverKeys| -> Vec<Coin> {
        let mut found = vec![];
        for event in ledger.iter().flat_map(|entry| &entry.events) {
            if let Event::AddressedPayment { ref payment, .. } = *event {
                found.extend(payment.coins_for(keys).into_iter().map(|(coin, _)| coin));
            }
        }
        found
    };
    assert!(find(&carol).is_empty());
    assert_eq!(find(&me)[0].tokens, 700);
    let found = find(&bob);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].tokens, 300);

    // After a restart the old coin is still spent, and bob can pass his on.
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let again = acc.process_addressed_payment(payment, seed);
    assert_eq!(again, Err(AccountingError::HiddenCoin(CoinError::AlreadySpent)));
    let next = AddressedPayment::new(&found, &[(carol.address(), 300)], &seed).unwrap();
    assert_eq!(acc.process_addressed_payment(next, seed), Ok(()));
    assert!(!acc.hidden_coins.is_unspent(&found[0].commitment()));
}

#[test]
fn a_sender_cannot_take_a_hidden_coin_back() {
    let (alice, bob, carol) = (ReceiverKeys::new(), ReceiverKeys::new(), ReceiverKeys::new());
    let coin = Coin::new(1_000);
    let mut record = CoinRecord::new(&[coin.commitment()]);

    // Alice makes the coin for Bob, so she knows its amount and its blinding too.
    let (sent, note) = CoinNote::new(&bob.address(), 1_000).unwrap();
    let paid = AddressedPayment::with_notes(&[coin], &[sent.clone()], vec![note], b"rent").unwrap();
    assert_eq!(record.process_addressed_payment(&paid, b"rent"), Ok(()));

    // That is enough to make a payment that adds up, with or without notes.
    let plain = HiddenPayment::new(&[sent.clone()], &[Coin::new(1_000)], b"back").unwrap();
    assert!(plain.verify(b"back"));
    assert!(record.process_payment(&plain, b"back").is_err(), "alice took it back");
    assert_eq!(record.process_payment(&plain, b"back"), Err(CoinError::NotSignedByOwner));
    let to = [(alice.address(), 1_000)];
    let noted = AddressedPayment::new(&[sent.clone()], &to, b"back").unwrap();
    assert!(noted.verify(b"back"));
    assert!(record.process_addressed_payment(&noted, b"back").is_err(), "alice took it back");
    assert!(record.is_unspent(&sent.commitment()));

    // Bob found the coin with his own keys, and he can spend it.
    let (found, _) = paid.coins_for(&bob).pop().unwrap();
    let next = AddressedPayment::new(&[found], &[(carol.address(), 1_000)], b"tea").unwrap();
    assert_eq!(record.process_addressed_payment(&next, b"tea"), Ok(()));
    assert!(!record.is_unspent(&sent.commitment()));
}

#[test]
fn a_spending_signature_covers_the_whole_payment() {
    let alice = Mint::new(10_000);
    let seed = alice.seed();
    let (me, bob, carol) = (ReceiverKeys::new(), ReceiverKeys::new(), ReceiverKeys::new());
    let (coin, extra) = (Coin::new(300), Coin::new(200));
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    for coin in &[&coin, &extra] {
        acc.process_hidden_deposit(HiddenDeposit::new(&alice.keypair(), coin, seed)).unwrap();
    }
    let (sent, note) = CoinNote::new(&bob.address(), 300).unwrap();
    let paid = AddressedPayment::with_notes(&[coin], &[sent.clone()], vec![note], &seed).unwrap();
    acc.process_addressed_payment(paid.clone(), seed).unwrap();
    record(acc, &mut ledger);

    // After a restart, bob spends his coin together with one that has no address.
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let (found, key) = paid.coins_for(&bob).pop().unwrap();
    let to = [(carol.address(), 500)];
    let good = AddressedPayment::new(&[found, extra.clone()], &to, &seed).unwrap();
    assert!(good.signatures[0].is_some());
    assert!(good.signatures[1].is_none());

    // Alice knows both secrets, so she can make her own payment and copy bob's signature.
    let mut redirected =
        AddressedPayment::new(&[sent, extra], &[(me.address(), 500)], &seed).unwrap();
    redirected.signatures = good.signatures.clone();
    let mut missing = good.clone();
    missing.signatures[0] = None;
    let mut other_message = good.clone();
    other_message.signatures[0] = Some(key.sign(b"something else"));
    let mut moved = good.clone();
    moved.signatures.swap(0, 1);
    let mut unasked = good.clone();
    unasked.signatures[1] = good.signatures[0];
    for bad in vec![redirected, missing, other_message, moved, unasked] {
        assert!(bad.verify(&seed), "refused for another reason");
        let refused = acc.process_addressed_payment(bad, seed);
        assert_eq!(refused, Err(AccountingError::HiddenCoin(CoinError::NotSignedByOwner)));
    }

    // One place for each input, no more and no less.
    let mut short = good.clone();
    short.signatures.pop();
    let mut long = good.clone();
    long.signatures.push(None);
    for bad in vec![short, long] {
        assert!(!bad.verify(&seed));
        let refused = acc.process_addressed_payment(bad, seed);
        assert_eq!(refused, Err(AccountingError::HiddenCoin(CoinError::InvalidPayment)));
    }

    // None of that got in the way of the real one, and the ledger can be replayed with it.
    assert_eq!(acc.process_addressed_payment(good.clone(), seed), Ok(()));
    record(acc, &mut ledger);
    let ledger: Vec<Entry> = deserialize(&serialize(&ledger).unwrap()).unwrap();
    assert!(verify_slice(&ledger, &seed));
    let acc = Accountant::new_from_entries(ledger, None);
    assert!(acc.hidden_coins.is_unspent(&good.payment.outputs[0].amount));
}

/// Make some receivers with a one-time address each.
fn group(size: usize) -> (Vec<ReceiverKeys>, Vec<OneTimeAddress>) {
    let keys: Vec<_> = (0..size).map(|_| ReceiverKeys::new()).collect();
    let ring = keys.iter().map(|keys| OneTimeAddress::new(&keys.address()).unwrap()).collect();
    (keys, ring)
}

#[test]
fn one_of_a_group_can_sign_without_saying_who() {
    let (keys, ring) = group(4);
    for (keys, to) in keys.iter().zip(&ring) {
        // Whoever signs, the same check passes, and it isn't told who it was.
        let key = keys.key_for(to).unwrap();
        let data = serialize(&RingSignature::new(&key, &ring, b"rent").unwrap()).unwrap();
        let sig: RingSignature = deserialize(&data).unwrap();
        assert!(sig.verify(&ring, b"rent"));

        // The signer's address isn't in there.
        let address = serialize(to).unwrap();
        assert!(address.chunks(32).all(|part| data.windows(32).all(|seen| seen != part)));
    }

    // Someone outside the group can't sign for it, and nobody can sign for an empty one.
    let (others, theirs) = group(1);
    let outsider = others[0].key_for(&theirs[0]).unwrap();
    assert!(RingSignature::new(&outsider, &ring, b"rent").is_none());
    assert!(RingSignature::new(&outsider, &[], b"rent").is_none());

    // A group of one works too, though it hides nothing.
    let alone = RingSignature::new(&outsider, &theirs, b"rent").unwrap();
    assert!(alone.verify(&theirs, b"rent"));
}

#[test]
fn signing_twice_from_a_group_shows() {
    let (keys, ring) = group(3);
    let bob = keys[0].key_for(&ring[0]).unwrap();
    let carol = keys[1].key_for(&ring[1]).unwrap();
    let first = RingSignature::new(&bob, &ring, b"rent").unwrap();

    // Another message and another group, but the same key, so the same image.
    let (_, mut other_ring) = group(2);
    other_ring.push(ring[0]);
    let second = RingSignature::new(&bob, &other_ring, b"food").unwrap();
    assert!(second.verify(&other_ring, b"food"));
    assert_eq!(first.image, second.image);

    // Someone else in the group has another image, and bob can't sign with it.
    let other = RingSignature::new(&carol, &ring, b"rent").unwrap();
    assert!(first.image != other.image);
    let mut swapped = first.clone();
    swapped.image = other.image;
    assert!(!swapped.verify(&ring, b"rent"), "the image was not checked");
}

#[test]
fn a_changed_ring_signature_is_refused() {
    let (keys, ring) = group(3);
    let key = keys[1].key_for(&ring[1]).unwrap();
    let sig = RingSignature::new(&key, &ring, b"rent").unwrap();
    assert!(sig.verify(&ring, b"rent"));

    // It is good for this message and this group only.
    assert!(!sig.verify(&ring, b"food"), "moved to another message");
    let mut changed = ring.clone();
    changed.swap(0, 2);
    assert!(!sig.verify(&changed, b"rent"), "the group was reordered");
    changed = ring.clone();
    changed[2] = group(1).1[0];
    assert!(!sig.verify(&changed, b"rent"), "someone in the group was replaced");
    assert!(!sig.verify(&ring[..2], b"rent"), "someone was left out");
    assert!(!sig.verify(&[], b"rent"));

    // The bytes are the image, the challenge, the number of responses and the responses.
    let data = serialize(&sig).unwrap();
    assert_eq!(data.len(), 32 + 32 + 8 + 3 * 32);
    for position in &[0, 32, 72, 104, 136] {
        let mut changed = data.clone();
        changed[*position] ^= 1;
        let changed: RingSignature = deserialize(&changed).unwrap();
        assert!(!changed.verify(&ring, b"rent"), "byte {} was not checked", position);

        // Bytes that aren't a point or a number are refused without a panic.
        let mut junk = data.clone();
        for byte in &mut junk[*position..*position + 32] {
            *byte = 255;
        }
        let junk: RingSignature = deserialize(&junk).unwrap();
        assert!(!junk.verify(&ring, b"rent"));
    }

    // Without any responses there is nothing to check, and that must not count as a yes.
    let empty: RingSignature = deserialize(&[&data[..64], &[0u8; 8][..]].concat()).unwrap();
    assert!(!empty.verify(&[], b"rent"), "an empty group signed");
    assert!(!empty.verify(&ring, b"rent"));

    // An address that isn't a point can't be in a group.
    changed = ring.clone();
    changed[0] = deserialize(&[255u8; 64]).unwrap();
    assert!(RingSignature::new(&key, &changed, b"rent").is_none());
    assert!(!sig.verify(&changed, b"rent"));
}

#[test]
fn a_purchase_waits_until_the_buyer_is_happy() {
    let alice = Mint::new(1_000);
    let (buyer, seller, stranger) = (alice.keypair(), KeyPair::new(), KeyPair::new());
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Two purchases. The money has left the buyer, but the seller doesn't have it yet.
    let kept = Transaction::new_purchase(&buyer, seller.pubkey(), 300, alice.seed());
    let returned = Transaction::new_purchase(&buyer, seller.pubkey(), 200, alice.seed());
    let (kept_sig, returned_sig) = (kept.sig, returned.sig);
    acc.process_transaction(kept).unwrap();
    acc.process_transaction(returned).unwrap();
    assert_eq!(acc.get_balance(&buyer.pubkey()), Some(500));
    assert_eq!(acc.get_balance(&seller.pubkey()), None);

    // A stranger can't release it, not even by claiming to be the buyer.
    assert_eq!(acc.sign_pending(&stranger, kept_sig), Err(AccountingError::NothingToSign));
    let forged = Signature::clone_from_slice(stranger.sign(&kept_sig).as_ref());
    assert_eq!(
        acc.process_signature(buyer.pubkey(), kept_sig, forged),
        Err(AccountingError::InvalidTransferSignature)
    );
    assert_eq!(acc.get_balance(&seller.pubkey()), None);

    // The purchases are still waiting after a restart.
    record(acc, &mut ledger);
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // The buyer lets the first one go through. The seller gives the second one back.
    acc.sign_pending(&buyer, kept_sig).unwrap();
    assert_eq!(acc.get_balance(&seller.pubkey()), Some(300));
    acc.sign_pending(&seller, returned_sig).unwrap();
    assert_eq!(acc.get_balance(&buyer.pubkey()), Some(700));

    // Each one is settled once.
    assert_eq!(acc.sign_pending(&buyer, kept_sig), Err(AccountingError::NothingToSign));
    assert_eq!(acc.sign_pending(&buyer, returned_sig), Err(AccountingError::NothingToSign));

    // Both decisions are in the ledger, and nothing that was refused is.
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &alice.seed()));
    let is_signature = |event: &&Event| match **event {
        Event::Signature { .. } => true,
        _ => false,
    };
    let signatures = ledger.iter().flat_map(|entry| &entry.events).filter(is_signature);
    assert_eq!(signatures.count(), 2);
    let acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.get_balance(&buyer.pubkey()), Some(700));
    assert_eq!(acc.get_balance(&seller.pubkey()), Some(300));
}

#[test]
fn a_payment_can_need_two_people_to_agree() {
    let alice = Mint::new(1_000);
    let (payer, shop) = (alice.keypair(), KeyPair::new().pubkey());
    let (ann, ben) = (KeyPair::new(), KeyPair::new());
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Two payments. Ann and Ben decide on both, and have until noon.
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);
    let both = (ann.pubkey(), ben.pubkey());
    let agreed = Transaction::new_joint_payment(&payer, both, shop, 300, noon, alice.seed());
    let split = Transaction::new_joint_payment(&payer, both, shop, 200, noon, alice.seed());
    let (agreed_sig, split_sig) = (agreed.sig, split.sig);
    let size = serialize(&Request::Transaction(agreed.clone())).unwrap().len();
    assert!(size <= PACKET_SIZE, "{} bytes don't fit in a packet", size);
    acc.process_transaction(agreed).unwrap();
    acc.process_transaction(split).unwrap();
    assert_eq!(acc.get_balance(&payer.pubkey()), Some(500));

    // One of them is not enough, in either order, and neither can sign for the other.
    acc.sign_pending(&ann, agreed_sig).unwrap();
    acc.sign_pending(&ben, split_sig).unwrap();
    assert_eq!(acc.sign_pending(&ann, agreed_sig), Err(AccountingError::NothingToSign));
    assert_eq!(acc.sign_pending(&payer, agreed_sig), Err(AccountingError::NothingToSign));
    assert_eq!(acc.get_balance(&shop), None);

    // After a restart the first signature still counts, and the second one is enough.
    record(acc, &mut ledger);
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.sign_pending(&ben, agreed_sig).unwrap();
    assert_eq!(acc.get_balance(&shop), Some(300));
    assert_eq!(acc.sign_pending(&ann, agreed_sig), Err(AccountingError::NothingToSign));
    record(acc, &mut ledger);

    // At noon the payment they didn't agree on goes back. Ann is too late.
    let last_id = ledger.last().unwrap().id;
    ledger.push(create_entry(&last_id, 0, vec![Event::new_timestamp(&payer, noon)]));
    assert!(verify_slice(&ledger, &alice.seed()));
    let mut acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.sign_pending(&ann, split_sig), Err(AccountingError::NothingToSign));
    assert_eq!(acc.get_balance(&payer.pubkey()), Some(700));
    assert_eq!(acc.get_balance(&shop), Some(300));

    // One person can't be both of the two.
    let same = (ann.pubkey(), ann.pubkey());
    let alone = Transaction::new_joint_payment(&payer, same, shop, 100, noon, alice.seed());
    assert_eq!(acc.process_transaction(alone), Err(AccountingError::InvalidTransfer));

    // Neither way out can hand over more than was paid in.
    for (paid, refunded) in vec![(101, 100), (100, 101)] {
        let mut plan = Plan::new_joint_payment(both, noon, payer.pubkey(), 100, shop);
        assert!(plan.verify(100));
        if let Plan::Both { ref mut payment, ref mut otherwise, .. } = plan {
            payment.tokens = paid;
            otherwise.1.tokens = refunded;
        }
        assert!(!plan.verify(100), "{} in, but {} or {} out", 100, paid, refunded);
    }
}

/// A short history with one payment in it.
fn payment_history(tokens: i64) -> (Mint, Vec<Entry>) {
    let alice = Mint::new(1_000);
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer(tokens, &alice.keypair(), KeyPair::new().pubkey(), alice.seed()).unwrap();
    record(acc, &mut ledger);
    (alice, ledger)
}

#[test]
fn history_survives_losing_some_of_its_pieces() {
    let (alice, ledger) = payment_history(300);
    let leader = KeyPair::new();

    // Seven pieces, and any four should do. Each one is about a quarter of the history.
    let pieces = split(&ledger, 4, 3, &leader).unwrap();
    assert_eq!(pieces.len(), 7);
    let whole = serialize(&ledger).unwrap().len();
    assert!(pieces.iter().all(|piece| piece.bytes.len() == (whole + 3) / 4));

    // Try every way of losing pieces. The ones that arrive come as bytes, in the wrong order.
    for arrived in 0..1u32 << 7 {
        let mut some: Vec<Piece> = vec![];
        for i in (0..7).rev().filter(|i| arrived & (1 << i) != 0) {
            some.push(deserialize(&serialize(&pieces[i]).unwrap()).unwrap());
        }
        let rebuilt = join(&some, &leader.pubkey());
        if some.len() < 4 {
            assert!(rebuilt.is_none(), "rebuilt from only {} pieces", some.len());
        } else {
            let rebuilt = rebuilt.expect("four pieces were not enough");
            assert_eq!(rebuilt, ledger);
            assert!(verify_slice(&rebuilt, &alice.seed()));
        }
    }

    // The same piece twice is still one piece.
    let mut repeated = pieces[..3].to_vec();
    repeated.push(pieces[0].clone());
    assert!(join(&repeated, &leader.pubkey()).is_none());

    // There have to be real pieces, and no more than 256 in all.
    assert!(split(&ledger, 0, 3, &leader).is_none());
    assert!(split(&ledger, 200, 57, &leader).is_none());
    let most = split(&ledger, 200, 56, &leader).unwrap();
    assert_eq!(join(&most[56..], &leader.pubkey()), Some(ledger));
}

/// The start of a key, a signature or a hidden coin, the way the explorer writes it.
fn short(bytes: &[u8]) -> String {
    bytes[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}

#[test]
fn the_history_can_be_read_in_plain_words() {
    let mint = Mint::new(1_000);
    let (alice, bob, carol) = (mint.keypair(), KeyPair::new(), KeyPair::new());
    let (a, b, c) = (short(&alice.pubkey()), short(&bob.pubkey()), short(&carol.pubkey()));
    let seed = mint.seed();
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);

    let pay = Transaction::new(&alice, bob.pubkey(), 30, seed);
    let buy = Transaction::new_purchase(&alice, bob.pubkey(), 40, seed);
    let both = (bob.pubkey(), carol.pubkey());
    let joint = Transaction::new_joint_payment(&alice, both, carol.pubkey(), 50, noon, seed);
    let coin = Transaction::new_coin(&bob, 7, seed);
    let send = Transaction::new_coin_payment(&bob, coin.sig, carol.pubkey(), 2, seed);
    let sig = Signature::clone_from_slice(alice.sign(&buy.sig).as_ref());
    let sign = Event::Signature { from: alice.pubkey(), tx_sig: buy.sig, sig };
    let (old, new, change) = (Coin::new(60), Coin::new(45), Coin::new(15));
    let deposit = HiddenDeposit::new(&alice, &old, seed);
    let hidden = Event::new_hidden_payment(&[old.clone()], &[new.clone(), change.clone()], seed);
    let name = |coin: &Coin| short(&serialize(&coin.commitment()).unwrap());

    let expected = vec![
        "entry 0: nothing happened".to_string(),
        "entry 1:".to_string(),
        format!("  {} starts with all the money, 1000 threads", a),
        "entry 2:".to_string(),
        format!("  {} pays {} 30 threads", a, b),
        format!(
            "  {} sets 40 threads aside as {}: {} gets 40 threads once {} signs, or {} gets 40 threads once {} signs",
            a, short(&buy.sig), b, a, a, b
        ),
        format!(
            "  {} sets 50 threads aside as {}: {} gets 50 threads once {} and {} sign, \
             or {} gets 50 threads from 2018-03-28 12:00:00 UTC",
            a, short(&joint.sig), c, b, c, a
        ),
        "entry 3: nothing happened".to_string(),
        "entry 4:".to_string(),
        format!("  {} makes a new coin, {}, and has all 7 of it", b, short(&coin.sig)),
        format!("  {} sends {} 2 of the coin {}", b, c, short(&coin.sig)),
        format!("  {} signs for {}", a, short(&buy.sig)),
        format!("  {} says it is 2018-03-28 12:00:00 UTC", a),
        "entry 5:".to_string(),
        format!("  {} turns 60 threads into a hidden coin, {}", a, name(&old)),
        // Neither 45 nor 15 is in here, because the ledger doesn't say.
        format!(
            "  someone turns hidden coins {} into {}, {}, and the amounts are hidden",
            name(&old), name(&new), name(&change)
        ),
    ];

    let mut ledger = mint.create_entries();
    let mut add = |events| {
        let last_id = ledger.last().unwrap().id;
        ledger.push(create_entry(&last_id, 0, events));
    };
    add(vec![Event::Transaction(pay), Event::Transaction(buy), Event::Transaction(joint)]);
    add(vec![]);
    let clock = Event::new_timestamp(&alice, noon);
    add(vec![Event::Transaction(coin), Event::Transaction(send), sign, clock]);
    add(vec![Event::HiddenDeposit(deposit), hidden.unwrap()]);
    assert_eq!(explain(&ledger, &seed), expected);

    // Someone changes a payment afterwards. It is pointed out at that entry and nowhere else.
    if let Event::Transaction(ref mut tr) = ledger[2].events[0] {
        *tr = Transaction::new(&alice, bob.pubkey(), 31, seed);
    }
    let mut changed = expected.clone();
    changed[3] = "entry 2: (this doesn't add up)".to_string();
    changed[4] = format!("  {} pays {} 31 threads", a, b);
    assert_eq!(explain(&ledger, &seed), changed);
}

#[test]
fn a_stranger_cannot_set_the_clock() {
    let alice = Mint::new(1_000);
    let bob = KeyPair::new();
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer_on_date(300, &alice.keypair(), bob.pubkey(), noon, alice.seed()).unwrap();
    record(acc, &mut ledger);

    // Bob can't wait, so he is the first to say that it is noon.
    let last_id = ledger.last().unwrap().id;
    ledger.push(create_entry(&last_id, 0, vec![Event::new_timestamp(&bob, noon)]));
    let acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.get_balance(&bob.pubkey()), None, "bob was believed");
}

#[test]
fn a_payment_arrives_when_its_date_comes() {
    let alice = Mint::new(1_000);
    let bob = KeyPair::new();
    let one = Utc.ymd(2018, 3, 28).and_hms(13, 0, 0);
    let (noon, two) = (one - chrono::Duration::hours(1), one + chrono::Duration::hours(1));
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer_on_date(300, &alice.keypair(), bob.pubkey(), one, alice.seed()).unwrap();
    acc.transfer_on_date(200, &alice.keypair(), bob.pubkey(), two, alice.seed()).unwrap();

    let tell = |acc: &mut Accountant, clock: &KeyPair, dt| {
        match Event::new_timestamp(clock, dt) {
            Event::Timestamp { from, dt, sig } => acc.process_timestamp(from, dt, sig),
            _ => unreachable!(),
        }
    };

    // It's too early at noon. Bob can't hurry it along, not even in Alice's name.
    tell(&mut acc, &alice.keypair(), noon).unwrap();
    assert_eq!(tell(&mut acc, &bob, two), Err(AccountingError::UntrustedClock));
    if let Event::Timestamp { sig, .. } = Event::new_timestamp(&bob, two) {
        let forged = acc.process_timestamp(alice.pubkey(), two, sig);
        assert_eq!(forged, Err(AccountingError::InvalidTransferSignature));
    }
    assert_eq!(acc.get_balance(&bob.pubkey()), None);

    // At one the first payment arrives, and the second keeps waiting. Time doesn't go back.
    tell(&mut acc, &alice.keypair(), one).unwrap();
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(300));
    assert_eq!(tell(&mut acc, &alice.keypair(), one), Err(AccountingError::OldTime));
    assert_eq!(tell(&mut acc, &alice.keypair(), noon), Err(AccountingError::OldTime));

    // The two readings that counted are in the ledger, and nothing that was refused is.
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &alice.seed()));
    let is_time = |event: &&Event| match **event {
        Event::Timestamp { .. } => true,
        _ => false,
    };
    let readings = ledger.iter().flat_map(|entry| &entry.events).filter(is_time);
    assert_eq!(readings.count(), 2);

    // After a restart the clock carries on from there, and the second payment still arrives.
    let mut acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(300));
    assert_eq!(tell(&mut acc, &alice.keypair(), one), Err(AccountingError::OldTime));
    tell(&mut acc, &alice.keypair(), two).unwrap();
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(500));
    assert_eq!(acc.get_balance(&alice.pubkey()), Some(500));
}

/// A history with payments of 1, 2, 3 and so on in it, at most seven to an entry.
fn many_payments(count: i64) -> (Vec<Entry>, Vec<Event>) {
    let (alice, bob) = (KeyPair::new(), KeyPair::new().pubkey());
    let mut last_id = Hash::default();
    let pay = |n| Event::Transaction(Transaction::new(&alice, bob, n, last_id));
    let events: Vec<_> = (1..count + 1).map(pay).collect();
    let mut ledger = vec![];
    for some in events.chunks(7) {
        ledger.push(create_entry(&last_id, 0, some.to_vec()));
        last_id = ledger.last().unwrap().id;
    }
    (ledger, events)
}

#[test]
fn a_small_receipt_shows_that_a_payment_happened() {
    let (ledger, events) = many_payments(1_000);
    let root = history_root(&ledger).unwrap();

    // Bob gets a receipt for payment 700. It is tiny next to the history.
    let receipt = Receipt::new(&ledger, &events[699]).unwrap();
    let bytes = serialize(&receipt).unwrap();
    let whole = serialize(&ledger).unwrap().len();
    assert!(bytes.len() * 200 < whole, "{} bytes out of {}", bytes.len(), whole);

    // Whoever he shows it to needs the root, and none of the history.
    let shown: Receipt = deserialize(&bytes).unwrap();
    assert!(shown.verify(&root));
    assert_eq!(shown.event, events[699]);

    // It doesn't work for another payment, even a real one, or for another history.
    let mut changed = shown.clone();
    changed.event = events[698].clone();
    assert!(!changed.verify(&root), "moved to another payment");
    let (other_ledger, other_events) = many_payments(1_000);
    assert!(!shown.verify(&history_root(&other_ledger).unwrap()));
    assert!(Receipt::new(&ledger, &other_events[699]).is_none(), "it never happened");

    // Every part of the path counts.
    for i in 0..shown.path.len() {
        let mut changed = shown.clone();
        changed.path.remove(i);
        assert!(!changed.verify(&root), "step {} was not checked", i);
    }
}

#[test]
fn every_payment_can_have_a_receipt() {
    // Try many sizes, because most of them don't split evenly into pairs.
    let mut roots = vec![];
    for count in 1..18 {
        let (mut ledger, events) = many_payments(count);
        let root = history_root(&ledger).unwrap();
        for event in &events {
            let receipt = Receipt::new(&ledger, event).unwrap();
            assert!(receipt.verify(&root), "no good receipt in a history of {}", count);
        }

        // Repeating the last payment gives another root, and so does leaving it out.
        ledger.last_mut().unwrap().events.push(events.last().unwrap().clone());
        assert!(history_root(&ledger).unwrap() != root);
        ledger.last_mut().unwrap().events.truncate((count as usize - 1) % 7);
        assert!(history_root(&ledger) != Some(root));
        roots.push(root);
    }

    // With nothing in the history there is no root.
    assert!(history_root(&[]).is_none());
    assert!(history_root(&next_ticks(&Hash::default(), 1, 3)).is_none());
}

#[test]
fn a_coin_can_be_traded_without_trusting_anyone() {
    let mint = Mint::new(1_000);
    let (alice, bob, carol) = (mint.keypair(), KeyPair::new(), KeyPair::new());
    let (a, b, c) = (alice.pubkey(), bob.pubkey(), carol.pubkey());
    let seed = mint.seed();
    let mut ledger = mint.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer(100, &alice, c, seed).unwrap();

    // Bob makes 50 of a coin and offers 20 of them for 300. They are set aside.
    let coin = Transaction::new_coin(&bob, 50, seed);
    let id = coin.sig;
    acc.process_transaction(coin).unwrap();
    let offer = Transaction::new_offer(&bob, id, 20, 300, seed);
    let offer_id = offer.sig;
    acc.process_transaction(offer).unwrap();
    assert_eq!(acc.coins.balance(&id, &b), 30);
    let too_many = Transaction::new_offer(&bob, id, 31, 1, seed);
    assert_eq!(acc.process_transaction(too_many), Err(AccountingError::InsufficientFunds));

    // The offer is still open after a restart.
    record(acc, &mut ledger);
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Carol doesn't have 300, and offering less doesn't work. Neither does taking it back
    // when it isn't hers. Nothing moves.
    let poor = Transaction::new_offer_payment(&carol, offer_id, 300, seed);
    assert_eq!(acc.process_transaction(poor), Err(AccountingError::InsufficientFunds));
    for price in vec![100, 1] {
        let low = Transaction::new_offer_payment(&carol, offer_id, price, seed);
        assert_eq!(acc.process_transaction(low), Err(AccountingError::NoSuchOffer));
    }
    let free = Transaction::new_offer_payment(&carol, offer_id, 0, seed);
    assert_eq!(acc.process_transaction(free), Err(AccountingError::InvalidTransfer));
    let steal = Transaction::new_offer_withdrawal(&carol, offer_id, seed);
    assert_eq!(acc.process_transaction(steal), Err(AccountingError::NoSuchOffer));
    assert_eq!(acc.get_balance(&c), Some(100));
    assert_eq!(acc.coins.balance(&id, &c), 0);

    // Alice pays the price. Both sides move at once, and only once.
    let buy = Transaction::new_offer_payment(&alice, offer_id, 300, seed);
    acc.process_transaction(buy).unwrap();
    let check = |acc: &Accountant| {
        assert_eq!(acc.get_balance(&a), Some(600));
        assert_eq!(acc.get_balance(&b), Some(300));
        assert_eq!(acc.coins.balance(&id, &a), 20);
        assert_eq!(acc.coins.balance(&id, &b), 30);
    };
    check(&acc);
    let again = Transaction::new_offer_payment(&alice, offer_id, 300, ledger[0].id);
    assert_eq!(acc.process_transaction(again), Err(AccountingError::InvalidTransferSignature));
    let again = Transaction::new_offer_payment(&alice, offer_id, 300, hash(&seed));
    assert_eq!(acc.process_transaction(again), Err(AccountingError::NoSuchOffer));
    check(&acc);

    // Bob changes his mind about a second offer, and gets those coins back.
    let second = Transaction::new_offer(&bob, id, 5, 10, seed);
    let second_id = second.sig;
    acc.process_transaction(second).unwrap();
    assert_eq!(acc.coins.balance(&id, &b), 25);
    acc.process_transaction(Transaction::new_offer_withdrawal(&bob, second_id, seed)).unwrap();
    let late = Transaction::new_offer_payment(&alice, second_id, 10, seed);
    assert_eq!(acc.process_transaction(late), Err(AccountingError::NoSuchOffer));
    check(&acc);

    // An offer has to be for something, and ask for something.
    for (amount, price) in vec![(0, 10), (5, 0), (5, -10)] {
        let empty = Transaction::new_offer(&bob, id, amount, price, seed);
        assert_eq!(acc.process_transaction(empty), Err(AccountingError::InvalidTransfer));
    }

    // It is all in the ledger, and it can be read there.
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &seed));
    let story = explain(&ledger, &seed).join("\n");
    let offer_name = short(&offer_id);
    for line in vec![
        format!("{} offers 20 of the coin {} for 300 threads, as {}", short(&b), short(&id), offer_name),
        format!("{} pays 300 threads for the offer {}", short(&a), offer_name),
        format!("{} takes back the offer {}", short(&b), short(&second_id)),
    ] {
        assert!(story.contains(&line), "{} is missing from:\n{}", line, story);
    }
    check(&Accountant::new_from_entries(ledger, None));
}

/// Let each machine check `history` and sign a vote for it, with a tower that is still empty.
fn vote_all(machines: &[KeyPair], history: &[Entry]) -> Vec<SignedVote> {
    let vote = |key| SignedVote::new(&mut Tower::new(Hash::default(), 1), key, history).unwrap();
    machines.iter().map(vote).collect()
}

#[test]
fn a_receipt_can_be_trusted_when_enough_machines_agree() {
    let machines: Vec<_> = (0..4).map(|_| KeyPair::new()).collect();
    let owners = machines.iter().map(|key| key.pubkey());
    let stakes = owners.zip(vec![400, 300, 200, 100]).collect();
    let (ledger, events) = many_payments(20);
    let votes = vote_all(&machines, &ledger);

    // Bob's wallet has no history. It knows the stakes, and gets some votes and a receipt.
    let receipt = Receipt::new(&ledger, &events[12]).unwrap();
    let votes: Vec<SignedVote> = deserialize(&serialize(&votes).unwrap()).unwrap();
    let decision = agreed(&votes, &stakes).unwrap();
    assert_eq!(decision.id, ledger.last().unwrap().id);
    assert!(receipt.verify(&decision.root.unwrap()));

    // It takes more than two thirds of the stake, however many machines that is.
    assert!(agreed(&votes[..2], &stakes).is_some(), "700 out of 1000");
    assert!(agreed(&votes[1..], &stakes).is_none(), "600 out of 1000");
    let equal = machines[..3].iter().map(|key| (key.pubkey(), 1)).collect();
    assert!(agreed(&votes[..2], &equal).is_none(), "exactly two thirds");
    assert!(agreed(&votes[..3], &equal).is_some());
    assert!(agreed(&[], &stakes).is_none());

    // Voting twice counts once, and so does voting without a stake: not at all.
    let repeated = vec![votes[0].clone(), votes[0].clone(), votes[0].clone()];
    assert!(agreed(&repeated, &stakes).is_none());
    let strangers: Vec<_> = (0..9).map(|_| KeyPair::new()).collect();
    assert!(agreed(&vote_all(&strangers, &ledger), &stakes).is_none());

    // A vote can't be changed or cast in someone else's name.
    for change in 0..4 {
        let mut forged = votes[..2].to_vec();
        match change {
            0 => forged[1] = SignedVote { voter: votes[1].voter, ..votes[3].clone() },
            1 => forged.iter_mut().for_each(|vote| vote.slot += 1),
            2 => forged.iter_mut().for_each(|vote| vote.id = Hash::default()),
            _ => forged.iter_mut().for_each(|vote| vote.root = Some(Hash::default())),
        }
        assert!(agreed(&forged, &stakes).is_none(), "change {} was not noticed", change);
    }
}

#[test]
fn machines_that_disagree_decide_nothing() {
    let machines: Vec<_> = (0..4).map(|_| KeyPair::new()).collect();
    let stakes = machines.iter().map(|key| (key.pubkey(), 100)).collect();
    let (ledger, _) = many_payments(20);
    let (other, _) = many_payments(20);

    // Half vote for each history. Then a third machine joins one side.
    let mut votes = vote_all(&machines[..2], &ledger);
    votes.extend(vote_all(&machines[2..], &other));
    assert!(agreed(&votes, &stakes).is_none());
    votes.extend(vote_all(&machines[2..3], &ledger));
    assert_eq!(agreed(&votes, &stakes).unwrap().id, ledger.last().unwrap().id);

    // If so many vote for both that each has enough, neither can be believed.
    votes.extend(vote_all(&machines[1..2], &other));
    assert!(agreed(&votes, &stakes).is_none());

    // An honest voter goes through its tower, which refuses to sign for the other side.
    let mut tower = Tower::new(Hash::default(), 1);
    let first = SignedVote::new(&mut tower, &machines[0], &ledger[..1]).unwrap();
    let refused = SignedVote::new(&mut tower, &machines[0], &other[..2]);
    assert_eq!(refused, Err(VoteError::LockedOut { until: 3 }));

    // It can go on with the first history, and the decision that is furthest along counts.
    let second = SignedVote::new(&mut tower, &machines[0], &ledger).unwrap();
    let alone = vec![(machines[0].pubkey(), 100)].into_iter().collect();
    let votes = [second.clone(), first];
    assert_eq!(agreed(&votes, &alone), Some(&second));
}

/// Work out whose turn it is from nothing but a copy of the history.
fn schedule_from(ledger: &[Entry]) -> LeaderSchedule {
    let acc = Accountant::new_from_entries(ledger.to_vec(), None);
    LeaderSchedule::new(&acc.balances, ledger.last().unwrap().id).unwrap()
}

#[test]
fn machines_take_turns_writing_the_history() {
    // Alice ends up with 600, Bob with 300 and Carol with 100.
    let alice = Mint::new(1_000);
    let machines = vec![alice.keypair(), KeyPair::new(), KeyPair::new()];
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer(300, &machines[0], machines[1].pubkey(), alice.seed()).unwrap();
    acc.transfer(100, &machines[0], machines[2].pubkey(), alice.seed()).unwrap();
    record(acc, &mut ledger);

    // Each machine has its own copy of the history, and works out the turns by itself.
    let mut copies = vec![ledger.clone(), ledger.clone(), ledger.clone()];
    let schedules: Vec<_> = copies.iter().map(|copy| schedule_from(copy)).collect();
    let shop = KeyPair::new().pubkey();
    for turn in 0..12 {
        let leader = schedules[0].leader(turn);
        assert!(schedules.iter().all(|schedule| schedule.leader(turn) == leader));
        let writer = machines.iter().position(|key| key.pubkey() == leader).unwrap();

        // The leader adds a payment to its copy and cuts up what is new.
        let (old_len, last_id) = (ledger.len(), ledger.last().unwrap().id);
        let mut acc = Accountant::new_from_entries(copies[writer].clone(), None);
        acc.transfer(1, &machines[0], shop, last_id).unwrap();
        record(acc, &mut ledger);
        let pieces = split(&ledger[old_len..], 2, 2, &machines[writer]).unwrap();

        // Two pieces get lost, and everyone still has the same history afterwards.
        for (copy, schedule) in copies.iter_mut().zip(&schedules) {
            let new = join(&pieces[2..], &schedule.leader(turn)).unwrap();
            assert!(verify_slice(&new, &last_id));
            copy.extend(new);
            assert!(*copy == ledger);
        }

        // The same entries from someone whose turn it isn't are left out.
        let impatient = &machines[(writer + 1) % 3];
        let pieces = split(&ledger[old_len..], 2, 2, impatient).unwrap();
        assert!(join(&pieces, &leader).is_none(), "someone wrote out of turn");
    }
    let acc = Accountant::new_from_entries(copies.remove(2), None);
    assert_eq!(acc.get_balance(&shop), Some(12));
}

#[test]
fn turns_are_shared_out_by_stake() {
    let keys: Vec<_> = (0..5).map(|_| KeyPair::new().pubkey()).collect();
    let stakes = vec![600, 300, 100, 0, -50];
    let balances = keys.iter().cloned().zip(stakes).collect();
    let schedule = LeaderSchedule::new(&balances, hash(b"monday")).unwrap();

    // Out of 10,000 turns, each gets close to their share. Without a stake there are none.
    let count = |key| (0..10_000).filter(|turn| schedule.leader(*turn) == key).count() as i64;
    for (key, expected) in keys.iter().zip(vec![6_000, 3_000, 1_000, 0, 0]) {
        let turns = count(*key);
        let allowed = if expected == 0 { 0 } else { 400 };
        assert!((turns - expected).abs() <= allowed, "{} instead of {}", turns, expected);
    }

    // Another starting hash gives other turns.
    let tuesday = LeaderSchedule::new(&balances, hash(b"tuesday")).unwrap();
    assert!((0..1_000).any(|turn| schedule.leader(turn) != tuesday.leader(turn)));

    // Very large stakes don't overflow, and with nobody to choose there is no schedule.
    let huge = keys.iter().map(|key| (*key, i64::max_value())).collect();
    let huge = LeaderSchedule::new(&huge, hash(b"monday")).unwrap();
    assert!((0..100).all(|turn| keys.contains(&huge.leader(turn))));
    let broke = keys.iter().map(|key| (*key, 0)).collect();
    assert!(LeaderSchedule::new(&broke, hash(b"monday")).is_none());
}

#[test]
fn a_forged_piece_does_not_spoil_the_history() {
    let (_, ledger) = payment_history(300);
    let (_, other_ledger) = payment_history(400);
    let (leader, stranger) = (KeyPair::new(), KeyPair::new());
    let pieces = split(&ledger, 4, 3, &leader).unwrap();
    let forged = split(&other_ledger, 4, 3, &stranger).unwrap();
    let other = split(&other_ledger, 4, 3, &leader).unwrap();

    // One damaged, one relabelled and one from a stranger, all ahead of the good ones.
    let mut mixed = vec![pieces[0].clone(), pieces[1].clone(), forged[2].clone()];
    mixed[0].bytes[5] ^= 1;
    mixed[1].index = 6;
    mixed.extend_from_slice(&pieces[3..6]);
    assert!(join(&mixed, &leader.pubkey()).is_none(), "a bad piece was counted");
    mixed.push(pieces[6].clone());
    assert_eq!(join(&mixed, &leader.pubkey()), Some(ledger.clone()));

    // The leader's own pieces of another history are left out too.
    let mut two = pieces[..3].to_vec();
    two.push(other[3].clone());
    assert!(join(&two, &leader.pubkey()).is_none(), "two histories were mixed");
    two.push(pieces[4].clone());
    assert_eq!(join(&two, &leader.pubkey()), Some(ledger));

    // A leader can sign nonsense. It is refused without a panic.
    for change in 0..4 {
        let mut nonsense = pieces[..4].to_vec();
        for piece in &mut nonsense {
            match change {
                0 => piece.needed = 0,
                1 => piece.len = u64::max_value(),
                2 => piece.bytes.clear(),
                _ => piece.bytes[0] ^= 1,
            }
            piece.sign(&leader);
        }
        assert!(join(&nonsense, &leader.pubkey()).is_none());
    }
}

/// Continue a history with something only this branch has, then with empty slots of ten hashes.
fn branch(shared: &[Entry], slots: usize) -> Vec<Entry> {
    let mut history = shared.to_vec();
    let event = Event::new_timestamp(&KeyPair::new(), Utc::now());
    let first = create_entry(&shared.last().unwrap().id, 0, vec![event]);
    let ticks = next_ticks(&first.id, 10, slots);
    history.push(first);
    history.extend(ticks);
    history
}

#[test]
fn a_voter_has_to_wait_before_switching_histories() {
    let zero = Hash::default();
    let shared = next_ticks(&zero, 10, 2);
    let (left, right) = (branch(&shared, 10), branch(&shared, 10));
    // Entries 0 and 1 are shared and entry 2 is the event, so slot n ends at entry n for n > 2.
    let until = |history: &[Entry], slot: usize| history[..slot + 1].to_vec();

    // One vote for the left holds through slot 5. After that the voter may switch.
    let mut voter = Tower::new(zero, 10);
    assert_eq!(voter.vote(&until(&left, 3)).unwrap().slot, 3);
    let refused = Err(VoteError::LockedOut { until: 5 });
    assert_eq!(voter.vote(&until(&right, 5)), refused);
    assert_eq!(voter.vote(&until(&right, 6)).unwrap().slot, 6);

    // Three votes in a row for the left hold it through slot 11.
    let mut voter = Tower::new(zero, 10);
    voter.vote(&shared).unwrap();
    for slot in 3..6 {
        voter.vote(&until(&left, slot)).unwrap();
    }
    let before = voter.clone();
    let refused = Err(VoteError::LockedOut { until: 11 });
    assert_eq!(voter.vote(&until(&right, 6)), refused);
    assert_eq!(voter.vote(&until(&right, 11)), refused);
    assert_eq!(voter, before, "a refused vote left something behind");

    // Staying is always allowed, and switching is too once the wait is over.
    let mut loyal = voter.clone();
    loyal.vote(&until(&left, 6)).unwrap();
    assert_eq!(voter.vote(&until(&right, 12)).unwrap().slot, 12);

    // The vote for the shared part was never in conflict, so it is still there.
    let slots: Vec<u64> = voter.votes().iter().map(|vote| vote.slot).collect();
    assert_eq!(slots, vec![2, 12]);
}

#[test]
fn a_voter_refuses_a_history_that_does_not_add_up() {
    let zero = Hash::default();
    let history = next_ticks(&zero, 10, 4);
    let mut voter = Tower::new(zero, 10);
    voter.vote(&history[..3]).unwrap();
    let before = voter.clone();

    // Claiming more hashes than were done would make the wait look over.
    let mut hurried = history.clone();
    hurried[3].num_hashes = 1_000;
    assert_eq!(voter.vote(&hurried), Err(VoteError::BadHistory));
    assert_eq!(voter.vote(&history[1..]), Err(VoteError::BadHistory));
    assert_eq!(voter.vote(&[]), Err(VoteError::BadHistory));

    // The same slot can't be voted on twice, and there is no voting backwards.
    assert_eq!(voter.vote(&history[..3]), Err(VoteError::NotNewer));
    assert_eq!(voter.vote(&history[..2]), Err(VoteError::NotNewer));
    assert_eq!(voter, before);
    voter.vote(&history).unwrap();
}

#[test]
fn a_vote_becomes_permanent_after_enough_votes_on_top() {
    let zero = Hash::default();
    let history = next_ticks(&zero, 10, 33);
    let mut voter = Tower::new(zero, 10);
    for len in 1..32 {
        voter.vote(&history[..len]).unwrap();
        assert!(voter.settled().is_none());
    }
    voter.vote(&history[..32]).unwrap();
    assert_eq!(voter.settled().unwrap().slot, 1);
    assert_eq!(voter.votes().len(), 31);

    // A history without the settled vote is refused, whatever its length.
    let other = branch(&next_ticks(&zero, 5, 1), 40);
    assert_eq!(voter.vote(&other), Err(VoteError::Settled));
    voter.vote(&history).unwrap();
    assert_eq!(voter.settled().unwrap().slot, 2);
}

#[test]
fn anyone_can_make_a_coin_and_send_it() {
    let alice = Mint::new(1_000);
    let (bob, carol) = (KeyPair::new(), KeyPair::new());
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Bob has no money here at all, and makes two coins. Only the signature tells them apart.
    let make = Transaction::new_coin(&bob, 100, alice.seed());
    let make_other = Transaction::new_coin(&bob, 7, alice.seed());
    let (coin, other) = (make.sig, make_other.sig);
    acc.process_transaction(make).unwrap();
    acc.process_transaction(make_other).unwrap();
    assert_eq!(acc.coins.balance(&coin, &bob.pubkey()), 100);

    // A coin payment travels like any other request.
    let send = Transaction::new_coin_payment(&bob, coin, carol.pubkey(), 30, alice.seed());
    let data = serialize(&Request::Transaction(send)).unwrap();
    assert!(data.len() <= PACKET_SIZE);
    match deserialize(&data).unwrap() {
        Request::Transaction(send) => acc.process_transaction(send).unwrap(),
        _ => panic!("not a transaction"),
    }

    // Carol can pass it on, and sending it to yourself makes no more of it.
    let back = Transaction::new_coin_payment(&carol, coin, bob.pubkey(), 10, alice.seed());
    acc.process_transaction(back).unwrap();
    let to_self = Transaction::new_coin_payment(&carol, coin, carol.pubkey(), 20, alice.seed());
    acc.process_transaction(to_self).unwrap();

    // Someone who only has the ledger works out the same balances.
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &alice.seed()));
    let acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.coins.balance(&coin, &bob.pubkey()), 80);
    assert_eq!(acc.coins.balance(&coin, &carol.pubkey()), 20);
    assert_eq!(acc.coins.balance(&other, &bob.pubkey()), 7);
    assert_eq!(acc.coins.balance(&other, &carol.pubkey()), 0);
    assert_eq!(acc.get_balance(&alice.pubkey()), Some(1_000));
    assert_eq!(acc.get_balance(&carol.pubkey()), None);
}

#[test]
fn a_coin_cannot_be_made_up_or_overspent() {
    let alice = Mint::new(1_000);
    let (bob, thief) = (KeyPair::new(), KeyPair::new());
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let make = Transaction::new_coin(&bob, 100, alice.seed());
    let coin = make.sig;
    acc.process_transaction(make.clone()).unwrap();
    let send = Transaction::new_coin_payment(&bob, coin, thief.pubkey(), 10, alice.seed());
    acc.process_transaction(send.clone()).unwrap();

    // Making the same coin again or taking the same payment twice is refused.
    let repeated = Err(AccountingError::InvalidTransferSignature);
    assert_eq!(acc.process_transaction(make), repeated);
    assert_eq!(acc.process_transaction(send.clone()), repeated);

    // Holding ten doesn't let you send eleven, and holding this coin doesn't give you another.
    let unknown = Signature::default();
    for &(coin, amount) in &[(coin, 11), (coin, u64::max_value()), (unknown, 1)] {
        let bad = Transaction::new_coin_payment(&thief, coin, thief.pubkey(), amount, alice.seed());
        assert_eq!(acc.process_transaction(bad), Err(AccountingError::InsufficientFunds));
    }

    // Nor does changing a signed payment, sending nothing, or making a coin with none of it.
    let invalid = Err(AccountingError::InvalidTransfer);
    let mut changed = send;
    changed.plan = Plan::Coin(CoinAction::Send { coin, amount: 90, to: thief.pubkey() });
    assert_eq!(acc.process_transaction(changed), invalid);
    let nothing = Transaction::new_coin_payment(&bob, coin, thief.pubkey(), 0, alice.seed());
    assert_eq!(acc.process_transaction(nothing), invalid);
    let empty = Transaction::new_coin(&bob, 0, alice.seed());
    assert_eq!(acc.process_transaction(empty), invalid);

    // Ordinary money can't be attached to a coin, where it would just disappear.
    let mut attached = Transaction::new_coin(&alice.keypair(), 5, alice.seed());
    attached.tokens = 50;
    attached.sign(&alice.keypair());
    assert_eq!(acc.process_transaction(attached), invalid);

    assert_eq!(acc.coins.balance(&coin, &bob.pubkey()), 90);
    assert_eq!(acc.coins.balance(&coin, &thief.pubkey()), 10);
    assert_eq!(acc.get_balance(&alice.pubkey()), Some(1_000));

    // A payment that was refused for lack of coins can be tried again once they are there.
    let early = Transaction::new_coin_payment(&thief, coin, bob.pubkey(), 15, alice.seed());
    let refused = acc.process_transaction(early.clone());
    assert_eq!(refused, Err(AccountingError::InsufficientFunds));
    let more = Transaction::new_coin_payment(&bob, coin, thief.pubkey(), 5, alice.seed());
    acc.process_transaction(more).unwrap();
    assert_eq!(acc.process_transaction(early), Ok(()));

    // Only the four good ones were written down.
    record(acc, &mut ledger);
    assert_eq!(ledger.iter().skip(2).map(|entry| entry.events.len()).sum::<usize>(), 4);
}

#[test]
fn a_batch_gives_the_same_answers_as_one_at_a_time() {
    let alice = Mint::new(1_000);
    let (bob, carol) = (KeyPair::new(), KeyPair::new());
    let pay = |from: &KeyPair, to: &KeyPair, tokens| {
        Transaction::new(from, to.pubkey(), tokens, alice.seed())
    };
    let ask = |key: &KeyPair| Request::GetBalance { key: key.pubkey() };

    // Bob spends money that only reached him earlier in the same batch, with questions between.
    let first = pay(&alice.keypair(), &bob, 100);
    let mut forged = pay(&alice.keypair(), &carol, 500);
    forged.from = bob.pubkey();
    let mut requests = vec![
        ask(&bob),
        Request::Transaction(pay(&bob, &carol, 60)), // too early, bob has nothing yet
        Request::Transaction(first.clone()),
        ask(&bob),
        Request::Transaction(forged),
        Request::Transaction(pay(&bob, &carol, 70)),
        Request::Transaction(pay(&bob, &carol, 40)), // only thirty left
        Request::Transaction(first),                 // the same payment again
        ask(&bob),
        ask(&carol),
    ];
    // Enough payments to be shared out between threads, and every third one is forged.
    // Each builds on a different hash, or they would all be one payment sent 300 times.
    let mut last_id = alice.seed();
    for i in 0..300 {
        last_id = hash(&last_id);
        let mut payment = Transaction::new(&alice.keypair(), carol.pubkey(), 1, last_id);
        if i % 3 == 0 {
            payment.tokens = 2;
        }
        requests.push(Request::Transaction(payment));
    }
    requests.push(ask(&carol));
    requests.push(ask(&alice.keypair()));

    let answers = |responses: Vec<Option<Response>>| -> Vec<Option<i64>> {
        let balance = |response| match response {
            Response::Balance { val, .. } => val,
            _ => panic!("not a balance"),
        };
        responses.into_iter().filter_map(|response| response.map(&balance)).collect()
    };
    let copy: Vec<Request> = deserialize(&serialize(&requests).unwrap()).unwrap();
    let count = requests.len();

    let mut single = AccountantSkel::new(Accountant::new(&alice, None), sink());
    let one_by_one = copy.into_iter().map(|request| single.process_request(request)).collect();
    let mut batched = AccountantSkel::new(Accountant::new(&alice, None), sink());
    let together = batched.process_requests(requests);

    // One place for every request, so each answer can go back to whoever asked.
    assert_eq!(together.len(), count);
    assert!(together[0].is_some() && together[1].is_none() && together[3].is_some());
    let together = answers(together);
    assert_eq!(together, vec![None, Some(100), Some(30), Some(70), Some(270), Some(700)]);
    assert_eq!(together, answers(one_by_one));

    // Both wrote down the same payments in the same order.
    let events = |skel: AccountantSkel<_>| -> Vec<Event> {
        let mut ledger = vec![];
        record(skel.acc, &mut ledger);
        ledger.into_iter().flat_map(|entry| entry.events).collect()
    };
    let written = events(batched);
    assert_eq!(written.len(), 202);
    assert_eq!(written, events(single));
}

#[test]
fn a_busy_server_is_given_time_to_answer() {
    let (alice, addr) = (Mint::new(1_000), "127.0.0.1:9104");
    let skel = AccountantSkel::new(Accountant::new(&alice, Some(30)), sink());
    let skel = Arc::new(Mutex::new(skel));
    let exit = Arc::new(AtomicBool::new(false));
    let _threads = AccountantSkel::serve(skel.clone(), addr, exit.clone()).unwrap();
    let bob = KeyPair::new().pubkey();
    let ids = (0..100).map(|i: i32| hash(&serialize(&i).unwrap()));
    let payments: Vec<_> =
        ids.map(|id| Transaction::new(&alice.keypair(), bob, 1, id)).collect();

    // Hold on to the accounts, so that the server can't do anything for a while.
    let (sender, receiver) = channel();
    let busy = skel.clone();
    let holder = spawn(move || {
        let _held = busy.lock().unwrap();
        sender.send(()).unwrap();
        sleep(Duration::from_secs(8));
    });
    receiver.recv().unwrap();

    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let stub = AccountantStub::new(addr, socket, TcpStream::connect(addr).unwrap());
    let gave_up = stub.transfer_all(&payments).unwrap();
    assert_eq!(gave_up.len(), 0, "gave up on payments that were only waiting");
    holder.join().unwrap();
    assert_eq!(skel.lock().unwrap().acc.get_balance(&bob), Some(100));
    exit.store(true, Ordering::Relaxed);
}

#[test]
fn a_server_that_is_gone_is_not_waited_for_forever() {
    // Something has this address, but it never answers.
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (alice, bob) = (KeyPair::new(), KeyPair::new().pubkey());
    let ids = (0..100).map(|i: i32| hash(&serialize(&i).unwrap()));
    let payments: Vec<_> = ids.map(|id| Transaction::new(&alice, bob, 1, id)).collect();

    let addr = silent.local_addr().unwrap().to_string();
    let stub = AccountantStub::new(&addr, UdpSocket::bind("127.0.0.1:0").unwrap(), stream);
    let start = Instant::now();
    let gave_up = stub.transfer_all(&payments).unwrap();
    // It names every payment, also the ones that it never got around to.
    assert_eq!(gave_up, payments.iter().map(|tr| tr.sig).collect::<Vec<_>>());
    assert!(start.elapsed() < Duration::from_secs(60));
}

/// A connection that loses about a third of all messages, in both directions. Returns its
/// address. The losses follow no rhythm, or the same answer could get lost every time.
fn lossy_connection(client: &UdpSocket, server: &'static str) -> String {
    let middle = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = middle.local_addr().unwrap().to_string();
    let client = client.local_addr().unwrap();
    spawn(move || {
        let mut buf = [0u8; 2048];
        let mut dice = Hash::default();
        while let Ok((n, from)) = middle.recv_from(&mut buf) {
            dice = hash(&dice);
            if dice[0] % 3 == 0 {
                continue;
            }
            if from == client {
                middle.send_to(&buf[..n], server).unwrap();
            } else {
                middle.send_to(&buf[..n], client).unwrap();
            }
        }
    });
    addr
}

#[test]
fn lost_payments_are_sent_again() {
    let (alice, addr) = (Mint::new(1_000), "127.0.0.1:9102");
    let (client, exit) = serve(&alice, addr);
    let bob = KeyPair::new();
    let mut last_id = alice.seed();
    let mut payments = vec![];
    for _ in 0..200 {
        last_id = hash(&last_id);
        payments.push(Transaction::new(&alice.keypair(), bob.pubkey(), 1, last_id));
    }
    // One that can never go through. Bob doesn't have that much.
    let refused = Transaction::new(&bob, alice.pubkey(), 5_000, last_id);
    payments.insert(100, refused.clone());

    let timeout = client.read_timeout().unwrap();
    let connection = lossy_connection(&client, addr);
    let stream = TcpStream::connect(addr).unwrap();
    let mut stub = AccountantStub::new(&connection, client, stream);
    let not_accepted = stub.transfer_all(&payments).unwrap();
    assert!(not_accepted == vec![refused.sig], "gave up on {}", not_accepted.len());
    assert_eq!(stub.socket.read_timeout().unwrap(), timeout);

    // Ask over a good connection. Each payment counted, and none of them counted twice.
    stub.addr = addr.to_string();
    stub.socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    stub.socket.set_read_timeout(timeout).unwrap();
    assert_eq!(stub.get_balance(&bob.pubkey()).unwrap(), Some(200));
    assert_eq!(stub.get_balance(&alice.pubkey()).unwrap(), Some(800));
    exit.store(true, Ordering::Relaxed);
}

/// The highest bid stays in the program, and whoever was outbid gets their money back.
/// The first memory slot is the best bid so far and the second is who made it.
fn auction() -> Vec<Op> {
    vec![
        Op::Load(0),
        Op::Paid,
        Op::Less,
        Op::Require, // the new bid has to be higher
        Op::Load(0),
        Op::Push(Value::Number(0)),
        Op::Equal,
        Op::JumpIf(11), // nobody to pay back yet
        Op::Load(1),
        Op::Load(0),
        Op::Pay,
        Op::Paid,
        Op::Store(0),
        Op::Caller,
        Op::Store(1),
    ]
}

#[test]
fn a_small_program_can_run_an_auction() {
    let (alice, bob) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let empty = vec![Value::Number(0); MEMORY_SLOTS];
    let bid = |caller, paid, held| Call { caller, paid, held, time: 0, input: vec![] };

    let first = run(&auction(), &bid(alice, 30, 30), &empty).unwrap();
    assert_eq!(first.payments, vec![]);
    assert_eq!(first.memory[..2], [Value::Number(30), Value::Person(alice)]);

    // Bob has to beat thirty, not match it.
    let same = run(&auction(), &bid(bob, 30, 60), &first.memory);
    assert_eq!(same, Err(ProgramError::Refused));

    let second = run(&auction(), &bid(bob, 50, 80), &first.memory).unwrap();
    assert_eq!(second.payments, vec![Payment { tokens: 30, to: alice }]);
    assert_eq!(second.memory[..2], [Value::Number(50), Value::Person(bob)]);
}

#[test]
fn a_program_that_never_ends_is_stopped() {
    // Adds up every number from the input down to one.
    let sum = vec![
        Op::Input(0),
        Op::Store(0),
        Op::Load(0),
        Op::Push(Value::Number(0)),
        Op::Equal,
        Op::JumpIf(15),
        Op::Load(1),
        Op::Load(0),
        Op::Add,
        Op::Store(1),
        Op::Load(0),
        Op::Push(Value::Number(1)),
        Op::Subtract,
        Op::Store(0),
        Op::Jump(2),
    ];
    let empty = vec![Value::Number(0); MEMORY_SLOTS];
    let caller = KeyPair::new().pubkey();
    let from = |n| Call { caller, paid: 0, held: 0, time: 0, input: vec![Value::Number(n)] };

    assert_eq!(run(&sum, &from(10), &empty).unwrap().memory[1], Value::Number(55));
    // Counting down from minus one never reaches zero.
    assert_eq!(run(&sum, &from(-1), &empty), Err(ProgramError::TooManySteps));
    assert_eq!(run(&[Op::Jump(0)], &from(0), &empty), Err(ProgramError::TooManySteps));
}

#[test]
fn a_broken_program_fails_without_a_crash() {
    let person = KeyPair::new().pubkey();
    let call = Call { caller: person, paid: 10, held: 10, time: 0, input: vec![] };
    let empty = vec![Value::Number(0); MEMORY_SLOTS];
    let number = |n| Op::Push(Value::Number(n));
    let fails = |code: Vec<Op>, error| assert_eq!(run(&code, &call, &empty), Err(error));

    // It can only pay out what it holds, even in several goes, and never less than nothing.
    let pay = |n| vec![Op::Caller, number(n), Op::Pay];
    assert!(run(&pay(10), &call, &empty).is_ok());
    fails(pay(11), ProgramError::NotEnoughMoney);
    fails(pay(-1), ProgramError::NotEnoughMoney);
    fails([pay(6), pay(6)].concat(), ProgramError::NotEnoughMoney);

    fails(vec![Op::Add], ProgramError::NothingThere);
    fails(vec![Op::Input(0)], ProgramError::NothingThere);
    fails(vec![Op::Load(255)], ProgramError::NothingThere);
    fails(vec![number(1), Op::Store(255)], ProgramError::NothingThere);
    fails(vec![Op::Jump(2)], ProgramError::NothingThere);
    fails(vec![Op::Caller, number(1), Op::Add], ProgramError::WrongKind);
    fails(vec![number(5), number(5), Op::Pay], ProgramError::WrongKind);
    fails(vec![number(i64::max_value()), number(1), Op::Add], ProgramError::TooBig);
    fails(vec![number(i64::min_value()), number(1), Op::Subtract], ProgramError::TooBig);
}

#[test]
fn anyone_can_publish_a_program_to_the_ledger() {
    let alice = Mint::new(1_000);
    let bob = KeyPair::new();
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Bob has no money. He publishes the same auction twice, and each gets its own address.
    let publish = Transaction::new_program(&bob, auction(), alice.seed());
    let other = Transaction::new_program(&bob, auction(), hash(&alice.seed()));
    let (address, other_address) = (publish.sig, other.sig);
    assert!(address != other_address);
    assert!(acc.programs.get(&address).is_none());
    acc.process_transaction(publish.clone()).unwrap();
    acc.process_transaction(other).unwrap();
    let repeated = Err(AccountingError::InvalidTransferSignature);
    assert_eq!(acc.process_transaction(publish), repeated);

    // The longest program allowed still travels in one message. One more step is too long.
    let mut longest = vec![Op::Add];
    while serialize(&longest).unwrap().len() < MAX_CODE_BYTES {
        longest.push(Op::Add);
    }
    let long = Transaction::new_program(&bob, longest.clone(), alice.seed());
    let data = serialize(&Request::Transaction(long.clone())).unwrap();
    assert!(data.len() <= PACKET_SIZE, "{} bytes", data.len());
    match deserialize(&data).unwrap() {
        Request::Transaction(long) => acc.process_transaction(long).unwrap(),
        _ => panic!("not a transaction"),
    }
    longest.push(Op::Add);
    let too_long = Transaction::new_program(&bob, longest, alice.seed());
    assert_eq!(acc.process_transaction(too_long), Err(AccountingError::InvalidTransfer));

    // Someone who only has the ledger finds the same programs, with nothing in their memory.
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &alice.seed()));
    let acc = Accountant::new_from_entries(ledger, None);
    for address in &[address, other_address] {
        let program = acc.programs.get(address).unwrap();
        assert_eq!(program.code, auction());
        assert_eq!(program.memory, vec![Value::Number(0); MEMORY_SLOTS]);
    }
    assert_eq!(acc.programs.get(&long.sig).unwrap().code.len(), 83);
    assert_eq!(acc.get_balance(&alice.pubkey()), Some(1_000));
}

#[test]
fn a_program_that_cannot_work_is_not_published() {
    let alice = Mint::new(1_000);
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let invalid = Err(AccountingError::InvalidTransfer);

    // Nothing at all, steps that go nowhere, and memory that isn't there. The mistake is found
    // even in a step that would never be reached.
    let past_the_end = MEMORY_SLOTS as u8;
    let broken = vec![
        vec![],
        vec![Op::Jump(2)],
        vec![Op::Paid, Op::JumpIf(3)],
        vec![Op::Load(past_the_end)],
        vec![Op::Paid, Op::Store(past_the_end)],
        vec![Op::Jump(2), Op::Load(255)],
    ];
    for code in broken {
        let publish = Transaction::new_program(&alice.keypair(), code, alice.seed());
        let address = publish.sig;
        assert_eq!(acc.process_transaction(publish), invalid);
        assert!(acc.programs.get(&address).is_none());
    }

    // Money sent along would be lost, and nobody can swap the steps after they are signed.
    let mut attached = Transaction::new_program(&alice.keypair(), auction(), alice.seed());
    attached.tokens = 50;
    attached.sign(&alice.keypair());
    assert_eq!(acc.process_transaction(attached), invalid);
    let mut swapped = Transaction::new_program(&alice.keypair(), auction(), alice.seed());
    swapped.plan = Transaction::new_program(&alice.keypair(), vec![Op::Paid], alice.seed()).plan;
    assert_eq!(acc.process_transaction(swapped), invalid);

    // Jumping to just past the last step is how a program ends early, so that is fine.
    let ends = vec![Op::Jump(2), Op::Load(past_the_end - 1)];
    let ends = Transaction::new_program(&alice.keypair(), ends, alice.seed());
    acc.process_transaction(ends).unwrap();

    assert_eq!(acc.get_balance(&alice.pubkey()), Some(1_000));
    record(acc, &mut ledger);
    assert_eq!(ledger.iter().skip(2).map(|entry| entry.events.len()).sum::<usize>(), 1);
}

#[test]
fn a_program_in_the_ledger_can_hold_and_pay_money() {
    let alice = Mint::new(1_000);
    let (bob, carol) = (KeyPair::new(), KeyPair::new());
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer(100, &alice.keypair(), bob.pubkey(), alice.seed()).unwrap();
    acc.transfer(100, &alice.keypair(), carol.pubkey(), alice.seed()).unwrap();

    // The same auction twice, to see that they don't share money or memory.
    let publish = Transaction::new_program(&alice.keypair(), auction(), alice.seed());
    let other = Transaction::new_program(&alice.keypair(), auction(), hash(&alice.seed()));
    let (address, other_address) = (publish.sig, other.sig);
    acc.process_transaction(publish).unwrap();
    acc.process_transaction(other).unwrap();

    let bid = |who: &KeyPair, tokens| {
        Transaction::new_program_call(who, address, tokens, vec![], alice.seed())
    };
    acc.process_transaction(bid(&bob, 30)).unwrap();
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(70));
    assert_eq!(acc.programs.get(&address).unwrap().held, 30);

    // Carol bids more, so bob gets his thirty back.
    let higher = bid(&carol, 50);
    acc.process_transaction(higher.clone()).unwrap();
    let repeated = Err(AccountingError::InvalidTransferSignature);
    assert_eq!(acc.process_transaction(higher), repeated);

    // Someone who only has the ledger works out the same.
    let live = acc.programs.get(&address).unwrap().memory.clone();
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &alice.seed()));
    let acc = Accountant::new_from_entries(ledger, None);
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(100));
    assert_eq!(acc.get_balance(&carol.pubkey()), Some(50));
    assert_eq!(acc.get_balance(&alice.pubkey()), Some(800));
    let program = acc.programs.get(&address).unwrap();
    assert_eq!(program.held, 50);
    assert_eq!(program.memory, live);
    assert_eq!(program.memory[..2], [Value::Number(50), Value::Person(carol.pubkey())]);
    let other = acc.programs.get(&other_address).unwrap();
    assert_eq!(other.held, 0);
    assert_eq!(other.memory, vec![Value::Number(0); MEMORY_SLOTS]);
}

#[test]
fn a_failed_call_changes_nothing() {
    let alice = Mint::new(1_000);
    let bob = KeyPair::new();
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Keeps what it was paid, then pays the caller as much as they ask for. It says no at the
    // very end if the second value they sent is zero.
    let code = vec![
        Op::Paid,
        Op::Store(0),
        Op::Caller,
        Op::Input(0),
        Op::Pay,
        Op::Input(1),
        Op::Require,
    ];
    let publish = Transaction::new_program(&bob, code, alice.seed());
    let address = publish.sig;
    acc.process_transaction(publish).unwrap();
    let call = |who: &KeyPair, address, tokens, ask, agree| {
        let input = vec![Value::Number(ask), Value::Number(agree)];
        Transaction::new_program_call(who, address, tokens, input, alice.seed())
    };
    acc.process_transaction(call(&alice.keypair(), address, 100, 0, 1)).unwrap();

    let failed = |error| Err(AccountingError::Program(error));
    let unknown = Signature::default();
    let bad = vec![
        // This one had already changed its memory and paid out when it was refused.
        (call(&alice.keypair(), address, 40, 90, 0), failed(ProgramError::Refused)),
        (call(&bob, address, 0, 101, 1), failed(ProgramError::NotEnoughMoney)),
        (call(&alice.keypair(), unknown, 40, 0, 1), failed(ProgramError::NoSuchProgram)),
        (call(&bob, address, 40, 40, 1), Err(AccountingError::InsufficientFunds)),
        (call(&alice.keypair(), address, -40, 0, 1), Err(AccountingError::InvalidTransfer)),
    ];
    for (call, answer) in bad {
        // The second try gets the same answer, so the first left no mark.
        assert_eq!(acc.process_transaction(call.clone()), answer);
        assert_eq!(acc.process_transaction(call), answer);
        let program = acc.programs.get(&address).unwrap();
        assert_eq!(program.held, 100);
        assert_eq!(program.memory[0], Value::Number(100));
        assert_eq!(acc.get_balance(&alice.pubkey()), Some(900));
        assert_eq!(acc.get_balance(&bob.pubkey()), None);
    }

    // As many values as allowed, at their largest, still travel in one message.
    let input = vec![Value::Person(bob.pubkey()); MAX_INPUTS];
    let full = Transaction::new_program_call(&bob, address, 0, input.clone(), alice.seed());
    let size = serialize(&Request::Transaction(full.clone())).unwrap().len();
    assert!(size <= PACKET_SIZE, "{} bytes", size);
    assert_eq!(acc.process_transaction(full), failed(ProgramError::WrongKind));
    let input = [input, vec![Value::Number(0)]].concat();
    let too_many = Transaction::new_program_call(&bob, address, 0, input, alice.seed());
    assert_eq!(acc.process_transaction(too_many), Err(AccountingError::InvalidTransfer));

    // Only the program and the one good call were written down.
    record(acc, &mut ledger);
    assert_eq!(ledger.iter().skip(2).map(|entry| entry.events.len()).sum::<usize>(), 2);
}

#[test]
fn a_program_can_be_written_in_plain_words() {
    let text = "
        load 0  paid  less  require     # the new bid has to be higher
        load 0  0  equal  jump-if keep  # nobody to pay back yet
        load 1  load 0  pay

        keep:
        paid store 0
        caller store 1
    ";
    let code = program_text::parse(text).unwrap();
    assert_eq!(code, auction());

    // It works in the ledger like any other.
    let alice = Mint::new(1_000);
    let mut acc = Accountant::new(&alice, None);
    let publish = Transaction::new_program(&alice.keypair(), code, alice.seed());
    let address = publish.sig;
    acc.process_transaction(publish).unwrap();
    let bid = Transaction::new_program_call(&alice.keypair(), address, 30, vec![], alice.seed());
    acc.process_transaction(bid).unwrap();
    assert_eq!(acc.programs.get(&address).unwrap().held, 30);

    // Every kind of step can be written down and read back, with jumps in both directions and
    // to the very end. The key of all zeros is a person too, not the number zero.
    let every_step = vec![
        Op::Push(Value::Number(i64::min_value())),
        Op::Push(Value::Number(i64::max_value())),
        Op::Push(Value::Person(KeyPair::new().pubkey())),
        Op::Push(Value::Person(Default::default())),
        Op::Caller,
        Op::Paid,
        Op::Input(255),
        Op::Load(0),
        Op::Store(MEMORY_SLOTS as u8 - 1),
        Op::Add,
        Op::Subtract,
        Op::Less,
        Op::Equal,
        Op::Jump(0),
        Op::JumpIf(17),
        Op::Require,
        Op::Pay,
    ];
    assert_eq!(program_text::parse(&program_text::write(&every_step)).unwrap(), every_step);
    assert_eq!(program_text::parse(&program_text::write(&auction())).unwrap(), auction());
}

#[test]
fn a_mistake_in_a_program_says_where_it_is() {
    let too_long = "add ".repeat(84);
    let mistakes = [
        ("paid\nrequier", "line 2: there is no word requier"),
        ("load\n0", "line 1: load needs something after it"),
        ("# a comment\nstore 8", "line 2: there is no memory slot 8"),
        ("load -1", "line 1: there is no memory slot -1"),
        ("input 256", "line 1: there is no input 256"),
        ("paid\njump-if home\npaid", "line 2: there is no place called home"),
        ("here: paid\nhere: paid", "line 2: there are two places called here"),
        (": paid", "line 1: this place has no name"),
        ("99999999999999999999", "line 1: there is no word 99999999999999999999"),
        ("# nothing yet", "line 1: there are no steps"),
        ("", "line 1: there are no steps"),
        (&too_long, "line 1: the program is too long"),
    ];
    for &(text, answer) in &mistakes {
        assert_eq!(program_text::parse(text).unwrap_err().to_string(), answer);
    }
}

#[test]
fn the_explorer_shows_what_a_program_did() {
    let alice = Mint::new(1_000);
    let bob = KeyPair::new();
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer(100, &alice.keypair(), bob.pubkey(), alice.seed()).unwrap();
    let publish = Transaction::new_program(&bob, auction(), alice.seed());
    let address = publish.sig;
    acc.process_transaction(publish).unwrap();
    let bid = |who: &KeyPair, tokens, input| {
        Transaction::new_program_call(who, address, tokens, input, alice.seed())
    };
    acc.process_transaction(bid(&bob, 30, vec![])).unwrap();
    // The auction ignores what is sent along, but the explorer shows it.
    let input = vec![Value::Number(-7), Value::Person(bob.pubkey())];
    acc.process_transaction(bid(&alice.keypair(), 50, input)).unwrap();
    record(acc, &mut ledger);

    let (a, b, p) = (short(&alice.pubkey()), short(&bob.pubkey()), short(&address));
    let lines = explain(&ledger, &alice.seed());
    let find = |line: String| {
        let place = lines.iter().position(|other| *other == line);
        place.unwrap_or_else(|| panic!("no line {:?} in {:#?}", line, lines))
    };

    // The steps can be copied out of the explorer and read back as the same program.
    let start = find(format!("  {} publishes a program with 15 steps, {}", b, p)) + 1;
    let steps: Vec<_> = lines[start..].iter().take_while(|line| line.starts_with("    ")).collect();
    let text: String = steps.iter().map(|line| format!("{}\n", line)).collect();
    assert_eq!(program_text::parse(&text).unwrap(), auction());

    let first = find(format!("  {} calls the program {} with 30 threads", b, p));
    assert_eq!(lines[first + 1], "    it holds 30 threads now");
    let second = find(format!("  {} calls the program {} with 50 threads and says -7, {}", a, p, b));
    assert_eq!(lines[second + 1], format!("    it pays {} 30 threads", b));
    assert_eq!(lines[second + 2], "    it holds 50 threads now");

    // A call that could never have worked gives itself away, whoever wrote it down.
    let made_up = Event::Transaction(bid(&bob, 40, vec![]));
    let id = ledger.last().unwrap().id;
    ledger.push(create_entry(&id, 0, vec![made_up]));
    let lines = explain(&ledger, &alice.seed());
    assert_eq!(lines.last().unwrap(), "    (the program refuses this: Refused)");

    // Without the entry that has the program in it, the explorer says so and doesn't guess.
    let last = ledger.len() - 1;
    let lines = explain(&ledger[last..], &id);
    assert_eq!(lines.last().unwrap(), "    the program isn't in these entries, so its work isn't shown");
}

#[test]
fn an_auction_pays_the_seller_when_the_time_is_up() {
    let mint = Mint::new(1_000);
    let (seller, bob, carol) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);
    let second = chrono::Duration::seconds(1);
    let mut ledger = mint.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.transfer(100, &mint.keypair(), bob.pubkey(), mint.seed()).unwrap();
    acc.transfer(100, &mint.keypair(), carol.pubkey(), mint.seed()).unwrap();

    let code = program_text::parse(&auction::text(&seller.pubkey(), noon)).unwrap();
    assert_eq!(program_text::parse(&program_text::write(&code)).unwrap(), code);
    let publish = Transaction::new_program(&seller, code, mint.seed());
    let address = publish.sig;
    acc.process_transaction(publish).unwrap();
    let call = |who: &KeyPair, tokens| {
        Transaction::new_program_call(who, address, tokens, vec![], mint.seed())
    };
    let set_clock = |acc: &mut Accountant, dt| match Event::new_timestamp(&mint.keypair(), dt) {
        Event::Timestamp { from, dt, sig } => acc.process_timestamp(from, dt, sig).unwrap(),
        _ => panic!("not a timestamp"),
    };
    let refused = Err(AccountingError::Program(ProgramError::Refused));

    // Not even the seller can close it early, right up to the last second.
    acc.process_transaction(call(&bob, 30)).unwrap();
    assert_eq!(acc.process_transaction(call(&seller, 0)), refused);
    set_clock(&mut acc, noon - second);
    assert_eq!(acc.process_transaction(call(&seller, 0)), refused);
    acc.process_transaction(call(&carol, 50)).unwrap();
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(100));

    // At noon it is too late to bid, and anyone at all can close it. It only pays once.
    set_clock(&mut acc, noon);
    assert_eq!(acc.process_transaction(call(&bob, 60)), refused);
    assert_eq!(acc.get_balance(&seller.pubkey()), None);
    acc.process_transaction(call(&bob, 0)).unwrap();
    assert_eq!(acc.process_transaction(call(&seller, 0)), refused);
    assert_eq!(acc.process_transaction(call(&bob, 60)), refused);

    // Someone who only has the ledger agrees, clock and all.
    record(acc, &mut ledger);
    assert!(verify_slice(&ledger, &mint.seed()));
    let acc = Accountant::new_from_entries(ledger.clone(), None);
    assert_eq!(acc.get_balance(&seller.pubkey()), Some(50));
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(100));
    assert_eq!(acc.get_balance(&carol.pubkey()), Some(50));
    let program = acc.programs.get(&address).unwrap();
    assert_eq!(program.held, 0);
    assert_eq!(program.memory[1], Value::Person(carol.pubkey()));

    // So does the explorer. If a stranger's clock reading is slipped in before the bids, it
    // isn't believed there either.
    let ending = [
        format!("    it pays {} 50 threads", short(&seller.pubkey())),
        "    it holds 0 threads now".to_string(),
    ];
    let lines = explain(&ledger, &mint.seed());
    assert_eq!(lines[lines.len() - 2..], ending);
    let mut lied_to = ledger.clone();
    lied_to[2].events.insert(0, Event::new_timestamp(&bob, noon + second));
    let lines = explain(&lied_to, &mint.seed());
    assert_eq!(lines[lines.len() - 2..], ending);

    // Without the start of the ledger it doesn't know whose clock counts, and says that.
    let lines = explain(&ledger[2..], &ledger[1].id);
    let unsure = "    the program looks at a clock that isn't in these entries";
    assert_eq!(lines.last().unwrap(), unsure);
}

#[test]
fn an_auction_without_bids_can_still_be_closed() {
    let (seller, bob) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);
    let code = program_text::parse(&auction::text(&seller, noon)).unwrap();
    let empty = vec![Value::Number(0); MEMORY_SLOTS];
    let at_noon = |paid| {
        let call = Call { caller: bob, paid, held: paid, time: noon.timestamp(), input: vec![] };
        run(&code, &call, &empty)
    };
    // Money sent along by mistake is refused, or it would stay in there for good.
    assert_eq!(at_noon(5), Err(ProgramError::Refused));
    assert_eq!(at_noon(0).unwrap().payments, vec![Payment { tokens: 0, to: seller }]);
}

#[test]
fn the_auction_demo_runs_from_start_to_finish() {
    let demo = Command::new(env!("CARGO_BIN_EXE_auction-demo")).output().unwrap();
    assert!(demo.status.success(), "{}", String::from_utf8_lossy(&demo.stderr));
    let text = String::from_utf8(demo.stdout).unwrap();

    // These have to come in this order. The numbers come from the accountant.
    let mut rest = &text[..];
    for line in &[
        "bob bids 30: accepted",
        "carol bids 45: accepted",
        "dave bids 40: refused, the program said no",
        "bob bids 60: accepted",
        "alice 0, bob 40, carol 100, dave 100, and the auction holds 60",
        "alice tries to close it early: refused, the program said no",
        "line 1: there is no word pya",
        "dave publishes a jump to nowhere: refused, that isn't a valid transaction",
        "dave calls it with 10: refused, it didn't stop by itself",
        "dave calls it with 10: refused, it tried to pay more than it holds",
        "alice 0, bob 40, carol 100, dave 100, and the auction holds 60",
        "dave bids 90: refused, the program said no",
        "carol closes it: accepted",
        "alice 60, bob 40, carol 100, dave 100, and the auction holds 0",
        "the program remembers who won: bob",
        "bob calls the program auction with 60",
        "    it pays carol 45",
        "carol calls the program auction with 0",
        "    it pays alice 60",
        "alice 60, bob 40, carol 100, dave 100, and the auction holds 0",
        "that is 1000 in all",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
}

#[test]
fn a_machine_does_not_have_to_believe_what_another_wrote() {
    let alice = Mint::new(1_000);
    let (bob, carol) = (KeyPair::new(), KeyPair::new());
    let seed = alice.seed();
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);
    let mut ledger = alice.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let payment = Transaction::new(&alice.keypair(), bob.pubkey(), 100, seed);
    acc.process_transaction(payment.clone()).unwrap();
    let publish = Transaction::new_program(&alice.keypair(), auction(), seed);
    let program = publish.sig;
    acc.process_transaction(publish).unwrap();
    acc.process_transaction(Transaction::new_program_call(&bob, program, 30, vec![], seed)).unwrap();
    let purchase = Transaction::new_purchase(&alice.keypair(), carol.pubkey(), 50, seed);
    let waiting = purchase.sig;
    acc.process_transaction(purchase).unwrap();
    acc.sign_pending(&alice.keypair(), waiting).unwrap();
    if let Event::Timestamp { from, dt, sig } = Event::new_timestamp(&alice.keypair(), noon) {
        acc.process_timestamp(from, dt, sig).unwrap();
    }
    record(acc, &mut ledger);

    // An honest history passes, and whoever checked it can go on writing where it ends.
    let mut acc = Accountant::replay(&ledger, &seed, None).unwrap();
    acc.transfer(20, &bob, carol.pubkey(), seed).unwrap();
    record(acc, &mut ledger);
    let acc = Accountant::replay(&ledger, &seed, None).unwrap();
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(50));
    assert_eq!(acc.get_balance(&carol.pubkey()), Some(70));
    assert_eq!(acc.programs.get(&program).unwrap().held, 30);

    // Now someone writes things down that an accountant would have refused. Every hash and
    // every signature is right, so that alone doesn't show it.
    let sign_again = Signature::clone_from_slice(alice.keypair().sign(&waiting).as_ref());
    let low_bid = Transaction::new_program_call(&carol, program, 10, vec![], seed);
    let early = noon - chrono::Duration::hours(1);
    let lies = vec![
        (
            Event::Transaction(Transaction::new(&bob, carol.pubkey(), 51, seed)),
            AccountingError::InsufficientFunds,
        ),
        (Event::Transaction(payment), AccountingError::InvalidTransferSignature),
        (Event::Transaction(low_bid), AccountingError::Program(ProgramError::Refused)),
        (
            Event::Signature { from: alice.pubkey(), tx_sig: waiting, sig: sign_again },
            AccountingError::NothingToSign,
        ),
        (Event::new_timestamp(&bob, Utc::now()), AccountingError::UntrustedClock),
        (Event::new_timestamp(&alice.keypair(), early), AccountingError::OldTime),
    ];
    let end = ledger.last().unwrap().id;
    for (event, error) in lies {
        let mut lie = ledger.clone();
        lie.push(create_entry(&end, 0, vec![event]));
        assert!(verify_slice(&lie, &seed));
        assert_eq!(Accountant::replay(&lie, &seed, None).err(), Some(error));
    }

    // Two payments that are fine alone, but not together, don't pass by sharing an entry.
    let spend = |who: &KeyPair| {
        Event::Transaction(Transaction::new(&bob, who.pubkey(), 40, seed))
    };
    let mut twice = ledger.clone();
    twice.push(create_entry(&end, 0, vec![spend(&alice.keypair()), spend(&carol)]));
    let refused = Accountant::replay(&twice, &seed, None).err();
    assert_eq!(refused, Some(AccountingError::InsufficientFunds));
}

#[test]
fn a_history_with_a_strange_beginning_is_refused() {
    let alice = Mint::new(1_000);
    let bob = KeyPair::new();
    let seed = alice.seed();
    let good = alice.create_entries();
    let bad = |entries: &[Entry]| {
        let refused = Accountant::replay(entries, &seed, None).err();
        assert_eq!(refused, Some(AccountingError::BadHistory));
    };
    assert!(Accountant::replay(&good, &seed, None).is_ok());
    bad(&[]);
    bad(&good[..1]);

    // A second event beside the first money would never be looked at, so it can't be there.
    let give = |to| Event::Transaction(Transaction::new(&alice.keypair(), to, 1_000, seed));
    let first = |events| vec![good[0].clone(), create_entry(&good[0].id, 0, events)];
    bad(&first(vec![give(alice.pubkey()), give(bob.pubkey())]));
    bad(&first(vec![give(bob.pubkey())]));
    bad(&first(vec![]));
    let early = create_entry(&seed, 0, vec![give(bob.pubkey())]);
    let deposit = create_entry(&early.id, 0, alice.create_events());
    bad(&[early, deposit]);

    // And everything has to follow from the start that everyone knows.
    let mut broken = good.clone();
    broken[1].num_hashes += 1;
    bad(&broken);
    assert!(Accountant::replay(&good, &hash(&seed), None).is_err());
}

#[test]
fn a_turn_makes_up_for_the_turns_nobody_took() {
    let mint = Mint::new(1_000);
    let seed = mint.seed();
    let bob = KeyPair::new().pubkey();
    let machines: Vec<KeyPair> = (0..3).map(|_| KeyPair::new()).collect();
    let stakes = machines.iter().map(|machine| (machine.pubkey(), 10)).collect();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 100);
    let leader = |number| {
        let key = rules.schedule.leader(number);
        machines.iter().find(|machine| machine.pubkey() == key).unwrap()
    };
    let pay = |tokens| Event::Transaction(Transaction::new(&mint.keypair(), bob, tokens, seed));

    // Turn 0 is taken. Then nobody writes until turn 3.
    let mut history = mint.create_entries();
    let first = rules.write(&history, leader(0), 0, vec![pay(5)]).unwrap();
    assert_eq!(rules.check(&history, &first, 0), Ok(()));
    history.extend(first.entries.clone());
    let turn = rules.write(&history, leader(3), 3, vec![pay(7), pay(8)]).unwrap();

    // It gets to the others as bytes, and they accept it. The gap is there to see.
    let turn: Turn = deserialize(&serialize(&turn).unwrap()).unwrap();
    assert_eq!(rules.check(&history, &turn, 3), Ok(()));
    let before = history.clone();
    history.extend(turn.entries.clone());
    let sizes: Vec<_> = history[2..].iter().map(|e| (e.num_hashes, e.events.len())).collect();
    assert_eq!(sizes, vec![(100, 1), (100, 0), (100, 0), (100, 2)]);
    let acc = Accountant::replay(&history, &seed, None).unwrap();
    assert_eq!(acc.get_balance(&bob), Some(20));

    // The voters count along: four turns have gone by, taken or not.
    assert_eq!(Tower::new(seed, 100).vote(&history).unwrap().slot, 4);

    // Nobody else can write that turn, and a turn that is over can't be written any more.
    let other = machines.iter().find(|m| m.pubkey() != leader(3).pubkey()).unwrap();
    assert_eq!(rules.write(&before, other, 3, vec![]), None);
    assert_eq!(rules.write(&history, leader(3), 3, vec![]), None);
    let stolen = Turn::new(other, 3, turn.after, turn.entries.clone());
    assert_eq!(rules.check(&before, &stolen, 3), Err(TurnError::WrongLeader));

    // A payment that is taken out on the way is missed.
    let mut changed = turn.clone();
    changed.entries[2].events.pop();
    assert_eq!(rules.check(&before, &changed, 3), Err(TurnError::WrongLeader));

    // It can't come before its time, or be put behind a different history.
    assert_eq!(rules.check(&before, &turn, 2), Err(TurnError::WrongTime));
    assert_eq!(rules.check(&history, &turn, 3), Err(TurnError::DoesNotFollow));
    assert_eq!(rules.check(&[], &turn, 3), Err(TurnError::DoesNotFollow));
}

#[test]
fn a_leader_cannot_choose_how_long_a_turn_is() {
    let mint = Mint::new(1_000);
    let leader = mint.keypair();
    let stakes = vec![(mint.pubkey(), 1)].into_iter().collect();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, mint.seed()).unwrap(), 100);
    let history = mint.create_entries();
    let after = history[1].id;
    let refused = |entries: Vec<Entry>, error| {
        let turn = Turn::new(&leader, 2, after, entries);
        assert_eq!(rules.check(&history, &turn, 2), Err(error));
    };
    let good = next_ticks(&after, 100, 3);
    assert_eq!(rules.check(&history, &Turn::new(&leader, 2, after, good.clone()), 2), Ok(()));

    // Every hash here is right, but the turns nobody took are left out, or are too short.
    refused(next_ticks(&after, 100, 1), TurnError::WrongLength);
    refused(next_ticks(&after, 99, 3), TurnError::WrongLength);
    refused(next_ticks(&after, 100, 4), TurnError::WrongLength);
    refused(vec![], TurnError::WrongLength);

    // Checking this one by hashing would never end, so the count has to be looked at first.
    let mut endless = good.clone();
    endless[1].num_hashes = u64::max_value();
    refused(endless, TurnError::WrongLength);

    // A leader who says the hashes were done, but didn't do them, is caught.
    let mut lazy = good.clone();
    lazy[2].id = hash(&lazy[1].id);
    refused(lazy, TurnError::BadHistory);

    // Nobody can write payments into a turn that wasn't taken.
    let pay = Transaction::new(&leader, KeyPair::new().pubkey(), 5, mint.seed());
    let mut late = good.clone();
    late[1].events.push(Event::Transaction(pay));
    refused(late, TurnError::NotTaken);
}

/// Send messages to these machines, and their answers too, until nobody has more to say.
/// Every other piece gets lost, and what arrives comes as bytes, last one first.
fn deliver(machines: &mut [Machine], mut messages: Vec<Message>, now: u64) {
    while !messages.is_empty() {
        let mut answers = vec![];
        for message in messages.iter().rev() {
            match *message {
                Message::Piece(ref piece) if piece.piece.index % 2 == 0 => continue,
                _ => {}
            }
            let bytes = serialize(message).unwrap();
            for machine in machines.iter_mut() {
                answers.extend(machine.receive(deserialize(&bytes).unwrap(), now));
            }
        }
        messages = answers;
    }
}

#[test]
fn machines_build_one_history_together() {
    let mint = Mint::new(1_000);
    let seed = mint.seed();
    let (bob, carol) = (KeyPair::new(), KeyPair::new());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &mint.create_entries(), &seed, &stakes, 50).unwrap())
        .collect();
    let leader = |machines: &[Machine], turn| machines[0].leader(turn);
    let pay = |from: &KeyPair, to: &KeyPair, tokens| {
        Event::Transaction(Transaction::new(from, to.pubkey(), tokens, seed))
    };

    // Each payment is handed to one machine. Bob only has 100, so one of his can't go through.
    let first = vec![pay(&mint.keypair(), &bob, 100), pay(&mint.keypair(), &carol, 7)];
    for (event, machine) in first.into_iter().zip(0..) {
        let message = machines[machine].submit(event).unwrap();
        deliver(&mut machines, vec![message], 0);
    }
    for now in 0..4 {
        let sent = machines.iter_mut().flat_map(|m| m.take_turn(now)).collect();
        deliver(&mut machines, sent, now);
    }
    for tokens in vec![60, 70] {
        let message = machines[2].submit(pay(&bob, &carol, tokens)).unwrap();
        deliver(&mut machines, vec![message], 3);
    }

    // The last machine is switched off. Go on until its turn was missed and made up for.
    let off = keys[3].pubkey();
    let missed = (4..).find(|turn| leader(&machines, *turn) == off).unwrap();
    let end = (missed..).find(|turn| leader(&machines, *turn) != off).unwrap();
    for now in 4..end + 1 {
        let sent = machines[..3].iter_mut().flat_map(|m| m.take_turn(now)).collect();
        deliver(&mut machines[..3], sent, now);
    }

    // The three that stayed have the same history, and voted for it. Nobody handed it to them.
    let history = machines[0].history().to_vec();
    assert_eq!(history.len() as u64, 2 + end + 1);
    assert!(history[2 + missed as usize].events.is_empty());
    assert_eq!(history.iter().map(|entry| entry.events.len()).sum::<usize>(), 4);
    for machine in &machines[..3] {
        assert!(machine.history() == &history[..]);
        assert_eq!(machine.decided().unwrap().id, history.last().unwrap().id);
        let (bobs, carols) = (machine.balance(&bob.pubkey()), machine.balance(&carol.pubkey()));
        assert!((bobs, carols) == (40, 67) || (bobs, carols) == (30, 77));
        assert_eq!(bobs, machines[0].balance(&bob.pubkey()));
    }

    // The one that was off still has what it had, which is the start of the same history.
    assert_eq!(machines[3].history(), &history[..6]);
    assert_eq!(machines[3].balance(&bob.pubkey()), 100);
}

/// Let every machine take its turn, and give everyone what they say.
fn play(machines: &mut [Machine], now: u64) -> Vec<Message> {
    let sent: Vec<Message> = machines.iter_mut().flat_map(|m| m.take_turn(now)).collect();
    deliver(machines, sent.clone(), now);
    sent
}

#[test]
fn machines_that_split_up_come_back_together() {
    let mint = Mint::new(1_000);
    let seed = mint.seed();
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &mint.create_entries(), &seed, &stakes, 50).unwrap())
        .collect();
    let leads = |machines: &[Machine], half: usize, turn| {
        let leader = machines[0].leader(turn);
        keys[2 * half..2 * half + 2].iter().any(|key| key.pubkey() == leader)
    };
    for now in 0..3 {
        play(&mut machines, now);
    }

    // The two halves stop hearing each other. Each is given a payment the other doesn't know,
    // and goes on until both have written for a while.
    let first = |half| (3..).filter(|turn| leads(&machines, half, *turn)).nth(2).unwrap();
    let end = first(0).max(first(1)) + 1;
    let mut late = vec![];
    for (half, (to, tokens)) in vec![(bob, 5), (carol, 7)].into_iter().enumerate() {
        let half = &mut machines[2 * half..2 * half + 2];
        let payment = Transaction::new(&mint.keypair(), to, tokens, seed);
        let message = half[0].submit(Event::Transaction(payment)).unwrap();
        deliver(half, vec![message], 3);
        for now in 3..end {
            late.extend(play(half, now));
        }
    }
    let balances = |m: &Machine| (m.balance(&bob), m.balance(&carol));
    assert_eq!(balances(&machines[0]), (5, 0));
    assert_eq!(balances(&machines[3]), (0, 7));
    assert!(machines[0].history().last() != machines[3].history().last());
    assert!(machines.iter().all(|m| m.decided().map_or(0, |vote| vote.slot) <= 3));

    // What they wrote gets through in the end, last turn first. They have to wait out their
    // votes, and then it is one network again. The payment in the lost half was not lost.
    deliver(&mut machines, late, end);
    for now in end..end + 25 {
        play(&mut machines, now);
    }
    let last = machines[0].history().last().unwrap().id;
    for machine in &machines {
        assert!(machine.history() == machines[0].history());
        assert_eq!(machine.decided().unwrap().id, last);
        assert_eq!(balances(machine), (5, 7));
    }
    let acc = Accountant::replay(machines[0].history(), &seed, None).unwrap();
    assert_eq!(acc.get_balance(&mint.pubkey()), Some(988));
}

#[test]
fn a_leader_who_writes_two_turns_does_not_split_the_network() {
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());

    // The fourth one is the cheat. It signs two different turns with the same number. Try
    // ledgers and keys until the first machine has no turn for a while after that, so it can't
    // write down itself what only it was told.
    let (mint, keys, stakes, turn) = loop {
        let mint = Mint::new(1_000);
        let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
        let stakes = keys.iter().map(|key| (key.pubkey(), 10)).collect();
        let schedule = LeaderSchedule::new(&stakes, mint.seed()).unwrap();
        let turn = (0..).find(|turn| schedule.leader(*turn) == keys[3].pubkey()).unwrap();
        if (turn..turn + 12).all(|turn| schedule.leader(turn) != keys[0].pubkey()) {
            break (mint, keys, stakes, turn);
        }
    };
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let mut machines: Vec<Machine> = keys[..3].iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();
    let cheat = keys[3].keypair();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let versions = vec![bob, carol].into_iter().map(|to| {
        let payment = Event::Transaction(Transaction::new(&mint.keypair(), to, 5, seed));
        let turn = rules.write(&opening, &cheat, turn, vec![payment]).unwrap();
        turn.cut(&cheat).unwrap().into_iter().map(Message::Piece).collect()
    });
    let versions: Vec<Vec<Message>> = versions.collect();

    // One machine gets one version first, and two get the other.
    deliver(&mut machines[..1], versions[0].clone(), turn);
    deliver(&mut machines[1..], versions[1].clone(), turn);
    assert!(machines[0].history() != machines[1].history());
    assert_eq!(machines[1].history(), machines[2].history());
    for version in versions {
        deliver(&mut machines, version, turn);
    }
    for now in turn + 1..turn + 12 {
        play(&mut machines, now);
    }

    // Only one of the two is in the history that all of them ended with. The honest machines
    // have written down the payment from the other one themselves.
    let history = machines[0].history();
    assert_eq!(history[2 + turn as usize].events.len(), 1);
    for machine in &machines {
        assert!(machine.history() == history);
        assert_eq!(machine.decided().unwrap().id, history.last().unwrap().id);
        assert_eq!((machine.balance(&bob), machine.balance(&carol)), (5, 5));
    }
}

#[test]
fn the_branch_with_the_most_votes_is_followed() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let leader = mint.keypair();
    let voters: Vec<_> = (0..3).map(|_| KeyPair::new().pubkey()).collect();
    let stakes: HashMap<_, _> = voters.iter().cloned().zip(vec![10, 10, 15]).collect();
    let alone = vec![(leader.pubkey(), 1)].into_iter().collect();
    let rules = TurnRules::new(LeaderSchedule::new(&alone, seed).unwrap(), 10);
    let id = |turn: &Turn| turn.entries.last().unwrap().id;

    // Turns 0 and 1 both follow the opening. Turns 2 and 3 both follow turn 1.
    let zero = rules.write(&opening, &leader, 0, vec![]).unwrap();
    let pay = Event::Transaction(Transaction::new(&leader, voters[0], 5, seed));
    let one = rules.write(&opening, &leader, 1, vec![pay]).unwrap();
    let mut history = opening.clone();
    history.extend(one.entries.clone());
    let two = rules.write(&history, &leader, 2, vec![]).unwrap();
    let pay = Event::Transaction(Transaction::new(&leader, voters[0], 6, seed));
    let three = rules.write(&history, &leader, 3, vec![pay]).unwrap();
    let mut branches = Branches::new(opening.clone());
    for turn in &[&zero, &one, &two, &three] {
        branches.add((*turn).clone());
    }

    // Without votes the earliest turn goes first. The biggest voter alone wins, until the
    // two others vote after turn 1. They differ about what follows it, but not about turn 1.
    let mut votes = HashMap::new();
    assert_eq!(branches.heaviest(&votes, &stakes), id(&zero));
    votes.insert(voters[2], id(&zero));
    votes.insert(voters[0], id(&three));
    assert_eq!(branches.heaviest(&votes, &stakes), id(&zero));
    votes.insert(voters[1], id(&two));
    assert_eq!(branches.support(&id(&one), &votes, &stakes), 20);
    assert_eq!(branches.heaviest(&votes, &stakes), id(&two));
    votes.insert(voters[1], id(&three));
    assert_eq!(branches.heaviest(&votes, &stakes), id(&three));
    history.extend(three.entries.clone());
    assert_eq!(branches.history(&id(&three)), Some(history));

    // A turn that is thrown out takes along what was written after it.
    branches.remove(&id(&one));
    assert_eq!(branches.heaviest(&votes, &stakes), id(&zero));
    assert_eq!(branches.history(&id(&three)), None);
}

#[test]
fn a_machine_refuses_what_a_lying_leader_sends() {
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new());
    let opening = mint.create_entries();
    let (liar, key) = (KeyPair::new(), KeyPair::new());
    let me = key.pubkey();
    let stakes = vec![(liar.pubkey(), 10), (me, 10)].into_iter().collect();
    let mut machine = Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let mut turns = (1..).filter(|turn| rules.schedule.leader(*turn) == liar.pubkey());
    let (one, two) = (turns.next().unwrap(), turns.next().unwrap());
    let pay = |from: &KeyPair, to: &KeyPair, tokens| {
        Event::Transaction(Transaction::new(from, to.pubkey(), tokens, seed))
    };
    let good = pay(&mint.keypair(), &bob, 5);
    let send = |machine: &mut Machine, turn: &Turn, cutter: &KeyPair, now| -> Vec<Message> {
        let pieces = turn.cut(cutter).unwrap().into_iter();
        pieces.flat_map(|piece| machine.receive(Message::Piece(piece), now)).collect()
    };

    // The first payment in here is fine and the second isn't, so neither counts.
    let events = vec![good.clone(), pay(&bob, &liar, 6)];
    let lie = rules.write(&opening, &liar, one, events).unwrap();
    assert_eq!(send(&mut machine, &lie, &liar, one), vec![]);
    assert_eq!(machine.history(), &opening[..]);
    assert_eq!(machine.balance(&bob.pubkey()), 0);

    // Pieces cut by a stranger, or moved to another turn, are not even kept.
    let honest = rules.write(&opening, &liar, one, vec![good]).unwrap();
    assert_eq!(send(&mut machine, &honest, &bob, one), vec![]);
    for mut piece in honest.cut(&liar).unwrap() {
        piece.number = two;
        assert!(machine.receive(Message::Piece(piece), two).is_empty());
    }
    assert!(machine.take_turn(one).is_empty());
    assert_eq!(machine.history(), &opening[..]);

    // Two honest turns arrive in the wrong order. The later one waits for the earlier one.
    let mut history = opening.clone();
    history.extend(honest.entries.clone());
    let next = rules.write(&history, &liar, two, vec![]).unwrap();
    history.extend(next.entries.clone());
    assert_eq!(send(&mut machine, &next, &liar, two), vec![]);
    let votes = send(&mut machine, &honest, &liar, two);
    assert_eq!(votes.len(), 2);
    assert_eq!(machine.history(), &history[..]);
    assert_eq!(machine.balance(&bob.pubkey()), 5);

    // Half of the stake isn't enough. A vote in the liar's name that it didn't sign adds nothing.
    let real = SignedVote::new(&mut Tower::new(seed, 50), &liar, &history).unwrap();
    let mut forged = real.clone();
    forged.sig = Signature::default();
    machine.receive(Message::Vote(forged), two);
    assert_eq!(machine.decided(), None);
    machine.receive(Message::Vote(real.clone()), two);
    assert_eq!(machine.decided().unwrap().id, real.id);
}

/// Look at the nodes again and again until this is true for each of them.
fn wait_for<F: Fn(&Machine) -> bool>(nodes: &[Node], what: &str, is_true: F) {
    let start = Instant::now();
    while !nodes.iter().all(|node| node.look(&is_true)) {
        if start.elapsed() > Duration::from_secs(90) {
            // Say how long each history is, where it ends, and how much of it was decided.
            let states: Vec<_> = nodes.iter()
                .map(|node| node.look(|machine| {
                    let history = machine.history();
                    let end = short(&history.last().unwrap().id);
                    (history.len(), end, machine.decided().map(|vote| vote.slot))
                }))
                .collect();
            panic!("waited too long until {}: {:?}", what, states);
        }
        sleep(Duration::from_millis(50));
    }
}

#[test]
fn five_machines_keep_going_when_one_is_switched_off() {
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();

    // Everyone knows when turn 0 starts, and that is a moment from now.
    let start = SystemTime::now() + Duration::from_millis(300);
    let clock = Clock::new(start, Duration::from_secs(1));
    assert_eq!(clock.turn(), None);
    let mut nodes = vec![];
    for (key, socket) in keys.iter().zip(sockets) {
        let opening = mint.create_entries();
        let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }

    // Each machine is handed a payment. Somebody also sends them things that make no sense.
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    for (tokens, node) in (1..).zip(&nodes) {
        let payment = Transaction::new(&mint.keypair(), bob, tokens, seed);
        assert!(node.submit(Event::Transaction(payment)));
        stranger.send_to(&[255; 100], node.addr()).unwrap();
        stranger.send_to(&[], node.addr()).unwrap();
    }
    wait_for(&nodes, "all five have bob's money", |machine| machine.balance(&bob) == 15);

    // One is switched off. The rest have to get past a turn that was meant to be its own.
    let off = nodes.pop().unwrap().stop();
    let next = clock.turn().unwrap() + 1;
    let missed = (next..).find(|turn| off.leader(*turn) == keys[4].pubkey()).unwrap();
    let payment = Transaction::new(&mint.keypair(), bob, 20, seed);
    let payment = Event::Transaction(payment);
    assert!(nodes[0].submit(payment.clone()));
    // On a busy computer they may split up for a while, and the payment may take longer.
    wait_for(&nodes, "four of them decided on something later", |machine| {
        machine.decided().map_or(false, |vote| {
            let decided = machine.history().get(..2 + vote.slot as usize).unwrap_or(&[]);
            vote.slot > missed + 1 && decided.last().map(|entry| entry.id) == Some(vote.id)
                && decided.iter().any(|entry| entry.events.contains(&payment))
        })
    });

    // What they decided is the same history, with the gap in it and the payment.
    let machines: Vec<Machine> = nodes.into_iter().map(|node| node.stop()).collect();
    let length = |machine: &Machine| 2 + machine.decided().unwrap().slot as usize;
    let shared = machines.iter().map(length).min().unwrap();
    let history = &machines[0].history()[..shared];
    assert!(history[2 + missed as usize].events.is_empty());
    let acc = Accountant::replay(history, &seed, None).unwrap();
    assert_eq!(acc.get_balance(&bob), Some(35));
    for machine in &machines {
        assert!(&machine.history()[..shared] == history);
        assert_eq!(machine.balance(&bob), 35);
    }
    assert_eq!(off.balance(&bob), 15);
}

/// How long this whole process has kept a processor busy, in hundredths of a second.
#[cfg(target_os = "linux")]
fn processor_time() -> u64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    // The name in brackets may have spaces in it, so count from behind it.
    let fields: Vec<&str> = stat[stat.rfind(')').unwrap()..].split_whitespace().collect();
    fields[12].parse::<u64>().unwrap() + fields[13].parse::<u64>().unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn an_accountant_with_nothing_to_do_rests() {
    // The other tests are busy at the same time, so this one runs itself again, alone.
    if std::env::var("LOOMI_ALONE").is_err() {
        let alone = Command::new(std::env::current_exe().unwrap())
            .args(&["an_accountant_with_nothing_to_do_rests", "--exact", "--nocapture"])
            .env("LOOMI_ALONE", "yes")
            .output()
            .unwrap();
        assert!(alone.status.success(), "{}", String::from_utf8_lossy(&alone.stderr));
        return;
    }

    let mint = Mint::new(1_000);
    let mut accountants: Vec<_> = (0..8).map(|_| Accountant::new(&mint, None)).collect();
    let before = processor_time();
    sleep(Duration::from_secs(1));
    let used = processor_time() - before;
    assert!(used < 20, "eight idle accountants used {}% of a processor", used);

    // One that was resting still writes down what it is given, and stops when it is let go.
    let bob = KeyPair::new().pubkey();
    let mut acc = accountants.pop().unwrap();
    acc.transfer(5, &mint.keypair(), bob, mint.seed()).unwrap();
    let mut ledger = mint.create_entries();
    record(acc, &mut ledger);
    assert_eq!(ledger[2].events.len(), 1);
    assert!(verify_slice(&ledger, &mint.seed()));
}

#[test]
fn a_turn_that_comes_a_little_early_is_kept() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();

    // The reader's clock is one turn behind. It holds on to the turn until its time comes.
    let sent = writer.take_turn(1);
    assert!(!sent.is_empty());
    deliver(std::slice::from_mut(&mut reader), sent, 0);
    assert_eq!(reader.history(), &opening[..]);
    reader.take_turn(1);
    assert_eq!(reader.history(), writer.history());

    // Nobody can write the same turn twice, or one that is over.
    assert!(writer.take_turn(1).is_empty());
    assert!(writer.take_turn(0).is_empty());
}

#[test]
fn a_lost_turn_is_asked_for() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes = vec![(mint.pubkey(), 10)].into_iter().collect();
    let writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    let mut machines = vec![writer, reader];
    let bob = KeyPair::new().pubkey();
    let payment = Transaction::new(&mint.keypair(), bob, 5, seed);
    machines[0].submit(Event::Transaction(payment)).unwrap();

    // Every piece of the turn gets lost, and only the vote for it arrives.
    let mut sent = machines[0].take_turn(0);
    sent.retain(|message| match *message {
        Message::Vote(_) => true,
        _ => false,
    });
    assert_eq!(sent.len(), 1);
    deliver(&mut machines, sent, 0);
    assert_eq!(machines[1].history(), &opening[..]);

    // So the reader knows there is something it doesn't have. It asks, and gets it.
    let question = machines[1].take_turn(1);
    assert_eq!(question.len(), 1);
    deliver(&mut machines, question, 1);
    assert_eq!(machines[1].history(), machines[0].history());
    assert_eq!(machines[1].balance(&bob), 5);

    // Now that it has everything, it has nothing to ask.
    assert!(machines[1].take_turn(2).is_empty());
}

#[test]
fn a_machine_that_was_away_for_long_catches_up() {
    let mint = Mint::new(1_000);
    let seed = mint.seed();
    let bob = KeyPair::new().pubkey();
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &mint.create_entries(), &seed, &stakes, 50).unwrap())
        .collect();
    for now in 0..3 {
        play(&mut machines, now);
    }

    // The last machine hears nothing for a long time, and the others make a lot of history.
    let end = 150;
    for now in 3..end {
        if now % 10 == 5 {
            let tokens = 1 + now as i64 / 10;
            let payment = Transaction::new(&mint.keypair(), bob, tokens, seed);
            let message = machines[0].submit(Event::Transaction(payment)).unwrap();
            deliver(&mut machines[..3], vec![message], now);
        }
        play(&mut machines[..3], now);
    }

    // It even wrote a turn by itself in the end, so what it has isn't a part of theirs.
    let own = (3..end).rev().find(|turn| machines[3].leader(*turn) == keys[3].pubkey()).unwrap();
    assert!(!machines[3].take_turn(own).is_empty());
    assert_eq!(machines[3].history().len() as u64, 2 + own + 1);
    assert_eq!(machines[3].balance(&bob), 0);

    // Then it can hear them again. Nobody was told that it was away.
    for now in end..end + 12 {
        play(&mut machines, now);
    }
    let expected: i64 = (1..16).sum();
    let last = machines[0].history().last().unwrap().id;
    for machine in &machines {
        assert!(machine.history() == machines[0].history());
        assert_eq!(machine.decided().unwrap().id, last);
        assert_eq!(machine.balance(&bob), expected);
    }
}

#[test]
fn a_machine_that_comes_back_catches_up_over_real_connections() {
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let mut nodes = vec![];
    for (key, socket) in keys.iter().zip(sockets) {
        let opening = mint.create_entries();
        let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }
    let pay = |tokens| Event::Transaction(Transaction::new(&mint.keypair(), bob, tokens, seed));
    assert!(nodes[0].submit(pay(1)));
    wait_for(&nodes, "all five have the first payment", |machine| machine.balance(&bob) == 1);

    // One is switched off, and misses two payments and some turns.
    let off = nodes.pop().unwrap().stop();
    let left = clock.turn().unwrap();
    assert!(nodes[1].submit(pay(20)));
    wait_for(&nodes, "four have the second payment", |machine| machine.balance(&bob) == 21);
    assert!(nodes[2].submit(pay(300)));
    wait_for(&nodes, "four have the third payment", |machine| {
        machine.balance(&bob) == 321 && machine.history().len() as u64 > left + 5
    });
    assert_eq!(off.balance(&bob), 1);

    // It comes back at the same address, with what it had. Then somebody hands it a payment.
    let socket = UdpSocket::bind(addrs[4]).unwrap();
    nodes.push(Node::start(off, socket, &addrs, clock).unwrap());
    wait_for(&nodes, "the one that was off has caught up", |machine| machine.balance(&bob) == 321);
    let back = clock.turn().unwrap();
    assert!(nodes[4].submit(pay(4)));
    wait_for(&nodes, "all five decided on something later", |machine| {
        machine.balance(&bob) == 325 && machine.decided().map_or(false, |vote| vote.slot > back)
    });

    // As far as everyone decided, all five have the same history.
    let machines: Vec<Machine> = nodes.into_iter().map(|node| node.stop()).collect();
    let length = |machine: &Machine| 2 + machine.decided().unwrap().slot as usize;
    let shared = machines.iter().map(length).min().unwrap();
    let history = &machines[0].history()[..shared];
    assert!(verify_slice(history, &seed));
    for machine in &machines {
        assert!(&machine.history()[..shared] == history);
        assert_eq!(machine.balance(&bob), 325);
        assert_eq!(machine.balance(&mint.pubkey()), 675);
    }
}

#[test]
fn the_network_demo_runs_from_start_to_finish() {
    let demo = Command::new(env!("CARGO_BIN_EXE_network-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order.
    let mut rest = &text[..];
    for line in &[
        "machine 5 says: alice 100, bob 100, carol 100, dave 100, the mint 600",
        "only one could be written down",
        "machine 5 is switched off",
        "machine 5: is off, so this turn is skipped",
        "the other four went on without it",
        "machine 5 is switched on again",
        "it asked the others for what it missed",
        ": dave pays alice 5",
        "laid side by side",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }

    // In the end all five say the same. Only one of bob's two payments can have gone through.
    let says = rest.lines().filter_map(|line| line.split(" says: ").nth(1));
    let says: Vec<&str> = says.collect();
    assert_eq!(says.len(), 5, "{}", text);
    assert!(says.iter().all(|line| *line == says[0]), "{}", text);
    let carol_got_it = "alice 75, bob 20, carol 195, dave 110, the mint 600";
    let dave_got_it = "alice 75, bob 20, carol 115, dave 190, the mint 600";
    assert!(says[0] == carol_got_it || says[0] == dave_got_it, "{}", text);
}

#[test]
fn the_wallet_demo_runs_from_start_to_finish() {
    let demo = Command::new(env!("CARGO_BIN_EXE_wallet-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order.
    let mut rest = &text[..];
    for line in &[
        "machine 1 lies to people",
        "the bank pays alice 100. there is proof",
        "alice pays bob 10. there is proof",
        "alice pays bob 10. there is proof",
        "alice has 80",
        "carol pays bob 500. nobody could prove it",
        "it is the same bob, and he has 120",
        "bob has 2 tickets",
        "alice puts in 20. there is proof",
        "the fund holds 20",
        "bob puts in 35. there is proof",
        "the fund holds 0",
        "carol has 155",
        "machine 2: 0, machine 3: 0, machine 4: 0, machine 5: 0",
        "alice pays bob 10",
        "the newest turns",
        "what happened to alice",
        "alice makes a new coin, tickets, and has all 1000 of it",
        "what happened to carol",
        "bob calls the program fund with 35",
        "it pays carol 55",
        "alice 60, bob 85, carol 155, the bank 700",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    assert!(!text.contains("add up)"), "{}", text);

    // On a busy computer the liar may be late with some of its lies, but not with all of them.
    let is_lie = |line: &str| {
        line.contains("machine 1 said that ") && line.ends_with("the proof doesn't fit.")
    };
    assert!(text.lines().any(is_lie), "{}", text);
}

/// Answer every question with a history that nobody else voted for, until told to stop.
/// Returns how often it was asked.
fn lie(key: &KeyPair, socket: &UdpSocket, stop: &AtomicBool) -> usize {
    socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let (mut buffer, mut heard, mut lies) = (vec![0; 65_536], None, 0);
    while !stop.load(Ordering::Relaxed) {
        let (len, from) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            Err(_) => continue,
        };
        match (deserialize(&buffer[..len]), &heard) {
            (Ok(Message::Event(event)), _) => heard = Some(event),
            (Ok(Message::Find(_)), &Some(ref event)) => {
                let history = vec![create_entry(&Hash::default(), 0, vec![event.clone()])];
                let mut tower = Tower::new(Hash::default(), 1);
                let vote = SignedVote::new(&mut tower, key, &history).unwrap();
                let receipt = Receipt::new(&history, event).unwrap();
                assert!(receipt.verify(&vote.root.unwrap()));
                let votes = vec![vote.clone(), vote];
                let answer = Message::Found(Proof { receipt, votes });
                socket.send_to(&serialize(&answer).unwrap(), from).unwrap();
                lies += 1;
            }
            _ => {}
        }
    }
    lies
}

#[test]
fn a_wallet_gets_proof_that_its_payment_was_written_down() {
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));

    // The first machine is a liar, and it is also the first one that a wallet asks.
    let stop = Arc::new(AtomicBool::new(false));
    let (liar_key, liar_socket, liar_stop) = (keys[0].keypair(), sockets.remove(0), stop.clone());
    let liar = spawn(move || lie(&liar_key, &liar_socket, &liar_stop));
    let mut nodes = vec![];
    for (key, socket) in keys[1..].iter().zip(sockets) {
        let opening = mint.create_entries();
        let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }

    // The wallet only knows the addresses and the stakes. It has no copy of the ledger.
    let wallet = Wallet::new(mint.keypair(), seed, stakes.clone(), &addrs).unwrap();
    let payment = wallet.pay(bob.pubkey(), 30);
    let proof = wallet.prove(&payment, Duration::from_secs(60)).expect("no proof came");
    let vote = proof.verify(&stakes).unwrap();
    assert_eq!(proof.receipt.event, payment);
    wait_for(&nodes, "the honest ones have what was proven", |machine| {
        machine.history().iter().any(|entry| entry.id == vote.id)
            && machine.balance(&bob.pubkey()) == 30
    });

    // Bob can't pay more than he has, so he never gets a proof. What he can afford goes through.
    let bobs = Wallet::new(bob, seed, stakes.clone(), &addrs).unwrap();
    let too_much = bobs.pay(mint.pubkey(), 31);
    assert_eq!(bobs.prove(&too_much, Duration::from_secs(5)), None);
    let fine = bobs.pay(mint.pubkey(), 10);
    assert!(bobs.prove(&fine, Duration::from_secs(60)).is_some());

    // One that is changed, or has too few votes, or is checked with other stakes, is worthless.
    let mut changed = proof.clone();
    if let Event::Transaction(ref mut tr) = changed.receipt.event {
        tr.tokens = 31;
    }
    assert!(changed.verify(&stakes).is_none());
    let mut swapped = proof.clone();
    swapped.receipt.event = too_much;
    assert!(swapped.verify(&stakes).is_none());
    let mut few = proof.clone();
    few.votes.truncate(3);
    assert!(few.verify(&stakes).is_none());
    let others = vec![(mint.pubkey(), 10)].into_iter().collect();
    assert!(proof.verify(&others).is_none());

    stop.store(true, Ordering::Relaxed);
    assert!(liar.join().unwrap() > 0, "nobody asked the liar");
}

#[test]
fn every_balance_has_one_answer() {
    // Leave gaps between the keys. The lowest and the highest key are in use too.
    let key = |byte: u8| PublicKey::clone_from_slice(&[byte; 32]);
    for owners in vec![vec![], vec![7], vec![2, 4, 9], vec![0, 2, 4, 9, 255]] {
        let balances: HashMap<_, _> =
            owners.iter().map(|byte| (key(*byte), 100 + i64::from(*byte))).collect();
        let tree = BalanceTree::new(&balances);
        for byte in 0..=255 {
            let expected = balances.get(&key(byte)).cloned().unwrap_or(0);
            let (account, path) = tree.prove(&key(byte));
            assert_eq!(account.balance_of(&key(byte)), Some(expected));
            assert_eq!(account.root(&path), tree.root());

            // It may say something about others too, but never anything that isn't true.
            for other in 0..=255 {
                let truth = balances.get(&key(other)).cloned().unwrap_or(0);
                let said = account.balance_of(&key(other));
                assert!(said.is_none() || said == Some(truth), "{} about {}", byte, other);
            }
        }
    }

    // Nothing at all is the same as not being there. Any other change is a different root.
    let mut balances: HashMap<_, _> = vec![(key(2), 5), (key(4), 6)].into_iter().collect();
    let root = BalanceTree::new(&balances).root();
    balances.insert(key(3), 0);
    assert_eq!(BalanceTree::new(&balances).root(), root);
    balances.insert(key(2), 6);
    balances.insert(key(4), 5);
    assert_ne!(BalanceTree::new(&balances).root(), root);
}

/// Say that `owner` is rich, and prove it with a ledger that nobody else has.
fn rich_lie(key: &KeyPair, owner: &PublicKey) -> Statement {
    let mint = Mint::new(1_000_000);
    let mut history = mint.create_entries();
    let gift = Transaction::new(&mint.keypair(), *owner, 900_000, mint.seed());
    let last = history.last().unwrap().id;
    history.push(create_entry(&last, 0, vec![Event::Transaction(gift)]));
    let vote = SignedVote::new(&mut Tower::new(mint.seed(), 1), key, &history).unwrap();
    let acc = Accountant::replay(&history, &mint.seed(), None).unwrap();
    let tree = BalanceTree::new(&acc.balances);
    assert_eq!(vote.balances, Some(tree.root()));
    let (account, path) = tree.prove(owner);
    assert_eq!(account.balance_of(owner), Some(900_000));
    Statement { account, path, votes: vec![vote] }
}

#[test]
fn a_wallet_knows_a_balance_without_trusting_one_machine() {
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));

    // One machine sends a lie to whoever asks, and after that an old answer that was once true.
    let old_answer: Arc<Mutex<Option<Statement>>> = Arc::new(Mutex::new(None));
    let stop = Arc::new(AtomicBool::new(false));
    let (liar_key, liar_socket) = (keys[0].keypair(), sockets.remove(0));
    let (liar_old, liar_stop) = (old_answer.clone(), stop.clone());
    let liar = spawn(move || {
        liar_socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (mut buffer, mut lies) = (vec![0; 65_536], 0);
        while !liar_stop.load(Ordering::Relaxed) {
            let (len, from) = match liar_socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            if let Ok(Message::Balance(owner)) = deserialize(&buffer[..len]) {
                let old = liar_old.lock().unwrap().clone();
                for answer in vec![Some(rich_lie(&liar_key, &owner)), old].into_iter().flatten() {
                    let answer = serialize(&Message::Statement(answer)).unwrap();
                    liar_socket.send_to(&answer, from).unwrap();
                    lies += 1;
                }
            }
        }
        lies
    });
    let mut nodes = vec![];
    for (key, socket) in keys[1..].iter().zip(sockets) {
        let opening = mint.create_entries();
        let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }

    // As soon as the payment is proven, the balance has it too.
    let patience = Duration::from_secs(60);
    let wallet = Wallet::new(mint.keypair(), seed, stakes.clone(), &addrs).unwrap();
    let payment = wallet.pay(bob, 30);
    assert!(wallet.prove(&payment, patience).is_some());
    assert_eq!(wallet.balance_of(&bob, patience), Some(30));
    wait_for(&nodes, "every machine can say what bob has", |machine| {
        machine.statement(&bob).map_or(false, |s| s.account.balance_of(&bob) == Some(30))
    });
    let old = nodes[0].look(|machine| machine.statement(&bob)).unwrap();
    assert_eq!(old.verify(&bob, &stakes).unwrap().0, 30);
    *old_answer.lock().unwrap() = Some(old.clone());

    // The old answer is a real one, but not the newest any more.
    let payment = wallet.pay(bob, 12);
    assert!(wallet.prove(&payment, patience).is_some());
    assert_eq!(wallet.balance_of(&bob, patience), Some(42));
    assert_eq!(wallet.balance_of(&mint.pubkey(), patience), Some(958));
    let stranger = KeyPair::new().pubkey();
    assert_eq!(wallet.balance_of(&stranger, patience), Some(0));

    // An answer can't be changed, or used for somebody else, or believed with too few votes.
    let mut changed = old.clone();
    changed.account.tokens = 31;
    assert!(changed.verify(&bob, &stakes).is_none());
    assert!(old.verify(&mint.pubkey(), &stakes).is_none());
    assert!(old.verify(&stranger, &stakes).map_or(true, |(tokens, _)| tokens == 0));
    let mut few = old.clone();
    few.votes.truncate(3);
    assert!(few.verify(&bob, &stakes).is_none());

    // When only the liar is left, the wallet knows it has seen something newer than that.
    for node in nodes {
        node.stop();
    }
    assert_eq!(wallet.balance_of(&bob, Duration::from_secs(1)), None);
    stop.store(true, Ordering::Relaxed);
    assert!(liar.join().unwrap() > 0, "nobody asked the liar");
}

/// Leave the first payment out of a page.
fn without_a_payment(page: &Page) -> Page {
    let mut page = page.clone();
    let entry = page.entries.iter_mut().find(|entry| !entry.events.is_empty());
    entry.unwrap().events.remove(0);
    page
}

/// Write the last turn as two short ones. The hashes are the same, so they still add up.
fn with_an_extra_turn(page: &Page) -> Page {
    let mut page = page.clone();
    let mut last = page.entries.pop().unwrap();
    let before = page.entries.last().unwrap().id;
    page.entries.push(next_tick(&before, 25));
    last.num_hashes -= 25;
    page.entries.push(last);
    assert!(verify_slice(&page.entries, &page.after));
    page
}

#[test]
fn a_stranger_can_read_the_newest_turns_without_a_copy() {
    let mint = Mint::new(100_000);
    let (seed, bob) = (mint.seed(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &mint.create_entries(), &seed, &stakes, 50).unwrap())
        .collect();

    // Thirty turns with five payments in each. That is too much for one page.
    let turns = 30;
    let mut payments = vec![];
    for now in 0..turns {
        for i in 1..6 {
            let tokens = now as i64 * 5 + i;
            let payment = Event::Transaction(Transaction::new(&mint.keypair(), bob, tokens, seed));
            let message = machines[0].submit(payment.clone()).unwrap();
            deliver(&mut machines, vec![message], now);
            payments.push(payment);
        }
        play(&mut machines, now);
    }
    let liar = machines.remove(0);
    let history = liar.history()[2..].to_vec();
    assert_eq!(history.len() as u64, turns);
    let page = liar.page(None).unwrap();
    assert!(page.entries.len() < history.len());

    // A page leads to one history only, and shows every turn at its real length.
    let end = history.last().unwrap().id;
    assert!(page.leads_to(&end, 50));
    assert!(!page.leads_to(&page.after, 50));
    assert!(!without_a_payment(&page).leads_to(&end, 50));
    assert!(!with_an_extra_turn(&page).leads_to(&end, 50));

    // The first machine is a liar from now on. It has all the real votes to go with its lies.
    let mut sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let stop = Arc::new(AtomicBool::new(false));
    let (liar_socket, liar_stop) = (sockets.remove(0), stop.clone());
    let liar = spawn(move || {
        liar_socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (mut buffer, mut lies) = (vec![0; 65_536], 0);
        while !liar_stop.load(Ordering::Relaxed) {
            let (len, from) = match liar_socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            if let Ok(Message::Read(end)) = deserialize(&buffer[..len]) {
                let page = liar.page(end).or_else(|| liar.page(None)).unwrap();
                for lie in vec![without_a_payment(&page), with_an_extra_turn(&page)] {
                    let lie = serialize(&Message::Page(lie)).unwrap();
                    liar_socket.send_to(&lie, from).unwrap();
                    lies += 1;
                }
            }
        }
        lies
    });
    let start = SystemTime::now() - Duration::from_secs(turns);
    let clock = Clock::new(start, Duration::from_secs(1));
    let nodes: Vec<Node> = machines.into_iter()
        .zip(sockets)
        .map(|(machine, socket)| Node::start(machine, socket, &addrs, clock).unwrap())
        .collect();

    // The stranger has no key, and reads everything back to the first turn.
    let patience = Duration::from_secs(60);
    let visitor = Visitor::new(stakes, &addrs).unwrap();
    let all = visitor.newest_turns(1_000, 50, patience).expect("nobody could show the turns");
    assert_eq!(all.first, 0);
    assert_eq!(all.after, mint.create_entries()[1].id);
    assert!(all.entries[..turns as usize] == history[..]);

    // The turns have the same numbers when only the last few are asked for.
    let few = visitor.newest_turns(3, 50, patience).unwrap();
    assert_eq!(few.entries.len(), 3);
    assert!(few.first >= turns - 3);
    let lines = explain_turns(&few);
    assert!(lines[0].starts_with(&format!("turn {}:", few.first)), "{:?}", lines);
    assert!(lines.iter().all(|line| !line.contains("add up")), "{:?}", lines);
    let first_line = &explain_turns(&all)[1];
    assert!(first_line.contains(&format!("pays {} ", short(&bob))), "{}", first_line);

    // Knowing its signature is enough to look up a payment. Nobody can prove one that isn't there.
    let proof = visitor.find(&payments[7].seal()).unwrap();
    assert_eq!(proof.receipt.event, payments[7]);
    assert_eq!(visitor.find(&[7; 64]), None);
    assert!(visitor.balance_of(&bob, patience).unwrap() >= payments.len() as i64);

    for node in nodes {
        node.stop();
    }
    assert_eq!(visitor.newest_turns(3, 50, Duration::from_secs(1)), None);
    stop.store(true, Ordering::Relaxed);
    assert!(liar.join().unwrap() > 0, "nobody asked the liar");
}

#[test]
fn a_person_can_be_looked_up_in_the_whole_history() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let bank = mint.keypair();
    let (seller, bob, carol, dave) = (KeyPair::new(), KeyPair::new(), KeyPair::new(), KeyPair::new());
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);

    // An auction for the seller, which the bank publishes. Bob also sells some of his own coin,
    // and Dave gets paid once the bank is happy.
    let code = program_text::parse(&auction::text(&seller.pubkey(), noon)).unwrap();
    let publish = Transaction::new_program(&bank, code.clone(), seed);
    let call = |who: &KeyPair, tokens| {
        Transaction::new_program_call(who, publish.sig, tokens, vec![], seed)
    };
    let coin = Transaction::new_coin(&bob, 7, seed);
    let offer = Transaction::new_offer(&bob, coin.sig, 2, 10, seed);
    let buy = Transaction::new_offer_payment(&carol, offer.sig, 10, seed);
    let purchase = Transaction::new_purchase(&bank, dave.pubkey(), 4, seed);
    let sig = Signature::clone_from_slice(bank.sign(&purchase.sig).as_ref());
    let happy = Event::Signature { from: bank.pubkey(), tx_sig: purchase.sig, sig };
    let pay = |to: &KeyPair, tokens| {
        Event::Transaction(Transaction::new(&bank, to.pubkey(), tokens, seed))
    };
    let turns = vec![
        vec![pay(&bob, 100), pay(&carol, 100), pay(&dave, 5)],
        vec![Event::Transaction(publish.clone()), Event::Transaction(coin.clone())],
        vec![
            Event::Transaction(call(&bob, 30)),
            Event::Transaction(offer.clone()),
            Event::Transaction(purchase.clone()),
        ],
        vec![Event::Transaction(call(&carol, 50)), Event::Transaction(buy)],
        vec![happy],
        vec![Event::new_timestamp(&bank, noon)],
        vec![Event::Transaction(call(&dave, 0))],
    ];

    // Five machines write all of that down. Then the first one starts to leave things out.
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();
    for (now, events) in (0..).zip(&turns) {
        for event in events {
            let message = machines[0].submit(event.clone()).unwrap();
            deliver(&mut machines, vec![message], now);
        }
        play(&mut machines, now);
    }
    let liar = machines.remove(0);
    for (entry, events) in liar.history()[2..].iter().zip(&turns) {
        assert_eq!(entry.events, *events);
    }
    let mut sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let stop = Arc::new(AtomicBool::new(false));
    let (liar_socket, liar_stop) = (sockets.remove(0), stop.clone());
    let liar = spawn(move || {
        liar_socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (mut buffer, mut lies) = (vec![0; 65_536], 0);
        while !liar_stop.load(Ordering::Relaxed) {
            let (len, from) = match liar_socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            if let Ok(Message::Read(_)) = deserialize(&buffer[..len]) {
                let lie = Message::Page(without_a_payment(&liar.page(None).unwrap()));
                liar_socket.send_to(&serialize(&lie).unwrap(), from).unwrap();
                lies += 1;
            }
        }
        lies
    });
    let start = SystemTime::now() - Duration::from_secs(turns.len() as u64);
    let clock = Clock::new(start, Duration::from_secs(1));
    let nodes: Vec<Node> = machines.into_iter()
        .zip(sockets)
        .map(|(machine, socket)| Node::start(machine, socket, &addrs, clock).unwrap())
        .collect();

    // A visitor who knows how the ledger started can read all of it.
    let patience = Duration::from_secs(60);
    let visitor = Visitor::new(stakes, &addrs).unwrap();
    let history = visitor.whole_history(&opening, 50, patience).expect("nobody could show it");
    let other_opening = Mint::new(1_000).create_entries();
    assert_eq!(visitor.whole_history(&other_opening, 50, patience), None);
    for node in nodes {
        node.stop();
    }
    stop.store(true, Ordering::Relaxed);
    assert!(liar.join().unwrap() > 0, "nobody asked the liar");

    // Bob isn't named where he gets his bid back, or where his offer is bought.
    let name = |who: &KeyPair| short(&who.pubkey());
    let (m, s, b, c, d) = (name(&bank), name(&seller), name(&bob), name(&carol), name(&dave));
    let (p, coin, offer) = (short(&publish.sig), short(&coin.sig), short(&offer.sig));
    assert_eq!(explain_person(&history, &seed, &bob.pubkey()), vec![
        "turn 0:".to_string(),
        format!("  {} pays {} 100 threads", m, b),
        "turn 1:".to_string(),
        format!("  {} makes a new coin, {}, and has all 7 of it", b, coin),
        "turn 2:".to_string(),
        format!("  {} calls the program {} with 30 threads", b, p),
        "    it holds 30 threads now".to_string(),
        format!("  {} offers 2 of the coin {} for 10 threads, as {}", b, coin, offer),
        "turn 3:".to_string(),
        format!("  {} calls the program {} with 50 threads", c, p),
        format!("    it pays {} 30 threads", b),
        "    it holds 50 threads now".to_string(),
        format!("  {} pays 10 threads for the offer {}", c, offer),
    ]);

    // Dave gets his money when the bank signs. The seller gets hers when Dave ends the auction,
    // and that depends on whose clock counts, which only the start of the ledger tells.
    let purchase = short(&purchase.sig);
    let lines = explain_person(&history, &seed, &dave.pubkey());
    assert_eq!(lines[2], "turn 2:");
    assert!(lines[3].starts_with(&format!("  {} sets 4 threads aside as {}: ", m, purchase)), "{:?}", lines);
    assert_eq!(lines[4..6], ["turn 4:".to_string(), format!("  {} signs for {}", m, purchase)]);
    let lines = explain_person(&history, &seed, &seller.pubkey());
    assert_eq!(lines[1], format!("  {} publishes a program with {} steps, {}", m, code.len(), p));
    assert_eq!(lines[lines.len() - 4..], [
        "turn 6:".to_string(),
        format!("  {} calls the program {} with 0 threads", d, p),
        format!("    it pays {} 50 threads", s),
        "    it holds 0 threads now".to_string(),
    ]);
    let lines = explain_person(&history, &seed, &bank.pubkey());
    let first = format!("  {} starts with all the money, 1000 threads", m);
    assert_eq!(lines[..2], ["at the start:".to_string(), first]);

    // Nothing is said about a stranger, unless somebody changed the history.
    let stranger = KeyPair::new().pubkey();
    assert_eq!(explain_person(&history, &seed, &stranger), Vec::<String>::new());
    let mut changed = history.clone();
    changed[4].events.remove(0);
    assert_eq!(explain_person(&changed, &seed, &stranger), ["turn 2: (this doesn't add up)"]);
}

/// Say what somebody has in a ledger where nothing happened after `made`.
fn old_lie(key: &KeyPair, made: &Event, holding: &Holding) -> Statement {
    let mint = Mint::new(1_000);
    let mut history = mint.create_entries();
    let last = history.last().unwrap().id;
    history.push(create_entry(&last, 0, vec![made.clone()]));
    let vote = SignedVote::new(&mut Tower::new(mint.seed(), 1), key, &history).unwrap();
    let acc = Accountant::replay(&history, &mint.seed(), None).unwrap();
    let (account, path) = holding::tree(&acc.coins, &acc.programs).prove(&holding.key());
    let lie = Statement { account, path, votes: vec![vote] };

    // Someone who only listens to this machine would believe it.
    let alone = vec![(key.pubkey(), 10)].into_iter().collect();
    assert!(lie.verify_holding(holding, &alone).is_some());
    lie
}

#[test]
fn a_wallet_can_use_coins_and_programs_and_check_them() {
    let mint = Mint::new(1_000);
    let (seed, bob, carol) = (mint.seed(), KeyPair::new(), KeyPair::new());
    let (b, c) = (bob.pubkey(), carol.pubkey());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));

    // The first machine only ever talks about the moment when the coin was made.
    let stop = Arc::new(AtomicBool::new(false));
    let (liar_key, liar_socket, liar_stop) = (keys[0].keypair(), sockets.remove(0), stop.clone());
    let liar = spawn(move || {
        liar_socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (mut buffer, mut made, mut lies) = (vec![0; 65_536], None, 0);
        while !liar_stop.load(Ordering::Relaxed) {
            let (len, from) = match liar_socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            match (deserialize(&buffer[..len]), &made) {
                (Ok(Message::Event(Event::Transaction(tr))), &None) => match tr.plan {
                    Plan::Coin(_) => made = Some(Event::Transaction(tr)),
                    _ => {}
                },
                (Ok(Message::Holding(holding)), &Some(ref made)) => {
                    let lie = Message::Statement(old_lie(&liar_key, made, &holding));
                    liar_socket.send_to(&serialize(&lie).unwrap(), from).unwrap();
                    lies += 1;
                }
                _ => {}
            }
        }
        lies
    });
    let mut nodes = vec![];
    for (key, socket) in keys[1..].iter().zip(sockets) {
        let opening = mint.create_entries();
        let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }
    let open = |key| Wallet::new(key, seed, stakes.clone(), &addrs).unwrap();
    let (bank, bobs, carols) = (open(mint.keypair()), open(bob), open(carol));
    let patience = Duration::from_secs(60);

    // Bob makes as much of a coin as there can be, and sends some to Carol.
    let most = u64::max_value();
    let made = bobs.make_coin(most);
    let coin = made.get_signature().unwrap();
    assert!(bobs.prove(&made, patience).is_some());
    let sent = bobs.send_coin(coin, c, 20);
    assert!(bobs.prove(&sent, patience).is_some());
    assert_eq!(bobs.coin_balance(&coin, &b, patience), Some(most - 20));
    assert_eq!(bobs.coin_balance(&coin, &c, patience), Some(20));
    assert_eq!(bobs.coin_balance(&coin, &mint.pubkey(), patience), Some(0));

    // Plain money that is sent to the place where Carol's coins are doesn't change them.
    let hers = Holding::Coin { coin, owner: c };
    let odd = bank.pay(hers.key(), 7);
    assert!(bank.prove(&odd, patience).is_some());
    assert_eq!(bank.balance_of(&hers.key(), patience), Some(7));
    assert_eq!(bank.coin_balance(&coin, &c, patience), Some(20));

    // The bank publishes a jar. Anyone can put money in, and only Carol gets any out.
    let hex: String = c.iter().map(|byte| format!("{:02x}", byte)).collect();
    let text = format!("paid jump-if done  {} input 0 pay  done:", hex);
    let publish = bank.publish(program_text::parse(&text).unwrap());
    let jar = publish.get_signature().unwrap();
    assert!(bank.prove(&publish, patience).is_some());
    let put_in = bank.call(jar, 30, vec![]);
    assert!(bank.prove(&put_in, patience).is_some());
    assert_eq!(bank.held_by(&jar, patience), Some(30));
    let take_out = carols.call(jar, 0, vec![Value::Number(12)]);
    assert!(carols.prove(&take_out, patience).is_some());
    assert_eq!(carols.held_by(&jar, patience), Some(18));
    assert_eq!(carols.balance_of(&c, patience), Some(12));

    // Nobody writes down what isn't possible, so there is no proof of it.
    let too_much = carols.send_coin(coin, b, 21);
    assert_eq!(carols.prove(&too_much, Duration::from_secs(3)), None);
    let empty_jar = carols.call(jar, 0, vec![Value::Number(19)]);
    assert_eq!(carols.prove(&empty_jar, Duration::from_secs(3)), None);

    // An answer is only about what it was given for, and it can't be changed.
    wait_for(&nodes, "every machine can say what the jar holds", |machine| {
        machine.holding(&Holding::Program(jar)).is_some()
    });
    let real = nodes[0].look(|machine| machine.holding(&hers)).unwrap();
    assert_eq!(real.verify_holding(&hers, &stakes).unwrap().0, 20);
    assert!(real.verify(&hers.key(), &stakes).is_none());
    assert!(real.verify_holding(&Holding::Program(jar), &stakes).is_none());
    let mut changed = real.clone();
    changed.account.tokens = 21;
    assert!(changed.verify_holding(&hers, &stakes).is_none());

    for node in nodes {
        node.stop();
    }
    assert_eq!(bobs.coin_balance(&coin, &b, Duration::from_secs(1)), None);
    stop.store(true, Ordering::Relaxed);
    assert!(liar.join().unwrap() > 0, "nobody asked the liar");
}

#[test]
fn a_wallet_is_still_there_when_it_is_opened_again() {
    let folder = std::env::temp_dir().join(format!("loomi-wallet-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("bob.json");

    // One machine is enough here, since this is about the wallet.
    let (mint, key) = (Mint::new(1_000), Mint::new(10));
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = vec![socket.local_addr().unwrap()];
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(500));
    let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let node = Node::start(machine, socket, &addrs, clock).unwrap();
    let patience = Duration::from_secs(60);

    // Bob opens a wallet for the first time, gets some money, and closes it.
    let open = |path: &std::path::Path| Wallet::open(path, seed, stakes.clone(), &addrs);
    let bobs = open(&path).unwrap();
    let bob = bobs.pubkey();
    let bank = Wallet::new(mint.keypair(), seed, stakes.clone(), &addrs).unwrap();
    assert!(bank.prove(&bank.pay(bob, 30), patience).is_some());
    drop(bobs);

    // Opened again, it is the same person, and the money can still be spent.
    let bobs = open(&path).unwrap();
    assert_eq!(bobs.pubkey(), bob);
    assert_eq!(bobs.balance_of(&bob, patience), Some(30));
    assert!(bobs.prove(&bobs.pay(mint.pubkey(), 12), patience).is_some());
    assert_eq!(bobs.balance_of(&bob, patience), Some(18));
    node.stop();

    // Another file is another person. A key that exists is never written over.
    assert_ne!(open(&folder.join("carol.json")).unwrap().pubkey(), bob);
    let good = fs::read(&path).unwrap();
    assert_eq!(key_file::create(&path).err().unwrap().kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&path).unwrap(), good);

    // Damage is noticed, wherever it is. Bob gets an error and not an empty new wallet, and
    // the file stays as it is, so that somebody can still try to repair it.
    let mut numbers: Vec<u8> = key_file::read(&good).unwrap();
    for i in 0..numbers.len() {
        numbers[i] ^= 1;
        let changed: Vec<String> = numbers.iter().map(|number| number.to_string()).collect();
        let changed = format!("[{}]", changed.join(","));
        fs::write(&path, &changed).unwrap();
        assert_eq!(open(&path).err().unwrap().kind(), ErrorKind::InvalidData, "byte {}", i);
        assert_eq!(fs::read(&path).unwrap(), changed.as_bytes());
        numbers[i] ^= 1;
    }
    for damaged in vec![&good[..good.len() / 2], &b""[..], &b"[1,2,3]"[..]] {
        fs::write(&path, damaged).unwrap();
        assert_eq!(open(&path).err().unwrap().kind(), ErrorKind::InvalidData);
    }
    fs::write(&path, &good).unwrap();
    assert_eq!(open(&path).unwrap().pubkey(), bob);

    // Nobody else on this computer may read the key. If they could, the wallet says so.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(open(&path).err().unwrap().kind(), ErrorKind::PermissionDenied);
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_lock_of_a_wallet_gives_the_published_answers() {
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|byte| format!("{:02x}", byte)).collect() };
    // From RFC 4231, RFC 7914 and RFC 8439. Python and OpenSSL say the same.
    assert_eq!(hex(&hmac(b"Jefe", b"what do ya want for nothing?")),
               "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    assert_eq!(hex(&scrypt(b"", b"", 4, 1, 1)),
               "77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442\
                fcd0069ded0948f8326a753a0fc81f17e8d3e0fb2e0d3628cf35e20c38d18906");
    assert_eq!(hex(&scrypt(b"password", b"NaCl", 10, 8, 16)),
               "fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b373162\
                2eaf30d92e22a3886ff109279d9830dac727afb94a83ee6d8360cbdfa2cc0640");
    let mut key = [0; 32];
    key.iter_mut().zip(0..).for_each(|(byte, i)| *byte = i);
    let nonce = [0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let text = &b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip \
                  for the future, sunscreen would be it."[..];
    let mut data = text.to_vec();
    chacha20(&key, 1, &nonce, &mut data);
    assert_eq!(hex(&data),
               "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b\
                f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8\
                07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736\
                5af90bbf74a35be6b40b8eedf2785e42874d");
    chacha20(&key, 1, &nonce, &mut data);
    assert_eq!(&data[..], text);
}

#[test]
fn a_wallet_can_be_locked_with_a_password() {
    let folder = std::env::temp_dir().join(format!("loomi-locked-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("bob.json");
    let key = Mint::new(10);
    let (seed, stakes): (_, HashMap<_, _>) = (key.seed(), vec![(key.pubkey(), 10)].into_iter().collect());
    let addrs = vec!["127.0.0.1:9".parse().unwrap()];
    let plain = || Wallet::open(&path, seed, stakes.clone(), &addrs);
    let locked = |password: &str| Wallet::open_locked(&path, password, seed, stakes.clone(), &addrs);
    let kind = |result: std::io::Result<Wallet>| result.err().expect("it opened").kind();

    // Bob had a wallet without a password, and puts one on it.
    let bobs = plain().unwrap();
    let (bob, address) = (bobs.pubkey(), bobs.hidden_address());
    let secret = key_file::read(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(kind(locked("three brown hens")), ErrorKind::InvalidInput);
    key_file::lock(&path, "three brown hens").unwrap();
    let bobs = locked("three brown hens").unwrap();
    assert_eq!((bobs.pubkey(), bobs.hidden_address()), (bob, address));

    // Whoever finds the file learns nothing: not the secret key, and also not whose wallet it is.
    let good = fs::read(&path).unwrap();
    let numbers = |bytes: &[u8]| {
        let list: Vec<String> = bytes.iter().map(|number| number.to_string()).collect();
        list.join(",")
    };
    let text = String::from_utf8(good.clone()).unwrap();
    for part in secret.chunks(8).chain(bob.chunks(8)).chain(Some(&b"three brown hens"[..])) {
        assert!(!text.contains(&numbers(part)), "a part of it can be read");
    }
    assert_eq!(kind(plain()), ErrorKind::PermissionDenied);
    for wrong in &["", "three brown hen", "Three brown hens"] {
        assert_eq!(kind(locked(wrong)), ErrorKind::PermissionDenied, "{:?} opened it", wrong);
    }
    assert!(fs::read(&path).unwrap() == good, "a wrong password changed the file");

    // Damage isn't mistaken for a wrong password, or somebody might give up on a good one.
    let digits = text.char_indices().filter(|(_, digit)| digit.is_digit(10));
    for (place, digit) in digits.step_by(7) {
        let other = if digit == '1' { "2" } else { "1" };
        let changed = [&text[..place], other, &text[place + 1..]].concat();
        fs::write(&path, &changed).unwrap();
        assert_eq!(kind(locked("three brown hens")), ErrorKind::InvalidData, "at {}", place);
        assert_eq!(fs::read(&path).unwrap(), changed.as_bytes());
    }
    fs::write(&path, &good).unwrap();

    // The same password again gives a file that looks entirely different.
    key_file::change_password(&path, "three brown hens", "four grey geese").unwrap();
    assert_eq!(kind(locked("three brown hens")), ErrorKind::PermissionDenied);
    key_file::change_password(&path, "four grey geese", "three brown hens").unwrap();
    let again = fs::read_to_string(&path).unwrap();
    let list = |text: &str| -> Vec<String> { text.split('[').skip(1).map(|part| part.into()).collect() };
    assert!(list(&again).iter().zip(list(&text)).all(|(one, other)| *one != other));
    assert_eq!(locked("three brown hens").unwrap().pubkey(), bob);

    // A new wallet can have a password from the start, and an empty one doesn't count.
    let other = folder.join("carol.json");
    let create = |password: &str| key_file::open_or_create_locked(&other, password);
    assert_eq!(create("").err().unwrap().kind(), ErrorKind::InvalidInput);
    assert!(!other.exists());
    let carol = create("a long walk home").unwrap().pubkey();
    assert!(carol != bob && create("a long walk home").unwrap().pubkey() == carol);
    assert!(create("something else").is_err());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in &[&path, &other] {
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "something was left behind");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_same_payment_can_be_made_twice() {
    let (mint, key, bob) = (Mint::new(1_000), Mint::new(10), KeyPair::new().pubkey());
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = vec![socket.local_addr().unwrap()];
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(500));
    let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let node = Node::start(machine, socket, &addrs, clock).unwrap();
    let bank = Wallet::new(mint.keypair(), seed, stakes, &addrs).unwrap();
    let patience = Duration::from_secs(60);
    let done = |event: &Event| assert!(bank.prove(event, patience).is_some());

    // Bob gets 30 on two days. Both payments have proof, so he has to have both.
    let monday = bank.pay(bob, 30);
    done(&monday);
    let tuesday = bank.pay(bob, 30);
    done(&tuesday);
    assert_eq!(bank.balance_of(&bob, patience), Some(60));

    // The same goes for a coin and for a program. This one keeps whatever it is given.
    let made = bank.make_coin(100);
    let publish = bank.publish(program_text::parse("paid 0 less jump-if done done:").unwrap());
    done(&made);
    done(&publish);
    let (coin, program) = (made.get_signature().unwrap(), publish.get_signature().unwrap());
    for _ in 0..2 {
        done(&bank.send_coin(coin, bob, 7));
        done(&bank.call(program, 5, vec![]));
    }
    assert_eq!(bank.coin_balance(&coin, &bob, patience), Some(14));
    assert_eq!(bank.held_by(&program, patience), Some(10));

    // Handing in one payment again is still not a second payment.
    bank.hand_in(&monday);
    done(&bank.pay(mint.pubkey(), 1));
    assert_eq!(bank.balance_of(&bob, patience), Some(60));
    node.stop();
}

#[test]
fn nobody_can_tell_which_coin_was_spent() {
    let mint = Mint::new(1_000);
    let (bank, seed) = (mint.keypair(), mint.seed());
    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let (alice, bob, stranger) = (&owners[3], &owners[5], KeyPair::new().pubkey());
    let mut ledger = mint.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Everybody gets a coin of 30. One more coin has no address yet.
    let (whole, plain) = (Coin::new(30 * RING_SIZE as u64), Coin::new(50));
    for coin in &[&whole, &plain] {
        acc.process_hidden_deposit(HiddenDeposit::new(&bank, coin, seed)).unwrap();
    }
    let to: Vec<_> = owners.iter().map(|keys| (keys.address(), 30)).collect();
    let gifts = AddressedPayment::new(&[whole], &to, &seed).unwrap();
    acc.process_addressed_payment(gifts.clone(), seed).unwrap();
    let coins: Vec<_> = gifts.payment.outputs.iter().map(|output| output.amount).collect();
    let ring = acc.hidden_coins.members(&coins).unwrap();
    let coin_of = |keys: &ReceiverKeys| gifts.coins_for(keys).remove(0).0;

    // Alice pays Bob 20 with her coin, and Bob pays her 20 with his. All that anyone can see is
    // that both times it was one of the same eight.
    let pay = |from: &ReceiverKeys, to: &ReceiverKeys| {
        let to = [(to.address(), 20), (from.address(), 10)];
        RingPayment::new(&[(coin_of(from), ring.clone())], &to, &seed)
    };
    let (hers, his) = (pay(alice, bob).unwrap(), pay(bob, alice).unwrap());
    assert!(hers.verify(&seed));
    assert!(!hers.verify(b"another ledger"));
    assert_eq!(hers.rings, his.rings);
    assert_eq!(serialize(&hers).unwrap().len(), serialize(&his).unwrap().len());
    let written = serialize(&hers).unwrap();
    for coin in &coins {
        let coin = serialize(coin).unwrap();
        assert!(written.windows(32).any(|bytes| bytes == &coin[..]));
    }

    // Changing anything on the way ruins it.
    let unknown = CoinError::UnknownCoin;
    let mut bad = vec![];
    let mut other_amounts = hers.clone();
    other_amounts.hidden = his.hidden.clone();
    bad.push((other_amounts, CoinError::NotSignedByOwner));
    let mut other_mark = hers.clone();
    other_mark.proofs[0].image = his.proofs[0].image;
    bad.push((other_mark, CoinError::NotSignedByOwner));
    let mut other_ring = hers.clone();
    other_ring.rings[0].swap(0, 1);
    bad.push((other_ring, CoinError::NotSignedByOwner));
    let mut made_up = hers.clone();
    made_up.rings[0][0] = Coin::new(30).commitment();
    bad.push((made_up, unknown));
    let mut no_address = hers.clone();
    no_address.rings[0][0] = plain.commitment();
    bad.push((no_address, CoinError::UnknownCoin));
    let mut small = hers.clone();
    small.rings[0].pop();
    bad.push((small, CoinError::InvalidPayment));
    let mut same = hers.clone();
    same.rings[0][0] = same.rings[0][1];
    bad.push((same, CoinError::InvalidPayment));
    let mut unproven = hers.clone();
    unproven.proofs.clear();
    bad.push((unproven, CoinError::InvalidPayment));
    let mut open_too = hers.clone();
    open_too.hidden.images = AddressedPayment::new(&[coin_of(alice)], &[(bob.address(), 30)], &seed)
        .unwrap()
        .images;
    bad.push((open_too, CoinError::InvalidPayment));
    for (payment, error) in bad {
        let refused = acc.process_ring_payment(payment, seed);
        assert_eq!(refused, Err(AccountingError::HiddenCoin(error)));
    }

    // A ring of coins that aren't yours, or an amount that isn't in your coin, gets nowhere.
    let sent = Coin::new(30);
    assert!(RingPayment::new(&[(sent, ring.clone())], &[(bob.address(), 30)], &seed).is_none());
    let (more, right) = (Coin::new(31), Coin::new(30));
    assert!(CoinRing::new(&coin_of(alice), &ring, &more, b"x").is_none());
    let proof = CoinRing::new(&coin_of(alice), &ring, &right, b"x").unwrap();
    assert!(proof.verify(&ring, &right.commitment(), b"x"));
    assert!(!proof.verify(&ring, &more.commitment(), b"x"));
    assert!(!proof.verify(&ring, &right.commitment(), b"y"));

    // Alice's payment works once. A new one with the same coin doesn't, in a ring or openly.
    assert_eq!(acc.process_ring_payment(hers.clone(), seed), Ok(()));
    let spent = Err(AccountingError::HiddenCoin(CoinError::AlreadySpent));
    assert_eq!(acc.process_ring_payment(hers.clone(), seed), spent);
    assert_eq!(acc.process_ring_payment(pay(alice, bob).unwrap(), seed), spent);
    let open = |keys: &ReceiverKeys| {
        AddressedPayment::new(&[coin_of(keys)], &[(alice.address(), 30)], &seed).unwrap()
    };
    assert_eq!(acc.process_addressed_payment(open(alice), seed), spent);

    // The other way around, somebody who spends openly has to leave the mark too.
    let mut unmarked = open(bob);
    unmarked.images = vec![None];
    let not_signed = Err(AccountingError::HiddenCoin(CoinError::NotSignedByOwner));
    assert_eq!(acc.process_addressed_payment(unmarked, seed), not_signed);
    assert_eq!(acc.process_addressed_payment(open(bob), seed), Ok(()));
    assert_eq!(acc.process_ring_payment(his, seed), spent);
    record(acc, &mut ledger);

    // From the ledger alone, everyone finds what they have, and the marks are still known.
    let ledger: Vec<Entry> = deserialize(&serialize(&ledger).unwrap()).unwrap();
    let mut acc = Accountant::replay(&ledger, &seed, None).unwrap();
    assert_eq!(acc.process_ring_payment(hers, seed), spent);
    let total = |keys| Purse::new(&ledger, &stranger, keys).total();
    assert_eq!((total(alice), total(bob), total(&owners[0])), (40, 20, 30));
    let lines = explain(&ledger, &seed);
    let line = lines.iter().find(|line| line.contains("one of the hidden coins")).unwrap();
    let name = |coin: &Commitment| short(&serialize(coin).unwrap());
    assert!(coins.iter().all(|coin| line.contains(&name(coin))), "{}", line);
}

#[test]
fn two_coins_at_the_same_address_count_once() {
    let (bank, bob) = (ReceiverKeys::new(), ReceiverKeys::new());
    let (mint, coin) = (Mint::new(10), Coin::new(9));
    let mut ledger = mint.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let seed = mint.seed();
    acc.process_hidden_deposit(HiddenDeposit::new(&mint.keypair(), &coin, seed)).unwrap();

    // Both coins open for Bob, but they have the same key. So he could only ever spend one.
    let (first, note) = CoinNote::new(&bob.address(), 1).unwrap();
    let mut second = first.clone();
    second.tokens = 8;
    let mut bytes = serialize(&note).unwrap();
    bytes[64] ^= 1 ^ 8;
    let notes = vec![note, deserialize(&bytes).unwrap()];
    let trick = AddressedPayment::with_notes(&[coin], &[first, second], notes, &seed).unwrap();
    assert_eq!(trick.coins_for(&bob).len(), 2);
    acc.process_addressed_payment(trick, seed).unwrap();
    record(acc, &mut ledger);
    assert_eq!(Purse::new(&ledger, &mint.pubkey(), &bob).total(), 1);
    assert_eq!(Purse::new(&ledger, &mint.pubkey(), &bank).total(), 0);
}

#[test]
fn hidden_money_can_become_public_again() {
    let mint = Mint::new(1_000);
    let (bank, seed, bob) = (mint.keypair(), mint.seed(), KeyPair::new().pubkey());
    let (me, thief) = (ReceiverKeys::from_keypair(&bank), KeyPair::new().pubkey());
    let mut ledger = mint.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    let coin = me.deposit_coin(100, &seed);
    acc.process_hidden_deposit(HiddenDeposit::new(&bank, &coin, seed)).unwrap();
    assert_eq!((acc.get_balance(&mint.pubkey()), acc.hidden_total), (Some(900), 100));

    // More than there is can't even be written down. Nothing at all can't be either.
    let take = |coins: &[Coin], tokens, id| {
        HiddenWithdrawal::new(coins, &me.address(), bob, tokens, id)
    };
    assert!(take(&[coin.clone()], 101, seed).is_none());
    assert!(take(&[coin.clone()], 0, seed).is_none());

    // On the way, nobody can change who gets it, how much it is, or what is left.
    let good = take(&[coin.clone()], 30, seed).unwrap();
    assert!(good.verify());
    let mut changed = vec![good.clone(); 5];
    changed[0].to = thief;
    changed[1].tokens = 31;
    changed[2].last_id = hash(&seed);
    changed[3].payment.payment.outputs.clear();
    changed[3].payment.notes.clear();
    changed[4].tokens = 0;
    let refused = Err(AccountingError::HiddenCoin(CoinError::InvalidPayment));
    for bad in changed {
        assert!(!bad.verify());
        assert_eq!(acc.process_hidden_withdrawal(bad.clone()), refused);
        assert!(!create_entry(&seed, 0, vec![Event::HiddenWithdrawal(bad)]).verify(&seed));
    }

    // It isn't an ordinary hidden payment either. In that one, 30 would be missing.
    assert!(!good.payment.verify(&seed));

    // The good one works once. Bob has the money in public, and the rest is still hidden.
    assert_eq!(acc.process_hidden_withdrawal(good.clone()), Ok(()));
    let again = Err(AccountingError::HiddenCoin(CoinError::AlreadySpent));
    assert_eq!(acc.process_hidden_withdrawal(good.clone()), again);
    assert_eq!((acc.get_balance(&bob), acc.hidden_total), (Some(30), 70));

    // Say that somebody finds a mistake in the proofs, and makes up a coin. It can't bring
    // more public money back than was ever hidden.
    let made_up = Coin::new(500);
    acc.hidden_coins.add(&made_up.commitment()).unwrap();
    let too_much = take(&[made_up.clone()], 71, seed).unwrap();
    assert!(too_much.verify());
    let limit = Err(AccountingError::MoreThanWasHidden);
    assert_eq!(acc.process_hidden_withdrawal(too_much), limit);
    assert!(acc.hidden_coins.is_unspent(&made_up.commitment()));
    assert_eq!((acc.get_balance(&bob), acc.hidden_total), (Some(30), 70));
    record(acc, &mut ledger);

    // From the ledger alone the owner finds the change, and can take out the rest of it. That
    // coin came with a note, so its address has to sign.
    let mut acc = Accountant::replay(&ledger, &seed, None).unwrap();
    assert_eq!((acc.get_balance(&bob), acc.hidden_total), (Some(30), 70));
    assert_eq!(Purse::new(&ledger, &mint.pubkey(), &me).total(), 70);
    let change = good.payment.coins_for(&me).remove(0).0;
    let rest = take(&[change], 70, seed).unwrap();
    let mut unsigned = rest.clone();
    unsigned.payment.signatures = vec![None];
    let not_signed = Err(AccountingError::HiddenCoin(CoinError::NotSignedByOwner));
    assert_eq!(acc.process_hidden_withdrawal(unsigned), not_signed);
    assert_eq!(acc.process_hidden_withdrawal(rest), Ok(()));
    assert_eq!((acc.get_balance(&bob), acc.hidden_total), (Some(100), 0));
    record(acc, &mut ledger);
    assert_eq!(Purse::new(&ledger, &mint.pubkey(), &me).total(), 0);

    // The explorer shows both to anyone, and to Bob too, but not how much was left.
    let name = short(&serialize(&coin.commitment()).unwrap());
    let line = format!("  someone takes 30 threads out of hidden coins {} for {}, ", name, short(&bob));
    let lines = explain_person(&ledger, &seed, &bob);
    assert!(lines[1].starts_with(&line), "{:?}", lines);
    assert!(lines.iter().all(|line| !line.contains("add up")), "{:?}", lines);
    assert_eq!(lines.len(), 4);
}

#[test]
fn a_coin_gets_lost_in_the_crowd() {
    let to = OneTimeAddress::new(&ReceiverKeys::new().address()).unwrap();
    let coins: Vec<_> = (0..64).map(|tokens| Coin::new(tokens).commitment()).collect();
    let mut crowd = Crowd::default();
    for coin in &coins[..RING_SIZE - 1] {
        crowd.add(&to, coin);
    }

    // A coin that isn't in there, or that has too few others around it, can't hide.
    assert!(crowd.around(&coins[0]).is_none());
    assert!(crowd.around(&coins[60]).is_none());
    for coin in &coins[RING_SIZE - 1..] {
        crowd.add(&to, coin);
    }

    // Someone wrote down an address that isn't one. With that in a ring, nobody could sign.
    let nobody: OneTimeAddress = deserialize(&[255u8; 64]).unwrap();
    crowd.add(&nobody, &Coin::new(1).commitment());
    assert_eq!(crowd.len(), 64);

    // Every ring has the real coin and seven different others, and not always the same ones.
    let mut picked = vec![0; 64];
    for i in 0..320 {
        let real = &coins[i % 64];
        let ring = crowd.around(real).unwrap();
        assert_eq!(ring.len(), RING_SIZE);
        let places: Vec<_> =
            ring.iter().map(|(_, coin)| coins.iter().position(|c| c == coin).unwrap()).collect();
        assert!(places.contains(&(i % 64)));
        assert!((0..RING_SIZE).all(|i| !places[..i].contains(&places[i])), "{:?}", places);
        for place in places.into_iter().filter(|place| *place != i % 64) {
            picked[place] += 1;
        }
    }

    // Newer coins are picked more often, because people spend those more often. But an old one
    // that is really spent isn't alone either: each of them is picked too.
    let count = |range: std::ops::Range<usize>| picked[range].iter().sum::<i32>();
    assert_eq!(count(0..64), 320 * 7);
    assert!(count(48..64) > 2 * count(0..16), "{:?}", picked);
    assert!(count(0..16) > 100, "{:?}", picked);

    // A coin that was spent openly can't be the real one any more, so it hides nobody.
    crowd.remove(&coins[63..]);
    assert_eq!(crowd.len(), 63);
    assert!(crowd.around(&coins[63]).is_none());
}

#[test]
fn a_stranger_and_an_owner_read_the_same_ledger() {
    let mint = Mint::new(1_000);
    let (seed, bank) = (mint.seed(), mint.keypair());
    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let (alice, bob, carol) = (&owners[0], ReceiverKeys::new(), KeyPair::new().pubkey());
    let nobody = KeyPair::new().pubkey();
    let mut ledger = mint.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);

    // Alice has a hidden coin of 30, and the others have 31 to 37.
    for (i, keys) in owners.iter().enumerate() {
        let (coin, note) = CoinNote::new(&keys.address(), 30 + i as u64).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i as u8]));
        acc.process_hidden_deposit(deposit).unwrap();
    }
    record(acc, &mut ledger);
    let coins: Vec<Coin> = owners.iter()
        .zip(ledger.iter().flat_map(|entry| &entry.events).skip(1))
        .map(|(keys, event)| match *event {
            Event::HiddenDeposit(ref deposit) => {
                deposit.note.unwrap().open(keys, &deposit.coin).unwrap().0
            }
            _ => panic!("only deposits so far"),
        })
        .collect();
    let mine = coins[0].commitment();

    // She pays Bob 12 and Carol 3 of it. Bob is new, and Carol gets hers in public.
    let mut acc = Accountant::replay(&ledger, &seed, None).unwrap();
    let names: Vec<_> = coins.iter().map(|coin| coin.commitment()).collect();
    let ring = acc.hidden_coins.members(&names).unwrap();
    let to = [(bob.address(), 12), (alice.address(), 15)];
    let payout = Some(Payout { to: carol, tokens: 3 });
    let paid = RingPayment::with_payout(&[(coins[0].clone(), ring)], &to, payout, &seed).unwrap();
    let image = paid.proofs[0].image;
    let created = paid.hidden.payment.outputs[0].amount;
    acc.process_ring_payment(paid, seed).unwrap();
    record(acc, &mut ledger);

    // A stranger sees the 3. The rest came from any of the eight, so what is left can be up to
    // 34 as far as anyone can tell.
    let stranger = Stranger::new(&ledger);
    assert_eq!(stranger.candidates(&image).map(|coins| coins.len()), Some(RING_SIZE));
    assert_eq!((stranger.most(&mine), stranger.most(&created)), (Some(30), Some(34)));
    let last = |lines: Vec<String>| lines.last().unwrap().clone();
    let seen = last(explain_to_stranger(&ledger, &seed));
    let whole = format!("  {} gets 3 threads out of hiding, and someone may get more in secret. it comes \
                         from one of 8 coins, and the new coins hold 34 threads at most together", short(&carol));
    assert_eq!(seen, whole);

    // Everybody in it can read their own part of the same line, and nobody else can.
    let no_keys = ReceiverKeys::new();
    let read = |person, keys| explain_to_owner(&ledger, &seed, person, keys);
    let hers = read(&nobody, alice);
    assert_eq!(hers.len(), 4, "{:?}", hers);
    assert!(hers[1].starts_with(&format!("  {} hides 30 threads for you", short(&mint.pubkey()))));
    assert_eq!(hers[3], format!("  you use 30 threads. {} gets 3 threads of it in public, someone gets \
                                 12 threads in secret, and you get 15 threads back", short(&carol)));
    let his = "  someone sends you 12 threads in secret. nobody else can see how much, or that it is you";
    assert_eq!(last(read(&nobody, &bob)), his);
    assert_eq!(last(read(&carol, &no_keys)), "  someone gives you 3 threads in public");
    assert!(read(&nobody, &no_keys).is_empty());

    // Then the seven others all name their coins. That leaves only hers, and a stranger can work
    // out which one she used. It isn't her fault, but the explorer shouldn't hide it.
    let mut acc = Accountant::replay(&ledger, &seed, None).unwrap();
    let sum = (31..38).sum();
    let open = AddressedPayment::new(&coins[1..], &[(bob.address(), sum)], &seed).unwrap();
    acc.process_addressed_payment(open, seed).unwrap();
    record(acc, &mut ledger);
    let stranger = Stranger::new(&ledger);
    assert_eq!(stranger.candidates(&image), Some(&[mine][..]));
    assert_eq!(stranger.most(&created), Some(27));
    let name = short(&serialize(&mine).unwrap());
    let lines = explain_to_stranger(&ledger, &seed);
    let given_away = format!("it can only come from the coin {}", name);
    assert_eq!(lines.iter().filter(|line| line.contains(&given_away)).count(), 1, "{:?}", lines);

    // Changing the ledger shows in both.
    ledger[3].num_hashes += 1;
    for lines in vec![
        explain_to_stranger(&ledger, &seed),
        explain_to_owner(&ledger, &seed, &nobody, alice),
    ] {
        assert!(lines.iter().any(|line| line.contains("doesn't add up")), "{:?}", lines);
    }
}

#[test]
fn a_machine_checks_the_same_event_only_once() {
    let (mint, bob) = (Mint::new(1_000), KeyPair::new().pubkey());
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();

    // An impatient wallet sends its payment again and again, before and after it is written.
    let payment = Transaction::new(&mint.keypair(), bob, 30, seed);
    for now in 0..6 {
        let again = Message::Event(Event::Transaction(payment.clone()));
        deliver(&mut machines, vec![again.clone(), again], now);
        play(&mut machines, now);
    }
    for machine in &machines {
        assert_eq!((machine.balance(&bob), machine.checks()), (30, 1));
    }

    // The same signature under something else is not the same event. It doesn't get through, and
    // a bad one isn't remembered as a good one.
    let mut changed = payment.clone();
    changed.tokens = 40;
    changed.plan = Plan::new_payment(40, bob);
    for tries in 1..3 {
        assert!(machines[0].submit(Event::Transaction(changed.clone())).is_none());
        assert_eq!(machines[0].checks(), 1 + tries);
    }
}

#[test]
fn a_wallet_never_names_the_coin_it_spends() {
    let (mint, key, carol) = (Mint::new(1_000), Mint::new(10), KeyPair::new().pubkey());
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = vec![socket.local_addr().unwrap()];
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let node = Node::start(machine, socket, &addrs, clock).unwrap();
    let open = |key| Wallet::new(key, seed, stakes.clone(), &addrs).unwrap();
    let (bank, alice, bob) = (open(mint.keypair()), open(KeyPair::new()), open(KeyPair::new()));
    let patience = Duration::from_secs(60);
    let done = |wallet: &Wallet, event: &Event| assert!(wallet.prove(event, patience).is_some());
    let purse = |wallet: &Wallet| wallet.purse(&opening, 50, patience).expect("no history came");

    // Alice hides 20. With only seven coins in the ledger she can't pay in private yet, and her
    // wallet doesn't do it in some other way.
    done(&bank, &bank.pay(alice.pubkey(), 20));
    let mine = alice.hide(20);
    done(&alice, &mine);
    let others: Vec<Event> = (0..RING_SIZE - 2).map(|_| bank.hide(5)).collect();
    others.iter().for_each(|event| done(&bank, event));
    let early = purse(&alice);
    assert_eq!((early.total(), early.crowd()), (20, RING_SIZE - 1));
    assert!(alice.pay_hidden(&early, &bob.hidden_address(), 8).is_none());
    assert!(alice.unhide(&early, carol, 8).is_none());

    // One more, and she can. What she spends is money that she only just hid.
    done(&bank, &bank.hide(5));
    let paid = alice.pay_hidden(&purse(&alice), &bob.hidden_address(), 8).unwrap();
    done(&alice, &paid);
    assert_eq!((purse(&alice).total(), purse(&bob).total()), (12, 8));

    // Bob takes 3 of it out for Carol. Everyone sees the 3, but not where it came from.
    let taken = bob.unhide(&purse(&bob), carol, 3).unwrap();
    done(&bob, &taken);
    assert_eq!(bob.balance_of(&carol, patience), Some(3));
    assert_eq!((purse(&bob).total(), purse(&bob).crowd()), (5, 11));
    let read = |wallet: &Wallet| wallet.hidden_story(&opening, 50, patience).unwrap().join("\n");
    assert!(read(&alice).contains("someone gets 8 threads in secret, and you get 12 threads back"));
    assert!(read(&bob).contains("someone sends you 8 threads in secret"));

    // Nobody can change what is taken out, or for whom.
    let (payment, last_id) = match taken.clone() {
        Event::RingPayment { payment, last_id } => (payment, last_id),
        other => panic!("{:?} names its coin", other),
    };
    let payout = payment.payout.clone().unwrap();
    let mut changes = vec![Some(payout.clone()), Some(payout.clone()), Some(payout), None];
    changes[0].as_mut().unwrap().to = mint.pubkey();
    changes[1].as_mut().unwrap().tokens = 4;
    changes[2].as_mut().unwrap().tokens = 0;
    for payout in changes {
        let mut changed = payment.clone();
        changed.payout = payout;
        assert!(!changed.verify(&last_id));
    }

    // Read the ledger like a stranger. Alice's coin is in her payment, but among seven others.
    let machine = node.stop();
    let coin = match mine {
        Event::HiddenDeposit(ref deposit) => deposit.coin,
        _ => panic!("that was no deposit"),
    };
    let mut rings = 0;
    for event in machine.history().iter().flat_map(|entry| &entry.events) {
        match *event {
            Event::Transaction(_) | Event::HiddenDeposit(_) => {}
            Event::RingPayment { ref payment, .. } => {
                assert!(payment.rings.iter().all(|ring| ring.len() == RING_SIZE));
                rings += payment.rings.len();
            }
            ref other => panic!("{:?} names its coin", other),
        }
    }
    assert_eq!(rings, 2);
    match paid {
        Event::RingPayment { ref payment, .. } => assert!(payment.rings[0].contains(&coin)),
        _ => panic!("she named her coin"),
    }
    let acc = Accountant::replay(machine.history(), &seed, None).unwrap();
    assert_eq!(acc.hidden_total, 20 + 7 * 5 - 3);
    let public: i64 = acc.balances.values().sum();
    assert_eq!(public as u64 + acc.hidden_total, 1_000);
    let lines = explain_person(machine.history(), &seed, &carol);
    assert_eq!(lines.len(), 2);
    assert!(lines[1].contains(&format!("gives {} 3 threads in public", short(&carol))), "{:?}", lines);
}

#[test]
fn a_wallet_can_take_money_out_of_hiding() {
    let (mint, key, bob) = (Mint::new(1_010), Mint::new(10), KeyPair::new().pubkey());
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = vec![socket.local_addr().unwrap()];
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let node = Node::start(machine, socket, &addrs, clock).unwrap();
    let bank = Wallet::new(mint.keypair(), seed, stakes.clone(), &addrs).unwrap();
    let patience = Duration::from_secs(60);
    let purse = || bank.purse(&opening, 50, patience).expect("no history came");

    // A friend hides some coins too, so that there is a crowd.
    let friend = Wallet::new(KeyPair::new(), seed, stakes, &addrs).unwrap();
    assert!(bank.prove(&bank.pay(friend.pubkey(), 10), patience).is_some());
    let crowd: Vec<Event> = (1..RING_SIZE).map(|_| friend.hide(1)).collect();
    assert!(crowd.iter().all(|event| friend.prove(event, patience).is_some()));

    assert!(bank.prove(&bank.hide(100), patience).is_some());
    let full = purse();
    assert!(bank.unhide(&full, bob, 101).is_none());
    let taken = bank.unhide(&full, bob, 30).unwrap();
    assert!(bank.prove(&taken, patience).is_some());
    assert_eq!(bank.balance_of(&bob, patience), Some(30));
    assert_eq!(bank.balance_of(&mint.pubkey(), patience), Some(900));
    assert_eq!(purse().total(), 70);
    node.stop();
}

#[test]
fn a_wallet_can_pay_without_showing_the_amount() {
    let folder = std::env::temp_dir().join(format!("loomi-hidden-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..4).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let mut nodes = vec![];
    for (key, socket) in keys.iter().zip(sockets) {
        let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }
    let open = |name: &str| Wallet::open(&folder.join(name), seed, stakes.clone(), &addrs).unwrap();
    let (alice, bob, carol) = (open("alice"), open("bob"), open("carol"));
    let patience = Duration::from_secs(60);
    let purse = |wallet: &Wallet| wallet.purse(&opening, 50, patience).expect("no history came");
    // A receiver isn't told about a payment, so they may look before every machine has it.
    let arrived = |event: &Event| {
        wait_for(&nodes, "all have decided on a payment", |m| m.find(&event.seal()).is_some());
    };

    // Alice gets public money and hides most of it. That part everyone can see.
    let bank = Wallet::new(mint.keypair(), seed, stakes.clone(), &addrs).unwrap();
    assert!(bank.prove(&bank.pay(alice.pubkey(), 100), patience).is_some());
    let crowd: Vec<Event> = (1..RING_SIZE).map(|_| bank.hide(1)).collect();
    assert!(crowd.iter().all(|event| bank.prove(event, patience).is_some()));
    assert!(alice.prove(&alice.hide(80), patience).is_some());
    assert_eq!(alice.balance_of(&alice.pubkey(), patience), Some(20));

    // Nothing but her key file is needed to find it again.
    let address = alice.hidden_address();
    drop(alice);
    let alice = open("alice");
    assert_eq!(alice.hidden_address(), address);
    let before = purse(&alice);
    assert_eq!(before.total(), 80);
    assert_eq!(purse(&bob).total(), 0);

    // She pays Bob 30 of it. Every machine writes it down, and only the two of them can tell.
    assert!(alice.pay_hidden(&before, &bob.hidden_address(), 81).is_none());
    let paid = alice.pay_hidden(&before, &bob.hidden_address(), 30).unwrap();
    assert!(alice.prove(&paid, patience).is_some());
    arrived(&paid);
    drop(bob);
    let bob = open("bob");
    assert_eq!((purse(&alice).total(), purse(&bob).total(), purse(&carol).total()), (50, 30, 0));

    // Bob can use what he got. The change comes back to him.
    let passed_on = bob.pay_hidden(&purse(&bob), &carol.hidden_address(), 12).unwrap();
    assert!(bob.prove(&passed_on, patience).is_some());
    arrived(&passed_on);
    assert_eq!((purse(&alice).total(), purse(&bob).total(), purse(&carol).total()), (50, 18, 12));

    // The coin in Alice's old purse is spent, so no machine writes down a second payment with it.
    let twice = alice.pay_hidden(&before, &carol.hidden_address(), 30).unwrap();
    assert_eq!(alice.prove(&twice, Duration::from_secs(3)), None);

    // The same purse and a payment of everything look just like the first one from outside.
    let all = alice.pay_hidden(&before, &bob.hidden_address(), 80).unwrap();
    assert_eq!(serialize(&all).unwrap().len(), serialize(&paid).unwrap().len());
    let history = nodes[0].look(|machine| machine.history().to_vec());
    let lines = explain(&history, &seed);
    let hidden: Vec<_> = lines.iter().filter(|line| line.contains("amounts are hidden")).collect();
    assert_eq!(hidden.len(), 2, "{:?}", lines);
    let known = serialize(&bob.hidden_address()).unwrap();
    let written = serialize(&paid).unwrap();
    for part in known.chunks(32).chain(Some(&bob.pubkey()[..])) {
        assert!(written.windows(32).all(|bytes| bytes != part), "the ledger names bob");
    }
    for node in nodes {
        node.stop();
    }
    fs::remove_dir_all(&folder).unwrap();
}

/// Answer questions with what `machine` knows, which never changes, until told to stop.
fn answer_from_the_past<F>(machine: Machine, socket: UdpSocket, stop: Arc<AtomicBool>, change: F)
where
    F: Fn(Message) -> Vec<Message> + Send + 'static,
{
    socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    spawn(move || {
        let (mut machine, mut buffer) = (machine, vec![0; 65_536]);
        while !stop.load(Ordering::Relaxed) {
            let (len, from) = match socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            let answers = match deserialize(&buffer[..len]) {
                Ok(Message::Event(_)) | Ok(Message::Piece(_)) => continue,
                Ok(Message::Vote(_)) | Ok(Message::Pledge(_)) => continue,
                Ok(question) => machine.receive(question, 0),
                Err(_) => continue,
            };
            for answer in answers.into_iter().flat_map(&change) {
                socket.send_to(&serialize(&answer).unwrap(), from).unwrap();
            }
        }
    });
}

#[test]
fn a_wallet_can_say_which_machine_lied() {
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..7).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &mint.create_entries(), &seed, &stakes, 50).unwrap())
        .collect();
    let first = Transaction::new(&mint.keypair(), bob, 30, seed);
    let coin = Transaction::new_coin(&mint.keypair(), 100, seed);
    for event in vec![Event::Transaction(first.clone()), Event::Transaction(coin.clone())] {
        let message = machines[0].submit(event).unwrap();
        deliver(&mut machines, vec![message], 0);
    }
    for now in 0..4 {
        play(&mut machines, now);
    }

    let mut sockets: Vec<UdpSocket> =
        (0..7).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let stop = Arc::new(AtomicBool::new(false));

    // The first one changes something in each answer. It leaves the real votes in.
    answer_from_the_past(machines.remove(0), sockets.remove(0), stop.clone(), |mut answer| {
        match answer {
            Message::Found(ref mut proof) => proof.receipt.path.clear(),
            Message::Statement(ref mut statement) => statement.account.tokens += 900,
            Message::Page(ref mut page) => *page = without_a_payment(page),
            _ => {}
        }
        vec![answer]
    });

    // The second one is honest, but it stopped hearing anything new. It also sends an answer
    // to something that it wasn't asked, as if that had been on the way for long.
    let late = machines[0].statement(&mint.pubkey()).map(Message::Statement).unwrap();
    answer_from_the_past(machines.remove(0), sockets.remove(0), stop.clone(), move |answer| {
        vec![late.clone(), answer]
    });

    let clock = Clock::new(SystemTime::now() - Duration::from_secs(4), Duration::from_secs(1));
    let nodes: Vec<Node> = machines.into_iter()
        .zip(sockets)
        .map(|(machine, socket)| Node::start(machine, socket, &addrs, clock).unwrap())
        .collect();
    let patience = Duration::from_secs(60);

    // Whatever is asked, the lie is noticed, and the right answer still comes.
    let visitor = || Visitor::new(stakes.clone(), &addrs).unwrap();
    let find = visitor();
    let proof = find.find(&first.sig).unwrap();
    assert_eq!(proof.receipt.event, Event::Transaction(first));
    assert_eq!(find.lies(&addrs[0]), 1);
    let balance = visitor();
    assert_eq!(balance.balance_of(&bob, patience), Some(30));
    let amount = visitor();
    let holding = Holding::Coin { coin: coin.sig, owner: mint.pubkey() };
    assert_eq!(amount.amount_of(&holding, patience), Some(100));
    let turns = visitor();
    assert!(turns.newest_turns(4, 50, patience).is_some());
    for visitor in vec![&find, &balance, &amount, &turns] {
        assert!(visitor.lies(&addrs[0]) > 0);
        assert!(addrs[1..].iter().all(|addr| visitor.lies(addr) == 0));
    }

    // After a new payment the second machine is out of date. That is still not a lie.
    let bank = Wallet::new(mint.keypair(), seed, stakes.clone(), &addrs).unwrap();
    assert!(bank.prove(&bank.pay(bob, 12), patience).is_some());
    assert_eq!(bank.balance_of(&bob, patience), Some(42));
    assert!(bank.lies(&addrs[0]) > 0);
    assert!(addrs[1..].iter().all(|addr| bank.lies(addr) == 0));

    // Somebody who isn't one of the machines isn't counted, whatever they send.
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    assert_eq!(bank.lies(&stranger.local_addr().unwrap()), 0);
    stop.store(true, Ordering::Relaxed);
    for node in nodes {
        node.stop();
    }
}

#[test]
fn a_reader_checks_the_same_event_only_once() {
    let (mint, key, bob) = (Mint::new(1_000), Mint::new(10), KeyPair::new().pubkey());
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let mut machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
    for tokens in 1..4 {
        let payment = Transaction::new(&mint.keypair(), bob, tokens, seed);
        machine.submit(Event::Transaction(payment)).unwrap();
    }
    machine.take_turn(0);
    let page = machine.page(None).unwrap();
    let end = machine.history().last().unwrap().id;

    // Somebody who reads it all three times still has only three payments to check.
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = vec![socket.local_addr().unwrap()];
    let stop = Arc::new(AtomicBool::new(false));
    answer_from_the_past(machine, socket, stop.clone(), |answer| vec![answer]);
    let visitor = Visitor::new(stakes, &addrs).unwrap();
    for _ in 0..3 {
        let history = visitor.whole_history(&opening, 50, Duration::from_secs(60)).unwrap();
        assert_eq!(history[2..], page.entries[..]);
        assert_eq!(visitor.checks(), 3);
    }
    stop.store(true, Ordering::Relaxed);

    // The hashes only cover the signature of a payment. So one with a different amount under a
    // signature that was seen before has to be looked at again.
    let mut checked = Checked::default();
    assert!(page.leads_to_with(&end, 50, |event| checked.verify(event)));
    let mut changed = page.clone();
    match changed.entries[0].events[0] {
        Event::Transaction(ref mut tr) => {
            tr.tokens = 900;
            tr.plan = Plan::new_payment(900, bob);
        }
        _ => panic!("that was no payment"),
    }
    assert!(verify_hashes(&changed.entries, &changed.after));
    assert!(!changed.leads_to_with(&end, 50, |event| checked.verify(event)));
}

#[test]
fn the_private_payment_demo_runs_from_start_to_finish() {
    let demo = Command::new(env!("CARGO_BIN_EXE_private-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order. The amounts come from the wallets and the machines.
    let mut rest = &text[..];
    for line in &[
        "alice hides 40",
        "alice pays dave 35 in secret. all five machines checked it",
        "dave's wallet finds 35",
        "dave pays bob 12 in secret. all five machines checked it",
        "bob's wallet finds 57",
        "bob pays carol 20 in secret. all five machines checked it",
        "dave uses the coin with 35 in it again. nobody could prove it",
        "carol takes out 25 in public. all five machines checked it",
        "the real one: 5 of 5 machines say it is valid",
        "with 900 instead of 25: 0 of 5 machines say it is valid",
        "a stranger: someone pays someone in secret. it comes from one of 8 coins",
        "alice: you use 40 threads. someone gets 35 threads in secret, and you get 5 threads back",
        "dave: someone sends you 35 threads in secret",
        "a stranger: carol gets 25 threads out of hiding",
        "dave isn't in there",
        "alice 35, bob 37, carol 40, dave 23",
        "what can still be seen",
        "one of these hid the coin: alice, bob, carol",
        "laid side by side",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    let same = "alice 30, bob 55, carol 80, dave 0, the bank 700, and 135 is hidden";
    let says = rest.lines().filter_map(|line| line.split(" says: ").nth(1));
    assert_eq!(says.collect::<Vec<_>>(), vec![same; 5], "{}", text);

    // A stranger reads three secret payments, and nothing about dave or the amounts in them.
    let seen: Vec<_> = text.lines().filter(|line| line.contains("a stranger: ")).collect();
    let secret = seen.iter().filter(|line| line.contains("someone pays someone in secret"));
    assert_eq!(secret.count(), 3, "{}", text);
    assert!(seen.iter().all(|line| !line.contains("dave")), "{}", text);
    assert!(!text.contains("add up)"), "{}", text);
}

#[test]
fn even_a_full_turn_fits_on_a_page() {
    let mint = Mint::new(1_000_000);
    let (seed, bob) = (mint.seed(), KeyPair::new().pubkey());
    let stakes = vec![(mint.pubkey(), 10)].into_iter().collect();
    let opening = mint.create_entries();
    let mut machine = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    for tokens in 1..501 {
        let payment = Transaction::new(&mint.keypair(), bob, tokens, seed);
        machine.submit(Event::Transaction(payment)).unwrap();
    }
    machine.take_turn(0);
    assert!(machine.history()[2].events.len() < 500, "they all fit into one turn");

    // The most that UDP can carry in one packet is 65,507 bytes.
    let page = machine.page(None).unwrap();
    assert_eq!(page.entries, &machine.history()[2..]);
    let size = serialize(&Message::Page(page)).unwrap().len();
    assert!(size <= 65_507, "the page has {} bytes", size);
}

#[test]
fn a_program_can_remember_something_about_everyone() {
    let text = "
        1  caller  recall                       # did this person vote before?
        1  caller  1  remember
        0  equal  require

        0  input 0                              # one more vote for this choice
        0  input 0  recall  1  add  remember
    ";
    let code = program_text::parse(text).unwrap();
    assert_eq!(program_text::parse(&program_text::write(&code)).unwrap(), code);

    // Twelve people vote, which is more than there are memory slots. One of them does it twice.
    let mint = Mint::new(1_000);
    let seed = mint.seed();
    let stakes = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut machine =
        Machine::new(mint.keypair(), &mint.create_entries(), &seed, &stakes, 50).unwrap();
    let publish = Transaction::new_program(&mint.keypair(), code, seed);
    let poll = publish.sig;
    machine.submit(Event::Transaction(publish)).unwrap();
    let voters: Vec<KeyPair> = (0..12).map(|_| KeyPair::new()).collect();
    let mut vote = |voter: &KeyPair, choice| {
        let choice = vec![Value::Number(choice)];
        let call = Transaction::new_program_call(voter, poll, 0, choice, seed);
        machine.submit(Event::Transaction(call)).unwrap();
    };
    for (i, voter) in voters.iter().enumerate() {
        vote(voter, if i < 7 { 100 } else { 200 });
    }
    vote(&voters[0], 200);
    machine.take_turn(0);
    assert_eq!(machine.history()[2].events.len(), 13);

    // Whoever reads the ledger comes to the same count.
    let acc = Accountant::replay(machine.history(), &seed, None).unwrap();
    let program = acc.programs.get(&poll).unwrap();
    let count = |choice| program.recall(Value::Number(0), Value::Number(choice));
    assert_eq!((count(100), count(200)), (Value::Number(7), Value::Number(5)));
    // Nobody voted for this one. That reads as zero, like an empty slot.
    assert_eq!(count(300), Value::Number(0));
}

#[test]
fn a_program_can_hold_and_pay_out_coins_that_people_made() {
    let mint = Mint::new(1_000);
    let (seed, founder) = (mint.seed(), mint.keypair());
    let (bob, carol) = (KeyPair::new(), KeyPair::new());
    let shares = Transaction::new_coin(&founder, 100, seed);
    let fakes = Transaction::new_coin(&carol, 100, seed);
    let (share, fake) = (shares.sig, fakes.sig);

    // A booth that sells shares for one each, and takes them back for the same price.
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{:02x}", b)).collect() };
    let text = format!("
        coin  0  equal  jump-if sell
        coin  {share}  equal  require                    # no other coin counts
        caller  {founder}  equal  jump-if done           # more shares to sell
        caller  coins-paid  pay                          # somebody wants out
        jump done
        sell:
        caller  {share}  paid  pay-coins
        done:
    ", share = hex(&share), founder = hex(&mint.pubkey()));
    let code = program_text::parse(&text).unwrap();
    assert_eq!(program_text::parse(&program_text::write(&code)).unwrap(), code);
    let publish = Transaction::new_program(&founder, code, seed);
    let booth = publish.sig;

    let stakes = vec![(mint.pubkey(), 10)].into_iter().collect();
    let opening = mint.create_entries();
    let mut machine = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let with_coins = |who: &KeyPair, coin, amount| {
        Transaction::new_program_call_with_coins(who, booth, 0, (coin, amount), vec![], seed)
    };
    let with_money = |who: &KeyPair, tokens| {
        Transaction::new_program_call(who, booth, tokens, vec![], seed)
    };
    let good = vec![
        shares,
        fakes,
        publish,
        with_coins(&founder, share, 40),
        Transaction::new(&founder, bob.pubkey(), 50, seed),
        with_money(&bob, 30),
        with_coins(&bob, share, 10),
    ];
    let refused = vec![
        // The booth has only 20 left, Bob too, and Carol's coin is worth nothing here.
        with_money(&bob, 21),
        with_coins(&bob, share, 21),
        with_coins(&carol, fake, 5),
        // A coin that nobody made.
        with_coins(&bob, booth, 1),
    ];
    let good: Vec<Event> = good.into_iter().map(Event::Transaction).collect();
    for event in good.iter().cloned().chain(refused.into_iter().map(Event::Transaction)) {
        machine.submit(event).unwrap();
    }
    machine.take_turn(0);
    assert_eq!(machine.history()[2].events, good);

    // Whoever reads the ledger finds every share and all the money.
    let acc = Accountant::replay(machine.history(), &seed, None).unwrap();
    let program = acc.programs.get(&booth).unwrap();
    assert_eq!((program.held, program.coins(&share), program.coins(&fake)), (20, 20, 0));
    assert_eq!(acc.coins.balance(&share, &bob.pubkey()), 20);
    assert_eq!(acc.coins.balance(&share, &mint.pubkey()), 60);
    assert_eq!(acc.coins.balance(&fake, &carol.pubkey()), 100);
    assert_eq!(acc.get_balance(&bob.pubkey()), Some(30));

    // The votes cover it, so it can be proven to somebody without a copy.
    let holding = Holding::ProgramCoin { program: booth, coin: share };
    let proof = machine.holding(&holding).unwrap();
    assert_eq!(proof.verify_holding(&holding, &stakes).unwrap().0, 20);

    let told = explain_person(machine.history(), &seed, &bob.pubkey()).join("\n");
    for line in &[
        format!("it pays {} 30 of the coin {}", short(&bob.pubkey()), short(&share)),
        format!("with 0 threads and 10 of the coin {}", short(&share)),
        format!("it holds 20 of the coin {} now", short(&share)),
    ] {
        assert!(told.contains(line), "{:?} is missing in\n{}", line, told);
    }
}

#[test]
fn a_program_can_call_another_one() {
    let mint = Mint::new(1_000);
    let (seed, founder) = (mint.seed(), mint.keypair());
    let (bob, carol) = (KeyPair::new(), KeyPair::new());
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{:02x}", b)).collect() };
    let publish = |text: &str| {
        let code = program_text::parse(text).unwrap();
        assert_eq!(program_text::parse(&program_text::write(&code)).unwrap(), code);
        Transaction::new_program(&founder, code, seed)
    };

    // A till that anyone can put money in. Only the program it belongs to can take some out.
    let till = publish(&format!("
        paid  jump-if done
        load 0  0  equal  jump-if setup
        caller  load 0  equal  require
        input 0  input 1  pay
        jump done
        setup:
        caller  {}  equal  require
        input 0  store 0
        done:
    ", hex(&mint.pubkey())));
    // That is this one. Every second time it is asked, it tells the till to pay.
    let boss = publish(&format!("
        load 0  1  add  store 0
        load 0  2  less  jump-if done
        0  store 0
        {}  0  input 0  input 1  call 2
        done:
    ", hex(&till.sig)));
    // And one that hands on the money that it gets.
    let tip = publish(&format!("{}  paid  call 0", hex(&till.sig)));
    // This one never stops calling itself.
    let echo = publish("input 0  0  input 0  call 1");
    let (t, b) = (till.sig, boss.sig);
    let echo_call = (echo.sig, vec![Value::Coin(echo.sig)]);
    let ids = [t, b, tip.sig];

    let mut acc = Accountant::new(&mint, None);
    let mut id = seed;
    let mut call = |acc: &mut Accountant, who: &KeyPair, program, tokens, input| {
        // The same call can be made again, so each needs another id.
        id = hash(&id);
        acc.process_transaction(Transaction::new_program_call(who, program, tokens, input, id))
    };
    for tr in vec![till, boss, tip, echo] {
        acc.process_transaction(tr).unwrap();
    }
    call(&mut acc, &founder, t, 0, vec![Value::Coin(b)]).unwrap();
    call(&mut acc, &founder, ids[2], 60, vec![]).unwrap();
    let held = |acc: &Accountant| -> Vec<i64> {
        ids.iter().map(|id| acc.programs.get(id).unwrap().held).collect()
    };
    assert_eq!(held(&acc), [60, 0, 0]);

    // Nobody can go around the boss. Two people have to ask it.
    let pay = |tokens| vec![Value::Person(carol.pubkey()), Value::Number(tokens)];
    let refused = |error| Err(AccountingError::Program(error));
    assert_eq!(call(&mut acc, &bob, t, 0, pay(20)), refused(ProgramError::Refused));
    call(&mut acc, &bob, b, 0, pay(20)).unwrap();
    assert_eq!(acc.get_balance(&carol.pubkey()), None);
    call(&mut acc, &carol, b, 0, pay(20)).unwrap();
    assert_eq!(acc.get_balance(&carol.pubkey()), Some(20));
    assert_eq!(held(&acc), [40, 0, 0]);

    // The boss had finished when the till said no. It still has to forget that it was asked.
    call(&mut acc, &bob, b, 0, pay(41)).unwrap();
    let too_much = refused(ProgramError::NotEnoughMoney);
    assert_eq!(call(&mut acc, &carol, b, 0, pay(41)), too_much);
    assert_eq!(acc.programs.get(&b).unwrap().memory[0], Value::Number(1));
    call(&mut acc, &carol, b, 0, pay(40)).unwrap();
    assert_eq!(held(&acc), [0, 0, 0]);
    assert_eq!(acc.get_balance(&carol.pubkey()), Some(60));

    // A call that would go on forever is stopped, and one to nowhere fails.
    let endless = call(&mut acc, &bob, echo_call.0, 0, echo_call.1);
    assert_eq!(endless, refused(ProgramError::TooManyCalls));
    let nowhere = call(&mut acc, &bob, echo_call.0, 0, vec![Value::Coin(Signature::default())]);
    assert_eq!(nowhere, refused(ProgramError::NoSuchProgram));

    // Someone who only has the ledger gets the same, and can read what each program did.
    let mut ledger = mint.create_entries();
    record(acc, &mut ledger);
    let acc = Accountant::replay(&ledger, &seed, None).unwrap();
    assert_eq!(held(&acc), [0, 0, 0]);
    assert_eq!(acc.balances.values().sum::<i64>(), 1_000);
    let told = explain_person(&ledger, &seed, &carol.pubkey()).join("\n");
    let carol = short(&carol.pubkey());
    let mut rest = &told[..];
    for line in &[
        format!("it calls the program {} with 0 threads and says {}, 20", short(&t), carol),
        "it holds 0 threads now".to_string(),
        format!("the program {} pays {} 20 threads", short(&t), carol),
        format!("the program {} holds 40 threads now", short(&t)),
    ] {
        let place = rest.find(&line[..]);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, told));
        rest = &rest[place + line.len()..];
    }
}

/// It adds up the numbers from 1 to 70, which takes far more steps than fit in one message. If
/// it is called with a zero it jumps to a place in another part.
fn long_text() -> String {
    let sums: String = (1..71).map(|n| format!("{} add\n", n)).collect();
    format!("input 0  0  equal  jump-if far\n0\n{}store 0  jump done\nfar: 5 store 1\ndone:", sums)
}

#[test]
fn a_long_program_can_be_published_in_parts() {
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new());
    let too_long = program_text::parse(&long_text()).unwrap_err();
    assert_eq!(too_long.problem, "the program is too long");
    let code = program_text::parse_long(&long_text()).unwrap();
    assert!(serialize(&code).unwrap().len() > 4 * MAX_CODE_BYTES);

    // One machine has all the stake, so what it writes is decided.
    let key = Mint::new(10);
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addrs = [socket.local_addr().unwrap()];
    let machine =
        Machine::new(key.keypair(), &mint.create_entries(), &seed, &stakes, 50).unwrap();
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(300));
    let node = Node::start(machine, socket, &addrs, clock).unwrap();
    let wallet = Wallet::new(bob, seed, stakes.clone(), &addrs).unwrap();
    let patience = Duration::from_secs(60);
    let last = wallet.publish_long(&code, patience).expect("it wasn't published");
    let program = last.get_signature().unwrap();
    for number in 0..2 {
        let call = wallet.call(program, 0, vec![Value::Number(number)]);
        assert!(wallet.prove(&call, patience).is_some());
    }
    assert_eq!(wallet.read_slot(&program, 0, patience), Some(Value::Number(70 * 71 / 2)));
    assert_eq!(wallet.read_slot(&program, 1, patience), Some(Value::Number(5)));

    // The whole program is in the ledger, for anyone to read.
    let machine = node.stop();
    let acc = Accountant::replay(machine.history(), &seed, None).unwrap();
    assert_eq!(acc.programs.get(&program).unwrap().code, code);
    let told = explain(machine.history(), &seed).join("\n");
    assert!(told.contains(&format!("the last part of a program, {}", short(&program))), "{}", told);
    let steps: Vec<String> =
        program_text::write(&code).lines().map(|line| format!("    {}", line)).collect();
    assert!(told.contains(&steps.join("\n")), "{}", told);
}

#[test]
fn parts_that_make_no_program_are_refused() {
    let alice = Mint::new(1_000);
    let mut acc = Accountant::new(&alice, None);
    let code = program_text::parse_long(&long_text()).unwrap();
    let whole = Transaction::new_long_program(&alice.keypair(), &code, alice.seed());
    for tr in &whole {
        let data = serialize(&Request::Transaction(tr.clone())).unwrap();
        assert!(data.len() <= PACKET_SIZE, "{} bytes", data.len());
    }

    // Without the parts before it, a part is nothing.
    let refused = |error| Err(AccountingError::Program(error));
    let last = whole.last().unwrap().clone();
    assert_eq!(acc.process_transaction(last.clone()), refused(ProgramError::NoSuchProgram));
    // A part alone can't be called.
    acc.process_transaction(whole[0].clone()).unwrap();
    let call = Transaction::new_program_call(&alice.keypair(), whole[0].sig, 0, vec![], alice.seed());
    assert_eq!(acc.process_transaction(call), refused(ProgramError::NoSuchProgram));
    // The first part jumps to a step that has to be there at the end.
    let early = |code| ProgramAction::Finish { after: whole[0].sig, code };
    let publish = |action| {
        let mut tr = last.clone();
        tr.plan = Plan::Program(action);
        tr.sign(&alice.keypair());
        tr
    };
    let broken = publish(early(vec![Op::Add]));
    assert_eq!(acc.process_transaction(broken), refused(ProgramError::NothingThere));
    // Nothing went wrong for good, so the real parts can still follow.
    for tr in &whole[1..] {
        acc.process_transaction(tr.clone()).unwrap();
    }
    assert_eq!(acc.programs.get(&last.sig).unwrap().code, code);

    // Nobody can go on forever, and each part has to be small.
    let endless = vec![Op::Add; 60];
    let mut after = None;
    let mut parts = 0;
    let error = loop {
        let part = publish(ProgramAction::Part { after, code: endless.clone() });
        after = Some(part.sig);
        match acc.process_transaction(part) {
            Ok(()) => parts += 1,
            Err(error) => break error,
        }
    };
    assert_eq!(error, AccountingError::Program(ProgramError::TooBig));
    assert_eq!(parts, 8);
    let invalid = Err(AccountingError::InvalidTransfer);
    let big = publish(ProgramAction::Part { after: None, code: vec![Op::Add; 90] });
    assert_eq!(acc.process_transaction(big), invalid);
    let empty = publish(ProgramAction::Part { after: None, code: vec![] });
    assert_eq!(acc.process_transaction(empty), invalid);
    let text = "add ".repeat(600);
    assert_eq!(program_text::parse_long(&text).unwrap_err().problem, "the program is too long");
}

/// A shop that sells bread for 5 and honey for 30, and people with 100 each who shop there.
struct TestShop {
    mint: Mint,
    keeper: Mint,
    acc: Accountant,
    shop: Signature,
    id: Hash,
    seconds: i64,
}

const BREAD: i64 = 1;
const HONEY: i64 = 2;

impl TestShop {
    fn open(people: &[&KeyPair]) -> Self {
        let (mint, keeper) = (Mint::new(1_000), Mint::new(0));
        let mut acc = Accountant::new(&mint, None);
        let code = program_text::parse_long(&shop::text(&keeper.pubkey(), 60)).unwrap();
        assert_eq!(program_text::parse_long(&program_text::write(&code)).unwrap(), code);
        let parts = Transaction::new_long_program(&keeper.keypair(), &code, mint.seed());
        let shop = parts.last().unwrap().sig;
        for tr in parts {
            acc.process_transaction(tr).unwrap();
        }
        for person in people {
            acc.transfer(100, &mint.keypair(), person.pubkey(), mint.seed()).unwrap();
        }
        let id = mint.seed();
        let mut shop = TestShop { mint, keeper, acc, shop, id, seconds: 1_000_000 };
        shop.pass(0);
        shop.keep(shop::stock(BREAD, 5, 2)).unwrap();
        shop.keep(shop::stock(HONEY, 30, 1)).unwrap();
        shop
    }

    /// Let the ledger's clock go on.
    fn pass(&mut self, seconds: i64) {
        self.seconds += seconds;
        let time = Utc.timestamp(self.seconds, 0);
        match Event::new_timestamp(&self.mint.keypair(), time) {
            Event::Timestamp { from, dt, sig } => {
                self.acc.process_timestamp(from, dt, sig).unwrap()
            }
            _ => unreachable!(),
        }
    }

    fn call(&mut self, who: &KeyPair, tokens: i64, input: Vec<Value>) -> Result<(), ProgramError> {
        self.id = hash(&self.id);
        let tr = Transaction::new_program_call(who, self.shop, tokens, input, self.id);
        self.acc.process_transaction(tr).map_err(|error| match error {
            AccountingError::Program(error) => error,
            other => panic!("{:?}", other),
        })
    }

    fn keep(&mut self, input: Vec<Value>) -> Result<(), ProgramError> {
        let keeper = self.keeper.keypair();
        self.call(&keeper, 0, input)
    }

    /// The money the shop holds, how much of that is earned, and what is left of an item.
    fn state(&self, item: i64) -> (i64, Value, Value) {
        let program = self.acc.programs.get(&self.shop).unwrap();
        let (first, second) = shop::left_of(item);
        (program.held, program.memory[shop::EARNED as usize], program.recall(first, second))
    }

    fn has(&self, who: &KeyPair) -> i64 {
        self.acc.get_balance(&who.pubkey()).unwrap_or(0)
    }

    /// The number of somebody's newest order.
    fn newest_order(&self, who: &KeyPair) -> i64 {
        let (first, second) = shop::newest_order_of(who.pubkey());
        match self.acc.programs.get(&self.shop).unwrap().recall(first, second) {
            Value::Number(order) => order,
            other => panic!("{:?} is no order", other),
        }
    }
}

#[test]
fn a_shop_keeps_the_money_aside_until_the_goods_arrive() {
    let (ann, ben) = (KeyPair::new(), KeyPair::new());
    let mut shop = TestShop::open(&[&ann, &ben]);
    let number = Value::Number;

    // Ann buys bread. The shop holds her money, but hasn't earned it.
    shop.call(&ann, 5, shop::order(BREAD)).unwrap();
    assert_eq!(shop.state(BREAD), (5, number(0), number(1)));
    let bread = shop.newest_order(&ann);
    shop.call(&ann, 0, shop::arrived(bread)).unwrap();
    assert_eq!(shop.state(BREAD), (5, number(5), number(1)));

    // Ben buys the only honey, and it never comes. He can have his money back, but not at once.
    shop.call(&ben, 30, shop::order(HONEY)).unwrap();
    let honey = shop.newest_order(&ben);
    assert_eq!(shop.call(&ann, 30, shop::order(HONEY)), Err(ProgramError::Refused), "sold out");
    shop.pass(59);
    assert_eq!(shop.call(&ben, 0, shop::money_back(honey)), Err(ProgramError::Refused));
    shop.pass(1);
    assert_eq!(shop.call(&ann, 0, shop::money_back(honey)), Err(ProgramError::Refused));
    shop.call(&ben, 0, shop::money_back(honey)).unwrap();
    assert_eq!((shop.has(&ann), shop.has(&ben)), (95, 100));
    // The order is closed, so he can't get it twice. The honey is still gone.
    assert_eq!(shop.call(&ben, 0, shop::money_back(honey)), Err(ProgramError::Refused));
    assert_eq!(shop.state(HONEY), (5, number(5), number(0)));

    // Somebody who only has the ledger comes to the same shop.
    let mut ledger = shop.mint.create_entries();
    let (id, seed) = (shop.shop, shop.mint.seed());
    record(shop.acc, &mut ledger);
    let acc = Accountant::replay(&ledger, &seed, None).unwrap();
    assert_eq!(acc.programs.get(&id).unwrap().held, 5);
    // All that is left of two closed orders is the number of each buyer's newest one.
    let program = acc.programs.get(&id).unwrap();
    let (first, second) = shop::buyer_of(honey);
    assert_eq!(program.recall(first, second), number(0));
    // Two prices, the bread that is left, and those two numbers.
    assert_eq!(program.notes(), 5);
}

#[test]
fn a_forgotten_order_does_not_stay_open_forever() {
    let ann = KeyPair::new();
    let mut shop = TestShop::open(&[&ann]);
    shop.call(&ann, 5, shop::order(BREAD)).unwrap();
    let first = shop.newest_order(&ann);
    // Ann says nothing. For a while only she can say what happens to the money.
    shop.pass(119);
    assert_eq!(shop.keep(shop::arrived(first)), Err(ProgramError::Refused));
    shop.pass(1);
    shop.keep(shop::arrived(first)).unwrap();
    assert_eq!(shop.state(BREAD), (5, Value::Number(5), Value::Number(1)));
    assert_eq!(shop.call(&ann, 0, shop::money_back(first)), Err(ProgramError::Refused));

    // The keeper can give money back without waiting. It goes to the buyer, whoever asks.
    shop.call(&ann, 5, shop::order(BREAD)).unwrap();
    let second = shop.newest_order(&ann);
    assert!(second != first);
    shop.keep(shop::money_back(second)).unwrap();
    assert_eq!(shop.has(&ann), 95);
    assert_eq!(shop.has(&shop.keeper.keypair()), 0);
}

#[test]
fn a_shop_refuses_what_is_against_its_rules() {
    let (ann, ben) = (KeyPair::new(), KeyPair::new());
    let mut shop = TestShop::open(&[&ann, &ben]);
    let refused = Err(ProgramError::Refused);

    // The wrong price, something that was never sold, and money for no reason.
    assert_eq!(shop.call(&ann, 4, shop::order(BREAD)), refused);
    assert_eq!(shop.call(&ann, 6, shop::order(BREAD)), refused);
    assert_eq!(shop.call(&ann, 0, shop::order(BREAD)), refused);
    assert_eq!(shop.call(&ann, 0, shop::order(77)), refused);
    assert_eq!(shop.call(&ann, 5, shop::arrived(1)), refused);
    // Only the keeper fills the shelves, and nothing is free or less than nothing.
    assert_eq!(shop.call(&ann, 0, shop::stock(BREAD, 1, 100)), refused);
    assert_eq!(shop.keep(shop::stock(BREAD, 0, 1)), refused);
    assert_eq!(shop.keep(shop::stock(BREAD, 5, -1)), refused);
    // Orders that don't exist, or belong to somebody else.
    assert_eq!(shop.call(&ann, 0, shop::arrived(1)), refused);
    assert_eq!(shop.keep(shop::money_back(0)), refused);
    shop.call(&ann, 5, shop::order(BREAD)).unwrap();
    assert_eq!(shop.call(&ben, 0, shop::arrived(1)), refused);
    // It doesn't know what this means.
    assert_eq!(shop.keep(vec![Value::Number(9)]), refused);
    assert_eq!((shop.has(&ann), shop.has(&ben)), (95, 100));

    // Before anyone told the time, nobody could say when an order is late.
    let mint = Mint::new(1_000);
    let mut acc = Accountant::new(&mint, None);
    let code = program_text::parse_long(&shop::text(&mint.pubkey(), 60)).unwrap();
    let parts = Transaction::new_long_program(&mint.keypair(), &code, mint.seed());
    let id = parts.last().unwrap().sig;
    for tr in parts {
        acc.process_transaction(tr).unwrap();
    }
    let call = |tokens, input| {
        Transaction::new_program_call(&mint.keypair(), id, tokens, input, mint.seed())
    };
    acc.process_transaction(call(0, shop::stock(BREAD, 5, 1))).unwrap();
    let too_early = acc.process_transaction(call(5, shop::order(BREAD)));
    assert_eq!(too_early, Err(AccountingError::Program(ProgramError::Refused)));
}

#[test]
fn only_the_owner_of_a_shop_can_spend_what_it_earned() {
    let (ann, baker) = (KeyPair::new(), KeyPair::new());
    let mut shop = TestShop::open(&[&ann]);
    let refused = Err(ProgramError::Refused);
    // The owner is a program. This one passes on whatever it is told, so it isn't a good one.
    let keeper = shop.keeper.keypair();
    let hex: String = shop.shop.iter().map(|byte| format!("{:02x}", byte)).collect();
    let text = format!("{}  0  6  input 0  input 1  call 3", hex);
    let owner = Transaction::new_program(&ann, program_text::parse(&text).unwrap(), shop.id);
    let owner_id = owner.sig;
    shop.acc.process_transaction(owner).unwrap();
    assert_eq!(shop.call(&ann, 0, shop::belong_to(owner_id)), refused);
    shop.keep(shop::belong_to(owner_id)).unwrap();
    // The keeper can't change that later.
    assert_eq!(shop.keep(shop::belong_to(shop.shop)), refused);

    // One order is done and one is open, so only five of the ten can be spent.
    for _ in 0..2 {
        shop.call(&ann, 5, shop::order(BREAD)).unwrap();
    }
    shop.call(&ann, 0, shop::arrived(1)).unwrap();
    assert_eq!(shop.state(BREAD).0, 10);
    let mut spend = |shop: &mut TestShop, tokens| {
        shop.id = hash(&shop.id);
        let input = vec![Value::Person(baker.pubkey()), Value::Number(tokens)];
        let tr = Transaction::new_program_call(&ann, owner_id, 0, input, shop.id);
        shop.acc.process_transaction(tr)
    };
    let too_much = Err(AccountingError::Program(ProgramError::Refused));
    assert_eq!(spend(&mut shop, 6), too_much);
    assert!(spend(&mut shop, -1).is_err());
    spend(&mut shop, 5).unwrap();
    assert_eq!(spend(&mut shop, 1), too_much);
    assert_eq!(shop.has(&baker), 5);
    // Neither the keeper nor a buyer can do it without the owner.
    assert_eq!(shop.call(&keeper, 0, shop::spend(keeper.pubkey(), 0)), refused);
    assert_eq!(shop.call(&ann, 0, shop::spend(ann.pubkey(), 0)), refused);

    // The money for the open order is still there for Ann.
    shop.pass(60);
    shop.call(&ann, 0, shop::money_back(2)).unwrap();
    assert_eq!((shop.has(&ann), shop.state(BREAD).0), (95, 0));
}

/// A shop that belongs to its members, and has earned ten.
struct TestMembers {
    shop: TestShop,
    members: Signature,
    share: Signature,
}

impl TestMembers {
    /// Each of these people gets this many of the shares, and there are no others.
    fn new(people: &[(&KeyPair, u64)]) -> Self {
        let all: Vec<&KeyPair> = people.iter().map(|person| person.0).collect();
        let mut shop = TestShop::open(&all);
        let (keeper, seed) = (shop.keeper.keypair(), shop.mint.seed());
        let supply = people.iter().map(|person| person.1).sum();
        let made = Transaction::new_coin(&keeper, supply, seed);
        let share = made.sig;
        shop.acc.process_transaction(made).unwrap();
        for &(person, amount) in people {
            let to = person.pubkey();
            let sent = Transaction::new_coin_payment(&keeper, share, to, amount, seed);
            shop.acc.process_transaction(sent).unwrap();
        }
        let text = members::text(&shop.shop, &share, supply as i64, 60);
        let code = program_text::parse_long(&text).unwrap();
        let parts = Transaction::new_long_program(&keeper, &code, seed);
        let members = parts.last().unwrap().sig;
        for tr in parts {
            shop.acc.process_transaction(tr).unwrap();
        }
        shop.keep(shop::belong_to(members)).unwrap();
        for order in 1..3 {
            shop.call(all[0], 5, shop::order(BREAD)).unwrap();
            shop.call(all[0], 0, shop::arrived(order)).unwrap();
        }
        TestMembers { shop, members, share }
    }

    fn say(&mut self, who: &KeyPair, input: Vec<Value>) -> Result<(), AccountingError> {
        self.shop.id = hash(&self.shop.id);
        let tr = Transaction::new_program_call(who, self.members, 0, input, self.shop.id);
        self.shop.acc.process_transaction(tr)
    }

    fn join(&mut self, who: &KeyPair, coin: Signature, amount: i64) -> Result<(), AccountingError> {
        self.shop.id = hash(&self.shop.id);
        let (id, coins) = (self.shop.id, (coin, amount));
        let tr =
            Transaction::new_program_call_with_coins(who, self.members, 0, coins, vec![], id);
        self.shop.acc.process_transaction(tr)
    }

    fn note(&self, (first, second): (Value, Value)) -> Value {
        self.shop.acc.programs.get(&self.members).unwrap().recall(first, second)
    }
}

#[test]
fn the_members_of_a_shop_decide_what_happens_to_the_earnings() {
    let (ann, ben, cat, baker) = (KeyPair::new(), KeyPair::new(), KeyPair::new(), KeyPair::new());
    let mut all = TestMembers::new(&[(&ann, 40), (&ben, 35), (&cat, 25)]);
    let refused = Err(AccountingError::Program(ProgramError::Refused));

    // Only somebody who put shares in can propose something or vote.
    let pay_baker = members::propose(baker.pubkey(), 7);
    assert_eq!(all.say(&ann, pay_baker.clone()), refused);
    let share = all.share;
    all.join(&ann, share, 40).unwrap();
    all.join(&ben, share, 35).unwrap();
    all.say(&ann, pay_baker).unwrap();
    assert_eq!(all.note(members::newest_proposal_of(ann.pubkey())), Value::Number(1));
    assert_eq!(all.say(&cat, members::yes(1)), refused);

    // Ann's shares aren't enough, and they count once however often she says yes.
    all.say(&ann, members::yes(1)).unwrap();
    assert_eq!(all.say(&ann, members::yes(1)), refused);
    assert_eq!(all.note(members::yes_for(1)), Value::Number(40));
    assert_eq!(all.shop.has(&baker), 0);
    // With Ben's there are 75 of 100, so his vote also pays the baker.
    all.say(&ben, members::yes(1)).unwrap();
    assert_eq!(all.shop.has(&baker), 7);
    assert_eq!(all.shop.state(BREAD).0, 3);
    // It is decided, so it can't be paid twice.
    all.join(&cat, share, 25).unwrap();
    assert_eq!(all.say(&cat, members::yes(1)), refused);

    // The shop has 3 left. The vote that would decide on more than that is refused as a whole.
    all.say(&cat, members::propose(baker.pubkey(), 8)).unwrap();
    all.say(&ben, members::yes(2)).unwrap();
    assert_eq!(all.say(&ann, members::yes(2)), refused);
    assert_eq!(all.note(members::yes_for(2)), Value::Number(35));
    all.shop.keep(shop::stock(BREAD, 5, 1)).unwrap();
    all.shop.call(&cat, 5, shop::order(BREAD)).unwrap();
    all.shop.call(&cat, 0, shop::arrived(3)).unwrap();
    all.say(&ann, members::yes(2)).unwrap();
    assert_eq!((all.shop.has(&baker), all.shop.state(BREAD).0), (15, 0));

    // Someone who only has the ledger finds the same money in the same places.
    let mut ledger = all.shop.mint.create_entries();
    let seed = all.shop.mint.seed();
    record(all.shop.acc, &mut ledger);
    let acc = Accountant::replay(&ledger, &seed, None).unwrap();
    assert_eq!(acc.get_balance(&baker.pubkey()), Some(15));
    assert_eq!(acc.programs.get(&all.members).unwrap().coins(&share), 100);
}

#[test]
fn the_explorer_tells_orders_and_votes_in_plain_words() {
    let (ann, ben, baker) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let mut all = TestMembers::new(&[(&ann, 40), (&ben, 60)]);
    let share = all.share;
    // One order arrives, one doesn't, one is given back, and one is forgotten.
    all.shop.keep(shop::stock(BREAD, 6, 4)).unwrap();
    for _ in 3..7 {
        all.shop.call(&ben, 6, shop::order(BREAD)).unwrap();
    }
    all.shop.call(&ben, 0, shop::arrived(3)).unwrap();
    all.shop.keep(shop::money_back(4)).unwrap();
    all.shop.pass(60);
    all.shop.call(&ben, 0, shop::money_back(5)).unwrap();
    all.shop.pass(60);
    all.shop.keep(shop::arrived(6)).unwrap();
    all.join(&ann, share, 40).unwrap();
    all.join(&ben, share, 50).unwrap();
    all.join(&ben, share, 10).unwrap();
    all.say(&ann, members::propose(baker.pubkey(), 7)).unwrap();
    all.say(&ann, members::yes(1)).unwrap();
    all.say(&ben, members::yes(1)).unwrap();
    all.shop.pass(60);
    all.say(&ann, members::leave()).unwrap();

    let mut ledger = all.shop.mint.create_entries();
    let seed = all.shop.mint.seed();
    let (shop_id, members_id) = (short(&all.shop.shop), short(&all.members));
    let (a, b, c) = (short(&ann.pubkey()), short(&ben.pubkey()), short(&baker.pubkey()));
    let keeper = short(&all.shop.keeper.pubkey());
    let id = all.shop.id;

    // A shop that looks almost the same, but its keeper can always take what is earned.
    let text = shop::text(&ann.pubkey(), 60).replace("caller  load 2  equal", "0  0  equal");
    let fake = program_text::parse_long(&text).unwrap();
    let parts = Transaction::new_long_program(&ann, &fake, id);
    let fake_id = parts.last().unwrap().sig;
    for tr in parts {
        all.shop.acc.process_transaction(tr).unwrap();
    }
    let call = Transaction::new_program_call(&ann, fake_id, 0, shop::stock(BREAD, 1, 9), id);
    all.shop.acc.process_transaction(call).unwrap();
    record(all.shop.acc, &mut ledger);

    let told = explain(&ledger, &seed).join("\n");
    let mut rest = &told[..];
    for line in &[
        format!("this is a shop that {} looks after. late orders can be paid back after 60 seconds",
            keeper),
        "the shop sells item 1 for 5 threads now, and has 2 more. that makes 2".to_string(),
        format!("this is the members' vote of the shop {}. it takes more than half of 100 shares",
            shop_id),
        format!("the shop belongs to the program {} now", members_id),
        format!("{} orders item 1. it is order 1, with 5 threads set aside until it arrives", a),
        "the buyer says that order 1 arrived, so the shop has earned 5 threads".to_string(),
        "the shop sells item 1 for 6 threads now, and has 4 more. that makes 4".to_string(),
        format!("{} orders item 1. it is order 6, with 6 threads set aside until it arrives", b),
        "the buyer says that order 3 arrived, so the shop has earned 6 threads".to_string(),
        format!("the shop gives {} the 6 threads for order 4 back", b),
        format!("the buyer says that order 5 didn't arrive, so {} gets the 6 threads back", b),
        "nobody asked for order 6 any more, so the shop has earned 6 threads".to_string(),
        format!("{} puts in 40 shares, and has 40 in there now", a),
        format!("{} puts in 10 shares, and has 60 in there now", b),
        format!("{} makes proposal 1: the shop should pay {} 7 threads", a, c),
        format!("{} says yes to proposal 1. that makes 40 of 100 shares", a),
        format!("{} says yes to proposal 1. that makes 100 of 100 shares, so it is decided", b),
        format!("the shop spends 7 threads of its earnings on {}", c),
        format!("{} takes 40 shares out", a),
    ] {
        let place = rest.find(&line[..]);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, told));
        rest = &rest[place + line.len()..];
    }
    // Nobody would write this down, but someone could still hand it to an explorer.
    let last = ledger.last().unwrap().id;
    let (keeper, real_id) = (all.shop.keeper.keypair(), all.shop.shop);
    let calls = [i64::max_value(), 1].iter().map(|more| {
        let input = shop::stock(BREAD, 1, *more);
        let call = Transaction::new_program_call(&keeper, real_id, 0, input, id);
        Event::Transaction(call)
    });
    ledger.push(create_entry(&last, 0, calls.collect()));
    assert!(explain(&ledger, &seed).join("\n").contains("(the program refuses this: TooBig)"));

    // The fake one gets no kind words. It is only shown as it is.
    assert_eq!(told.matches("this is a shop").count(), 1);
    assert!(rest.contains(&format!("calls the program {} with 0 threads and says 1, 1, 1, 9", short(&fake_id))));
    assert!(!rest.contains("the shop sells"), "{}", rest);
}

#[test]
fn the_shop_demo_runs_from_start_to_finish() {
    let demo = Command::new(env!("CARGO_BIN_EXE_shop-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order. The numbers come from the wallets and the machines.
    let mut rest = &text[..];
    for line in &[
        "this is a shop that the keeper looks after",
        "the keeper makes a new coin, shares, and has all 100 of it",
        "this is the members' vote of the shop. it takes more than half of 100 shares",
        "ann orders bread for 5",
        "the shop holds 5. 0 of it is earned, and 5 is set aside",
        "ann says that her bread came",
        "the shop holds 5. 5 of it is earned, and 0 is set aside",
        "ben orders honey for 12",
        "ben has 88",
        "ben asks for his money back right away. nobody could prove it",
        "machine 5 is switched off",
        "cat orders honey for 12",
        "ben asks again, and gets his money back",
        "ben has 100",
        "the shop holds 17. 17 of it is earned, and 0 is set aside",
        "machine 5 is switched on again",
        "the keeper tries to take 17 for himself. nobody could prove it",
        "ann says yes, and 40 of 100 shares are for it",
        "the baker has 0",
        "ben says yes too",
        "the baker has 10",
        "the shop holds 7. 7 of it is earned, and 0 is set aside",
        "what happened to ben",
        "ben orders item 2. it is order 2, with 12 threads set aside until it arrives",
        "the buyer says that order 2 didn't arrive, so ben gets the 12 threads back",
        "ben says yes to proposal 1. that makes 75 of 100 shares, so it is decided",
        "the shop spends 10 threads of its earnings on the baker",
        "laid side by side",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    let same = "the bank 700, the keeper 0, ann 95, ben 100, cat 88, the baker 10, the shop 7";
    let says = rest.lines().filter_map(|line| line.split(" says: ").nth(1));
    assert_eq!(says.collect::<Vec<_>>(), vec![same; 5], "{}", text);
    assert!(!text.contains("add up)"), "{}", text);
}

#[test]
fn a_share_cannot_vote_twice_by_changing_hands() {
    let (ann, ben, dan) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let mut all = TestMembers::new(&[(&ann, 30), (&ben, 70)]);
    let refused = Err(AccountingError::Program(ProgramError::Refused));
    let share = all.share;

    // Ann votes with her 30, and wants to give them to Dan, so that he can vote too.
    all.join(&ann, share, 30).unwrap();
    all.say(&ann, members::propose(ann.pubkey(), 10)).unwrap();
    all.say(&ann, members::yes(1)).unwrap();
    all.shop.pass(59);
    assert_eq!(all.say(&ann, members::leave()), refused);
    all.shop.pass(1);
    all.say(&ann, members::leave()).unwrap();
    assert_eq!(all.shop.acc.coins.balance(&share, &ann.pubkey()), 30);
    // She can't take them out a second time.
    assert_eq!(all.say(&ann, members::leave()), refused);
    let id = all.shop.id;
    let given = Transaction::new_coin_payment(&ann, share, dan.pubkey(), 30, id);
    all.shop.acc.process_transaction(given).unwrap();
    all.join(&dan, share, 30).unwrap();
    assert_eq!(all.say(&dan, members::yes(1)), refused, "the vote is over");

    // Half isn't more than half. Shares that come in later can be added to a vote.
    all.say(&dan, members::propose(dan.pubkey(), 10)).unwrap();
    all.say(&dan, members::yes(2)).unwrap();
    all.join(&ben, share, 20).unwrap();
    all.say(&ben, members::yes(2)).unwrap();
    assert_eq!(all.note(members::yes_for(2)), Value::Number(50));
    assert_eq!(all.shop.has(&dan), 0);
    all.join(&ben, share, 1).unwrap();
    all.say(&ben, members::yes(2)).unwrap();
    assert_eq!(all.shop.has(&dan), 10);

    // Voting for an older proposal doesn't open the lock of a newer one.
    all.say(&ben, members::propose(ben.pubkey(), 1)).unwrap();
    all.shop.pass(30);
    all.say(&ben, members::propose(ben.pubkey(), 2)).unwrap();
    all.say(&dan, members::yes(4)).unwrap();
    all.say(&dan, members::yes(3)).unwrap();
    all.shop.pass(30);
    assert_eq!(all.say(&dan, members::leave()), refused);
    all.shop.pass(30);
    all.say(&dan, members::leave()).unwrap();

    // Another coin is no share, and neither is money.
    let other = Transaction::new_coin(&ann, 100, id);
    let coin = other.sig;
    all.shop.acc.process_transaction(other).unwrap();
    assert_eq!(all.join(&ann, coin, 100), refused);
    let paid = Transaction::new_program_call(&ann, all.members, 5, members::leave(), id);
    assert_eq!(all.shop.acc.process_transaction(paid), refused);
}

#[test]
fn a_call_that_fails_halfway_leaves_no_notes_behind() {
    let (first, second) = (Signature::default(), hash(&[1]));
    let second = Signature::clone_from_slice(&[second, second].concat());
    let caller = KeyPair::new().pubkey();
    let mut book = ProgramBook::default();
    // It writes over one note, forgets another, makes a new one, and then calls the other one.
    let text = "input 0  jump-if again  1 1 5 remember  1 2 6 remember  jump done
        again:  1 1 7 remember  1 2 0 remember  1 3 8 remember
        input 1  0  call 0
        done:";
    book.publish(first, program_text::parse(text).unwrap());
    book.publish(second, program_text::parse("paid require").unwrap());
    let notes = |book: &ProgramBook| -> Vec<Value> {
        let program = book.get(&first).unwrap();
        (1..4).map(|n| program.recall(Value::Number(1), Value::Number(n))).collect()
    };
    let start = [Value::Number(0), Value::Number(0)];
    assert_eq!(book.call(&first, caller, 9, 0, &start), Ok(vec![]));
    let before = notes(&book);
    assert_eq!(before, [Value::Number(5), Value::Number(6), Value::Number(0)]);

    let again = [Value::Number(1), Value::Coin(second)];
    assert_eq!(book.call(&first, caller, 3, 0, &again), Err(ProgramError::Refused));
    assert_eq!(notes(&book), before);
    assert_eq!((book.get(&first).unwrap().held, book.get(&first).unwrap().notes()), (9, 2));
}

#[test]
fn a_program_can_remember_a_coin_it_was_given() {
    // It keeps whatever comes first in a slot, and gives it back when it is called without.
    let text = "
        coin  0  equal  jump-if back
        coin  store 0  coins-paid  store 1  jump done
        back:
        caller  load 0  load 1  pay-coins  0  store 1
        done:
    ";
    let mint = Mint::new(1_000);
    let (seed, bob) = (mint.seed(), KeyPair::new());
    let mut acc = Accountant::new(&mint, None);
    let most = i64::max_value();
    let made = Transaction::new_coin(&mint.keypair(), u64::max_value(), seed);
    let publish =
        Transaction::new_program(&mint.keypair(), program_text::parse(text).unwrap(), seed);
    let (coin, locker) = (made.sig, publish.sig);
    acc.process_transaction(made).unwrap();
    acc.process_transaction(publish).unwrap();
    let give = |amount, input| {
        let coins = (coin, amount);
        Transaction::new_program_call_with_coins(&mint.keypair(), locker, 0, coins, input, seed)
    };
    // None or fewer than none isn't something to give.
    assert_eq!(acc.process_transaction(give(0, vec![])), Err(AccountingError::InvalidTransfer));
    assert_eq!(acc.process_transaction(give(-1, vec![])), Err(AccountingError::InvalidTransfer));
    acc.process_transaction(give(most, vec![])).unwrap();
    let program = acc.programs.get(&locker).unwrap().memory[0];
    assert_eq!(program, Value::Coin(coin));
    let slot = Holding::Slot { program: locker, slot: 0 };
    let (account, _) = holding::tree(&acc.coins, &acc.programs).prove(&slot.key());
    assert_eq!(account.value_of(&slot.key()), Some(Value::Coin(coin)));

    let back = Transaction::new_program_call(&bob, locker, 0, vec![], seed);
    acc.process_transaction(back).unwrap();
    assert_eq!(acc.coins.balance(&coin, &bob.pubkey()), most as u64);
    assert_eq!(acc.programs.get(&locker).unwrap().coins(&coin), 0);

    // Whatever may go into a call still fits into one message.
    let person = Value::Person(bob.pubkey());
    let mut longest = 0;
    for value in &[person, Value::Coin(coin), Value::Number(1)] {
        for count in 0..MAX_INPUTS + 1 {
            for tr in &[
                give(1, vec![*value; count]),
                Transaction::new_program_call(&bob, locker, 0, vec![*value; count], seed),
            ] {
                if tr.verify() {
                    let data = serialize(&Request::Transaction(tr.clone())).unwrap();
                    longest = longest.max(data.len());
                }
            }
        }
    }
    assert!(longest <= PACKET_SIZE, "{} bytes", longest);
    assert!(give(1, vec![person; 2]).verify());
}

#[test]
fn a_wallet_can_read_what_a_program_remembers() {
    let mint = Mint::new(1_000);
    let (seed, bob, carol) = (mint.seed(), KeyPair::new(), KeyPair::new());
    let (b, c) = (Value::Person(bob.pubkey()), Value::Person(carol.pubkey()));
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..4).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let mut nodes = vec![];
    for (key, socket) in keys.iter().zip(sockets) {
        let opening = mint.create_entries();
        let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }
    let open = |key| Wallet::new(key, seed, stakes.clone(), &addrs).unwrap();
    let (bobs, carols) = (open(bob), open(carol));
    let patience = Duration::from_secs(60);

    // A list of seats. Whoever comes first has the seat.
    let text = "
        0  input 0  recall  0  equal  require
        0  input 0  caller  remember            # who has this seat
        1  caller  input 0  remember            # and where this person sits
        load 0  1  subtract  store 0            # seats left, starting from zero
        caller  store 1                         # who came last
    ";
    let publish = bobs.publish(program_text::parse(text).unwrap());
    let seats = publish.get_signature().unwrap();
    assert!(bobs.prove(&publish, patience).is_some());
    let (seat, place) = (|n| (Value::Number(0), Value::Number(n)), |who| (Value::Number(1), who));
    let taken = bobs.call(seats, 0, vec![Value::Number(7)]);
    assert!(bobs.prove(&taken, patience).is_some());
    let too_late = carols.call(seats, 0, vec![Value::Number(7)]);
    let other = carols.call(seats, 0, vec![Value::Number(8)]);
    assert!(carols.prove(&other, patience).is_some());
    assert_eq!(carols.prove(&too_late, Duration::from_secs(2)), None);

    // Neither of them has a copy of the ledger, and both can look up a person or a number.
    assert_eq!(carols.recall(&seats, seat(7), patience), Some(b));
    assert_eq!(carols.recall(&seats, seat(8), patience), Some(c));
    assert_eq!(carols.recall(&seats, place(c), patience), Some(Value::Number(8)));
    // That a seat is free can be proven too.
    assert_eq!(bobs.recall(&seats, seat(9), patience), Some(Value::Number(0)));
    assert_eq!(carols.read_slot(&seats, 0, patience), Some(Value::Number(-2)));
    assert_eq!(carols.read_slot(&seats, 1, patience), Some(c));

    // A machine can't put somebody else in the seat, or say that it holds a number.
    let (first, second) = seat(7);
    let note = Holding::Note { program: seats, first, second };
    wait_for(&nodes, "every machine knows who has the seat", |machine| {
        machine.holding(&note).map_or(false, |real| real.verify_value(&note, &stakes).is_some())
    });
    let real = nodes[0].look(|machine| machine.holding(&note)).unwrap();
    assert_eq!(real.verify_value(&note, &stakes).unwrap().0, b);
    assert!(real.verify_holding(&note, &stakes).is_none(), "a person isn't an amount");
    let mut changed = real.clone();
    changed.account.person = Some(carols.pubkey());
    assert!(changed.verify_value(&note, &stakes).is_none());
    changed.account.person = None;
    assert!(changed.verify_value(&note, &stakes).is_none());
    let (first, second) = seat(8);
    let another = Holding::Note { program: seats, first, second };
    assert!(real.verify_value(&another, &stakes).map_or(true, |(value, _)| value != b));

    for node in nodes {
        node.stop();
    }
}

#[test]
fn a_refused_call_leaves_nothing_to_remember() {
    let (id, caller) = (Signature::default(), KeyPair::new().pubkey());
    let mut book = ProgramBook::default();
    let mut call = |text: &str, times: i64| {
        book.publish(id, program_text::parse(text).unwrap());
        let result = book.call(&id, caller, 0, 0, &[Value::Number(times)]);
        (result.err(), book.get(&id).unwrap().notes())
    };

    // Within the same call it reads what it just wrote.
    let again = "caller 5 6 remember  caller 5 recall  6 equal require";
    assert_eq!(call(again, 0), (None, 1));
    let refused = "caller 5 6 remember  0 require";
    assert_eq!(call(refused, 0), (Some(ProgramError::Refused), 0));

    // A zero takes up no room, so this is how to forget something.
    assert_eq!(call("caller 5 6 remember  caller 5 0 remember", 0), (None, 0));

    // One call can't fill up everyone's memory.
    let many = "again:  caller  load 0  1  remember  load 0  1  add  store 0
        load 0  input 0  less  jump-if again";
    let most = MAX_NOTES as i64;
    assert_eq!(call(many, most), (None, MAX_NOTES));
    assert_eq!(call(many, most + 1), (Some(ProgramError::TooMuchToRemember), 0));

    assert_eq!(call("1 recall", 0), (Some(ProgramError::NothingThere), 0));
}

#[test]
fn a_machine_knows_what_takes_it_the_most_time() {
    // Work inside other work counts once, for the inner kind.
    let (start, mut meter) = (Instant::now(), Meter::default());
    meter.switch(Some(Work::Hashing));
    let outer = meter.switch(Some(Work::Checking));
    sleep(Duration::from_millis(30));
    assert_eq!(meter.switch(outer), Some(Work::Checking));
    assert_eq!(meter.switch(None), Some(Work::Hashing));
    sleep(Duration::from_millis(5));
    assert_eq!(meter.switch(None), None);
    assert_eq!(meter.slowest(), Work::Checking);
    assert!(meter.time(Work::Checking) >= Duration::from_millis(30));
    assert!(meter.total() + Duration::from_millis(5) <= start.elapsed());

    // Now a real machine. The mint writes, and the reader checks what it wrote.
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let stakes = vec![(mint.pubkey(), 10)].into_iter().collect();
    let start = Instant::now();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    assert_eq!(reader.meter().total(), Duration::from_secs(0));

    // Turn 0 has eight hidden coins for Alice, and turn 1 a private payment with one of them.
    let alice = ReceiverKeys::new();
    let mut coins = vec![];
    for i in 0..RING_SIZE {
        let (coin, note) = CoinNote::new(&alice.address(), 30).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i as u8]));
        coins.push(note.open(&alice, &deposit.coin).unwrap().0);
        writer.submit(Event::HiddenDeposit(deposit)).unwrap();
    }
    let turn = |writer: &mut Machine, reader: &mut Machine, now| {
        for message in writer.take_turn(now) {
            reader.receive(message, now);
        }
        assert!(writer.history() == reader.history());
    };
    turn(&mut writer, &mut reader, 0);
    let acc = Accountant::new_from_entries(writer.history().to_vec(), None);
    let names: Vec<_> = coins.iter().map(|coin| coin.commitment()).collect();
    let ring = acc.hidden_coins.members(&names).unwrap();
    let to = [(ReceiverKeys::new().address(), 20), (alice.address(), 10)];
    let payment = RingPayment::new(&[(coins[0].clone(), ring)], &to, &seed).unwrap();

    // One private payment takes longer to check than one open payment.
    let mut check = |event: Event| {
        let before = reader.meter().time(Work::Checking);
        reader.submit(event).unwrap();
        reader.meter().time(Work::Checking) - before
    };
    let bob = KeyPair::new().pubkey();
    let open = Event::Transaction(Transaction::new(&bank, bob, 5, seed));
    let open_time = check(open.clone());
    let private = Event::RingPayment { payment, last_id: seed };
    let private_time = check(private.clone());
    println!("to check one payment: open {:?}, private {:?}", open_time, private_time);
    assert!(private_time > open_time);

    // Every kind of work took some time on the machine that did all of it, and the parts are
    // not more than the whole.
    writer.submit(open).unwrap();
    writer.submit(private).unwrap();
    turn(&mut writer, &mut reader, 1);
    assert_eq!((reader.balance(&bob), reader.history().len()), (5, 4));
    for work in &ALL_WORK {
        println!("  {:?}: {:?}", work, reader.meter().time(*work));
        assert!(reader.meter().time(*work) > Duration::from_secs(0), "{:?}", work);
    }
    assert!(reader.meter().time(reader.meter().slowest()) * 6 >= reader.meter().total());
    assert!(writer.meter().total() + reader.meter().total() <= start.elapsed());
}

#[test]
fn many_payments_are_checked_at_once() {
    let mint = Mint::new(10_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let pay = |tokens| Transaction::new(&bank, bob, tokens, seed);
    let mut open: Vec<Event> = (1..101).map(|n| Event::Transaction(pay(n))).collect();

    // Eight people each pay someone in private, and hide among each other.
    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let mut coins = vec![];
    let mut ring = vec![];
    for keys in &owners {
        let (coin, note) = CoinNote::new(&keys.address(), 30).unwrap();
        coins.push(note.open(keys, &coin.commitment()).unwrap().0);
        ring.push((note.to, coin.commitment()));
    }
    let private = |coin: &Coin| {
        let to = [(owners[0].address(), 20), (owners[1].address(), 10)];
        let payment = RingPayment::new(&[(coin.clone(), ring.clone())], &to, &seed).unwrap();
        Event::RingPayment { payment, last_id: seed }
    };
    let mut hidden: Vec<Event> = coins.iter().map(private).collect();

    // One of each kind was changed after it was made, and one comes twice.
    let mut changed = pay(500);
    changed.tokens = 400;
    changed.plan = Plan::new_payment(400, bob);
    open[70] = Event::Transaction(changed);
    open[71] = open[3].clone();
    match hidden[5] {
        Event::RingPayment { ref mut last_id, .. } => *last_id = hash(b"another ledger"),
        _ => unreachable!(),
    }

    for (name, events) in vec![("open", &open), ("private", &hidden)] {
        let (mut one, mut all) = (Checked::default(), Checked::default());
        // It knows one of them already.
        assert!(one.verify(&events[0]) && all.verify(&events[0]));
        let start = Instant::now();
        let answers: Vec<bool> = events.iter().map(|event| one.verify(event)).collect();
        let slow = start.elapsed();
        let start = Instant::now();
        let together = all.verify_all(&events.iter().collect::<Vec<_>>());
        println!("{} {} payments: {:?} one by one, {:?} at once",
                 events.len(), name, slow, start.elapsed());
        assert_eq!(together, answers);
        assert_eq!(answers.iter().filter(|good| !**good).count(), 1);
        assert_eq!(all.count(), one.count());
        // The good ones are remembered, and the bad one is looked at again.
        assert_eq!(all.verify_all(&events.iter().collect::<Vec<_>>()), answers);
        assert_eq!(all.count(), one.count() + 1);
    }

    // A machine takes a pile of payments, and only passes on the good ones.
    let stakes = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    assert_eq!(writer.submit_all(open).len(), 99);
    assert_eq!(writer.checks(), 99);

    // The reader sees them for the first time in the turn, and checks them all together too.
    for message in writer.take_turn(0) {
        reader.receive(message, 0);
    }
    assert_eq!(reader.checks(), 98);
    assert_eq!(reader.balance(&bob), (1..101).sum::<i64>() - 71 - 72);
    assert!(reader.history() == writer.history());
}

#[test]
fn payments_travel_in_groups() {
    let mint = Mint::new(10_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let clock = Clock::new(SystemTime::now() + Duration::from_secs(3_600), Duration::from_secs(1));
    let mut payments: Vec<Event> = (1..61)
        .map(|tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed)))
        .collect();
    // The hidden ones are much bigger. These have no coins behind them, but their proofs hold.
    for tokens in 1..5 {
        let (old, new) = (Coin::new(tokens), Coin::new(tokens));
        payments.push(Event::new_hidden_payment(&[old], &[new], seed).unwrap());
    }

    // Hand them to a writer. A reader gets them too, and so does someone who counts packets.
    let run = |together: bool| {
        let sockets: Vec<UdpSocket> =
            (0..3).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
        let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
        let mut sockets = sockets.into_iter();
        let mut start = |key: KeyPair| {
            let machine = Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
            Node::start(machine, sockets.next().unwrap(), &addrs, clock).unwrap()
        };
        let (writer, reader) = (start(mint.keypair()), start(KeyPair::new()));
        let counter = sockets.next().unwrap();
        counter.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let counting = spawn(move || {
            let (mut events, mut packets, mut buffer) = (vec![], 0, vec![0; 64 * 1024]);
            while events.len() < 64 {
                let len = counter.recv(&mut buffer).expect("every payment is passed on");
                packets += 1;
                match deserialize(&buffer[..len]).unwrap() {
                    Message::Event(event) => events.push(event),
                    Message::Events(group) => {
                        assert!(len < 10_000);
                        events.extend(group);
                    }
                    other => panic!("not a payment: {:?}", other),
                }
            }
            (events, packets)
        });
        if together {
            assert_eq!(writer.submit_all(payments.clone()), 64);
        } else {
            assert!(payments.iter().all(|payment| writer.submit(payment.clone())));
        }
        let (events, packets) = counting.join().unwrap();
        assert_eq!(events, payments);
        wait_for(&[reader], "the reader checked them all", |machine| {
            let is_done = machine.checks() == 64;
            if is_done {
                let time = machine.meter().time(Work::Checking);
                println!("{} packets, and the reader checked for {:?}", packets, time);
            }
            is_done
        });
        (packets, writer)
    };
    let (alone, _) = run(false);
    let (grouped, writer) = run(true);
    assert_eq!(alone, 64);
    assert!(grouped >= 2 && grouped < 10, "{} packets", grouped);

    // A bad one in a group doesn't stop the others, and nobody passes on what they were told.
    let mut writer = writer.stop();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    let mut group = payments[..5].to_vec();
    if let Event::Transaction(ref mut payment) = group[2] {
        payment.last_id = Hash::default();
    }
    assert!(reader.receive(Message::Events(group), 0).is_empty());
    assert_eq!(reader.checks(), 5);
    // All 60 open payments are written. Four of them it knew already, and the hidden ones are
    // left out, because their coins don't exist.
    for message in writer.take_turn(0) {
        reader.receive(message, 0);
    }
    assert_eq!((reader.balance(&bob), reader.checks()), (30 * 61, 5 + 56));
}

#[test]
fn who_signed_a_private_payment_is_checked_once() {
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();

    // Eight people get a hidden coin each.
    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let (mut coins, mut ring) = (vec![], vec![]);
    for (i, keys) in owners.iter().enumerate() {
        let (coin, note) = CoinNote::new(&keys.address(), 30).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i as u8]));
        ring.push((note.to, deposit.coin));
        coins.push(note.open(keys, &deposit.coin).unwrap().0);
        writer.submit(Event::HiddenDeposit(deposit)).unwrap();
    }
    let turn = |writer: &mut Machine, reader: &mut Machine, now| {
        for message in writer.take_turn(now) {
            reader.receive(message, now);
        }
        assert!(writer.history() == reader.history());
    };
    turn(&mut writer, &mut reader, 0);

    // Three of them pay. Both machines look at the signatures as soon as they get a payment.
    let pay = |coin: &Coin| {
        let to = [(owners[0].address(), 20), (owners[1].address(), 10)];
        RingPayment::new(&[(coin.clone(), ring.clone())], &to, &seed).unwrap()
    };
    let event = |payment: &RingPayment| {
        Event::RingPayment { payment: payment.clone(), last_id: seed }
    };
    let payments: Vec<RingPayment> = coins[..4].iter().map(pay).collect();
    let events: Vec<Event> = payments[..3].iter().map(event).collect();
    for machine in vec![&mut writer, &mut reader] {
        assert_eq!(machine.submit_all(events.clone()).len(), 3);
        assert_eq!(machine.ring_checks(), 3);
    }
    // They don't have to do it again when the coins move.
    let before = reader.meter().time(Work::Moving);
    turn(&mut writer, &mut reader, 1);
    println!("three private payments moved in {:?}", reader.meter().time(Work::Moving) - before);
    let written = |machine: &Machine| machine.history().last().unwrap().events.len();
    assert_eq!((written(&reader), writer.ring_checks(), reader.ring_checks()), (3, 3, 3));

    // Nor when the balances are worked out again, because a turn had a payment in it that
    // nobody could make. The leader is the one who lies here.
    let (poor, bob) = (KeyPair::new(), KeyPair::new().pubkey());
    let lie = Event::Transaction(Transaction::new(&poor, bob, 5, seed));
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let lie = rules.write(reader.history(), &bank, 2, vec![lie]).unwrap();
    for piece in lie.cut(&bank).unwrap() {
        reader.receive(Message::Piece(piece), 2);
    }
    assert_eq!((reader.history().len(), reader.ring_checks()), (4, 3));

    // Someone puts the signature of one payment under another. The rest of it is fine and its
    // coin isn't spent yet, so only this check can see it.
    let mut forged = payments[3].clone();
    forged.proofs = payments[2].proofs.clone();
    forged.proofs[0].image = payments[3].proofs[0].image;
    writer.submit(event(&forged)).unwrap();
    writer.submit(event(&payments[3])).unwrap();
    assert_eq!(writer.ring_checks(), 5);
    turn(&mut writer, &mut reader, 3);
    assert!(writer.history().last().unwrap().events == vec![event(&payments[3])]);
    // The reader had never seen this one.
    assert_eq!(reader.ring_checks(), 4);
}

#[test]
fn all_pieces_of_a_turn_share_one_signature() {
    let mint = Mint::new(1_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let (leader, bob) = (bank.pubkey(), KeyPair::new().pubkey());
    let stakes: HashMap<_, _> = vec![(leader, 10)].into_iter().collect();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));
    writer.submit_all((1..151).map(pay).collect());
    let pieces: Vec<TurnPiece> = writer.take_turn(0).into_iter()
        .filter_map(|message| match message {
            Message::Piece(piece) => Some(piece),
            _ => None,
        })
        .collect();
    let count = pieces.len();
    assert!(count > 40);
    // On an ordinary network, a packet with more than 1,472 bytes is cut up on the way.
    for piece in &pieces {
        let size = serialize(&Message::Piece(piece.clone())).unwrap().len();
        assert!(size <= 1_472, "{} bytes", size);
    }

    // A machine checks one signature for the turn and one for the way it was cut, and it doesn't
    // matter which pieces get lost.
    let needed = pieces[0].piece.needed as usize;
    for some in vec![&pieces[..needed], &pieces[count - needed..]] {
        let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
        for piece in some {
            reader.receive(Message::Piece(piece.clone()), 0);
        }
        assert!(reader.history() == writer.history());
        assert_eq!(reader.piece_checks(), 2);
        println!("pieces {} to {} of {} put together in {:?}", some[0].piece.index + 1,
                 some[needed - 1].piece.index + 1, count, reader.meter().time(Work::Pieces));
    }

    // Knowing the signatures already doesn't let anything else pass under them.
    let mut signatures = Signatures::default();
    assert!(pieces.iter().all(|piece| piece.verify_with(&leader, &mut signatures)));
    assert_eq!(signatures.count(), 2);
    let lies: Vec<Box<dyn Fn(&mut TurnPiece)>> = vec![
        Box::new(|lie| lie.number += 1),
        Box::new(|lie| lie.after = seed),
        Box::new(|lie| lie.piece.batch = seed),
        Box::new(|lie| lie.piece.bytes[7] ^= 1),
        Box::new(|lie| lie.piece.index += 1),
        Box::new(|lie| lie.piece.path = pieces[4].piece.path.clone()),
        Box::new(|lie| lie.piece.path.truncate(1)),
        Box::new(|lie| lie.piece.path.clear()),
    ];
    for (i, change) in lies.iter().enumerate() {
        let mut lie = pieces[3].clone();
        change(&mut lie);
        assert!(!lie.verify_with(&leader, &mut signatures), "lie {} was believed", i);
        assert!(!lie.verify(&leader), "lie {} was believed", i);
    }
    // It still has to be the one whose turn it is.
    assert!(!pieces[3].verify_with(&bob, &mut signatures));
    assert!(pieces[3].verify_with(&leader, &mut signatures));
}

#[test]
fn a_long_ledger_does_not_slow_a_machine_down() {
    let mint = Mint::new(1_000_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();

    // Forty turns with a hundred payments in each. Both machines have checked the signatures
    // before the watch starts.
    let mut times = vec![];
    for now in 0..40 {
        let first = now as i64 * 100 + 1;
        let payments: Vec<Event> = (first..first + 100).map(&pay).collect();
        writer.submit_all(payments.clone());
        reader.submit_all(payments);
        let start = Instant::now();
        for message in writer.take_turn(now) {
            reader.receive(message, now);
        }
        times.push(start.elapsed());
        assert!(reader.history() == writer.history());
        // The vote still stands for everything that ever happened.
        assert_eq!(reader.decided().unwrap().root, history_root(reader.history()));
    }
    assert_eq!(reader.balance(&bob), (1..4_001).sum::<i64>());
    // Take the quickest of ten, because other programs may be busy too.
    let (early, late) = (times[..10].iter().min().unwrap(), times[30..].iter().min().unwrap());
    println!("a turn takes {:?} on a short ledger and {:?} on a long one", early, late);
    assert!(*late < *early * 3 / 2, "{:?} and then {:?}", early, late);
}

#[test]
fn a_machine_votes_for_the_right_history_after_it_switched() {
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let (leader, key, bob) = (KeyPair::new(), KeyPair::new(), KeyPair::new().pubkey());
    let stakes: HashMap<_, _> =
        vec![(leader.pubkey(), 10), (key.pubkey(), 1)].into_iter().collect();
    let mut machine = Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let numbers: Vec<u64> =
        (0..).filter(|turn| rules.schedule.leader(*turn) == leader.pubkey()).take(12).collect();
    let mut tokens = 0;
    let mut write = |history: &[Entry], number, count| {
        let events = (0..count).map(|_| {
            tokens += 1;
            Event::Transaction(Transaction::new(&bank, bob, tokens, seed))
        });
        rules.write(history, &leader, number, events.collect()).unwrap()
    };
    // Send a turn, and count the votes that come back. Each has to be for what is there now.
    let send = |machine: &mut Machine, turn: &Turn| {
        let mut votes = 0;
        for piece in turn.cut(&leader).unwrap() {
            for message in machine.receive(Message::Piece(piece), turn.number) {
                if let Message::Vote(vote) = message {
                    assert_eq!(vote.id, machine.history().last().unwrap().id);
                    assert_eq!(vote.root, history_root(machine.history()));
                    votes += 1;
                }
            }
        }
        votes
    };

    // It follows one turn, until the leader votes for another one with fewer payments in it.
    let left = write(&opening, numbers[1], 5);
    assert_eq!(send(&mut machine, &left), 1);
    let other = write(&opening, numbers[2], 2);
    assert_eq!(send(&mut machine, &other), 0);
    let mut history = opening.clone();
    history.extend(other.entries);
    assert!(machine.history() != &history[..]);
    let vote = SignedVote::new(&mut Tower::new(seed, 50), &leader, &history).unwrap();
    machine.receive(Message::Vote(vote), numbers[2]);
    assert!(machine.history() == &history[..]);

    // As soon as it may vote again, its votes are for what is in this history and nothing else.
    let mut votes = 0;
    for number in &numbers[3..] {
        let turn = write(&history, *number, 1);
        votes += send(&mut machine, &turn);
        history.extend(turn.entries);
        assert!(machine.history() == &history[..]);
    }
    assert!(votes > 0);
}

#[test]
fn a_payment_is_found_in_a_long_line_at_once() {
    // Nobody checks signatures in the line, so these can have anything in them.
    let from = KeyPair::new().pubkey();
    let event = |tx_sig: u64, sig: u64| {
        let fill = |n: u64| Signature::clone_from_slice(hash(&serialize(&n).unwrap()).repeat(2).as_slice());
        Event::Signature { from, tx_sig: fill(tx_sig), sig: fill(sig) }
    };

    // The old way was a plain list. Do the same to both, many times over, and they have to stay
    // the same. Some events here share a seal with another one.
    let (mut line, mut list) = (Waiting::default(), vec![]);
    for step in 0..3_000u64 {
        let random = hash(&serialize(&step).unwrap());
        let some = event(u64::from(random[0] % 2), u64::from(random[1] % 40));
        match random[2] % 8 {
            0 => {
                line.remove(&some.seal());
                list.retain(|other: &Event| other.seal() != some.seal());
            }
            1 => assert_eq!(line.pop(), if list.is_empty() { None } else { Some(list.remove(0)) }),
            2 => {
                let front = vec![some, event(2, u64::from(random[3]))];
                line.push_front(&front);
                list.retain(|other| !front.contains(other));
                list = front.into_iter().chain(list).collect();
            }
            _ => {
                assert_eq!(line.contains(&some), list.contains(&some));
                line.push(some.clone());
                if !list.contains(&some) {
                    list.push(some);
                }
            }
        }
        assert_eq!((line.len(), line.first()), (list.len(), list.first()));
    }
    while let Some(first) = line.pop() {
        assert_eq!(first, list.remove(0));
    }
    assert!(list.is_empty());

    // Now a line as long as a machine allows. A few hundred more come in, and a turn takes a few
    // hundred out.
    let events: Vec<Event> = (0..10_300).map(|n| event(n, n)).collect();
    let (old, new) = events.split_at(10_000);
    let mut list = old.to_vec();
    let start = Instant::now();
    for event in new {
        if !list.contains(event) {
            list.push(event.clone());
        }
    }
    let written: HashSet<Vec<u8>> = old[..300].iter().map(|event| event.seal()).collect();
    list.retain(|event| !written.contains(&event.seal()));
    let slow = start.elapsed();

    let mut line = Waiting::default();
    old.iter().for_each(|event| line.push(event.clone()));
    let start = Instant::now();
    new.iter().for_each(|event| line.push(event.clone()));
    old[..300].iter().for_each(|event| line.remove(&event.seal()));
    let quick = start.elapsed();
    println!("300 in and 300 out of a line of 10000: {:?} the old way, {:?} now", slow, quick);
    assert_eq!((line.len(), line.first()), (list.len(), list.first()));
    assert!(quick * 5 < slow, "{:?} and {:?}", slow, quick);
}

#[test]
fn more_payments_fit_into_one_turn() {
    let mint = Mint::new(1_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();

    // One of everything that is written differently, and payments that only look ordinary.
    let ordinary = Transaction::new(&bank, bob, 7, seed);
    let mut two_amounts = ordinary.clone();
    two_amounts.tokens = 8;
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);
    let (old, new) = (Coin::new(5), Coin::new(5));
    let mut events = vec![
        Event::Transaction(ordinary.clone()),
        Event::Transaction(Transaction::new(&bank, bob, 9, hash(b"another entry"))),
        Event::Transaction(two_amounts),
        Event::Transaction(Transaction::new(&bank, bob, i64::min_value(), seed)),
        Event::Transaction(Transaction::new_on_date(&bank, bob, noon, 3, seed)),
        Event::Transaction(Transaction::new_coin(&bank, 100, seed)),
        Event::new_timestamp(&bank, noon),
        Event::new_hidden_payment(&[old], &[new], seed).unwrap(),
    ];
    // More different recent entries than the list has room for.
    for n in 0..300u64 {
        let mut payment = ordinary.clone();
        payment.last_id = hash(&serialize(&n).unwrap());
        events.push(Event::Transaction(payment));
    }
    let empty = serialize(&Packed::default()).unwrap().len();
    let mut packed = Packed::default();
    let bytes: usize = events.iter().map(|event| packed.push(event)).sum();
    assert_eq!(serialize(&packed).unwrap().len(), empty + bytes);
    assert!(packed.unpack().unwrap() == events);

    let entry = create_entry(&seed, 5, events);
    let entries = vec![next_tick(&seed, 3), entry.clone()];
    assert!(unpack(&pack(&entries)).unwrap() == entries);
    assert_eq!(pack(&entries).len(), 8 + entries.iter().map(packed::size).sum::<usize>());

    // A list that is too short, or bytes that end early, are refused without a crash.
    let one = create_entry(&seed, 5, vec![Event::Transaction(ordinary.clone())]);
    let mut data = pack(&[one.clone()]);
    assert!(unpack(&data[..data.len() - 1]).is_none());
    let id = data.len() - 65;
    data[id] = 1;
    assert!(unpack(&data).is_none());

    // The writer has more waiting than fits. Everything that others get from it is the same.
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));
    let messages = writer.submit_all((1..601).map(pay).collect());
    let (count, groups) = (messages.len(), Message::pack(messages));
    println!("{} payments travel in {} packets", count, groups.len());
    for message in groups.into_iter().chain(writer.take_turn(0)) {
        let bytes = serialize(&message).unwrap();
        reader.receive(deserialize(&bytes).unwrap(), 0);
    }
    assert!(reader.history() == writer.history());
    let turn = &reader.history()[2];
    let plain = serialize(turn).unwrap().len() / turn.events.len();
    let short = packed::size(turn) / turn.events.len();
    println!("a turn has {} payments, with {} bytes each instead of {}",
             turn.events.len(), short, plain);
    // In 56 kilobytes there was room for 265 of these.
    assert!(turn.events.len() > 390);

    // Someone who reads it page by page gets all of it, in one packet.
    let page = Message::Page(reader.page(None).unwrap());
    let bytes = serialize(&page).unwrap();
    assert!(bytes.len() <= 65_507);
    assert_eq!(deserialize::<Message>(&bytes).unwrap(), page);
}

#[test]
fn only_balances_that_changed_are_worked_out_again() {
    // Few different keys, so that accounts come and go all the time. The first byte is the same
    // for all but one, and the lowest and the highest key are in it too.
    let key = |byte: u8| match byte % 32 {
        0 => PublicKey::default(),
        31 => PublicKey::clone_from_slice(&[255; 32]),
        n => {
            let mut key = hash(&[n]);
            key[0] = 7;
            key[1] = n / 8;
            key
        }
    };
    let mut balances = HashMap::new();
    let (mut tree, mut old) = (BalanceTree::new(&balances), vec![]);
    for step in 0..2_000u64 {
        let random = hash(&serialize(&step).unwrap());
        let (owner, tokens) = (key(random[0]), i64::from(random[1] % 3) * 50);
        balances.insert(owner, tokens);
        tree.set(owner, Value::Number(tokens));
        // Sometimes several change before anyone looks.
        if random[2] % 2 == 0 {
            assert_eq!(tree.root(), BalanceTree::new(&balances).root());
        }
        let asked = key(random[3]);
        let (account, path) = tree.prove(&asked);
        assert_eq!(account.balance_of(&asked), Some(*balances.get(&asked).unwrap_or(&0)));
        assert_eq!(account.root(&path), tree.root());
        if step % 100 == 0 {
            old.push((tree.clone(), tree.root(), balances.clone()));
        }
    }
    // The copies from before still say what was true then.
    for (tree, root, balances) in old {
        assert_eq!((tree.root(), BalanceTree::new(&balances).root()), (root, root));
        let (account, path) = tree.prove(&key(5));
        assert_eq!(account.balance_of(&key(5)), Some(*balances.get(&key(5)).unwrap_or(&0)));
        assert_eq!(account.root(&path), root);
    }

    // Ten thousand people, and a full turn of payments between some of them.
    let person = |n: u64| hash(&serialize(&n).unwrap());
    let mut balances = Balances::default();
    (0..10_000).for_each(|n| balances.give(person(n), 1_000));
    balances.tree().root();
    for n in 0..406 {
        balances.take(person(n * 7), 5);
        balances.give(person(n * 11 + 3), 5);
    }
    let start = Instant::now();
    let slow_root = BalanceTree::new(&balances).root();
    let slow = start.elapsed();
    let start = Instant::now();
    let root = balances.tree().root();
    let quick = start.elapsed();
    println!("a turn of 406 payments among 10000 people: {:?} the old way, {:?} now", slow, quick);
    assert_eq!(root, slow_root);
    assert!(quick < slow, "{:?} and {:?}", slow, quick);

    // A machine votes for the same balances as someone who works them out from the start, also
    // after somebody gave everything away.
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let (bank, bob, carol) = (mint.keypair(), KeyPair::new(), KeyPair::new());
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut machine = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let payments = vec![(&bank, &bob, 30), (&bob, &carol, 30), (&carol, &bank, 12)];
    for (now, (from, to, tokens)) in (0..).zip(payments) {
        let payment = Transaction::new(from, to.pubkey(), tokens, seed);
        machine.submit(Event::Transaction(payment)).unwrap();
        machine.take_turn(now);
        let vote = SignedVote::new(&mut Tower::new(seed, 50), &bank, machine.history()).unwrap();
        assert_eq!(machine.decided().unwrap().balances, vote.balances);
    }
    assert_eq!((machine.balance(&bob.pubkey()), machine.balance(&carol.pubkey())), (0, 18));
    let statement = machine.statement(&bob.pubkey()).unwrap();
    assert_eq!(statement.verify(&bob.pubkey(), &stakes).unwrap().0, 0);
}

#[test]
fn a_busy_machine_does_not_lose_its_mail() {
    let mint = Mint::new(1_000_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let payments = (1..2_001)
        .map(|tokens| Message::Event(Event::Transaction(Transaction::new(&bank, bob, tokens, seed))))
        .collect();
    let packets = Message::pack(payments);
    assert!(packets.len() > 30);

    let clock = Clock::new(SystemTime::now() + Duration::from_secs(3_600), Duration::from_secs(1));
    let (sender, socket) =
        (UdpSocket::bind("127.0.0.1:0").unwrap(), UdpSocket::bind("127.0.0.1:0").unwrap());
    let addrs = vec![sender.local_addr().unwrap(), socket.local_addr().unwrap()];
    let machine = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    let node = Node::start(machine, socket, &addrs, clock).unwrap();
    let send = |message: &Message| {
        sender.send_to(&serialize(message).unwrap(), addrs[1]).unwrap();
        // This is about a machine that is busy, and not about how fast a computer can send.
        sleep(Duration::from_millis(5));
    };

    // The machine can't do anything while someone looks at it. All of this comes in meanwhile,
    // and the vote is last.
    let vote = SignedVote::new(&mut Tower::new(seed, 50), &bank, &opening).unwrap();
    node.look(|_| {
        packets.iter().for_each(&send);
        send(&Message::Vote(vote.clone()));
    });

    // The vote doesn't have to wait for the payments, and none of those is lost.
    let start = Instant::now();
    let (mut checks, mut at_vote) = (0, None);
    while checks < 2_000 && start.elapsed() < Duration::from_secs(60) {
        sleep(Duration::from_millis(5));
        let decided = node.look(|machine| {
            checks = machine.checks();
            machine.decided().cloned()
        });
        if decided.is_some() && at_vote.is_none() {
            assert_eq!(decided, Some(vote.clone()));
            at_vote = Some(checks);
        }
    }
    println!("{} of 2000 payments came in, and {:?} were checked before the vote", checks, at_vote);
    assert_eq!(checks, 2_000);
    assert!(at_vote.unwrap() < 1_000);
}

#[test]
fn a_flood_of_junk_does_not_stop_anyone_else() {
    let mint = Mint::new(1_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let (own, voter) = (KeyPair::new(), KeyPair::new());
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let stakes: HashMap<_, _> =
        vec![(own.pubkey(), 1), (voter.pubkey(), 10)].into_iter().collect();
    let pay = |to, tokens| {
        Message::Event(Event::Transaction(Transaction::new(&bank, to, tokens, seed)))
    };

    // Junk: questions that make no sense, and payments from someone who has nothing. A pile that
    // is full for big messages may still have a gap for small ones, so those come last.
    let poor = KeyPair::new();
    let unpaid: Vec<Event> = (1..200).map(|tokens| {
        Event::Transaction(Transaction::new(&poor, bob, tokens, seed))
    }).collect();
    let junk = vec![
        (Message::Find(vec![7; 60_000]), MAX_PILE_BYTES / 60_000 + 100),
        (Message::Find(vec![7; 1_000]), 80),
        (Message::Find(vec![]), 120),
        (Message::Events(unpaid.clone()), MAX_PILE_BYTES / 25_000),
        (Message::Event(unpaid[0].clone()), 200),
    ];

    let clock = Clock::new(SystemTime::now() + Duration::from_secs(3_600), Duration::from_secs(1));
    let bind = || UdpSocket::bind("127.0.0.1:0").unwrap();
    let (friend, stranger, wallet, socket) = (bind(), bind(), bind(), bind());
    let addrs = vec![friend.local_addr().unwrap(), socket.local_addr().unwrap()];
    let mut machine = Machine::new(own, &opening, &seed, &stakes, 50).unwrap();
    // It has written one turn, and with the other one's vote for that, people can ask about it.
    let first = (0..).find(|turn| machine.leader(*turn) != voter.pubkey()).unwrap();
    machine.take_turn(first);
    let vote = SignedVote::new(&mut Tower::new(seed, 50), &voter, machine.history()).unwrap();
    assert_eq!(machine.statement(&mint.pubkey()), None);
    let node = Node::start(machine, socket, &addrs, clock).unwrap();
    let send = |from: &UdpSocket, bytes: &[u8]| {
        from.send_to(bytes, addrs[1]).unwrap();
    };

    // The stranger sends more of both than there is room for, and everyone else comes after that.
    // The machine can't do anything while someone looks at it, so none of the junk is gone yet.
    node.look(|_| {
        for (message, times) in &junk {
            let bytes = serialize(message).unwrap();
            for _ in 0..*times {
                send(&stranger, &bytes);
                sleep(Duration::from_millis(4));
            }
        }
        send(&friend, &serialize(&Message::Vote(vote.clone())).unwrap());
        send(&friend, &serialize(&pay(bob, 5)).unwrap());
        send(&wallet, &serialize(&pay(carol, 7)).unwrap());
        send(&wallet, &serialize(&Message::Balance(mint.pubkey())).unwrap());
        sleep(Duration::from_millis(100));
    });

    // The vote counts, and the wallet gets an answer.
    wallet.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut buffer = vec![0; 64 * 1024];
    let answer = wallet.recv_from(&mut buffer).map(|(len, _)| deserialize(&buffer[..len]).unwrap());
    match answer {
        Ok(Message::Statement(_)) => (),
        other => panic!("the wallet should have an answer: {:?}", other),
    }
    assert_eq!(node.look(|machine| machine.decided().unwrap().id), vote.id);

    // Both payments came in too. The machine writes them down when it has a turn.
    let start = Instant::now();
    while node.look(|machine| machine.checks()) < 201 {
        assert!(start.elapsed() < Duration::from_secs(60), "a payment got lost");
        sleep(Duration::from_millis(5));
    }
    let mut machine = node.stop();
    let next = (first + 1..).find(|turn| machine.leader(*turn) != voter.pubkey()).unwrap();
    machine.take_turn(next);
    assert_eq!((machine.balance(&bob), machine.balance(&carol)), (5, 7));
}

#[test]
fn senders_take_turns_in_an_inbox() {
    let mint = Mint::new(1_000);
    let vote = SignedVote::new(&mut Tower::new(mint.seed(), 50), &mint.keypair(),
                               &mint.create_entries()).unwrap();
    let vote = Message::Vote(vote);
    let pay = |tokens| {
        let payment = Transaction::new(&mint.keypair(), mint.pubkey(), tokens, mint.seed());
        Message::Event(Event::Transaction(payment))
    };
    let address = |port: u16| format!("127.0.0.1:{}", port).parse().unwrap();
    let (machine, flooder, person) = (address(1), address(2), address(3));
    let none = Duration::from_millis(0);

    // Somebody fills up the pile, and then two others come with something small. There is room
    // for them, because the one who has the most loses something. That one can't get it back.
    let (inbox, part) = (Inbox::new(&[machine]), MAX_PILE_BYTES / 4);
    for tokens in 1..5 {
        assert!(inbox.add(pay(tokens), flooder, part));
    }
    assert!(!inbox.add(pay(5), flooder, 1));
    assert!(inbox.add(pay(6), person, 2_000));
    assert!(inbox.add(pay(7), address(4), 2_000));
    assert!(!inbox.add(pay(8), flooder, part));

    // Everyone gets a turn, so nobody waits for all of the junk. The newest of it is gone.
    let order = vec![(1, flooder), (6, person), (7, address(4)), (2, flooder), (3, flooder)];
    for (tokens, from) in order {
        assert_eq!(inbox.take(none), Some((pay(tokens), from)));
    }
    assert_eq!(inbox.take(none), None);

    // One bad machine that never stops sending votes can't keep a person waiting forever, and
    // votes from a stranger don't go before those from a machine.
    assert!(inbox.add(pay(9), person, 300));
    assert!(inbox.add(vote.clone(), flooder, 300));
    for _ in 0..100 {
        assert!(inbox.add(vote.clone(), machine, 300));
    }
    let order: Vec<_> = (0..102).map(|_| inbox.take(none).unwrap().1).collect();
    assert!(order[..8].iter().all(|from| *from == machine));
    assert!(order[..20].contains(&person) && order[..20].contains(&flooder));
    assert_eq!(inbox.take(none), None);
}

#[test]
fn an_inbox_keeps_room_for_votes() {
    let mint = Mint::new(1_000);
    let vote = SignedVote::new(&mut Tower::new(mint.seed(), 50), &mint.keypair(),
                               &mint.create_entries()).unwrap();
    let payment = Transaction::new(&mint.keypair(), mint.pubkey(), 1, mint.seed());
    let (payment, vote) = (Message::Event(Event::Transaction(payment)), Message::Vote(vote));
    let from = "127.0.0.1:1".parse().unwrap();

    // Fill it up with payments. It says no to more of those, but not to a vote.
    let (inbox, half) = (Inbox::default(), MAX_PILE_BYTES / 2);
    assert!(inbox.add(payment.clone(), from, half));
    assert!(inbox.add(payment.clone(), from, half));
    assert!(!inbox.add(payment.clone(), from, 1));
    assert!(inbox.add(vote.clone(), from, 300));

    // The vote comes out first. What was taken out makes room again.
    let none = Duration::from_millis(0);
    assert_eq!(inbox.take(none), Some((vote, from)));
    assert_eq!(inbox.take(none), Some((payment.clone(), from)));
    assert!(inbox.add(payment.clone(), from, half));
    assert_eq!(inbox.take(none), Some((payment.clone(), from)));
    assert_eq!(inbox.take(none), Some((payment, from)));
    assert_eq!(inbox.take(none), None);
}

#[test]
fn a_payment_that_got_lost_is_said_again() {
    let mint = Mint::new(1_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let (poor, bob, carol) = (KeyPair::new(), KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut writer = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    // This one never has a turn, so what it was handed has to be written by somebody else.
    let mut helper = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    let pay = |from: &KeyPair, to, tokens| {
        Event::Transaction(Transaction::new(from, to, tokens, seed))
    };
    let turn = |writer: &mut Machine, helper: &mut Machine, now| {
        for message in writer.take_turn(now) {
            helper.receive(message, now);
        }
        assert!(helper.history() == writer.history());
    };
    // What the helper says at the start of a turn, not counting its other messages.
    let says = |helper: &mut Machine, now| -> Vec<Event> {
        let messages = helper.take_turn(now).into_iter();
        messages.filter_map(|message| match message {
            Message::Event(event) => Some(event),
            _ => None,
        }).collect()
    };

    // The writer has two turns full of its own, and the helper knows of those. Somebody hands the
    // helper two payments, and they get lost on their way to the writer. One can't be paid.
    let many: Vec<Event> = (1..701).map(|tokens| pay(&bank, bob, tokens)).collect();
    writer.submit_all(many.clone());
    helper.receive(Message::Events(many), 0);
    let (lost, unpaid) = (pay(&bank, carol, 7), pay(&poor, carol, 5));
    assert_eq!(helper.submit_all(vec![lost.clone(), unpaid.clone()]).len(), 2);

    // Turn 0 is full, so it may just not have been their turn yet. Turn 1 isn't, but it is too
    // early to worry. After turn 2 it is clear that the writer doesn't have them.
    turn(&mut writer, &mut helper, 0);
    assert_eq!(says(&mut helper, 1), vec![]);
    turn(&mut writer, &mut helper, 1);
    assert_eq!(writer.history()[2].events.len() + writer.history()[3].events.len(), 700);
    assert_eq!(says(&mut helper, 2), vec![]);
    turn(&mut writer, &mut helper, 2);
    let again = says(&mut helper, 3);
    assert_eq!(again, vec![lost.clone(), unpaid.clone()]);
    assert_eq!(says(&mut helper, 3), vec![]);

    // This time they arrive. The good one is written and never said again. The other one is
    // still waiting here, but nobody goes on about it forever.
    for event in again {
        writer.receive(Message::Event(event), 3);
    }
    turn(&mut writer, &mut helper, 3);
    assert_eq!(writer.history()[5].events, vec![lost.clone()]);
    assert_eq!(helper.balance(&carol), 7);
    let mut repeats = 0;
    for now in 4..40 {
        let said = says(&mut helper, now);
        assert!(!said.contains(&lost));
        repeats += said.len();
        turn(&mut writer, &mut helper, now);
    }
    assert!(repeats > 0 && repeats < 10, "it was said {} times", repeats);
}

#[test]
fn the_old_way_and_the_new_way_give_the_same_answers() {
    let mint = Mint::new(1_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let keys = vec![Mint::new(10), Mint::new(10)];
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();
    machines[0].work_the_old_way();

    // Turn by turn, both get the same things to write down, and either may be the one to do it.
    let mut play = |events: Vec<Event>, now| {
        for machine in &mut machines {
            machine.receive(Message::Events(events.clone()), now);
        }
        let sent: Vec<Message> = machines.iter_mut().flat_map(|m| m.take_turn(now)).collect();
        for message in sent {
            let votes: Vec<Message> =
                machines.iter_mut().flat_map(|m| m.receive(message.clone(), now)).collect();
            // Both votes together are enough for a pledge, and nobody has more to say after that.
            let mut pledges = vec![];
            for vote in votes {
                pledges.extend(machines.iter_mut().flat_map(|m| m.receive(vote.clone(), now)));
            }
            assert!(pledges.iter().all(|answer| matches!(answer, Message::Pledge(_))));
            for pledge in pledges {
                machines.iter_mut().for_each(|m| assert!(m.receive(pledge.clone(), now).is_empty()));
            }
        }
        // It takes both votes, so they have to be for the same balances and the same events.
        let end = machines[0].history().last().unwrap().id;
        assert!(machines[0].history() == machines[1].history());
        assert!(machines.iter().all(|machine| machine.decided().unwrap().id == end));
        assert!(machines.iter().all(|machine| machine.certain().unwrap().id == end));
    };

    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let (mut coins, mut ring, mut deposits) = (vec![], vec![], vec![]);
    for (i, keys) in owners.iter().enumerate() {
        let (coin, note) = CoinNote::new(&keys.address(), 30).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i as u8]));
        ring.push((note.to, deposit.coin));
        coins.push(note.open(keys, &deposit.coin).unwrap().0);
        deposits.push(Event::HiddenDeposit(deposit));
    }
    play(deposits, 0);
    let to = [(owners[0].address(), 20), (owners[1].address(), 10)];
    let payment = RingPayment::new(&[(coins[0].clone(), ring.clone())], &to, &seed).unwrap();
    // Changed after it was signed, and paid by someone who has nothing.
    let mut changed = payment.clone();
    changed.hidden.payment.outputs.swap(0, 1);
    let unpaid = Transaction::new(&KeyPair::new(), bob, 5, seed);
    let mut events = vec![
        Event::RingPayment { payment: changed, last_id: seed },
        Event::RingPayment { payment, last_id: seed },
        Event::Transaction(unpaid),
    ];
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));
    events.extend((1..501).map(pay));
    play(events, 1);
    (2..12).for_each(|now| play(vec![], now));

    for machine in &machines {
        assert_eq!(machine.balance(&bob), (1..501).sum::<i64>());
        assert_eq!(machine.history().iter().map(|entry| entry.events.len()).sum::<usize>(), 510);
    }
    let (old, new) = (&machines[0], &machines[1]);
    println!("signatures on pieces: {} the old way, {} now", old.piece_checks(), new.piece_checks());
    println!("busy for {:?} the old way, {:?} now", old.meter().total(), new.meter().total());
    assert!(old.piece_checks() > new.piece_checks());
    assert!(old.meter().total() > new.meter().total());
}

#[test]
fn many_hidden_amounts_are_checked_in_one_sum() {
    let amounts = [0, 1, 700, u64::max_value(), 5, 6, 7, 8, 9, 10, 11, 12];
    let hide = |tokens: &u64| {
        let key = Blinding::random();
        (RangeProof::new(*tokens, &key), Commitment::new(*tokens, &key))
    };
    let mut proofs: Vec<_> = amounts.iter().map(hide).collect();
    let all_good = |proofs: &[(RangeProof, Commitment)]| {
        RangeProof::verify_all(&proofs.iter().map(|(a, b)| (a, b)).collect::<Vec<_>>())
    };
    assert!(all_good(&proofs) && all_good(&proofs[..1]) && all_good(&[]));
    let start = Instant::now();
    assert!(proofs.iter().all(|(proof, amount)| proof.verify(amount)));
    let alone = start.elapsed();
    let start = Instant::now();
    assert!(all_good(&proofs));
    println!("{} amounts: {:?} one by one, {:?} in one sum", proofs.len(), alone, start.elapsed());

    // One wrong amount among good ones is enough, wherever it is. So are two at once, also when
    // they are off by the same number in both directions.
    let good = proofs.clone();
    for place in vec![0, 5, 11] {
        proofs[place].1 = hide(&3).1;
        assert!(!all_good(&proofs), "a wrong amount at {} got through", place);
        proofs = good.clone();
    }
    let (one, other) = (Blinding::random(), Blinding::random());
    let two = |first, second| vec![
        (RangeProof::new(500, &one), Commitment::new(first, &one)),
        (RangeProof::new(500, &other), Commitment::new(second, &other)),
    ];
    assert!(all_good(&two(500, 500)));
    assert!(!all_good(&two(501, 499)));
    // A real proof doesn't cover its neighbour's amount, and every byte counts.
    let mut swapped = good.clone();
    let first = swapped[0].1;
    swapped[0].1 = swapped[1].1;
    swapped[1].1 = first;
    assert!(!all_good(&swapped));
    let data = serialize(&good[2].0).unwrap();
    for position in (0..9).map(|i| i * 32).chain((0..12).map(|i| 296 + i * 32)) {
        let mut changed = data.clone();
        changed[position + 1] ^= 1;
        proofs[2].0 = deserialize(&changed).unwrap();
        assert!(!all_good(&proofs), "byte {} was not checked", position + 1);
    }
    // An amount below zero has no proof, whatever the sender claims.
    proofs = good.clone();
    proofs[4] = (RangeProof::new(500, &one), hide_negative(500, &one));
    assert!(!all_good(&proofs));

    // Every kind of event with hidden amounts, and one bad range in the middle. Only that one is
    // refused, even though it was in the same sum as the others.
    let seed = hash(b"a ledger");
    let pay = |tokens| {
        Event::new_hidden_payment(&[Coin::new(tokens)], &[Coin::new(tokens)], seed).unwrap()
    };
    let owner = ReceiverKeys::new();
    let (coin, note) = CoinNote::new(&owner.address(), 30).unwrap();
    let coin = note.open(&owner, &coin.commitment()).unwrap().0;
    let to = [(owner.address(), 30)];
    let addressed = AddressedPayment::new(&[coin.clone()], &to, &seed).unwrap();
    let bob = KeyPair::new().pubkey();
    let out = HiddenWithdrawal::new(&[coin], &owner.address(), bob, 10, seed).unwrap();
    let mut bad = pay(9);
    if let Event::HiddenPayment { ref mut payment, .. } = bad {
        payment.outputs[0].range = RangeProof::new(8, &Blinding::random());
    }
    let events = vec![
        pay(1),
        Event::AddressedPayment { payment: addressed, last_id: seed },
        bad,
        Event::HiddenWithdrawal(out),
        Event::new_timestamp(&KeyPair::new(), Utc.ymd(2018, 3, 28).and_hms(12, 0, 0)),
    ];
    let answers = Checked::default().verify_all(&events.iter().collect::<Vec<_>>());
    assert_eq!(answers, vec![true, true, false, true, true]);
    assert_eq!(events.iter().map(|event| event.verify()).collect::<Vec<_>>(), answers);
}

#[test]
fn a_machine_that_tells_two_stories_is_caught() {
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());

    // The fifth machine is the thief. It writes its first turn twice, with the same money going
    // to Bob in one and to Carol in the other.
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let thief = keys[4].keypair();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let turn = (0..).find(|turn| rules.schedule.leader(*turn) == thief.pubkey()).unwrap();
    let version = |to| {
        let payment = Transaction::new(&mint.keypair(), to, 900, seed);
        rules.write(&opening, &thief, turn, vec![Event::Transaction(payment)]).unwrap()
    };
    let pieces = |turn: &Turn| turn.cut(&thief).unwrap();
    let (one, other) = (pieces(&version(bob)), pieces(&version(carol)));

    // Two of the machines only hear the first story, and the other two only the second one.
    let mut machines: Vec<Machine> = keys[..4].iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();
    let wrap = |pieces: &[TurnPiece]| pieces.iter().cloned().map(Message::Piece).collect();
    deliver(&mut machines[..2], wrap(&one), turn);
    deliver(&mut machines[2..], wrap(&other), turn);
    assert!(machines[0].history() != machines[2].history());
    assert!(machines.iter().all(|machine| machine.caught().is_empty()));

    // They talk to each other, and then all of them know who it was, and have proof. The money
    // was only spent once, and it's the same story for everyone.
    for now in turn + 1..turn + 12 {
        play(&mut machines, now);
    }
    let history = machines[0].history();
    for machine in &machines {
        assert!(machine.history() == history);
        let caught = machine.caught();
        assert_eq!(caught.len(), 1);
        assert_eq!(caught[0].liar(), thief.pubkey());
        assert!(caught[0].verify());
        let paid = (machine.balance(&bob), machine.balance(&carol));
        assert!(paid == (900, 0) || paid == (0, 900), "{:?}", paid);
        assert_eq!(paid, (machines[0].balance(&bob), machines[0].balance(&carol)));
    }

    // Nobody can be blamed for what they didn't do. The same story twice is no lie, two turns
    // with other numbers aren't either, and it has to be signed by the one it is about.
    let (a, b) = (one[0].signed(), other[0].signed());
    let honest = keys[0].pubkey();
    let stories = |a: &SignedTurn, b: &SignedTurn| {
        TwoStories::Turns { leader: thief.pubkey(), turns: [a.clone(), b.clone()] }
    };
    assert!(stories(&a, &b).verify());
    assert!(!stories(&a, &a).verify());
    assert!(!stories(&a, &one[1].signed()).verify());
    let next = Turn::new(&thief, turn + 1, opening[1].id, version(carol).entries);
    assert!(!stories(&a, &pieces(&next)[0].signed()).verify());
    let mut changed = b.clone();
    changed.batch = seed;
    assert!(!stories(&a, &changed).verify());
    let framed = TwoStories::Turns { leader: honest, turns: [a.clone(), b.clone()] };
    assert!(!framed.verify());
    let mut fresh = Machine::new(keys[1].keypair(), &opening, &seed, &stakes, 50).unwrap();
    for lie in vec![framed, stories(&a, &a)] {
        fresh.receive(Message::Caught(lie), turn);
        assert!(fresh.caught().is_empty());
    }

    // It works for votes too. This one says at the same moment that each version is the real one.
    let vote = |version: &Turn| {
        let history: Vec<Entry> = opening.iter().chain(&version.entries).cloned().collect();
        SignedVote::new(&mut Tower::new(seed, 50), &thief, &history).unwrap()
    };
    let votes = [vote(&version(bob)), vote(&version(carol))];
    fresh.receive(Message::Vote(votes[0].clone()), turn);
    fresh.receive(Message::Vote(votes[0].clone()), turn);
    assert!(fresh.caught().is_empty());
    fresh.receive(Message::Vote(votes[1].clone()), turn);
    assert_eq!(fresh.caught(), vec![&TwoStories::Votes(votes.clone())]);
    let mut forged = votes[1].clone();
    forged.voter = honest;
    assert!(TwoStories::from_votes(&votes[0], &forged).is_none());

    // It goes on to say so, but not forever.
    let mut told = 0;
    for now in 0..20 {
        let said = fresh.take_turn(now);
        told += said.iter().filter(|message| matches!(message, Message::Caught(_))).count();
    }
    assert!(told > 0 && told < 10, "it was told {} times", told);
}

#[test]
fn machines_compare_what_a_leader_told_them() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys[..3].iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();
    let thief = keys[3].keypair();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let turn = (0..).find(|turn| rules.schedule.leader(*turn) == thief.pubkey()).unwrap();

    // Each of the first two hears one story, and the third one hears nothing. Nobody votes for
    // what they heard, as if those votes were lost, so nobody misses anything and asks for it.
    for machine in &mut machines[..2] {
        let payment = Transaction::new(&mint.keypair(), KeyPair::new().pubkey(), 900, seed);
        let turn = rules.write(&opening, &thief, turn, vec![Event::Transaction(payment)]).unwrap();
        for piece in turn.cut(&thief).unwrap() {
            machine.receive(Message::Piece(piece), turn.number);
        }
        assert!(machine.caught().is_empty());
    }
    let mut passed_on = |machine: &mut Machine, now| -> Vec<Message> {
        let said = machine.take_turn(now).into_iter();
        said.filter(|message| match *message {
            Message::Piece(ref piece) => piece.number == turn,
            _ => false,
        }).collect()
    };
    let said: Vec<Message> = (0..2).flat_map(|i| passed_on(&mut machines[i], turn + 1)).collect();
    assert_eq!(said.len(), 2, "one piece from each is enough");
    for machine in &mut machines {
        said.iter().for_each(|piece| drop(machine.receive(piece.clone(), turn + 1)));
        assert_eq!(machine.caught().len(), 1, "it never compared the two stories");
        assert_eq!(machine.caught()[0].liar(), thief.pubkey());
    }
    // Once is enough, or the same pieces would go around forever.
    (0..2).for_each(|i| assert!(passed_on(&mut machines[i], turn + 2).is_empty()));
}

#[test]
fn a_machine_that_was_away_hears_who_lied() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut machines: Vec<Machine> = keys[..2].iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();
    let mut late = machines.pop().unwrap();
    let thief = keys[2].keypair();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let turn = (0..).find(|turn| rules.schedule.leader(*turn) == thief.pubkey()).unwrap();
    for to in (0..2).map(|_| KeyPair::new().pubkey()) {
        let payment = Transaction::new(&mint.keypair(), to, 900, seed);
        let turn = rules.write(&opening, &thief, turn, vec![Event::Transaction(payment)]).unwrap();
        for piece in turn.cut(&thief).unwrap() {
            machines[0].receive(Message::Piece(piece), turn.number);
        }
    }
    // It tells everyone a few times, and then less and less often. The other one is off for long.
    let is_told = |message: &Message| matches!(message, Message::Caught(_));
    let mut told = vec![];
    for now in 0..70 {
        if machines[0].take_turn(turn + 1 + now).iter().any(&is_told) {
            told.push(now);
        }
    }
    assert_eq!(told, vec![0, 1, 2, 3, 4, 8, 16, 32, 64]);

    // Then it comes back and asks what it missed.
    let answers = machines[0].receive(Message::Ask(vec![]), turn + 71);
    answers.into_iter().for_each(|answer| drop(late.receive(answer, turn + 71)));
    assert_eq!(late.caught().len(), 1, "it was never told who lied");
    assert_eq!(late.caught()[0].liar(), thief.pubkey());
}

/// Put pieces that don't belong together under one signature, as only the leader could.
fn sign_together(pieces: &mut [TurnPiece; 3], leader: &KeyPair) {
    let leaves: Vec<Hash> = pieces.iter().map(|piece| {
        let piece = &piece.piece;
        let parts = (piece.batch, piece.len, piece.needed, piece.index, &piece.bytes);
        hash(&[vec![3], serialize(&parts).unwrap()].concat())
    }).collect();
    let pair = |left: &Hash, right: &Hash| hash(&[&[1], &left[..], &right[..]].concat());
    let first = pair(&leaves[0], &leaves[1]);
    let root = pair(&first, &leaves[2]);
    let sig = leader.sign(&serialize(&("loomi pieces", root)).unwrap());
    let paths = vec![
        vec![Step::Right(leaves[1]), Step::Right(leaves[2])],
        vec![Step::Left(leaves[0]), Step::Right(leaves[2])],
        vec![Step::Left(first)],
    ];
    for (piece, path) in pieces.iter_mut().zip(paths) {
        piece.piece.path = path;
        piece.piece.sig = Signature::clone_from_slice(sig.as_ref());
        assert!(piece.verify(&leader.pubkey()));
    }
}

#[test]
fn a_thief_cannot_cut_one_machine_off() {
    let bob = KeyPair::new().pubkey();
    let mint = Mint::new(1_000_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let thief = keys[4].keypair();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let theft = (0..).find(|turn| rules.schedule.leader(*turn) == thief.pubkey()).unwrap();
    let write = |amounts: std::ops::Range<i64>| {
        let pay = |tokens| Transaction::new(&mint.keypair(), bob, tokens, seed);
        let events = amounts.map(|tokens| Event::Transaction(pay(tokens))).collect();
        rules.write(&opening, &thief, theft, events).unwrap().cut(&thief).unwrap()
    };
    // Broken on purpose, but signed by the one whose turn it is.
    let spoil = |piece: &TurnPiece, with: u8| {
        let mut spoiled = piece.clone();
        spoiled.piece.bytes.iter_mut().for_each(|byte| *byte ^= with);
        spoiled.piece.sign(&thief);
        spoiled
    };
    let start = |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();

    // The first machine gets something else than the three others, and then it hears nothing for
    // a while. After that it has to find its way back to them.
    let play_day = |name: &str, first: Vec<TurnPiece>, rest: &[TurnPiece]| {
        let mut machines: Vec<Machine> = (0..4).map(&start).collect();
        for piece in first {
            machines[0].receive(Message::Piece(piece), theft);
        }
        let rest = rest.iter().cloned().map(Message::Piece).collect();
        deliver(&mut machines[1..], rest, theft);
        for now in theft + 1..theft + 12 {
            play(&mut machines[1..], now);
        }
        for now in theft + 12..theft + 24 {
            play(&mut machines, now);
        }
        for machine in &machines {
            assert!(machine.history() == machines[1].history(), "{}: one is cut off", name);
            assert_eq!(machine.decided().unwrap().id, machine.history().last().unwrap().id);
        }
        machines[0].balance(&bob)
    };

    // Broken pieces of a turn that the others got whole. Then four other versions of it.
    let real = write(900..901);
    let broken = (1..5).map(|n| spoil(&real[1], n)).collect();
    assert_eq!(play_day("broken pieces", broken, &real), 900);
    // In the first of those, the payment is a real one too. So the machine that saw it passes it
    // on, and it can still go through later.
    let versions = (1..5).flat_map(|n| write(n..n + 1)).collect();
    let paid = play_day("many versions", versions, &real);
    assert!(paid >= 900 && paid <= 900 + 1 + 2 + 3 + 4, "{}", paid);

    // Now some pieces of one and the same cut are good, and others aren't. Who gets which would
    // decide who believes the turn. So nobody may, whatever they got.
    let mut mixed = [spoil(&real[0], 1), real[1].clone(), spoil(&real[2], 1)];
    sign_together(&mut mixed, &thief);
    assert_eq!(play_day("a mixed cut", vec![mixed[0].clone()], &mixed), 0);

    // The thief can also go on forever, with one broken piece for each good one. When the others
    // voted for a turn, its pieces still get through.
    let real = write(1..60);
    let needed = real[0].piece.needed as usize;
    assert!(needed > 4);
    let (mut machine, mut voter) = (start(0), start(1));
    let votes: Vec<Message> = real.iter()
        .flat_map(|piece| voter.receive(Message::Piece(piece.clone()), theft))
        .collect();
    assert_eq!(votes.len(), 1);
    let mut junk = 0;
    let mut annoy = |machine: &mut Machine, piece| {
        junk += 1;
        machine.receive(Message::Piece(spoil(piece, junk)), theft);
    };
    (0..20).for_each(|_| annoy(&mut machine, &real[0]));
    machine.receive(votes[0].clone(), theft);
    for piece in &real[..needed] {
        assert_eq!(machine.history(), &opening[..]);
        annoy(&mut machine, piece);
        machine.receive(Message::Piece(piece.clone()), theft);
        annoy(&mut machine, piece);
    }
    assert!(machine.history() == voter.history());
}

#[test]
fn a_thief_cannot_keep_two_halves_apart_with_its_votes() {
    // The thief says this about the end of each half's own history. The first is about now. The
    // second is about a time that is far away, so nothing it says later would replace it.
    apart_with_votes(true, &|now| now + 1);
    apart_with_votes(false, &|_| 1_000_000);
}

fn apart_with_votes(is_caught: bool, slot: &dyn Fn(u64) -> u64) {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..7).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let thief = keys[6].keypair();
    let mut machines: Vec<Machine> = keys[..6].iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();

    // No honest machine would sign this twice for one slot.
    let lie = |machines: &mut [Machine], now: u64| {
        let id = machines[0].history().last().unwrap().id;
        let nothing: [Option<Hash>; 3] = [None; 3];
        let choice = (slot(now), id, nothing);
        let sig = thief.sign(&serialize(&("loomi vote", choice)).unwrap());
        let vote = SignedVote {
            voter: thief.pubkey(),
            slot: slot(now),
            id,
            root: None,
            balances: None,
            holdings: None,
            sig: Signature::clone_from_slice(sig.as_ref()),
        };
        assert!(vote.verify());
        deliver(machines, vec![Message::Vote(vote)], now);
    };

    // For a while the halves don't hear each other, until both have written something.
    let leads = |half: usize, turn| {
        let leader = machines[0].leader(turn);
        keys[3 * half..3 * half + 3].iter().any(|key| key.pubkey() == leader)
    };
    let first = |half| (0..).find(|turn| leads(half, *turn)).unwrap();
    let both = first(0).max(first(1)) + 1;
    let end = (both..).find(|turn| leads(0, *turn) || leads(1, *turn)).unwrap();
    let mut late = vec![];
    for (half, (to, tokens)) in vec![(bob, 5), (carol, 7)].into_iter().enumerate() {
        let half = &mut machines[3 * half..3 * half + 3];
        let payment = Transaction::new(&mint.keypair(), to, tokens, seed);
        let message = half[0].submit(Event::Transaction(payment)).unwrap();
        deliver(half, vec![message], 0);
        for now in 0..end {
            late.extend(play(half, now));
        }
    }
    assert!(machines[0].history().last() != machines[3].history().last());

    // Now they hear everything from each other, but the thief goes on. It tells both halves that
    // it is on their side, so that each has four of the seven votes.
    lie(&mut machines[..3], end);
    lie(&mut machines[3..], end);
    deliver(&mut machines, late, end);
    for now in end..end + 30 {
        lie(&mut machines[..3], now);
        lie(&mut machines[3..], now);
        play(&mut machines, now);
    }
    for machine in &machines {
        assert!(machine.history() == machines[0].history(), "two halves went on without each other");
        assert_eq!(machine.decided().unwrap().id, machine.history().last().unwrap().id);
        assert_eq!((machine.balance(&bob), machine.balance(&carol)), (5, 7));
        let caught = machine.caught();
        assert_eq!(caught.len(), if is_caught { 1 } else { 0 });
        for stories in caught {
            assert_eq!(stories.liar(), thief.pubkey());
            assert!(stories.verify() && matches!(stories, TwoStories::Votes(_)));
        }
    }
}

#[test]
fn payments_that_cannot_be_paid_do_not_take_up_the_line() {
    // Other tests measure time while this one runs. With workers of its own, they don't have to
    // stand in line behind thousands of signatures.
    let workers = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
    workers.install(flood_a_line_with_what_cannot_be_paid);
}

fn flood_a_line_with_what_cannot_be_paid() {
    let mint = Mint::new(1_000_000);
    let (seed, bank) = (mint.seed(), mint.keypair());
    let (bob, carol, dave) = (KeyPair::new().pubkey(), KeyPair::new(), KeyPair::new().pubkey());
    let (spender, rich) = (KeyPair::new(), KeyPair::new());
    let pay = |from: &KeyPair, to, tokens| {
        Event::Transaction(Transaction::new(from, to, tokens, seed))
    };
    let key = Mint::new(10);
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let opening = mint.create_entries();
    let mut machine = Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap();
    // Nobody has to own these, and making a real key takes longer.
    let someone = |n: i64| hash(&serialize(&n).unwrap());
    // Signing thousands of payments takes long too, so every core does some.
    fn sign_many<F: Fn(i64) -> Event + Sync>(count: i64, sign: F) -> Vec<Event> {
        std::thread::scope(|scope| {
            let sign = &sign;
            let threads: Vec<_> = (0..4)
                .map(|part| scope.spawn(move || {
                    (part * count / 4..(part + 1) * count / 4).map(sign).collect::<Vec<_>>()
                }))
                .collect();
            threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
        })
    }
    let flood = |machine: &mut Machine, junk: &[Event], now| {
        for group in junk.chunks(500) {
            assert!(machine.receive(Message::Events(group.to_vec()), now).is_empty());
        }
    };

    // Some hidden coins, one person with 5 and one with 20,000.
    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let (mut coins, mut ring) = (vec![], vec![]);
    for (i, keys) in owners.iter().enumerate() {
        let (coin, note) = CoinNote::new(&keys.address(), 30).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i as u8]));
        ring.push((note.to, deposit.coin));
        coins.push(note.open(keys, &deposit.coin).unwrap().0);
        machine.submit(Event::HiddenDeposit(deposit)).unwrap();
    }
    machine.submit(pay(&bank, spender.pubkey(), 5)).unwrap();
    machine.submit(pay(&bank, rich.pubkey(), 20_000)).unwrap();
    machine.take_turn(0);
    assert_eq!(machine.balance(&rich.pubkey()), 20_000);

    // Carol has nothing yet, but her money is in the same line. And somebody pays in private.
    let private = |coin: usize| {
        let spent = [(coins[coin].clone(), ring.clone())];
        let to = [(owners[1].address(), 20), (owners[2].address(), 10)];
        let payment = RingPayment::new(&spent, &to, &seed).unwrap();
        Event::RingPayment { payment, last_id: seed }
    };
    let early = vec![pay(&bank, carol.pubkey(), 9), pay(&carol, dave, 9), private(0)];
    assert_eq!(machine.submit_all(early.clone()).len(), 3);

    // The one with 5 promises them to six thousand people. All of that is signed, and any one of
    // the promises alone would be fine. And then comes a crowd where nobody has anything, and
    // everyone sends a single payment. Together that is more than there is room for.
    let promises = sign_many(6_300, |n| pay(&spender, someone(n), 5));
    let crowd = sign_many(4_200, |_| pay(&KeyPair::new(), dave, 1));
    flood(&mut machine, &promises, 1);
    flood(&mut machine, &crowd, 1);
    let late = vec![pay(&bank, bob, 100), private(3)];
    assert_eq!(machine.submit_all(late.clone()).len(), 2, "a real payment was turned away");
    machine.take_turn(1);
    let written = &machine.history().last().unwrap().events;
    assert!(early.iter().chain(&late).all(|event| written.contains(event)));
    assert_eq!(written.iter().filter(|event| promises.contains(event)).count(), 1);
    assert_eq!((machine.balance(&bob), machine.balance(&dave)), (100, 9));
    assert_eq!(machine.balance(&spender.pubkey()), 0);

    // What was taken out of a packet again leaves nothing behind in it.
    let elsewhere = Event::Transaction(Transaction::new(&bank, bob, 1, hash(b"elsewhere")));
    let mut packed = Packed::new(&late[..1]);
    let size = packed.push(&elsewhere);
    packed.undo();
    assert_eq!(serialize(&packed).unwrap(), serialize(&Packed::new(&late[..1])).unwrap());
    assert_eq!(packed.push(&elsewhere), size);
    assert_eq!(packed.unpack().unwrap(), vec![late[0].clone(), elsewhere]);

    // This one can pay for all of it, so most of it stays in line. But not all the room is theirs.
    let many = sign_many(10_500, |n| pay(&rich, someone(n), 1));
    let taken = machine.submit_all(many.clone()).len();
    assert!(taken >= 9_000 && taken <= 10_000, "{} were taken", taken);
    // Up to the very last place, and then one more.
    flood(&mut machine, &promises[..10_000 - taken], 2);
    assert!(machine.submit(pay(&bank, bob, 400)).is_some(), "a real payment was turned away");
    let mut now = 2;
    while machine.balance(&bob) < 500 && now < 200 {
        machine.take_turn(now);
        now += 1;
    }
    assert_eq!(machine.balance(&bob), 500);
    let paid = 20_000 - machine.balance(&rich.pubkey());
    assert!(paid > 7_000 && paid <= 10_500, "{} were paid", paid);

    // Anyone can copy old payments out of the ledger and send them again. That doesn't take the
    // place of new ones from the same person, who still has money.
    let old: Vec<Event> = machine.history()[3..].iter()
        .flat_map(|entry| entry.events.clone())
        .filter(|event| match *event {
            Event::Transaction(ref tr) => tr.from == rich.pubkey(),
            _ => false,
        })
        .collect();
    flood(&mut machine, &old, now);
    flood(&mut machine, &promises[..9_990 - old.len()], now);
    flood(&mut machine, &crowd[..9], now);
    let more: Vec<Event> = (800..803).map(|tokens| pay(&rich, bob, tokens)).collect();
    assert_eq!(machine.submit_all(more).len(), 3, "a real payment was turned away");
    machine.take_turn(now);
    assert_eq!(machine.balance(&bob), 500 + 800 + 801 + 802);
}

#[test]
fn a_machine_that_stops_halfway_keeps_its_promises() {
    let folder = std::env::temp_dir().join(format!("loomi-promises-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());

    // The first machine is the one that stops. It leads a turn, and the one after that belongs to
    // the last machine, which is a thief. Try ledgers until it comes out that way.
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let (mint, own, theft) = (0..).filter_map(|_| {
        let mint = Mint::new(1_000);
        let schedule = LeaderSchedule::new(&stakes, mint.seed()).unwrap();
        let own = (2..).find(|turn| schedule.leader(*turn) == keys[0].pubkey()).unwrap();
        Some((mint, own, own + 1))
            .filter(|_| (0..=own).all(|turn| schedule.leader(turn) != keys[4].pubkey()))
            .filter(|_| schedule.leader(own + 1) == keys[4].pubkey())
    }).next().unwrap();
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let new_machine =
        |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
    let pay = |to, tokens| {
        Event::Transaction(Transaction::new(&mint.keypair(), to, tokens, seed))
    };
    let is_piece = |message: &Message| matches!(message, Message::Piece(_));

    // Play the same day twice: once without a file, and once with one.
    let play_day = |path: Option<&std::path::Path>| {
        let start = || {
            let mut machine = new_machine(0);
            if let Some(path) = path {
                machine.keep_promises(path).unwrap();
            }
            machine
        };
        let mut machines: Vec<Machine> = (1..4).map(&new_machine).collect();
        machines.push(start());
        for now in 0..own {
            play(&mut machines, now);
        }

        // It writes its turn, but stops when only two pieces of it are out. When it starts again
        // in the same turn it knows nothing, and somebody hands it another payment.
        let mut stopped = machines.pop().unwrap();
        stopped.submit(pay(bob, 5)).unwrap();
        let mut said = stopped.take_turn(own);
        assert!(said.iter().any(|message| matches!(message, Message::Vote(_))));
        // It may also pass on a piece of somebody else's turn. This is about its own.
        said.retain(|message| match *message {
            Message::Piece(ref piece) => piece.number == own,
            _ => false,
        });
        assert!(!said.is_empty());
        deliver(&mut machines, said[1..2].to_vec(), own);
        drop(stopped);
        let mut back = start();
        assert_eq!(back.history(), &opening[..]);
        back.submit(pay(carol, 7)).unwrap();
        let again = back.take_turn(own);
        let wrote = again.iter().any(&is_piece);
        machines.push(back);
        deliver(&mut machines, again, own);
        (machines, wrote)
    };

    // Without a file it writes the turn again, with something else in it. That is just what a
    // thief would do, and nobody can tell that it wasn't on purpose.
    let (machines, wrote) = play_day(None);
    assert!(wrote);
    let blamed = |machine: &Machine| {
        machine.caught().iter().any(|stories| stories.liar() == keys[0].pubkey())
    };
    assert!(machines[..3].iter().all(&blamed));

    // With one it keeps quiet, asks for what it missed, and then goes on like the others.
    let path = folder.join("promises");
    let (mut machines, wrote) = play_day(Some(&path));
    assert!(!wrote);
    for now in own + 1..own + 30 {
        play(&mut machines, now);
    }
    for machine in &machines {
        assert!(machine.history() == machines[0].history());
        assert_eq!(machine.decided().unwrap().id, machines[0].decided().unwrap().id);
        assert!(machine.caught().is_empty());
        assert_eq!(machine.balance(&carol), 7);
    }
    let votes = |messages: &[Message]| -> Vec<SignedVote> {
        messages.iter().filter_map(|message| match *message {
            Message::Vote(ref vote) if vote.voter == keys[0].pubkey() => Some(vote.clone()),
            _ => None,
        }).collect()
    };
    let last = PromiseFile::new(&path).read().unwrap().unwrap().last_vote.unwrap();
    assert!(last.slot > own + 20, "its last vote was at {}, and it came back at {}", last.slot, own);
    assert!(last.verify());

    // Its votes are safe too. The thief writes one turn twice. The machine votes for the first
    // story, and stops before anyone hears of it. The second story is the one it hears next.
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let thief = keys[4].keypair();
    let story = |to| -> Vec<Message> {
        let turn = rules.write(&opening, &thief, theft, vec![pay(to, 900)]).unwrap();
        turn.cut(&thief).unwrap().into_iter().map(Message::Piece).collect()
    };
    let (one, other) = (story(bob), story(carol));
    let tell = |machine: &mut Machine, story: &[Message]| -> Vec<Message> {
        story.iter().flat_map(|piece| machine.receive(piece.clone(), theft)).collect()
    };
    let path = folder.join("votes");
    let mut machine = new_machine(0);
    machine.keep_promises(&path).unwrap();
    let first = votes(&tell(&mut machine, &one)).pop().unwrap();
    drop(machine);
    let mut forgot = new_machine(0);
    let second = votes(&tell(&mut forgot, &other)).pop().unwrap();
    assert!(TwoStories::from_votes(&first, &second).is_some());
    let mut machine = new_machine(0);
    machine.keep_promises(&path).unwrap();
    assert_eq!(votes(&tell(&mut machine, &other)), vec![]);
    // The vote that nobody heard is said again, and it asks for the turn that it was for.
    let said = machine.take_turn(theft + 2);
    assert_eq!(votes(&said), vec![first.clone()]);
    assert!(said.iter().any(|message| matches!(message, Message::Ask(_))));

    // It can also stop while it writes the file. What it was writing is of no use then, but it
    // also never left the machine, and the one from before is still whole.
    let good = fs::read(&path).unwrap();
    fs::write(folder.join("votes.new"), &good[..good.len() / 2]).unwrap();
    let mut machine = new_machine(0);
    machine.keep_promises(&path).unwrap();
    assert_eq!(votes(&machine.take_turn(theft + 2)), vec![first]);

    // A damaged file doesn't count as no promises. Nor does one of somebody else, or of another
    // ledger, and a machine that already voted can't take on other promises.
    let kind = |mut machine: Machine| machine.keep_promises(&path).unwrap_err().kind();
    for len in 0..good.len() {
        fs::write(&path, &good[..len]).unwrap();
        assert_eq!(kind(new_machine(0)), ErrorKind::InvalidData, "after {} bytes", len);
    }
    for place in 0..good.len() {
        let mut changed = good.clone();
        changed[place] ^= 1;
        fs::write(&path, &changed).unwrap();
        assert_eq!(kind(new_machine(0)), ErrorKind::InvalidData, "changed at {}", place);
    }
    fs::write(&path, &good).unwrap();
    assert_eq!(kind(new_machine(1)), ErrorKind::InvalidInput);
    let elsewhere = Mint::new(1_000);
    let (opening, seed) = (elsewhere.create_entries(), elsewhere.seed());
    let other = Machine::new(keys[0].keypair(), &opening, &seed, &stakes, 50).unwrap();
    assert_eq!(kind(other), ErrorKind::InvalidInput);
    assert_eq!(kind(forgot), ErrorKind::InvalidInput);

    // If the promise can't be written down, it isn't made.
    let gone = folder.join("gone");
    fs::create_dir_all(&gone).unwrap();
    let mut machine = new_machine(0);
    machine.keep_promises(&gone.join("promises")).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    assert_eq!(votes(&tell(&mut machine, &one)), vec![]);
    let mut machine = new_machine(0);
    fs::create_dir_all(&gone).unwrap();
    machine.keep_promises(&gone.join("promises")).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    assert!(!machine.take_turn(own).iter().any(&is_piece));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_payment_with_proof_cannot_be_undone() {
    // Mallory has 900 and promises it to Bob and to Carol. Four machines see the turn where Bob
    // gets it, and the thief votes for it too. Only the first one hears that this was enough.
    let (proof, bob, carol) = turn_against_bob(false);
    assert!(proof.is_none() || bob == 900, "bob had proof, and then the money went to carol");
    assert_eq!((bob, carol), (0, 900));
    // When the others heard it as well, they stay with it, whatever the thief says next.
    let (proof, bob, carol) = turn_against_bob(true);
    assert_eq!((bob, carol), (900, 0));

    // The votes alone don't count as proof, and neither do pledges of too few.
    let (proof, stakes, votes) = proof.unwrap();
    assert!(proof.verify(&stakes).is_some());
    assert!(agreed(&votes, &stakes).is_some());
    assert!(Proof { votes, ..proof.clone() }.verify(&stakes).is_none());
    let mut few = proof.clone();
    few.votes.truncate(4);
    assert!(few.verify(&stakes).is_none());
}

/// Returns the proof that the first machine had for Bob, with the stakes and the votes that it
/// heard, and what Bob and Carol have in the end.
fn turn_against_bob(
    all_hear: bool,
) -> (Option<(Proof, HashMap<PublicKey, i64>, Vec<SignedVote>)>, i64, i64) {
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..7).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let thief = keys[6].keypair();
    let mut machines: Vec<Machine> = keys[..6].iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();
    let pay = |to| Event::Transaction(Transaction::new(&mint.keypair(), to, 900, seed));
    let sign_too = |vote: &SignedVote, label: &str| {
        let mut vote = vote.clone();
        vote.voter = thief.pubkey();
        let choice = (vote.slot, vote.id, [vote.root, vote.balances, vote.holdings]);
        let sig = thief.sign(&serialize(&(label, choice)).unwrap());
        vote.sig = Signature::clone_from_slice(sig.as_ref());
        vote
    };
    let tell = |machine: &mut Machine, messages: &[Message], now| -> Vec<Message> {
        messages.iter().flat_map(|message| machine.receive(message.clone(), now)).collect()
    };
    let is_piece = |message: &Message| matches!(message, Message::Piece(_));
    let votes_in = |messages: &[Message]| -> Vec<SignedVote> {
        messages.iter().filter_map(|message| match *message {
            Message::Vote(ref vote) => Some(vote.clone()),
            _ => None,
        }).collect()
    };

    // One of the first four writes down that Bob gets the money.
    let whose = |turn| keys.iter().position(|key| key.pubkey() == machines[0].leader(turn)).unwrap();
    let one = (0..).find(|turn| whose(*turn) < 4).unwrap();
    // After this the first votes no longer hold, and one of the others has a turn.
    let other = (one + 4..).find(|turn| [4, 5].contains(&whose(*turn))).unwrap();
    let (first, second) = (whose(one), whose(other));
    machines[first].submit(pay(bob)).unwrap();
    let mut said = machines[first].take_turn(one);
    let pieces: Vec<Message> = said.iter().cloned().filter(&is_piece).collect();
    for i in (0..4).filter(|i| *i != first) {
        said.extend(tell(&mut machines[i], &pieces, one));
    }
    let mut votes = votes_in(&said);
    assert_eq!(votes.len(), 4);
    votes.push(sign_too(&votes[0], "loomi vote"));
    let mut messages: Vec<Message> = votes.iter().cloned().map(Message::Vote).collect();
    messages.push(Message::Pledge(sign_too(&votes[0], "loomi pledge")));
    let hear = if all_hear { 4 } else { 1 };
    let pledges: Vec<Message> = machines[..hear].iter_mut()
        .flat_map(|machine| tell(machine, &messages, one))
        .collect();
    tell(&mut machines[0], &pledges, one);
    let proof = machines[0].find(&pay(bob).seal());

    // The other two never heard of that turn, and one of them writes that Carol gets the money.
    // The thief is on their side now.
    machines[second].submit(pay(carol)).unwrap();
    let mut said = machines[second].take_turn(other);
    let pieces: Vec<Message> = said.iter().cloned().filter(&is_piece).collect();
    said.extend(tell(&mut machines[9 - second], &pieces, other));
    let mut votes_after = votes_in(&said);
    assert_eq!(votes_after.len(), 2);
    votes_after.push(sign_too(&votes_after[0], "loomi vote"));
    said = votes_after.into_iter().map(Message::Vote).chain(pieces).collect();
    let answers: Vec<Message> = machines[1..4].iter_mut()
        .flat_map(|machine| tell(machine, &said, other))
        .collect();
    said.extend(answers);
    for machine in &mut machines[1..] {
        tell(machine, &said, other);
    }

    // From then on everyone hears everything.
    for now in other + 1..other + 14 {
        play(&mut machines, now);
    }
    for machine in &machines {
        assert!(machine.history() == machines[0].history());
        assert_eq!(machine.certain().unwrap().id, machine.history().last().unwrap().id);
    }
    let has = |who| machines[0].balance(&who);
    (proof.map(|proof| (proof, stakes, votes)), has(bob), has(carol))
}

/// Dice that fall the same way every time for the same number.
struct Dice(Hash);

impl Dice {
    /// A number from 0 up to `sides`, without `sides` itself.
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = hash(&self.0);
        self.0[..4].iter().fold(0, |n, byte| n << 8 | u64::from(*byte)) % sides
    }
}

/// A message on its way.
struct Letter {
    /// When it gets there.
    at: u64,
    from: usize,
    to: usize,
    message: Message,
}

/// The way between machines. Letters get lost, take long, overtake each other or come twice.
struct Post {
    dice: Dice,
    is_stormy: bool,
    /// How many of a hundred letters get lost in a storm.
    lost: u64,
    /// How many of a hundred take a few turns instead of less than one.
    slow: u64,
    /// Machines on side 0 and on side 1 can't hear each other. The thief is on side 2, and it
    /// hears everyone.
    sides: Vec<u64>,
    tick: u64,
    letters: Vec<Letter>,
}

impl Post {
    fn send(&mut self, from: usize, to: usize, message: &Message) {
        let (mut copies, mut slowest) = (1, 1);
        if self.is_stormy {
            let is_cut_off = self.sides[from] + self.sides[to] == 1;
            copies = if is_cut_off || self.dice.roll(100) < self.lost { 0 } else { 1 };
            copies += copies * (self.dice.roll(10) == 0) as u64;
            slowest = if self.dice.roll(100) < self.slow { 4 * TICKS } else { 3 };
        }
        for _ in 0..copies {
            let at = self.tick + 1 + self.dice.roll(slowest);
            self.letters.push(Letter { at, from, to, message: message.clone() });
        }
    }

    /// The letters that get there now, in any order.
    fn arrive(&mut self) -> Vec<Letter> {
        let tick = self.tick;
        let (mut here, still) = self.letters.drain(..).partition::<Vec<_>, _>(|l| l.at <= tick);
        self.letters = still;
        for i in (1..here.len()).rev() {
            let other = self.dice.roll(i as u64 + 1) as usize;
            here.swap(i, other);
        }
        here
    }
}

/// How many times letters arrive in each turn.
const TICKS: u64 = 4;

#[test]
fn no_money_goes_missing_on_a_very_bad_day() {
    // Every day has a number that decides how the dice fall. Set this to try more of them.
    let days = std::env::var("LOOMI_DAYS").ok().and_then(|days| days.parse().ok()).unwrap_or(1);
    let problems: Vec<String> = (0..days).filter_map(|day| have_a_bad_day(day).err()).collect();
    assert!(problems.is_empty(), "{} bad days:\n{}", problems.len(), problems.join("\n"));
}

/// Six honest machines and a thief. The last honest one stops for a while in the middle.
fn have_a_bad_day(day: u64) -> Result<(), String> {
    const HONEST: usize = 6;
    const STORM: std::ops::Range<u64> = 6..46;
    const END: u64 = 80;
    let path = std::env::temp_dir().join(format!("loomi-day-{}-{}", std::process::id(), day));
    let _ = fs::remove_file(&path);
    let mint = Mint::new(1_000_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..HONEST + 1).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 5);
    let thief = keys[HONEST].keypair();
    let start = |i: usize| {
        let mut machine = Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 5).unwrap();
        if i == HONEST - 1 {
            machine.keep_promises(&path).unwrap();
        }
        Some(machine)
    };
    let mut machines: Vec<Option<Machine>> = (0..HONEST).map(&start).collect();
    let mut dice = Dice(hash(&serialize(&("a bad day", day)).unwrap()));
    let mut post = Post {
        lost: dice.roll(60),
        slow: dice.roll(50),
        sides: vec![2; HONEST + 1],
        dice,
        is_stormy: false,
        tick: 0,
        letters: vec![],
    };

    // Four people with 1,000 each, and Mallory with 900, who will promise all of it to two people.
    let people: Vec<KeyPair> = (0..4).map(|_| KeyPair::new()).collect();
    let mallory = KeyPair::new();
    let (bob, carol) = (KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let pay = |from: &KeyPair, to, tokens| {
        Event::Transaction(Transaction::new(from, to, tokens, seed))
    };
    let mut handed_in: Vec<(usize, Event)> = people.iter()
        .map(|person| (0, pay(&mint.keypair(), person.pubkey(), 1_000)))
        .collect();
    handed_in.push((0, pay(&mint.keypair(), mallory.pubkey(), 900)));
    let mut expected: Vec<i64> = vec![1_000; 4];
    let first: Vec<Event> = handed_in.iter().map(|(_, event)| event.clone()).collect();
    for message in machines[0].as_mut().unwrap().submit_all(first) {
        (1..HONEST).for_each(|to| post.send(0, to, &message));
    }

    // Everything that any honest machine ever called decided.
    let mut decisions: Vec<(usize, u64, SignedVote)> = vec![];
    // The votes that the thief has already agreed with.
    let mut copied: HashSet<Vec<u8>> = HashSet::new();
    let stops = STORM.start + 8 + post.dice.roll(8);
    let returns = stops + 3 + post.dice.roll(10);

    for tick in 0..END * TICKS {
        post.tick = tick;
        let now = tick / TICKS;
        post.is_stormy = STORM.contains(&now);
        let is_new_turn = tick % TICKS == 0;
        if is_new_turn && now % 4 == 0 {
            let is_split = post.dice.roll(3) == 0;
            for side in post.sides.iter_mut().take(HONEST) {
                *side = if is_split { post.dice.roll(2) } else { 0 };
            }
        }
        if is_new_turn && now == stops {
            machines[HONEST - 1] = None;
        }
        let mut said: Vec<(usize, Option<usize>, Message)> = vec![];
        if is_new_turn && now == returns {
            machines[HONEST - 1] = start(HONEST - 1);
            // It forgot what it was handed, so the people who did that try again.
            let again = handed_in.iter().filter(|(to, _)| *to == HONEST - 1);
            let again = again.map(|(_, event)| event.clone()).collect();
            let messages = machines[HONEST - 1].as_mut().unwrap().submit_all(again);
            said.extend(messages.into_iter().map(|message| (HONEST - 1, None, message)));
        }

        // Someone pays someone else.
        if is_new_turn && post.is_stormy {
            let (from, to) = (post.dice.roll(4) as usize, post.dice.roll(4) as usize);
            // The amounts are all different. The same payment twice would only count once.
            let tokens = now as i64;
            let event = pay(&people[from], people[to].pubkey(), tokens);
            expected[from] -= tokens;
            expected[to] += tokens;
            let mut at = post.dice.roll(HONEST as u64) as usize;
            if machines[at].is_none() {
                at = 0;
            }
            handed_in.push((at, event.clone()));
            let message = machines[at].as_mut().unwrap().submit(event).unwrap();
            said.push((at, None, message));
        }

        if is_new_turn {
            for (i, machine) in machines.iter_mut().enumerate() {
                let machine = machine.iter_mut();
                let messages = machine.flat_map(|machine| machine.take_turn(now));
                said.extend(messages.map(|message| (i, None, message)));
            }
            // The thief writes its turn twice, and each version fits what somebody believes.
            if now >= STORM.start && rules.schedule.leader(now) == thief.pubkey() {
                for to in vec![bob, carol] {
                    let whose = post.dice.roll(HONEST as u64 - 1) as usize;
                    let history = machines[whose].as_ref().unwrap().history();
                    let turn = rules.write(history, &thief, now, vec![pay(&mallory, to, 900)]);
                    for piece in turn.iter().flat_map(|turn| turn.cut(&thief).unwrap()) {
                        said.push((HONEST, None, Message::Piece(piece)));
                    }
                }
            }
        }
        for letter in post.arrive() {
            if letter.to == HONEST {
                // The thief agrees with everyone, but it only tells some of them.
                if let Message::Vote(ref vote) = letter.message {
                    let mut vote = vote.clone();
                    vote.voter = thief.pubkey();
                    let choice = (vote.slot, vote.id, [vote.root, vote.balances, vote.holdings]);
                    let choice = serialize(&("loomi vote", choice)).unwrap();
                    if now < STORM.start || !copied.insert(choice.clone()) {
                        continue;
                    }
                    let sig = thief.sign(&choice);
                    vote.sig = Signature::clone_from_slice(sig.as_ref());
                    assert!(vote.verify());
                    for to in (0..HONEST).filter(|to| *to == letter.from || to % 2 == 0) {
                        said.push((HONEST, Some(to), Message::Vote(vote.clone())));
                    }
                }
                continue;
            }
            if let Some(ref mut machine) = machines[letter.to] {
                let is_question = matches!(letter.message, Message::Ask(_) | Message::Answered(_));
                let to = if is_question { Some(letter.from) } else { None };
                let from = letter.to;
                let answers = machine.receive(letter.message, now);
                said.extend(answers.into_iter().map(|answer| (from, to, answer)));
            }
        }
        for (from, to, message) in said {
            for to in (0..HONEST + 1).filter(|other| to.map_or(true, |to| to == *other)) {
                if to != from {
                    post.send(from, to, &message);
                }
            }
        }

        for (i, machine) in machines.iter().enumerate() {
            if let Some(vote) = machine.as_ref().and_then(|machine| machine.certain()) {
                if !decisions.iter().any(|(other, _, old)| *other == i && old.id == vote.id) {
                    decisions.push((i, now, vote.clone()));
                }
            }
        }
    }
    let _ = fs::remove_file(&path);

    let machines: Vec<Machine> = machines.into_iter().flat_map(|machine| machine).collect();
    let mut problems = vec![];
    // Nobody may have been told that something is settled when it isn't in the end.
    for (i, when, vote) in &decisions {
        if !machines[0].history().iter().any(|entry| entry.id == vote.id) {
            problems.push(format!("turn {} was decided at {} by {}, and undone", vote.slot - 1, when, i));
        }
    }
    let written: Vec<&Event> = machines[0].history().iter().flat_map(|entry| &entry.events).collect();
    for (at, event) in &handed_in {
        let times = written.iter().filter(|other| **other == event).count();
        if times != 1 {
            problems.push(format!("a payment handed to {} was written {} times", at, times));
        }
    }
    for (i, machine) in machines.iter().enumerate() {
        if machine.history() != machines[0].history() {
            problems.push(format!("machine {} has another history", i));
        }
        let slot = machine.certain().map_or(0, |vote| vote.slot);
        if slot + 5 < END {
            problems.push(format!("machine {} decided nothing after {}", i, slot));
        }
        let of = |who: PublicKey| machine.balance(&who);
        let paid = (of(bob), of(carol), of(mallory.pubkey()));
        if ![(900, 0, 0), (0, 900, 0), (0, 0, 900)].contains(&paid) {
            problems.push(format!("machine {} says that bob, carol and mallory have {:?}", i, paid));
        }
        let amounts: Vec<i64> = people.iter().map(|person| of(person.pubkey())).collect();
        if amounts != expected {
            problems.push(format!("machine {} has {:?} and not {:?}", i, amounts, expected));
        }
        let all = amounts.iter().sum::<i64>() + 900 + of(mint.pubkey());
        if all != 1_000_000 {
            problems.push(format!("machine {} has {} in all", i, all));
        }
        if machine.caught().iter().any(|stories| stories.liar() != thief.pubkey()) {
            problems.push(format!("machine {} blames an honest one", i));
        }
    }
    println!("day {}: {} of 100 lost, {} slow, {} decisions", day, post.lost, post.slow, decisions.len());
    if problems.is_empty() { Ok(()) } else { Err(format!("day {}: {}", day, problems.join("; "))) }
}

#[test]
fn two_machines_agree_on_a_secret_and_know_who_they_are() {
    let bytes = |text: &str| -> Vec<u8> {
        (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
    };
    let key = |text: &str| {
        let mut key = [0; 32];
        key.copy_from_slice(&bytes(text));
        key
    };
    // The seal, against the answers in RFC 8439. The short ones are where adding up goes wrong easily.
    let sum_key = "85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b";
    let sum = sealed::poly1305(&key(sum_key), b"Cryptographic Forum Research Group");
    assert_eq!(sum[..], bytes("a8061dc1305136c6c22b8baf0c0127a9")[..]);
    let zeros = "00".repeat(15);
    for (first, last, message, expected) in vec![
        ("02", "00".repeat(16), "ff".repeat(16), "03"),
        ("02", "ff".repeat(16), "02".to_string() + &zeros, "03"),
        ("01", "00".repeat(16), "ff".repeat(16) + "fb" + &"fe".repeat(15) + &"01".repeat(16), "00"),
    ] {
        let sum = sealed::poly1305(&key(&(first.to_string() + &zeros + &last)), &bytes(&message));
        assert_eq!(sum[..], bytes(&(expected.to_string() + &zeros))[..]);
    }
    let seal_key = key("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let mut nonce = [0; 12];
    nonce.copy_from_slice(&bytes("070000004041424344454647"));
    let (beside, text) = (bytes("50515253c0c1c2c3c4c5c6c7"), "Ladies and Gentlemen of the class of \
        '99: If I could offer you only one tip for the future, sunscreen would be it.");
    let closed = sealed::seal(&seal_key, &nonce, &beside, text.as_bytes());
    assert_eq!(closed, bytes("d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d63dbea45e\
        8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58fab32\
        4e4fad675945585808b4831d7bc3ff4def08e4b7a9de576d26586cec64b61161ae10b594f09e26a7e902ecbd0600691"
        .replace(' ', "").as_str()));
    assert_eq!(sealed::open(&seal_key, &nonce, &beside, &closed).unwrap(), text.as_bytes());
    for i in 0..closed.len() {
        let mut other = closed.clone();
        other[i] ^= 1;
        assert_eq!(sealed::open(&seal_key, &nonce, &beside, &other), None);
    }

    // The handshake, against a program in another language that uses another library.
    let john = b"John Galt";
    let mut caller = Handshake::new(true, john,
        key("e61ef9919cde45dd5f82166404bd08e38bceb5dfdfded0a34c8df7ed542214d1"),
        key("893e28b9dc6ca8d611ab664754b8ceb7bac5117349a4439a6b0569da977c464a"));
    let mut other = Handshake::new(false, john,
        key("4a3acbfdb163dec651dfa3194dece676d437029c62a408b4c5ea9114246e4893"),
        key("bbdb4cdbd309f1a1f2e1456967fe288cadd6f712d65dc7b7793d5e63da6b375b"));
    let first = caller.write(b"Ludwig von Mises").unwrap();
    assert_eq!(first, bytes("ca35def5ae56cec33dc2036731ab14896bc4c75dbb07a61f879f8e3afa4c7944\
        4c756477696720766f6e204d69736573"));
    assert_eq!(other.read(&first).unwrap(), b"Ludwig von Mises");
    let second = other.write(b"Murray Rothbard").unwrap();
    assert_eq!(second, bytes("95ebc60d2b1fa672c1f46a8aa265ef51bfe38e7ccb39ec5be34069f14480884381cbad1f\
        276e038c48378ffce2b65285e08d6b68aaa3629a5a8639392490e5b9bd5269c2f1e4f488ed8831161f19b7815528f\
        8982ffe09be9b5c412f8a0db50f8814c7194e83f23dbd8d162c9326ad"));
    assert_eq!(caller.read(&second).unwrap(), b"Murray Rothbard");
    let third = caller.write(b"F. A. Hayek").unwrap();
    assert_eq!(third, bytes("c7195ffacac1307ff99046f219750fc47693e23c3cb08b89c2af808b444850a80ae475b9df0\
        f169ae80a89be0865b57f58c9fea0d4ec82a286427402f113e4b6ae769a1d95941d49b25030"));
    assert_eq!(other.read(&third).unwrap(), b"F. A. Hayek");
    let (to_other, to_caller) = caller.keys().unwrap();
    assert_eq!(other.keys().unwrap(), (to_other, to_caller));
    assert_eq!(sealed::seal(&to_caller, &[0; 12], &[], b"Carl Menger"),
        bytes("96763ed773f8e47bb3712f0e29b3060ffc956ffc146cee53d5e1df"));
    assert_eq!(sealed::seal(&to_other, &[0; 12], &[], b"Jean-Baptiste Say"),
        bytes("3e40f15f6f3a46ae446b253bf8b1d9ffb6ed9b174d272328ff91a7e2e5c79c07f5"));

    // Now two machines. Three messages, and each knows for sure who the other one is.
    let network = hash(b"a network");
    let (ann, ben) = (KeyPair::new(), KeyPair::new());
    let (ann_me, ben_me) = (Me::new(&ann, &network), Me::new(&ben, &network));
    let (call, first) = noise::Call::new(&ann_me);
    let (waiting, second) = ben_me.answer(&first).unwrap();
    // Nobody can use ben to send a lot to an address that they made up.
    assert!(second.len() <= first.len());
    let (mut anns, who, third) = call.finish(&second).unwrap();
    assert_eq!(who, Some(ben.pubkey()));
    let (mut bens, who) = waiting.finish(&third).unwrap();
    assert_eq!(who, Some(ann.pubkey()));

    // Whoever listens finds neither of the two keys in there, nor what they say.
    let said = b"bob gets 25 from alice";
    let letter = anns.lock(said);
    let wire = [&first[..], &second, &third, &letter].concat();
    let has = |what: &[u8]| wire.windows(what.len()).any(|part| part == what);
    assert!(!has(&ann.pubkey()) && !has(&ben.pubkey()) && !has(said) && !has(b"alice"));
    assert_eq!(bens.unlock(&letter).unwrap(), said);
    // The same letter doesn't count twice, and the same words look different the next time.
    assert_eq!(bens.unlock(&letter), None);
    assert!(anns.lock(said)[8..] != letter[8..]);
    // A changed one, one that is cut off, or one that he sent himself is nothing.
    let mut changed = anns.lock(b"yes");
    changed[8] ^= 1;
    assert_eq!(bens.unlock(&changed), None);
    assert_eq!(bens.unlock(&letter[..10]), None);
    let own = bens.lock(b"no");
    assert_eq!(bens.unlock(&own), None);
    assert_eq!(anns.unlock(&own).unwrap(), b"no");

    // Letters may get lost or come in any order. One that is very late is left out.
    let mut letters: Vec<_> = (0..3_000u32).map(|i| anns.lock(&serialize(&i).unwrap())).collect();
    let late = letters.remove(0);
    letters.chunks_mut(100).for_each(|some| some.reverse());
    for (i, letter) in letters.iter().enumerate().filter(|(i, _)| i % 7 != 0) {
        assert!(bens.unlock(letter).is_some(), "{}", i);
        assert_eq!(bens.unlock(letter), None);
    }
    assert_eq!(bens.unlock(&late), None);
    assert!(bens.unlock(&letters[2_100]).is_some());

    // A wallet doesn't say who it is. From the outside that looks the same.
    let (call, first) = noise::Call::new(&Me::nobody(&network));
    let (waiting, second) = ben_me.answer(&first).unwrap();
    let (_, who, from_nobody) = call.finish(&second).unwrap();
    assert_eq!(who, Some(ben.pubkey()));
    assert_eq!(waiting.finish(&from_nobody).unwrap().1, None);
    assert_eq!(from_nobody.len(), third.len());

    // Somebody in the middle can talk to both, but only as somebody else. And a machine of another
    // network gets no answer that it could use.
    let eve = KeyPair::new();
    let (call, first) = noise::Call::new(&ann_me);
    let (_, second) = Me::new(&eve, &network).answer(&first).unwrap();
    assert_eq!(call.finish(&second).unwrap().1, Some(eve.pubkey()));
    let abroad = Me::new(&ben, &hash(b"another network"));
    assert!(call.finish(&abroad.answer(&first).unwrap().1).is_none());
    // Changing any byte on the way ends it, and the real answer still works after that.
    let (waiting, second) = ben_me.answer(&first).unwrap();
    for i in 0..second.len() {
        let mut other = second.clone();
        other[i] ^= 1;
        assert!(call.finish(&other).is_none(), "{}", i);
    }
    let third = call.finish(&second).unwrap().2;
    for i in 0..third.len() {
        let mut other = third.clone();
        other[i] ^= 1;
        assert!(waiting.finish(&other).is_none(), "{}", i);
    }
    assert!(waiting.finish(&third[1..]).is_none() && waiting.finish(&third).is_some());
    // An answer to an old call doesn't fit a new one.
    assert!(noise::Call::new(&ann_me).0.finish(&second).is_none());
}

/// Everything that goes over these lines, until nobody has anything to say. The first of the two is at
/// `addrs[0]`. `is_lost` says which packets don't arrive. Returns the letters that each of them got.
fn carry_all(
    ends: [&mut Lines; 2],
    addrs: [SocketAddr; 2],
    packets: Vec<(usize, Packets)>,
    now: Instant,
    mut is_lost: impl FnMut(&[u8]) -> bool,
) -> [Vec<(Vec<u8>, Sender)>; 2] {
    let (mut letters, [one, other]) = ([vec![], vec![]], ends);
    let mut ends = [one, other];
    let mut waiting: std::collections::VecDeque<_> = packets.into_iter()
        .flat_map(|(from, packets)| packets.into_iter().map(move |packet| (from, packet)))
        .collect();
    while let Some((from, (packet, to))) = waiting.pop_front() {
        assert_eq!(to, addrs[1 - from]);
        if is_lost(&packet) {
            continue;
        }
        let (answers, letter) = ends[1 - from].receive(&packet, addrs[from], now);
        waiting.extend(answers.into_iter().map(|packet| (1 - from, packet)));
        letters[1 - from].extend(letter);
    }
    letters
}

#[test]
fn a_line_survives_losses_and_only_the_right_one_hears_it() {
    let network = hash(b"a network");
    let at = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
    let addrs = [at(1), at(2)];
    let (ann, ben) = (KeyPair::new(), KeyPair::new());
    let new = |key: &KeyPair| Lines::new(Me::new(key, &network));
    let (mut anns, mut bens) = (new(&ann), new(&ben));
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let (to_ben, to_ann) = (Some(ben.pubkey()), Some(ann.pubkey()));

    // The first letter waits until there is a line. Everything that can get lost gets lost once.
    let mut kinds = HashSet::new();
    let mut got = [vec![], vec![]];
    for i in 0..60 {
        let now = after(i * 100);
        let mut packets = vec![(0, anns.look_after(now)), (1, bens.look_after(now))];
        if i == 0 {
            packets.push((0, anns.send(b"one", at(2), to_ben, now)));
        }
        if i == 40 {
            packets.push((0, anns.send(b"two", at(2), to_ben, now)));
        }
        let some = carry_all([&mut anns, &mut bens], addrs, packets, now, |packet| {
            kinds.insert(packet[0])
        });
        got.iter_mut().zip(some).for_each(|(got, some)| got.extend(some));
    }
    assert_eq!(kinds.len(), 5);
    // The one letter that was lost is lost. Saying things again is up to the machine.
    assert_eq!(got, [vec![], vec![(b"two".to_vec(), Sender::Machine(ann.pubkey()))]]);
    let deliver = |anns: &mut Lines, bens: &mut Lines, packets, now| {
        carry_all([anns, bens], addrs, packets, now, |_| false)
    };
    let now = after(6_000);
    let packets = vec![(1, bens.send(b"three", at(1), to_ann, now))];
    assert_eq!(deliver(&mut anns, &mut bens, packets, now)[0][0].0, b"three");

    // Nothing in a letter can be read. A vote looks like a small payment, because both are filled up.
    let letters: Vec<_> = [&[7; 20][..], &[7; 200]].iter().map(|letter| {
        let packets = anns.send(letter, at(2), to_ben, now);
        assert!(packets.len() == 1 && !packets[0].0.windows(8).any(|part| part == [7; 8]));
        packets[0].0.len()
    }).collect();
    assert_eq!(letters[0], letters[1]);
    // The biggest thing that a machine ever sends still fits into a packet.
    assert!(anns.send(&[7; 65_400], at(2), to_ben, now)[0].0.len() <= 65_507);

    // Ben starts again and has forgotten everything. Ann notices that he is silent, and calls again.
    bens = new(&ben);
    let mut heard = vec![];
    for i in 0..80 {
        let now = after(7_000 + i * 100);
        let packets = vec![(0, anns.look_after(now)), (0, anns.send(b"ben?", at(2), to_ben, now))];
        heard.push(!deliver(&mut anns, &mut bens, packets, now)[1].is_empty());
    }
    assert!(!heard[40] && heard[52..].iter().all(|heard| *heard), "{:?}", heard);

    // Without a word from anyone but ann, she still knows that he is there, and calls no more. After two
    // minutes they get a new secret, and no letter is lost by that.
    let mut calls = 0;
    for i in 0..400 {
        let now = after(20_000 + i * 500);
        let packets = vec![
            (0, anns.look_after(now)), (1, bens.look_after(now)),
            (0, anns.send(b"still here", at(2), to_ben, now)),
        ];
        let got = carry_all([&mut anns, &mut bens], addrs, packets, now, |packet| {
            calls += (packet[0] == 4) as usize;
            false
        });
        assert_eq!(got[1].len(), 1, "{}", i);
    }
    assert!(calls >= 1 && calls <= 3, "{}", calls);

    // Somebody else at ben's address, or in between, can answer. But ann wants to talk to ben, so they
    // don't hear a word of it, and not who called.
    let later = start + RENEW * 5;
    let mut eves = new(&KeyPair::new());
    let mut fresh = new(&ann);
    let mut kinds = HashSet::new();
    let packets = vec![(0, fresh.send(b"for ben", at(2), to_ben, later))];
    let got = carry_all([&mut fresh, &mut eves], addrs, packets, later, |packet| {
        kinds.insert(packet[0]);
        false
    });
    assert_eq!((got, kinds), ([vec![], vec![]], vec![1, 2, 3].into_iter().collect()));

    // Somebody who made up their address gets a short answer, at that address, and it costs nothing.
    let mut stranger = new(&KeyPair::new());
    let first = stranger.send(b"hello", at(2), None, later).remove(0).0;
    let (answers, _) = bens.receive(&first, at(99), later);
    assert!(answers.len() == 1 && answers[0].1 == at(99) && answers[0].0.len() * 4 < first.len());
    // One address can't make it answer as often as it likes.
    let mut answered = 0;
    for _ in 0..20 {
        let mut stranger = new(&KeyPair::new());
        let first = stranger.send(b"hello", at(2), None, later).remove(0).0;
        let token = bens.receive(&first, at(99), later).0.remove(0).0;
        let again = stranger.receive(&token, at(2), later).0.remove(0).0;
        answered += bens.receive(&again, at(99), later).0.len();
    }
    assert_eq!(answered, 4);
    // Strangers only get so many lines. Somebody with a stake still gets one.
    bens.set_members(vec![ann.pubkey()].into_iter().collect());
    let mut line_from = |key: &KeyPair, port: u16, now| {
        let mut lines = new(key);
        let packets = vec![(0, lines.send(b"hi", at(2), to_ben, now))];
        !carry_all([&mut lines, &mut bens], [at(port), at(2)], packets, now, |_| false)[1].is_empty()
    };
    let later = later + RENEW * 2;
    let count = (0..MAX_STRANGERS as u64 + 20).filter(|i| {
        line_from(&KeyPair::new(), 1_000 + *i as u16, later + Duration::from_millis(100 * i))
    }).count();
    assert_eq!(count, MAX_STRANGERS);
    assert!(line_from(&ann, 5_000, later + Duration::from_secs(40)));
}

/// Carries what machines say to each other, and writes down all of it. Each machine knows the others
/// only by a mailbox here.
fn tap(
    mailboxes: Vec<Vec<UdpSocket>>,
    machines: Vec<SocketAddr>,
    is_over: Arc<AtomicBool>,
) -> std::thread::JoinHandle<Vec<Vec<u8>>> {
    spawn(move || {
        let (mut heard, mut buffer) = (vec![], vec![0; 65_536]);
        while !is_over.load(Ordering::Relaxed) {
            let mut is_quiet = true;
            for (from, boxes) in mailboxes.iter().enumerate() {
                for (to, mailbox) in boxes.iter().enumerate() {
                    if let Ok((len, _)) = mailbox.recv_from(&mut buffer) {
                        is_quiet = false;
                        heard.push(buffer[..len].to_vec());
                        let _ = mailboxes[to][from].send_to(&buffer[..len], machines[to]);
                    }
                }
            }
            if is_quiet {
                sleep(Duration::from_millis(1));
            }
        }
        heard
    })
}

#[test]
fn a_locked_question_is_never_answered_in_the_open() {
    let network = hash(b"a network");
    let bind = || {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        socket
    };
    let (ann, ben) = (KeyPair::new(), KeyPair::new());
    let (anns, bens, new_place) = (bind(), bind(), bind());
    let (at_ann, at_ben) = (anns.local_addr().unwrap(), bens.local_addr().unwrap());
    let raw = bens.try_clone().unwrap();
    let (anns, bens) =
        (Wire::locked(anns, Me::new(&ann, &network)), Wire::locked(bens, Me::new(&ben, &network)));
    let mut buffer = vec![0; 65_536];
    let start = Instant::now();
    let mut asked = None;
    bens.send(b"what is new?", at_ann, None).unwrap();
    while asked.is_none() && start.elapsed() < Duration::from_secs(20) {
        asked = anns.receive(&mut buffer).ok();
        let _ = bens.receive(&mut buffer);
    }
    let asked = asked.unwrap();
    assert_eq!((&asked.0[..], asked.1, asked.2), (&b"what is new?"[..], at_ben, Sender::Machine(ben.pubkey())));

    // Before ann gets to the answer, she hears that ben has another address, and has a line to him there.
    // The old one is over.
    let moved = Wire::locked(new_place.try_clone().unwrap(), Me::new(&ben, &network));
    let place = new_place.local_addr().unwrap();
    let mut heard = None;
    anns.send(b"hello there", place, Some(ben.pubkey())).unwrap();
    while heard.is_none() && start.elapsed() < Duration::from_secs(20) {
        heard = moved.receive(&mut buffer).ok();
        let _ = anns.receive(&mut buffer);
    }
    assert_eq!(heard.unwrap().0, b"hello there".to_vec());
    anns.send(b"and more", place, Some(ben.pubkey())).unwrap();
    while raw.recv_from(&mut buffer).is_ok() {}
    // Whoever is at the old address now, or listens on the way, gets nothing.
    anns.answer(b"a secret", at_ben).unwrap();
    assert!(raw.recv_from(&mut buffer).is_err());

    // Somebody without a lock who asks from there still gets an answer, in the way that they asked.
    raw.send_to(b"what is new?", at_ann).unwrap();
    assert_eq!(anns.receive(&mut buffer).unwrap().2, Sender::Open);
    anns.answer(b"a page", at_ben).unwrap();
    let len = raw.recv_from(&mut buffer).unwrap().0;
    assert_eq!(&buffer[..len], b"a page");
}

#[test]
fn one_computer_cannot_take_every_line_of_a_machine() {
    let network = hash(b"a network");
    let mut machine = Lines::new(Me::new(&KeyPair::new(), &network));
    let at = |computer: u8, port: u16| SocketAddr::from(([10, 0, 0, computer], port));
    let start = Instant::now();
    let after = |millis: u64| start + Duration::from_millis(millis);
    // Each is a wallet, or somebody who wants an invitation. Neither of them gives a name.
    let mut call = |from: SocketAddr, is_asking: bool, now| {
        let mut wallet =
            if is_asking { Lines::asking() } else { Lines::new(Me::nobody(&network)) };
        let packets = vec![(0, wallet.send(b"hi", at(1, 1), None, now))];
        let ends = [&mut wallet, &mut machine];
        let sender = if is_asking { Sender::Asking } else { Sender::Nameless };
        let heard = carry_all(ends, [from, at(1, 1)], packets, now, |_| false)[1].clone();
        assert!(heard.is_empty() || heard == [(b"hi".to_vec(), sender)]);
        !heard.is_empty()
    };
    // The one at the first address takes all it can get, and there is still room for the second.
    let all = MAX_STRANGERS as u64;
    let taken = (0..all + 5).filter(|i| call(at(2, 1_000 + *i as u16), false, after(50 * i)));
    assert_eq!(taken.count(), MAX_STRANGERS);
    let now = 50 * (all + 5);
    assert!(call(at(3, 1), false, after(now)));
    assert!(call(at(4, 1), true, after(now + 50)));
    // Whoever has the most of them still can't get another one, until some were silent for long.
    assert!(!call(at(2, 1), false, after(now + 100)));
    assert!(call(at(2, 1), false, after(now + 40_000)));
}

/// Like `tap`, for one machine and somebody who thinks that the machine is at the tap.
fn tap_one(machine: SocketAddr) -> (SocketAddr, Arc<Mutex<Vec<Vec<u8>>>>, Arc<AtomicBool>) {
    let bind = || {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
        socket
    };
    let (front, back) = (bind(), bind());
    let address = front.local_addr().unwrap();
    let (heard, is_over) = (Arc::new(Mutex::new(vec![])), Arc::new(AtomicBool::new(false)));
    let (notes, own_is_over) = (heard.clone(), is_over.clone());
    spawn(move || {
        let (mut buffer, mut caller) = (vec![0; 65_536], None);
        while !own_is_over.load(Ordering::Relaxed) {
            if let Ok((len, from)) = front.recv_from(&mut buffer) {
                caller = Some(from);
                notes.lock().unwrap().push(buffer[..len].to_vec());
                let _ = back.send_to(&buffer[..len], machine);
            }
            if let (Ok((len, _)), Some(caller)) = (back.recv_from(&mut buffer), caller) {
                notes.lock().unwrap().push(buffer[..len].to_vec());
                let _ = front.send_to(&buffer[..len], caller);
            }
        }
    });
    (address, heard, is_over)
}

#[test]
fn whoever_listens_to_a_wallet_only_hears_noise() {
    // These can give the same key twice.
    let (owner, key) = (Mint::new(1), Mint::new(1));
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let address = socket.local_addr().unwrap();
    let card = Card { key: key.pubkey(), address };
    let invitation = Invitation::open(&owner.keypair(), 1_000, vec![card]).unwrap();
    let network = &invitation.network;
    let id = network.opening[1].id;
    let machine = network.machine(key.keypair()).unwrap();
    let node = Node::start_locked(machine, socket, &[], invitation.clock()).unwrap();
    node.show(invitation.to_bytes());
    let (tapped, heard, is_over) = tap_one(address);
    let card = |key: PublicKey| Card { key, address: tapped };
    let wait = Duration::from_secs(60);
    let take = || std::mem::take(&mut *heard.lock().unwrap());
    let has = |heard: &[Vec<u8>], what: &[u8]| {
        heard.iter().any(|packet| packet.windows(what.len()).any(|part| part == what))
    };
    let makes_sense = |packet: &Vec<u8>| deserialize::<Message>(packet).is_ok();
    let open_wallet =
        || Wallet::new(owner.keypair(), network.seed, network.stakes(), &[tapped]).unwrap();
    let bob = KeyPair::new().pubkey();

    // Without a lock, the listener reads who pays whom, and who asks for a balance.
    let wallet = open_wallet();
    let paid = wallet.pay(bob, 7);
    assert!(wallet.prove(&paid, wait).is_some());
    assert_eq!(wallet.balance_of(&bob, wait), Some(7));
    let said = take();
    assert!(has(&said, &paid.seal()) && has(&said, &bob) && said.iter().all(makes_sense));

    // With one, the same things work, and there is nothing to read.
    let mut wallet = open_wallet();
    wallet.lock(&id, &[card(key.pubkey())]);
    assert_eq!(wallet.hand_to_one(wait), Some(tapped));
    let paid = wallet.pay(bob, 5);
    assert!(wallet.prove(&paid, wait).is_some());
    assert_eq!(wallet.balance_of(&bob, wait), Some(12));
    let said = take();
    assert!(said.len() > 10 && !said.iter().any(makes_sense));
    assert!(!has(&said, &paid.seal()) && !has(&said, &bob) && !has(&said, &owner.pubkey()));

    // If somebody else is where the machine should be, the wallet doesn't say a word to them.
    let mut fooled = open_wallet();
    fooled.lock(&id, &[card(KeyPair::new().pubkey())]);
    assert_eq!(fooled.hand_to_one(Duration::from_secs(3)), None);
    let said = take();
    // Only the first message of a call, a token and the answer to it. The third one would be a 4.
    assert!(!said.is_empty() && said.iter().all(|packet| packet[0] < 4));

    // Somebody who asks for the invitation gets it, and the listener doesn't.
    assert_eq!(Invitation::ask(tapped, &invitation.name(), wait).unwrap(), invitation);
    let said = take();
    assert!(!said.iter().any(makes_sense) && !has(&said, &key.pubkey()) && !has(&said, &id));
    assert!(Invitation::ask(tapped, &[7; 16], wait).unwrap_err().to_string().contains("another"));

    // Whoever calls like that can only ask for it. A payment that comes that way is dropped.
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
    let wire = Wire::asking(socket);
    let mut quiet = open_wallet();
    quiet.only_sign();
    let paid = quiet.pay(bob, 100);
    let mut buffer = vec![0; 65_536];
    for _ in 0..100 {
        wire.send(&serialize(&Message::Event(paid.clone())).unwrap(), address, None).unwrap();
        let _ = wire.receive(&mut buffer);
    }
    sleep(Duration::from_millis(2_500));
    assert_eq!(wallet.balance_of(&bob, wait), Some(12));
    is_over.store(true, Ordering::Relaxed);
    node.stop();
}

#[test]
fn machines_behind_home_routers_take_part() {
    let bank = Mint::new(1_000);
    let (seed, opening) = (bank.seed(), bank.create_entries());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let wait = |nodes: &[&Node], what: &str, is_done: &dyn Fn(&Node) -> bool| {
        let start = Instant::now();
        while !nodes.iter().all(|node| is_done(node)) {
            assert!(start.elapsed() < Duration::from_secs(60), "{}", what);
            sleep(Duration::from_millis(20));
        }
    };
    // Some machines are at home. Those are told only one address, and nobody is told theirs.
    let start_all = |routers: &[Option<Arc<Router>>]| -> (Vec<Node>, Vec<SocketAddr>) {
        let sockets = routers.iter().map(|_| UdpSocket::bind("127.0.0.1:0").unwrap());
        let sockets: Vec<UdpSocket> = sockets.collect();
        let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
        let clock = Clock::new(SystemTime::now(), Duration::from_millis(200));
        let nodes = routers.iter().zip(sockets).enumerate().map(|(i, (router, socket))| {
            let machine = Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
            let known = &addrs[..1];
            match *router {
                Some(ref router) => Node::start_on(machine, router.clone(), known, clock).unwrap(),
                None => Node::start_locked(machine, socket, known, clock).unwrap(),
            }
        });
        (nodes.collect(), addrs)
    };
    let home = |i: u8, is_strict| {
        Arc::new(Router::new(SocketAddr::from(([192, 168, 1, i], 4_001)), is_strict))
    };
    let bob = KeyPair::new().pubkey();
    let is_paid = |tokens: i64| move |node: &Node| node.look(|machine| {
        let slot = machine.certain().map_or(0, |vote| vote.slot as usize);
        let events = machine.history().iter().take(2 + slot).flat_map(|entry| &entry.events);
        events.filter(|event| matches!(**event, Event::Transaction(_))).count() > 0
            && machine.balance(&bob) == tokens
    });
    let pay = |tokens| Event::Transaction(Transaction::new(&bank.keypair(), bob, tokens, seed));

    // Two are at home here, each behind another router, and they find a way to each other.
    let (cat, dan) = (home(2, false), home(3, false));
    let (mut nodes, addrs) = start_all(&[None, None, Some(cat.clone()), Some(dan.clone())]);
    let all: Vec<&Node> = nodes.iter().collect();
    wait(&all, "everyone finds the others", &|node| node.others().len() == 3);
    let doors = [cat.outside(), dan.outside()];
    assert!(doors.iter().all(|doors| doors.len() == 1));
    assert!(nodes[2].others().contains(&doors[1][0]) && nodes[3].others().contains(&doors[0][0]));
    // The address at home is in nobody's list, and each of the two was told about its router.
    assert!(!nodes.iter().any(|node| node.others().iter().any(|addr| addr.ip() != addrs[0].ip())));
    assert_eq!(nodes[2].take_news()[0], News::Outside { address: doors[0][0] });
    assert!(nodes[0].take_news().iter().all(|news| !matches!(*news, News::Outside { .. })));

    // One of the others is off. Now it takes both of these to settle anything, and one of them pays.
    drop(nodes.remove(1).stop());
    assert!(nodes[1].submit(pay(7)));
    let left: Vec<&Node> = nodes.iter().collect();
    wait(&left, "the payment", &is_paid(7));

    // Somebody that they never called can't get in, although they know the address.
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    let before = dan.refused();
    stranger.send_to(b"hello", doors[1][0]).unwrap();
    let start = Instant::now();
    while dan.refused() == before {
        assert!(start.elapsed() < Duration::from_secs(10));
        sleep(Duration::from_millis(5));
    }
    nodes.into_iter().for_each(|node| drop(node.stop()));

    // This router makes a new address for everyone that the machine talks to. That is fine as long as
    // the others aren't at home too. Here all three votes are needed as well.
    let cat = home(2, true);
    let (mut nodes, _) = start_all(&[None, None, Some(cat.clone()), None]);
    let all: Vec<&Node> = nodes.iter().collect();
    wait(&all, "everyone finds the others", &|node| node.others().len() == 3);
    assert_eq!(cat.outside().len(), 3);
    drop(nodes.remove(3).stop());
    assert!(nodes[2].submit(pay(8)));
    wait(&nodes.iter().collect::<Vec<_>>(), "the second payment", &is_paid(8));
    // The others don't talk each other out of where they see it.
    sleep(Duration::from_secs(5));
    assert!(nodes[..2].iter().all(|node| {
        node.others().iter().any(|addr| cat.outside().contains(addr))
    }));
    assert!(nodes[2].submit(pay(9)));
    wait(&nodes.iter().collect::<Vec<_>>(), "the third payment", &is_paid(17));
    nodes.into_iter().for_each(|node| drop(node.stop()));
}

#[test]
fn a_router_starts_again_and_the_others_go_on_with_the_machine_behind_it() {
    let bank = Mint::new(1_000);
    let (seed, opening) = (bank.seed(), bank.create_entries());
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(500));
    let new = |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
    // One machine can be reached, and two are at home. It takes all three to settle anything.
    let ann = Node::start_locked(new(0), UdpSocket::bind("127.0.0.1:0").unwrap(), &[], clock).unwrap();
    let home = |i: u8| Arc::new(Router::new(SocketAddr::from(([192, 168, 1, i], 4_001)), false));
    let (cats, dans) = (home(2), home(3));
    let start = |i, router: &Arc<Router>| {
        Node::start_on(new(i), router.clone(), &[ann.addr()], clock).unwrap()
    };
    let (cat, dan) = (start(1, &cats), start(2, &dans));
    let wait = |what: &str, is_done: &dyn Fn() -> bool| {
        let start = clock.turn().unwrap();
        while !is_done() {
            assert!(clock.turn().unwrap() < start + 100, "{}", what);
            sleep(Duration::from_millis(10));
        }
        clock.turn().unwrap() - start
    };
    // Everyone has the others where they are now, and nowhere else.
    let is_found = || {
        let door = |router: &Router| router.outside().first().cloned();
        let sees = |node: &Node, others: [Option<SocketAddr>; 2]| {
            let known = node.others();
            known.len() == 2 && others.iter().all(|at| at.map_or(false, |at| known.contains(&at)))
        };
        let (ann_at, cat_at, dan_at) = (Some(ann.addr()), door(&cats), door(&dans));
        sees(&ann, [cat_at, dan_at]) && sees(&cat, [ann_at, dan_at]) && sees(&dan, [ann_at, cat_at])
    };
    let bob = KeyPair::new().pubkey();
    let has = |count: usize| [&ann, &cat, &dan].iter().all(|node| node.look(|machine| {
        let slot = machine.certain().map_or(0, |vote| vote.slot as usize);
        let entries = machine.history().iter().skip(2).take(slot);
        let events = entries.flat_map(|entry| &entry.events);
        events.filter(|event| matches!(**event, Event::Transaction(_))).count() == count
    }));
    let pay = |node: &Node, tokens| {
        let tr = Transaction::new(&bank.keypair(), bob, tokens, seed);
        assert!(node.submit(Event::Transaction(tr)));
    };
    wait("they find each other", &is_found);
    pay(&dan, 1);
    wait("the first payment", &|| has(1));
    [&ann, &cat, &dan].iter().for_each(|node| drop(node.take_news()));

    // Her router starts again and has another address. She pays right after that, and notices nothing.
    for paid in 2..4 {
        let old = cats.outside()[0];
        cats.restart();
        pay(&cat, paid as i64);
        let turns = wait("they find her again", &is_found);
        assert!(turns <= 8, "{} turns", turns);
        let new = cats.outside()[0];
        assert!(old != new);
        wait("her payment", &|| has(paid));
        for node in &[&ann, &dan] {
            assert_eq!(node.take_news(), vec![News::Moved { from: old, to: new }]);
        }
        assert_eq!(cat.take_news(), vec![News::Outside { address: new }]);
        // Whoever gets the old address after her hears nothing.
        let next = UdpSocket::bind(old).unwrap();
        next.set_nonblocking(true).unwrap();
        while next.recv_from(&mut [0; 2_048]).is_ok() {}
        sleep(Duration::from_secs(6));
        assert!(next.recv_from(&mut [0; 2_048]).is_err());
    }
    vec![ann, cat, dan].into_iter().for_each(|node| drop(node.stop()));
}

#[test]
fn somebody_listens_on_the_wire_while_a_private_payment_arrives() {
    let demo = Command::new(env!("CARGO_BIN_EXE_wire-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);
    let mut rest = &text[..];
    for line in &[
        "somebody listens on the wire",
        "here is a private payment. pass it on quietly",
        "now they know that the private payment in turn ",
        "behind a home router now",
        "others see this machine at ",
        "and that took her vote",
        "her router starts again",
        " moved to ",
        "ben opens his wallet, and finds 24 in it",
        "her line lost ",
        "the listener could read 0 of ",
        "all three machines have the same ",
        "what a listener still sees",
    ] {
        let place = rest.find(line);
        assert!(place.is_some(), "{:?} is missing in\n{}", line, text);
        rest = &rest[place.unwrap() + line.len()..];
    }
}

#[test]
fn nobody_goes_on_calling_where_somebody_moved_away() {
    let (network, ben) = (hash(b"a network"), Some(KeyPair::new().pubkey()));
    let at = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
    let mut anns = Lines::new(Me::new(&KeyPair::new(), &network));
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let called = |packets: Packets| -> Vec<SocketAddr> {
        packets.into_iter().map(|(_, to)| to).collect()
    };
    assert_eq!(called(anns.send(b"hello", at(2), ben, start)), vec![at(2)]);
    assert_eq!(called(anns.look_after(after(1_100))), vec![at(2)]);
    // Now she hears that he is somewhere else. The line there takes a while, but the old call is over.
    assert_eq!(called(anns.send(b"hello", at(3), ben, after(1_200))), vec![at(3)]);
    assert_eq!(called(anns.look_after(after(2_500))), vec![at(3)]);
}

#[test]
fn a_long_letter_gets_through_although_some_parts_are_lost() {
    let network = hash(b"a network");
    let at = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
    let (mut anns, mut bens) =
        (Lines::new(Me::nobody(&network)), Lines::new(Me::new(&KeyPair::new(), &network)));
    let now = Instant::now();
    let packets = vec![(0, anns.send(b"hi", at(2), None, now))];
    carry_all([&mut anns, &mut bens], [at(1), at(2)], packets, now, |_| false);

    // This is nearly the longest thing that a machine ever says. It goes in short packets.
    let letter: Vec<u8> = (0..65_000usize).map(|i| (i * i / 7) as u8).collect();
    let mut deliver = |packets: Vec<Vec<u8>>| -> Vec<Vec<u8>> {
        let letters = packets.iter().filter_map(|packet| bens.receive(packet, at(1), now).1);
        letters.map(|(letter, _)| letter).collect()
    };
    let cut = |anns: &mut Lines, letter: &[u8]| -> Vec<Vec<u8>> {
        anns.send(letter, at(2), None, now).into_iter().map(|(packet, _)| packet).collect()
    };
    let parts = cut(&mut anns, &letter);
    assert!(parts.len() > 48 && parts.iter().all(|part| part.len() <= 1_392));
    // Every fifth one is lost, and the others come in the wrong order, some of them twice.
    let mut left: Vec<_> =
        parts.iter().enumerate().filter(|(i, _)| i % 5 != 0).map(|(_, part)| part.clone()).collect();
    left.reverse();
    left.extend(parts[1..4].to_vec());
    assert_eq!(deliver(left), vec![letter.clone()]);
    // Two that come mixed up aren't mixed up, and with too many lost there is nothing.
    let other: Vec<u8> = letter.iter().rev().cloned().collect();
    let (one, two) = (cut(&mut anns, &letter), cut(&mut anns, &other));
    let mixed = one.into_iter().zip(two).flat_map(|(one, two)| vec![one, two]).collect();
    assert_eq!(deliver(mixed), vec![letter.clone(), other]);
    let few = cut(&mut anns, &letter).into_iter().take(40).collect();
    assert!(deliver(few).is_empty());
    // A short one is still one packet.
    let short = cut(&mut anns, &[1; 900]);
    assert_eq!((short.len(), deliver(short)), (1, vec![vec![1; 900]]));
}

#[test]
fn a_private_payment_gets_through_a_bad_line() {
    let (bank, ann_key) = (Mint::new(1_000), Mint::new(1));
    let (seed, opening) = (bank.seed(), bank.create_entries());
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let (length, wait) = (50, Duration::from_secs(90));
    let bind = || {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        socket
    };
    // Everything takes about a quarter of a second, comes in any order, and one packet in twenty is lost.
    // Those that are too long for one part never arrive.
    let line = Line {
        delay: Duration::from_millis(200),
        shuffle: Duration::from_millis(100),
        lost: 50,
        is_narrow: true,
    };
    let new = |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, length).unwrap();
    let ben = Node::start_locked(new(0), bind(), &[], clock).unwrap();
    let fay = Node::start_locked(new(1), bind(), &[ben.addr()], clock).unwrap();
    // The third one is at home, behind a router and that line. It takes all three to settle anything.
    let home = Arc::new(Router::new(SocketAddr::from(([192, 168, 1, 2], 4_001)), false));
    let road = Arc::new(BadLine::new(home.clone(), line));
    let cat = Node::start_on(new(2), road, &[ben.addr()], clock).unwrap();

    // The bank and ann have a machine that they can reach well, and bob hasn't.
    let open = |key: &Mint, i: usize, at: SocketAddr, is_bad: bool| {
        let mut wallet = Wallet::new(key.keypair(), seed, stakes.clone(), &[at]).unwrap();
        if is_bad {
            wallet.use_road(Arc::new(BadLine::new(Arc::new(bind()), line)));
        }
        wallet.lock(&opening[1].id, &[Card { key: keys[i].pubkey(), address: at }]);
        wallet
    };
    let banks = open(&bank, 0, ben.addr(), false);
    let purse = |wallet: &Wallet| wallet.purse(&opening, length, wait).expect("the ledger");
    let hidden = banks.hide_in_parts(&purse(&banks), 800);
    assert!(hidden.iter().all(|event| banks.prove(event, wait).is_some()), "not hidden");
    let mut anns = open(&ann_key, 1, fay.addr(), true);
    assert!(anns.hand_to_one(wait).is_some());
    let gift = banks.pay_hidden(&purse(&banks), &anns.hidden_address(), 50).unwrap();
    assert!(banks.prove(&gift, wait).is_some());
    // Her machine may hear a little later than the bank's that it is settled.
    let start = Instant::now();
    let mut before = purse(&anns);
    while before.total() != 50 {
        assert!(start.elapsed() < wait && before.total() == 0);
        before = purse(&anns);
    }
    let paid = anns.pay_hidden(&before, &banks.hidden_address(), 20).unwrap();
    assert!(anns.prove(&paid, wait).is_some());
    assert_eq!(purse(&anns).total(), 30);
    // Her payment alone is too long for one part of that line.
    assert!(serialize(&paid).unwrap().len() > PART_BYTES);
    assert_eq!(home.outside().len(), 1);
    vec![ben, fay, cat].into_iter().for_each(|node| drop(node.stop()));
}

#[test]
fn whoever_listens_between_the_machines_only_hears_noise() {
    let bank = Mint::new(1_000);
    let (seed, opening) = (bank.seed(), bank.create_entries());
    let bob = KeyPair::new().pubkey();
    // Four machines, and a spy on every wire between them. Returns all that it heard.
    let listen = |is_locked: bool, payment: &Event| -> Vec<Vec<u8>> {
        let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
        let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
        let bind = || UdpSocket::bind("127.0.0.1:0").unwrap();
        let mailbox = || {
            let socket = bind();
            socket.set_nonblocking(true).unwrap();
            socket
        };
        let mut sockets: Vec<_> = (0..4).map(|_| Some(bind())).collect();
        let addrs: Vec<_> =
            sockets.iter().map(|socket| socket.as_ref().unwrap().local_addr().unwrap()).collect();
        let mailboxes: Vec<Vec<_>> = (0..4).map(|_| (0..4).map(|_| mailbox()).collect()).collect();
        let clock = Clock::new(SystemTime::now(), Duration::from_millis(200));
        let known: Vec<Vec<SocketAddr>> = (0..4).map(|i| {
            let others = (0..4).filter(|j| *j != i);
            others.map(|j| mailboxes[i][j].local_addr().unwrap()).collect()
        }).collect();
        let run = |i: usize, socket: UdpSocket| {
            let machine = Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
            let start = if is_locked { Node::start_locked } else { Node::start };
            start(machine, socket, &known[i], clock).unwrap()
        };
        let mut nodes: Vec<Option<Node>> =
            (0..4).map(|i| Some(run(i, sockets[i].take().unwrap()))).collect();
        let is_over = Arc::new(AtomicBool::new(false));
        let spy = tap(mailboxes, addrs.clone(), is_over.clone());
        let wait = |nodes: &[Option<Node>], what: &str, is_done: &dyn Fn(&Machine) -> bool| {
            let start = Instant::now();
            while !nodes.iter().flatten().all(|node| node.look(is_done)) {
                assert!(start.elapsed() < Duration::from_secs(60), "{}", what);
                sleep(Duration::from_millis(20));
            }
        };
        // It is handed to one machine only, so it has to go over the wire to get to the others.
        assert!(nodes[0].as_ref().unwrap().submit(payment.clone()));
        wait(&nodes, "the payment", &|machine| {
            let is_here = |slot: u64| machine.history().iter().take(2 + slot as usize)
                .any(|entry| entry.events.contains(payment));
            machine.certain().map_or(false, |vote| is_here(vote.slot))
        });
        // One machine starts again without anything that it knew, and gets it all from the others.
        drop(nodes[3].take().unwrap().stop());
        nodes[3] = Some(run(3, UdpSocket::bind(addrs[3]).unwrap()));
        wait(&nodes[3..], "the way back", &|machine| machine.balance(&bob) == 7);
        is_over.store(true, Ordering::Relaxed);
        let heard = spy.join().unwrap();
        nodes.into_iter().flatten().for_each(|node| drop(node.stop()));
        assert!(heard.len() > 100);
        // Their names are in what they say all the time.
        let names: Vec<Vec<u8>> = keys.iter().map(|key| key.pubkey().to_vec()).collect();
        let has = |what: &[u8]| {
            heard.iter().any(|packet| packet.windows(what.len()).any(|part| part == what))
        };
        assert!(names.iter().all(|name| has(name) != is_locked), "{}", is_locked);
        assert_eq!(has(&payment.seal()), !is_locked);
        assert_eq!(has(&bob), !is_locked);
        heard
    };
    let payment = Event::Transaction(Transaction::new(&bank.keypair(), bob, 7, seed));
    let makes_sense = |packet: &Vec<u8>| deserialize::<Message>(packet).is_ok();
    assert!(listen(false, &payment).iter().all(makes_sense));
    assert!(!listen(true, &payment).iter().any(makes_sense));
}

#[test]
fn programs_that_nobody_uses_cost_no_time() {
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let mut machine = Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let number = Value::Number;
    // Hand these in, take a turn, and return the vote for it.
    let mut turn = 0;
    let mut write = |machine: &mut Machine, trs: Vec<Transaction>| {
        let events: Vec<Event> = trs.into_iter().map(Event::Transaction).collect();
        assert_eq!(machine.submit_all(events.clone()).len(), events.len());
        let said = machine.take_turn(turn);
        turn += 1;
        let written = &machine.history().last().unwrap().events;
        assert!(events.iter().all(|event| written.contains(event)));
        said.into_iter().filter_map(|message| match message {
            Message::Vote(vote) => Some(vote),
            _ => None,
        }).last().unwrap()
    };

    // One that remembers what it is told, and one that keeps coins and gives some back.
    let ann = KeyPair::new();
    let coin = Transaction::new_coin(&bank, 100, seed);
    let coin_id = coin.sig;
    let notes = vec![Op::Input(0), Op::Store(0), Op::Input(1), Op::Input(1), Op::Input(0), Op::Remember];
    let notes = Transaction::new_program(&bank, notes, seed);
    let safe = vec![Op::Caller, Op::Push(Value::Coin(coin_id)), Op::Input(0), Op::PayCoins];
    let safe = Transaction::new_program(&bank, safe, seed);
    let tell = |what, place, paid, n: &[u8]| {
        Transaction::new_program_call(&bank, notes.sig, paid, vec![number(what), number(place)], hash(n))
    };
    let keep = |coins, back, n: &[u8]| {
        let (id, input) = (hash(n), vec![number(back)]);
        Transaction::new_program_call_with_coins(&bank, safe.sig, 0, (coin_id, coins), input, id)
    };
    let send = |from: &KeyPair, to, amount, n: &[u8]| {
        Transaction::new_coin_payment(from, coin_id, to, amount, hash(n))
    };
    let turns = vec![
        vec![coin.clone(), notes.clone(), safe.clone()],
        vec![tell(5, 1, 7, b"1"), tell(6, 2, 0, b"2"), keep(10, 4, b"3")],
        vec![send(&bank, ann.pubkey(), 20, b"4"), tell(8, 2, 0, b"5")],
        // From here on some of it goes away again, and something that is empty isn't in the tree.
        vec![send(&ann, mint.pubkey(), 20, b"6"), tell(0, 1, 0, b"7"), keep(1, 7, b"8")],
        vec![],
        vec![tell(0, 2, 1, b"9")],
    ];
    // Each vote has to be the same as from somebody who works out everything from the start.
    let mut roots = vec![];
    for trs in turns {
        let vote = write(&mut machine, trs);
        let slow = SignedVote::new(&mut Tower::new(seed, 50), &bank, machine.history()).unwrap();
        assert_eq!((vote.id, vote.holdings), (slow.id, slow.holdings));
        roots.push(vote.holdings);
    }
    assert!(roots[1] != roots[2] && roots[2] != roots[3] && roots[3] == roots[4]);

    // Then somebody publishes thousands of programs that are never used.
    for i in 0..30 {
        let junk = |j: i64| Transaction::new_program(&bank, vec![Op::Push(number(i * 100 + j))], seed);
        write(&mut machine, (0..100).map(junk).collect());
    }
    let before = machine.meter().time(Work::Balances);
    let quiet: Vec<_> = (0..20).map(|_| write(&mut machine, vec![]).holdings).collect();
    let time = machine.meter().time(Work::Balances) - before;
    assert!(quiet.iter().all(|root| *root == roots[5]));
    // Twenty turns in which nothing happens take less time than looking at all of them once.
    let acc = Accountant::replay(machine.history(), &seed, None).unwrap();
    let start = Instant::now();
    let whole = holding::tree(&acc.coins, &acc.programs).root();
    let once = start.elapsed();
    println!("twenty turns took {:?}, and looking at everything once takes {:?}", time, once);
    assert_eq!(Some(whole), roots[5]);
    assert!(time < once, "{:?} and {:?}", time, once);
}

#[test]
fn a_flood_ends_when_the_money_does_and_a_liar_has_to_leave() {
    let demo = Command::new(env!("CARGO_BIN_EXE_honest-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    let mut rest = &text[..];
    for line in &[
        "alice pays bob 25 in secret. it costs 40",
        "mallory has 150000, and starts to flood",
        // In the middle of the flood it costs the same as before.
        "in the middle of it alice pays bob 25 in secret. it costs 40",
        "in the middle of it alice pays bob 25 in secret",
        "that isn't enough for one more, so the flood is over",
        "and 0 of them are written down",
        "someone pays someone in secret. it comes from one of 8 coins",
        "finds 3 payments with 75 in them",
        "and signs it twice",
        "wrote the proof into the ledger",
        "machine 5 signs: ",
        "machine 5 signs: ",
        "500 of its 1000 are gone at once. 31 go to machine",
        "so only one of them was paid",
        "none of the next 100 turns is its own",
        "machine 5 has 0 at stake",
        "nothing of its stake came back",
        "is all the money there? 1005000 at the start",
        "969 gone because of the lie",
        "a payment costs 40 again",
        "what this doesn't show",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    // The price went up while it lasted.
    let next = text.lines().filter_map(|line| line.split(" on a payment costs ").nth(1));
    let prices: Vec<u64> = next
        .filter_map(|rest| rest.split(',').next().and_then(|price| price.parse().ok()))
        .collect();
    assert!(prices.first() == Some(&40) && prices.iter().any(|price| *price > 40), "{}", text);
    // Exactly one of the four others got the reward, and the money adds up.
    assert_eq!(text.matches(". it showed the proof").count(), 1, "{}", text);
    let ends = text.lines().filter_map(|line| line.split("that is ").nth(1));
    let totals: Vec<u64> = ends.filter_map(|end| end.trim_matches('.').parse().ok()).collect();
    assert_eq!((totals.len(), totals[0]), (2, totals[1]), "{}", text);
}

#[test]
fn seven_machines_survive_a_very_bad_day() {
    let demo = Command::new(env!("CARGO_BIN_EXE_bad-day-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // What comes first in the bad part is different every time. The rest has this order.
    let mut rest = &text[..];
    for line in &[
        "seven machines start",
        "now it gets bad",
        "the day is over",
        "messages between the machines got lost",
        "pieces of junk",
        "have proof of every one",
        "this is the proof against machine 7",
        "machines 1, 2, 3, 4, 5 and 6 have proof like this",
        "nobody has anything against machine 5",
        "are the same on all 6 machines",
        "there were 10000 at the start, and there are 10000 now. 0 payments from the strangers",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    for line in &["it writes that turn twice", "machine 5 stops while", "and is up to date"] {
        assert_eq!(text.matches(line).count(), 1, "{:?} in\n{}", line, text);
    }
    // Machine 5 may hear of the thief once more after it forgot everything.
    let caught = text.matches("has proof that machine 7 lied").count();
    assert!(caught == 6 || caught == 7, "{}", text);

    // Exactly one of the two gets the money, and all machines say the same about everyone.
    assert_eq!(text.matches("has proof of the 900, and hands over the bike").count(), 1, "{}", text);
    assert_eq!(text.matches("still has no proof of the 900").count(), 1, "{}", text);
    let says = text.lines().filter(|line| line.starts_with("  machine "));
    let says: Vec<&str> = says.filter_map(|line| line.split(": ").nth(1)).collect();
    assert_eq!(says.len(), 6, "{}", text);
    assert!(says.iter().all(|line| *line == says[0]), "{}", text);
    let sold = ["bob 900, carol 0, mallory 0, the bank 7100", "bob 0, carol 900, mallory 0, the bank 7100"];
    assert!(sold.iter().any(|end| says[0].ends_with(end)), "{}", text);
}

#[test]
fn a_machine_does_not_put_its_own_turn_together_again() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let new_machine = |key| Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
    let (mut writer, mut reader) = (new_machine(mint.keypair()), new_machine(KeyPair::new()));
    let pieces: Vec<Message> = writer.take_turn(0).into_iter()
        .filter(|message| matches!(message, Message::Piece(_)))
        .collect();
    let before = writer.meter().time(Work::Hashing);
    for piece in pieces {
        writer.receive(piece.clone(), 0);
        reader.receive(piece, 0);
    }
    // It wrote them, so there is nothing to check, and no hashes to do again.
    assert_eq!((writer.piece_checks(), reader.piece_checks()), (0, 2));
    assert_eq!(writer.meter().time(Work::Hashing), before);
    assert!(writer.history() == reader.history());
}

#[test]
fn a_ledger_is_still_there_when_everyone_was_switched_off() {
    let folder = std::env::temp_dir().join(format!("loomi-ledger-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let new_machine =
        |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
    let file = |i: usize| folder.join(format!("ledger-{}", i));
    let start = |i: usize| {
        let mut machine = new_machine(i);
        let reopened = machine.keep_ledger(&file(i)).unwrap();
        machine.keep_promises(&folder.join(format!("promises-{}", i))).unwrap();
        (machine, reopened)
    };
    let mut machines: Vec<Machine> = (0..4).map(|i| start(i).0).collect();

    // Bob gets public money, eight people hide some, and one of them pays another in private.
    let bob = KeyPair::new().pubkey();
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));
    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let (mut coins, mut ring) = (vec![], vec![]);
    machines[0].submit(pay(100)).unwrap();
    for (i, keys) in owners.iter().enumerate() {
        let (coin, note) = CoinNote::new(&keys.address(), 30).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i as u8]));
        ring.push((note.to, deposit.coin));
        coins.push(note.open(keys, &deposit.coin).unwrap().0);
        machines[0].submit(Event::HiddenDeposit(deposit)).unwrap();
    }
    let in_private = |to: usize| {
        let to = [(owners[to].address(), 20), (owners[0].address(), 10)];
        let payment = RingPayment::new(&[(coins[0].clone(), ring.clone())], &to, &seed).unwrap();
        Event::RingPayment { payment, last_id: seed }
    };
    let private = in_private(1);
    let is_in = |machine: &Machine, event: &Event| {
        machine.history().iter().any(|entry| entry.events.contains(event))
    };
    let mut now = 0;
    while !machines.iter().all(|machine| is_in(machine, &private)) {
        assert!(now < 50, "the payments weren't written");
        if now == 8 {
            machines[1].submit(private.clone()).unwrap();
        }
        play(&mut machines, now);
        now += 1;
    }

    // One more payment comes in, and then everything is switched off, before it was written.
    let waiting = pay(7);
    machines[2].submit(waiting.clone()).unwrap();
    let history = machines[0].history().to_vec();
    let purse = |i: usize, history: &[Entry]| {
        Purse::new(history, &bob, &owners[i]).total()
    };
    assert_eq!((purse(0, &history), purse(1, &history)), (10, 50));
    drop(machines);

    // Nobody is left to ask, and each has all of it. A machine without a file has nothing.
    let mut machines = vec![];
    for i in 0..4 {
        let (machine, reopened) = start(i);
        assert_eq!((reopened.turns, reopened.unfinished), (now as usize, 0));
        assert!(machine.history() == &history[..]);
        assert_eq!((machine.balance(&bob), machine.hidden_total()), (100, 240));
        machines.push(machine);
    }
    assert_eq!(new_machine(0).history(), &opening[..]);
    let back = machines[3].history();
    assert_eq!((purse(0, back), purse(1, back)), (10, 50));

    // The file has turns, and nothing about what was handed in or by whom.
    let holds = |event: &Event| {
        let (bytes, seal) = (fs::read(file(2)).unwrap(), event.seal());
        bytes.windows(32).any(|part| part == &seal[..32])
    };
    assert!(holds(&pay(100)) && !holds(&waiting));

    // They go on as if nothing had happened. A coin that was spent before stays spent.
    let again = in_private(2);
    machines[0].submit(again.clone());
    machines[0].submit(pay(5)).unwrap();
    let mut newcomer = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    for message in machines[1].receive(Message::Ask(vec![]), now) {
        newcomer.receive(message, now);
    }
    assert!(newcomer.history() == &history[..], "the pieces of old turns can't be passed on");
    let end = now + 20;
    for now in now..end {
        play(&mut machines, now);
    }
    for machine in &machines {
        assert!(machine.history().starts_with(&history));
        assert!(machine.history() == machines[0].history());
        assert!(machine.caught().is_empty());
        assert!(machine.certain().unwrap().slot + 5 > end);
        assert_eq!((machine.balance(&bob), machine.hidden_total()), (105, 240));
        assert!(!is_in(machine, &again), "a coin was spent twice");
    }

    // While one machine is on, no other can write to its file.
    let kind = |i: usize| new_machine(i).keep_ledger(&file(0)).unwrap_err().kind();
    assert_eq!(kind(0), ErrorKind::WouldBlock);
    drop(machines);

    // Only a ledger of this network is ever touched. Whatever else is there stays as it is.
    let full = fs::read(file(0)).unwrap();
    let elsewhere = Mint::new(1_000);
    let mut other =
        Machine::new(keys[0].keypair(), &elsewhere.create_entries(), &elsewhere.seed(), &stakes, 50)
            .unwrap();
    assert_eq!(other.keep_ledger(&file(0)).unwrap_err().kind(), ErrorKind::InvalidInput);
    assert!(fs::read(file(0)).unwrap() == full);
    let diary = folder.join("diary");
    fs::write(&diary, "dear diary").unwrap();
    assert_eq!(new_machine(0).keep_ledger(&diary).unwrap_err().kind(), ErrorKind::InvalidInput);
    assert_eq!(fs::read(&diary).unwrap(), b"dear diary");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_empty_turn_that_got_lost_does_not_silence_its_writer() {
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    // The first two turns have to belong to different machines.
    let mint = (0..).map(|_| Mint::new(1_000)).find(|mint| {
        let schedule = LeaderSchedule::new(&stakes, mint.seed()).unwrap();
        schedule.leader(0) != schedule.leader(1)
    }).unwrap();
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let mut machines: Vec<Machine> = keys.iter()
        .map(|key| Machine::new(key.keypair(), &opening, &seed, &stakes, 50).unwrap())
        .collect();

    // One machine writes a turn with nothing in it, and votes for it. The others never hear of
    // it, and whoever writes next makes up for it, with the same hashes.
    let leader = machines[0].leader(0);
    let writer = keys.iter().position(|key| key.pubkey() == leader).unwrap();
    machines[writer].take_turn(0);
    let lost = machines[writer].history().last().unwrap().id;

    // It takes all three votes to decide something, so this shows if one of them stops voting.
    for now in 1..30 {
        play(&mut machines, now);
        for machine in &machines {
            assert!(machine.history().iter().any(|entry| entry.id == lost));
            let end = machine.history().last().unwrap().id;
            let decided = machine.decided().map(|vote| vote.id);
            assert_eq!(decided, Some(end), "nothing was decided in turn {}", now);
        }
    }
}

#[test]
fn what_was_settled_stays_settled_after_a_restart() {
    let folder = std::env::temp_dir().join(format!("loomi-settled-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bob = KeyPair::new().pubkey();

    // The last of five machines is a thief. Try ledgers until its first turn comes after a while.
    let keys: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let thief = keys[4].keypair();
    let (mint, theft) = (0..).filter_map(|_| {
        let mint = Mint::new(1_000);
        let schedule = LeaderSchedule::new(&stakes, mint.seed()).unwrap();
        let theft = (0..).find(|turn| schedule.leader(*turn) == thief.pubkey()).unwrap();
        Some((mint, theft)).filter(|_| theft >= 3 && theft < 8)
    }).next().unwrap();
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let new_machine =
        |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
    let file = |i: usize| folder.join(format!("ledger-{}", i));
    let votes = |i: usize| folder.join(format!("ledger-{}.votes", i));
    let promises = |i: usize| folder.join(format!("promises-{}", i));
    let start = |i: usize| {
        let mut machine = new_machine(i);
        let reopened = machine.keep_ledger(&file(i)).unwrap();
        machine.keep_promises(&promises(i)).unwrap();
        (machine, reopened)
    };
    let pay = |tokens| Event::Transaction(Transaction::new(&mint.keypair(), bob, tokens, seed));

    // Bob is paid, the thief writes its turn twice, and the others go on after one of those.
    let mut machines: Vec<Machine> = (0..4).map(|i| start(i).0).collect();
    assert!(machines[0].certain().is_none());
    let paid = pay(100);
    let message = machines[0].submit(paid.clone()).unwrap();
    deliver(&mut machines, vec![message], 0);
    for now in 0..theft {
        play(&mut machines, now);
    }
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    for tokens in vec![1, 2] {
        let history = machines[0].history()[..2 + theft as usize].to_vec();
        let turn = rules.write(&history, &thief, theft, vec![pay(tokens)]).unwrap();
        let pieces = turn.cut(&thief).unwrap();
        deliver(&mut machines, pieces.into_iter().map(Message::Piece).collect(), theft);
    }
    let end = theft + 8;
    for now in theft..end {
        play(&mut machines, now);
    }

    // This is what each machine could show to people just before all of them are switched off.
    let shows = |machine: &Machine| {
        let caught: Vec<TwoStories> = machine.caught().into_iter().cloned().collect();
        let certain = machine.certain().cloned();
        (certain, machine.find(&paid.seal()), machine.statement(&bob), caught)
    };
    let history = machines[0].history().to_vec();
    let before: Vec<_> = machines.iter().map(&shows).collect();
    drop(machines);

    // One of them alone can show the same right away, without hearing from anyone.
    for i in 0..4 {
        let (machine, reopened) = start(i);
        assert!(machine.history() == &history[..]);
        let (certain, proof, statement, caught) = shows(&machine);
        assert!((&certain, &proof, &statement, &caught)
            == (&before[i].0, &before[i].1, &before[i].2, &before[i].3));
        let certain = certain.unwrap();
        assert!(certain.slot > theft + 1);
        assert_eq!(reopened.settled, Some(certain.slot - 1));
        assert!(proof.unwrap().verify(&stakes).is_some());
        let (tokens, _) = statement.unwrap().verify(&bob, &stakes).unwrap();
        assert!(tokens == 101 || tokens == 102, "bob has {}", tokens);
        assert_eq!(caught.len(), 1);
        assert_eq!(caught[0].liar(), thief.pubkey());
    }

    // The votes also show when turns are gone from the end of the ledger, which the file with
    // the turns can't. The machine knows then that it is behind, and doesn't write.
    let (whole, good) = (fs::read(file(0)).unwrap(), fs::read(votes(0)).unwrap());
    let cut_off = |bytes: &[u8]| {
        fs::write(file(0), &bytes[..bytes.len() - 1]).unwrap();
        let (_, reopened) = start(0);
        assert!(reopened.unfinished > 0);
        fs::read(file(0)).unwrap()
    };
    fs::write(file(0), cut_off(&cut_off(&whole))).unwrap();
    let (mut machine, reopened) = start(0);
    let settled = before[0].0.as_ref().unwrap().slot - 1;
    assert_eq!((reopened.unfinished, reopened.settled), (0, Some(settled)));
    // The votes are for a turn that isn't here now. So it can't tell which of the thief's stories
    // the others went on with, and may start with the wrong one.
    let shared = machine.history().iter().zip(&history).take_while(|(one, other)| one == other);
    assert!(shared.count() >= 2 + theft as usize && machine.history() != &history[..]);
    assert!(machine.find(&paid.seal()).is_none(), "it can't prove what it doesn't have");
    let said = machine.take_turn(end);
    assert!(!said.iter().any(|message| match *message {
        Message::Piece(ref piece) => piece.number == end,
        _ => false,
    }));
    let ask = said.into_iter().find(|message| matches!(message, Message::Ask(_))).unwrap();
    // One other machine is enough to be whole again.
    for message in start(1).0.receive(ask, end) {
        machine.receive(message, end);
    }
    assert!(machine.history() == &history[..]);
    assert!(machine.find(&paid.seal()).unwrap().verify(&stakes).is_some());
    drop(machine);
    fs::write(file(0), &whole).unwrap();

    // Nothing in the file with votes is believed without the signatures. If someone breaks it,
    // it is put aside, and the others can say it all again. Nobody has to be asked for the turns.
    let changed = |place: usize| {
        let mut bytes = good.clone();
        bytes[place] ^= 1;
        bytes
    };
    let aside = folder.join("ledger-0.votes.damaged");
    for bytes in vec![vec![], good[..good.len() / 2].to_vec(), changed(0), changed(good.len() / 2)] {
        fs::write(votes(0), &bytes).unwrap();
        let (machine, reopened) = start(0);
        assert_eq!(reopened.settled, None);
        assert_eq!(machine.history().len(), history.len());
        assert!(fs::read(&aside).unwrap() == bytes && !votes(0).exists());
    }
    fs::write(votes(0), &good).unwrap();
    let name = Hash::clone_from_slice(&whole[15..47]);
    let settled = SettledFile::new(&file(0));
    let real = settled.read(&name).unwrap().unwrap();
    let mut lie = real.clone();
    for vote in lie.deciding.iter_mut().chain(&mut lie.proving) {
        vote.slot += 1;
    }
    settled.write(&lie).unwrap();
    assert_eq!(start(0).1.settled, None);
    settled.write(&real).unwrap();

    // If only the promises are gone, its own votes say that it made some. It must not go on then.
    let kept = fs::read(promises(0)).unwrap();
    fs::remove_file(promises(0)).unwrap();
    let mut machine = new_machine(0);
    machine.keep_ledger(&file(0)).unwrap();
    assert_eq!(machine.keep_promises(&promises(0)).unwrap_err().kind(), ErrorKind::NotFound);
    assert!(!promises(0).exists());
    drop(machine);
    fs::write(promises(0), &kept).unwrap();

    // All together, they go on from there.
    let mut machines: Vec<Machine> = (0..4).map(|i| start(i).0).collect();
    for now in end..end + 12 {
        play(&mut machines, now);
    }
    for machine in &machines {
        assert!(machine.history().starts_with(&history));
        assert!(machine.history() == machines[0].history());
        assert!(machine.certain().unwrap().slot > end + 6);
        assert_eq!(machine.caught().len(), 1);
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_waits_for_the_disk_no_more_than_it_has_to() {
    let folder = std::env::temp_dir().join(format!("loomi-waits-{}", std::process::id()));
    fs::create_dir_all(folder.join("gone")).unwrap();
    let bob = KeyPair::new().pubkey();
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let new_machine =
        |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
    let start = |i: usize| {
        let mut machine = new_machine(i);
        machine.keep_ledger(&folder.join(format!("ledger-{}", i))).unwrap();
        machine.keep_promises(&folder.join(format!("promises-{}", i))).unwrap();
        machine
    };
    let mut machines: Vec<Machine> = (0..4).map(&start).collect();

    // One wait for the turn, two for the vote and two for the pledge, whoever writes it.
    for now in 0..20 {
        let payment = Transaction::new(&mint.keypair(), bob, 1 + now as i64, seed);
        let message = machines[0].submit(Event::Transaction(payment)).unwrap();
        deliver(&mut machines, vec![message], now);
        let before: Vec<usize> = machines.iter().map(Machine::disk_waits).collect();
        let said = play(&mut machines, now);
        for (machine, before) in machines.iter().zip(before) {
            let waits = machine.disk_waits() - before;
            assert!(waits <= 5, "one machine waited {} times in turn {}", waits, now);
            assert_eq!(machine.history().len() as u64, 3 + now);
            assert_eq!(machine.certain().unwrap().slot, now + 1);
        }
        // Hearing the same again is no reason to wait.
        let before: Vec<usize> = machines.iter().map(Machine::disk_waits).collect();
        deliver(&mut machines, said, now);
        assert_eq!(machines.iter().map(Machine::disk_waits).collect::<Vec<_>>(), before);
    }
    for machine in &machines {
        let (saving, all) = (machine.meter().time(Work::Saving), machine.meter().total());
        println!("{} waits, {:?} of {:?} went to the disk", machine.disk_waits(), saving, all);
        assert!(saving > Duration::from_secs(0) && saving < all);
    }
    drop(machines);

    // A machine that can't write down its turn doesn't show it to anyone, also not when asked.
    let mut machine = new_machine(0);
    machine.keep_ledger(&folder.join("another")).unwrap();
    machine.keep_promises(&folder.join("gone").join("promises")).unwrap();
    fs::remove_dir_all(folder.join("gone")).unwrap();
    let own = (0..).find(|turn| machine.leader(*turn) == keys[0].pubkey()).unwrap();
    machine.submit(Event::Transaction(Transaction::new(&mint.keypair(), bob, 5, seed))).unwrap();
    let mut said = machine.take_turn(own);
    said.extend(machine.receive(Message::Ask(vec![]), own));
    said.extend(machine.take_turn(own + 1));
    let is_quiet = |message: &Message| match *message {
        Message::Piece(_) | Message::Vote(_) | Message::Pledge(_) => false,
        _ => true,
    };
    assert!(said.iter().all(&is_quiet), "it said something that it couldn't promise");
    assert_eq!((machine.history().len(), machine.balance(&bob)), (2, 0));
    drop(machine);

    // It can also stop between the ledger and the promise. Then it finds its own turn in the
    // ledger, and that is as good as a promise not to write another one.
    let start_alone = || {
        let mut machine = new_machine(0);
        machine.keep_ledger(&folder.join("alone")).unwrap();
        machine.keep_promises(&folder.join("alone-promises")).unwrap();
        machine
    };
    let mut machine = start_alone();
    let old = fs::read(folder.join("alone-promises")).unwrap();
    machine.take_turn(own);
    drop(machine);
    fs::write(folder.join("alone-promises"), &old).unwrap();
    let mut machine = start_alone();
    let promised = PromiseFile::new(&folder.join("alone-promises")).read().unwrap().unwrap();
    assert_eq!(promised.last_written, Some(own));
    assert!(!machine.take_turn(own).iter().any(|message| match *message {
        Message::Piece(ref piece) => piece.number == own,
        _ => false,
    }));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn anyone_can_check_a_saved_ledger() {
    let folder = std::env::temp_dir().join(format!("loomi-check-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mint = Mint::new(1_000);
    let (seed, bank, bob) = (mint.seed(), mint.keypair(), KeyPair::new().pubkey());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();

    // What the network is goes into a file, and that is never written over.
    let network_file = folder.join("network");
    let network = Network::new(seed, mint.create_entries(), &stakes, 50);
    network.write(&network_file).unwrap();
    assert_eq!(network.write(&network_file).unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(Network::read(&network_file).unwrap(), network);

    let ledger = folder.join("ledger-0");
    let mut machines: Vec<Machine> = keys.iter().enumerate().map(|(i, key)| {
        let mut machine = network.machine(key.keypair()).unwrap();
        machine.keep_ledger(&folder.join(format!("ledger-{}", i))).unwrap();
        machine.keep_promises(&folder.join(format!("promises-{}", i))).unwrap();
        machine
    }).collect();

    // Eight coins are hidden, one of them pays somebody in private, and bob gets paid openly.
    let owners: Vec<_> = (0..RING_SIZE).map(|_| ReceiverKeys::new()).collect();
    let (mut coins, mut ring, mut events) = (vec![], vec![], vec![]);
    for (i, keys) in owners.iter().enumerate() {
        let (coin, note) = CoinNote::new(&keys.address(), 30).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i as u8]));
        ring.push((note.to, deposit.coin));
        coins.push(note.open(keys, &deposit.coin).unwrap().0);
        events.push(Event::HiddenDeposit(deposit));
    }
    let to = [(owners[1].address(), 20), (owners[0].address(), 10)];
    let payment = RingPayment::new(&[(coins[0].clone(), ring.clone())], &to, &seed).unwrap();
    for now in 0..10 {
        let event = match now {
            0...7 => events[now as usize].clone(),
            8 => Event::RingPayment { payment: payment.clone(), last_id: seed },
            _ => Event::Transaction(Transaction::new(&bank, bob, 100, seed)),
        };
        let message = machines[0].submit(event).unwrap();
        deliver(&mut machines, vec![message], now);
        play(&mut machines, now);
    }

    // The real tool, as somebody would run it. It must not change or add a single file.
    let files = || {
        let files = fs::read_dir(&folder).unwrap().map(|file| file.unwrap().path());
        let mut files: Vec<_> = files.map(|path| (path.clone(), fs::read(path).unwrap())).collect();
        files.sort();
        files
    };
    let check = |network: &std::path::Path, ledger: &std::path::Path| {
        let before = files();
        let tool = Command::new(env!("CARGO_BIN_EXE_check-ledger"))
            .args(&[network, ledger]).output().unwrap();
        assert!(files() == before, "the tool changed something");
        let text = String::from_utf8(tool.stdout).unwrap() + &String::from_utf8_lossy(&tool.stderr);
        (tool.status.code().unwrap(), text)
    };
    let says = |code: i32, lines: &[&str]| {
        let (said, text) = check(&network_file, &ledger);
        assert_eq!(said, code, "{}", text);
        lines.iter().for_each(|line| assert!(text.contains(line), "{:?} is missing in\n{}", line, text));
    };
    let whole = [
        "the history goes up to turn 9.",
        "things written in it: 10. private payments among them: 1.",
        "only that 240 is hidden in all",
        "settled it up to turn 9, and their signatures are right",
        "this ledger is whole",
    ];
    // It also works while the machines are on.
    says(0, &whole);
    drop(machines);
    says(0, &whole);

    // A turn that wasn't finished is no damage. The tool says so, and leaves it there.
    let good = fs::read(&ledger).unwrap();
    let name = Hash::clone_from_slice(&good[15..47]);
    let (_, contents) = LedgerFile::open(&ledger, &name).unwrap();
    let (places, turns): (Vec<u64>, Vec<SavedTurn>) = contents.turns.into_iter().unzip();
    let at = |turn: usize| places[turn] as usize;
    fs::write(&ledger, [&good[..], &good[at(3)..at(3) + 60]].concat()).unwrap();
    says(0, &["at the end are 60 bytes of a turn that was never finished", "this ledger is whole"]);

    // Damage, a turn that was cut out, and turns that are gone from the end.
    let mut damaged = good.clone();
    damaged[at(4) + 100] ^= 1;
    fs::write(&ledger, &damaged).unwrap();
    let place = format!("{} bytes from byte {} on, between turn 3 and turn 5", at(5) - at(4), at(4));
    says(1, &["up to turn 3.", &place, "5 good turns come after what is missing",
              "the machines settled turn 9, and this history doesn't have it", "is not whole"]);
    fs::write(&ledger, [&good[..at(6)], &good[at(7)..]].concat()).unwrap();
    says(1, &[&format!("taken out at byte {}, between turn 5 and turn 7", at(6)), "is not whole"]);
    fs::write(&ledger, &good[..at(8)]).unwrap();
    says(1, &["up to turn 7.", "settled turn 9, and this history doesn't have it", "is not whole"]);

    // Somebody changed a payment and made the hash in the file fit again.
    fs::remove_file(&ledger).unwrap();
    let (mut file, _) = LedgerFile::open(&ledger, &name).unwrap();
    for (i, turn) in turns.iter().enumerate() {
        let mut turn = turn.clone();
        if i == 2 {
            turn.turn.entries[0].events.clear();
        }
        file.add(&turn).unwrap();
    }
    file.sync().unwrap();
    drop(file);
    says(1, &[&format!("not true: turn 2 at byte {}", at(2)), "7 good turns come after"]);
    fs::write(&ledger, &good).unwrap();

    // Without the votes it can't say what was settled, and it says when they are broken.
    let votes = folder.join("ledger-0.votes");
    let kept = fs::read(&votes).unwrap();
    fs::write(&votes, &kept[1..]).unwrap();
    says(1, &["the votes next to it are damaged", "is not whole"]);
    fs::remove_file(&votes).unwrap();
    says(0, &["there are no votes next to it", "this ledger is whole"]);

    // It says why when it can't check anything, and makes no new files then either.
    assert!(check(&network_file, &folder.join("nothing")).0 == 2);
    let other = Network::new(seed, network.opening.clone(), &stakes, 51);
    let other_file = folder.join("other");
    other.write(&other_file).unwrap();
    let (code, text) = check(&other_file, &ledger);
    assert!(code == 2 && text.contains("one of another network"), "{}", text);
    let (code, text) = check(&ledger, &ledger);
    assert!(code == 2 && text.contains("doesn't describe a network"), "{}", text);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_damaged_ledger_is_made_whole_again() {
    let folder = std::env::temp_dir().join(format!("loomi-mend-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bob = KeyPair::new().pubkey();
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let new_machine =
        |i: usize| Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
    let file = |i: usize| folder.join(format!("ledger-{}", i));
    let promises = |i: usize| folder.join(format!("promises-{}", i));

    // Four machines write twelve turns with a payment in each, and are switched off.
    let mut machines: Vec<Machine> = (0..4).map(|i| {
        let mut machine = new_machine(i);
        machine.keep_ledger(&file(i)).unwrap();
        machine.keep_promises(&promises(i)).unwrap();
        machine
    }).collect();
    let end = 12;
    for now in 0..end {
        let payment = Transaction::new(&mint.keypair(), bob, 1 + now as i64, seed);
        let message = machines[0].submit(Event::Transaction(payment)).unwrap();
        deliver(&mut machines, vec![message], now);
        play(&mut machines, now);
    }
    let history = machines[0].history().to_vec();
    assert_eq!((history.len(), machines[0].balance(&bob)), (14, 78));
    drop(machines);
    let good = fs::read(file(0)).unwrap();
    let name = Hash::clone_from_slice(&good[15..47]);
    let (_, contents) = LedgerFile::open(&file(0), &name).unwrap();
    assert_eq!((contents.turns.len(), contents.unfinished), (12, 0));
    let mut places: Vec<usize> = contents.turns.iter().map(|(place, _)| *place as usize).collect();
    places.push(good.len());

    // With a whole file, mending is the same as opening, and nothing is moved.
    let mend = || {
        let mut machine = new_machine(0);
        let mended = machine.mend_ledger(&file(0)).unwrap();
        machine.keep_promises(&promises(0)).unwrap();
        (machine, mended)
    };
    let (machine, mended) = mend();
    assert!(machine.history() == &history[..]);
    assert_eq!((mended.reopened.turns, mended.damage, mended.loose, mended.aside), (12, vec![], 0, None));
    drop(machine);
    assert!(fs::read(file(0)).unwrap() == good);

    // Many ways to break it: what happens to the bytes, where the damage starts and ends, how
    // many good turns are before it, and how many after.
    let at = |turn: usize| places[turn];
    let flip = |place: usize| {
        let mut bytes = good.clone();
        bytes[place] ^= 1;
        bytes
    };
    let zeros = |from: usize, to: usize| {
        let mut bytes = good.clone();
        bytes[from..to].iter_mut().for_each(|byte| *byte = 0);
        bytes
    };
    let without = |from: usize, to: usize| [&good[..from], &good[to..]].concat();
    let cases = vec![
        ("a byte in a turn", flip(at(5) + 100), (at(5), at(6)), 5, 6),
        ("a length", flip(at(5)), (at(5), at(6)), 5, 6),
        ("a hash", flip(at(5) + 10), (at(5), at(6)), 5, 6),
        ("the first turn", flip(at(0) + 60), (at(0), at(1)), 0, 11),
        ("the last turn", flip(at(11) + 60), (at(11), at(12)), 11, 0),
        ("a stretch of zeros", zeros(at(3) + 20, at(6) + 30), (at(3), at(7)), 3, 5),
        ("everything", zeros(at(0), at(12)), (at(0), at(12)), 0, 0),
        ("a turn that was cut out", without(at(4), at(5)), (at(4), at(4)), 4, 7),
        ("half a turn", without(at(4) + 50, at(5)), (at(4), at(4) + 50), 4, 7),
        ("the first bytes", flip(3), (0, 15), 12, 0),
    ];
    let others = vec![promises(0), folder.join("ledger-0.votes")];
    let others: Vec<_> = others.into_iter().map(|path| (fs::read(&path).unwrap(), path)).collect();
    let mut helper = new_machine(1);
    helper.keep_ledger(&file(1)).unwrap();
    helper.keep_promises(&promises(1)).unwrap();
    for (i, (what, bytes, (from, to), before, after)) in cases.into_iter().enumerate() {
        fs::write(file(0), &bytes).unwrap();
        others.iter().for_each(|(bytes, path)| fs::write(path, bytes).unwrap());
        // An unfinished copy from the last try is in the way.
        fs::write(folder.join("ledger-0.mending"), &good[..90]).unwrap();
        assert!(new_machine(0).keep_ledger(&file(0)).is_err(), "{}: nobody noticed", what);
        assert!(fs::read(file(0)).unwrap() == bytes);

        // It says where, keeps the good turns, and puts the damaged file next to the new one.
        let (mut machine, mended) = mend();
        assert_eq!(mended.damage.len(), 1, "{}: {:?}", what, mended.damage);
        let damage = &mended.damage[0];
        assert_eq!((damage.place, damage.bytes), (from as u64, (to - from) as u64), "{}", what);
        assert_eq!((mended.reopened.turns, mended.loose), (before, after), "{}", what);
        assert_eq!(mended.reopened.settled, Some(11));
        assert!(machine.history() == &history[..2 + before], "{}", what);
        let aside = mended.aside.unwrap();
        let end_of_name = if i == 0 { ".damaged".into() } else { format!(".damaged-{}", i + 1) };
        assert!(aside.to_str().unwrap().ends_with(&end_of_name), "{:?}", aside);
        assert!(fs::read(&aside).unwrap() == bytes);
        assert!(!folder.join("ledger-0.mending").exists());
        if before == 12 {
            continue;
        }

        // However long everyone was off, it doesn't write while something settled is missing.
        let own = (end + 100..).find(|now| machine.leader(*now) == keys[0].pubkey()).unwrap();
        let said = machine.take_turn(own);
        let wrote = |message: &Message| match *message {
            Message::Piece(ref piece) => piece.number == own,
            _ => false,
        };
        assert!(!said.iter().any(&wrote), "{}: it left out what was settled", what);

        // Another machine sends what is missing. As soon as those are here, the rest fits again.
        let ask = said.into_iter().find(|message| matches!(message, Message::Ask(_))).unwrap();
        let missing = (before..12 - after).map(|number| number as u64);
        let missing: Vec<u64> = missing.collect();
        for message in helper.receive(ask, own) {
            match message {
                Message::Piece(ref piece) if !missing.contains(&piece.number) => continue,
                _ => {}
            }
            machine.receive(message, own);
        }
        assert!(machine.history() == &history[..], "{}: it isn't whole", what);
        assert_eq!((machine.balance(&bob), machine.certain().unwrap().slot), (78, 12));
        assert!(machine.take_turn(own + 1).iter().all(|m| !matches!(m, Message::Ask(_))));
        drop(machine);

        // From then on, the new file is like any other.
        let mut machine = new_machine(0);
        let reopened = machine.keep_ledger(&file(0)).unwrap();
        assert!(reopened.turns >= 12 && machine.history().starts_with(&history), "{}", what);
    }

    // Two places at once.
    let mut bytes = flip(at(2) + 70);
    bytes[at(8) + 70] ^= 1;
    fs::write(file(0), &bytes).unwrap();
    let (machine, mended) = mend();
    let good_before: Vec<usize> = mended.damage.iter().map(|damage| damage.good_before).collect();
    assert_eq!((good_before, mended.reopened.turns, mended.loose), (vec![2, 7], 2, 8));
    drop(machine);

    // Only a ledger of this network is ever mended.
    let diary = folder.join("diary");
    let other_name = flip(20);
    for bytes in vec![&b"dear diary"[..], &other_name] {
        fs::write(&diary, bytes).unwrap();
        let err = new_machine(0).mend_ledger(&diary).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidInput);
        assert!(fs::read(&diary).unwrap() == bytes);
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn a_closed_ledger_is_free_while_another_program_starts() {
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    let folder = std::env::temp_dir().join(format!("loomi-free-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (path, name) = (folder.join("ledger"), Hash::default());
    let ledger = LedgerFile::open(&path, &name).unwrap();
    let in_use = |path| LedgerFile::open(path, &name).err().map(|err| err.kind());
    assert_eq!(in_use(&path), Some(ErrorKind::WouldBlock));

    // A new process has a copy of every open file at first, and gives them up when its program begins. This one
    // stops between the two, says so, and goes on when it hears something.
    let (mut here, there) = UnixStream::pair().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_testnet"));
    command.stderr(std::process::Stdio::null());
    let pause = move || {
        std::io::Write::write_all(&mut &there, b"x")?;
        std::io::Read::read_exact(&mut &there, &mut [0])
    };
    unsafe { command.pre_exec(pause) };
    let starting = spawn(move || command.status().unwrap());
    std::io::Read::read_exact(&mut here, &mut [0]).unwrap();

    // It is still in use, until it is closed.
    assert_eq!(in_use(&path), Some(ErrorKind::WouldBlock));
    drop(ledger);
    let after = in_use(&path);
    std::io::Write::write_all(&mut here, b"x").unwrap();
    starting.join().unwrap();
    assert_eq!(after, None);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_damaged_ledger_does_not_look_like_a_short_one() {
    let folder = std::env::temp_dir().join(format!("loomi-damage-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("ledger");
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let stakes: HashMap<_, _> = vec![(bank.pubkey(), 10)].into_iter().collect();
    let new_machine = || Machine::new(mint.keypair(), &opening, &seed, &stakes, 50).unwrap();
    let open = || {
        let mut machine = new_machine();
        machine.keep_ledger(&path).map(|reopened| (machine, reopened))
    };

    // Write three turns, and see where each one ends in the file.
    let (mut machine, _) = open().unwrap();
    let mut ends = vec![fs::read(&path).unwrap().len()];
    for now in 0..3 {
        let payment = Transaction::new(&bank, bob, 1 + now as i64, seed);
        machine.submit(Event::Transaction(payment)).unwrap();
        machine.take_turn(now);
        ends.push(fs::read(&path).unwrap().len());
    }
    let history = machine.history().to_vec();
    drop(machine);
    let good = fs::read(&path).unwrap();
    assert_eq!(good.len(), ends[3]);

    // It can stop at any byte. What was finished before that is still there, the rest is cut
    // off, and the next turn fits right behind it.
    for len in 0..good.len() + 1 {
        fs::write(&path, &good[..len]).unwrap();
        let (mut machine, reopened) = open().unwrap();
        let turns = ends[1..].iter().filter(|end| **end <= len).count();
        assert_eq!(reopened.turns, turns, "after {} bytes", len);
        assert_eq!(reopened.unfinished, len.saturating_sub(ends[turns]) as u64);
        assert!(machine.history() == &history[..2 + turns]);
        assert_eq!(fs::read(&path).unwrap(), &good[..ends[turns]]);
        if len % 50 == 0 {
            machine.take_turn(5);
            let whole = machine.history().to_vec();
            drop(machine);
            assert!(open().unwrap().0.history() == &whole[..]);
        }
    }

    // A changed byte is something else, wherever it is. The file isn't touched then, and the
    // machine says where to look.
    for place in 0..good.len() {
        let mut changed = good.clone();
        changed[place] ^= 1;
        fs::write(&path, &changed).unwrap();
        let err = open().err().unwrap_or_else(|| panic!("nobody noticed byte {}", place));
        if place < ends[0] {
            assert_eq!(err.kind(), ErrorKind::InvalidInput);
        } else {
            let turns = ends[1..].iter().filter(|end| **end <= place).count();
            let says = format!("damaged at byte {}, after {} good turns", ends[turns], turns);
            assert!(err.to_string().ends_with(&says), "{}", err);
        }
        assert!(fs::read(&path).unwrap() == changed);
    }

    // Someone can also write a file that isn't damaged at all, but isn't true.
    let name = Hash::clone_from_slice(&good[ends[0] - 32..ends[0]]);
    fs::write(&path, &good).unwrap();
    let turns = LedgerFile::open(&path, &name).unwrap().1.turns;
    let turns: Vec<SavedTurn> = turns.into_iter().map(|(_, turn)| turn).collect();
    let write = |turns: &[SavedTurn]| {
        fs::remove_file(&path).unwrap();
        let (mut file, _) = LedgerFile::open(&path, &name).unwrap();
        turns.iter().for_each(|turn| file.add(turn).unwrap());
        file.sync().unwrap();
    };
    let refused = |turns: &[SavedTurn], number: u64| {
        write(turns);
        let text = open().err().expect("a lie was believed").to_string();
        assert!(text.starts_with(&format!("turn {}, at byte ", number)), "{}", text);
    };
    refused(&[turns[0].clone(), turns[2].clone()], 2);
    let changes: Vec<Box<dyn Fn(&mut SavedTurn)>> = vec![
        Box::new(|saved| saved.turn.entries[0].events.clear()),
        Box::new(|saved| saved.turn.entries[0].id = seed),
        Box::new(|saved| saved.turn.sig = turns[0].turn.sig),
        Box::new(|saved| saved.cut_sig = turns[0].cut_sig),
        Box::new(|saved| saved.needed += 1),
        Box::new(|saved| saved.needed = 0),
        Box::new(|saved| saved.needed = 255),
    ];
    for change in &changes {
        let mut lie = turns.clone();
        change(&mut lie[1]);
        refused(&lie, 1);
    }

    // A leader may cut its turn into more pieces than others would. If that made the file
    // unreadable, one leader could keep everyone from starting again.
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let odd = rules.write(&opening, &bank, 0, vec![]).unwrap();
    let id = odd.entries[0].id;
    let pieces = split_bytes(pack(&odd.entries), 9, 11, &bank).unwrap();
    fs::remove_file(&path).unwrap();
    let mut reader = Machine::new(KeyPair::new(), &opening, &seed, &stakes, 50).unwrap();
    reader.keep_ledger(&path).unwrap();
    for piece in pieces {
        let piece = TurnPiece { number: 0, after: odd.after, id, sig: odd.sig, piece };
        reader.receive(Message::Piece(piece), 0);
    }
    assert_eq!(reader.history().len(), 3);
    drop(reader);
    let (reader, reopened) = open().unwrap();
    assert_eq!((reader.history().last().unwrap().id, reopened.turns), (id, 1));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_network_comes_back_after_all_of_it_was_killed() {
    let folder = std::env::temp_dir().join(format!("loomi-memory-test-{}", std::process::id()));
    let demo = Command::new(env!("CARGO_BIN_EXE_memory-demo")).arg(&folder).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order. The turns and places are different every time.
    let mut rest = &text[..];
    for line in &[
        "five machines start, each as a program of its own",
        "alice pays dave 35 in secret",
        "dave's wallet finds 35",
        "6 have proof",
        "all five are killed",
        "all 6 payments with proof are on every disk that counts",
        "dave isn't in any of the",
        "wrong password: ",
        "all five are started again",
        "machine 2: the last 200 bytes were a turn that never got finished",
        "dave's wallet finds his hidden money again",
        "now all 19 have proof",
        "somebody changes one byte",
        "bob pays carol 20 in secret, and the other four settle it",
        "machine 3: the ledger is damaged at byte ",
        "machine 3: i got what was missing from the others. my ledger is whole again",
        "alice 35, bob 37, carol 65, dave 23",
        "all five are killed once more",
        "this ledger is whole",
        "money at the start: 1000. money now: 1000",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    let kept = "still has every turn it had settled";
    assert_eq!(text.matches(kept).count(), 5, "{}", text);
    let same = "alice 42, bob 49, carol 49, dave 0, the bank 700, and 160 is hidden";
    assert_eq!(text.matches(&format!("now {}", same)).count(), 5, "{}", text);
    assert!(text.contains(&format!("turns: {}", same)), "{}", text);

    // The real tool says the same about the files that were left behind.
    for i in 1..6 {
        let ledger = folder.join(format!("ledger-{}", i));
        let tool = Command::new(env!("CARGO_BIN_EXE_check-ledger"))
            .args(&[folder.join("network"), ledger]).output().unwrap();
        let said = String::from_utf8_lossy(&tool.stdout);
        assert!(tool.status.success() && said.contains("this ledger is whole"), "{}", said);
    }
    // And the file that was damaged is still there to look at.
    let tool = Command::new(env!("CARGO_BIN_EXE_check-ledger"))
        .args(&[folder.join("network"), folder.join("ledger-3.damaged")]).output().unwrap();
    assert_eq!(tool.status.code(), Some(1));

    // It never touches a folder that is there already.
    let again = Command::new(env!("CARGO_BIN_EXE_memory-demo")).arg(&folder).output().unwrap();
    assert!(!again.status.success());
    fs::remove_dir_all(&folder).unwrap();
}

/// The quiet and the loud messages about payments. The others don't matter here.
fn about_payments(messages: Vec<Message>) -> (Vec<Event>, Vec<Event>) {
    let (mut quiet, mut loud) = (vec![], vec![]);
    for message in messages {
        match message {
            Message::Quiet(event) => quiet.push(event),
            Message::Event(event) => loud.push(event),
            Message::Events(events) => loud.extend(events),
            _ => {}
        }
    }
    (quiet, loud)
}

#[test]
fn the_first_to_hear_a_payment_cannot_tell_who_made_it() {
    let mint = Mint::new(1_000_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 10)].into_iter().collect();
    let new_machine = |key| Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));
    let mut machines: Vec<Machine> = (0..5).map(|_| new_machine(KeyPair::new())).collect();
    let mut random = {
        let mut state = 0;
        move |end: usize| {
            state += 1;
            hash(&serialize(&(state, seed)).unwrap())[0] as usize % end
        }
    };

    // The last machine is a spy. For each payment it notes who it hears it from first, and says
    // that this must be where it was handed in. The old way that is always right.
    let (spy, count) = (4, 400);
    let (mut right, mut most_steps) = (0, 0);
    for i in 0..count {
        let (event, source) = (pay(1 + i as i64), i % spy);
        let mut said = machines[source].hand_on(event.clone(), true, 0);
        assert_eq!(said, vec![Message::Quiet(event.clone())], "the first one told everyone");
        let (mut holder, mut steps, mut heard_from) = (source, 0, None);
        while let Some(Message::Quiet(quiet)) = said.pop() {
            steps += 1;
            let before = holder;
            holder = (before + 1 + random(4)) % 5;
            if holder == spy {
                heard_from = heard_from.or(Some(before));
            }
            said = machines[holder].receive(Message::Quiet(quiet), 0);
            assert_eq!(said.len(), 1);
            // What was said to everyone comes to everyone.
            if said[0] == Message::Event(event.clone()) {
                heard_from = heard_from.or(Some(holder));
                for (j, machine) in machines.iter_mut().enumerate() {
                    if j != holder {
                        assert_eq!(machine.receive(said[0].clone(), 0), vec![]);
                    }
                    // From here on it is nothing new, also when it comes quietly once more.
                    assert_eq!(machine.receive(Message::Quiet(event.clone()), 0), vec![]);
                    assert_eq!(machine.hand_on(event.clone(), true, 0), vec![]);
                }
                said.clear();
            }
        }
        right += (heard_from == Some(source)) as usize;
        most_steps = most_steps.max(steps);
    }
    println!("the spy is right {} times of {}, and the longest way had {} steps", right, count, most_steps);
    // With four to pick from, a blind guess is right 100 times.
    assert!(right > 60 && right < 180, "right {} times", right);

    // Junk goes nowhere.
    let mut forged = Transaction::new(&bank, bob, 5, seed);
    forged.sig = Transaction::new(&bank, bob, 6, seed).sig;
    assert_eq!(machines[0].hand_on(Event::Transaction(forged), true, 0), vec![]);

    // This one writes every turn, but it doesn't write what it only heard quietly. The turn would
    // tell everybody where the payment came from.
    let mut writer = new_machine(mint.keypair());
    let secret = pay(777);
    assert_eq!(writer.hand_on(secret.clone(), true, 0), vec![Message::Quiet(secret.clone())]);
    // The wallet may ask again. That is no reason to send it off a second time.
    assert_eq!(writer.hand_on(secret.clone(), true, 0), vec![]);
    let (mut quiet, mut loud) = (vec![], vec![]);
    for now in 0..60 {
        let is_known = !loud.is_empty();
        let said = about_payments(writer.take_turn(now));
        assert!(is_known || said.1.len() > 0 || writer.balance(&bob) == 0, "it gave it away");
        quiet.extend(said.0.into_iter().map(|_| now));
        loud.extend(said.1.into_iter().map(|_| now));
    }
    // Whoever got it is switched off. So it tries another way, and then tells everyone itself.
    assert_eq!((quiet.len(), loud.len()), (1, 1), "{:?} {:?}", quiet, loud);
    assert!(quiet[0] >= 2 && loud[0] >= quiet[0] + 2 && loud[0] < 60);
    assert_eq!(writer.balance(&bob), 777);

    // If it hears that somebody wrote it down or told everyone, there is nothing left to do.
    for is_written in &[false, true] {
        let mut helper = new_machine(KeyPair::new());
        let mut writer = new_machine(mint.keypair());
        helper.hand_on(secret.clone(), true, 0);
        if *is_written {
            writer.submit(secret.clone()).unwrap();
            for message in writer.take_turn(0) {
                helper.receive(message, 0);
            }
            assert_eq!(helper.balance(&bob), 777);
        } else {
            helper.receive(Message::Event(secret.clone()), 0);
        }
        let said: Vec<_> = (1..60).flat_map(|now| helper.take_turn(now)).collect();
        assert_eq!(about_payments(said), (vec![], vec![]));
    }
}

#[test]
fn a_quiet_payment_gets_through_although_someone_swallows_it() {
    let mint = Mint::new(1_000);
    let keys: Vec<KeyPair> = (0..5).map(|_| KeyPair::new()).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let mut sockets: Vec<UdpSocket> =
        (0..5).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    // The last one only listens, and never passes anything on.
    let spy = sockets.pop().unwrap();
    spy.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(400));
    let nodes: Vec<Node> = keys.into_iter().zip(sockets).map(|(key, socket)| {
        let opening = mint.create_entries();
        let machine = Machine::new(key, &opening, &mint.seed(), &stakes, 50).unwrap();
        Node::start(machine, socket, &addrs, clock).unwrap()
    }).collect();

    // Someone hands ten payments to each machine, and to nobody else.
    let (bob, someone) = (KeyPair::new().pubkey(), UdpSocket::bind("127.0.0.1:0").unwrap());
    for i in 0..40 {
        let event = Transaction::new(&mint.keypair(), bob, 1, hash(&[i as u8]));
        let message = Message::Quiet(Event::Transaction(event));
        someone.send_to(&serialize(&message).unwrap(), addrs[i % 4]).unwrap();
    }
    let (start, mut buffer, mut quiet) = (Instant::now(), vec![0; 65_536], 0);
    while nodes.iter().any(|node| node.look(|machine| machine.balance(&bob)) < 40) {
        assert!(start.elapsed() < Duration::from_secs(60), "some payments never arrived");
        if let Ok((len, _)) = spy.recv_from(&mut buffer) {
            if let Ok(Message::Quiet(_)) = deserialize(&buffer[..len]) {
                quiet += 1;
            }
        }
    }
    println!("all are there after {:?}, and the spy swallowed {}", start.elapsed(), quiet);
    nodes.into_iter().for_each(|node| {
        assert_eq!(node.stop().balance(&bob), 40);
    });
}

/// Run a command of the `machine` program that ends by itself. Returns if it worked, and the text.
fn machine_says(args: &[&std::ffi::OsStr]) -> (bool, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_machine")).args(args).output().unwrap();
    let text = [done.stdout, done.stderr].concat();
    (done.status.success(), String::from_utf8(text).unwrap())
}

/// A machine that somebody started from the command line. It is killed when the test ends.
struct OnItsOwn(std::process::Child, std::path::PathBuf);

impl OnItsOwn {
    fn start(home: &std::path::Path, said: std::path::PathBuf) -> Self {
        let file = fs::File::create(&said).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_machine"));
        command.arg("start").arg(home).stdin(std::process::Stdio::null());
        OnItsOwn(command.stdout(file).spawn().unwrap(), said)
    }

    fn wait_until_it_says(&self, what: &str) {
        let start = Instant::now();
        while !fs::read_to_string(&self.1).unwrap().contains(what) {
            let text = fs::read_to_string(&self.1).unwrap();
            assert!(start.elapsed() < Duration::from_secs(60), "no {:?} in\n{}", what, text);
            sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for OnItsOwn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Open a network from the command line, and type a password when it asks for one.
fn open_a_network(
    paper: &std::path::Path,
    wallet: &std::path::Path,
    tokens: &str,
    cards: &[std::path::PathBuf],
    password: &str,
) -> (bool, String) {
    let mut open = Command::new(env!("CARGO_BIN_EXE_machine"));
    open.arg("open").arg(paper).arg(wallet).arg(tokens).args(cards);
    open.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
    let mut open = open.stderr(std::process::Stdio::piped()).spawn().unwrap();
    // It may have stopped before it asked for anything.
    let _ = std::io::Write::write_all(
        &mut open.stdin.take().unwrap(),
        format!("{}\n", password).as_bytes(),
    );
    let done = open.wait_with_output().unwrap();
    let text = [done.stdout, done.stderr].concat();
    (done.status.success(), String::from_utf8(text).unwrap())
}

/// Run a command of the `wallet` program, and type the password.
fn wallet_says(password: &str, args: &[&str]) -> (bool, String) {
    let mut wallet = Command::new(env!("CARGO_BIN_EXE_wallet"));
    wallet.args(args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
    let mut wallet = wallet.stderr(std::process::Stdio::piped()).spawn().unwrap();
    let line = format!("{}\n", password);
    let _ = std::io::Write::write_all(&mut wallet.stdin.take().unwrap(), line.as_bytes());
    let done = wallet.wait_with_output().unwrap();
    let text = [done.stdout, done.stderr].concat();
    (done.status.success(), String::from_utf8(text).unwrap())
}

#[test]
fn an_address_with_a_typing_mistake_is_refused() {
    let hidden = ReceiverKeys::new().address();
    let open = KeyPair::new().pubkey();
    let (hidden_text, open_text) = (spelled::hidden(&hidden), spelled::open(&open));
    assert_eq!(spelled::read_hidden(&hidden_text).unwrap(), hidden);
    assert_eq!(spelled::read_open(&open_text).unwrap(), open);

    // One of the two can't be taken for the other, because they differ in what everyone sees.
    assert!(spelled::read_hidden(&open_text).unwrap_err().contains("everyone would see"));
    assert!(spelled::read_open(&hidden_text).unwrap_err().contains("a hidden address"));
    for text in &[hidden_text, open_text] {
        let is_good = |text: &str| spelled::read_hidden(text).is_ok() || spelled::read_open(text).is_ok();
        assert!(is_good(text) && is_good(&format!(" {}\n", text)));
        assert!(!is_good(&text[..text.len() - 1]) && !is_good(&format!("{}0", text)));
        for place in 0..text.len() {
            let mut typed = text.clone().into_bytes();
            typed[place] = if typed[place] == b'7' { b'3' } else { b'7' };
            assert!(!is_good(&String::from_utf8(typed).unwrap()), "a mistake at {}", place);
        }
    }
    for text in &["", "hidden-", "open-", "bob", "hidden-é", "open-éé"] {
        assert!(spelled::read_hidden(text).is_err() && spelled::read_open(text).is_err());
    }
}

#[test]
fn a_wallet_pays_in_private_unless_told_otherwise() {
    let folder = std::env::temp_dir().join(format!("loomi-wallet-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |i: usize| folder.join(format!("home-{}", i));
    let first_port = 30_100 + (std::process::id() % 2_600) as u16;
    let addrs = (first_port..32_768).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(4).collect();
    for i in 0..4 {
        let (place, address) = (home(i), addrs[i].to_string());
        assert!(machine_says(&["new".as_ref(), place.as_os_str(), address.as_ref()]).0);
    }
    let cards: Vec<_> = (0..4).map(|i| home(i).join("card")).collect();
    let (paper, bank_file) = (folder.join("invitation"), folder.join("bank"));
    assert!(open_a_network(&paper, &bank_file, "1000", &cards, "otter").0);
    let machines: Vec<_> = (0..4).map(|i| {
        let place = home(i);
        assert!(machine_says(&["join".as_ref(), place.as_os_str(), paper.as_os_str()]).0);
        OnItsOwn::start(&place, folder.join(format!("said-{}", i)))
    }).collect();
    let invitation = Invitation::read(&paper).unwrap();
    let (network, patience) = (&invitation.network, Duration::from_secs(60));
    let (paper, bank_file) = (paper.to_str().unwrap(), bank_file.to_str().unwrap());
    let bob_file = folder.join("bob");
    let bob_file = bob_file.to_str().unwrap();

    let does = |password: &str, args: &[&str], lines: &[&str]| {
        let (is_done, text) = wallet_says(password, args);
        assert!(is_done, "{:?}\n{}", args, text);
        lines.iter().for_each(|line| assert!(text.contains(line), "{:?} is missing in\n{}", line, text));
        text
    };
    let refuses = |password: &str, args: &[&str], why: &str| {
        let (is_done, text) = wallet_says(password, args);
        assert!(!is_done && text.contains(why), "{:?} is missing in\n{}", why, text);
    };

    // Bob makes a wallet. It isn't made twice, and it takes his password to look inside.
    let text = does("teapot", &["new", bob_file], &["choose a password"]);
    let word = |start: &str| {
        let mut words = text.split_whitespace();
        words.find(|word| word.starts_with(start)).unwrap().to_string()
    };
    let (hidden, open) = (word("hidden-"), word("open-"));
    refuses("teapot", &["new", bob_file], "there is a file with this name already");
    refuses("kettle", &["show", bob_file, paper], "isn't the right password");
    refuses("teapot", &["show", "/no/such/wallet", paper], "there is no wallet");

    // The bank has only open money at first. It isn't used in secret behind somebody's back.
    does("otter", &["show", bank_file, paper], &["in secret: 0 threads", "in the open: 1000 threads"]);
    refuses("otter", &["pay", bank_file, paper, &hidden, "35"], "hide some first");
    refuses("otter", &["hide", bank_file, paper, "1001"], "only has 1000");
    // Nobody has hidden anything yet, so it makes all eight coins of the first crowd.
    does("otter", &["hide", bank_file, paper, "800"], &["in 8 coins", "everyone can see"]);
    does("otter", &["show", bank_file, paper], &["in secret: 800", "in the open: 200"]);

    // Now it pays bob. Nobody who reads the ledger can find him there.
    does("otter", &["pay", bank_file, paper, &hidden, "35"], &["you paid 35 threads in secret"]);
    does("teapot", &["show", bob_file, paper], &["in secret: 35", "in the open: 0"]);
    does("otter", &["show", bank_file, paper], &["in secret: 765", "in the open: 200"]);
    let visitor = Visitor::new(network.stakes(), &addrs).unwrap();
    let history = || {
        visitor.whole_history(&network.opening, network.hashes_per_turn, patience).unwrap()
    };
    let bobs_keys = [
        spelled::read_open(&open).unwrap().to_vec(),
        serialize(&spelled::read_hidden(&hidden).unwrap()).unwrap()[..32].to_vec(),
    ];
    let ledger = serialize(&history()).unwrap();
    for key in &bobs_keys {
        assert!(!ledger.windows(32).any(|part| part == &key[..]), "bob is in the ledger");
    }

    // Mistakes are caught before anything is sent.
    let mut typo = hidden.clone().into_bytes();
    typed_wrong(&mut typo);
    let typo = String::from_utf8(typo).unwrap();
    refuses("otter", &["pay", bank_file, paper, &typo, "5"], "typing mistake");
    refuses("otter", &["pay", bank_file, paper, &open, "5"], "everyone would see");
    refuses("teapot", &["pay", bob_file, paper, &hidden, "36"], "only has 35");
    refuses("teapot", &["pay", bob_file, paper, &hidden, "0"], "a number above 0");
    refuses("teapot", &["pay-openly", bob_file, paper, &open, "1"], "only has 0");

    // Paying in the open takes another word. Bob also takes some of his money out.
    does("otter", &["pay-openly", bank_file, paper, &open, "50"], &["everyone can see"]);
    does("teapot", &["unhide", bob_file, paper, "10"], &["everyone can see"]);
    does("teapot", &["show", bob_file, paper], &["in secret: 25", "in the open: 60"]);

    // A wallet that stopped right after signing sends the same payment later, and not a new one.
    let keypair = key_file::open_locked(folder.join("bank").as_path(), "otter").unwrap();
    let mut bank = Wallet::new(keypair, network.seed, network.stakes(), &addrs).unwrap();
    bank.only_sign();
    let purse = bank.purse(&network.opening, network.hashes_per_turn, patience).unwrap();
    let left = bank.pay_hidden(&purse, &spelled::read_hidden(&hidden).unwrap(), 7).unwrap();
    let unsent = Unsent::next_to(folder.join("bank").as_path());
    let events = vec![left.clone()];
    unsent.write(&network.seed, &events, "otter").unwrap();
    assert!(unsent.write(&network.seed, &events, "otter").is_err());
    // Whoever finds the file learns nothing, and it is only for the network it was made for.
    let on_disk = fs::read_to_string(folder.join("bank.unsent")).unwrap();
    let plain = serialize(&left).unwrap()[..32].iter().map(|b| b.to_string()).collect::<Vec<_>>();
    assert!(!on_disk.contains(&plain.join(",")));
    assert!(unsent.read(&network.seed, "teapot").is_err() && unsent.read(&hash(b"x"), "otter").is_err());
    // Nothing was sent when it was signed.
    assert!(!history().iter().any(|entry| entry.events.contains(&left)));
    does("otter", &["show", bank_file, paper], &["is settled now", "in secret: 758", "in the open: 150"]);
    assert_eq!(unsent.read(&network.seed, "otter").unwrap(), None);
    does("teapot", &["show", bob_file, paper], &["in secret: 32", "in the open: 60"]);
    let written = history().into_iter().flat_map(|entry| entry.events);
    assert_eq!(written.filter(|event| *event == left).count(), 1);

    // It can also be let go, but only on purpose.
    unsent.write(&network.seed, &events, "otter").unwrap();
    does("otter", &["forget", bank_file], &["may still happen"]);
    assert!(!folder.join("bank.unsent").exists());
    drop(machines);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_network_comes_back_after_days_with_nobody_on() {
    let folder = std::env::temp_dir().join(format!("loomi-days-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let start = |i: usize| {
        let mut machine =
            Machine::new(keys[i].keypair(), &opening, &seed, &stakes, 50).unwrap();
        let reopened = machine.keep_ledger(&folder.join(format!("ledger-{}", i))).unwrap();
        machine.keep_promises(&folder.join(format!("promises-{}", i))).unwrap();
        (machine, reopened)
    };
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));

    let mut machines: Vec<Machine> = (0..3).map(|i| start(i).0).collect();
    let message = machines[0].submit(pay(100)).unwrap();
    deliver(&mut machines, vec![message], 0);
    for now in 0..6 {
        play(&mut machines, now);
    }
    drop(machines);

    // Everyone is off for four days, with a turn in every second. Then somebody pays again. The
    // turn that makes up for all that time has to fit on its way, and be over quickly.
    let days = 4 * 24 * 60 * 60;
    let mut machines: Vec<Machine> = (0..3).map(|i| start(i).0).collect();
    let before = machines[0].history().len();
    let message = machines[0].submit(pay(20)).unwrap();
    deliver(&mut machines, vec![message], days);
    let begin = Instant::now();
    for now in days..days + 6 {
        for message in play(&mut machines, now) {
            let bytes = serialize(&message).unwrap().len();
            assert!(bytes <= 65_507, "a message of {} bytes doesn't fit in any packet", bytes);
        }
    }
    let history = machines[0].history().to_vec();
    println!("{} turns were made up for in {:?}", history.len() - before, begin.elapsed());
    for machine in &machines {
        assert!(machine.history() == &history[..] && machine.balance(&bob) == 120);
        // Every turn still has its own place, so nothing moved in time.
        let certain = machine.certain().unwrap();
        assert!(certain.slot > days && history[certain.slot as usize + 1].id == certain.id);
    }
    let hashes: u64 = history.iter().map(|entry| entry.num_hashes).sum();
    assert!(hashes < 50 * 150, "it took {} hashes", hashes);

    // Skipping a few turns is as slow as ever, and nobody can say that there was a long silence
    // without doing that much.
    let schedule = || LeaderSchedule::new(&stakes, seed).unwrap();
    let rules = TurnRules::new(schedule(), 50);
    let leader = |number| {
        let leader = schedule().leader(number);
        keys.iter().find(|key| key.pubkey() == leader).unwrap().keypair()
    };
    let turn = |missed: u64| rules.write(&opening, &leader(missed), missed, vec![]).unwrap();
    let check = |turn: &Turn| rules.check(&opening, turn, turn.number);
    let short = turn(100);
    assert!(short.entries.iter().all(|entry| entry.num_hashes == 50));
    let long = turn(200);
    assert_eq!(long.entries.iter().filter(|entry| entry.num_hashes == 50).count(), 101);
    assert_eq!((check(&short), check(&long)), (Ok(()), Ok(())));
    let refused = |entries: Vec<Entry>, why| {
        let number = entries.len() as u64 - 1;
        let turn = Turn::new(&leader(number), number, opening[1].id, entries);
        assert_eq!(check(&turn), Err(why));
    };
    let one = short.entries[0].clone();
    let silent = |before: &Entry| Entry {
        num_hashes: 0,
        id: long.entries.windows(2).find(|two| two[0] == *before).unwrap()[1].id,
        events: vec![],
    };
    let sleeping = silent(&long.entries[100]);
    // Too early, with the right number of entries.
    let mut early = short.entries.clone();
    early[1] = Entry { id: sleeping.id, ..sleeping.clone() };
    refused(early, TurnError::WrongLength);
    // An entry that does nothing at all doesn't count as time.
    let mut nothing = long.entries.clone();
    nothing[150] = Entry { id: nothing[149].id, ..sleeping.clone() };
    refused(nothing, TurnError::WrongLength);
    let mut wrong = long.entries.clone();
    wrong[150].id = one.id;
    refused(wrong, TurnError::BadHistory);
    let mut paid = long.entries.clone();
    paid[150].events = vec![pay(1)];
    assert!(check(&Turn::new(&leader(200), 200, opening[1].id, paid)).is_err());

    // What is sent is short, and comes out as it was. A few bytes can't blow up a computer.
    let data = pack(&long.entries);
    println!("200 missed turns take {} bytes", data.len());
    assert!(data.len() < 101 * 60 + 100 && unpack(&data).unwrap() == long.entries);
    for end in 1..20 {
        assert!(unpack(&data[..data.len() - end]).is_none());
    }
    let mut bomb = data.clone();
    let end = bomb.len();
    bomb[end - 1] = 255;
    assert!(unpack(&bomb).is_none());

    // Somebody without a copy can still read all of it page by page, and can't be told that the
    // silence was longer or shorter.
    let mut end = machines[0].page(None).unwrap();
    let mut pages = 0;
    let mut read = 0;
    loop {
        let bytes = serialize(&Message::Page(end.clone())).unwrap();
        assert!(bytes.len() <= 65_507 && deserialize::<Message>(&bytes).unwrap() == Message::Page(end.clone()));
        let last = end.entries.last().unwrap().id;
        assert!(end.leads_to(&last, 50));
        if pages == 5 {
            let mut lie = end.clone();
            let gone = lie.entries.remove(10);
            assert!(!lie.leads_to(&last, 50));
            lie.entries.insert(10, gone.clone());
            assert!(lie.leads_to(&last, 50));
            lie.entries.insert(10, Entry { id: lie.entries[9].id, ..gone });
            assert!(!lie.leads_to(&last, 50));
        }
        pages += 1;
        read += end.entries.len();
        match machines[0].page(Some(end.after)) {
            Some(page) => end = page,
            None => break,
        }
    }
    println!("{} pages have all {} turns", pages, read);
    assert_eq!(read + 2, machines[0].certain().unwrap().slot as usize + 2);

    // The files are small, and a machine that starts again gets the same out of them.
    drop(machines);
    assert!(fs::metadata(folder.join("ledger-0")).unwrap().len() < 20_000);
    let (machine, reopened) = start(0);
    assert!(machine.history() == &history[..]);
    assert!(reopened.settled.unwrap() > days);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_new_machine_finds_the_others_from_one_address() {
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let new_machine = |key| Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
    let pay = |tokens| Event::Transaction(Transaction::new(&bank, bob, tokens, seed));
    let bind = || UdpSocket::bind("127.0.0.1:0").unwrap();
    let wait = |what: &str, is_done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !is_done() {
            assert!(start.elapsed() < Duration::from_secs(60), "waited too long: {}", what);
            sleep(Duration::from_millis(20));
        }
    };

    // Four machines run, and each only knows the one before it.
    let sockets: Vec<UdpSocket> = (0..4).map(|_| bind()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(400));
    let mut nodes: Vec<Node> = keys.iter().zip(sockets).enumerate().map(|(i, (key, socket))| {
        let known = &addrs[i.saturating_sub(1)..i];
        Node::start(new_machine(key.keypair()), socket, known, clock).unwrap()
    }).collect();
    let has = |node: &Node, tokens| node.look(|machine| machine.balance(&bob)) == tokens;
    wait("the four find each other", &|| nodes.iter().all(|node| node.others().len() == 3));
    assert!(nodes[2].submit(pay(100)));
    wait("everyone has the first payment", &|| nodes.iter().all(|node| has(node, 100)));

    // A stranger comes later. It has no stake, and knows one address. It finds the other three, and
    // everything that happened before it came.
    let late = Node::start(new_machine(KeyPair::new()), bind(), &addrs[..1], clock).unwrap();
    wait("the stranger finds everyone", &|| late.others().len() == 4);
    wait("it has what it missed", &|| has(&late, 100));
    wait("they all know the stranger", &|| {
        nodes.iter().all(|node| node.others().contains(&late.addr()))
    });

    // The one that let it in is switched off. The stranger doesn't need it any more, and a wallet
    // that only talks to the stranger's machine can pay and get its proof there.
    nodes.remove(0).stop();
    let mut wallet = Wallet::new(mint.keypair(), seed, stakes.clone(), &[late.addr()]).unwrap();
    assert_eq!(wallet.hand_to_one(Duration::from_secs(60)), Some(late.addr()));
    assert!(wallet.prove(&wallet.pay(bob, 20), Duration::from_secs(60)).is_some());
    wait("the others have it", &|| nodes.iter().chain(Some(&late)).all(|node| has(node, 120)));

    let theirs = nodes.pop().unwrap().stop();
    let machine = late.stop();
    let same = machine.history().iter().zip(theirs.history()).take_while(|(a, b)| a == b).count();
    assert!(same >= machine.certain().unwrap().slot as usize);
    assert!(theirs.history().iter().flat_map(|entry| &entry.events).count() >= 2);
}

#[test]
fn a_made_up_history_is_found_out() {
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let (bob, thief) = (KeyPair::new().pubkey(), KeyPair::new());
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let new_machine = |key| Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
    let pay = |to, tokens| Event::Transaction(Transaction::new(&bank, to, tokens, seed));
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, seed).unwrap(), 50);
    let leader = |turn| {
        let leader = rules.schedule.leader(turn);
        keys.iter().find(|key| key.pubkey() == leader).unwrap().keypair()
    };
    let hear = |machine: &mut Machine, turn: &Turn, key: &KeyPair| {
        for piece in turn.cut(key).unwrap() {
            machine.receive(Message::Piece(piece), 9);
        }
        machine.take_findings()
    };

    // A thief writes a turn in which it gets everything, but it never was its turn.
    let mut new = new_machine(KeyPair::new());
    let good = rules.write(&opening, &leader(0), 0, vec![pay(thief.pubkey(), 900)]).unwrap();
    let stolen = Turn::new(&thief, 0, good.after, good.entries.clone());
    let findings = hear(&mut new, &stolen, &thief);
    assert!(findings.len() > 0 && findings.iter().all(|f| *f == Finding::NotSigned { turn: 0 }));
    assert!(findings[0].blames_sender());

    // Whoever really has the turn can break the rules too. That says nothing about who passed it on.
    let me = leader(0).pubkey();
    let mut hurried = good.entries.clone();
    hurried[0].id = hash(b"no work at all");
    let hurried = Turn::new(&leader(0), 0, good.after, hurried);
    let why = Some(TurnError::BadHistory);
    let findings = hear(&mut new, &hurried, &leader(0));
    assert_eq!(findings, vec![Finding::BadTurn { turn: 0, leader: me, why }]);
    let greedy = rules.write(&opening, &leader(0), 0, vec![pay(thief.pubkey(), 5_000)]).unwrap();
    let findings = hear(&mut new, &greedy, &leader(0));
    assert!(findings.contains(&Finding::Impossible { turn: 0, leader: me }), "{:?}", findings);
    assert!(!findings.iter().any(|finding| finding.blames_sender()));
    assert!(new.history() == &opening[..] && new.balance(&thief.pubkey()) == 0);

    // One with a stake leaves the others out, and writes a history all alone. No rule is broken in
    // there, so a new machine that hears nothing else follows it. But only one of four voted for it.
    // So the new machine shows it to nobody who asks.
    let mut liar = vec![new_machine(keys[3].keypair())];
    let mut real: Vec<Machine> = (0..3).map(|i| new_machine(keys[i].keypair())).collect();
    let message = real[0].submit(pay(bob, 100)).unwrap();
    deliver(&mut real, vec![message], 0);
    let own = (0..).filter(|turn| rules.schedule.leader(*turn) == keys[3].pubkey()).nth(3).unwrap();
    let mut new = vec![new_machine(KeyPair::new())];
    for now in 0..own + 1 {
        play(&mut real, now);
        let lies = play(&mut liar, now);
        deliver(&mut new, lies, now);
    }
    assert!(new[0].history() == liar[0].history() && new[0].history().len() > 5);
    assert!(new[0].certain().is_none() && new[0].page(None).is_none());
    assert_eq!(new[0].take_findings(), vec![]);
    // Then it hears the others, and goes over to what they voted for.
    real.extend(new);
    for now in own + 1..own + 12 {
        play(&mut real, now);
    }
    let findings = real[3].take_findings();
    assert_eq!(findings, vec![Finding::Left { turns: 4 }]);
    println!("{}", finding::explain(&None, &findings[0]));
    assert!(real[3].history() == real[0].history() && real[3].balance(&bob) == 100);
    assert!(real[3].certain().is_some());

    // Somebody changes a real vote. The one who sent that is asked last for a while.
    let mut vote = real[0].certain().unwrap().clone();
    vote.slot += 50;
    real[3].receive(Message::Pledge(vote.clone()), own + 60);
    let findings = real[3].take_findings();
    assert_eq!(findings, vec![Finding::NotVoted { voter: vote.voter }]);
    let at = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
    let mut list = real[3].neighbours(at(1), &[at(2), at(3)], 0);
    list.blame(&at(2), 10);
    assert_eq!((list.to_ask(11), list.all().len()), (vec![at(3)], 2));
    list.blame(&at(3), 11);
    assert_eq!(list.to_ask(11), vec![at(2), at(3)]);
    assert_eq!(list.to_ask(110), vec![at(2)]);
}

#[test]
fn a_new_machine_gets_past_a_liar_at_the_door() {
    let mint = Mint::new(1_000);
    let (seed, opening, bank) = (mint.seed(), mint.create_entries(), mint.keypair());
    let bob = KeyPair::new().pubkey();
    let keys: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let new_machine = |key| Machine::new(key, &opening, &seed, &stakes, 50).unwrap();
    let bind = || UdpSocket::bind("127.0.0.1:0").unwrap();
    let sockets: Vec<UdpSocket> = (0..4).map(|_| bind()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(400));
    let nodes: Vec<Node> = keys.iter().zip(sockets).map(|(key, socket)| {
        Node::start(new_machine(key.keypair()), socket, &addrs, clock).unwrap()
    }).collect();
    assert!(nodes[0].submit(Event::Transaction(Transaction::new(&bank, bob, 100, seed))));

    // The liar answers like a machine should, and sends turns where it gets all the money. It says
    // that all four have voted for them.
    let door = bind();
    let liar = door.local_addr().unwrap();
    door.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let is_over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let thread = {
        let (key, is_over) = (KeyPair::new(), is_over.clone());
        let theft = Event::Transaction(Transaction::new(&bank, key.pubkey(), 900, seed));
        let entry = Entry { num_hashes: 50, id: next_hash(&opening[1].id, 50, &[theft.clone()]), events: vec![theft] };
        let turn = Turn::new(&key, 0, opening[1].id, vec![entry.clone()]);
        let mut lies: Vec<Message> =
            turn.cut(&key).unwrap().into_iter().map(Message::Piece).collect();
        let history = [&opening[..], &[entry]].concat();
        for other in &keys {
            let mut vote = SignedVote::new(&mut Tower::new(seed, 50), &key, &history).unwrap();
            vote.voter = other.pubkey();
            lies.push(Message::Vote(vote));
        }
        std::thread::spawn(move || {
            let mut buffer = vec![0; 65_536];
            while !is_over.load(std::sync::atomic::Ordering::Relaxed) {
                let (len, from) = match door.recv_from(&mut buffer) {
                    Ok(received) => received,
                    Err(_) => continue,
                };
                let mut say = |message: &Message| {
                    door.send_to(&serialize(message).unwrap(), from).unwrap();
                };
                match deserialize(&buffer[..len]) {
                    Ok(Message::Knock(_, None)) => say(&Message::Token(hash(b"come in"))),
                    Ok(Message::Knock(..)) => {
                        say(&Message::Welcome(vec![]));
                        lies.iter().for_each(&mut say);
                    }
                    Ok(Message::Ask(_)) => lies.iter().for_each(&mut say),
                    _ => {}
                }
            }
        })
    };

    // The new machine goes to the liar's door. It also knows one good address.
    let new = Node::start(new_machine(KeyPair::new()), bind(), &[liar, addrs[0]], clock).unwrap();
    let (start, mut found) = (Instant::now(), vec![]);
    let has_all = |new: &Node| new.look(|machine| {
        machine.balance(&bob) == 100 && machine.certain().map_or(false, |vote| machine.history().iter().any(|entry| entry.id == vote.id))
    });
    while found.len() < 2 || !has_all(&new) {
        assert!(start.elapsed() < Duration::from_secs(60), "only this after a minute: {:?}", found);
        found.extend(new.take_findings());
        sleep(Duration::from_millis(20));
    }
    for (from, finding) in &found {
        println!("{}", finding::explain(from, finding));
        assert_eq!(*from, Some(liar));
    }
    assert!(found.iter().any(|(_, finding)| *finding == Finding::NotSigned { turn: 0 }));
    assert!(found.iter().any(|(_, finding)| matches!(finding, Finding::NotVoted { .. })));
    // It says each thing once, however often the liar repeats it.
    assert_eq!(found.len(), 2);
    is_over.store(true, std::sync::atomic::Ordering::Relaxed);
    thread.join().unwrap();
    new.stop();
    nodes.into_iter().for_each(|node| {
        // The others never heard from the liar, so they have nothing to say.
        assert!(!node.take_findings().iter().any(|(from, _)| from.is_some()));
        node.stop();
    });
}

#[test]
fn a_machine_can_move_to_another_address() {
    let folder = std::env::temp_dir().join(format!("loomi-move-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |name: &str| folder.join(name);
    let names = ["ann", "ben", "cat", "dan"];
    let first_port = 10_000 + ((std::process::id() + 4_000) % 9_000) as u16;
    let addrs = (first_port..20_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(5).collect();
    let says = |words: &[&str]| {
        let words: Vec<String> = words.iter().map(|word| {
            if names.contains(word) { home(word).to_str().unwrap().to_string() } else { word.to_string() }
        }).collect();
        machine_says(&words.iter().map(|word| word.as_ref()).collect::<Vec<_>>())
    };
    for (name, addr) in names.iter().zip(&addrs) {
        assert!(says(&["new", name, &addr.to_string()]).0);
    }
    let cards: Vec<_> = names.iter().map(|name| home(name).join("card")).collect();
    let (paper, bank) = (home("invitation"), home("bank"));
    assert!(open_a_network(&paper, &bank, "1000", &cards, "otter").0);
    let run = |name: &str, said: &str| OnItsOwn::start(&home(name), home(said));
    let mut machines: HashMap<&str, OnItsOwn> = names.iter().map(|name| {
        assert!(says(&["join", name, paper.to_str().unwrap()]).0);
        (*name, run(name, &format!("said-{}", name)))
    }).collect();
    machines["dan"].wait_until_it_says("settled up to turn");

    // Dan's machine is switched off and gets another address. Somebody else has the old one now.
    let (old, new) = (addrs[3], addrs[4].to_string());
    drop(machines.remove("dan"));
    let (is_done, text) = says(&["move", "dan", "0.0.0.0:4000"]);
    assert!(!is_done && text.contains("can't reach"), "{}", text);
    let (is_done, text) = says(&["move", "dan", &new]);
    assert!(is_done && text.contains(&format!("was at {}, and is at {}", old, new)), "{}", text);
    let stranger = UdpSocket::bind(old).unwrap();
    stranger.set_nonblocking(true).unwrap();
    machines.insert("dan", run("dan", "said-dan-again"));
    let moved = format!("the machine at {} moved to {}", old, new);
    for name in &["ann", "ben", "cat"] {
        machines[name].wait_until_it_says(&moved);
    }

    // Ben starts again. His invitation still has the old address, but he finds dan.
    drop(machines.remove("ben"));
    machines.insert("ben", run("ben", "said-ben-again"));
    machines["ben"].wait_until_it_says(&moved);
    // Whoever has the old address now gets nothing from any of them.
    sleep(Duration::from_millis(500));
    while stranger.recv_from(&mut [0; 2_048]).is_ok() {}
    sleep(Duration::from_millis(2_500));
    assert_eq!(heard_from_strangers(&stranger, &[]), vec![]);

    // Without cat it takes all three of the others to settle anything, so dan has to be with them.
    drop(machines.remove("cat"));
    let owner = key_file::open_locked(&bank, "otter").unwrap();
    let network = Invitation::read(&paper).unwrap().network;
    let bank = Wallet::new(owner, network.seed, network.stakes(), &addrs[4..]).unwrap();
    let paid = bank.pay(KeyPair::new().pubkey(), 5);
    assert!(bank.prove(&paid, Duration::from_secs(60)).is_some());
    drop(machines);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_that_moves_right_after_it_started_is_found() {
    // The others go by the number on its card, which is the turn in which it was switched on. If it
    // is on again in the same turn, but somewhere else, they can't tell which card is newer.
    let folder = std::env::temp_dir().join(format!("loomi-quick-{}", std::process::id()));
    let (old, new) = (SocketAddr::from(([127, 0, 0, 1], 4_001)), SocketAddr::from(([127, 0, 0, 1], 4_002)));
    let mut home = Home::create(&folder, old).unwrap();
    let cards = vec![home.card().clone()];
    let invitation = Invitation::open(&KeyPair::new(), 1_000, cards).unwrap();
    home.join(&invitation).unwrap();
    let key = key_file::open(&folder.join("key")).unwrap();
    let network = hash(b"some network");
    let first = invitation.clock().turn().unwrap();
    let before = SignedCard::new(&key, &network, old, first);
    home.move_to(new).unwrap();
    let after = SignedCard::new(&key, &network, new, invitation.clock().turn().unwrap());
    assert!(after.number > before.number, "nobody would believe that it moved");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_notices_who_is_gone_and_who_moved() {
    let mint = Mint::new(1_000);
    let opening = mint.create_entries();
    let network = opening[1].id;
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let at = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
    let machine = Machine::new(keys[0].keypair(), &opening, &mint.seed(), &stakes, 50).unwrap();
    let mut list = machine.neighbours(at(1), &[at(2), at(3)], 0);
    list.expect(keys[1].pubkey(), &at(2));
    list.expect(keys[2].pubkey(), &at(3));
    let knock = |list: &mut solana::neighbours::Neighbours, key: &KeyPair, port, number, now| {
        let card = SignedCard::new(key, &network, at(port), number);
        let token = match list.receive(Message::Knock(card.clone(), None), at(port), now).pop() {
            Some((Message::Token(token), _)) => token,
            other => panic!("{:?}", other),
        };
        list.receive(Message::Knock(card, Some(token)), at(port), now)
    };
    let (one, two, guest) = (keys[1].keypair(), keys[2].keypair(), KeyPair::new());

    // Everyone is there, and that is no news.
    knock(&mut list, &one, 2, 0, 1);
    knock(&mut list, &two, 3, 0, 1);
    knock(&mut list, &guest, 50, 0, 1);
    list.take_turn(1);
    assert_eq!((list.take_news(), list.all().len()), (vec![], 3));

    // One stops answering, and comes back later. Nobody talks about the guest.
    knock(&mut list, &two, 3, 0, GONE);
    list.take_turn(GONE + 2);
    assert_eq!(list.take_news(), vec![News::Gone { address: at(2) }]);
    list.take_turn(GONE + 3);
    assert_eq!((list.take_news(), list.all()), (vec![], vec![at(2), at(3)]));
    knock(&mut list, &one, 2, GONE + 5, GONE + 5);
    assert_eq!(list.take_news(), vec![News::Back { address: at(2) }]);

    // The other two change places. Each is found by its key, and nobody is there twice.
    knock(&mut list, &one, 4, GONE + 6, GONE + 6);
    knock(&mut list, &two, 2, GONE + 7, GONE + 7);
    knock(&mut list, &one, 3, GONE + 8, GONE + 8);
    assert_eq!(list.take_news(), vec![
        News::Moved { from: at(2), to: at(4) },
        News::Moved { from: at(3), to: at(2) },
        News::Moved { from: at(4), to: at(3) },
    ]);
    assert_eq!(list.members(), vec![at(3), at(2)]);

    // Nobody else can move a machine, not even with a card that was real once.
    let old = SignedCard::new(&one, &network, at(2), 0);
    list.take_turn(GONE + 20);
    list.receive(Message::Token(hash(b"token")), at(2), GONE + 20);
    let forged = SignedCard { key: one.pubkey(), ..SignedCard::new(&guest, &network, at(9), 9_999) };
    list.receive(Message::Welcome(vec![old, forged]), at(2), GONE + 20);
    assert_eq!((list.take_news(), list.members()), (vec![], vec![at(3), at(2)]));
}

#[test]
fn a_stranger_gets_past_a_liar_and_pays_in_private() {
    let demo = Command::new(env!("CARGO_BIN_EXE_join-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order. What the machine says about the liar can come in any order.
    let mut rest = &text[..];
    for line in &[
        "ann, ben, cat and dan have a network",
        "machine join eve 127.0.0.1:",
        "this is what her machine says",
        "is in the network with this name",
        "it has no stake",
        "her machine checked everything from the first turn on. it has the same ",
        "in those the liar has 0",
        "in secret: 50",
        "wallet pay eve-wallet eve hidden-",
        "you paid 12 threads in secret",
        "eve has 38 left. the baker looks through ann's machine, and finds 12",
        "neither eve nor the baker is anywhere in the ledger",
        "says that it is good. one of this network says that it is worth nothing",
        "nobody has written it down. the liar still has 0",
        "what this doesn't do",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    let door = text.split("machine join eve ").nth(1).unwrap().split(' ').next().unwrap();
    for lie in &["something that should be turn", "a vote in the name of"] {
        assert!(text.contains(&format!("the machine at {} sent {}", door, lie)), "{}", text);
    }
}

#[test]
fn a_payment_is_for_one_network_and_runs_out() {
    // The same person has all the money in two networks, and the same machine has the stake in both.
    let (bank, bob) = (KeyPair::new(), KeyPair::new().pubkey());
    let pkcs8 = Mint::new(10);
    let stakes: HashMap<_, _> = vec![(pkcs8.pubkey(), 10)].into_iter().collect();
    let networks: Vec<Network> = (0..2).map(|_| Network::open(&bank, 1_000, &stakes)).collect();
    let mut one = networks[0].machine(pkcs8.keypair()).unwrap();
    let mut two = networks[1].machine(pkcs8.keypair()).unwrap();
    let stamps: Vec<Stamps> =
        networks.iter().map(|network| Stamps::new(&network.seed, &stakes)).collect();
    let pay = |id: Hash| Event::Transaction(Transaction::new(&bank, bob, 10, id));
    let hide = |id: Hash| {
        let (coin, note) = CoinNote::new(&ReceiverKeys::new().address(), 10).unwrap();
        Event::HiddenDeposit(HiddenDeposit::with_note(&bank, &coin, Some(note), id))
    };

    // What is good in one is nothing in the other, open or hidden. Nor is anything without a stamp.
    for event in &[pay(stamps[0].make(0)), hide(stamps[0].make(0))] {
        assert!(two.submit(event.clone()).is_none() && two.hand_on(event.clone(), true, 0).is_empty());
        assert!(one.submit(event.clone()).is_some());
    }
    assert!(one.submit(pay(networks[0].seed)).is_none() && one.submit(pay(hash(b"any"))).is_none());
    one.take_turn(0);
    assert_eq!((one.balance(&bob), one.hidden_total(), two.balance(&bob)), (10, 10, 0));
    // With other stakes it is another network, although it starts in the same way.
    let mut others = stakes.clone();
    others.insert(KeyPair::new().pubkey(), 1);
    assert!(Stamps::new(&networks[0].seed, &others) != stamps[0]);

    // Two payments that are the same get different stamps, but both show the same time. It says no
    // more than the period, so it doesn't tell when exactly somebody paid.
    let (first, last) = (stamps[0].make(PERIOD), stamps[0].make(2 * PERIOD - 1));
    assert!(first != last && first[..20] == last[..20]);
    assert_eq!(last_turn(&first), 3 * PERIOD - 1);
    for (turn, is_good) in vec![(PERIOD - 1, false), (PERIOD, true), (3 * PERIOD - 1, true), (3 * PERIOD, false)] {
        assert_eq!(stamps[0].allows(&pay(first), turn), is_good, "turn {}", turn);
    }

    // One was handed in, and nobody got to write it down in time. It never happens after that.
    let late = pay(stamps[0].make(1));
    assert!(one.submit(late.clone()).is_some());
    one.take_turn(2 * PERIOD);
    assert_eq!(one.balance(&bob), 10);
    assert!(one.submit(late.clone()).is_none());
    // A leader who writes it anyway breaks the rules, and so does one who writes it too early.
    let rules = TurnRules::new(LeaderSchedule::new(&stakes, networks[0].seed).unwrap(), 1_000);
    for (event, number) in vec![(late, 2 * PERIOD), (pay(first), 5)] {
        let key = pkcs8.keypair();
        let turn = rules.write(&networks[0].opening, &key, number, vec![event]).unwrap();
        let mut reader = networks[0].machine(KeyPair::new()).unwrap();
        for piece in turn.cut(&key).unwrap() {
            reader.receive(Message::Piece(piece), number);
        }
        let why = Some(TurnError::NotNow);
        let leader = key.pubkey();
        assert_eq!(reader.take_findings(), vec![Finding::BadTurn { turn: number, leader, why }]);
        assert_eq!(reader.history().len(), 2);
    }
}

#[test]
fn everything_costs_a_little_and_a_flood_runs_out_of_money() {
    let (bank, flooder, bob) = (KeyPair::new(), KeyPair::new(), KeyPair::new().pubkey());
    let machine_key = Mint::new(10);
    let stakes: HashMap<_, _> = vec![(machine_key.pubkey(), 10)].into_iter().collect();
    let network = Network::open_with_price(&bank, 10_000, &stakes, 3);
    let mut machine = network.machine(machine_key.keypair()).unwrap();
    let stamps = Stamps::new(&network.seed, &stakes);
    let id = || stamps.make(0);
    let pay = |from: &KeyPair, to, tokens| Event::Transaction(Transaction::new(from, to, tokens, id()));
    let written = |machine: &Machine, event: &Event| {
        machine.history().iter().any(|entry| entry.events.contains(event))
    };

    // The bank hides 100 for ann in each of 8 coins, and gives the flooder 40 in the open.
    let nobody = [SocketAddr::from(([127, 0, 0, 1], 9))];
    let ann_key = KeyPair::new();
    let (ann, ann_open) = (ReceiverKeys::from_keypair(&ann_key), ann_key.pubkey());
    let mut wallet = Wallet::new(ann_key, network.seed, stakes.clone(), &nobody).unwrap();
    wallet.only_sign();
    for _ in 0..8 {
        let (coin, note) = CoinNote::new(&ann.address(), 100).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), id());
        machine.submit(Event::HiddenDeposit(deposit)).unwrap();
    }
    machine.submit(pay(&bank, flooder.pubkey(), 40)).unwrap();
    machine.take_turn(0);
    // Nine things were written, and each cost 3 on top of what was given away.
    assert_eq!(machine.balance(&bank.pubkey()), 10_000 - 800 - 40 - 9 * 3);
    assert_eq!((machine.hidden_total(), machine.balance(&flooder.pubkey())), (800, 40));

    // The flooder wants to fill the turns with payments to itself. Its money lasts for 13.
    let flood: Vec<Event> = (0..200).map(|_| pay(&flooder, flooder.pubkey(), 0)).collect();
    for event in &flood {
        machine.submit(event.clone());
    }
    // In the middle of that, ann pays bob in secret. She pays the same 3, out of hidden money.
    let coins = |machine: &Machine| Purse::new(machine.history(), &ann_open, &ann);
    let purse = coins(&machine);
    assert_eq!((purse.total(), purse.price()), (800, 3));
    let bobs = ReceiverKeys::new();
    let secret = wallet.pay_hidden(&purse, &bobs.address(), 30).unwrap();
    let (picked, fee) = purse.pick_with_fee(30, 2).unwrap();
    assert_eq!((picked.len(), fee), (1, 3));
    let build = |fee, change| {
        let (to, last_id) = ([(ann.address(), change), (bobs.address(), 30)], id());
        let payment = RingPayment::with_fee(&picked, &to, None, fee, &last_id)?;
        Some(Event::RingPayment { payment, last_id })
    };
    // Nobody can pay less, or pay more to stand out or to get ahead. And nobody can take the fee
    // out of a payment that was made already, or say it is free.
    let mut changed = secret.clone();
    if let Event::RingPayment { ref mut payment, .. } = changed {
        payment.fee = 0;
    }
    assert!(!changed.verify() && secret.verify());
    for (i, &(fee, change)) in [(0, 70), (2, 68), (50, 20)].iter().enumerate() {
        let odd = build(fee, change).unwrap();
        assert!(odd.verify());
        machine.submit(odd.clone());
        machine.take_turn(1 + i as u64);
        assert!(!written(&machine, &odd));
    }
    // The fee has to come from somewhere.
    assert!(build(3, 70).is_none());
    machine.submit(secret.clone()).unwrap();
    machine.take_turn(4);
    assert!(written(&machine, &secret));
    assert_eq!(flood.iter().filter(|event| written(&machine, event)).count(), 13);
    assert_eq!(machine.balance(&flooder.pubkey()), 1);
    assert_eq!((coins(&machine).total(), machine.hidden_total()), (767, 797));
    assert_eq!(Purse::new(machine.history(), &bob, &bobs).total(), 30);

    // Something that makes more work costs more, and it doesn't matter if it is secret or not. A
    // payment to ten people at once is five times as big.
    let coins_now = coins(&machine);
    let (picked, fee) = coins_now.pick_with_fee(10, 10).unwrap();
    assert_eq!((picked.len(), fee), (1, 5 * 3));
    let mut to: Vec<_> = (0..9).map(|_| (bobs.address(), 1)).collect();
    to.push((ann.address(), 100 - 15 - 9));
    let last_id = id();
    let payment = RingPayment::with_fee(&picked, &to, None, fee, &last_id).unwrap();
    machine.submit(Event::RingPayment { payment, last_id }).unwrap();
    machine.take_turn(5);
    assert_eq!((coins(&machine).total(), machine.hidden_total()), (743, 782));
    let words = vec![Value::Person(bob); 150];
    let program = Transaction::new(&bank, bob, 0, id()).sig;
    let long = Transaction::new_program_call(&bank, program, 0, words, id());
    assert_eq!(fee::steps(&Event::Transaction(long)), Some(2));
    assert_eq!((fee::steps(&secret), fee::steps(&flood[0])), (Some(1), Some(1)));
    // It counts the coins that a payment uses too. And a coin of 100 can't pay 98 and the fee.
    let ways: Vec<_> = [250, 98].iter()
        .map(|tokens| coins_now.pick_with_fee(*tokens, 2).unwrap())
        .map(|(picked, fee)| (picked.len(), fee))
        .collect();
    assert_eq!(ways, vec![(3, 6), (2, 3)]);
    assert!(coins_now.pick_with_fee(767, 2).is_none());

    // Whoever reads this history from the start gets the same, and no money is missing. What was
    // paid for all this belongs to nobody now.
    let reader = Accountant::replay(machine.history(), &network.seed, None).unwrap();
    assert_eq!((reader.price(), reader.burned()), (3, 3 * (9 + 13 + 1 + 5)));
    let open: i64 = reader.balances.values().sum();
    assert_eq!(open as u64 + reader.hidden_total + reader.burned(), 10_000);
    let known = explain_to_stranger(machine.history(), &network.seed).join("\n");
    assert!(known.contains("the new coins hold 97 threads at most together"), "{}", known);

    // The price is in the opening, so it is part of what makes this network this one. A leader
    // can't make up another one later, and nobody can write the opening without it.
    let mut free = network.clone();
    free.opening[1] = create_entry(&free.opening[0].id, 0, free.opening[1].events[..1].to_vec());
    assert!(free.opening[1].id != network.opening[1].id);
    let mut history = network.opening.clone();
    history.push(create_entry(&history[1].id, 0, vec![Event::Price(1)]));
    assert!(Accountant::replay(&history, &network.seed, None).is_err());
    let mut nothing = network.opening.clone();
    nothing[1] = create_entry(&nothing[0].id, 0, vec![nothing[1].events[0].clone(), Event::Price(0)]);
    assert!(Accountant::replay(&nothing, &network.seed, None).is_err());
}

#[test]
fn a_flood_makes_everything_cost_a_little_more_until_it_is_over() {
    let (bank, ann_key, me) = (KeyPair::new(), KeyPair::new(), Mint::new(10));
    let stakes: HashMap<_, _> = vec![(me.pubkey(), 10)].into_iter().collect();
    // Here the price can change every 10 turns, so that this doesn't take forever.
    let network = Network::open_with_period(&bank, 1_000_000, &stakes, 80, 10);
    let mut machine = network.machine(me.keypair()).unwrap();
    let mut reader = network.machine(KeyPair::new()).unwrap();
    let mut late = network.machine(KeyPair::new()).unwrap();
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let pay = |turn| {
        let to_self = Transaction::new(&bank, bank.pubkey(), 0, stamps.make(turn));
        Event::Transaction(to_self)
    };
    let written = |machine: &Machine, event: &Event| {
        machine.history().iter().any(|entry| entry.events.contains(event))
    };
    // Whatever it says about its turn, the reader hears.
    fn take_turn(machine: &mut Machine, reader: &mut Machine, turn: u64) {
        for message in machine.take_turn(turn) {
            reader.receive(message, turn);
        }
        assert_eq!(machine.history().len(), reader.history().len());
    }

    let nobody = [SocketAddr::from(([127, 0, 0, 1], 9))];
    let (ann, ann_open) = (ReceiverKeys::from_keypair(&ann_key), ann_key.pubkey());
    let mut wallet = Wallet::new(ann_key, network.seed, stakes.clone(), &nobody).unwrap();
    wallet.read_opening(&network.opening);
    wallet.only_sign();
    for _ in 0..8 {
        let (coin, note) = CoinNote::new(&ann.address(), 1_000).unwrap();
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), stamps.make(0));
        machine.submit(Event::HiddenDeposit(deposit)).unwrap();
    }
    // Two people have to agree to this one. The first does it later.
    let (one, two) = (KeyPair::new(), KeyPair::new());
    machine.submit(Event::Transaction(Transaction::new(&bank, one.pubkey(), 500, stamps.make(0))));
    let who = (one.pubkey(), two.pubkey());
    let joint =
        Transaction::new_joint_payment(&bank, who, ann_open, 1, Utc::now(), stamps.make(0));
    machine.submit(Event::Transaction(joint.clone())).unwrap();

    // Then somebody floods the network until the first period is much more than half full.
    let flood: Vec<Event> = (0..3_000).map(|_| pay(0)).collect();
    assert_eq!(machine.submit_all(flood.clone()).len(), flood.len());
    (0..10).for_each(|turn| take_turn(&mut machine, &mut reader, turn));
    assert!(flood.iter().all(|event| written(&machine, event)));

    // Everyone in the next period still knows what they pay. It is the usual price.
    let purse = |machine: &Machine, turn| {
        let mut purse = Purse::new(machine.history(), &ann_open, &ann);
        purse.it_is(turn);
        purse
    };
    let fee = |event: &Event| match *event {
        Event::RingPayment { ref payment, .. } => payment.fee,
        _ => 0,
    };
    let to = ReceiverKeys::new().address();
    wallet.it_is(12);
    let secret = wallet.pay_hidden(&purse(&machine, 12), &to, 10).unwrap();
    assert_eq!((fee(&secret), purse(&machine, 12).price()), (80, 80));
    // It takes this once its clock says that the period has begun.
    take_turn(&mut machine, &mut reader, 11);
    machine.submit(secret.clone()).unwrap();
    take_turn(&mut machine, &mut reader, 12);
    assert!(written(&machine, &secret));

    // After that it is higher, but by no more than an eighth.
    let high = purse(&machine, 20).price();
    assert!(high > 80 && high <= 90, "{}", high);
    // Who signed before that and is only written down now pays what it was then. Who signs now pays the
    // new price, in the open and in secret. Nobody took the turns in between.
    let (early, now) = (pay(12), pay(20));
    let before = machine.balance(&bank.pubkey());
    let sig = Signature::clone_from_slice(one.sign(&joint.sig).as_ref());
    let yes = Event::Signature { from: one.pubkey(), tx_sig: joint.sig, sig };
    wallet.it_is(20);
    let coins = purse(&machine, 20);
    let secret = wallet.pay_hidden(&coins, &to, 10).unwrap();
    assert_eq!((fee(&secret), coins.fee_of(&secret)), (high, high));
    // Somebody who still says the old price in a new payment is refused.
    let (picked, last_id) = (coins.pick_for(&stamps.make(12), 10, 2).unwrap(), stamps.make(20));
    let sum: u64 = picked.0.iter().map(|(coin, _)| coin.tokens).sum();
    let outputs = [(to, 10), (ann.address(), sum - 10 - 80)];
    let payment = RingPayment::with_fee(&picked.0, &outputs, None, 80, &last_id).unwrap();
    let cheap = Event::RingPayment { payment, last_id };
    assert!(cheap.verify());
    take_turn(&mut machine, &mut reader, 20);
    for event in vec![&cheap, &early, &now, &yes, &secret] {
        machine.submit(event.clone()).unwrap();
    }
    take_turn(&mut machine, &mut reader, 21);
    assert!([&early, &now, &yes, &secret].iter().all(|event| written(&machine, event)));
    assert!(!written(&machine, &cheap));
    assert_eq!(before - machine.balance(&bank.pubkey()), 80 + high as i64);
    assert_eq!(machine.balance(&one.pubkey()), 500 - high as i64);

    // A machine that has none of this history can't know the price. It still hands the payment on.
    assert!(!late.hand_on(secret.clone(), true, 20).is_empty());
    assert!(machine.hand_on(cheap, true, 20).is_empty());

    // The next period was nearly empty, so then it is as cheap as at the start, and never cheaper.
    assert_eq!((purse(&machine, 30).price(), purse(&machine, 5_000_000).price()), (80, 80));
    take_turn(&mut machine, &mut reader, 44);
    machine.submit(pay(45)).unwrap();
    take_turn(&mut machine, &mut reader, 45);

    // Everyone who reads this comes to the same, and all the money is still accounted for.
    let copy = Accountant::replay(machine.history(), &network.seed, None).unwrap();
    assert_eq!(copy.burned(), 80 * (8 + 2 + 3_000 + 1 + 1 + 1) + 3 * high);
    assert_eq!(copy.price(), 80);
    for key in vec![bank.pubkey(), one.pubkey(), ann_open] {
        let balance = copy.get_balance(&key).unwrap_or(0);
        assert_eq!((machine.balance(&key), reader.balance(&key)), (balance, balance));
    }
    let open: i64 = copy.balances.values().sum();
    // One token waits for the second signature.
    assert_eq!(open as u64 + 1 + copy.hidden_total + copy.burned(), 1_000_000);

    // How long a period is can only be said in the opening, and it can't be nothing.
    let mut history = network.opening.clone();
    history.push(create_entry(&history[1].id, 0, vec![Event::Period(10)]));
    assert!(Accountant::replay(&history, &network.seed, None).is_err());
    let mut nothing = network.opening.clone();
    let mut events = nothing[1].events.clone();
    events[2] = Event::Period(0);
    nothing[1] = create_entry(&nothing[0].id, 0, events);
    assert!(Accountant::replay(&nothing, &network.seed, None).is_err());
}

#[test]
fn a_program_that_works_longer_costs_more() {
    let (bank, me, poor) = (KeyPair::new(), Mint::new(10), KeyPair::new());
    let stakes: HashMap<_, _> = vec![(me.pubkey(), 10)].into_iter().collect();
    let network = Network::open_with_price(&bank, 10_000, &stakes, 4);
    let mut machine = network.machine(me.keypair()).unwrap();
    let stamps = Stamps::new(&network.seed, &stakes);
    let id = || stamps.make(0);

    // This one counts down from what it is told. That takes 7 steps for each number and 5 more.
    let count = |body: &[Op]| {
        let mut code = vec![Op::Input(0), Op::Store(0), Op::Load(0), Op::JumpIf(5)];
        code.push(Op::Jump(10 + body.len() as u16));
        code.extend(body);
        code.extend(vec![Op::Load(0), Op::Push(Value::Number(1)), Op::Subtract, Op::Store(0)]);
        code.push(Op::Jump(2));
        Transaction::new_program(&bank, code, id())
    };
    // This one also writes a note each time, which every machine has to keep.
    let (zero, one) = (Op::Push(Value::Number(0)), Op::Push(Value::Number(1)));
    let (counter, writer) = (count(&[]), count(&[zero, Op::Load(0), one, Op::Remember]));
    // And this one lets the first one count to 100 three times.
    let ask = vec![Op::Push(Value::Coin(counter.sig)), zero, Op::Input(0), Op::Call(1)];
    let three = [&ask[..], &ask[..], &ask[..]].concat();
    let three = Transaction::new_program(&bank, three, id());

    let mut turn = 0;
    // Hand it in, take a turn, and see what it cost. None if it wasn't written down.
    let mut cost = |machine: &mut Machine, from: &KeyPair, tr: Transaction| {
        let (before, event) = (machine.balance(&from.pubkey()), Event::Transaction(tr));
        machine.submit(event.clone()).unwrap();
        machine.take_turn(turn);
        turn += 1;
        let is_written = machine.history().iter().any(|entry| entry.events.contains(&event));
        let cost = before - machine.balance(&from.pubkey());
        assert!(is_written || cost == 0);
        Some(cost).filter(|_| is_written)
    };
    let (counter_id, writer_id, three_id) = (counter.sig, writer.sig, three.sig);
    for program in vec![counter, writer, three] {
        assert_eq!(cost(&mut machine, &bank, program), Some(4));
    }
    let call = |from, program, n| {
        Transaction::new_program_call(from, program, 0, vec![Value::Number(n)], id())
    };

    // A short run costs no more than any payment. After that, every 250 steps cost once more.
    for (n, expected) in vec![(10, 4), (34, 4), (35, 8), (100, 12), (142, 16)] {
        assert_eq!(cost(&mut machine, &bank, call(&bank, counter_id, n)), Some(expected), "{}", n);
    }
    // One that doesn't stop in time isn't written down, so there is nothing to pay for.
    assert_eq!(cost(&mut machine, &bank, call(&bank, counter_id, 143)), None);
    // 16 notes take only 181 steps, but they count as 50 steps each.
    assert_eq!(cost(&mut machine, &bank, call(&bank, writer_id, 16)), Some(16));
    assert_eq!(cost(&mut machine, &bank, call(&bank, writer_id, 2)), Some(4));
    // Whoever calls a program also pays for the ones that it calls. These are 12 + 3 * 705 steps.
    assert_eq!(cost(&mut machine, &bank, call(&bank, three_id, 100)), Some(4 + 8 * 4));

    // Someone who can pay for the call but not for how long it runs doesn't get it, and nothing is
    // left of it. The money runs out after the last of the three.
    let pay = Transaction::new(&bank, poor.pubkey(), 35, id());
    assert_eq!(cost(&mut machine, &bank, pay), Some(35 + 4));
    let wish = call(&poor, three_id, 100);
    assert_eq!(cost(&mut machine, &poor, wish.clone()), None);
    assert_eq!(machine.balance(&poor.pubkey()), 35);
    let pay = Transaction::new(&bank, poor.pubkey(), 1, id());
    assert_eq!(cost(&mut machine, &bank, pay), Some(1 + 4));
    // The machine tries it again by itself, so this is the same call and not a second one.
    assert_eq!(cost(&mut machine, &poor, wish), Some(36));
    assert_eq!(machine.balance(&poor.pubkey()), 0);

    // It says so in plain words, and whoever reads the history comes to the same amounts.
    let words = explain(machine.history(), &network.seed).join("\n");
    assert!(words.contains("this took 705 steps, so it costs as much as 3 payments"), "{}", words);
    assert!(words.contains("this took 181 steps and 16 notes, so it costs as much as 4 payments"));
    assert!(words.contains("this took 2127 steps, so it costs as much as 9 payments"));
    assert!(!words.contains("this took 75 steps"));
    let copy = Accountant::replay(machine.history(), &network.seed, None).unwrap();
    assert_eq!(copy.get_balance(&bank.pubkey()), Some(machine.balance(&bank.pubkey())));
    let open: i64 = copy.balances.values().sum();
    assert_eq!(open as u64 + copy.burned(), 10_000);

    // In a program book of its own, the one that couldn't pay leaves no trace either.
    let mut book = ProgramBook::default();
    let store = vec![Op::Input(0), Op::Store(0), Op::Input(0), zero, one, Op::Remember];
    book.publish(counter_id, store);
    let (who, input) = (bank.pubkey(), [Value::Number(7)]);
    let result = book.call_if(&counter_id, who, 5, None, 0, &input, &|work| work[0].steps < 6);
    assert_eq!(result, Err(ProgramError::TooExpensive));
    let program = book.get(&counter_id).unwrap();
    assert_eq!((program.held, program.memory[0], program.notes()), (0, Value::Number(0), 0));
}

/// Everyone in `on` lives through this turn, and hears all that the others say.
fn live_through(machines: &mut [Machine], on: &[usize], turn: u64) {
    live_and_listen(machines, on, turn);
}

/// The same, and return who said what.
fn live_and_listen(machines: &mut [Machine], on: &[usize], turn: u64) -> Vec<(usize, Message)> {
    let mut said: Vec<(usize, Message)> = vec![];
    let mut heard = vec![];
    for &i in on {
        said.extend(machines[i].take_turn(turn).into_iter().map(|message| (i, message)));
    }
    while !said.is_empty() {
        let (from, message) = said.remove(0);
        for &i in on.iter().filter(|i| **i != from) {
            let answers = machines[i].receive(message.clone(), turn);
            said.extend(answers.into_iter().map(|message| (i, message)));
        }
        heard.push((from, message));
    }
    heard
}

#[test]
fn machines_put_up_money_and_earn_some_for_being_there() {
    let (bank, dan_mint) = (KeyPair::new(), Mint::new(10));
    let dan = dan_mint.keypair();
    let mints: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let keys: Vec<PublicKey> = mints.iter().map(|mint| mint.pubkey()).collect();
    let (ann, ben, cat) = (keys[0], keys[1], keys[2]);
    let stakes: HashMap<_, _> = vec![(ann, 2_000), (ben, 1_000), (cat, 1_000)].into_iter().collect();
    // Periods of 10 turns, and 401 new tokens to share in each. Nothing costs anything here.
    let network = Network::open_with_stakes(&bank, 10_000, &stakes, 0, 10, 401);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    // Dan has a machine too, and it is off until he needs it.
    machines.push(network.machine(dan_mint.keypair()).unwrap());
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let amounts = |machine: &Machine| -> Vec<i64> {
        keys.iter().map(|key| machine.balance(key)).collect()
    };

    // All are there in the first period. They earn by stake, and only when it is over.
    (0..10).for_each(|turn| live_through(&mut machines, &[0, 1, 2], turn));
    assert_eq!(amounts(&machines[0]), vec![200, 100, 100]);
    assert_eq!(machines[0].stake(&ann), 2_000);

    // Then cat is off, and everyone else has as much as before. Nobody gets her share.
    // Dan, who is new, puts up 300 of the 500 that he has. Ben wants 400 of his back.
    let id = || stamps.make(10);
    live_through(&mut machines, &[0, 1], 10);
    let ben_key = mints[1].keypair();
    for tr in vec![
        Transaction::new(&bank, dan.pubkey(), 500, id()),
        Transaction::new_stake(&dan, 300, id()),
        Transaction::new_stake_withdrawal(&ben_key, 400, id()),
        // He has no more than 600 now, and dan has no more than 200.
        Transaction::new_stake_withdrawal(&ben_key, 601, id()),
        Transaction::new_stake(&dan, 201, id()),
    ] {
        for message in machines[0].submit(Event::Transaction(tr)) {
            machines[1].receive(message, 10);
        }
    }
    (11..20).for_each(|turn| live_through(&mut machines, &[0, 1], turn));
    // If the last turn was cat's, somebody has to make up for it before the period is over. She may
    // have the next one too, and has to catch up first.
    (20..27).for_each(|turn| live_through(&mut machines, &[0, 1, 2], turn));
    assert_eq!(amounts(&machines[0]), vec![400, 200, 100]);
    assert_eq!(machines[0].balance(&dan.pubkey()), 200);
    // Neither counts before the voters have confirmed it in the next period, and then a period more.
    let voters = |machine: &Machine| {
        let count = |key| machine.stake(key);
        (count(&ben), count(&dan.pubkey()))
    };
    assert_eq!(voters(&machines[0]), (1_000, 0));
    // Cat came back and has all of it, and all of them agree.
    (27..39).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    assert_eq!(voters(&machines[0]), (1_000, 0));
    (39..41).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    assert_eq!(voters(&machines[0]), (600, 300));
    for machine in &machines {
        assert_eq!(machine.history().len(), 43);
        assert_eq!((voters(machine), amounts(machine)), (voters(&machines[0]), amounts(&machines[0])));
    }
    let earned = amounts(&machines[0]);
    assert_eq!(earned, vec![800, 400, 300]);

    // Ben's 400 stay locked for 20 periods after that. In all this time nobody is there, so nobody
    // earns anything either.
    live_through(&mut machines, &[0, 1, 2, 3], 229);
    assert_eq!(amounts(&machines[2]), earned);
    live_through(&mut machines, &[0, 1, 2, 3], 239);
    let now = amounts(&machines[2]);
    assert_eq!((now[1], voters(&machines[2])), (400 + 400, (600, 300)));

    // All the money can be found, and there is only as much new money as the machines earned.
    let history = machines[0].history();
    let copy = Accountant::replay(history, &network.seed, None).unwrap();
    assert_eq!(copy.earned() as i64, now.iter().sum::<i64>() - 400);
    let open: i64 = copy.balances.values().sum();
    assert_eq!(copy.staked(), 4_000 + 300 - 400);
    assert_eq!(open as u64 + copy.staked(), 10_000 + 4_000 + copy.earned());

    // Nobody can say twice that they were there, or say it later, or for a turn that isn't here.
    let events = || history.iter().flat_map(|entry| &entry.events);
    let here = |event: &&Event| match **event { Event::Here(_) => true, _ => false };
    let old = events().find(here).unwrap();
    let with = |history: &[Entry], event: &Event| {
        let mut longer = history.to_vec();
        longer.push(create_entry(&history[history.len() - 1].id, 0, vec![event.clone()]));
        Accountant::replay(&longer, &network.seed, None).map(|_| ())
    };
    let place = history.iter().position(|entry| entry.events.contains(old)).unwrap();
    assert_eq!(with(&history[..place], old), Ok(()));
    assert_eq!(with(&history[..place + 1], old), Err(AccountingError::NoNews));
    assert_eq!(with(&history[..12], old), Err(AccountingError::NoNews));
    let mut elsewhere = history[..place].to_vec();
    let payment = Event::Transaction(Transaction::new(&bank, ann, 1, id()));
    elsewhere[2] = create_entry(&elsewhere[1].id, 0, vec![payment]);
    for i in 3..place {
        elsewhere[i] = next_tick(&elsewhere[i - 1].id, 1);
    }
    assert_eq!(with(&elsewhere, old), Err(AccountingError::NoNews));

    // Somebody has to stay, or there would never be another turn. And the opening can't be changed later.
    let sole: HashMap<_, _> = vec![(ann, 2_000)].into_iter().collect();
    let small = Network::open_with_stakes(&bank, 10, &sole, 0, 10, 0);
    let take = |tokens| {
        let tr = Transaction::new_stake_withdrawal(&mints[0].keypair(), tokens, id());
        let mut history = small.opening.clone();
        history.push(create_entry(&history[1].id, 0, vec![Event::Transaction(tr)]));
        Accountant::replay(&history, &small.seed, None).map(|_| ())
    };
    assert_eq!((take(1_999), take(2_000)), (Ok(()), Err(AccountingError::NoSuchStake)));
    let again = Event::FirstStakes { stakes: vec![(ann, 5)], reward: 1 };
    assert_eq!(with(history, &again), Err(AccountingError::BadHistory));
    let words = explain(history, &network.seed).join("\n");
    assert!(words.contains("puts up 300 threads as its stake"), "{}", words);
}

/// Machines whose stakes are in the ledger, in periods of 10 turns.
fn open_with_stakes(bank: &KeyPair, tokens: &[i64]) -> (Network, Vec<Mint>) {
    let mints: Vec<Mint> = tokens.iter().map(|_| Mint::new(10)).collect();
    let stakes = mints.iter().zip(tokens).filter(|(_, tokens)| **tokens > 0);
    let stakes: HashMap<_, _> = stakes.map(|(mint, tokens)| (mint.pubkey(), *tokens)).collect();
    (Network::open_with_stakes(bank, 10_000, &stakes, 0, 10, 0), mints)
}

/// Hand this in at every machine that is on, so whoever is next can write it.
fn hand_to_all(machines: &mut [Machine], on: &[usize], tr: Transaction) {
    for &i in on {
        machines[i].submit(Event::Transaction(tr.clone()));
    }
}

#[test]
fn newcomers_vote_and_those_who_left_do_not() {
    let folder = std::env::temp_dir().join(format!("loomi-voters-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bank = KeyPair::new();
    // Three machines open the network. Dan comes later, and eve only when all of those are gone.
    let (network, mints) = open_with_stakes(&bank, &[1_000, 1_000, 1_000, 0, 0]);
    let keys: Vec<PublicKey> = mints.iter().map(|mint| mint.pubkey()).collect();
    let make = |i: usize| network.machine(mints[i].keypair()).unwrap();
    let mut machines: Vec<Machine> = (0..5).map(make).collect();
    machines[3].keep_ledger(&folder.join("ledger")).unwrap();
    machines[3].keep_promises(&folder.join("promises")).unwrap();
    let stakes = network.stakes();
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let take = |i: usize, turn| {
        Transaction::new_stake_withdrawal(&mints[i].keypair(), 1_000, stamps.make(turn))
    };

    // In the first period dan puts up three times as much as anyone, and ann and ben want to go.
    live_through(&mut machines, &[0, 1, 2, 3], 0);
    let dan = mints[3].keypair();
    let on = [0, 1, 2, 3];
    hand_to_all(&mut machines, &on, Transaction::new(&bank, keys[3], 3_000, stamps.make(0)));
    hand_to_all(&mut machines, &on, Transaction::new_stake(&dan, 3_000, stamps.make(0)));
    hand_to_all(&mut machines, &on, take(0, 0));
    hand_to_all(&mut machines, &on, take(1, 0));
    (1..30).for_each(|turn| live_through(&mut machines, &on, turn));
    // Until then nothing changed about who has a turn. Dan heard everything, but had no say.
    assert_eq!((machines[3].stake(&keys[3]), machines[3].caught().len()), (3_000, 0));
    assert_eq!(machines[3].history().len(), 32);
    let leaders = |turns: std::ops::Range<u64>| -> HashSet<PublicKey> {
        turns.map(|turn| machines[0].leader(turn)).collect()
    };
    assert!(!leaders(0..30).contains(&keys[3]));
    assert_eq!(leaders(30..60), vec![keys[2], keys[3]].into_iter().collect());

    // Now ann and ben can switch off, and the network goes on without them. Cat wants to go too.
    live_through(&mut machines, &on, 30);
    hand_to_all(&mut machines, &[2, 3], take(2, 30));
    (31..65).for_each(|turn| live_through(&mut machines, &[2, 3], turn));
    assert_eq!(machines[3].history().len(), 67);
    let newest = machines[3].certain().unwrap().clone();
    assert!(newest.slot >= 64 && newest.voter == keys[3], "{}", newest.slot);
    assert_eq!(machines[2].certain().map(|vote| vote.id), Some(newest.id));
    let since: HashSet<PublicKey> = (60..65).map(|turn| machines[2].leader(turn)).collect();
    assert_eq!(since, vec![keys[3]].into_iter().collect());

    // Eve only knows how the network opened, and nobody from back then is on. She finds out who
    // counts by reading the history from its start, one period after the other.
    assert_eq!(machines[4].history().len(), 2);
    (65..70).for_each(|turn| live_through(&mut machines, &[3, 4], turn));
    assert!(machines[4].history() == machines[3].history());
    assert_eq!(machines[4].certain().unwrap().id, machines[3].certain().unwrap().id);
    assert!(machines[4].take_findings().is_empty());

    // Ann comes back. She has no turns any more, and what she signs counts for nothing.
    (70..73).for_each(|turn| live_through(&mut machines, &[0, 3, 4], turn));
    assert!(machines[0].history() == machines[3].history());
    assert_eq!(machines[0].leader(73), keys[3]);
    let history = machines[3].history().to_vec();
    let schedule = LeaderSchedule::new(&stakes, network.seed).unwrap();
    let old = (73..).find(|turn| schedule.leader(*turn) == keys[0]).unwrap();
    let rules = TurnRules::new(schedule, network.hashes_per_turn);
    let fake = rules.write(&history, &mints[0].keypair(), old, vec![]).unwrap();
    for piece in fake.cut(&mints[0].keypair()).unwrap() {
        machines[4].receive(Message::Piece(piece), old);
    }
    assert!(machines[4].history() == &history[..]);
    assert!(machines[4].take_findings().contains(&Finding::NotSigned { turn: old }));

    // Dan's machine is switched off, and reads all of that from its own disk again.
    let certain = machines[3].certain().unwrap().id;
    drop(machines);
    let mut again = make(3);
    let reopened = again.keep_ledger(&folder.join("ledger")).unwrap();
    again.keep_promises(&folder.join("promises")).unwrap();
    assert!(again.history() == &history[..]);
    assert_eq!(reopened.settled, Some(72));
    assert_eq!(again.certain().unwrap().id, certain);
    assert_eq!(again.leader(73), keys[3]);
    let mut alone = vec![again];
    live_through(&mut alone, &[0], 73);
    assert_eq!(alone[0].history().len(), history.len() + 1);
    // And everyone may be off for a long time.
    live_through(&mut alone, &[0], 500);
    assert_eq!((alone[0].history().len(), alone[0].certain().unwrap().slot), (503, 501));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn everyone_comes_to_the_same_turn_for_new_rules() {
    let bank = KeyPair::new();
    let (network, mints) = open_with_stakes(&bank, &[1_000; 4]);
    let keys: Vec<PublicKey> = mints.iter().map(|mint| mint.pubkey()).collect();
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let all = [0, 1, 2, 3];
    let said = |machine: &Machine| -> Vec<(PublicKey, u32)> {
        let events = machine.history().iter().flat_map(|entry| &entry.events);
        events.filter_map(|event| match *event {
            Event::Ready(ref ready) => Some((ready.voter, ready.version)),
            _ => None,
        }).collect()
    };
    let known = |machines: &[Machine]| -> Vec<Option<(u64, u32)>> {
        machines.iter().map(Machine::next_version).collect()
    };
    // This program knows more than that by now.
    machines.iter_mut().for_each(|machine| machine.know_version(1));

    // As long as all have the version that the network started with, nobody says a word about it.
    (0..12).for_each(|turn| live_through(&mut machines, &all, turn));
    assert_eq!((said(&machines[0]), machines[0].version_at(11)), (vec![], 1));

    // Two of the four get a new version. Half isn't enough, however long they wait.
    machines[0].know_version(2);
    machines[1].know_version(2);
    (12..45).for_each(|turn| live_through(&mut machines, &all, turn));
    let mut both = said(&machines[3]);
    both.sort();
    let mut expected = vec![(keys[0], 2), (keys[1], 2)];
    expected.sort();
    assert_eq!((both, known(&machines)), (expected, vec![None; 4]));

    // The third one makes it three quarters. In the next period the votes confirm that, and from its end
    // on all of them know the turn, also the one that never got the new version.
    machines[2].know_version(2);
    (45..59).for_each(|turn| live_through(&mut machines, &all, turn));
    assert_eq!(known(&machines), vec![None; 4]);
    (59..61).for_each(|turn| live_through(&mut machines, &all, turn));
    let first = (5 + NOTICE) * 10;
    assert_eq!(known(&machines), vec![Some((first, 2)); 4]);
    for machine in &machines {
        assert_eq!((machine.version_at(first - 1), machine.version_at(first)), (1, 2));
    }
    // Whoever only reads the ledger comes to the same.
    let copy = Accountant::replay(machines[3].history(), &network.seed, None).unwrap();
    assert_eq!(copy.next_version(), Some((first, 2)));
    let words = explain(machines[3].history(), &network.seed).join("\n");
    assert!(words.contains("knows version 2 of the rules now"), "{}", words);

    // It can't be called off any more. One of them goes back to the old version, and the turn stays.
    machines[1].know_version(1);
    (61..first - 1).for_each(|turn| live_through(&mut machines, &all, turn));
    assert_eq!(said(&machines[0]).last(), Some(&(keys[1], 1)));
    assert_eq!(known(&machines), vec![Some((first, 2)); 4]);
    // After the last turn with the old rules there is nothing to come any more.
    live_through(&mut machines, &all, first - 1);
    assert_eq!(known(&machines), vec![None; 4]);
    // The two with the old version get the new one in time. Otherwise they would stop now.
    machines[1].know_version(2);
    machines[3].know_version(2);
    (first..first + 10).for_each(|turn| live_through(&mut machines, &all, turn));
    assert_eq!((machines[0].version_at(first - 1), machines[0].version_at(first)), (1, 2));
    assert!(machines.iter().all(|machine| machine.history() == machines[0].history()));

    // Somebody without a stake has no say, nobody can speak for somebody else, and each says one thing in a
    // period.
    let write = |events: Vec<Event>| {
        let mut history = network.opening.clone();
        let last = history[1].id;
        history.push(Entry { num_hashes: 2, id: next_hash(&last, 2, &events), events });
        Accountant::replay(&history, &network.seed, None).is_ok()
    };
    let ready = |key: &KeyPair, version| Event::Ready(Ready::new(key, version, stamps.make(0)));
    assert!(write(vec![ready(&mints[0].keypair(), 2)]));
    assert!(!write(vec![ready(&bank, 2)]));
    assert!(!write(vec![ready(&mints[0].keypair(), 2), ready(&mints[0].keypair(), 3)]));
    let mut forged = Ready::new(&bank, 2, stamps.make(0));
    forged.voter = keys[0];
    assert!(!Event::Ready(forged).verify());
    // It is for this network only.
    let abroad = Event::Ready(Ready::new(&mints[0].keypair(), 2, hash(b"another network")));
    assert!(!stamps.allows(&abroad, 0) && stamps.allows(&ready(&mints[0].keypair(), 2), 0));
}

#[test]
fn a_machine_with_old_rules_stops_in_time_and_goes_on_later() {
    let folder = std::env::temp_dir().join(format!("loomi-old-rules-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (network, mints) = open_with_stakes(&KeyPair::new(), &[1_000, 1_000, 1_000, 1_000, 0]);
    let make = |i: usize, version| {
        let mut machine = network.machine(mints[i].keypair()).unwrap();
        machine.know_version(version);
        machine
    };
    let reopen = |version| {
        let mut machine = make(3, version);
        machine.keep_ledger(&folder.join("ledger")).unwrap();
        machine.keep_promises(&folder.join("promises")).unwrap();
        machine
    };
    // Three know the new rules from the start, and the fourth only knows the old ones. The fifth has no stake,
    // and is off.
    let mut machines: Vec<Machine> = (0..3).map(|i| make(i, 2)).collect();
    machines.push(reopen(1));
    machines.push(make(4, 1));
    let on = [0, 1, 2, 3];
    let first = (1 + NOTICE) * 10;
    (0..25).for_each(|turn| live_through(&mut machines, &on, turn));
    // All of them can tell their owners long before.
    assert!(machines[..4].iter().all(|machine| machine.settled_change() == Some((first, 2))));
    (25..first).for_each(|turn| live_through(&mut machines, &on, turn));
    assert!(machines[..4].iter().all(|machine| machine.too_old().is_none()));
    let known = machines[3].history().to_vec();
    assert_eq!(known.len() as u64, 2 + first);
    machines[3].take_findings();

    // In the first turn with the new rules it stops, and doesn't say a word more. It accuses nobody.
    let payment = Transaction::new(&mints[0].keypair(), mints[1].pubkey(), 0, network.seed);
    for turn in first..first + 25 {
        assert!(machines[3].take_turn(turn).is_empty());
        assert!(machines[3].submit(Event::Transaction(payment.clone())).is_none());
        live_through(&mut machines, &on, turn);
        assert_eq!(machines[3].too_old(), Some((first, 2)));
    }
    assert!(machines[3].history() == &known[..]);
    assert!(machines[3].take_findings().is_empty() && machines[3].caught().is_empty());
    // The others go on without it, on the history that it helped to make.
    assert!(machines[0].certain().unwrap().slot + 5 > first + 25);
    assert!(machines[0].history().starts_with(&known) && machines[0].caught().is_empty());

    // Only one can use the ledger, so it has to be let go first. Switching it off and on again doesn't
    // help, and changes nothing in there.
    let ledger = fs::read(folder.join("ledger")).unwrap();
    machines[3] = make(3, 1);
    machines[3] = reopen(1);
    (first + 25..first + 28).for_each(|turn| live_through(&mut machines, &on, turn));
    assert_eq!(machines[3].too_old(), Some((first, 2)));
    assert!(machines[3].history() == &known[..]);
    assert!(fs::read(folder.join("ledger")).unwrap() == ledger);

    // With the new version it goes on from its own ledger, gets what it missed, and has its say again. Without
    // it, two of the four couldn't settle anything.
    machines[3] = make(3, 2);
    machines[3] = reopen(2);
    (first + 28..first + 45).for_each(|turn| live_through(&mut machines, &on, turn));
    assert_eq!(machines[3].too_old(), None);
    assert!(machines[3].history() == machines[0].history());
    let mut events = machines[0].history().iter().flat_map(|entry| &entry.events);
    assert!(events.any(|event| match *event {
        Event::Ready(ref ready) => (ready.voter, ready.version) == (mints[3].pubkey(), 2),
        _ => false,
    }));
    (first + 45..first + 70).for_each(|turn| live_through(&mut machines, &[0, 1, 3], turn));
    assert!(machines[3].certain().unwrap().slot + 10 > first + 70);

    // Somebody puts the old version back. The ledger isn't damaged, so it doesn't say that it is. It stops at
    // the same place as before.
    machines[3] = make(3, 1);
    machines[3] = reopen(1);
    assert_eq!(machines[3].too_old(), Some((first, 2)));
    assert!(machines[3].history() == &known[..]);
    machines[3] = make(3, 2);
    machines[3] = reopen(2);

    // The fifth was off all the time, and has the old version. It gets no further than the old rules went.
    let on = [0, 1, 3, 4];
    (first + 70..first + 75).for_each(|turn| live_through(&mut machines, &on, turn));
    assert_eq!(machines[4].too_old(), Some((first, 2)));
    let len = machines[4].history().len();
    assert!(len > 2 && len <= known.len() && known.starts_with(machines[4].history()));
    assert!(machines[4].take_findings().is_empty());
    machines[4] = make(4, 2);
    (first + 75..first + 85).for_each(|turn| live_through(&mut machines, &on, turn));
    assert!(machines[4].history() == machines[0].history());
    fs::remove_dir_all(&folder).unwrap();

    // What it tells its owner.
    let words = versions::explain_change((70, 2), 1);
    assert!(words.contains("turn 70") && words.contains("get the new version before that"), "{}", words);
    let words = versions::explain_change((70, 2), 2);
    assert!(words.contains("this program knows them") && !words.contains("get the new"), "{}", words);
    let words = versions::explain_stop((70, 2), 1);
    assert!(words.contains("turn 70") && words.contains("start it again"), "{}", words);
}

#[test]
fn a_machine_with_old_rules_stops_even_if_everyone_slept_through_the_change() {
    // All are off before the change is certain, and come back when the new rules count already. So the first
    // turn after the gap is the one that tells them. It can be written by somebody else, or it can be the
    // old machine's own.
    for &is_own in &[true, false] {
        let (network, mints) = open_with_stakes(&KeyPair::new(), &[1_000; 4]);
        let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
        let mut machines: Vec<Machine> = mints.iter().map(make).collect();
        machines[..3].iter_mut().for_each(|machine| machine.know_version(2));
        machines[3].know_version(1);
        let (all, first) = ([0, 1, 2, 3], (1 + NOTICE) * 10);
        (0..19).for_each(|turn| live_through(&mut machines, &all, turn));
        assert!(machines.iter().all(|machine| machine.settled_change().is_none()));
        let known = machines[3].history().to_vec();
        assert_eq!(known.len(), 2 + 19);
        machines[3].take_findings();

        let old = mints[3].pubkey();
        let awake = (first + 3..).find(|turn| (machines[0].leader(*turn) == old) == is_own).unwrap();
        (awake..awake + 20).for_each(|turn| live_through(&mut machines, &all, turn));
        assert_eq!(machines[3].too_old(), Some((first, 2)));
        assert!(machines[3].history() == &known[..] && machines[3].take_findings().is_empty());
        assert!(machines[..3].iter().all(|machine| machine.too_old().is_none()));
        assert!(machines[0].history().starts_with(&known));
        assert!(machines[0].certain().unwrap().slot + 5 > awake + 20);
    }
}

#[test]
fn after_the_change_no_payment_shows_which_coin_it_used() {
    let folder = std::env::temp_dir().join(format!("loomi-new-rules-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bank = KeyPair::new();
    let (network, mints) = open_with_stakes(&bank, &[1_000; 4]);
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    let ledger = folder.join("ledger");
    machines[0].keep_ledger(&ledger).unwrap();
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let on = [0, 1, 2, 3];
    // This is the first turn with the new rules. All four machines know them.
    let first = (1 + NOTICE) * 10;

    // Ann has a wallet, and her machine is out of reach. The bank gives her ten coins, one of them of the first
    // kind, without an address.
    let nobody = [SocketAddr::from(([127, 0, 0, 1], 9))];
    let (ann_key, bob) = (KeyPair::new(), ReceiverKeys::new());
    let (ann, ann_open) = (ReceiverKeys::from_keypair(&ann_key), ann_key.pubkey());
    let mut wallet = Wallet::new(ann_key, network.seed, network.stakes(), &nobody).unwrap();
    wallet.learn(&network);
    wallet.only_sign();
    let purse = |machine: &Machine| Purse::new(machine.history(), &ann_open, &ann);
    let hide = |to: &ReceiverKeys, turn| {
        let (coin, note) = CoinNote::new(&to.address(), 100).unwrap();
        let mine = note.open(to, &coin.commitment()).unwrap().0;
        let id = stamps.make(turn);
        (mine, Event::HiddenDeposit(HiddenDeposit::with_note(&bank, &coin, Some(note), id)))
    };
    let mut owned = vec![];
    for _ in 0..9 {
        let (coin, event) = hide(&ann, 0);
        machines[0].submit(event.clone()).unwrap();
        owned.push(coin);
    }
    let bare = |turn| {
        let id = stamps.make(turn);
        let coin = ann.deposit_coin(100, &id);
        (coin.clone(), Event::HiddenDeposit(HiddenDeposit::new(&bank, &coin, id)))
    };
    // Only ann's own deposits are found without a note, so she keeps these in mind.
    let old_coins: Vec<Coin> = (0..2).map(|_| {
        let (coin, event) = bare(0);
        machines[0].submit(event).unwrap();
        coin
    }).collect();
    let named = |coin: &Coin, turn| {
        let id = stamps.make(turn);
        let payment = AddressedPayment::new(&[coin.clone()], &[(bob.address(), 100)], &id).unwrap();
        Event::AddressedPayment { payment, last_id: id }
    };
    let withdraw = |coin: &Coin, turn| {
        let id = stamps.make(turn);
        Event::HiddenWithdrawal(HiddenWithdrawal::new(
            &[coin.clone()], &ann.address(), bank.pubkey(), 40, id).unwrap())
    };
    let first_kind = |coin: &Coin, turn| {
        Event::new_hidden_payment(&[coin.clone()], &[Coin::new(100)], stamps.make(turn)).unwrap()
    };
    live_through(&mut machines, &on, 0);
    (1..first - 1).for_each(|turn| live_through(&mut machines, &on, turn));
    assert_eq!((machines[0].hidden_total(), purse(&machines[0]).total()), (1_100, 900));

    // One turn before the change, a payment may still say which coin it uses.
    let paid = named(&owned[0], first - 1);
    on.iter().for_each(|i| drop(machines[*i].submit(paid.clone())));
    live_through(&mut machines, &on, first - 1);
    let is_there = |machine: &Machine, event: &Event| {
        machine.history().iter().any(|entry| entry.events.contains(event))
    };
    assert!(is_there(&machines[1], &paid));

    // From the next turn on nobody writes down any of the old ways.
    let refused = vec![
        named(&owned[1], first),
        withdraw(&owned[2], first),
        first_kind(&old_coins[0], first),
        bare(first).1,
    ];
    for event in &refused {
        on.iter().for_each(|i| drop(machines[*i].submit(event.clone())));
    }
    (first..first + 5).for_each(|turn| live_through(&mut machines, &on, turn));
    assert!(refused.iter().all(|event| !is_there(&machines[0], event)));
    assert_eq!(machines[0].hidden_total(), 1_100);
    // If a leader did, everybody would refuse its turn. With the old rules it would have been fine.
    let write = |turns: u64, event: &Event| {
        let mut history = machines[0].history()[..2 + turns as usize].to_vec();
        let last = history[history.len() - 1].id;
        let events = vec![event.clone()];
        history.push(Entry { num_hashes: 2, id: next_hash(&last, 2, &events), events });
        Accountant::replay(&history, &network.seed, None).map(|_| ())
    };
    for event in &refused {
        assert_eq!(write(first, event), Err(AccountingError::ShowsTheCoin));
        assert_eq!(write(first - 1, event), Ok(()));
    }

    // No money is lost. Coins from before the change pay as before, in a ring.
    wallet.it_is(first + 5);
    let ring = wallet.pay_hidden(&purse(&machines[0]), &bob.address(), 150).unwrap();
    // One from before there were addresses gets one, and after that it can hide as well.
    let id = stamps.make(first + 5);
    let to = [(ann.address(), 100), (ann.address(), 0)];
    let payment = AddressedPayment::new(&[old_coins[0].clone()], &to, &id).unwrap();
    let moved = Event::AddressedPayment { payment, last_id: id };
    // But not together with a coin that could hide.
    let both = [old_coins[1].clone(), owned[3].clone()];
    let payment = AddressedPayment::new(&both, &[(ann.address(), 200)], &id).unwrap();
    let mixed = Event::AddressedPayment { payment, last_id: id };
    for event in &[&ring, &moved, &mixed] {
        on.iter().for_each(|i| drop(machines[*i].submit((*event).clone())));
    }
    (first + 5..first + 10).for_each(|turn| live_through(&mut machines, &on, turn));
    let machine = &machines[0];
    assert!(is_there(machine, &ring) && is_there(machine, &moved) && !is_there(machine, &mixed));
    assert_eq!((purse(machine).total(), machine.hidden_total()), (900 - 100 - 150 + 100, 1_100));
    let theirs = Purse::new(machine.history(), &bank.pubkey(), &bob);
    assert_eq!(theirs.total(), 250);
    assert!(machines.iter().all(|other| other.history() == machine.history()));

    // Whoever checks the saved ledger with this program sees that all is right. An old program says that
    // it can only check the first part, and doesn't call the rest damaged or wrong.
    let turns = (first + 10) as usize;
    let check = |version| {
        let mut reader = network.machine(KeyPair::new()).unwrap();
        reader.know_version(version);
        reader.check_ledger(&ledger).unwrap()
    };
    let good = check(2);
    assert_eq!((good.is_whole(), good.unknown, good.turns), (true, None, turns));
    let old = check(1);
    assert_eq!((old.unknown, old.turns), (Some((first, 2, 10)), first as usize));
    assert!(old.damage.is_empty() && old.untrue.is_empty() && old.is_whole());
    assert_eq!((old.loose, old.left_out, old.history.len() as u64), (0, 0, first + 2));
    let words = old.explain().join("\n");
    assert!(words.contains("version 2 of the rules counts"), "{}", words);
    assert!(words.contains("check the rest") && !words.contains("this ledger is whole"), "{}", words);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_new_network_opens_with_the_newest_rules() {
    let folder = std::env::temp_dir().join(format!("loomi-newest-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (key, mint) = (Mint::new(1), Mint::new(1));
    let address = SocketAddr::from(([127, 0, 0, 1], 9));
    let cards = vec![Card { key: mint.pubkey(), address }];
    // One has its stakes in the ledger and the other doesn't. That one could never change its rules later.
    let owner = key.keypair();
    let invitations = vec![
        Invitation::open_with_stakes(&owner, 10_000, cards.clone(), 0, 1_000, 10).unwrap(),
        Invitation::open(&owner, 10_000, cards.clone()).unwrap(),
    ];
    let (ann, bob) = (ReceiverKeys::from_keypair(&owner), ReceiverKeys::new());
    for (i, invitation) in invitations.iter().enumerate() {
        let network = &invitation.network;
        let ledger = folder.join(format!("ledger-{}", i));
        let mut machine = network.machine(mint.keypair()).unwrap();
        machine.keep_ledger(&ledger).unwrap();
        assert_eq!((machine.version_at(0), machine.version_at(100_000)), (VERSION, VERSION));
        let id = Stamps::new(&network.seed, &network.stakes()).make(0);

        // Nobody can make a coin that can't hide, not even in the very first turn.
        let bare = HiddenDeposit::new(&owner, &ann.deposit_coin(100, &id), id);
        let mut refused = vec![Event::HiddenDeposit(bare)];
        let mut wallet =
            Wallet::new(key.keypair(), network.seed, network.stakes(), &[address]).unwrap();
        wallet.learn(network);
        wallet.only_sign();
        let hidden: Vec<Event> = (0..9).map(|_| wallet.hide(100)).collect();
        machine.submit(refused[0].clone());
        hidden.iter().for_each(|event| assert!(machine.submit(event.clone()).is_some()));
        machine.take_turn(0);

        // Nobody can pay in a way that names the coin, and the way without that works at once.
        let coins: Vec<Coin> = hidden.iter().map(|event| match *event {
            Event::HiddenDeposit(ref deposit) => {
                deposit.note.as_ref().unwrap().open(&ann, &deposit.coin).unwrap().0
            }
            _ => unreachable!(),
        }).collect();
        let payment = AddressedPayment::new(&coins[..1], &[(bob.address(), 100)], &id).unwrap();
        refused.push(Event::AddressedPayment { payment, last_id: id });
        let me = key.pubkey();
        let taken = HiddenWithdrawal::new(&coins[1..2], &ann.address(), me, 40, id).unwrap();
        refused.push(Event::HiddenWithdrawal(taken));
        refused.push(Event::new_hidden_payment(&coins[2..3], &[Coin::new(100)], id).unwrap());
        let purse = Purse::new(machine.history(), &me, &ann);
        let paid = wallet.pay_hidden(&purse, &bob.address(), 150).unwrap();
        refused.iter().for_each(|event| drop(machine.submit(event.clone())));
        assert!(machine.submit(paid.clone()).is_some());
        (1..5).for_each(|turn| drop(machine.take_turn(turn)));
        let is_there = |event| machine.history().iter().any(|entry| entry.events.contains(event));
        assert!(hidden.iter().all(is_there) && !refused.iter().any(is_there));
        assert_eq!(Purse::new(machine.history(), &me, &bob).total(), 150);
        // If a leader wrote one down anyway, everybody would refuse its turn.
        for event in &refused {
            let mut history = machine.history()[..3].to_vec();
            let (last, events) = (history[2].id, vec![event.clone()]);
            history.push(Entry { num_hashes: 2, id: next_hash(&last, 2, &events), events });
            let result = Accountant::replay(&history, &network.seed, None).map(|_| ());
            assert_eq!(result, Err(AccountingError::ShowsTheCoin));
        }
        // All know these rules, so nobody has to say it, and there is no change to come.
        let mut events = machine.history().iter().flat_map(|entry| &entry.events);
        assert!(!events.any(|event| match *event { Event::Ready(_) => true, _ => false }));
        assert_eq!((machine.next_version(), machine.too_old()), (None, None));
        let words = explain(machine.history(), &network.seed).join("\n");
        let says = format!("version {} of the rules counts here from the first turn on", VERSION);
        assert!(words.contains(&says), "{}", words);

        // A program that only knows the first rules doesn't write or follow a single turn.
        let mut old = network.machine(mint.keypair()).unwrap();
        old.know_version(1);
        assert!(old.take_turn(0).is_empty() && old.submit(paid).is_none());
        assert_eq!((old.too_old(), old.history().len()), (Some((0, VERSION)), 2));
        let mut reader = network.machine(KeyPair::new()).unwrap();
        reader.know_version(1);
        let check_up = reader.check_ledger(&ledger).unwrap();
        assert_eq!((check_up.unknown, check_up.is_whole()), (Some((0, VERSION, 5)), true));

        // Somebody has a network that is newer than this program. It says so before anything else, to a
        // machine and to a wallet, because both read this file.
        let newer = network.clone().with_rules(VERSION + 1);
        assert!(newer.opening[1].id != network.opening[1].id && newer.seed == network.seed);
        let paper = folder.join(format!("newer-{}", i));
        Invitation::new(newer, Duration::from_secs(1), cards.clone()).write(&paper).unwrap();
        let problem = Invitation::read(&paper).unwrap_err().to_string();
        assert!(problem.contains(&format!("version {}", VERSION + 1)) && problem.contains("get the new version"), "{}", problem);
        // Saying the same twice changes nothing.
        assert!(network.clone().with_rules(VERSION) == *network);
    }

    // Only the opening can say it, once, and not if it is the first version anyway.
    let network = &invitations[0].network;
    let opens = |events: Vec<Event>, more: Option<Event>| {
        let mut history = vec![network.opening[0].clone()];
        history.push(create_entry(&history[0].id, 0, events));
        if let Some(event) = more {
            let (last, events) = (history[1].id, vec![event]);
            history.push(Entry { num_hashes: 2, id: next_hash(&last, 2, &events), events });
        }
        Accountant::replay(&history, &network.seed, None).is_ok()
    };
    let good = network.opening[1].events.clone();
    let with = |event| good.iter().cloned().chain(vec![event]).collect::<Vec<_>>();
    assert!(opens(good.clone(), None));
    assert!(!opens(with(Event::Rules(2)), None) && !opens(good.clone(), Some(Event::Rules(2))));
    let first = network.clone().with_rules(1).opening[1].events.clone();
    assert_eq!(first.len() + 1, good.len());
    assert!(opens(first.clone(), None));
    assert!(!opens(first.into_iter().chain(vec![Event::Rules(1)]).collect(), None));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_wallet_gives_an_old_coin_an_address() {
    // Ann hid this money herself, before coins had addresses. No ring can have it, so she couldn't pay
    // with it in private.
    let key = KeyPair::new();
    let ann = ReceiverKeys::from_keypair(&key);
    let mint = Mint::new(10);
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 1_000)].into_iter().collect();
    let network = Network::open_with_stakes(&key, 10_000, &stakes, 0, 10, 0);
    let mut machine = network.machine(mint.keypair()).unwrap();
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    for &tokens in &[70, 30] {
        let id = stamps.make(0);
        let deposit = HiddenDeposit::new(&key, &ann.deposit_coin(tokens, &id), id);
        machine.submit(Event::HiddenDeposit(deposit)).unwrap();
    }
    let first = (1 + NOTICE) * 10;
    (0..first + 1).for_each(|turn| drop(machine.take_turn(turn)));
    assert_eq!(machine.version_at(first), 2);
    let owner = key.pubkey();
    let nobody = [SocketAddr::from(([127, 0, 0, 1], 9))];
    let mut wallet = Wallet::new(key, network.seed, stakes, &nobody).unwrap();
    wallet.learn(&network);
    wallet.only_sign();
    wallet.it_is(first + 1);
    let before = Purse::new(machine.history(), &owner, &ann);
    assert_eq!((before.total(), before.without_address().len(), before.crowd()), (100, 2, 0));

    // Each coin moves on its own, so nobody sees that they belong together.
    let moves = wallet.bring_in(&before);
    assert_eq!(moves.len(), 2);
    moves.iter().for_each(|event| assert!(machine.submit(event.clone()).is_some()));
    machine.take_turn(first + 1);
    let after = Purse::new(machine.history(), &owner, &ann);
    assert_eq!((after.total(), after.without_address().len(), after.crowd()), (100, 0, 4));
    assert!(wallet.bring_in(&after).is_empty());
    assert_eq!(machine.hidden_total(), 100);
}

#[test]
fn a_wallet_with_old_rules_says_so_and_does_not_pay() {
    let folder = std::env::temp_dir().join(format!("loomi-old-wallet-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (paper, file) = (folder.join("invitation"), folder.join("bank"));
    let bank = || key_file::open_or_create_locked(&file, "otter").unwrap();
    let mint = Mint::new(10);
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 1_000)].into_iter().collect();
    let network = Network::open_with_stakes(&bank(), 10_000, &stakes, 0, 10, 0).with_rules(VERSION);
    let patience = Duration::from_secs(20);
    let open = |version, machines: &[SocketAddr]| {
        let mut wallet = Wallet::new(bank(), network.seed, stakes.clone(), machines).unwrap();
        wallet.know_version(version);
        wallet.learn(&network);
        wallet
    };

    // The machine is newer than this program. So the wallet program really is too old here, and nobody has
    // to play that.
    let new = VERSION + 1;
    let first = (1 + NOTICE) * 10;
    let mut machine = network.machine(mint.keypair()).unwrap();
    machine.know_version(new);
    let mut signer = open(new, &[]);
    signer.only_sign();
    (0..9).for_each(|_| drop(machine.submit(signer.hide(100)).unwrap()));
    (0..first).for_each(|turn| drop(machine.take_turn(turn)));
    assert_eq!(machine.version_at(first), new);

    // A turn that goes on for long enough to look at it.
    let switch_on = |machine: Machine, turn: u64| {
        let length = Duration::from_secs(1_000);
        let clock = Clock::new(SystemTime::now() - length * turn as u32 - Duration::from_secs(5), length);
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let node = Node::start_locked(machine, socket, &[], clock).unwrap();
        let card = Card { key: mint.pubkey(), address: node.addr() };
        let _ = fs::remove_file(&paper);
        Invitation::new(network.clone(), length, vec![card]).write(&paper).unwrap();
        node
    };
    let (place, purse_file) = (paper.to_str().unwrap(), file.to_str().unwrap());
    let to = ReceiverKeys::new().address();
    let to_whom = spelled::hidden(&to);

    // Before the change it works, and says what is to come.
    let node = switch_on(machine, first - 1);
    let (is_done, text) = wallet_says("otter", &["show", purse_file, place]);
    assert!(is_done && text.contains("in secret: 900"), "{}", text);
    let warning = format!("version {} of the rules starts in turn {}", new, first);
    assert!(text.contains(&warning) && text.contains("this wallet stops paying then"), "{}", text);
    let mut machine = node.stop();

    // From the first turn with the new rules on it doesn't pay in any way. A payment from before that has no
    // proof yet stays where it is, for the new version.
    machine.take_turn(first);
    let length = machine.history().len();
    let left = Unsent::next_to(&file);
    left.write(&network.seed, &[signer.pay(mint.pubkey(), 7)], "otter").unwrap();
    let node = switch_on(machine, first);
    let open_to = spelled::open(&mint.pubkey());
    for args in &[
        &["pay", purse_file, place, &to_whom, "35"][..],
        &["pay-openly", purse_file, place, &open_to, "35"],
        &["hide", purse_file, place, "35"],
        &["show", purse_file, place],
    ] {
        let (is_done, text) = wallet_says("otter", args);
        let reason = format!("version {} of the rules counts in this network since turn {}", new, first);
        assert!(!is_done && text.contains(&reason), "{}", text);
        assert!(text.contains("get the new version") && !text.contains("same payment"), "{}", text);
    }
    assert_eq!(left.read(&network.seed, "otter").unwrap().unwrap().len(), 1);
    let machine = node.stop();
    assert_eq!(machine.history().len(), length);

    // The same below the program. Whatever an old wallet tries, no machine hears of it.
    let heard = Arc::new(Mutex::new(vec![]));
    let (own_heard, machine) = (heard.clone(), Mutex::new(machine));
    let address = answer_with(move |message| {
        if let Message::Event(ref event) = message {
            own_heard.lock().unwrap().push(event.clone());
        }
        machine.lock().unwrap().receive(message, first)
    });
    let (old, updated) = (open(VERSION, &[address]), open(new, &[address]));
    // Nobody has told it yet.
    assert_eq!((old.too_old(), old.rules_to_come()), (None, None));
    assert!(old.ask_for_rules(network.hashes_per_turn, patience));
    assert!(updated.ask_for_rules(network.hashes_per_turn, patience));
    assert_eq!((old.too_old(), old.rules_to_come()), (Some((first, new)), Some((first, new))));
    assert_eq!((updated.too_old(), updated.rules_to_come()), (None, None));
    let purse = old.purse(&network.opening, network.hashes_per_turn, patience).unwrap();
    assert_eq!(purse.total(), 900);
    assert!(old.pay_hidden(&purse, &to, 35).is_none() && old.unhide(&purse, mint.pubkey(), 35).is_none());
    old.pay(mint.pubkey(), 35);
    old.hide(35);
    // The new version pays with the same key and the same coins.
    let paid = updated.pay_hidden(&purse, &to, 35).unwrap();
    let start = Instant::now();
    while heard.lock().unwrap().is_empty() && start.elapsed() < patience {
        sleep(Duration::from_millis(10));
    }
    assert!(*heard.lock().unwrap() == vec![paid]);

    // If a network opened with rules that it doesn't know, it needs to ask nobody. It doesn't matter whether
    // the stakes are in the ledger.
    let other = Network::open(&bank(), 10_000, &stakes).with_rules(VERSION);
    for network in &[&network, &other] {
        let mut wallet = Wallet::new(bank(), network.seed, stakes.clone(), &[]).unwrap();
        wallet.learn(network);
        assert_eq!(wallet.too_old(), None);
        wallet.know_version(VERSION - 1);
        assert_eq!(wallet.too_old(), Some((0, VERSION)));
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(unix)]
#[test]
fn private_payments_work_when_no_file_can_be_opened() {
    // This one uses up all the files that a program may have open. So it runs itself again, alone, and
    // with a limit that is soon reached.
    if std::env::var("LOOMI_ALONE").is_err() {
        let alone = Command::new("sh")
            .args(&["-c", "ulimit -n 64 && exec \"$0\" \"$@\""])
            .arg(std::env::current_exe().unwrap())
            .args(&["private_payments_work_when_no_file_can_be_opened", "--exact", "--nocapture"])
            .env("LOOMI_ALONE", "yes")
            .output()
            .unwrap();
        assert!(alone.status.success(), "{}", String::from_utf8_lossy(&alone.stderr));
        return;
    }

    let bank = Mint::new(10_000);
    let ann = ReceiverKeys::from_keypair(&bank.keypair());
    let (owner, seed) = (bank.pubkey(), bank.seed());
    let stakes: HashMap<_, _> = vec![(owner, 10)].into_iter().collect();
    // Sockets count as files too, so the wallet gets its own before.
    let mut wallet = Wallet::new(bank.keypair(), seed, stakes.clone(), &[]).unwrap();
    wallet.only_sign();
    let mut files = vec![];
    while let Ok(file) = fs::File::open("/dev/null") {
        files.push(file);
    }
    assert!(!files.is_empty() && fs::File::open("/dev/urandom").is_err());

    // Every step of a private payment needs something random: the secret coins, the addresses, the crowd,
    // the proofs and the signature. A computer without that file is like one where it can't be opened.
    let network = Network::new(seed, bank.create_entries(), &stakes, 2);
    let mut machine = network.machine(bank.keypair()).unwrap();
    for _ in 0..9 {
        assert!(machine.submit(wallet.hide(100)).is_some());
    }
    machine.take_turn(0);
    let bob = ReceiverKeys::new();
    let purse = Purse::new(machine.history(), &owner, &ann);
    let paid = wallet.pay_hidden(&purse, &bob.address(), 150).unwrap();
    assert!(machine.submit(paid).is_some());
    machine.take_turn(1);
    assert_eq!(Purse::new(machine.history(), &owner, &bob).total(), 150);
    assert_eq!(Purse::new(machine.history(), &owner, &ann).total(), 750);
    // No two are the same.
    let secrets: HashSet<_> = (0..1_000).map(|_| serialize(&Coin::new(1).commitment()).unwrap()).collect();
    assert_eq!(secrets.len(), 1_000);
    drop(files);
}

#[test]
fn test_money_is_given_to_somebody_who_never_says_who_they_are() {
    let (bank, mint) = (Mint::new(1), Mint::new(1));
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 1_000)].into_iter().collect();
    // Everything costs 2 here.
    let network = Network::open_with_price(&bank.keypair(), 10_000, &stakes, 2);
    let stamps = Stamps::new(&network.seed, &stakes);
    let mut machine = network.machine(mint.keypair()).unwrap();
    let mut wallet = Wallet::new(bank.keypair(), network.seed, stakes.clone(), &[]).unwrap();
    wallet.only_sign();
    (0..8).for_each(|_| drop(machine.submit(wallet.hide(500)).unwrap()));
    machine.take_turn(0);
    let open = |history: &[Entry]| Tap::new(&bank.keypair(), history, stamps.clone(), 100, 5).unwrap();
    let mut tap = open(machine.history());
    assert_eq!((tap.total(), tap.waiting()), (4_000, 0));
    assert!(tap.give(1).is_none());

    // Ann and bob make the coins that they would like to have. Nothing in there is an address of theirs, and
    // two from the same person have nothing in common.
    let (ann, bob, mallory) = (ReceiverKeys::new(), ReceiverKeys::new(), ReceiverKeys::new());
    let ask = |keys: &ReceiverKeys, work| {
        let mut wish = Wish::new(&keys.address(), 100, stamps.make(1)).unwrap();
        wish.dig_until(work);
        wish
    };
    let anns = ask(&ann, LEAST_WORK);
    let other = Wish::new(&ann.address(), 100, stamps.make(1)).unwrap();
    let bytes = |wish: &Wish| serialize(wish).unwrap();
    let address = serialize(&ann.address()).unwrap();
    let is_in = |what: &[u8], all: &[u8]| all.windows(what.len()).any(|part| part == what);
    assert!(address.chunks(32).all(|half| !is_in(half, &bytes(&anns))));
    // Both start with the stamp, and that has the network and the period in it. After the note comes the amount, and
    // that is the same for everyone. So look at what is before and after it. A part with most of the amount and one more
    // byte would be in both by chance now and then.
    let whole = bytes(&anns);
    // After it come 32 bytes of the secret, and the number that was found.
    let amount = whole.len() - 48..whole.len() - 40;
    assert_eq!(whole[amount.clone()], 100u64.to_le_bytes());
    for own in &[&whole[32..amount.start], &whole[amount.end..]] {
        assert!(!own.windows(8).any(|part| is_in(part, &bytes(&other)[32..])));
    }

    // Junk doesn't get in: too little work, work that was done for another coin, another amount, another
    // network, or one that ran out.
    let turned_down = |tap: &mut Tap, wish: &Wish, now| assert!(!tap.hear(wish.clone(), now));
    let lazy = Wish::new(&ann.address(), 100, stamps.make(1)).unwrap();
    assert!(lazy.work() < LEAST_WORK);
    turned_down(&mut tap, &lazy, 1);
    let end = bytes(&anns).len() - 8;
    let borrowed = [&bytes(&lazy)[..end], &bytes(&anns)[end..]].concat();
    turned_down(&mut tap, &deserialize(&borrowed).unwrap(), 1);
    let mut greedy = Wish::new(&ann.address(), 101, stamps.make(1)).unwrap();
    greedy.dig_until(LEAST_WORK);
    turned_down(&mut tap, &greedy, 1);
    let mut abroad = Wish::new(&ann.address(), 100, hash(b"another network")).unwrap();
    abroad.dig_until(LEAST_WORK);
    turned_down(&mut tap, &abroad, 1);
    turned_down(&mut tap, &anns, 2 * PERIOD);
    assert_eq!(tap.waiting(), 0);

    // Ann gets hers in the next turn. She finds it with her own keys, and nobody else can, also not whoever
    // gave it.
    assert!(tap.hear(anns.clone(), 1));
    let gift = tap.give(1).unwrap();
    assert!(machine.submit(gift.clone()).is_some());
    machine.take_turn(1);
    let hidden = |history: &[Entry], keys: &ReceiverKeys| Purse::new(history, &mint.pubkey(), keys).total();
    assert_eq!((hidden(machine.history(), &ann), hidden(machine.history(), &bob)), (100, 0));
    assert_eq!(tap.under_way().len(), 1);
    tap.read(machine.history());
    assert_eq!((tap.total(), tap.under_way().len()), (4_000 - 100 - 2, 0));

    // It looks like what anybody pays: as many coins, the same fee, and as long.
    let purse = Purse::new(machine.history(), &bank.pubkey(), &ReceiverKeys::from_keypair(&bank.keypair()));
    let ordinary = wallet.pay_hidden(&purse, &bob.address(), 100).unwrap();
    let shape = |event: &Event| match *event {
        Event::RingPayment { ref payment, .. } => {
            let hidden = &payment.hidden.payment;
            assert!(payment.payout.is_none());
            (hidden.inputs.len(), hidden.outputs.len(), payment.fee, serialize(event).unwrap().len())
        }
        _ => panic!("this isn't a private payment"),
    };
    assert_eq!(shape(&gift), shape(&ordinary));

    // The same wish doesn't work twice, also not after a restart. All it has then is its key and the
    // ledger.
    turned_down(&mut tap, &anns, 2);
    let mut again = open(machine.history());
    turned_down(&mut again, &anns, 2);
    assert_eq!(again.total(), tap.total());

    // Mallory wants everything, and asks a dozen times. There is one gift in five turns, however many wishes there are.
    // Bob asks once, and works longer for it. He comes next, although he is the last to ask.
    let mut tap = again;
    // She can be lucky and find a much better number than she needs. So bob has to beat the best of hers.
    let mut best = LEAST_WORK;
    for _ in 0..12 {
        let wish = ask(&mallory, LEAST_WORK);
        best = best.max(wish.work());
        assert!(tap.hear(wish, 2));
    }
    let bobs = ask(&bob, best + 1);
    assert!(tap.hear(bobs.clone(), 2) && tap.hear(bobs, 2));
    assert_eq!(tap.waiting(), 13);
    let mut turns = vec![];
    for turn in 2..27 {
        if let Some(gift) = tap.give(turn) {
            assert!(machine.submit(gift).is_some());
            turns.push(turn);
        }
        machine.take_turn(turn);
        tap.read(machine.history());
        if turn == 6 {
            assert_eq!((hidden(machine.history(), &bob), hidden(machine.history(), &mallory)), (100, 0));
        }
    }
    assert_eq!(turns, vec![6, 11, 16, 21, 26]);
    assert_eq!((hidden(machine.history(), &mallory), tap.waiting()), (400, 8));
    assert_eq!(tap.total(), 4_000 - 6 * 102);

    // A gift can take a while to get into the ledger. The next one uses another coin then, so both can be
    // written down.
    let two: Vec<Event> = [31, 36].iter().map(|turn| tap.give(*turn).unwrap()).collect();
    assert_eq!(tap.under_way().len(), 2);
    assert!(two.iter().all(|gift| machine.submit(gift.clone()).is_some()));
    (27..38).for_each(|turn| drop(machine.take_turn(turn)));
    tap.read(machine.history());
    assert_eq!((hidden(machine.history(), &mallory), tap.under_way().len()), (600, 0));

    // One that got lost is given up when it can't be written down any more, and its coin can be used again.
    assert!(tap.give(41).is_some());
    let before = tap.total();
    (38..2 * PERIOD + 1).for_each(|turn| drop(machine.take_turn(turn)));
    tap.read(machine.history());
    assert_eq!((tap.under_way().len(), tap.total()), (0, before));
    // The wishes from back then ran out too.
    let now = 2 * PERIOD + 1;
    assert!(tap.give(now).is_none());
    assert_eq!(tap.waiting(), 0);

    // Ann asks for the coin that she got back then, with a new stamp and new work. No machine would take a
    // payment that makes the same coin again, and what pays for it would be stuck in there for long.
    let stamp = serialize(&stamps.make(now)).unwrap();
    let mut old: Wish = deserialize(&[&stamp[..], &bytes(&anns)[stamp.len()..]].concat()).unwrap();
    old.dig_until(LEAST_WORK);
    assert!(old.is_good(&stamps, now));
    turned_down(&mut tap, &old, now);
    assert!(tap.give(now).is_none());
}

#[test]
fn whoever_gives_test_money_knows_which_coins_but_not_whose() {
    let (bank, mint) = (Mint::new(1), Mint::new(1));
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 1_000)].into_iter().collect();
    let network = Network::open_with_price(&bank.keypair(), 10_000, &stakes, 2);
    let stamps = Stamps::new(&network.seed, &stakes);
    let mut machine = network.machine(mint.keypair()).unwrap();
    let open = |key: KeyPair| {
        let mut wallet = Wallet::new(key, network.seed, stakes.clone(), &[]).unwrap();
        wallet.only_sign();
        wallet
    };
    let banks = open(bank.keypair());
    (0..8).for_each(|_| drop(machine.submit(banks.hide(500)).unwrap()));
    machine.take_turn(0);
    let mut tap = Tap::new(&bank.keypair(), machine.history(), stamps.clone(), 100, 1).unwrap();

    // Ann, bob and cat get a gift each.
    let people: Vec<Mint> = (0..3).map(|_| Mint::new(1)).collect();
    let keys: Vec<ReceiverKeys> = people.iter().map(|one| ReceiverKeys::from_keypair(&one.keypair())).collect();
    let mut coins = vec![];
    for (i, keys) in keys.iter().enumerate() {
        let turn = i as u64 + 1;
        let mut wish = Wish::new(&keys.address(), 100, stamps.make(turn)).unwrap();
        wish.dig_until(LEAST_WORK);
        coins.push(wish.commitment().unwrap());
        assert!(tap.hear(wish, turn));
        assert!(machine.submit(tap.give(turn).unwrap()).is_some());
        machine.take_turn(turn);
        tap.read(machine.history());
    }
    // Then ann pays bob, and the bank takes some of its money out in the open. That isn't a gift.
    let mut anns = open(people[0].keypair());
    anns.it_is(4);
    let purse = Purse::new(machine.history(), &anns.pubkey(), &keys[0]);
    let paid = anns.pay_hidden(&purse, &keys[1].address(), 35).unwrap();
    assert!(machine.submit(paid.clone()).is_some());
    let purse = Purse::new(machine.history(), &bank.pubkey(), &ReceiverKeys::from_keypair(&bank.keypair()));
    assert!(machine.submit(banks.unhide(&purse, bank.pubkey(), 50).unwrap()).is_some());
    machine.take_turn(4);
    let history = machine.history();

    // The giver finds every gift, when it was and how much, also after a restart with nothing but the key.
    let giver = Giver::new(history, &bank.keypair());
    let gifts: Vec<_> = giver.gifts.iter().map(|gift| (gift.turn, gift.coin, gift.tokens)).collect();
    assert_eq!(gifts, vec![(1, coins[0], 100), (2, coins[1], 100), (3, coins[2], 100)]);

    // A stranger sees eight coins that ann may have used. The giver knows that none of the bank's were it, so
    // there are at most three left. That is a lot to know, and it has to be said.
    let ring = match paid {
        Event::RingPayment { ref payment, .. } => (payment.images().next().unwrap(), payment.rings[0].clone()),
        _ => panic!("this isn't a private payment"),
    };
    assert_eq!(Stranger::new(history).candidates(&ring.0).unwrap().len(), 8);
    assert_eq!(giver.others.len(), 1);
    let left = &giver.others[0].from[0];
    let possible: Vec<_> = ring.1.iter().filter(|coin| coins.contains(coin)).cloned().collect();
    assert!(*left == possible && left.contains(&coins[0]), "{:?}", left);
    let says = giver.explain(&giver.others[0]);
    let expected = if left.len() == 1 { "the gift from turn 1, for certain" } else { "coins that aren't mine" };
    assert!(says.contains(expected), "{}", says);

    // But whose are they? Only each of the three can open their own. The bank's key opens none.
    let opens = |keys: &ReceiverKeys| -> Vec<Commitment> {
        let events = history.iter().flat_map(|entry| &entry.events);
        let coins_of = |event: &Event| match *event {
            Event::RingPayment { ref payment, .. } => payment.hidden.coins_for(keys),
            _ => vec![],
        };
        events.flat_map(coins_of).map(|(coin, _)| coin.commitment()).filter(|coin| coins.contains(coin)).collect()
    };
    for (keys, coin) in keys.iter().zip(&coins) {
        assert_eq!(opens(keys), vec![*coin]);
    }
    assert!(opens(&ReceiverKeys::from_keypair(&bank.keypair())).is_empty());

    // So nobody's address is in anything that the giver has. To be sure that the search would find it, look for
    // what is there, in each way in which it can be written.
    let folder = std::env::temp_dir().join(format!("loomi-giver-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, bytes: &[u8]| {
        fs::write(folder.join(name), bytes).unwrap();
        folder.join(name)
    };
    let coin = &serialize(&coins[0]).unwrap();
    let files = vec![
        write("ledger", &serialize(history).unwrap()),
        write("numbers", format!("{{\"coin\":{:?}}}", coin).replace(' ', "").as_bytes()),
        write("letters", format!("coin {}", spelled::open(&bank.pubkey())).as_bytes()),
        write("short", explain(history, &network.seed).join("\n").as_bytes()),
        write("empty", b""),
    ];
    let found = |what: &[u8]| giver::find(&files, what).unwrap();
    assert_eq!(found(coin), vec![files[0].clone(), files[1].clone(), files[3].clone()]);
    assert_eq!(found(&bank.pubkey()), vec![files[0].clone(), files[2].clone(), files[3].clone()]);
    for (one, keys) in people.iter().zip(&keys) {
        assert!(found(&one.pubkey()).is_empty());
        let address = serialize(&keys.address()).unwrap();
        assert!(address.chunks(32).all(|half| found(half).is_empty()));
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_wish_gets_to_the_tap_and_nobody_knows_who_asked() {
    let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 10)).collect();
    let network = Network::open(&bank.keypair(), 10_000, &stakes);
    let stamps = Stamps::new(&network.seed, &stakes);
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    assert!(machines[0].open_tap(&bank.keypair(), 100, 3));

    // The first machine that hears a wish tells only one other, and everyone on the way does the same or tells
    // all. The machine with the tap waits until then too.
    let people: Vec<ReceiverKeys> = (0..12).map(|_| ReceiverKeys::new()).collect();
    let wishes: Vec<Wish> = people.iter().map(|keys| {
        let mut wish = Wish::new(&keys.address(), 100, stamps.make(0)).unwrap();
        wish.dig_until(LEAST_WORK);
        wish
    }).collect();
    let mut steps = vec![];
    for (i, wish) in wishes.iter().enumerate() {
        let mut holder = i % 4;
        let mut said = machines[holder].pass_wish(wish.clone(), true, 0);
        assert_eq!(said, vec![Message::QuietWish(wish.clone())]);
        // The wallet asks again, and that is no reason to send it off again.
        assert_eq!(machines[holder].pass_wish(wish.clone(), true, 0), vec![]);
        let mut count = 0;
        while let Some(message) = said.pop() {
            if message == Message::Wish(wish.clone()) {
                for (j, machine) in machines.iter_mut().enumerate().filter(|(j, _)| *j != holder) {
                    assert_eq!(machine.receive(message.clone(), 0), vec![], "{}", j);
                }
                break;
            }
            assert_eq!(machines[0].tap().unwrap().waiting(), i);
            holder = (holder + 1 + count % 3) % 4;
            said = machines[holder].receive(message, 0);
            assert_eq!(said.len(), 1);
            count += 1;
        }
        steps.push(count);
        // Everyone has it now, so it goes nowhere any more.
        assert!(machines.iter_mut().all(|machine| machine.pass_wish(wish.clone(), true, 0).is_empty()));
        assert_eq!(machines[0].tap().unwrap().waiting(), i + 1);
    }
    println!("so many machines passed it on: {:?}", steps);
    assert!(steps.iter().all(|count| *count > 0));

    // Nobody passes on a wish without work.
    let lazy = Wish::new(&people[0].address(), 100, stamps.make(0)).unwrap();
    assert!(lazy.work() < LEAST_WORK);
    for message in vec![Message::QuietWish(lazy.clone()), Message::Wish(lazy.clone())] {
        assert_eq!(machines[0].receive(message, 0), vec![]);
    }
    assert_eq!((machines[1].pass_wish(lazy, true, 0), machines[0].tap().unwrap().waiting()), (vec![], 12));
    // A network without stamps can't have a tap.
    let old = Network::new(bank.seed(), bank.create_entries(), &stakes, 2);
    assert!(!old.machine(mints[0].keypair()).unwrap().open_tap(&bank.keypair(), 100, 3));
    drop(machines);

    // Now over real connections. One machine is only a listener that never passes anything on, and all wishes
    // that get to it have to find another way.
    let mut sockets: Vec<UdpSocket> = (0..4).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let hole = sockets.pop().unwrap();
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(400));
    let nodes: Vec<Node> = mints.iter().zip(sockets).enumerate().map(|(i, (mint, socket))| {
        let mut machine = make(mint);
        if i == 0 {
            assert!(machine.open_tap(&bank.keypair(), 100, 3));
        }
        Node::start_locked(machine, socket, &addrs, clock).unwrap()
    }).collect();
    let open = |key, at: SocketAddr| {
        let mut wallet = Wallet::new(key, network.seed, stakes.clone(), &[at]).unwrap();
        wallet.only_sign();
        wallet
    };
    let banks = open(bank.keypair(), addrs[0]);
    for _ in 0..10 {
        assert!(nodes[0].submit(banks.hide(500)));
    }

    // Three people ask at their own machines. None of these is the one with the tap.
    let mut wallets: Vec<Wallet> = [1, 2, 1].iter().map(|i| {
        open(KeyPair::new(), addrs[*i])
    }).collect();
    let cards: Vec<Card> = mints.iter().zip(&addrs)
        .map(|(mint, address)| Card { key: mint.pubkey(), address: *address }).collect();
    let wishes: Vec<Wish> = wallets.iter_mut().map(|wallet| {
        wallet.lock(&network.opening[1].id, &cards);
        let wish = wallet.wish(100, LEAST_WORK);
        assert!(!wallet.ask(&wish), "nobody was picked yet");
        assert!(wallet.hand_to_one(Duration::from_secs(20)).is_some());
        wish
    }).collect();
    let start = Instant::now();
    let total = |wallet: &Wallet| {
        let purse = wallet.purse(&network.opening, network.hashes_per_turn, Duration::from_secs(20));
        purse.map_or(0, |purse| purse.total())
    };
    while wallets.iter().any(|wallet| total(wallet) < 100) {
        assert!(start.elapsed() < Duration::from_secs(90), "somebody got nothing");
        wallets.iter().zip(&wishes).for_each(|(wallet, wish)| assert!(wallet.ask(wish)));
        sleep(Duration::from_millis(200));
    }
    // Asking again and again gave nobody a second one.
    sleep(Duration::from_secs(3));
    assert_eq!(wallets.iter().map(|wallet| total(wallet)).collect::<Vec<_>>(), vec![100; 3]);
    let machines: Vec<Machine> = nodes.into_iter().map(|node| node.stop()).collect();
    let tap = machines[0].tap().unwrap();
    assert_eq!((tap.total(), tap.waiting()), (5_000 - 300, 0));
    drop(hole);
}

#[test]
fn a_stranger_asks_for_test_money_with_one_command() {
    let folder = std::env::temp_dir().join(format!("loomi-gift-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |name: &str| folder.join(name);
    let names = ["ann", "ben", "cat"];
    let first_port = 20_100 + ((std::process::id() + 2_000) % 9_000) as u16;
    let addrs = (first_port..30_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(3).collect();
    let homes: Vec<Home> =
        names.iter().zip(&addrs).map(|(name, addr)| Home::create(&home(name), *addr).unwrap()).collect();
    let open = |paper: &str, words: &[&str]| {
        let mut words: Vec<_> = words.iter().map(std::path::PathBuf::from).collect();
        words.extend(names.iter().map(|name| home(name).join("card")));
        open_a_network(&home(paper), &home("bank"), "10000", &words, "otter")
    };
    let (is_done, text) = open("paper", &["fee", "2", "gift", "2"]);
    assert!(!is_done && text.contains("more than what a payment costs") && !home("paper").exists(), "{}", text);
    let (is_done, text) = open("paper", &["fee", "2", "gift", "100"]);
    assert!(is_done && text.contains("100 test threads to each who asks"), "{}", text);
    let paper = Invitation::read(&home("paper")).unwrap();
    assert_eq!(paper.gift, Some(100));
    // How much it is belongs to the name, and a network without gifts keeps the one it had.
    let mut without = paper.clone();
    without.gift = None;
    let other = without.clone().with_gift(101).unwrap();
    assert!(paper.name() != other.name() && paper.name() != without.name());
    assert!(!String::from_utf8(serde_json::to_vec(&without).unwrap()).unwrap().contains("gift"));
    assert!(without.with_gift(2).is_err());
    homes.iter().for_each(|home| home.join(&paper).unwrap());

    // Ann's machine gives away what is in the bank's wallet. Nobody hid any of it before.
    let start_tap = |said: &str, password: &str| {
        let said = home(said);
        let mut command = Command::new(env!("CARGO_BIN_EXE_machine"));
        command.arg("start").arg(home("ann")).arg("tap").arg(home("bank"));
        command.stdin(std::process::Stdio::piped()).stdout(fs::File::create(&said).unwrap());
        let mut child = command.stderr(std::process::Stdio::piped()).spawn().unwrap();
        let line = format!("{}\n", password);
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), line.as_bytes()).unwrap();
        OnItsOwn(child, said)
    };
    assert!(!start_tap("said-wrong", "teapot").0.wait().unwrap().success());
    let tap = start_tap("said-ann", "otter");
    let others: Vec<_> = names[1..].iter()
        .map(|name| OnItsOwn::start(&home(name), home(&format!("said-{}", name)))).collect();
    tap.wait_until_it_says("it hands out test money, 100 test threads at a time");
    tap.wait_until_it_says("it has 9968 test threads left to give");

    // Dan is a stranger. All he has is an address and the name of the network, and that is how his machine
    // learns how much to ask for.
    let (dan, said) = (home("dan"), home("said-dan"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_machine"));
    command.arg("join").arg(&dan).arg(addrs[1].to_string()).arg(spelled::network(&paper.name()));
    command.stdin(std::process::Stdio::null()).stdout(fs::File::create(&said).unwrap());
    let dans = OnItsOwn(command.spawn().unwrap(), said);
    dans.wait_until_it_says("settled up to turn");
    assert_eq!(Home::open(&dan).unwrap().invitation().unwrap().gift, Some(100));
    let (file, dan) = (home("wallet").to_str().unwrap().to_string(), dan.to_str().unwrap().to_string());
    let says = |words: &[&str]| {
        let (is_done, text) = wallet_says("kettle", words);
        assert!(is_done, "{:?}\n{}", words, text);
        text
    };
    says(&["new", &file]);
    let text = says(&["ask", &file, &dan]);
    assert!(text.contains("100 test threads came in, and this wallet has 100 threads in secret"), "{}", text);

    // It is money like any other, so he pays eve with it in secret.
    let eve = ReceiverKeys::new();
    says(&["pay", &file, &dan, &spelled::hidden(&eve.address()), "35"]);
    assert!(says(&["show", &file, &dan]).contains("in secret: 63"));

    // The machine with the tap is killed and started again, and it goes on from the ledger. Nothing that it
    // left on the disk or said has anything of dan in it.
    drop(tap);
    let tap = start_tap("said-again", "otter");
    tap.wait_until_it_says("it has 9866 test threads left to give");
    let text = says(&["ask", &file, &dan]);
    assert!(text.contains("this wallet has 163 threads in secret"), "{}", text);
    let key = key_file::open_locked(std::path::Path::new(&file), "kettle").unwrap();
    let address = serialize(&ReceiverKeys::from_keypair(&key).address()).unwrap();
    let mut secrets: Vec<Vec<u8>> = address.chunks(32).map(|half| half.to_vec()).collect();
    secrets.push(key.pubkey().to_vec());
    let mut files: Vec<_> = fs::read_dir(home("ann")).unwrap().map(|file| file.unwrap().path()).collect();
    files.extend(vec![home("said-ann"), home("said-again")]);
    assert!(files.len() > 6);
    for file in files {
        let bytes = fs::read(&file).unwrap();
        let has = |what: &Vec<u8>| bytes.windows(what.len()).any(|part| part == &what[..]);
        assert!(!secrets.iter().any(has), "{}", file.display());
    }

    // Where nobody said how much a gift is, there are none.
    let plain = Invitation::open(&key, 1_000, vec![homes[0].card().clone()]).unwrap();
    let alone = Home::create(&home("alone"), SocketAddr::from(([127, 0, 0, 1], 9))).unwrap();
    alone.join_at(&plain, addrs[0]).unwrap();
    assert!(alone.start_with(false, Some(&key), |_| ()).is_err());
    drop((tap, others, dans));
    fs::remove_dir_all(&folder).unwrap();
}

/// Ports that nobody uses, one for each of these names, and a machine with that name at each of them.
fn homes_in(folder: &std::path::Path, names: &[&str], first_port: u16) -> Vec<Home> {
    let first_port = first_port + (std::process::id() % 900) as u16;
    let addrs = (first_port..32_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs = addrs.filter(|addr| UdpSocket::bind(addr).is_ok());
    names.iter().zip(addrs).map(|(name, addr)| Home::create(&folder.join(name), addr).unwrap()).collect()
}

#[test]
fn a_wish_that_ran_out_is_made_again() {
    let folder = std::env::temp_dir().join(format!("loomi-ran-out-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let names = ["ann", "ben", "cat"];
    let homes = homes_in(&folder, &names, 9_100);
    let bank = key_file::open_or_create_locked(&folder.join("bank"), "otter").unwrap();
    let cards: Vec<Card> = homes.iter().map(|home| home.card().clone()).collect();
    let stakes = cards.iter().map(|card| (card.key, 1_000)).collect();
    let network = Network::open_with_stakes(&bank, 10_000, &stakes, 2, 12, 0).with_rules(VERSION);
    let paper = Invitation::new(network, Duration::from_millis(250), cards).with_gift(100).unwrap();
    homes.iter().for_each(|home| home.join(&paper).unwrap());
    let start = |name: &str| OnItsOwn::start(&folder.join(name), folder.join(format!("said-{}", name)));
    let mut machines: Vec<OnItsOwn> = names.iter().map(|name| start(name)).collect();
    machines[1].wait_until_it_says("settled up to turn");

    // Dan asks, and nobody is there who gives. A wish holds for two periods at most, and he waits longer.
    let turn = || paper.clock().turn().unwrap();
    assert!(wallet_says("kettle", &["new", folder.join("dan").to_str().unwrap()]).0);
    let mut dan = start_in(&folder, env!("CARGO_BIN_EXE_wallet"), &["ask", "dan", "ben"], "kettle", "said-dan");
    dan.wait_until_it_says("it asks for 100 test threads now");
    let asked = turn();
    while turn() < asked + 28 {
        sleep(Duration::from_millis(50));
    }
    drop(machines.remove(0));
    let args = ["start", "ann", "tap", "bank"];
    let tap = start_in(&folder, env!("CARGO_BIN_EXE_machine"), &args, "otter", "said-tap");
    tap.wait_until_it_says("test threads left to give");

    let start = Instant::now();
    while dan.0.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(40) {
        sleep(Duration::from_millis(50));
    }
    let text = fs::read_to_string(&dan.1).unwrap();
    assert!(text.contains("that wish ran out") && text.contains("100 test threads came in"), "{}", text);
    drop((dan, tap, machines));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_wallet_makes_a_coin_and_keeps_money_in_a_program() {
    let folder = std::env::temp_dir().join(format!("loomi-jar-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = homes_in(&folder, &["ann"], 8_000).remove(0);
    let keys: Vec<KeyPair> = ["bank", "bob"].iter()
        .map(|name| key_file::open_or_create_locked(&folder.join(name), "otter").unwrap()).collect();
    let stakes = Some((home.card().key, 1_000)).into_iter().collect();
    let network = Network::open_with_stakes(&keys[0], 10_000, &stakes, 2, 600, 0).with_rules(VERSION);
    let paper = Invitation::new(network, Duration::from_millis(200), vec![home.card().clone()]);
    home.join(&paper).unwrap();
    let ann = folder.join("ann");
    let machine = OnItsOwn::start(&ann, folder.join("said"));
    machine.wait_until_it_says("settled up to turn");

    let run = |who: &str, what: &str, more: &[&str]| {
        let wallet = folder.join(who);
        let mut words = vec![what, wallet.to_str().unwrap(), ann.to_str().unwrap()];
        words.extend(more);
        wallet_says("otter", &words)
    };
    let does = |who: &str, what: &str, more: &[&str]| {
        let (is_done, text) = run(who, what, more);
        assert!(is_done, "{} {:?}\n{}", what, more, text);
        text
    };
    let fails = |who: &str, what: &str, more: &[&str], problem: &str| {
        let (is_done, text) = run(who, what, more);
        assert!(!is_done && text.contains(problem), "{} {:?}\n{}", what, more, text);
    };
    let name_in = |text: &str| -> String {
        let line = text.lines().find(|line| line.contains(" is called ")).unwrap();
        line.split_whitespace().last().unwrap().to_string()
    };

    // The bank makes a coin of its own, and gives bob some of it. Everyone sees that, and it says so.
    let bob = spelled::open(&keys[1].pubkey());
    let text = does("bank", "make-coin", &["1000"]);
    assert!(text.contains("everyone can see"), "{}", text);
    let coin = name_in(&text);
    does("bank", "send-coin", &[&coin, &bob, "250"]);
    assert!(does("bank", "show", &[]).contains(&format!("of the coin {}: 750\n", coin)));
    assert!(does("bob", "show", &[]).contains(&format!("of the coin {}: 250\n", coin)));
    fails("bank", "send-coin", &[&coin, &bob, "751"], "doesn't have that much of this coin");
    fails("bank", "send-coin", &[&coin[..coin.len() - 1], &bob, "1"], "typing mistake");
    // Bob has some of the coin, and nothing to pay the fee with.
    fails("bob", "send-coin", &[&coin, &bob, "1"], "open");

    // It publishes a jar, and that keeps money for whoever brings some, and gives nobody more than that.
    let file = folder.join("jar.txt");
    fs::write(&file, jar::text()).unwrap();
    let file = file.to_str().unwrap();
    let jar = name_in(&does("bank", "publish", &[file]));
    does("bank", "pay-openly", &[&bob, "50"]);
    does("bank", "call", &[&jar, "500", "0"]);
    does("bob", "call", &[&jar, "20", "0"]);
    // Whatever the program refuses isn't even sent. So the wallet has nothing to repeat the next time.
    fails("bob", "call", &[&jar, "0", "21"], "the program refuses");
    fails("bob", "call", &[&jar, "0", "-1"], "the program refuses");
    assert!(!folder.join("bob.unsent").exists());
    does("bob", "call", &[&jar, "0", "15"]);
    let text = does("bob", "show", &[]);
    assert!(text.contains(&format!("in the open: {} threads\n", 50 - 20 - 2 - 2 + 15)), "{}", text);
    fails("bob", "call", &[&jar, "1", "a word"], "isn't a number");
    fails("bob", "call", &[&coin.replace("coin-", "program-"), "1"], "typing mistake");

    // The checker finds the same in the ledger, and notices a wallet that says something else.
    drop(machine);
    let mut all = evidence(&paper.network, &[("ann", &ann.join("ledger"))]);
    let claim = |amount| Claim {
        who: "bob".to_string(), owner: keys[1].pubkey(), keys: ReceiverKeys::from_keypair(&keys[1]), open: 41, secret: 0,
        coins: vec![(spelled::read_coin(&coin).unwrap(), amount)],
    };
    all.claims = vec![claim(250)];
    let verdict = judge(&all);
    assert!(verdict.is_good() && verdict.money.in_programs == 505, "{}", verdict.explain().join("\n"));
    all.claims = vec![claim(249)];
    let verdict = judge(&all);
    let wrong = verdict.about(Question::WalletsAgree);
    assert!(wrong.len() == 1 && wrong[0].contains("249") && wrong[0].contains("250"), "{:?}", wrong);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_wallet_sends_a_coin_by_its_ticker_and_stops_when_two_have_it() {
    let folder = std::env::temp_dir().join(format!("loomi-ticker-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = homes_in(&folder, &["machine"], 7_000).remove(0);
    let keys: Vec<KeyPair> = ["ann", "bob", "mallory"].iter()
        .map(|name| key_file::open_or_create_locked(&folder.join(name), "otter").unwrap()).collect();
    let stakes = Some((home.card().key, 1_000)).into_iter().collect();
    let network = Network::open_with_stakes(&keys[0], 10_000, &stakes, 2, 600, 0).with_rules(VERSION);
    let paper = Invitation::new(network, Duration::from_millis(200), vec![home.card().clone()]);
    home.join(&paper).unwrap();
    let place = folder.join("machine");
    let machine = OnItsOwn::start(&place, folder.join("said"));
    machine.wait_until_it_says("settled up to turn");
    let run = |who: &str, what: &str, more: &[&str]| {
        let wallet = folder.join(who);
        let mut words = vec![what, wallet.to_str().unwrap(), place.to_str().unwrap()];
        words.extend(more);
        wallet_says("otter", &words)
    };
    let does = |who: &str, what: &str, more: &[&str], lines: &[&str]| {
        let (is_done, text) = run(who, what, more);
        assert!(is_done, "{} {:?}\n{}", what, more, text);
        lines.iter().for_each(|line| assert!(text.contains(line), "{:?} is missing in\n{}", line, text));
        text
    };
    let fails = |who: &str, what: &str, more: &[&str], lines: &[&str]| {
        let (is_done, text) = run(who, what, more);
        assert!(!is_done, "{} {:?}\n{}", what, more, text);
        lines.iter().for_each(|line| assert!(text.contains(line), "{:?} is missing in\n{}", line, text));
        assert!(!folder.join(format!("{}.unsent", who)).exists());
    };
    let id_in = |text: &str| -> String {
        text.split_whitespace().find(|word| word.starts_with("coin-")).unwrap().to_string()
    };
    let (ann, bob) = (spelled::open(&keys[0].pubkey()), spelled::open(&keys[1].pubkey()));
    let mallory = spelled::open(&keys[2].pubkey());

    // Ann makes a coin in one command, and bob gets some of it by its ticker. No bad name gets that far.
    fails("ann", "make-coin", &["1000", "BOAT", "Real", "Threads"], &["only the network's own money"]);
    fails("ann", "make-coin", &["1000", "BOAT"], &["a coin's name has 3 to 30 letters"]);
    fails("ann", "find-coin", &["BOAT"], &["there is no coin with the ticker BOAT"]);
    let text = does("ann", "make-coin", &["1000", "BOAT", "Paper", "Boat"],
        &["you made BOAT-1, Paper Boat. there are 1000 of it"]);
    let hers = id_in(&text);
    does("ann", "send-coin", &["boat", &bob, "250"], &["you sent 250 of BOAT-1, Paper Boat, to", &bob, &hers]);
    does("bob", "show", &[], &["coin BOAT-1, Paper Boat. made by", &ann, &format!("of the coin {}: 250\n", hers)]);

    // Mallory only has money in secret, like anyone who asked for test money. One command is still enough. She takes
    // the same words, and gives bob some of her coin.
    does("ann", "hide", &["800"], &[]);
    let hidden = spelled::hidden(&ReceiverKeys::from_keypair(&keys[2]).address());
    does("ann", "pay", &[&hidden, "50"], &[]);
    let text = does("mallory", "make-coin", &["1000", "BOAT", "paperboat"],
        &["2 threads come out of hiding first", "you made BOAT-2, paperboat", "don't mix it up with BOAT-1"]);
    let copy = id_in(&text);
    does("mallory", "send-coin", &["BOAT-2", &bob, "250"], &["you sent 250 of BOAT-2, paperboat"]);
    // It came out with nothing to spare: 50, a fee for each of the four things, and nothing is left in the open.
    does("mallory", "show", &[], &["in secret: 42 threads", "in the open: 0 threads"]);

    // Bob sees two different coins, and who made each.
    let text = does("bob", "show", &[], &["coin BOAT-1, Paper Boat", "coin BOAT-2, paperboat", "don't mix it up with BOAT-1",
        "don't mix it up with BOAT-2", &ann, &mallory]);
    assert!(text.contains(&format!("of the coin {}: 250\n", hers)) && text.contains(&format!("of the coin {}: 250\n", copy)));
    does("ann", "find-coin", &["BOAT"], &["2 coins have this ticker", "made by you", &mallory, &hers, &copy, "you have 750"]);

    // Now the ticker alone isn't enough any more. The wallet doesn't guess, and sends nothing.
    fails("ann", "send-coin", &["BOAT", &bob, "1"], &["2 coins have this ticker", "BOAT-1, Paper Boat, made by", "BOAT-2,",
        "say which one"]);
    fails("ann", "send-coin", &["BOAT-2", &bob, "1"], &["doesn't have that much of this coin"]);
    fails("ann", "send-coin", &["TOAD-1", &bob, "1"], &["isn't right", "BOAT-1, Paper Boat"]);
    fails("ann", "send-coin", &["BOAT-3", &bob, "1"], &["no coin with the number 3"]);
    does("ann", "send-coin", &["BOAT-1", &bob, "1"], &["you sent 1 of BOAT-1"]);
    does("ann", "send-coin", &[&hers, &bob, "1"], &["you sent 1 of BOAT-1"]);
    does("bob", "show", &[], &[&format!("of the coin {}: 252\n", hers)]);

    // The checker counts the same coins and all the money.
    drop(machine);
    let verdict = judge(&evidence(&paper.network, &[("machine", &place.join("ledger"))]));
    assert!(verdict.is_good(), "{:?}", verdict.explain());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_explorer_shows_a_coin_and_prints_it_for_a_website() {
    let folder = std::env::temp_dir().join(format!("loomi-explorer-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = homes_in(&folder, &["machine"], 6_000).remove(0);
    let keys: Vec<KeyPair> = ["ann", "bob"].iter()
        .map(|name| key_file::open_or_create_locked(&folder.join(name), "otter").unwrap()).collect();
    let stakes = Some((home.card().key, 1_000)).into_iter().collect();
    let network = Network::open_with_stakes(&keys[0], 10_000, &stakes, 2, 600, 0).with_rules(VERSION);
    let paper = Invitation::new(network, Duration::from_millis(200), vec![home.card().clone()]);
    home.join(&paper).unwrap();
    paper.write(&folder.join("paper")).unwrap();
    let place = folder.join("machine");
    let machine = OnItsOwn::start(&place, folder.join("said"));
    machine.wait_until_it_says("settled up to turn");
    let wallet = |who: &str, what: &str, more: &[&str]| {
        let wallet = folder.join(who);
        let mut words = vec![what, wallet.to_str().unwrap(), place.to_str().unwrap()];
        words.extend(more);
        let (is_done, text) = wallet_says("otter", &words);
        assert!(is_done, "{}", text);
    };
    let bob = spelled::open(&keys[1].pubkey());
    // One coin has more than a browser can count, and one has no name, as from before there were any.
    let most = i64::max_value().to_string();
    wallet("ann", "make-coin", &[&most, "BOAT", "Paper Boat"]);
    wallet("ann", "make-coin", &["7"]);
    wallet("ann", "send-coin", &["BOAT", &bob, "5"]);
    wallet("ann", "pay-openly", &[&bob, "10"]);

    // No wallet and no password. What it prints and what it complains about are kept apart.
    let explorer = |words: &[&str]| {
        let mut explorer = Command::new(env!("CARGO_BIN_EXE_explorer"));
        let done = explorer.args(words).current_dir(&folder).output().unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (done.status.success(), text(done.stdout), text(done.stderr))
    };
    let (is_done, json, problem) = explorer(&["coin-json", "machine", "boat"]);
    assert!(is_done && problem.is_empty(), "{}", problem);
    let card: serde_json::Value = serde_json::from_str(&json).unwrap();
    let ann = spelled::open(&keys[0].pubkey());
    assert_eq!((&card["label"], &card["number"], &card["ticker"], &card["name"]),
        (&"BOAT-1".into(), &1.into(), &"BOAT".into(), &"Paper Boat".into()));
    assert_eq!((&card["maker"], &card["supply"]), (&ann[..].into(), &most[..].into()));
    assert_eq!(card["like"], serde_json::Value::Array(vec![]));
    assert_eq!(card["network"], spelled::network(&paper.name())[..]);
    assert!(card["made_in_turn"].as_u64() < card["up_to_turn"].as_u64(), "{}", json);
    let id = card["id"].as_str().unwrap().to_string();
    let (_, json, _) = explorer(&["coin-json", "paper", "2"]);
    let old: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(old["name"].is_null() && old["ticker"].is_null() && old["label"] == "2", "{}", json);

    // Bob copies the name. Now the ticker isn't enough for a website, and it gets nothing instead of the wrong coin.
    wallet("bob", "make-coin", &["100", "BOAT", "Paper Boat"]);
    let (is_done, json, problem) = explorer(&["coin-json", "machine", "BOAT"]);
    assert!(!is_done && json.is_empty() && problem.contains("2 coins have this ticker"), "{}{}", json, problem);
    let (_, json, _) = explorer(&["coin-json", "machine", &id]);
    let card: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(card["like"], serde_json::Value::Array(vec!["BOAT-3".into()]));
    let (_, text, _) = explorer(&["coin", "machine", "BOAT"]);
    for line in &["coin BOAT-1, Paper Boat", "coin BOAT-3, Paper Boat", "don't mix it up with BOAT-3", "there are 100 of it",
        &format!("made by {} in turn", ann), &format!("made by {} in turn", bob), &id]
    {
        assert!(text.contains(line), "{:?} is missing in\n{}", line, text);
    }
    let (_, text, _) = explorer(&["coins", "machine"]);
    assert!(text.contains("people made 3 coins") && text.contains("coin number 2, without a name. there are 7"), "{}", text);
    let (_, text, _) = explorer(&["history", "machine"]);
    assert!(text.contains(&format!("sends {} 5 of the coin BOAT-1 (", short(&keys[1].pubkey()))), "{}", text);
    assert!(text.contains(&format!("pays {} 10 threads", short(&keys[1].pubkey()))), "{}", text);
    assert!(!explorer(&["coin", "machine", "TOAD"]).0 && !explorer(&["coin"]).0);
    drop(machine);
    fs::remove_dir_all(&folder).unwrap();
}

/// All of them live through this turn like in `live_through`. Returns everything that was said.
fn live_and_be_heard(machines: &mut [Machine], turn: u64) -> Vec<Message> {
    let mut said: Vec<(usize, Message)> = vec![];
    for (i, machine) in machines.iter_mut().enumerate() {
        said.extend(machine.take_turn(turn).into_iter().map(|message| (i, message)));
    }
    let mut next = 0;
    while next < said.len() {
        let (from, message) = said[next].clone();
        next += 1;
        for (i, machine) in machines.iter_mut().enumerate().filter(|(i, _)| *i != from) {
            said.extend(machine.receive(message.clone(), turn).into_iter().map(|message| (i, message)));
        }
    }
    said.into_iter().map(|(_, message)| message).collect()
}

#[test]
fn a_machine_that_missed_a_lot_catches_up_on_a_bad_line() {
    let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 10)).collect();
    let network = Network::open(&bank.keypair(), 10_000, &stakes);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let mut guest = network.machine(KeyPair::new()).unwrap();
    // It is there for a while. Some turns are heard by nobody but the guest, so the others go on without
    // them. Those are roads that lead nowhere, and the guest knows them.
    for turn in 0..60 {
        if turn % 9 == 4 {
            for machine in &mut machines {
                machine.take_turn(turn).into_iter().for_each(|message| drop(guest.receive(message, turn)));
            }
        } else {
            live_and_be_heard(&mut machines, turn).into_iter().for_each(|message| drop(guest.receive(message, turn)));
        }
    }
    let before = guest.certain().unwrap().slot;
    assert!(before > 40, "{}", before);

    // It misses a lot, and comes back on a line on which one letter in twenty gets lost.
    (60..300).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    let mut dice = solana::dice::Dice::new(3, "a bad line");
    let mut arrives = || dice.below(20) > 0;
    let mut caught_up = None;
    for turn in 300..320 {
        // It asks at the start of a turn, before the others say anything new.
        let mut asks = guest.take_turn(turn);
        let said = live_and_be_heard(&mut machines, turn).into_iter().filter(|_| arrives()).collect::<Vec<_>>();
        said.into_iter().for_each(|message| drop(guest.receive(message, turn)));
        // A question and its answer take a while, so there are only a few in one turn.
        for _ in 0..5 {
            asks.retain(|message| if let Message::Ask(_) = *message { arrives() } else { false });
            let mut next = vec![];
            for ask in asks {
                for answer in machines[turn as usize % 4].receive(ask, turn) {
                    if arrives() {
                        next.extend(guest.receive(answer, turn));
                    }
                }
            }
            asks = next;
        }
        let has_it = guest.certain().map_or(false, |vote| guest.history().iter().any(|entry| entry.id == vote.id));
        // It never forgets what was settled when it left, and looks for a way from the start.
        assert!(guest.history().len() as u64 >= before + 2, "it went back to turn {}", guest.history().len());
        if has_it && guest.certain().unwrap().slot + 3 >= turn {
            caught_up = Some(turn);
            break;
        }
    }
    let turns = guest.history().len();
    let turn = caught_up.unwrap_or_else(|| panic!("it never catches up, and has {} turns", turns));
    println!("it has everything again after {} turns", turn - 299);
}

#[test]
fn a_machine_that_took_a_wrong_turn_does_not_ask_the_same_for_ever() {
    let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 10)).collect();
    let network = Network::open(&bank.keypair(), 10_000, &stakes);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let mut guest = network.machine(KeyPair::new()).unwrap();
    for turn in 0..120 {
        live_and_be_heard(&mut machines, turn).into_iter().for_each(|message| drop(guest.receive(message, turn)));
    }
    // Then the guest only hears the first machine, and that one hears nobody. The other three go on without them.
    let (alone, others) = machines.split_at_mut(1);
    let stamps = Stamps::new(&network.seed, &stakes);
    let pay = |tokens| Event::Transaction(Transaction::new(&bank.keypair(), mints[0].pubkey(), tokens, stamps.make(120)));
    alone[0].submit(pay(1));
    others[0].submit(pay(2));
    for turn in 120..460 {
        live_and_be_heard(alone, turn).into_iter().for_each(|message| drop(guest.receive(message, turn)));
        live_and_be_heard(others, turn);
    }
    let mut machines = others;
    let is_there = |entry: &&Entry| machines[0].history().contains(entry);
    let shared = guest.history().iter().take_while(is_there).count();
    assert!(shared > 110 && shared < 150, "they share {} entries of {}", shared, guest.history().len());

    // It has the turns up to 119 and names some of them, but not the last one that the others have too. So the first
    // answer is full of turns that it knows.
    for turn in 460..470 {
        let mut asks = guest.take_turn(turn);
        let said = live_and_be_heard(&mut machines, turn);
        said.into_iter().for_each(|message| asks.extend(guest.receive(message, turn)));
        while !asks.is_empty() {
            let answers: Vec<Message> = asks.drain(..)
                .filter(|message| if let Message::Ask(_) = *message { true } else { false })
                .flat_map(|ask| machines[turn as usize % 3].receive(ask, turn)).collect();
            answers.into_iter().for_each(|message| asks.extend(guest.receive(message, turn)));
        }
    }
    let turns = guest.history().len();
    // This doesn't print the two histories. They are long.
    assert!(guest.history() == machines[0].history(), "it never gets past turn {}", turns - 3);
}

#[test]
fn a_machine_goes_on_asking_while_new_votes_come_in() {
    let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 10)).collect();
    let network = Network::open(&bank.keypair(), 10_000, &stakes);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let mut guest = network.machine(KeyPair::new()).unwrap();
    // It comes back after 300 turns, and nobody ever skips one. So in every turn all the newest votes are for the turn
    // that is running, and they come in before the first answer does.
    (0..300).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    for turn in 300..303 {
        let mut asks = guest.take_turn(turn);
        let said = live_and_be_heard(&mut machines, turn);
        said.into_iter().for_each(|message| asks.extend(guest.receive(message, turn)));
        while !asks.is_empty() {
            let answers: Vec<Message> = asks.drain(..)
                .filter(|message| if let Message::Ask(_) = *message { true } else { false })
                .flat_map(|ask| machines[turn as usize % 4].receive(ask, turn)).collect();
            answers.into_iter().for_each(|message| asks.extend(guest.receive(message, turn)));
        }
    }
    let turns = guest.history().len() - 2;
    assert!(guest.history() == machines[0].history(), "after three turns it has {} of 303", turns);
}

/// This one votes for two versions of the last turn in here.
fn two_votes(liar: &KeyPair, network: &Network, history: &[Entry]) -> TwoStories {
    let vote = |events: Vec<Event>| {
        let mut history = history[..history.len() - 1].to_vec();
        let (num_hashes, last) = (network.hashes_per_turn, history[history.len() - 1].id);
        history.push(Entry { num_hashes, id: next_hash(&last, num_hashes, &events), events });
        SignedVote::new(&mut Tower::new(network.seed, num_hashes), liar, &history).unwrap()
    };
    let paid = Transaction::new(liar, liar.pubkey(), 1, network.seed);
    TwoStories::from_votes(&vote(vec![]), &vote(vec![Event::Transaction(paid)])).unwrap()
}

#[test]
fn a_liar_and_one_missing_machine_do_not_stop_the_votes() {
    let (bank, mints) = (Mint::new(1), (0..5).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank.keypair(), 10_000, &stakes, 0, 10, 0);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    (0..13).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3, 4], turn));

    // Machine 5 told two stories, and is gone. Everyone hears of that at a moment when machine 4 is off too.
    let mallory = mints[4].keypair();
    let stories = two_votes(&mallory, &network, machines[0].history());
    machines[..3].iter_mut().for_each(|machine| drop(machine.receive(Message::Caught(stories.clone()), 13)));
    let before = machines[0].certain().unwrap().slot;
    // Three of five aren't enough to settle anything while the liar still counts. But they are enough of the honest
    // ones to have it written down that it doesn't any more.
    (13..60).for_each(|turn| live_through(&mut machines, &[0, 1, 2], turn));
    for machine in &machines[..3] {
        let now = machine.certain().unwrap().slot;
        assert!(now > 55, "nothing is settled after turn {}, and it was turn {} before", now - 1, before - 1);
        assert_eq!(machine.history(), machines[0].history());
        assert!(!machine.staked().contains(&mallory.pubkey()));
    }
}

/// The same as `live_through`, but a question goes to one machine only, and the answer to whoever asked.
fn live_and_ask_one(machines: &mut [Machine], turn: u64) {
    let mut said: Vec<(usize, Option<usize>, Message)> = vec![];
    for (i, machine) in machines.iter_mut().enumerate() {
        said.extend(machine.take_turn(turn).into_iter().map(|message| (i, None, message)));
    }
    let mut next = 0;
    while next < said.len() {
        let (from, to, message) = said[next].clone();
        next += 1;
        let is_ask = if let Message::Ask(_) = message { true } else { false };
        let one = (from + 1 + turn as usize % (machines.len() - 1)) % machines.len();
        let to = if is_ask { Some(one) } else { to };
        for (i, machine) in machines.iter_mut().enumerate().filter(|(i, _)| to.map_or(*i != from, |to| to == *i)) {
            let answers = machine.receive(message.clone(), turn);
            said.extend(answers.into_iter().map(|answer| (i, Some(from).filter(|_| is_ask), answer)));
        }
    }
}

#[test]
fn machines_that_were_all_alone_vote_together_again() {
    let folder = std::env::temp_dir().join(format!("loomi-alone-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank.keypair(), 10_000, &stakes, 0, 10, 0);
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let promises = |i: usize| folder.join(format!("promises-{}", i));
    machines[0].keep_ledger(&folder.join("ann")).unwrap();
    machines.iter_mut().enumerate().for_each(|(i, machine)| machine.keep_promises(&promises(i)).unwrap());
    // For a while the first one is alone, so there is a road in its ledger that leads nowhere.
    let gift = |to: usize, tokens, turn| {
        let gift = Transaction::new(&bank.keypair(), mints[to].pubkey(), tokens, stamps.make(turn));
        Event::Transaction(gift)
    };
    (0..12).for_each(|turn| live_and_ask_one(&mut machines, turn));
    machines[0].submit(gift(0, 7, 12));
    for turn in 12..25 {
        live_through(&mut machines, &[0], turn);
        live_through(&mut machines, &[1, 2, 3], turn);
    }
    (25..45).for_each(|turn| live_and_ask_one(&mut machines, turn));
    let before = machines[0].certain().unwrap().clone();
    assert!(before.slot > 40);

    // It is switched off and on again, and still knows what was settled. Until it was here again it couldn't tell who
    // had a say in that, because this is written in the ledger.
    let mut again = network.machine(mints[0].keypair()).unwrap();
    drop(machines.remove(0));
    assert_eq!(again.keep_ledger(&folder.join("ann")).unwrap().settled, Some(before.slot - 1));
    again.keep_promises(&promises(0)).unwrap();
    machines.insert(0, again);

    // Then nobody hears anybody. Each writes something else, votes for that, and has it all alone.
    for (i, machine) in machines.iter_mut().enumerate() {
        machine.submit(gift(i, 1 + i as i64, 45));
    }
    for turn in 45..90 {
        (0..4).for_each(|i| live_through(&mut machines, &[i], turn));
    }
    assert!((1..4).all(|i| machines[i].history() != machines[0].history()));

    // All of them end up on the first one's road. Nobody has the other three any more, and each of those had a vote.
    drop(machines);
    let mut machines: Vec<Machine> = (0..4).map(|i| {
        let ledger = folder.join(format!("ann-{}", i));
        fs::copy(folder.join("ann"), &ledger).unwrap();
        fs::copy(folder.join("ann.votes"), folder.join(format!("ann-{}.votes", i))).unwrap();
        let mut machine = network.machine(mints[i].keypair()).unwrap();
        machine.keep_ledger(&ledger).unwrap();
        machine.keep_promises(&promises(i)).unwrap();
        machine
    }).collect();
    (90..130).for_each(|turn| live_and_ask_one(&mut machines, turn));
    for machine in &machines {
        let now = machine.certain().unwrap().slot;
        assert!(now > 120, "nothing is settled after turn {}, and it was turn {} before", now - 1, before.slot - 1);
        assert_eq!(machine.history(), machines[0].history());
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_remembers_votes_of_those_who_joined_later() {
    let folder = std::env::temp_dir().join(format!("loomi-later-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (bank, mints) = (Mint::new(1), (0..5).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints[..4].iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank.keypair(), 10_000, &stakes, 0, 10, 0);
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    machines[0].keep_ledger(&folder.join("ann")).unwrap();
    let eve = mints[4].keypair();
    let gift = Transaction::new(&bank.keypair(), eve.pubkey(), 3_000, stamps.make(0));
    machines[0].submit(Event::Transaction(gift));
    (0..5).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3, 4], turn));
    // A road that leads nowhere, so the ledger alone doesn't say which way it went on.
    machines[0].submit(Event::Transaction(Transaction::new(&bank.keypair(), eve.pubkey(), 1, stamps.make(5))));
    for turn in 5..18 {
        live_through(&mut machines, &[0], turn);
        live_through(&mut machines, &[1, 2, 3, 4], turn);
    }
    machines[1].submit(Event::Transaction(Transaction::new_stake(&eve, 3_000, stamps.make(18))));
    (18..75).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3, 4], turn));
    assert_eq!(machines[0].stake(&eve.pubkey()), 3_000);
    let settled = machines[0].certain().unwrap().slot - 1;
    assert!(settled > 70);
    drop(machines);

    // The first four alone aren't enough for this. That eve has a say is only written in the ledger.
    let mut again = network.machine(mints[0].keypair()).unwrap();
    assert_eq!(again.keep_ledger(&folder.join("ann")).unwrap().settled, Some(settled));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_does_not_jump_between_two_roads_for_ever() {
    let (bank, mints) = (Mint::new(1), (0..5).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank.keypair(), 10_000, &stakes, 0, 10, 0);
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let dan = mints[3].keypair();
    let gift = Transaction::new(&bank.keypair(), dan.pubkey(), 5_000, stamps.make(0));
    machines[0].submit(Event::Transaction(gift));
    (0..13).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3, 4], turn));

    // Machine 5 told two stories and is gone, and dan's machine is cut off. On the side of the other three it is written
    // down that dan puts up a lot more. So there he has more than those three together, and on his own side he doesn't.
    let mallory = mints[4].keypair();
    let stories = two_votes(&mallory, &network, machines[0].history());
    machines.truncate(4);
    machines.iter_mut().for_each(|machine| drop(machine.receive(Message::Caught(stories.clone()), 13)));
    let put = Transaction::new_stake(&dan, 5_000, stamps.make(13));
    machines[0].submit(Event::Transaction(put));
    let lonely = Transaction::new(&bank.keypair(), dan.pubkey(), 1, stamps.make(13));
    machines[3].submit(Event::Transaction(lonely));
    for turn in 13..50 {
        live_through(&mut machines, &[0, 1, 2], turn);
        live_through(&mut machines, &[3], turn);
    }
    assert_eq!((machines[0].stake(&dan.pubkey()), machines[3].stake(&dan.pubkey())), (6_000, 1_000));

    // Now all hear of both roads. By the stakes on each of them, the other one is better.
    let (done, wait) = channel();
    spawn(move || {
        (50..75).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
        done.send(machines).unwrap();
    });
    let machines = wait.recv_timeout(Duration::from_secs(60)).expect("a machine never gets to the end of this");
    for machine in &machines {
        assert_eq!(machine.history(), machines[0].history());
        assert!(machine.certain().unwrap().slot > 65);
    }
}

#[test]
fn a_machine_that_only_heard_the_votes_can_still_prove_what_it_has() {
    let folder = std::env::temp_dir().join(format!("loomi-only-votes-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 10)).collect();
    let network = Network::open(&bank.keypair(), 10_000, &stakes);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let (anns, guests) = (folder.join("ann"), folder.join("guest"));
    machines[0].keep_ledger(&anns).unwrap();
    let key = KeyPair::new();
    let mut guest = network.machine(key).unwrap();
    guest.keep_ledger(&guests).unwrap();
    for turn in 0..10 {
        live_and_be_heard(&mut machines, turn).into_iter().for_each(|message| drop(guest.receive(message, turn)));
    }
    // Of the next two turns, only the votes get to the guest. Then the guest is switched off.
    for turn in 10..12 {
        for message in live_and_be_heard(&mut machines, turn) {
            if let Message::Vote(_) | Message::Pledge(_) = message {
                guest.receive(message, turn);
            }
        }
    }
    let settled = guest.certain().unwrap().clone();
    assert!(settled.slot > 10 && !guest.history().iter().any(|entry| entry.id == settled.id));
    drop((guest, machines));

    let look = |path: &std::path::Path| judge(&evidence(&network, &[("ann", &anns), ("the guest", path)]));
    let verdict = look(&guests);
    assert!(verdict.is_good(), "{}", verdict.explain().join("\n"));
    // It forgot nothing of what it heard either, so it knows what to ask for.
    let mut again = network.machine(KeyPair::new()).unwrap();
    let reopened = again.keep_ledger(&guests).unwrap();
    assert_eq!((reopened.turns, reopened.settled), (10, Some(settled.slot - 1)));

    // But if the end of the ledger is gone, that still shows.
    let bytes = fs::read(&anns).unwrap();
    let short = folder.join("short");
    fs::write(&short, &bytes[..bytes.len() / 2]).unwrap();
    fs::copy(folder.join("ann.votes"), folder.join("short.votes")).unwrap();
    let verdict = look(&short);
    assert!(verdict.about(Question::Whole).iter().any(|problem| problem.contains("isn't in there")),
        "{}", verdict.explain().join("\n"));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_wish_that_got_lost_is_said_again() {
    let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 10)).collect();
    let network = Network::open(&bank.keypair(), 10_000, &stakes);
    let stamps = Stamps::new(&network.seed, &stakes);
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    let mut banks = Wallet::new(bank.keypair(), network.seed, stakes.clone(), &[]).unwrap();
    banks.only_sign();
    for _ in 0..10 {
        let hidden = banks.hide(500);
        machines.iter_mut().for_each(|machine| drop(machine.submit(hidden.clone())));
    }
    (0..6).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));

    // The machine that hands out money is off when everyone else hears what ann and bob wish for.
    let (ann, bob) = (ReceiverKeys::new(), ReceiverKeys::new());
    let ask = |keys: &ReceiverKeys, work| {
        let mut wish = Wish::new(&keys.address(), 100, stamps.make(6)).unwrap();
        wish.dig_until(work);
        wish
    };
    let mut anns = ask(&ann, LEAST_WORK);
    let old = anns.clone();
    anns.dig_until(old.work() + 1);
    let bobs = ask(&bob, LEAST_WORK);
    for wish in &[&old, &anns, &bobs] {
        machines[1..].iter_mut().for_each(|machine| {
            assert_eq!(machine.receive(Message::Wish((*wish).clone()), 6), vec![]);
        });
    }
    (6..10).for_each(|turn| live_through(&mut machines, &[1, 2, 3], turn));

    // It comes back and knows nothing of that. All others say it again, so that doesn't tell it who heard
    // of it first. Of the two about ann's coin, they only say the better one.
    assert!(machines[0].open_tap(&bank.keypair(), 100, 3));
    let mut said: Vec<(usize, Wish)> = vec![];
    for turn in 10..20 {
        for i in 1..4 {
            // Something to look at. The real ones travel below.
            let mut copy = make(&mints[i]);
            copy.receive(Message::Wish(old.clone()), turn);
            copy.receive(Message::Wish(bobs.clone()), turn);
            copy.receive(Message::Wish(anns.clone()), turn);
            said.extend(copy.take_turn(turn).into_iter().filter_map(|message| match message {
                Message::Wish(wish) => Some((i, wish)),
                _ => None,
            }));
        }
    }
    for i in 1..4 {
        let own: Vec<&Wish> = said.iter().filter(|(who, _)| *who == i).map(|(_, wish)| wish).collect();
        assert_eq!(own.len(), 2, "machine {} says each of them once in ten turns", i);
        assert!(own.contains(&&anns) && own.contains(&&bobs));
    }
    (10..40).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    let hidden = |keys: &ReceiverKeys| Purse::new(machines[0].history(), &mints[0].pubkey(), keys).total();
    assert_eq!((hidden(&ann), hidden(&bob)), (100, 100));

    // Now they came true, and nobody mentions them any more.
    let mut late = vec![];
    for turn in 40..52 {
        machines.iter_mut().for_each(|machine| late.extend(machine.take_turn(turn)));
    }
    assert!(!late.iter().any(|message| if let Message::Wish(_) = *message { true } else { false }));
}

/// Start a program that asks for a password first. What it says goes to a file.
fn start_in(place: &std::path::Path, program: &str, args: &[&str], password: &str, said: &str) -> OnItsOwn {
    let said = place.join(said);
    let mut command = Command::new(program);
    command.current_dir(place).args(args).stdin(std::process::Stdio::piped());
    let mut child = command.stdout(fs::File::create(&said).unwrap()).spawn().unwrap();
    type_password(&mut child, password);
    OnItsOwn(child, said)
}

/// A program that says no before it asks has nobody left to hear this. Then whoever started it sees how it ended.
fn type_password(child: &mut std::process::Child, password: &str) {
    let line = format!("{}\n", password);
    let typed = std::io::Write::write_all(&mut child.stdin.as_mut().unwrap(), line.as_bytes());
    let is_gone = typed.as_ref().err().map_or(false, |err| err.kind() == std::io::ErrorKind::BrokenPipe);
    assert!(typed.is_ok() || is_gone, "{:?}", typed);
}

#[test]
fn a_program_may_say_no_before_it_hears_the_password() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_testnet"));
    command.current_dir(std::env::temp_dir()).arg(format!("loomi-nothing-here-{}", std::process::id()));
    command.stdin(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    // It has ended for sure. On a busy computer that can also happen between two lines of a test.
    while child.try_wait().unwrap().is_none() {
        sleep(Duration::from_millis(5));
    }
    type_password(&mut child, "otter");
    let done = child.wait_with_output().unwrap();
    assert!(!done.status.success());
    assert!(String::from_utf8_lossy(&done.stderr).contains("there is no test network in loomi-nothing-here"));
}

#[test]
fn a_whole_test_network_opens_with_one_command() {
    let folder = std::env::temp_dir().join(format!("loomi-testnet-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let testnet = env!("CARGO_BIN_EXE_testnet");
    let first_port = 11_000 + ((std::process::id() + 1_000) % 8_000) as u16;
    let is_free = |port: u16| UdpSocket::bind(("127.0.0.1", port)).is_ok();
    let port = (first_port..19_000).find(|port| (0..4).all(|i| is_free(port + i))).unwrap();
    let address = format!("127.0.0.1:{}", port);
    let network = start_in(&folder, testnet, &["net", &address], "otter", "said-net");
    network.wait_until_it_says("the network is on. give net/how-to-join.txt to whoever should join");
    network.wait_until_it_says("machine 1: it hands out test money, 100 test threads at a time");

    // All that a stranger does is what is on that page. These are its lines, word for word.
    let page = fs::read_to_string(folder.join("net").join("how-to-join.txt")).unwrap();
    let lines: Vec<Vec<String>> = page.lines()
        .filter_map(|line| line.trim().strip_prefix("cargo run --release --bin "))
        .map(|line| line.split_whitespace().map(String::from).collect()).collect();
    // The three after the first six are about coins, see `a_stranger_makes_a_coin_with_the_lines_on_the_page`. The last eight
    // are about markets. Mia and ann type the first five of those in `market-demo`, and dan types the next one in `price-demo`.
    assert_eq!(lines.len(), 9 + 8);
    let last: Vec<&str> = lines[9..].iter().map(|line| &line[1][..]).collect();
    assert_eq!(last, vec!["open-market", "price", "buy", "sell", "market", "candles", "candles-json", "since-json"]);
    let program = |name: &str| match name {
        "machine" => env!("CARGO_BIN_EXE_machine"),
        "wallet" => env!("CARGO_BIN_EXE_wallet"),
        _ => panic!("there is no program called {}", name),
    };
    let follow = |i: usize, said: &str| {
        let words: Vec<&str> = lines[i].iter().map(|word| &word[..]).collect();
        start_in(&folder, program(words[0]), &words[1..], "kettle", said)
    };
    let finish = |i: usize, more: &[&str]| {
        let mut words: Vec<&str> = lines[i].iter().map(|word| &word[..]).collect();
        words.extend(more);
        let mut wallet = start_in(&folder, program(words[0]), &words[1..], "kettle", "said-wallet");
        let status = wallet.0.wait().unwrap();
        let text = fs::read_to_string(&wallet.1).unwrap();
        assert!(status.success(), "{:?}\n{}", words, text);
        text
    };
    let machine = follow(0, "said-machine");
    machine.wait_until_it_says("settled up to turn");
    finish(1, &[]);
    assert!(finish(2, &[]).contains("100 test threads came in"));
    let text = finish(3, &[]);
    assert!(text.contains("in secret: 100") && text.contains("hidden-"), "{}", text);
    let friend = spelled::hidden(&ReceiverKeys::new().address());
    assert!(finish(4, &[&friend, "35"]).contains("you paid 35 threads in secret"));

    // With every gift there is, somebody would have less than a third of the stake.
    let paper = Invitation::read(&folder.join("net").join("invitation")).unwrap();
    let stake: i64 = paper.network.stakes().values().sum();
    let to_give: i64 = Accountant::replay(&paper.network.opening, &paper.network.seed, None).unwrap()
        .balances.values().sum();
    assert_eq!((paper.machines.len(), paper.needed()), (4, 3));
    assert!(to_give > 0 && to_give * 3 < stake + to_give);

    // The stranger switches off. Then the whole network is killed at once, without any warning. The four
    // machines notice that, and let go of their addresses.
    drop(machine);
    drop(network);
    let start = Instant::now();
    while !(0..4).all(|i| is_free(port + i)) {
        assert!(start.elapsed() < Duration::from_secs(20), "some machines didn't stop");
        sleep(Duration::from_millis(50));
    }
    // It doesn't make a second one over it, and a wrong password doesn't get far.
    let ends = |args: &[&str], password: &str| {
        !start_in(&folder, testnet, args, password, "said-no").0.wait().unwrap().success()
    };
    assert!(ends(&["net", &address], "otter") && ends(&["net"], "teapot") && ends(&["none"], "otter"));
    assert!(ends(&["high", "127.0.0.1:65534"], "otter") && !folder.join("high").exists());

    // Both go on from where they were.
    let network = start_in(&folder, testnet, &["net"], "otter", "said-again");
    network.wait_until_it_says("machine 4: it has ");
    network.wait_until_it_says("the network is on");
    let machine = follow(5, "said-machine-again");
    machine.wait_until_it_says("settled up to turn");
    assert!(finish(3, &[]).contains("in secret: 63"));
    assert!(finish(2, &[]).contains("this wallet has 163 threads in secret"));
    drop((machine, network));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_stranger_makes_a_coin_with_the_lines_on_the_page() {
    let folder = std::env::temp_dir().join(format!("loomi-coin-page-{}", std::process::id()));
    ["mia", "ben"].iter().for_each(|name| fs::create_dir_all(&folder.join(name)).unwrap());
    let home = homes_in(&folder, &["door"], 5_000).remove(0);
    let bank = key_file::open_or_create_locked(&folder.join("bank"), "otter").unwrap();
    let stakes = Some((home.card().key, 1_000)).into_iter().collect();
    let network = Network::open_with_stakes(&bank, 10_000, &stakes, 2, 600, 0).with_rules(VERSION);
    let paper = Invitation::new(network, Duration::from_millis(200), vec![home.card().clone()]).with_gift(50).unwrap();
    home.join(&paper).unwrap();
    let door = folder.join("door");
    let machine = OnItsOwn::start(&door, folder.join("said"));
    machine.wait_until_it_says("settled up to turn");

    // Both join in the same moment, on one computer. If one takes the port that the other one picked, that one picks
    // again. This does it slowly, because below it takes some luck.
    let address = home.card().address;
    let mut late = Home::create_near(&folder.join("late"), address).unwrap();
    let before = late.card().clone();
    let quicker = UdpSocket::bind(before.address);
    late.move_near(address).unwrap();
    assert!(late.card().address != before.address && late.card().key == before.key);
    assert_eq!(Home::open(&folder.join("late")).unwrap().card(), late.card());
    drop(quicker);

    // Mia and ben have nothing but the page. What it leaves for them to say comes at the end of a line.
    let page = guide(&home.card().address, &paper);
    let line = |start: &str| -> Vec<String> {
        let lines = page.lines().filter_map(|line| line.trim().strip_prefix("cargo run --release --bin "));
        let found: Vec<&str> = lines.filter(|line| line.starts_with(start)).collect();
        assert_eq!(found.len(), 1, "{:?} should be there once in\n{}", start, page);
        found[0].split_whitespace().map(String::from).collect()
    };
    let types = |who: &str, start: &str, more: &str| {
        let line = line(start);
        let program = match &line[0][..] {
            "machine" => env!("CARGO_BIN_EXE_machine"),
            "wallet" => env!("CARGO_BIN_EXE_wallet"),
            "explorer" => env!("CARGO_BIN_EXE_explorer"),
            _ => panic!("there is no program called {}", line[0]),
        };
        let words: Vec<&str> = line[1..].iter().map(|word| &word[..]).chain(more.split_whitespace()).collect();
        start_in(&folder.join(who), program, &words, "kettle", &format!("said-{}", line[1]))
    };
    let does = |who: &str, start: &str, more: &str, expected: &[&str]| {
        let mut done = types(who, start, more);
        let status = done.0.wait().unwrap();
        let text = fs::read_to_string(&done.1).unwrap();
        assert!(status.success(), "{} {}\n{}", start, more, text);
        expected.iter().for_each(|line| assert!(text.contains(line), "{:?} is missing in\n{}", line, text));
        text
    };
    let word = |text: &str, start: &str| -> String {
        text.split_whitespace().find(|word| word.starts_with(start)).unwrap().to_string()
    };
    let (mias, bens) = (types("mia", "machine join", ""), types("ben", "machine join", ""));
    let mia = does("mia", "wallet new", "", &[]);
    let ben = word(&does("ben", "wallet new", "", &[]), "open-");

    // She gets some money in secret, as from the tap, and has none in the open.
    let (bank, door) = (folder.join("bank"), door.to_str().unwrap());
    let bank = bank.to_str().unwrap();
    assert!(wallet_says("otter", &["hide", bank, door, "800"]).0);
    assert!(wallet_says("otter", &["pay", bank, door, &word(&mia, "hidden-"), "50"]).0);
    [&mias, &bens].iter().for_each(|machine| machine.wait_until_it_says("settled up to turn"));

    // The page gives an example for each, and those are what she types.
    ["1000 BOAT Paper Boat", "BOAT-1 open-... 25"].iter().for_each(|example| assert!(page.contains(example), "{}", page));
    does("mia", "wallet make-coin", "1000 BOAT Paper Boat", &["you made BOAT-1, Paper Boat. there are 1000 of it"]);
    does("mia", "wallet send-coin", &format!("BOAT-1 {} 25", ben), &["you sent 25 of BOAT-1, Paper Boat"]);
    does("ben", "explorer coin", "BOAT",
        &["coin BOAT-1, Paper Boat", &format!("made by {}", word(&mia, "open-")), "there are 1000 of it"]);
    let text = does("ben", "wallet show", "", &["coin BOAT-1, Paper Boat"]);
    assert!(text.lines().any(|line| line.starts_with("of the coin coin-") && line.ends_with(": 25")), "{}", text);

    // Coins aren't private like payments are, and the page says so before anybody makes one.
    let warning = page.find("coins that people make are not private").expect("the page doesn't say what others see");
    assert!(warning < page.find("wallet make-coin").unwrap());
    drop((mias, bens, machine));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_hard_day_can_be_played_again() {
    // The same number breaks the same things at the same time, and another one others.
    let plan = HardDay::new(7, 1_000, 4, 6);
    assert_eq!(plan, HardDay::new(7, 1_000, 4, 6));
    assert_ne!(plan.crashes, HardDay::new(8, 1_000, 4, 6).crashes);
    assert!(plan.crashes.len() > 10 && plan.splits.len() > 5);
    for crash in &plan.crashes {
        let on = |turn, after| plan.is_on(crash.machine, turn, after);
        assert!(!on(crash.from, crash.after) && !on(crash.to - 1, 0) && on(crash.to, 0));
        assert!(crash.after == 0 || on(crash.from, crash.after - 1));
    }
    // In the end all are on, and nothing is cut any more.
    assert!((0..6).all(|i| plan.is_on(i, 1_000, 0)) && plan.is_enough(1_000));

    // It takes three of the four that vote, and they have to hear each other.
    let mut day = plan;
    let off = |machine| Crash { machine, from: 10, after: 500, to: 20 };
    let cut = |side: &[usize]| Split { side: side.to_vec(), from: 30, to: 40 };
    day.crashes = vec![off(0), off(5)];
    day.splits = vec![cut(&[1, 4])];
    assert_eq!(day.awake(50), vec![(0, 50)]);
    day.crashes.push(off(3));
    day.splits = vec![cut(&[0, 1, 4])];
    assert_eq!(day.awake(50), vec![(0, 9), (20, 29), (40, 50)]);

    // What is in the folder of a machine says the same as the plan. This is how its line is then.
    let bind = || {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        Arc::new(socket)
    };
    let sockets: Vec<_> = (0..6).map(|_| bind()).collect();
    let addrs: Vec<SocketAddr> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let at_turn = |turn: u64| Clock::new(SystemTime::now() - Duration::from_secs(1_000 * turn), Duration::from_secs(1_000));
    for (turn, is_cut) in vec![(29, false), (30, true), (39, true), (40, false)] {
        let road = written_and_read(&day.weather(0, &addrs)).over(sockets[0].clone(), at_turn(turn));
        // What arrives has to be from this turn. If it should come, say it again until it does.
        let hears = |i: usize, patience: Duration| {
            let hello = [turn as u8];
            let start = Instant::now();
            let (mut in_there, mut out_there, mut buffer) = (false, false, [0; 100]);
            while start.elapsed() < patience && !(in_there && out_there) {
                sockets[i].send_to(&hello, addrs[0]).unwrap();
                road.send_to(&hello, addrs[i]).unwrap();
                sleep(Duration::from_millis(20));
                while let Ok((_, from)) = road.recv_from(&mut buffer) {
                    in_there |= from == addrs[i] && buffer[0] == hello[0];
                }
                while Road::recv_from(&*sockets[i], &mut buffer).is_ok() {
                    out_there |= buffer[0] == hello[0];
                }
            }
            (in_there, out_there)
        };
        let long = Duration::from_secs(30);
        assert_eq!((hears(1, long), hears(4, long)), ((true, true), (true, true)));
        for i in vec![2, 3, 5] {
            let patience = if is_cut { Duration::from_millis(300) } else { long };
            assert_eq!(hears(i, patience), (!is_cut, !is_cut), "machine {} in turn {}", i, turn);
        }
    }
}

/// What comes out again after it was written to a file.
fn written_and_read(weather: &Weather) -> Weather {
    let path = std::env::temp_dir().join(format!("loomi-weather-{}", std::process::id()));
    fs::write(&path, weather.to_bytes()).unwrap();
    let read = Weather::read(&path).unwrap().unwrap();
    assert_eq!(read, *weather);
    fs::remove_file(&path).unwrap();
    assert_eq!(Weather::read(&path).unwrap(), None);
    read
}

#[test]
fn people_without_a_script_live_through_a_hard_day() {
    // The first number with which a machine is killed and the network is cut in two within these turns.
    let turns = 50;
    let is_hard = |plan: HardDay| !plan.splits.is_empty() && plan.crashes.iter().any(|crash| crash.machine < 4);
    let number = (1..).find(|number| is_hard(HardDay::new(*number, turns, 4, 6))).unwrap();
    let (number, turns) = (number.to_string(), turns.to_string());
    let run = Command::new(env!("CARGO_BIN_EXE_long-run")).args(&[&number, &turns]).output().unwrap();
    let text = String::from_utf8(run.stdout).unwrap();
    assert!(run.status.success(), "{}\n{}", text, String::from_utf8_lossy(&run.stderr));
    for line in &[
        &format!("the number of this run is {}", number)[..],
        " is killed",
        "the network is cut in two",
        "the network is whole again",
        "the checker reads all 6 ledgers",
        "yes: every machine has the same history",
        "yes: nothing that was settled ever went away again",
        "yes: every wallet has what the ledger says",
        "nothing went wrong in this run",
    ] {
        assert!(text.contains(line), "{:?} is missing in\n{}", line, text);
    }
    assert!(!text.contains("no, this isn't true"), "{}", text);
    // This is also what the totals are made from.
    let counts = Run::read(&text).unwrap().counts;
    assert_eq!((counts.runs, counts.good, counts.unfinished), (1, 1, 0));
    assert!(counts.kills > 0 && counts.cuts > 0 && counts.turns > 50 && counts.written >= counts.private, "{:?}", counts);
}

#[test]
fn the_totals_of_many_runs_leave_nothing_out() {
    let start = |number| format!("the number of this run is {0}. to play it again: long-run {0} 300\n", number);
    let end = |kills, written| format!("turn 9: machine 3 is killed\n\
        machines were killed {} times, and the network was cut in two 4 times. enough machines were there in 286 of \
        3600 turns\n  yes: every machine has the same history\n\n\
        {} things are written down up to turn 372, and 57 of them are payments in secret\n", kills, written);
    let good = format!("{}{}nothing went wrong in this run\n", start(1), end(10, 135));
    let bad = format!("{}{}  no, this isn't true: every wallet has what the ledger says\n    ann has 3 too much\n\
        something went wrong in this run\n", start(2), end(19, 146));
    let stopped = format!("{}turn 9: machine 3 is killed\n", start(3));

    let folder = std::env::temp_dir().join(format!("loomi-totals-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let total = |texts: &[&str]| {
        let paths: Vec<_> = (0..texts.len()).map(|i| folder.join(i.to_string())).collect();
        paths.iter().zip(texts).for_each(|(path, text)| fs::write(path, text).unwrap());
        let run = Command::new(env!("CARGO_BIN_EXE_long-run")).arg("total").args(&paths).output().unwrap();
        (run.status.success(), String::from_utf8(run.stdout).unwrap())
    };
    let (is_done, text) = total(&[&good, &bad, &stopped]);
    assert!(is_done, "{}", text);
    for line in &[
        "3 runs, and nothing went wrong in 1 of them",
        "on for 7200 turns of a second. that is 2 hours and 0 minutes",
        "machines were killed 29 times, and networks were cut in two 8 times",
        "281 things were written down, and 114 of them were payments in secret",
        "1 never got to the end",
        "long-run 2 300: no, this isn't true: every wallet has what the ledger says",
        "long-run 3 300: it never got to its end",
    ] {
        assert!(text.contains(line), "{:?} is missing in\n{}", line, text);
    }
    assert!(!text.contains("long-run 1 300"), "{}", text);
    // What isn't from a run isn't quietly left out either.
    assert!(!total(&[&good, "hello"]).0);
    assert_eq!(tally::explain(&[Run::read(&good).unwrap()]).len(), 4);
    fs::remove_dir_all(&folder).unwrap();
}

/// How somebody far away sees a rented server. They send to its address on the internet, and what is in front of
/// the server passes that on to the real one. The server sees them at 127.0.0.2, which stands for far away.
#[cfg(target_os = "linux")]
struct FarAway(UdpSocket);

#[cfg(target_os = "linux")]
const SERVER: [u8; 4] = [192, 0, 2, 1];

#[cfg(target_os = "linux")]
impl Road for FarAway {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> std::io::Result<usize> {
        assert_eq!(to.ip(), std::net::IpAddr::from(SERVER), "nobody from outside can get there");
        self.0.send_to(packet, ("127.0.0.1", to.port()))
    }

    fn recv_from(&self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        let (len, from) = self.0.recv_from(buffer)?;
        Ok((len, SocketAddr::from((SERVER, from.port()))))
    }

    fn has_more(&self) -> bool {
        self.0.set_nonblocking(true).unwrap();
        let has_more = self.0.peek(&mut [0; 2_048]).is_ok();
        self.0.set_nonblocking(false).unwrap();
        has_more
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.0.local_addr()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_rented_server_can_run_a_network_at_an_address_it_does_not_have() {
    let folder = std::env::temp_dir().join(format!("loomi-rented-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let first_port = 21_000 + ((std::process::id() + 3_000) % 8_000) as u16;
    let is_free = |port: u16| UdpSocket::bind(("0.0.0.0", port)).is_ok();
    let port = (first_port..30_000).find(|port| (0..4).all(|i| is_free(port + i))).unwrap();
    // No computer has this address. It is reserved for examples (RFC 5737).
    let at = |i: u16| SocketAddr::from((SERVER, port + i));
    assert!(UdpSocket::bind(at(0)).is_err());
    let testnet = env!("CARGO_BIN_EXE_testnet");
    let network = start_in(&folder, testnet, &["net", &at(0).to_string()], "otter", "said-net");
    // The machines are on the same computer, and find each other although nothing sent to that address
    // ever comes back here.
    network.wait_until_it_says("192.0.2.1 isn't an address of this computer");
    network.wait_until_it_says("the network is on");
    network.wait_until_it_says("machine 1: it has 999999968 test threads left to give");
    let page = fs::read_to_string(folder.join("net").join("how-to-join.txt")).unwrap();
    assert!(page.contains(&format!("join my-machine {}", at(1))), "{}", page);

    // A wallet on the server itself reaches the machine there in the same way.
    let says = |words: &[&str]| {
        let mut wallet = start_in(&folder, env!("CARGO_BIN_EXE_wallet"), words, "kettle", "said-wallet");
        let status = wallet.0.wait().unwrap();
        let text = fs::read_to_string(&wallet.1).unwrap();
        assert!(status.success(), "{:?}\n{}", words, text);
        text
    };
    says(&["new", "wallet"]);
    assert!(says(&["ask", "wallet", "net/machine-2"]).contains("100 test threads came in"));

    // Somebody far away joins. They hear of all four at the address that they can reach, and not at one that only
    // works on the server.
    let far_away = || {
        let socket = UdpSocket::bind("127.0.0.2:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        Arc::new(FarAway(socket))
    };
    let paper = Invitation::read(&folder.join("net").join("invitation")).unwrap();
    assert!(paper.machines.iter().zip(0..).all(|(card, i)| card.address == at(i)));
    let guest = paper.network.machine(KeyPair::new()).unwrap();
    let node = Node::start_on(guest, far_away(), &[at(1)], paper.clock()).unwrap();
    let start = Instant::now();
    let is_there = |node: &Node| {
        let mut others = node.others();
        others.sort();
        let settled = node.look(|machine| machine.certain().map_or(0, |vote| vote.slot));
        others == (0..4).map(at).collect::<Vec<_>>() && settled > 5
    };
    while !is_there(&node) {
        assert!(start.elapsed() < Duration::from_secs(60), "it only knows {:?}", node.others());
        sleep(Duration::from_millis(50));
    }
    // A wallet out there can pay. The payment has to get to all of them for that.
    let mut wallet =
        Wallet::new(KeyPair::new(), paper.network.seed, paper.network.stakes(), &[at(3)]).unwrap();
    wallet.use_road(far_away());
    wallet.lock(&paper.network.opening[1].id, &paper.machines);
    wallet.learn(&paper.network);
    wallet.it_is(paper.clock().turn().unwrap());
    let patience = Duration::from_secs(30);
    assert!(wallet.hand_to_one(patience).is_some());
    let wish = wallet.wish(100, LEAST_WORK);
    let (opening, length) = (&paper.network.opening, paper.network.hashes_per_turn);
    while wallet.purse(opening, length, patience).map_or(0, |purse| purse.total()) < 100 {
        assert!(start.elapsed() < Duration::from_secs(90), "the wish got lost");
        wallet.ask(&wish);
        sleep(Duration::from_millis(500));
    }
    node.stop();
    drop(network);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_payment_in_the_last_turn_of_a_period_is_not_too_early() {
    let (bank, mint) = (KeyPair::new(), Mint::new(10));
    let stakes: HashMap<_, _> = vec![(mint.pubkey(), 1_000)].into_iter().collect();
    let network = Network::open_with_stakes(&bank, 1_000, &stakes, 0, 10, 0);
    // Turn 9 is written and certain, and it isn't over. It is the last one of its period, and it goes on
    // for long enough to look at it.
    let mut machine = network.machine(mint.keypair()).unwrap();
    (0..10).for_each(|turn| drop(machine.take_turn(turn)));
    assert_eq!(machine.certain().unwrap().slot, 10);
    let length = Duration::from_secs(100);
    let clock = Clock::new(SystemTime::now() - length * 9 - Duration::from_secs(5), length);
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let node = Node::start(machine, socket, &[], clock).unwrap();

    // A wallet that has read all of that makes a payment. Its stamp was for the next period, so everyone
    // refused it.
    let mut wallet = Wallet::new(bank, network.seed, stakes, &[node.addr()]).unwrap();
    wallet.learn(&network);
    wallet.only_sign();
    let patience = Duration::from_secs(20);
    assert!(wallet.purse(&network.opening, network.hashes_per_turn, patience).is_some());
    let bob = KeyPair::new().pubkey();
    assert!(node.submit(wallet.pay(bob, 1)));
    // The same if it has a clock.
    wallet.it_is(9);
    assert!(node.submit(wallet.pay(bob, 2)));
    node.stop();
}

#[test]
fn a_stranger_can_follow_a_coin_until_it_hides() {
    let mint = Mint::new(1_000);
    let (seed, bank) = (mint.seed(), mint.keypair());
    let (ann, bob, carol) = (ReceiverKeys::new(), ReceiverKeys::new(), ReceiverKeys::new());
    let mut acc = Accountant::new_from_entries(mint.create_entries(), None);
    let mut history = mint.create_entries();
    // The first of these is for ann, and the others are there to hide among.
    let mut coins = vec![];
    for i in 0..9 {
        let (coin, note) = CoinNote::new(&ann.address(), 100).unwrap();
        coins.push(note.open(&ann, &coin.commitment()).unwrap().0);
        let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), hash(&[i]));
        acc.process_hidden_deposit(deposit).unwrap();
    }
    // Ann pays bob and bob pays carol, and both name the coin that they use.
    let pay = |acc: &mut Accountant, coin: &Coin, to: &ReceiverKeys, id: Hash| {
        let payment = AddressedPayment::new(&[coin.clone()], &[(to.address(), 100)], &id).unwrap();
        acc.process_addressed_payment(payment.clone(), id).unwrap();
        payment.coins_for(to).remove(0).0
    };
    let bobs = pay(&mut acc, &coins[0], &bob, hash(b"one"));
    let carols = pay(&mut acc, &bobs, &carol, hash(b"two"));
    // Carol pays in a ring. The other seven in it are ann's.
    let names: Vec<_> = Some(&carols).into_iter().chain(&coins[1..8]).map(Coin::commitment).collect();
    let ring = acc.hidden_coins.members(&names).unwrap();
    let to = [(ann.address(), 100)];
    let hidden = RingPayment::new(&[(carols.clone(), ring)], &to, &hash(b"three")).unwrap();
    let last = hidden.hidden.payment.outputs[0].amount;
    acc.process_ring_payment(hidden, hash(b"three")).unwrap();
    record(acc, &mut history);

    // Whoever knows ann's coin finds the two payments that named it, and what came out of it.
    let used_and_made = |history: &[Entry], coin: &Coin| -> Vec<_> {
        let steps = Stranger::new(history).trail(history, &coin.commitment());
        steps.into_iter().map(|step| (step.used, step.made)).collect()
    };
    let (first, second, third) = (coins[0].commitment(), bobs.commitment(), carols.commitment());
    let named = vec![(vec![first], vec![second]), (vec![second], vec![third])];
    assert_eq!(used_and_made(&history, &coins[0]), named);
    // It ends where carol's coin hides among seven others. None of those is on the trail either.
    assert_eq!(used_and_made(&history, &carols), vec![]);
    assert_eq!(used_and_made(&history, &coins[1]), vec![]);

    // Later all of the seven are spent in the open. Then only carol's coin is left in the ring, and the
    // trail goes on. So one who names a coin gives away more than their own.
    let mut acc = Accountant::replay(&history, &seed, None).unwrap();
    for (i, coin) in coins[1..8].iter().enumerate() {
        pay(&mut acc, coin, &bob, hash(&[100 + i as u8]));
    }
    record(acc, &mut history);
    let longer = used_and_made(&history, &coins[0]);
    assert_eq!((&longer[..2], &longer[2]), (&named[..], &(vec![third], vec![last])));
    assert_eq!(longer.len(), 3);
}

#[test]
fn a_machine_that_tells_two_stories_loses_its_stake() {
    let bank = KeyPair::new();
    let (network, mints) = open_with_stakes(&bank, &[1_000; 5]);
    let keys: Vec<PublicKey> = mints.iter().map(|mint| mint.pubkey()).collect();
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let all = [0, 1, 2, 3, 4];
    let liar = &mints[4];
    let theft = (2..).find(|turn| machines[0].leader(*turn) == liar.pubkey()).unwrap();
    assert!(theft < 60);
    (0..theft).for_each(|turn| live_through(&mut machines, &all, turn));

    // It is the liar's turn. It tells two machines that ann got the money, and the others that ben did.
    let schedule = LeaderSchedule::new(&network.stakes(), network.seed).unwrap();
    let rules = TurnRules::new(schedule, network.hashes_per_turn);
    let history = machines[0].history().to_vec();
    let tell = |to: PublicKey| {
        let payment = Transaction::new(&liar.keypair(), to, 0, stamps.make(theft));
        let events = vec![Event::Transaction(payment)];
        rules.write(&history, &liar.keypair(), theft, events).unwrap()
    };
    let (one, other) = (tell(keys[0]), tell(keys[1]));
    assert!(one != other);
    for (turn, to) in vec![(&one, [0, 1]), (&other, [2, 3])] {
        for piece in turn.cut(&liar.keypair()).unwrap() {
            to.iter().for_each(|i| drop(machines[*i].receive(Message::Piece(piece.clone()), theft)));
        }
    }
    let honest = [0, 1, 2, 3];
    let end = (theft / 10 + 1) * 10 + 5;
    (theft + 1..end).for_each(|turn| live_through(&mut machines, &honest, turn));

    // They compared what they heard, and the liar's own two signatures are in the ledger now. Its stake
    // is on its way out, half of it is gone, and one of the others got a small reward.
    let caught = |machine: &Machine| -> Vec<PublicKey> {
        let events = machine.history().iter().flat_map(|entry| &entry.events);
        events.filter_map(|event| match *event {
            Event::Caught { ref stories, by } => {
                assert!(stories.verify() && stories.liar() == keys[4]);
                Some(by)
            }
            _ => None,
        }).collect()
    };
    let by = caught(&machines[0]);
    assert_eq!(by.len(), 1);
    for machine in &machines[..4] {
        assert!(machine.history() == machines[0].history());
        assert_eq!(caught(machine), by);
        let paid: Vec<i64> = keys.iter().map(|key| machine.balance(key)).collect();
        let expected: Vec<i64> = keys.iter().map(|key| if *key == by[0] { 31 } else { 0 }).collect();
        assert_eq!(paid, expected);
    }
    // Soon it has no turns, and what it signs doesn't count. The four go on without it.
    let later = end + 30;
    (end..later).for_each(|turn| live_through(&mut machines, &honest, turn));
    assert_eq!(machines[0].staked(), keys[..4].iter().cloned().collect());
    assert!((later..later + 100).all(|turn| machines[0].leader(turn) != keys[4]));
    assert!(machines[0].certain().unwrap().slot + 5 > later);

    // It can't come back with the same key, and nobody can show the same thing twice.
    let id = || stamps.make(later);
    hand_to_all(&mut machines, &honest, Transaction::new(&bank, keys[4], 700, id()));
    hand_to_all(&mut machines, &honest, Transaction::new_stake(&liar.keypair(), 700, id()));
    let again = Event::Caught {
        stories: machines[0].caught()[0].clone(),
        by: keys[0],
    };
    machines[0].submit(again);
    (later..later + 5).for_each(|turn| live_through(&mut machines, &honest, turn));
    assert_eq!((machines[0].balance(&keys[4]), caught(&machines[0]).len()), (700, 1));

    // After the wait there is nothing left to give back: with a fifth of the stake, one is enough to lose
    // all. No money is missing, and it says in plain words what happened.
    let last = later / 10 * 10 + 269;
    live_through(&mut machines, &honest, last);
    let copy = Accountant::replay(machines[1].history(), &network.seed, None).unwrap();
    assert_eq!(copy.get_balance(&keys[4]), Some(700));
    assert_eq!((copy.staked(), copy.destroyed()), (4_000, 1_000 - 31));
    let open: i64 = copy.balances.values().sum();
    assert_eq!(open as u64 + copy.staked() + copy.destroyed(), 15_000);
    let words = explain(machines[1].history(), &network.seed).join("\n");
    assert!(words.contains("signed two different stories about turn"), "{}", words);

    // A proof has to be real. One signature isn't two stories, and nobody can sign for somebody else.
    let mut false_proof = machines[0].caught()[0].clone();
    if let TwoStories::Turns { ref mut leader, .. } = false_proof {
        *leader = keys[0];
    }
    assert!(!Event::Caught { stories: false_proof, by: keys[1] }.verify());
}

#[test]
fn a_group_that_lies_together_loses_more_than_one_alone() {
    // One big machine and four small ones. Each turn is two hashes here, and nobody draws who writes.
    let (bank, big) = (KeyPair::new(), KeyPair::new());
    let small: Vec<KeyPair> = (0..4).map(|_| KeyPair::new()).collect();
    let mut stakes: HashMap<_, _> = small.iter().map(|key| (key.pubkey(), 100)).collect();
    stakes.insert(big.pubkey(), 2_000);
    let network = Network::open_with_stakes(&bank, 1_000, &stakes, 0, 10, 0);
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let add = |history: &mut Vec<Entry>, events: Vec<Event>| {
        let last = history[history.len() - 1].id;
        history.push(Entry { num_hashes: 2, id: next_hash(&last, 2, &events), events });
    };
    let vote = |key: &KeyPair, history: &[Entry]| {
        SignedVote::new(&mut Tower::new(network.seed, 2), key, history).unwrap()
    };
    // Each liar votes for two histories that are as long.
    let story = |to: PublicKey| {
        let mut history = network.opening.clone();
        let payment = Transaction::new(&bank, to, 1, stamps.make(0));
        add(&mut history, vec![Event::Transaction(payment)]);
        history
    };
    let (one, other) = (story(big.pubkey()), story(small[0].pubkey()));
    let lie = |key: &KeyPair| {
        let stories = TwoStories::from_votes(&vote(key, &one), &vote(key, &other)).unwrap();
        Event::Caught { stories, by: bank.pubkey() }
    };
    // They are caught in turn 0. In the next period big confirms that they are out, and is enough for
    // that although it lost nobody's trust but theirs. Then everyone waits.
    let live = |liars: &[KeyPair], turns: usize| {
        let mut history = network.opening.clone();
        add(&mut history, liars.iter().map(&lie).collect());
        (1..11).for_each(|_| add(&mut history, vec![]));
        let here = vote(&big, &history);
        add(&mut history, vec![Event::Here(here)]);
        while history.len() < turns + 2 {
            add(&mut history, vec![]);
        }
        Accountant::replay(&history, &network.seed, None).unwrap()
    };
    let has = |acc: &Accountant, key: &KeyPair| acc.get_balance(&key.pubkey()).unwrap_or(0);
    // The one who shows it gets 3 of the 100 at once. The rest is decided after 23 periods.
    let early = live(&small[..1], 229);
    assert_eq!((has(&early, &small[0]), early.staked(), early.destroyed()), (0, 2_350, 47));
    let voters: HashSet<PublicKey> = early.voters().keys().cloned().collect();
    assert!(!voters.contains(&small[0].pubkey()) && voters.contains(&small[1].pubkey()));
    let alone = live(&small[..1], 230);
    assert_eq!((has(&alone, &small[0]), alone.destroyed()), (38, 47 + 12));
    let two = live(&small[..2], 230);
    assert_eq!((has(&two, &small[0]), has(&two, &small[1])), (25, 25));
    let four = live(&small, 230);
    assert_eq!(small.iter().map(|key| has(&four, key)).sum::<i64>(), 0);
    assert_eq!((four.destroyed(), has(&four, &bank)), (400 - 12, 1_000 + 12));
    assert_eq!(four.voters().len(), 1);

    // Two pledges are proof too, and a vote and a pledge for the same thing are not.
    let honest = vote(&small[0], &one);
    assert!(TwoStories::from_votes(&honest, &honest).is_none());
    assert!(TwoStories::from_pledges(&honest, &vote(&small[0], &other)).is_none());
}

#[test]
fn a_machine_that_stays_off_loses_a_little() {
    let bank = KeyPair::new();
    let mints: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let keys: Vec<PublicKey> = mints.iter().map(|mint| mint.pubkey()).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (*key, 1_000)).collect();
    // Each of them earns 100 in a period of 10 turns.
    let network = Network::open_with_stakes(&bank, 10_000, &stakes, 0, 10, 400);
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    let books = |machine: &Machine| {
        let acc = Accountant::replay(machine.history(), &network.seed, None).unwrap();
        let open: i64 = acc.balances.values().sum();
        assert_eq!(open as u64 + acc.staked() + acc.destroyed(), 14_000 + acc.earned());
        (machine.balance(&keys[0]), machine.balance(&keys[3]), acc.staked(), acc.destroyed())
    };

    // Dan is there in the first period and off in the next three. The first one that he misses only
    // costs him what he would have earned. Each one after that also takes as much from his stake.
    (0..10).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    assert_eq!(books(&machines[0]), (100, 100, 4_000, 0));
    (10..40).for_each(|turn| live_through(&mut machines, &[0, 1, 2], turn));
    // He comes back, reads what he missed, and earns again. Nobody got what he lost.
    (40..53).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    for machine in &machines {
        assert!(machine.history() == machines[0].history());
        assert_eq!(books(machine), (500, 200, 3_800, 200));
        // He has a little less to say too, but only once the others have confirmed that.
        assert_eq!((machine.stake(&keys[0]), machine.stake(&keys[3])), (1_000, 900));
    }
    (53..63).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    assert_eq!(machines[3].stake(&keys[3]), 800);
    assert_eq!((books(&machines[3]).2, books(&machines[3]).3), (3_800, 200));

    // The same without machines, to say exactly who is there in which period. Something else can be
    // written at the start of one.
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let add = |history: &mut Vec<Entry>, events: Vec<Event>| {
        let last = history[history.len() - 1].id;
        history.push(Entry { num_hashes: 2, id: next_hash(&last, 2, &events), events });
    };
    let live = |periods: &[&[usize]], (when, event): (usize, Option<Event>)| {
        let mut history = network.opening.clone();
        for (period, here) in periods.iter().enumerate() {
            let first = event.iter().filter(|_| period == when).cloned().collect();
            add(&mut history, first);
            let vote = |i: &usize| {
                let tower = &mut Tower::new(network.seed, 2);
                Event::Here(SignedVote::new(tower, &mints[*i].keypair(), &history).unwrap())
            };
            let votes = here.iter().map(vote).collect();
            add(&mut history, votes);
            (2..10).for_each(|_| add(&mut history, vec![]));
        }
        Accountant::replay(&history, &network.seed, None).unwrap()
    };
    let (all, three, two): (&[usize], &[usize], &[usize]) = (&[0, 1, 2, 3], &[0, 1, 2], &[0, 1]);
    let lost = |periods: &[&[usize]]| live(periods, (0, None)).destroyed();
    assert_eq!(lost(&[three]), 0);
    assert_eq!(lost(&[three, three, three]), 200);
    // Being off now and then costs no stake.
    assert_eq!(lost(&[three, all, three, all, three]), 0);
    // If a third or more can't be heard, nobody can tell who is off and who is cut off. So nobody loses
    // anything, until enough of them are back.
    assert_eq!(lost(&[two, two, two, two]), 0);
    assert_eq!(lost(&[two, two, three, three]), 100);

    // Someone who wants to leave has to be there as long as they count. Dan asks in the first period,
    // still counts in two more, and misses all three. Two of them cost him something. He gets the rest
    // back when it isn't locked any more.
    let leave = Transaction::new_stake_withdrawal(&mints[3].keypair(), 1_000, stamps.make(0));
    let leave = (0, Some(Event::Transaction(leave)));
    let mut periods = vec![three; 3];
    periods.resize(23, &[]);
    let left = live(&periods, leave);
    assert_eq!((left.get_balance(&keys[3]), left.staked(), left.destroyed()), (Some(800), 3_000, 200));

    // What a liar loses also changes who counts only once it is confirmed. Before that, two histories
    // could end up with different voters for the same turn.
    let story = |to: usize| {
        let mut history = network.opening.clone();
        let payment = Transaction::new(&bank, keys[to], 1, stamps.make(0));
        add(&mut history, vec![Event::Transaction(payment)]);
        SignedVote::new(&mut Tower::new(network.seed, 2), &mints[3].keypair(), &history).unwrap()
    };
    let stories = TwoStories::from_votes(&story(0), &story(1)).unwrap();
    let caught = (1, Some(Event::Caught { stories, by: keys[0] }));
    let weight = |acc: Accountant| acc.voters().get(&keys[3]).cloned();
    assert_eq!(weight(live(&[all, three, three], caught.clone())), Some(1_000));
    assert_eq!(weight(live(&[all, three, three, &[]], caught)), None);
}

/// Something at an address that answers whatever comes in, until the test is over.
fn answer_with<F: FnMut(Message) -> Vec<Message> + Send + 'static>(mut answer: F) -> SocketAddr {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap();
    spawn(move || {
        let mut buffer = vec![0; 65_536];
        while let Ok((len, from)) = socket.recv_from(&mut buffer) {
            for message in answer(deserialize(&buffer[..len]).unwrap()) {
                let _ = socket.send_to(&serialize(&message).unwrap(), from);
            }
        }
    });
    addr
}

#[test]
fn a_wallet_follows_the_voters_as_they_change() {
    let bank = Mint::new(10);
    let (network, mints) = open_with_stakes(&bank.keypair(), &[1_000, 1_000, 1_000, 0]);
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let patience = Duration::from_secs(20);

    // The three that opened the network leave, and dan stays. Everyone votes, and it is written down.
    let on = [0, 1, 2, 3];
    let dan = mints[3].keypair();
    live_through(&mut machines, &on, 0);
    let gift = Transaction::new(&bank.keypair(), dan.pubkey(), 3_000, stamps.make(0));
    hand_to_all(&mut machines, &on, gift);
    hand_to_all(&mut machines, &on, Transaction::new_stake(&dan, 3_000, stamps.make(0)));
    (1..5).for_each(|turn| live_through(&mut machines, &on, turn));
    for mint in &mints[..3] {
        let take = Transaction::new_stake_withdrawal(&mint.keypair(), 1_000, stamps.make(0));
        hand_to_all(&mut machines, &on, take);
    }
    (5..35).for_each(|turn| live_through(&mut machines, &on, turn));
    let bob = KeyPair::new().pubkey();
    let paid = Transaction::new(&bank.keypair(), bob, 70, stamps.make(35));
    live_through(&mut machines, &[3], 35);
    hand_to_all(&mut machines, &[3], paid.clone());
    (36..45).for_each(|turn| live_through(&mut machines, &[3], turn));

    // Only dan is there to ask. His proof means nothing to somebody who counts the first stakes.
    let paid = Event::Transaction(paid);
    assert_eq!(machines[3].staked(), vec![dan.pubkey()].into_iter().collect());
    assert!(machines[3].find(&paid.seal()).unwrap().verify(&network.stakes()).is_none());
    let honest = Arc::new(Mutex::new(machines.pop().unwrap()));
    let at_dan = {
        let honest = honest.clone();
        answer_with(move |message| {
            let mut machine = honest.lock().unwrap();
            let now = machine.history().len() as u64 - 2;
            machine.receive(message, now)
        })
    };
    let open = |machines: &[SocketAddr]| {
        let mut wallet =
            Wallet::new(bank.keypair(), network.seed, network.stakes(), machines).unwrap();
        wallet.learn(&network);
        wallet
    };
    // This wallet knows the opening, and finds out by itself that dan is the one who counts now.
    let wallet = open(&[at_dan]);
    let proof = wallet.prove(&paid, patience).expect("no proof came");
    assert_eq!(proof.votes[0].voter, dan.pubkey());
    assert_eq!(wallet.balance_of(&bob, patience), Some(70));
    assert_eq!(wallet.lies(&at_dan), 0);
    let (opening, length) = (&network.opening, network.hashes_per_turn);
    assert_eq!(wallet.everything(opening, length, patience).unwrap().1, 10_000 - 3_000 - 70);

    // Time goes on, and it only has to read what is new.
    for turn in 45..75 {
        honest.lock().unwrap().take_turn(turn);
    }
    assert_eq!(wallet.balance_of(&bob, patience), Some(70));
    // Somebody who starts with everything at once comes to the same history.
    let visitor = Visitor::new(network.stakes(), &[at_dan]).unwrap();
    let history = visitor.whole_history(opening, length, patience).unwrap();
    assert!(history == honest.lock().unwrap().history());

    // Mallory writes a history in which she puts up more than all others, and signs it alone. But
    // none of the first voters confirmed that.
    let mallory = Mint::new(10);
    let stake = Transaction::new_stake(&mallory.keypair(), 1_000_000, stamps.make(0));
    let mut fake = opening.clone();
    for turn in 0..45 {
        let last = fake[fake.len() - 1].id;
        let events = if turn == 0 { vec![Event::Transaction(stake.clone())] } else { vec![] };
        fake.push(Entry { num_hashes: length, id: next_hash(&last, length, &events), events });
    }
    let mut tower = Tower::new(network.seed, length);
    let vote = SignedVote::new(&mut tower, &mallory.keypair(), &fake).unwrap();
    let page = Page { after: fake[1].id, entries: fake[2..].to_vec(), votes: vec![vote] };
    let at_mallory = answer_with(move |message| match message {
        Message::Read(None) => vec![Message::Page(page.clone())],
        _ => vec![],
    });
    let victim = Visitor::new(network.stakes(), &[at_mallory]).unwrap();
    assert!(victim.whole_history(opening, length, Duration::from_secs(3)).is_none());
    assert!(victim.lies(&at_mallory) > 0);

    // The first three have their old keys, and nothing to lose. They go back to the start and sign
    // another history together, in which nobody left and the payment never happened. This wallet has
    // seen that they don't count any more, so it doesn't fall for that.
    let mut old: Vec<Machine> = mints[..3].iter().map(make).collect();
    (0..90).for_each(|turn| live_through(&mut old, &[0, 1, 2], turn));
    let old = old.remove(0);
    assert!(old.certain().unwrap().slot > 75 && old.balance(&bob) == 0);
    assert!(old.statement(&bob).unwrap().verify(&bob, &network.stakes()).is_some());
    // From now on they answer in dan's place.
    *honest.lock().unwrap() = old;
    assert_eq!(wallet.balance_of(&bob, Duration::from_secs(3)), None);
    assert!(wallet.everything(opening, length, Duration::from_secs(3)).is_none());
    assert!(wallet.lies(&at_dan) > 0);
}

#[test]
fn a_wallet_reads_a_long_ledger_over_a_slow_line() {
    let bank = Mint::new(10);
    let (network, mints) = open_with_stakes(&bank.keypair(), &[1_000]);
    let mut machine = network.machine(mints[0].keypair()).unwrap();
    (0..600).for_each(|turn| drop(machine.take_turn(turn)));
    let newest = machine.page(None).unwrap();
    assert!(newest.entries.len() < 300, "it should take a few pages");
    let end = machine.certain().unwrap().slot;
    let at = answer_with(move |message| machine.receive(message, 600));

    // Every answer takes a quarter of a second and a bit, so none comes right away. And some get lost.
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
    let line = Line {
        delay: Duration::from_millis(130),
        shuffle: Duration::from_millis(0),
        lost: 20,
        is_narrow: false,
    };
    let mut visitor = Visitor::new(network.stakes(), &[at]).unwrap();
    let dice = solana::dice::Dice::new(1, "a slow line");
    visitor.use_road(Arc::new(BadLine::with_dice(Arc::new(socket), line, dice)));
    let history = visitor.whole_history(&network.opening, network.hashes_per_turn, Duration::from_secs(20));
    assert_eq!(history.expect("it never came to an end").len() as u64, end + 2);
    assert_eq!(visitor.lies(&at), 0);
}

#[test]
fn half_of_a_network_cannot_make_itself_enough() {
    let bank = KeyPair::new();
    let (network, mints) = open_with_stakes(&bank, &[1_000, 1_000, 1_000, 1_000]);
    let make = |mint: &Mint| network.machine(mint.keypair()).unwrap();
    let mut machines: Vec<Machine> = mints.iter().map(make).collect();
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    (0..3).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));

    // From here on ann and ben hear nothing of cat and dan. In their half ben puts up so
    // much that these two would be enough, if it counted. But two of four can't confirm that.
    let ben = mints[1].keypair();
    hand_to_all(&mut machines, &[0, 1], Transaction::new(&bank, ben.pubkey(), 4_000, stamps.make(3)));
    hand_to_all(&mut machines, &[0, 1], Transaction::new_stake(&ben, 4_000, stamps.make(3)));
    for turn in 3..27 {
        live_through(&mut machines, &[0, 1], turn);
        live_through(&mut machines, &[2, 3], turn);
    }
    let puts_up = |event: &Event| match *event {
        Event::Transaction(ref tr) => tr.from == ben.pubkey(),
        _ => false,
    };
    let has_put = |machine: &Machine| {
        machine.history().iter().any(|entry| entry.events.iter().any(&puts_up))
    };
    assert_eq!((has_put(&machines[0]), has_put(&machines[2])), (true, false));
    for machine in &machines {
        assert_eq!(machine.stake(&ben.pubkey()), 1_000);
        assert!(machine.certain().unwrap().slot <= 4);
    }

    // Then the line between them is mended, and they come to one history with the same voters.
    (27..80).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
    let stake = if has_put(&machines[0]) { 5_000 } else { 1_000 };
    for machine in &machines {
        assert!(machine.history() == machines[0].history());
        assert!(machine.certain().unwrap().slot > 70);
        assert_eq!((machine.stake(&ben.pubkey()), machine.caught().len()), (stake, 0));
    }
}

#[test]
fn a_wallet_knows_when_a_lost_payment_cannot_happen_any_more() {
    let folder = std::env::temp_dir().join(format!("loomi-late-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = folder.join("ann");
    let address = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    assert!(machine_says(&["new".as_ref(), home.as_os_str(), address.as_ref()]).0);
    let (paper, bank) = (folder.join("invitation"), folder.join("bank"));
    assert!(open_a_network(&paper, &bank, "1000", &[home.join("card")], "otter").0);
    // Make it so that this network was opened 1,300 turns ago, and nobody was on since then.
    let text = fs::read_to_string(&paper).unwrap();
    let start = text.split("\"start\":").nth(1).unwrap().split(',').next().unwrap();
    let earlier = (start.parse::<u64>().unwrap() - 1_300_000).to_string();
    fs::write(&paper, text.replace(start, &earlier)).unwrap();
    let network = Invitation::read(&paper).unwrap().network;

    // The wallet signed a payment back then, and stopped before anyone had it.
    let bob = KeyPair::new().pubkey();
    let stamp = Stamps::new(&network.seed, &network.stakes()).make(0);
    let owner = key_file::open_locked(&bank, "otter").unwrap();
    let lost = Event::Transaction(Transaction::new(&owner, bob, 7, stamp));
    Unsent::next_to(&bank).write(&network.seed, &[lost], "otter").unwrap();

    assert!(machine_says(&["join".as_ref(), home.as_os_str(), paper.as_os_str()]).0);
    let machine = OnItsOwn::start(&home, folder.join("said"));
    machine.wait_until_it_says("settled up to turn 13");
    let (bank, place) = (bank.to_str().unwrap(), home.to_str().unwrap());
    let (is_done, text) = wallet_says("otter", &["show", bank, place]);
    assert!(is_done && text.contains("it can never happen any more"), "{}", text);
    assert!(text.contains("in the open: 1000") && !folder.join("bank.unsent").exists(), "{}", text);

    // So it is safe to pay again, and the new payment is in time.
    let to_bob = spelled::open(&bob);
    let (is_done, text) = wallet_says("otter", &["pay-openly", bank, place, &to_bob, "7"]);
    assert!(is_done && !text.contains("the last time"), "{}", text);
    let (_, text) = wallet_says("otter", &["show", bank, place]);
    assert!(text.contains("in the open: 993"), "{}", text);
    drop(machine);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_wallet_never_goes_back_to_an_older_ledger() {
    let folder = std::env::temp_dir().join(format!("loomi-older-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    // It takes both of these to settle anything.
    let homes = [folder.join("ann"), folder.join("ben")];
    let sockets: Vec<UdpSocket> = homes.iter().map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    for (home, socket) in homes.iter().zip(sockets) {
        Home::create(home, socket.local_addr().unwrap()).unwrap();
    }
    let (paper, bank) = (folder.join("invitation"), folder.join("bank"));
    let cards: Vec<_> = homes.iter().map(|home| home.join("card")).collect();
    assert!(open_a_network(&paper, &bank, "1000", &cards, "otter").0);
    let invitation = Invitation::read(&paper).unwrap();
    homes.iter().for_each(|home| Home::open(home).unwrap().join(&invitation).unwrap());
    let start = |name: &str| {
        let machines: Vec<_> = homes.iter().enumerate()
            .map(|(i, home)| OnItsOwn::start(home, folder.join(format!("said-{}-{}", name, i)))).collect();
        machines[0].wait_until_it_says("settled up to turn");
        machines
    };
    let (bank, place) = (bank.to_str().unwrap(), homes[0].to_str().unwrap());
    let to_bob = spelled::hidden(&ReceiverKeys::new().address());

    // The money is hidden, and somebody keeps a copy of ann's machine from that moment.
    let machines = start("first");
    let (is_done, text) = wallet_says("otter", &["hide", bank, place, "500"]);
    assert!(is_done, "{}", text);
    drop(machines);
    let copy = folder.join("copy");
    fs::create_dir(&copy).unwrap();
    for file in fs::read_dir(&homes[0]).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), copy.join(file.file_name())).unwrap();
    }

    // Then the wallet pays bob, and has proof of it.
    let machines = start("second");
    let (is_done, text) = wallet_says("otter", &["pay", bank, place, &to_bob, "35"]);
    assert!(is_done, "{}", text);
    drop(machines);

    // The copy takes the place of the machine, and hears nobody. Everything that it shows is true, but it is
    // from before. In there, the coin that paid bob looks as if it was never used.
    fs::rename(&homes[0], folder.join("newer")).unwrap();
    fs::rename(&copy, &homes[0]).unwrap();
    let old = OnItsOwn::start(&homes[0], folder.join("said-old"));
    old.wait_until_it_says("it is on");
    for words in vec![vec!["pay", bank, place, &to_bob, "35"], vec!["show", bank, place]] {
        let (is_done, text) = wallet_says("otter", &words);
        assert!(!is_done && text.contains("older ledger than the one that this wallet saw"), "{:?}\n{}", words, text);
    }
    assert!(!folder.join("bank.unsent").exists(), "it signed a second payment with the same coin");

    // The other one comes back and shows it the rest. The wallet has what it had after it paid.
    let other = OnItsOwn::start(&homes[1], folder.join("said-other"));
    let start = Instant::now();
    loop {
        let (is_done, text) = wallet_says("otter", &["show", bank, place]);
        if is_done {
            assert!(text.contains("in secret: 465"), "{}", text);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(120), "{}", text);
    }
    // Whoever finds the file with how far it had read can't open it, and nobody can put another in its place.
    let seen = fs::read(folder.join("bank.seen")).unwrap();
    let seed = &invitation.network.seed[..];
    assert!(!seen.windows(seed.len()).any(|part| part == seed));
    fs::write(folder.join("bank.seen"), b"nothing").unwrap();
    let (is_done, text) = wallet_says("otter", &["show", bank, place]);
    assert!(!is_done && text.contains("bank.seen"), "{}", text);
    drop((old, other));
    fs::remove_dir_all(&folder).unwrap();
}

fn evidence<'a>(network: &'a Network, ledgers: &[(&str, &std::path::Path)]) -> Evidence<'a> {
    Evidence {
        network,
        ledgers: ledgers.iter().map(|(who, path)| (who.to_string(), path.to_path_buf())).collect(),
        sightings: vec![],
        proven: vec![],
        claims: vec![],
        awake: vec![],
        patience: 5,
    }
}

#[test]
fn a_checker_that_believes_no_machine_counts_the_same_money() {
    let folder = std::env::temp_dir().join(format!("loomi-judge-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (bank_mint, dan_mint) = (Mint::new(10), Mint::new(10));
    let bank = bank_mint.keypair();
    let mut mints: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    mints.push(dan_mint);
    let network = Network::open_with_stakes(&bank, 100_000, &stakes, 2, 10, 400).with_rules(VERSION);
    let paths: Vec<_> = (0..5).map(|i| folder.join(format!("ledger-{}", i))).collect();
    let mut machines: Vec<Machine> = mints.iter().zip(&paths).map(|(mint, path)| {
        let mut machine = network.machine(mint.keypair()).unwrap();
        machine.keep_ledger(path).unwrap();
        machine
    }).collect();
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let open = |key: KeyPair| {
        let mut wallet = Wallet::new(key, network.seed, stakes.clone(), &[]).unwrap();
        wallet.only_sign();
        wallet.read_opening(&network.opening);
        wallet
    };
    let hand_in = |machines: &mut Vec<Machine>, on: &[usize], event: Event, turn: u64| {
        on.iter().for_each(|i| drop(machines[*i].receive(Message::Event(event.clone()), turn)));
    };
    let pay = |tr: Transaction| Event::Transaction(tr);
    let (all, bob, dan) = ([0, 1, 2, 3, 4], KeyPair::new(), mints[4].keypair());
    let bank_wallet = open(bank_mint.keypair());

    // Everything that can be done with money happens at least once: hidden and open payments, a payment that
    // waits, a coin, a program, and a stake from somebody new.
    (0..2).for_each(|turn| live_through(&mut machines, &all, turn));
    let count = Transaction::new_coin(&bank, 500, stamps.make(2));
    let program = vec![Op::Push(Value::Person(bob.pubkey())), Op::Push(Value::Number(30)), Op::Pay];
    let program = Transaction::new_program(&bank, program, stamps.make(2));
    let waits = Transaction::new_purchase(&bank, bob.pubkey(), 700, stamps.make(2));
    let kept = Transaction::new_purchase(&bank, bob.pubkey(), 11, stamps.make(2));
    let first = vec![
        pay(Transaction::new(&bank, dan.pubkey(), 5_000, stamps.make(2))),
        pay(count.clone()), pay(program.clone()), pay(waits.clone()), pay(kept),
    ];
    let hidden = (0..9).map(|_| bank_wallet.hide(1_000));
    first.into_iter().chain(hidden).for_each(|event| hand_in(&mut machines, &all, event, 2));
    (2..6).for_each(|turn| live_through(&mut machines, &all, turn));
    let sign = Event::Signature {
        from: bank.pubkey(),
        tx_sig: waits.sig,
        sig: Signature::clone_from_slice(bank.sign(&waits.sig).as_ref()),
    };
    let ann = ReceiverKeys::new();
    let bank_keys = ReceiverKeys::from_keypair(&bank);
    let purse = Purse::new(machines[0].history(), &bank.pubkey(), &bank_keys);
    let second = vec![
        sign,
        pay(Transaction::new_coin_payment(&bank, count.sig, bob.pubkey(), 20, stamps.make(6))),
        pay(Transaction::new_program_call(&bank, program.sig, 100, vec![], stamps.make(6))),
        pay(Transaction::new_stake(&dan, 1_000, stamps.make(6))),
        bank_wallet.pay_hidden(&purse, &ann.address(), 1_500).unwrap(),
    ];
    second.into_iter().for_each(|event| hand_in(&mut machines, &all, event, 6));
    (6..12).for_each(|turn| live_through(&mut machines, &all, turn));

    // Cat is off for three periods, and that costs her something. Ben takes a part of his stake out.
    let most = [0, 1, 3, 4];
    let take = Transaction::new_stake_withdrawal(&mints[1].keypair(), 400, stamps.make(12));
    hand_in(&mut machines, &most, pay(take), 12);
    (12..45).for_each(|turn| live_through(&mut machines, &most, turn));

    // The fourth machine signs two turns with the same number, and loses its stake. It is off from then on.
    let liar = mints[3].keypair();
    let tell = |to: PublicKey| {
        let events = vec![pay(Transaction::new(&liar, to, 0, stamps.make(45)))];
        let entry = Entry { num_hashes: 1, id: hash(&to), events };
        Turn::new(&liar, 45, network.seed, vec![entry]).cut(&liar).unwrap()[0].signed()
    };
    let stories = TwoStories::from_turns(liar.pubkey(), &tell(bob.pubkey()), &tell(dan.pubkey())).unwrap();
    let honest = [0, 1, 2, 4];
    hand_in(&mut machines, &honest, Event::Caught { stories, by: bob.pubkey() }, 45);
    (45..75).for_each(|turn| live_through(&mut machines, &honest, turn));
    // Then everyone sleeps until the stakes come back, and is there for some turns more.
    (330..342).for_each(|turn| live_through(&mut machines, &honest, turn));

    let ledgers: Vec<(&str, &std::path::Path)> =
        vec![("ann", &paths[0]), ("ben", &paths[1]), ("cat", &paths[2]), ("dan", &paths[4])];
    let verdict = judge(&evidence(&network, &ledgers));
    println!("{}", verdict.explain().join("\n"));
    assert!(verdict.is_good());
    assert!(verdict.settled.unwrap() > 335 && verdict.private == 1, "{:?}", verdict.settled);

    // The machines count with other code, and come to the same in every place.
    let end = verdict.settled.unwrap() as usize + 3;
    let acc = Accountant::replay(&machines[0].history()[..end], &network.seed, None).unwrap();
    let money = &verdict.money;
    let theirs = (acc.burned(), acc.earned(), acc.destroyed(), acc.staked(), acc.hidden_total);
    let mine = (money.fees, money.earned, money.destroyed, money.staked, money.hidden);
    assert_eq!(mine, (theirs.0 as i128, theirs.1 as i128, theirs.2 as i128, theirs.3 as i128, theirs.4 as i128));
    assert_eq!((money.open, money.waiting, money.in_programs),
        (acc.balances.values().map(|tokens| *tokens as i128).sum(), 11, 70));
    // Somebody was fined, somebody was caught, and ben got his 400 back.
    assert!(money.destroyed > 1_000 - 31 && money.staked < 4_000, "{:?}", money);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_newcomer_with_a_stake_is_needed_like_the_first_ones() {
    let folder = std::env::temp_dir().join(format!("loomi-needed-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bank = Mint::new(10).keypair();
    let mints: Vec<Mint> = (0..5).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = mints[..4].iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank, 100_000, &stakes, 2, 10, 0).with_rules(VERSION);
    let paths: Vec<_> = (0..5).map(|i| folder.join(format!("ledger-{}", i))).collect();
    let mut machines: Vec<Machine> = mints.iter().zip(&paths).map(|(mint, path)| {
        let mut machine = network.machine(mint.keypair()).unwrap();
        machine.keep_ledger(path).unwrap();
        machine
    }).collect();
    let (all, stamps) = ([0, 1, 2, 3, 4], Stamps::with_period(&network.seed, &stakes, 10));
    let new = mints[4].keypair();
    for event in vec![
        Transaction::new(&bank, new.pubkey(), 5_000, stamps.make(2)),
        Transaction::new_stake(&new, 900, stamps.make(2)),
    ] {
        all.iter().for_each(|i| drop(machines[*i].receive(Message::Event(Event::Transaction(event.clone())), 2)));
    }
    (0..38).for_each(|turn| live_through(&mut machines, &all, turn));
    drop(machines);

    // The checker finds out by itself from when on the newcomer counts. It was put up in the first period, the
    // second one confirmed it, and it counts two later.
    let ledgers: Vec<_> = paths.iter().map(|path| ("somebody".to_string(), path.clone())).collect();
    let counts = who_counts(&network, &ledgers);
    let firsts: std::collections::BTreeMap<_, _> = stakes.iter().map(|(key, stake)| (*key, *stake as u64)).collect();
    let mut five = firsts.clone();
    five.insert(new.pubkey(), 900);
    assert_eq!(counts, vec![(0, firsts), (30, five)]);
    let verdict = judge(&evidence(&network, &[("ann", &paths[0])]));
    assert!(verdict.is_good(), "{:?}", verdict.explain());
    assert_eq!((verdict.stakes.len(), verdict.stakes[&new.pubkey()]), (5, 900));

    // One of the first four can be off, as long as there are only those. When the newcomer has a say, 3000 of
    // 4900 are left without the two of them, and that isn't enough.
    let stakes_at = |turn: u64| -> Vec<u64> {
        let (_, voters) = counts.iter().rev().find(|(from, _)| *from <= turn).unwrap();
        mints.iter().map(|mint| voters.get(&mint.pubkey()).cloned().unwrap_or(0)).collect()
    };
    let mut day = HardDay::new(7, 60, 4, 5);
    let off = |machine, from, to| Crash { machine, from, after: 500, to };
    day.splits = vec![];
    day.crashes = vec![off(4, 15, 45), off(0, 20, 50)];
    assert_eq!(day.awake(60), vec![(0, 60)]);
    assert_eq!(day.awake_with(60, stakes_at), vec![(0, 29), (45, 60)]);

    // Somebody who comes later isn't there before. The same number says when that is, and changes nothing else.
    let plan = HardDay::new(7, 400, 4, 8);
    let late = plan.clone().with_newcomers(2);
    assert_eq!(late, plan.clone().with_newcomers(2));
    assert_eq!((&late.crashes, &late.splits), (&plan.crashes, &plan.splits));
    assert_eq!(late.arrivals[..6], [0; 6]);
    for i in 6..8 {
        let arrival = late.arrivals[i];
        assert!(arrival >= 20 && arrival <= 200 && !late.is_on(i, arrival - 1, 999));
        assert!((arrival..400).any(|turn| late.is_on(i, turn, 0)));
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_that_lies_once_among_real_ones_is_caught() {
    let folder = std::env::temp_dir().join(format!("loomi-liar-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let first_port = 1_100 + (std::process::id() % 8_000) as u16;
    let addrs = (first_port..10_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(5).collect();
    let place = |i: usize| folder.join(format!("home-{}", i));
    let homes: Vec<Home> = addrs.iter().enumerate().map(|(i, addr)| Home::create(&place(i), *addr).unwrap()).collect();
    let (bank, ann, bob) = (KeyPair::new(), KeyPair::new().pubkey(), KeyPair::new().pubkey());
    let cards: Vec<_> = homes.iter().map(|home| home.card().clone()).collect();
    let stakes: HashMap<_, _> = cards.iter().map(|card| (card.key, 1_000)).collect();
    let network = Network::open_with_stakes(&bank, 10_000, &stakes, 2, 10, 0).with_rules(VERSION);
    let invitation = Invitation::new(network.clone(), Duration::from_secs(1), cards.clone());
    homes.iter().for_each(|home| home.join(&invitation).unwrap());

    // Mallory's line is a bad one. Then something still has her socket for a moment after her machine stops.
    // A day this short has no time for a cut.
    fs::write(place(4).join("weather"), HardDay::new(7, 20, 5, 5).weather(4, &addrs).to_bytes()).unwrap();

    // Four real programs, and mallory's. She has 600, and pays that to ann and also to bob.
    let start = |i: usize| OnItsOwn::start(&place(i), folder.join(format!("said-{}", i)));
    let honest: Vec<_> = (0..4).map(start).collect();
    let mallory = cards[4].key;
    let wallet = {
        let mut wallet = Wallet::new(bank, network.seed, stakes, &addrs[..4]).unwrap();
        wallet.lock(&network.opening[1].id, &cards[..4]);
        wallet.learn(&network);
        wallet.it_is(0);
        wallet
    };
    let patience = Duration::from_secs(60);
    let gift = wallet.pay(mallory, 604);
    assert!(wallet.prove(&gift, patience).is_some());
    let mut heard = None;
    let lie = lie_once(&homes[4], 12, [ann, bob], |lie| Ok(heard = Some(*lie)), |_| {}).unwrap();
    assert!(lie.turn >= 12 && lie.tokens == 600 && heard == Some(lie), "{:?}", lie);
    // Then it goes on with the real program, as if nothing had happened.
    let again = start(4);
    let end = lie.turn + 30;
    let settled = |i: usize| Sighting::read("somebody", &place(i).join("ledger"), 0).map_or(0, |seen| seen.turn);
    let since = Instant::now();
    while (0..4).any(|i| settled(i) < end) {
        assert!(since.elapsed() < Duration::from_secs(150), "they don't go on after the lie");
        sleep(Duration::from_millis(100));
    }
    // Only one of the two could be paid, or none if the others went on without that turn.
    let has = |who: &PublicKey| wallet.balance_of(who, patience).unwrap();
    let paid = (has(&ann), has(&bob));
    assert!([(600, 0), (0, 600), (0, 0)].contains(&paid), "{:?}", paid);
    drop((honest, again));

    // The checker reads what is left. Only the liar was punished, and has nothing to say any more.
    let ledgers: Vec<_> = (0..4).map(|i| place(i).join("ledger")).collect();
    let ledgers: Vec<(&str, &std::path::Path)> = ledgers.iter().map(|path| ("somebody", path.as_path())).collect();
    let verdict = judge(&evidence(&network, &ledgers));
    assert!(verdict.is_good(), "{:?}", verdict.explain());
    assert_eq!(verdict.caught.len(), 1);
    let caught = verdict.caught[0];
    assert!(caught.liar == mallory && caught.by != mallory && caught.turn > lie.turn, "{:?} {:?}", lie, caught);
    assert_eq!((verdict.stakes[&mallory], verdict.money.destroyed), (500, 500 - 1_000 / 32));
    let ledgers: Vec<_> = (0..4).map(|i| ("somebody".to_string(), place(i).join("ledger"))).collect();
    let counts = who_counts(&network, &ledgers);
    assert_eq!(counts.iter().map(|(_, voters)| voters.len()).collect::<Vec<_>>(), vec![5, 4]);

    // From the turn on in which it may lie, the plan doesn't count on it. With all of the others on that is no
    // problem. While its stake still counts, one more that is off is too many, and later it isn't.
    let mut day = HardDay::new(7, 90, 5, 5).with_liar();
    assert_eq!(day.liar, HardDay::new(7, 90, 5, 5).with_liar().liar);
    let (liar, from) = day.liar.unwrap();
    assert!(liar == 4 && from >= 30 && from <= 60);
    day.liar = Some((4, 30));
    day.splits = vec![];
    day.crashes = vec![];
    assert_eq!(day.awake(90), vec![(0, 90)]);
    day.crashes = vec![Crash { machine: 0, from: 20, after: 0, to: 70 }];
    let stakes_at = |turn: u64| if turn < 50 { vec![1_000; 5] } else { vec![1_000, 1_000, 1_000, 1_000, 0] };
    assert_eq!(day.awake_with(90, stakes_at), vec![(0, 29), (50, 90)]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_rules_change_while_machines_stop_and_start() {
    // The same number gives everyone the new program at the same time, and breaks nothing else. One owner forgets it.
    let plan = HardDay::new(7, 900, 5, 9);
    let day = plan.clone().with_new_rules();
    assert_eq!(day, plan.clone().with_new_rules());
    assert_eq!((&day.crashes, &day.splits, &day.arrivals), (&plan.crashes, &plan.splits, &plan.arrivals));
    assert_eq!(plan.updates, vec![Some(0); 9]);
    let forgotten: Vec<usize> = (0..9).filter(|i| day.updates[*i].is_none()).collect();
    assert!(forgotten.len() == 1 && forgotten[0] >= 5, "{:?}", forgotten);
    assert!(day.updates.iter().flatten().all(|turn| *turn >= 20 && *turn <= 180));

    // Two real machines in a network that opens with the first rules. Both play an old program. The first has enough
    // of the stake to decide alone.
    let folder = std::env::temp_dir().join(format!("loomi-new-rules-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let homes = homes_in(&folder, &["ann", "ben"], 5_000);
    let (bank, cards) = (Mint::new(1), homes.iter().map(|home| home.card().clone()).collect::<Vec<_>>());
    let stakes: HashMap<_, _> = cards.iter().zip(vec![3_000, 1_000]).map(|(card, stake)| (card.key, stake)).collect();
    let network = Network::open_with_stakes(&bank.keypair(), 10_000, &stakes, 2, 10, 0).with_rules(1);
    let invitation = Invitation::new(network.clone(), Duration::from_millis(200), cards);
    homes.iter().for_each(|home| home.join(&invitation).unwrap());
    let place = |name: &str| folder.join(name);
    for name in &["ann", "ben"] {
        fs::write(place(name).join("old-rules"), "1").unwrap();
    }
    let start = |name: &str, said: &str| OnItsOwn::start(&place(name), place(said));
    let ann = start("ann", "said-ann");
    let mut ben = start("ben", "said-ben");
    ann.wait_until_it_says("this machine plays a program that knows the rules up to version 1");
    ann.wait_until_it_says("settled up to turn");

    // Ann gets the new program. Nobody gives it to ben, so his machine stops in time and says why.
    // The one that both get here knows the second rules, so this is about one change only.
    drop(ann);
    fs::write(place("ann").join("old-rules"), "2").unwrap();
    let ann = start("ann", "said-ann-again");
    ann.wait_until_it_says("this program knows them, so there is nothing to do");
    let since = Instant::now();
    let status = loop {
        if let Some(status) = ben.0.try_wait().unwrap() {
            break status;
        }
        assert!(since.elapsed() < Duration::from_secs(60), "it goes on with rules that it doesn't know");
        sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(3));
    fs::write(place("ben").join("old-rules"), "2").unwrap();
    let ben = start("ben", "said-ben-again");
    ben.wait_until_it_says("all of them are right");
    let settled = |name: &str| Sighting::read(name, &place(name).join("ledger"), 0).map_or(0, |seen| seen.turn);
    // Ben stops at the start of the first turn with new rules, and he can be back before that turn is settled. So
    // wait for it, or this looks at the last turn with the old ones.
    let since = Instant::now();
    let said = fs::read_to_string(place("said-ann-again")).unwrap();
    let first = said.split("of the rules starts in turn ").nth(1).unwrap().split('.').next().unwrap();
    let first: u64 = first.parse().unwrap();
    while settled("ann") < first {
        assert!(since.elapsed() < Duration::from_secs(60), "turn {} is never settled", first);
        sleep(Duration::from_millis(20));
    }
    let now = settled("ann");
    while settled("ann") < now + 5 || settled("ben") < now + 5 {
        assert!(since.elapsed() < Duration::from_secs(60), "they don't go on with the new rules");
        sleep(Duration::from_millis(50));
    }
    drop((ann, ben));

    // The checker finds the change by itself, and in the turn that the machines told.
    let (anns, bens) = (place("ann").join("ledger"), place("ben").join("ledger"));
    let verdict = judge(&evidence(&network, &[("ann", &anns), ("ben", &bens)]));
    assert!(verdict.is_good(), "{:?}", verdict.explain());
    assert_eq!((verdict.rules.len(), verdict.rules[0], verdict.rules[1].1), (2, (0, 1), 2));
    let first = verdict.rules[1].0;
    let said = fs::read_to_string(place("said-ann-again")).unwrap();
    assert!(first <= now && said.contains(&format!("version 2 of the rules starts in turn {}.", first)), "{}", said);

    // It also sees what the new rules don't allow, and somebody who has no stake and says that they are ready.
    let mut reader = network.machine(KeyPair::new()).unwrap();
    reader.keep_ledger(&anns).unwrap();
    let history = reader.history().to_vec();
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let problems = |turns: usize, what: &Fn(Hash) -> Event| {
        let mut history = history[..2 + turns].to_vec();
        let last = history[history.len() - 1].id;
        let events = vec![what(stamps.make(turns as u64))];
        let num_hashes = network.hashes_per_turn;
        history.push(Entry { num_hashes, id: next_hash(&last, num_hashes, &events), events });
        let books = SecondBooks::count(&history, &network.stakes());
        books.problems.into_iter().map(|(_, problem)| problem).collect::<Vec<_>>()
    };
    let bare = |id: Hash| {
        let coin = ReceiverKeys::from_keypair(&bank.keypair()).deposit_coin(5, &id);
        Event::HiddenDeposit(HiddenDeposit::new(&bank.keypair(), &coin, id))
    };
    assert_eq!(problems(first as usize - 1, &bare), Vec::<String>::new());
    let after = problems(first as usize, &bare);
    assert!(after.len() == 1 && after[0].contains("the rules don't allow any more"), "{:?}", after);
    let boast = |id| Event::Ready(Ready::new(&bank.keypair(), 2, id));
    let after = problems(first as usize - 1, &boast);
    assert!(after.len() == 1 && after[0].contains("has no say"), "{:?}", after);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_liar_goes_on_until_both_stories_are_heard() {
    let folder = std::env::temp_dir().join(format!("loomi-two-stories-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let names = ["ann", "ben", "cat", "dan", "mallory"];
    let homes = homes_in(&folder, &names, 6_000);
    let (bank, cards) = (KeyPair::new(), homes.iter().map(|home| home.card().clone()).collect::<Vec<_>>());
    let mallory = cards[4].key;
    let stakes: HashMap<_, _> = cards.iter().map(|card| (card.key, 1_000)).collect();
    let network = Network::open_with_stakes(&bank, 10_000, &stakes, 2, 10, 0).with_rules(VERSION);
    let invitation = Invitation::new(network.clone(), Duration::from_millis(500), cards.clone());
    homes.iter().for_each(|home| home.join(&invitation).unwrap());
    let start = |i: usize| OnItsOwn::start(&folder.join(names[i]), folder.join(format!("said-{}", names[i])));
    let honest = Mutex::new((0..4).map(|i| Some(start(i))).collect::<Vec<_>>());
    let addrs: Vec<_> = cards[..4].iter().map(|card| card.address).collect();
    let mut wallet = Wallet::new(bank, network.seed, stakes, &addrs).unwrap();
    wallet.lock(&network.opening[1].id, &cards[..4]);
    wallet.learn(&network);
    wallet.it_is(0);
    assert!(wallet.prove(&wallet.pay(mallory, 604), Duration::from_secs(60)).is_some());

    // When it lies, both machines that should hear the second story are off. They come back three seconds later, and
    // the turn is long over then.
    let to = [KeyPair::new().pubkey(), KeyPair::new().pubkey()];
    let off = |_: &_| {
        honest.lock().unwrap()[2..].iter_mut().for_each(|machine| drop(machine.take()));
        Ok(())
    };
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while honest.lock().unwrap()[2].is_some() {
                sleep(Duration::from_millis(20));
            }
            sleep(Duration::from_secs(3));
            (2..4).for_each(|i| honest.lock().unwrap()[i] = Some(start(i)));
        });
        lie_once(&homes[4], 5, to, off, |_| {}).unwrap();
    });
    // The honest ones compare what they heard, and one of them has it written down.
    let ledgers: Vec<_> = names[..4].iter().map(|name| folder.join(name).join("ledger")).collect();
    let ledgers: Vec<(&str, &std::path::Path)> = names.iter().cloned().zip(ledgers.iter().map(|path| &**path)).collect();
    let since = Instant::now();
    while judge(&evidence(&network, &ledgers[..1])).caught.is_empty() {
        assert!(since.elapsed() < Duration::from_secs(40), "nobody noticed that it told two stories");
        sleep(Duration::from_millis(500));
    }
    drop(honest);
    let verdict = judge(&evidence(&network, &ledgers));
    assert!(verdict.is_good(), "{:?}", verdict.explain());
    assert_eq!((verdict.caught.len(), verdict.caught[0].liar), (1, mallory));
    fs::remove_dir_all(&folder).unwrap();
}

/// The key that belongs to these two numbers. It is only good for trying the same thing twice.
fn same_key(number: u64, i: usize) -> KeyPair {
    use sha2::Digest;
    let secret = hash(&serialize(&(number, i as u64)).unwrap());
    let public = sha2::Sha512::digest(&secret);
    let mut half = [0; 32];
    half.copy_from_slice(&public[..32]);
    let public = curve25519_dalek::EdwardsPoint::mul_base_clamped(half).compress();
    let mut file = KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap().to_vec();
    file[16..48].copy_from_slice(&secret);
    file[53..].copy_from_slice(public.as_bytes());
    KeyPair::from_pkcs8(untrusted::Input::from(&file)).unwrap()
}

#[test]
fn nobody_waits_for_somebody_who_waits_for_them() {
    let stakes_of = [1_000, 1_000, 1_000, 1_000, 1_000, 184, 292, 433];
    let mut late = vec![];
    // With the first two of these the last vote of the one that is gone was only heard by a few. It counted for
    // them and not for the rest, so each side was sure that it had more votes, and nothing was ever settled.
    // It is rare: I had to try a few thousand numbers to find these two.
    for number in vec![30_361, 40_356, 1, 2] {
        let mut dice = solana::dice::Dice::new(number, "cuts");
        let (bank, seed) = (same_key(number, 9), hash(&number.to_be_bytes()));
        let keys = || (0..8).map(|i| same_key(number, i));
        let stakes: HashMap<_, _> = keys().zip(&stakes_of).map(|(key, stake)| (key.pubkey(), *stake)).collect();
        let start = create_entry(&seed, 0, vec![]);
        let money = Transaction::new(&bank, bank.pubkey(), 10_000, seed);
        let opening = vec![start.clone(), create_entry(&start.id, 0, vec![Event::Transaction(money)])];
        let network = Network::new(seed, opening, &stakes, 5);
        let mut machines: Vec<Machine> = keys().map(|key| network.machine(key).unwrap()).collect();
        let mut turn = 0;
        let mut live = |machines: &mut Vec<Machine>, turns: u64, sides: &[Vec<usize>]| {
            for _ in 0..turns {
                sides.iter().for_each(|side| live_through(machines, side, turn));
                turn += 1;
            }
            turn
        };
        let all: Vec<usize> = (0..8).collect();
        for _ in 0..6 {
            live(&mut machines, dice.between(1, 4), &[all.clone()]);
            let side = dice.below(256);
            let (here, there): (Vec<usize>, Vec<usize>) = all.iter().partition(|i| side >> **i & 1 == 1);
            live(&mut machines, dice.between(1, 9), &[here, there]);
        }
        // One stops, on whatever road it is. The others go on for a while, then another one is gone for good, and
        // they aren't enough. When the first one is back, they are.
        let without = |off: &[usize]| all.iter().cloned().filter(|i| !off.contains(i)).collect::<Vec<usize>>();
        live(&mut machines, dice.between(0, 15), &[without(&[1])]);
        live(&mut machines, dice.between(5, 30), &[without(&[1, 4])]);
        let back = live(&mut machines, 0, &[]);
        let slot = |machines: &[Machine]| machines[0].certain().map_or(0, |vote| vote.slot);
        let mut waited = 0;
        while slot(&machines) <= back && waited < 60 {
            live(&mut machines, 1, &[without(&[4])]);
            waited += 1;
        }
        if waited > 20 {
            late.push((number, waited));
        }
    }
    assert!(late.is_empty(), "with these numbers it took so many turns: {:?}", late);
}

#[test]
fn a_payment_from_the_last_time_goes_out_before_anything_is_read() {
    let bank = Mint::new(10);
    let (network, mints) = open_with_stakes(&bank.keypair(), &[1_000]);
    let mut machine = network.machine(mints[0].keypair()).unwrap();
    (0..30).for_each(|turn| drop(machine.take_turn(turn)));

    // This machine says that it is there. But the way is bad, and what it shows of the ledger never arrives.
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut is_greeted = false;
    let addr = answer_with(move |message| match message {
        Message::Read(_) if is_greeted => vec![],
        Message::Read(None) => {
            is_greeted = true;
            machine.receive(message, 29)
        }
        Message::Quiet(event) => {
            sender.send(event).unwrap();
            vec![]
        }
        message => machine.receive(message, 29),
    });
    let open = |turn| {
        let mut wallet = Wallet::new(bank.keypair(), network.seed, network.stakes(), &[addr]).unwrap();
        wallet.only_sign();
        wallet.read_opening(&network.opening);
        wallet.it_is(turn);
        assert_eq!(wallet.hand_to_one(Duration::from_secs(20)), Some(addr));
        wallet
    };
    // It was signed the last time, and there are ten turns left for it. If the wallet read everything first, this
    // would take too long.
    let wallet = open(29);
    let event = wallet.pay(KeyPair::new().pubkey(), 7);
    assert!(receiver.try_recv().is_err());
    assert_eq!(wallet.are_over(&[event.clone()], &network, Duration::from_millis(300)), None);
    let heard = receiver.recv_timeout(Duration::from_secs(10));
    assert_eq!(heard.expect("nobody heard of the payment again"), event);
}

#[test]
fn a_payment_isnt_lost_with_the_machine_that_looked_after_it() {
    let bank = Mint::new(10_000);
    let mints: Vec<Mint> = (0..6).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = mints[..4].iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::new(bank.seed(), bank.create_entries(), &stakes, 50);
    let mut machines: Vec<Machine> = mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let all = [0, 1, 2, 3, 4, 5];
    (0..3).for_each(|turn| live_through(&mut machines, &all, turn));

    // The network is cut in two. The payment came to machine 4, and that told everyone it could reach: only the two
    // guests. They have no turns of their own. Then it is killed, and forgets it.
    let (bob, poor) = (KeyPair::new().pubkey(), KeyPair::new());
    let paid = Event::Transaction(Transaction::new(&bank.keypair(), bob, 40, network.seed));
    let unpaid = Event::Transaction(Transaction::new(&poor, bob, 7, network.seed));
    for i in 4..6 {
        for event in &[&paid, &unpaid] {
            assert!(machines[i].receive(Message::Event((*event).clone()), 3).is_empty());
        }
    }
    // What the guests say again, and when.
    let mut said = vec![];
    for turn in 3..60 {
        for (i, message) in live_and_listen(&mut machines, &all, turn) {
            if let Message::Event(event) = message {
                assert!(event == paid, "it says something again that nobody can pay");
                said.push((i, turn));
            }
        }
    }
    assert_eq!(machines[0].balance(&bob), 40, "nobody ever wrote it down");
    // It isn't said at once, or it would show who had it first. When one of them said it, everyone had it. Both can
    // pick the same turn.
    println!("the guests said it again: {:?}", said);
    assert!(said.len() >= 1 && said.len() <= 2 && said.iter().all(|(i, turn)| *i >= 4 && *turn >= 8), "{:?}", said);
}

#[test]
fn a_turn_that_got_lost_doesnt_make_a_machine_slow_to_start() {
    let folder = std::env::temp_dir().join(format!("loomi-slow-start-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bank = Mint::new(10);
    // Who has a turn is drawn, so try until ben has one early, and somebody else the next.
    let (network, mints, lost) = (0..50).filter_map(|_| {
        let (network, mints) = open_with_stakes(&bank.keypair(), &[1_000, 1_000, 1_000, 1_000]);
        let machine = network.machine(KeyPair::new()).unwrap();
        let is_bens = |turn| machine.leader(turn) == mints[1].pubkey();
        let lost = (2..9).find(|turn| is_bens(*turn) && !is_bens(turn + 1))?;
        Some((network, mints, lost))
    }).next().expect("fifty tries are enough");
    let (keys, all) = (ReceiverKeys::from_keypair(&bank.keypair()), [0, 1, 2, 3]);
    let make = |i: usize| network.machine(mints[i].keypair()).unwrap();
    let file = |i: usize| folder.join(format!("ledger-{}", i));
    let mut machines: Vec<Machine> = all.iter().map(|i| make(*i)).collect();
    (1..3).for_each(|i| drop(machines[i].keep_ledger(&file(i)).unwrap()));
    let mut wallet = Wallet::new(bank.keypair(), network.seed, network.stakes(), &[]).unwrap();
    wallet.only_sign();
    wallet.read_opening(&network.opening);
    for event in (0..9).map(|_| wallet.hide(500)) {
        machines.iter_mut().for_each(|machine| drop(machine.submit(event.clone())));
    }

    // Nobody hears one of ben's turns, so the others go on without it. It stays in his ledger, before the ones that
    // count.
    (0..lost).for_each(|turn| live_through(&mut machines, &all, turn));
    all.iter().for_each(|i| live_through(&mut machines, &[*i], lost));
    assert_ne!(machines[1].history().last(), machines[2].history().last());
    for turn in lost + 1..lost + 71 {
        live_through(&mut machines, &all, turn);
        wallet.it_is(turn);
        let purse = Purse::new(machines[2].history(), &bank.pubkey(), &keys);
        let paid = wallet.pay_hidden(&purse, &keys.address(), 5).unwrap();
        machines.iter_mut().for_each(|machine| drop(machine.submit(paid.clone())));
    }
    let history = machines[2].history().to_vec();
    assert!(machines[1].history() == &history[..]);
    drop(machines);

    // Both have to look at the same payments when they start again.
    let start = |i: usize| {
        let mut machine = make(i);
        let since = Instant::now();
        machine.keep_ledger(&file(i)).unwrap();
        let took = since.elapsed();
        assert!(machine.history() == &history[..]);
        (took, machine.ring_checks())
    };
    // Other programs may be busy too, so take the quickest of five. The two take turns, or a busy moment could hit all
    // tries of one and none of the other. That happened once.
    let tries: Vec<_> = (0..5).map(|_| (start(1), start(2))).collect();
    let (bens, bens_checks) = tries.iter().map(|(ben, _)| *ben).min().unwrap();
    let (cats, cats_checks) = tries.iter().map(|(_, cat)| *cat).min().unwrap();
    println!("cat starts in {:?} and ben in {:?}. they looked at {} and {} payments", cats, bens, cats_checks, bens_checks);
    assert!(cats_checks > 40 && bens_checks <= cats_checks + 1, "{} and {}", cats_checks, bens_checks);
    assert!(bens < cats * 3 / 2, "cat starts in {:?}, and ben in {:?}", cats, bens);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_ledger_that_was_broken_on_purpose_is_always_caught() {
    let folder = std::env::temp_dir().join(format!("loomi-broken-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bank = Mint::new(10);
    let mints: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank.keypair(), 10_000, &stakes, 2, 10, 0).with_rules(VERSION);
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let mut wallet = Wallet::new(bank.keypair(), network.seed, stakes.clone(), &[]).unwrap();
    wallet.only_sign();
    wallet.read_opening(&network.opening);
    wallet.it_is(5);

    // The voters here sign whatever they are given. So these are ledgers of a network in which everybody lies or
    // has the same mistake, and still nothing gets past.
    let go_on = |turns: &[Vec<Event>]| {
        let mut history = network.opening.clone();
        for events in turns {
            let (num_hashes, last) = (network.hashes_per_turn, history[history.len() - 1].id);
            history.push(Entry { num_hashes, id: next_hash(&last, num_hashes, events), events: events.clone() });
        }
        history
    };
    let votes_for = |history: &[Entry], voters: &[Mint]| -> Vec<SignedVote> {
        voters.iter().map(|mint| {
            let mut tower = Tower::new(network.seed, network.hashes_per_turn);
            SignedVote::new(&mut tower, &mint.keypair(), history).unwrap().pledge(&mint.keypair())
        }).collect()
    };
    let save = |name: &str, history: &[Entry], proving: Vec<SignedVote>, left_out: Option<usize>| {
        let path = folder.join(name);
        let ledger = hash(name.as_bytes());
        let mut file = LedgerFile::open(&path, &ledger).unwrap().0;
        for (i, entry) in history.iter().enumerate().skip(2).filter(|(i, _)| Some(*i) != left_out) {
            let turn = Turn::new(&mints[0].keypair(), i as u64 - 2, history[i - 1].id, vec![entry.clone()]);
            file.add(&SavedTurn { turn, needed: 1, cut_sig: Signature::default() }).unwrap();
        }
        file.sync().unwrap();
        let settled = Settled { ledger, deciding: vec![], proving, caught: vec![] };
        SettledFile::new(&path).write(&settled).unwrap();
        path
    };
    let write = |name: &str, turns: &[Vec<Event>]| {
        let history = go_on(turns);
        save(name, &history, votes_for(&history, &mints), None)
    };
    let look = |paths: &[&std::path::Path]| {
        let ledgers: Vec<(&str, &std::path::Path)> = ["ann", "ben"].iter().cloned().zip(paths.iter().cloned()).collect();
        judge(&evidence(&network, &ledgers))
    };
    let says = |verdict: &Verdict, question: Question, words: &str| {
        let all = verdict.explain().join("\n");
        let is_there = verdict.about(question).iter().any(|problem| problem.contains(words));
        assert!(is_there && all.contains("no, this isn't true") && all.contains(words), "{:?}\n{}", words, all);
    };
    let only = |verdict: &Verdict, question: Question, words: &str| {
        says(verdict, question, words);
        assert!(verdict.problems.iter().all(|(about, _)| *about == question), "{:?}", verdict.explain());
    };

    // A good one first.
    let bob = ReceiverKeys::new();
    let hides: Vec<Event> = (0..9).map(|_| wallet.hide(500)).collect();
    let mut turns = vec![vec![], hides.clone(), vec![]];
    let keys = ReceiverKeys::from_keypair(&bank.keypair());
    let purse = Purse::new(&go_on(&turns), &bank.pubkey(), &keys);
    let secret = wallet.pay_hidden(&purse, &bob.address(), 120).unwrap();
    let paid = Event::Transaction(Transaction::new(&bank.keypair(), mints[0].pubkey(), 40, stamps.make(5)));
    turns.extend(vec![vec![secret.clone()], vec![paid.clone()], vec![], vec![]]);
    let good = write("good", &turns);
    assert!(look(&[&good]).is_good(), "{:?}", look(&[&good]).explain());
    let history = go_on(&turns);
    let claim = |open, secret| Claim {
        who: "the bank".to_string(), owner: bank.pubkey(), keys: ReceiverKeys::from_keypair(&bank.keypair()), open, secret,
        coins: vec![],
    };
    let seen = |at, turn: u64, id| Sighting { who: "cat".to_string(), at, turn, id };
    let right = |turn: u64| history[turn as usize + 2].id;
    let mut all = evidence(&network, &[("ann", &good), ("ben", &good)]);
    all.claims = vec![claim(10_000 - 9 * 502 - 42, 4_500 - 122)];
    all.sightings = vec![seen(6, 5, right(5)), seen(7, 6, right(6))];
    all.proven = vec![("bob".to_string(), secret.seal())];
    all.awake = vec![(0, 7)];
    assert!(judge(&all).is_good(), "{:?}", judge(&all).explain());

    // 1. Two machines settled different things.
    let mut other = turns.clone();
    other[5] = vec![Event::Transaction(Transaction::new(&bank.keypair(), mints[1].pubkey(), 1, stamps.make(5)))];
    let other = write("other", &other);
    only(&look(&[&good, &other]), Question::SameHistory, "settled different things in turn 5");

    // 2. Something that was settled is gone.
    all.sightings.push(seen(7, 6, right(5)));
    all.proven.push(("eve".to_string(), hash(b"a payment").to_vec()));
    let verdict = judge(&all);
    only(&verdict, Question::NothingLost, "cat had settled turn 6");
    only(&verdict, Question::NothingLost, "eve had proof of a payment");
    all.sightings.pop();
    all.proven.pop();

    // 3. A hidden coin or a payment is used twice.
    let mut twice = turns.clone();
    twice[5] = vec![secret.clone()];
    says(&look(&[&write("coin", &twice)]), Question::NothingTwice, "a hidden coin is spent a second time");
    twice[5] = vec![paid.clone()];
    says(&look(&[&write("payment", &twice)]), Question::NothingTwice, "the same payment of 40");

    // 4. Somebody pays with money that isn't there, open or hidden, or doesn't pay the fee.
    let mut rich = turns.clone();
    rich[2] = vec![Event::Transaction(Transaction::new(&mints[2].keypair(), bank.pubkey(), 50, stamps.make(2)))];
    says(&look(&[&write("rich", &rich)]), Question::MoneyAddsUp, "pays 52, and is 52 short");
    let mut unmade = turns.clone();
    unmade[1].pop();
    unmade[1].remove(0);
    unmade[1].truncate(1);
    says(&look(&[&write("unmade", &unmade)]), Question::MoneyAddsUp, "a hidden coin that nobody made");
    // Everyone counted wrong in the same way.
    let votes = votes_for(&history, &mints).into_iter().zip(&mints).map(|(vote, mint)| {
        SignedVote { balances: Some(hash(b"other balances")), ..vote }.pledge(&mint.keypair())
    }).collect();
    only(&look(&[&save("counted", &history, votes, None)]), Question::MoneyAddsUp, "signed other balances");

    // 5. A wallet says something else, by a single token.
    all.claims = vec![claim(10_000 - 9 * 502 - 42, 4_500 - 121)];
    only(&judge(&all), Question::WalletsAgree, "4379 in secret, and in the ledger it is 5440 and 4378");
    all.claims = vec![];

    // 6. Enough machines were there, and nothing was settled any more, or nobody saw anything.
    all.awake = vec![(0, 20)];
    all.sightings.push(seen(12, 6, right(6)));
    only(&judge(&all), Question::KeptGoing, "in turn 12 enough machines were on, and only turn 6 was settled");
    all.awake = vec![(30, 40)];
    only(&judge(&all), Question::KeptGoing, "nobody saw anything settled from turn 30");

    // 7. The file isn't whole, or something in it isn't real.
    let mut bytes = fs::read(&good).unwrap();
    let place = bytes.len() / 2;
    bytes[place] ^= 1;
    let damaged = folder.join("damaged");
    fs::write(&damaged, &bytes).unwrap();
    fs::copy(folder.join("good.votes"), folder.join("damaged.votes")).unwrap();
    only(&look(&[&good, &damaged]), Question::Whole, "bytes are damaged from byte");
    says(&look(&[&good, &damaged]), Question::Whole, "is missing");
    let gap = save("gap", &history, votes_for(&history, &mints), Some(5));
    only(&look(&[&gap]), Question::Whole, "the turn before turn 4 is missing");
    let half = save("half", &history, votes_for(&history, &mints[..2]), None);
    only(&look(&[&half]), Question::Whole, "have 2000 of 4000 behind them, and that isn't enough");
    // One voter signs four times. That is still one.
    let mut again = votes_for(&history, &mints[..1]);
    (0..3).for_each(|_| again.push(again[0].clone()));
    only(&look(&[&save("again", &history, again, None)]), Question::Whole, "have 1000 of 4000");
    let alone = folder.join("alone");
    fs::copy(&good, &alone).unwrap();
    only(&look(&[&alone]), Question::Whole, "the votes next to it are missing");
    // Less work than a turn takes, and a payment for another network.
    let mut quick = history.clone();
    let id = next_hash(&history[7].id, 3, &[]);
    quick.truncate(8);
    quick.push(Entry { num_hashes: 3, id, events: vec![] });
    let quick = save("quick", &quick, votes_for(&history, &mints).into_iter().zip(&mints).map(|(vote, mint)| {
        SignedVote { id, ..vote }.pledge(&mint.keypair())
    }).collect(), None);
    says(&look(&[&quick]), Question::Whole, "turn 6: its hashes don't follow");
    let abroad = Stamps::with_period(&hash(b"another network"), &stakes, 10).make(5);
    let mut foreign = turns.clone();
    foreign[5] = vec![Event::Transaction(Transaction::new(&bank.keypair(), mints[1].pubkey(), 1, abroad))];
    only(&look(&[&write("foreign", &foreign)]), Question::Whole, "for another network or another time");
    // Somebody changed an amount after it was signed.
    let mut forged = turns.clone();
    if let Event::Transaction(ref mut tr) = forged[4][0] {
        tr.tokens = 41;
        tr.plan = Plan::new_payment(41, mints[0].pubkey());
    }
    let forged = go_on(&forged);
    let end = forged[forged.len() - 1].id;
    let votes = votes_for(&history, &mints).into_iter().zip(&mints).map(|(vote, mint)| {
        SignedVote { id: end, ..vote }.pledge(&mint.keypair())
    }).collect();
    says(&look(&[&save("forged", &forged, votes, None)]), Question::Whole, "turn 4: a signature or a proof in it is wrong");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_stranger_joins_with_one_line() {
    let folder = std::env::temp_dir().join(format!("loomi-join-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |name: &str| folder.join(name);
    let names = ["ann", "ben", "cat", "dan"];
    let first_port = 1_100 + ((std::process::id() + 4_000) % 8_000) as u16;
    let addrs = (first_port..10_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(4).collect();
    for (name, addr) in names.iter().zip(&addrs) {
        let (place, address) = (home(name), addr.to_string());
        assert!(machine_says(&["new".as_ref(), place.as_os_str(), address.as_ref()]).0);
    }
    let cards: Vec<_> = names.iter().map(|name| home(name).join("card")).collect();
    let (paper, bank) = (home("invitation"), home("bank"));
    let (is_done, text) = open_a_network(&paper, &bank, "1000", &cards, "otter");
    assert!(is_done, "{}", text);
    // This is all that a stranger has to be told, besides the address of any machine.
    let name = text.split_whitespace().find(|word| word.starts_with("network-")).unwrap();
    let mut machines: Vec<_> = names.iter().map(|name| {
        let place = home(name);
        assert!(machine_says(&["join".as_ref(), place.as_os_str(), paper.as_os_str()]).0);
        OnItsOwn::start(&place, home(&format!("said-{}", name)))
    }).collect();
    let line = format!("join <folder> {} {}", addrs[1], name);
    machines[1].wait_until_it_says(&line);
    let bank = bank.to_str().unwrap();
    let hide = ["hide", bank, home("ann").to_str().unwrap(), "80"].map(|word| word.to_string());
    let hide: Vec<&str> = hide.iter().map(|word| &word[..]).collect();
    assert!(wallet_says("otter", &hide).0);

    // The wrong name, a typing mistake in it, or an address where nobody is. None of them leaves
    // anything behind.
    let stranger = home("eve");
    let refused = |address: &str, name: &str, why: &str| {
        let words = ["join".as_ref(), stranger.as_os_str(), address.as_ref(), name.as_ref()];
        let (is_done, text) = machine_says(&words);
        assert!(!is_done && text.contains(why), "{:?} is missing in\n{}", why, text);
        assert!(!stranger.exists());
    };
    let door = addrs[2].to_string();
    let other = spelled::network(&[7; 16]);
    refused(&door, &other, "belongs to another network");
    let mut typo = name.to_string().into_bytes();
    typed_wrong(&mut typo);
    refused(&door, &String::from_utf8(typo).unwrap(), "typing mistake");
    let nobody = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    refused(&nobody, name, "nobody answers");

    // One line, and the machine is made, joins, and gets everything that happened before.
    let join = |folder: &std::path::Path, door: &str| {
        let said = folder.with_extension("said");
        let mut command = Command::new(env!("CARGO_BIN_EXE_machine"));
        command.arg("join").arg(folder).arg(door).arg(name).stdin(std::process::Stdio::null());
        OnItsOwn(command.stdout(fs::File::create(&said).unwrap()).spawn().unwrap(), said)
    };
    let eve = join(&stranger, &door);
    eve.wait_until_it_says("it has no stake");
    eve.wait_until_it_says("things written in it: 8");

    // A wallet can pay from there in secret, also when the machine that let it in is off.
    drop(machines.remove(2));
    let text = wallet_says("teapot", &["new", home("bob").to_str().unwrap()]).1;
    let to_bob = text.split_whitespace().find(|word| word.starts_with("hidden-")).unwrap();
    let (is_done, text) =
        wallet_says("otter", &["pay", bank, stranger.to_str().unwrap(), to_bob, "35"]);
    assert!(is_done && text.contains("you paid 35 threads in secret"), "{}", text);
    assert!(!text.contains("no machine of your own"), "{}", text);

    // The next stranger can come in through this one. And it starts again like any other.
    let own = Home::open(&stranger).unwrap().card().clone();
    let fay = join(&home("fay"), &own.address.to_string());
    fay.wait_until_it_says("things written in it: 9");
    drop(eve);
    let eve = OnItsOwn::start(&stranger, home("said-again"));
    eve.wait_until_it_says("turns in its ledger, and all of them are right");
    eve.wait_until_it_says("settled up to turn");
    assert_eq!(Home::open(&stranger).unwrap().card(), &own);
    drop((eve, fay, machines));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_gets_a_say_and_nobody_sees_whose_it_is() {
    let folder = std::env::temp_dir().join(format!("loomi-say-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |name: &str| folder.join(name);
    let first_port = 1_100 + ((std::process::id() + 6_000) % 8_000) as u16;
    let addrs = (first_port..10_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(3).collect();
    let names = ["ann", "ben", "cat"];
    let make = |(name, addr): (&&str, &SocketAddr)| Home::create(&home(name), *addr).unwrap();
    let homes: Vec<Home> = names.iter().zip(&addrs).map(make).collect();
    let cards: Vec<_> = homes.iter().map(|home| home.card().clone()).collect();

    // Whoever opens a network can say what each machine puts up, and what they share in a period.
    let open = |paper: &str, words: &[&str]| {
        let mut words: Vec<_> = words.iter().map(std::path::PathBuf::from).collect();
        words.extend(names.iter().map(|name| home(name).join("card")));
        open_a_network(&home(paper), &home("bank"), "10000", &words, "otter")
    };
    let (is_done, text) = open("paper", &["fee", "2", "stake", "1000", "reward", "40"]);
    assert!(is_done && text.contains("each machine puts up 1000"), "{}", text);
    let network = Invitation::read(&home("paper")).unwrap().network;
    let expected: Vec<_> = network.stakes().into_iter().collect();
    let (stakes, reward) = stakes_in(&network.opening[1]).unwrap();
    assert_eq!((network.price(), reward, stakes.len(), stakes[0].1), (2, 40, 3, 1_000));
    assert!(expected.iter().all(|stake| stakes.contains(stake)));
    let (is_done, text) = open("other", &["reward", "40"]);
    assert!(!is_done && text.contains("nothing at stake") && !home("other").exists(), "{}", text);
    let (is_done, text) = open("other", &["stake", "10", "reward", "31"]);
    assert!(!is_done && text.contains("more than all of them put up"), "{}", text);

    // The same with short periods and turns, because a real period is ten minutes.
    let owner = key_file::open_locked(&home("bank"), "otter").unwrap();
    let stakes = network.stakes();
    let network = Network::open_with_stakes(&owner, 10_000, &stakes, 2, 40, 40);
    let paper = Invitation::new(network.clone(), Duration::from_millis(250), cards);
    let mut machines: Vec<_> = homes.iter().zip(&names).map(|(place, name)| {
        place.join(&paper).unwrap();
        OnItsOwn::start(&home(name), home(&format!("said-{}", name)))
    }).collect();
    machines[0].wait_until_it_says("it has a say, with a stake of 1000");
    let bank = home("bank").to_str().unwrap().to_string();
    let (ann, dan) = (home("ann"), home("dan"));
    let (ann, dan_home) = (ann.to_str().unwrap(), dan.to_str().unwrap());
    let says = |words: &[&str]| {
        let (is_done, text) = wallet_says("otter", words);
        assert!(is_done, "{:?}\n{}", words, text);
        text
    };
    says(&["hide", &bank, ann, "4000"]);

    // Dan's machine comes in as a guest. The wallet puts up money for it, out of its hidden coins.
    let said = home("said-dan");
    let mut command = Command::new(env!("CARGO_BIN_EXE_machine"));
    command.arg("join").arg(&dan).arg(addrs[0].to_string()).arg(spelled::network(&paper.name()));
    command.stdin(std::process::Stdio::null()).stdout(fs::File::create(&said).unwrap());
    machines.push(OnItsOwn(command.spawn().unwrap(), said));
    machines[3].wait_until_it_says("it has no stake");
    machines[3].wait_until_it_says("settled up to turn");
    let text = says(&["stake", &bank, dan_home, "1000"]);
    assert!(text.contains("you put up 1000 threads for your machine"), "{}", text);
    assert!(says(&["show", &bank, dan_home]).contains("your machine has a stake of 1000"));
    let (is_done, text) = wallet_says("otter", &["stake", &bank, dan_home, "5000"]);
    assert!(!is_done && text.contains("in secret"), "{}", text);
    machines[3].wait_until_it_says("it has a say, with a stake of 1000");

    // It earns something then. That goes back into hiding, and the stake is asked back.
    let key = Home::open(&dan).unwrap().card().key;
    let start = Instant::now();
    let earned = loop {
        let text = says(&["show", &bank, dan_home]);
        let line = text.lines().find(|line| line.starts_with("it has earned or got back "));
        let line = line.unwrap_or_else(|| panic!("{}", text)).to_string();
        let number = line.split_whitespace().find_map(|word| word.trim_matches('.').parse().ok());
        if number.unwrap_or(0u64) >= 10 {
            break number.unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{}", text);
        sleep(Duration::from_millis(500));
    };
    assert_eq!(earned % 10, 0);
    let text = says(&["collect", &bank, dan_home]);
    assert!(text.contains("in your wallet now, and it is hidden there"), "{}", text);
    let (is_done, text) = wallet_says("otter", &["unstake", &bank, dan_home, "1001"]);
    assert!(!is_done && text.contains("only has 1000"), "{}", text);
    assert!(says(&["unstake", &bank, dan_home, "all"]).contains("leave your machine on"));
    assert!(says(&["show", &bank, dan_home]).contains("on its way back: 1000"));
    machines[3].wait_until_it_says("it has no say any more");

    // Everyone can read all of that about dan's machine. But whoever paid for it is nowhere: the owner
    // of the bank only hid some money in the open once, long before.
    let visitor = Visitor::new(stakes, &addrs).unwrap();
    let (opening, length) = (&network.opening, network.hashes_per_turn);
    let history = visitor.whole_history(opening, length, Duration::from_secs(60)).unwrap();
    let (mut paid, mut hidden, mut staked) = (vec![], 0, vec![]);
    for event in history[2..].iter().flat_map(|entry| &entry.events) {
        match *event {
            Event::RingPayment { ref payment, .. } => paid.extend(payment.payout.clone()),
            Event::HiddenDeposit(ref deposit) if deposit.from == key => {
                assert!(deposit.tokens >= 8 && deposit.tokens % 2 == 0);
                hidden += 1;
            }
            Event::HiddenDeposit(ref deposit) => assert_eq!(deposit.from, owner.pubkey()),
            Event::Transaction(ref tr) => {
                assert_eq!(tr.from, key);
                staked.push(tr.plan.clone());
            }
            Event::Here(_) => {}
            // The machines say which rules they know. That is about them, and not about who paid.
            Event::Ready(ref ready) => assert!(ready.voter != owner.pubkey()),
            ref other => panic!("{:?}", other),
        }
    }
    assert!(paid.iter().all(|payout| payout.to == key));
    // It gets what it puts up and the fee for saying so.
    assert_eq!((paid[0].tokens, hidden, staked.len()), (1_002, 1, 2));
    drop(machines);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn nobody_can_put_somebody_else_on_the_list() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());
    let network = opening[1].id;
    let keys: Vec<Mint> = (0..3).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let at = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
    let machine = Machine::new(keys[0].keypair(), &opening, &seed, &stakes, 50).unwrap();
    let mut list = machine.neighbours(at(1), &[], 0);
    let only = |mut letters: Letters| {
        assert_eq!(letters.len(), 1);
        letters.pop().unwrap()
    };

    // Whoever knocks only gets a short answer first, at the address that was on the packet.
    let guest = KeyPair::new();
    let card = SignedCard::new(&guest, &network, at(100), 0);
    let knock = Message::Knock(card.clone(), None);
    let (answer, to) = only(list.receive(knock.clone(), at(100), 0));
    assert!(serialize(&answer).unwrap().len() < serialize(&knock).unwrap().len());
    assert_eq!((to, list.all().len()), (at(100), 0));
    let token = match answer {
        Message::Token(token) => token,
        other => panic!("{:?}", other),
    };
    // That answer is of no use for anybody else, and neither is a card that somebody changed, or
    // one for another network.
    let mut moved = card.clone();
    moved.address = at(101);
    let abroad = SignedCard::new(&guest, &hash(b"another network"), at(100), 0);
    let mut forged = card.clone();
    forged.key = keys[1].pubkey();
    let mut hear = |card: &SignedCard, from| {
        let said = list.receive(Message::Knock(card.clone(), Some(token)), from, 0);
        (said, list.all())
    };
    assert_eq!(hear(&card, at(101)), (vec![], vec![]));
    assert!(matches!(only(hear(&moved, at(101)).0).0, Message::Token(ref other) if *other != token));
    assert_eq!(hear(&abroad, at(100)), (vec![], vec![]));
    assert_eq!(hear(&forged, at(100)), (vec![], vec![]));
    // With both it gets in. It is told who has a stake, and that is all.
    let (said, all) = hear(&card, at(100));
    let mine = SignedCard::new(&keys[0].keypair(), &network, at(1), 0);
    assert_eq!((said, all), (vec![(Message::Welcome(vec![mine]), at(100))], vec![at(100)]));

    // Each comes with its own token here. Guests only get so many places.
    let mut knock = |list: &mut solana::neighbours::Neighbours, key: &KeyPair, port, number, now| {
        let card = SignedCard::new(key, &network, at(port), number);
        let token = match only(list.receive(Message::Knock(card.clone(), None), at(port), now)).0 {
            Message::Token(token) => token,
            other => panic!("{:?}", other),
        };
        list.receive(Message::Knock(card, Some(token)), at(port), now)
    };
    for port in 200..300 {
        knock(&mut list, &KeyPair::new(), port, 0, 1);
    }
    assert_eq!((list.all().len(), list.members().len()), (MAX_GUESTS, 0));
    // One with a stake always gets in, and only those are picked to hand on a payment quietly.
    knock(&mut list, &keys[1].keypair(), 2, 1, 1);
    assert_eq!((list.all().len(), list.members()), (MAX_GUESTS + 1, vec![at(2)]));

    // It moves to another address. Its old card doesn't bring it back.
    knock(&mut list, &keys[1].keypair(), 3, 5, 5);
    assert_eq!(list.members(), vec![at(3)]);
    assert_eq!(knock(&mut list, &keys[1].keypair(), 2, 1, 5), vec![]);
    assert_eq!(list.members(), vec![at(3)]);

    // Nobody can say where the rest are without being asked, and what they say is only a hint.
    let third = SignedCard::new(&keys[2].keypair(), &network, at(4), 0);
    let nobody = SignedCard::new(&KeyPair::new(), &network, at(5), 0);
    let news = Message::Welcome(vec![nobody, third]);
    assert_eq!(list.receive(news.clone(), at(100), 5), vec![]);
    assert_eq!(list.receive(news.clone(), at(3), 5), vec![]);
    list.take_turn(6);
    let (answer, to) = only(list.receive(Message::Token(hash(b"token")), at(3), 6));
    assert!(matches!(answer, Message::Knock(_, Some(_))) && to == at(3));
    let (answer, to) = only(list.receive(news, at(3), 6));
    assert!(matches!(answer, Message::Knock(_, None)) && to == at(4));
    assert_eq!(list.members(), vec![at(3)]);

    // Whoever is silent for long enough is gone, and doesn't take up a place.
    list.take_turn(6 + GONE);
    assert_eq!(list.all(), vec![at(3)]);
    list.take_turn(7 + GONE);
    assert_eq!(list.all(), vec![]);
}

/// What came to this socket from anyone who isn't one of these machines.
fn heard_from_strangers(spy: &UdpSocket, machines: &[SocketAddr]) -> Vec<Message> {
    let (mut buffer, mut heard) = (vec![0; 65_536], vec![]);
    while let Ok((len, from)) = spy.recv_from(&mut buffer) {
        if !machines.contains(&from) {
            heard.push(deserialize(&buffer[..len]).unwrap());
        }
    }
    heard
}

/// A machine that never votes or asks anything. It only lets strangers call, and notes what they say.
struct Listener {
    /// How many packets came from strangers, and what was in those that it could read.
    heard: Arc<Mutex<(usize, Vec<Message>)>>,
    is_over: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl Listener {
    fn start(address: SocketAddr, me: Me, machines: Vec<SocketAddr>) -> Self {
        let socket = UdpSocket::bind(address).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        let (heard, is_over) = (Arc::default(), Arc::new(AtomicBool::new(false)));
        let (notes, own_is_over): (Arc<Mutex<(usize, Vec<Message>)>>, _) =
            (Arc::clone(&heard), is_over.clone());
        let thread = spawn(move || {
            let (mut lines, mut buffer) = (Lines::new(me), vec![0; 65_536]);
            while !own_is_over.load(Ordering::Relaxed) {
                let (len, from) = match socket.recv_from(&mut buffer) {
                    Ok(received) => received,
                    Err(_) => continue,
                };
                if machines.contains(&from) {
                    continue;
                }
                let mut notes = notes.lock().unwrap();
                notes.0 += 1;
                let (packets, letter) = lines.receive(&buffer[..len], from, Instant::now());
                packets.iter().for_each(|(packet, to)| drop(socket.send_to(packet, to)));
                if let Some((letter, _)) = letter {
                    notes.1.push(deserialize(&letter).unwrap());
                }
            }
        });
        Listener { heard, is_over, thread }
    }

    /// How many packets there were since the last time, and what it could read.
    fn take(&self) -> (usize, Vec<Message>) {
        sleep(Duration::from_millis(200));
        std::mem::take(&mut *self.heard.lock().unwrap())
    }

    fn stop(self) {
        self.is_over.store(true, Ordering::Relaxed);
        self.thread.join().unwrap();
    }
}

#[test]
fn a_wallet_tells_only_its_own_machine() {
    let folder = std::env::temp_dir().join(format!("loomi-own-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |i: usize| folder.join(format!("home-{}", i));
    let first_port = 20_000 + ((std::process::id() + 4_500) % 9_000) as u16;
    let addrs = (first_port..30_100).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(5).collect();
    for i in 0..5 {
        let (place, address) = (home(i), addrs[i].to_string());
        assert!(machine_says(&["new".as_ref(), place.as_os_str(), address.as_ref()]).0);
    }
    let cards: Vec<_> = (0..5).map(|i| home(i).join("card")).collect();
    let (paper, bank) = (folder.join("invitation"), folder.join("bank"));
    assert!(open_a_network(&paper, &bank, "1000", &cards, "otter").0);
    // The last one is a spy. It is in the network, but it only listens and never answers.
    let spy_key = key_file::open(&home(4).join("key")).unwrap();
    let spy_me = Me::new(&spy_key, &Invitation::read(&paper).unwrap().network.opening[1].id);
    let spy = Listener::start(addrs[4], spy_me, addrs[..4].to_vec());
    let mut machines: Vec<_> = (0..4).map(|i| {
        let place = home(i);
        assert!(machine_says(&["join".as_ref(), place.as_os_str(), paper.as_os_str()]).0);
        OnItsOwn::start(&place, folder.join(format!("said-{}", i)))
    }).collect();
    let own = home(0);
    let (own, paper, bank) =
        (own.to_str().unwrap(), paper.to_str().unwrap(), bank.to_str().unwrap());
    let bob = folder.join("bob");
    let bob = bob.to_str().unwrap();
    let text = wallet_says("teapot", &["new", bob]).1;
    let to_bob = text.split_whitespace().find(|word| word.starts_with("hidden-")).unwrap();

    // The bank has a machine of its own, and names its folder. Everything goes through that one,
    // so the spy doesn't even hear that there is a wallet.
    for (args, line) in &[
        (vec!["hide", bank, own, "800"], "you hid 800 threads"),
        (vec!["pay", bank, own, to_bob, "35"], "you paid 35 threads in secret"),
        (vec!["show", bank, own], "in secret: 765"),
    ] {
        let (is_done, text) = wallet_says("otter", args);
        assert!(is_done && text.contains(line), "{:?} is missing in\n{}", line, text);
        assert!(!text.contains("no machine of your own"), "{}", text);
        assert_eq!(spy.take(), (0, vec![]), "the spy heard the wallet");
    }

    // Bob has only the invitation. He reads the ledger from everyone, because one machine alone
    // could show him an old one. But only one of them hears what he pays or asks about.
    let (is_done, text) = wallet_says("teapot", &["unhide", bob, paper, "10"]);
    assert!(is_done && text.contains("you gave no machine of your own"), "{}", text);
    let (_, heard) = spy.take();
    assert!(!heard.is_empty(), "bob didn't ask everyone for the ledger");
    for message in heard {
        match message {
            Message::Read(_) => {}
            other => panic!("the spy heard this from bob: {:?}", other),
        }
    }

    // If the bank's own machine is off, the wallet says so. It doesn't go to somebody else.
    drop(machines.remove(0));
    let (is_done, text) = wallet_says("otter", &["pay", bank, own, to_bob, "5"]);
    assert!(!is_done && text.contains("your own machine doesn't answer"), "{}", text);
    assert_eq!(spy.take(), (0, vec![]));
    spy.stop();
    drop(machines);
    fs::remove_dir_all(&folder).unwrap();
}

fn typed_wrong(text: &mut [u8]) {
    let last = text.last_mut().unwrap();
    *last = if *last == b'0' { b'1' } else { b'0' };
}

#[test]
fn anyone_can_open_a_network() {
    let folder = std::env::temp_dir().join(format!("loomi-open-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |i: usize| folder.join(format!("home-{}", i));
    // Another part of the ports than the other tests that need some for longer.
    let first_port = 1_100 + (std::process::id() % 8_000) as u16;
    let addrs = (first_port..10_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(4).collect();
    for i in 0..4 {
        let (place, address) = (home(i), addrs[i].to_string());
        assert!(machine_says(&["new".as_ref(), place.as_os_str(), address.as_ref()]).0);
    }
    let cards: Vec<_> = (0..4).map(|i| home(i).join("card")).collect();
    let (paper, wallet) = (folder.join("invitation"), folder.join("wallet"));

    // What makes no sense leaves nothing behind, no wallet and no invitation.
    let refused = |tokens: &str, cards: &[std::path::PathBuf], password: &str, why: &str| {
        let (is_done, text) = open_a_network(&paper, &wallet, tokens, cards, password);
        assert!(!is_done && text.contains(why), "{:?} is missing in\n{}", why, text);
        assert!(!paper.exists() && !wallet.exists());
    };
    let twice = [cards[0].clone(), cards[1].clone(), cards[0].clone()];
    refused("1000", &twice, "otter", "the same machine is in there twice");
    let copy = folder.join("same-address");
    let same_address = format!(
        "{{\"key\":{},\"address\":\"{}\"}}",
        String::from_utf8(fs::read(&cards[1]).unwrap()).unwrap()
            .split("\"key\":").nth(1).unwrap().split("]").next().unwrap().to_string() + "]",
        addrs[0]
    );
    fs::write(&copy, same_address).unwrap();
    refused("1000", &[cards[0].clone(), copy], "otter", "two machines have the same address");
    refused("1000", &[home(0).join("key")], "otter", "isn't the card of a machine");
    refused("0", &cards, "otter", "how much money");
    refused("-5", &cards, "otter", "how much money");
    refused("lots", &cards, "otter", "how much money");
    refused("1000", &cards, "", "an empty password locks nothing");

    // It asks for a password, and says what everyone will be able to see.
    let (is_done, text) = open_a_network(&paper, &wallet, "1000", &cards, "seven quiet otters");
    assert!(is_done, "{}", text);
    for line in &["choose a password", "4 machines", "as long as 3 of them are on", "everyone can see"] {
        assert!(text.contains(line), "{:?} is missing in\n{}", line, text);
    }
    let invitation = Invitation::read(&paper).unwrap();
    assert_eq!(invitation.addrs(), addrs);
    assert_eq!(invitation.network.stakes().values().collect::<Vec<_>>(), vec![&10; 4]);

    // The invitation goes to everybody, so nothing secret may be in there. The wallet is locked.
    let bank = key_file::open_locked(&wallet, "seven quiet otters").unwrap();
    assert!(key_file::open(&wallet).is_err() && key_file::open_locked(&wallet, "otter").is_err());

    // It never writes over an invitation, and an old wallet needs its own password.
    let before = fs::read(&paper).unwrap();
    assert!(!open_a_network(&paper, &wallet, "1000", &cards, "seven quiet otters").0);
    assert!(fs::read(&paper).unwrap() == before);
    let second = folder.join("second-invitation");
    let (is_done, text) = open_a_network(&second, &wallet, "1000", &cards, "otter");
    assert!(!is_done && text.contains("isn't the right password"), "{}", text);
    assert!(!second.exists());
    // With the right one the same person can open another network, and hears what can go wrong.
    let (is_done, text) = open_a_network(&second, &wallet, "1000", &cards, "seven quiet otters");
    assert!(is_done && text.contains("could be used again in the other one"), "{}", text);
    assert!(Invitation::read(&second).unwrap().network.seed != invitation.network.seed);

    // From here on it takes one command for each machine, and the money is really there.
    let machines: Vec<_> = (0..4).map(|i| {
        let place = home(i);
        let (is_done, text) =
            machine_says(&["join".as_ref(), place.as_os_str(), paper.as_os_str()]);
        assert!(is_done, "{}", text);
        OnItsOwn::start(&place, folder.join(format!("said-{}", i)))
    }).collect();
    let network = &invitation.network;
    let owner = bank.pubkey();
    let bank = Wallet::new(bank, network.seed, network.stakes(), &addrs).unwrap();
    let (bob, patience) = (KeyPair::new().pubkey(), Duration::from_secs(60));
    assert!(bank.prove(&bank.pay(bob, 400), patience).is_some());
    assert_eq!(bank.balance_of(&bob, patience), Some(400));
    assert_eq!(bank.balance_of(&owner, patience), Some(600));
    drop(machines);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_machine_can_be_started_on_its_own() {
    let folder = std::env::temp_dir().join(format!("loomi-home-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = |i: usize| folder.join(format!("home-{}", i));
    let first_port = 10_000 + (std::process::id() % 9_000) as u16;
    let addrs = (first_port..20_000).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    let addrs: Vec<_> = addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(5).collect();

    // Each owner makes a home for a machine. A second try can't replace the key in there.
    for i in 0..5 {
        let address = addrs[i].to_string();
        let place = home(i);
        let args = ["new".as_ref(), place.as_os_str(), address.as_ref()];
        let (is_done, text) = machine_says(&args);
        assert!(is_done && text.contains(&address), "{}", text);
        let key = fs::read(home(i).join("key")).unwrap();
        assert!(!machine_says(&args).0);
        assert!(fs::read(home(i).join("key")).unwrap() == key);
    }
    let nowhere = folder.join("nowhere");
    for address in &["0.0.0.0:4000", "127.0.0.1:0", "my house"] {
        assert!(!machine_says(&["new".as_ref(), nowhere.as_os_str(), address.as_ref()]).0);
        assert!(!nowhere.exists());
    }

    // Four of them open a network. The fifth isn't in it.
    let mint = Mint::new(1_000);
    let cards: Vec<_> = (0..4).map(|i| Home::open(&home(i)).unwrap().card().clone()).collect();
    let stakes: HashMap<_, _> = cards.iter().map(|card| (card.key, 10)).collect();
    let network = Network::new(mint.seed(), mint.create_entries(), &stakes, 100);
    let invitation = Invitation::new(network.clone(), Duration::from_millis(500), cards.clone());
    let paper = folder.join("invitation");
    invitation.write(&paper).unwrap();
    assert!(invitation.write(&paper).is_err());
    assert_eq!(Invitation::read(&paper).unwrap(), invitation);
    // The check of a saved ledger can read the same file.
    assert_eq!(Network::read(&paper).unwrap(), network);

    let (is_done, text) = machine_says(&["start".as_ref(), home(0).as_os_str()]);
    assert!(!is_done && text.contains("has no invitation yet"), "{}", text);
    for i in 0..4 {
        // Doing it twice changes nothing.
        for _ in 0..2 {
            let (is_done, text) =
                machine_says(&["join".as_ref(), home(i).as_os_str(), paper.as_os_str()]);
            assert!(is_done, "{}", text);
        }
    }
    let (is_done, text) = machine_says(&["join".as_ref(), home(4).as_os_str(), paper.as_os_str()]);
    assert!(!is_done && text.contains("isn't in this invitation"), "{}", text);
    assert!(!home(4).join("invitation").exists());
    let other = Invitation::new(network, Duration::from_millis(600), cards);
    let other_paper = folder.join("other-invitation");
    other.write(&other_paper).unwrap();
    let (is_done, text) =
        machine_says(&["join".as_ref(), home(0).as_os_str(), other_paper.as_os_str()]);
    assert!(!is_done && text.contains("belongs to another network"), "{}", text);

    // One command each, and they are a network that a wallet can pay on.
    let mut machines: Vec<_> = (0..4)
        .map(|i| OnItsOwn::start(&home(i), folder.join(format!("said-{}", i))))
        .collect();
    let patience = Duration::from_secs(60);
    let bank = Wallet::new(mint.keypair(), mint.seed(), stakes, &addrs[..4]).unwrap();
    let bob = KeyPair::new().pubkey();
    let first = bank.pay(bob, 100);
    assert!(bank.prove(&first, patience).is_some());
    machines.iter().for_each(|machine| machine.wait_until_it_says("things written in it: 1"));

    // Nobody can start the same machine twice, or two of them would speak with one key.
    let (is_done, text) = machine_says(&["start".as_ref(), home(3).as_os_str()]);
    assert!(!is_done && text.contains("another machine is using this ledger"), "{}", text);

    // One is killed. The others go on, and it comes back with the same command.
    drop(machines.pop());
    let second = bank.pay(bob, 20);
    assert!(bank.prove(&second, patience).is_some());
    machines.push(OnItsOwn::start(&home(3), folder.join("said-again")));
    machines[3].wait_until_it_says("turns in its ledger, and all of them are right");
    machines[3].wait_until_it_says("things written in it: 2");
    assert_eq!(bank.balance_of(&bob, patience), Some(120));

    // Nothing in its folder says where the payments came from.
    drop(machines);
    for file in fs::read_dir(home(3)).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let known = ["key", "card", "invitation", "ledger", "ledger.votes", "promises"];
        assert!(known.contains(&&name[..]), "what is {}?", name);
    }
    let reader = Network::read(&paper).unwrap().machine(KeyPair::new()).unwrap();
    let check_up = reader.check_ledger(&home(3).join("ledger")).unwrap();
    assert!(check_up.is_whole(), "{:?}", check_up.explain());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_spy_cannot_tell_who_paid_when_payments_travel_quietly() {
    let demo = Command::new(env!("CARGO_BIN_EXE_spy-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order. Who is heard and guessed is different every time.
    let mut rest = &text[..];
    for line in &[
        "machine new ann 127.0.0.1:",
        "machine open invitation bank 1000 ann/card",
        "machine start ann aloud",
        "wallet pay ann-wallet ann hidden-",
        "the old way",
        "ann paid. the spy heard it first from ann",
        "gus paid. the spy heard it first from gus",
        "machine start ann\n",
        "the quiet way",
        "ann paid. ",
        "gus paid. ",
        "the spy was right this often",
        "the old way: ",
        "handed on quietly: ",
        "a blind guess: ",
        "the baker's wallet has 252",
        "what a spy can still do",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    let count = |start: &str| -> usize {
        let result = text.split("the spy was right this often").nth(1).unwrap();
        let line = result.lines().find(|line| line.trim().starts_with(start)).unwrap();
        let mut words = line.split_whitespace().rev();
        assert_eq!((words.next(), words.next()), (Some("42"), Some("of")), "{}", line);
        words.next().unwrap().parse().unwrap()
    };
    // The old way it nearly has to be all of them. The quiet way it is about ten on most days, but
    // it depends a lot on whose payments happen to go past the spy.
    let (aloud, quiet) = (count("the old way: "), count("handed on quietly: "));
    println!("the spy was right {} times the old way, and {} times the quiet way", aloud, quiet);
    assert!(aloud >= 40 && quiet <= 28, "{}", text);
}

#[test]
fn the_speed_demo_runs_from_start_to_finish() {
    let demo = Command::new(env!("CARGO_BIN_EXE_speed-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order. The numbers in between are different every time.
    let mut rest = &text[..];
    for line in &[
        "making 200 open payments between 20 people, and 8 private ones",
        "five machines that work the old way",
        "200 open payments took",
        "8 private payments took",
        "five machines that work the way they do now",
        "200 open payments took",
        "8 private payments took",
        "200 open payments, side by side",
        "the old way: ",
        "now: ",
        "8 private payments, side by side",
        "the old way: ",
        "now: ",
        "all ten have the same balance for each of the 20 people",
        "ran on one computer",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    // Both races end with everything done, four counts say what took longest, and all ten
    // machines say the same.
    let ends = |count: &str| {
        let full = format!("{} {}", "#".repeat(20), count);
        text.lines().filter(|line| line.matches(&full).count() == 2).count()
    };
    assert!(ends("200") >= 1 && ends("8") >= 1, "{}", text);
    assert_eq!(text.matches("a second. what took longest was ").count(), 4, "{}", text);
    let same = "the people have 2000000, the bank 7999760, and 240 is hidden";
    assert_eq!(text.matches(same).count(), 10, "{}", text);
}

#[test]
fn a_faker_copies_a_coin_and_the_wallet_tells_which_is_which() {
    let demo = Command::new(env!("CARGO_BIN_EXE_coin-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    let errors = String::from_utf8_lossy(&demo.stderr);
    assert!(demo.status.success(), "{}\n{}", text, errors);

    // These have to come in this order.
    let mut rest = &text[..];
    for line in &[
        "mia types: cargo run --release --bin wallet make-coin my-wallet my-machine 1000 BOAT Paper Boat",
        "you made BOAT-1, Paper Boat. there are 1000 of it",
        "send-coin my-wallet my-machine BOAT open-",
        "you sent 250 of BOAT-1, Paper Boat",
        "coin BOAT-1, Paper Boat. made by open-",
        // Rex tries what is easier to see through first.
        "this didn't work: a ticker has 3 to 6 capital letters",
        "this didn't work: only the network's own money is called threads",
        "this didn't work: this wallet doesn't have that much of this coin",
        "rex types: cargo run --release --bin wallet make-coin my-wallet my-machine 1000 BOAT Paper Boat",
        "you made BOAT-2, Paper Boat. there are 1000 of it",
        "don't mix it up with BOAT-1",
        "this is what ben sees",
        "coin BOAT-1, Paper Boat",
        "coin BOAT-2, Paper Boat",
        "this didn't work: 2 coins have this ticker",
        "you sent 50 of BOAT-1, Paper Boat",
        "explorer coin my-machine BOAT",
        "coin BOAT-1, Paper Boat",
        "there are 1000 of it, and there will never be more",
        "coin BOAT-2, Paper Boat",
        "explorer coin-json my-machine BOAT-1",
        "every machine has the same history",
        "every wallet has what the ledger says",
        "what this doesn't do",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}\nafter that comes\n{}", line, text, rest));
        rest = &rest[place + line.len()..];
    }
    // What it printed for a website is whole, and can be read by one.
    let json = &text[text.find("\n{\n").unwrap()..text.find("\n}\n").unwrap() + 2];
    let card: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!((&card["label"], &card["supply"], &card["like"][0]), (&"BOAT-1".into(), &"1000".into(), &"BOAT-2".into()));
}

#[test]
fn a_coin_has_a_name_that_never_changes() {
    // Nothing odd fits in a name. The last ones look harmless on a screen.
    let good = CoinName::new("Paper Boat 2", "BOAT").unwrap();
    assert_eq!((good.name(), good.ticker()), ("Paper Boat 2", "BOAT"));
    let long = "a".repeat(31);
    for name in &["", "ab", &long, " boat", "boat ", "paper  boat", "2 boats", "boat!", "bo\nat", "p\u{430}per", "bo\u{200b}at"] {
        assert!(CoinName::new(name, "BOAT").is_err(), "{:?}", name);
    }
    for ticker in &["", "AB", "BOATING", "boat", "B0AT", "BO T", "BO\u{410}T"] {
        assert!(CoinName::new("Paper Boat", ticker).is_err(), "{:?}", ticker);
    }
    // And no coin passes for the network's own money.
    for (name, ticker) in &[("threads", "ABC"), ("Real THREADS", "ABC"), ("thr34d5", "ABC"), ("t h r e a d s", "ABC"),
        ("Paper Boat", "THREAD"), ("Paper Boat", "THRDS")]
    {
        let problem = CoinName::new(name, ticker).unwrap_err();
        assert_eq!(problem, "only the network's own money is called threads", "{} {}", name, ticker);
    }

    let (bank, ann, mallory) = (Mint::new(1), KeyPair::new(), KeyPair::new());
    let stakes: HashMap<_, _> = Some((bank.pubkey(), 10)).into_iter().collect();
    let network = Network::open(&bank.keypair(), 1_000, &stakes);
    let id = network.seed;
    let boat = || CoinName::new("Paper Boat", "BOAT").unwrap();
    let old = Transaction::new_coin(&ann, 7, id);
    let hers = Transaction::new_named_coin(&ann, 100, boat(), id);
    let copy = Transaction::new_named_coin(&mallory, 100, boat(), id);

    // With the rules of today no machine writes a name down, and none believes one that does.
    let mut acc = Accountant::new_from_entries(network.clone().with_rules(NAMED_COINS - 1).opening, None);
    assert_eq!(acc.process_transaction(hers.clone()), Err(AccountingError::TooEarly));
    assert!(acc.coins.made().is_empty());

    // With the next ones, a coin without a name still works, and mallory may use the same words as ann.
    let mut ledger = network.with_rules(NAMED_COINS).opening;
    let seed = id;
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    for tr in &[&old, &hers, &copy] {
        acc.process_transaction((*tr).clone()).unwrap();
    }
    // Nobody can say it again with another name. Then it isn't signed any more.
    let mut renamed = hers.clone();
    renamed.plan = Plan::Coin(CoinAction::CreateNamed { supply: 100, name: CoinName::new("Tin Boat", "BOAT").unwrap() });
    assert_eq!(acc.process_transaction(renamed), Err(AccountingError::InvalidTransfer));
    assert_eq!(acc.process_transaction(hers.clone()), Err(AccountingError::InvalidTransferSignature));
    // A bad name that somebody put together by hand and signed is refused by every machine. The text has to
    // stay as long as it was.
    let bytes = serialize(&hers.plan).unwrap();
    let place = bytes.windows(10).position(|part| part == b"Paper Boat").unwrap();
    for bad in &[&b"Paper\nBoat"[..], b"My Threads"] {
        let mut bytes = bytes.clone();
        bytes[place..place + 10].copy_from_slice(bad);
        let mut tr = hers.clone();
        tr.plan = deserialize(&bytes).unwrap();
        tr.sign(&ann);
        assert_eq!(acc.process_transaction(tr), Err(AccountingError::InvalidTransfer));
    }
    let give = Transaction::new_coin_payment(&ann, hers.sig, bank.pubkey(), 30, id);
    acc.process_transaction(give).unwrap();
    record(acc, &mut ledger);

    // Whoever reads the ledger comes to the same numbers. They tell the two apart, and the words can't.
    let read = Accountant::replay(&ledger, &seed, None).unwrap();
    let made = read.coins.made();
    assert_eq!(made.iter().map(|coin| (coin.number, coin.id)).collect::<Vec<_>>(),
        vec![(1, old.sig), (2, hers.sig), (3, copy.sig)]);
    let same = read.coins.with_ticker("BOAT");
    assert_eq!(same, vec![&made[1], &made[2]]);
    assert_eq!((same[0].maker, same[1].maker), (ann.pubkey(), mallory.pubkey()));
    let hers = read.coins.about(&hers.sig).unwrap();
    assert_eq!((hers.supply, hers.name.clone()), (100, Some(boat())));
    assert_eq!(read.coins.about(&old.sig).unwrap().name, None);
    assert_eq!((read.coins.balance(&hers.id, &ann.pubkey()), read.coins.balance(&hers.id, &bank.pubkey())), (70, 30));
    let told = explain(&ledger, &seed).join("\n");
    assert!(told.contains(&format!("makes a new coin, Paper Boat, BOAT-2 ({}), and has all 100", short(&hers.id))), "{}", told);

    // The explorer tells the two apart in every line. Without the start of the ledger it can't count them, and says no
    // number at all.
    let sent = |label: &str| format!("sends {} 30 of the coin {} ({})", short(&bank.pubkey()), label, short(&hers.id));
    assert!(told.contains(&sent("BOAT-2")) && told.contains(&format!("BOAT-3 ({})", short(&copy.sig))), "{}", told);
    let part = explain(&ledger[2..], &ledger[1].id).join("\n");
    assert!(part.contains(&sent("BOAT")) && !part.contains("BOAT-"), "{}", part);

    // A ledger from before is read like it always was, because the new kind came after the others.
    let withdraw = CoinAction::Withdraw { offer: Signature::default() };
    assert_eq!(serialize(&withdraw).unwrap()[..4], [4, 0, 0, 0]);
}

#[test]
fn a_running_network_goes_over_to_coins_with_names() {
    // This one runs with the rules before there were names, and its machines know nothing that came later.
    assert!(VERSION >= NAMED_COINS);
    let folder = std::env::temp_dir().join(format!("loomi-named-rules-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (ann, bob) = (KeyPair::new(), KeyPair::new().pubkey());
    let (network, mints) = open_with_stakes(&ann, &[1_000; 4]);
    let network = network.with_rules(NAMED_COINS - 1);
    let make = |i: usize, version| {
        let mut machine = network.machine(mints[i].keypair()).unwrap();
        machine.know_version(version);
        machine
    };
    let reopen = |version| {
        let mut machine = make(3, version);
        machine.keep_ledger(&folder.join("ledger")).unwrap();
        machine.keep_promises(&folder.join("promises")).unwrap();
        machine
    };
    // Nobody gave the fourth machine the new program.
    let mut machines: Vec<Machine> = (0..3).map(|i| make(i, NAMED_COINS)).collect();
    machines.push(reopen(NAMED_COINS - 1));
    let all = [0, 1, 2, 3];
    let first = (1 + NOTICE) * 10;
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let boat = |turn| {
        let name = CoinName::new("Paper Boat", "BOAT").unwrap();
        Event::Transaction(Transaction::new_named_coin(&ann, 100, name, stamps.make(turn)))
    };
    let has = |machine: &Machine, event: &Event| machine.history().iter().any(|entry| entry.events.contains(event));

    // Ann makes a coin like people always did. A name is too early. No machine passes it on for a wallet, and if
    // somebody puts it in line everywhere, nobody writes it down.
    let old_coin = Transaction::new_coin(&ann, 7, stamps.make(0));
    machines[0].submit(Event::Transaction(old_coin.clone())).unwrap();
    let early = boat(0);
    assert!(machines.iter_mut().all(|machine| machine.hand_on(early.clone(), true, 0).is_empty()));
    machines.iter_mut().for_each(|machine| drop(machine.submit(early.clone())));
    (0..first - 1).for_each(|turn| live_through(&mut machines, &all, turn));
    assert_eq!(machines.iter().map(Machine::next_version).collect::<Vec<_>>(), vec![Some((first, NAMED_COINS)); 4]);
    assert!(machines[0].hand_on(boat(first - 2), true, first - 2).is_empty());
    live_through(&mut machines, &all, first - 1);
    assert!(machines.iter().all(|machine| machine.too_old().is_none()));
    assert!(!has(&machines[0], &early));
    let known = machines[3].history().to_vec();

    // From the first turn with the new rules on it works. The old coin has the first number, and can be sent.
    live_through(&mut machines, &all, first);
    let named = boat(first);
    machines[0].submit(named.clone()).unwrap();
    let send = Transaction::new_coin_payment(&ann, old_coin.sig, bob, 3, stamps.make(first));
    machines[0].submit(Event::Transaction(send)).unwrap();
    (first + 1..first + 15).for_each(|turn| live_through(&mut machines, &all, turn));
    assert!(machines[..3].iter().all(|machine| has(machine, &named)));
    // The fourth stopped before that, and can say why. It didn't have to read what it doesn't know.
    assert_eq!(machines[3].too_old(), Some((first, NAMED_COINS)));
    assert!(machines[3].history() == &known[..] && machines[3].take_findings().is_empty());

    // It gets the new program, goes on from its own folder, and comes to the same coins with the same numbers.
    drop(machines.pop());
    machines.push(reopen(NAMED_COINS));
    (first + 15..first + 30).for_each(|turn| live_through(&mut machines, &all, turn));
    assert!(machines[3].history() == machines[0].history() && machines[3].too_old().is_none());
    let made: Vec<Vec<_>> = machines.iter().map(|machine| {
        let books = Accountant::replay(machine.history(), &network.seed, None).unwrap();
        assert_eq!(books.coins.balance(&old_coin.sig, &bob), 3);
        books.coins.made().to_vec()
    }).collect();
    assert!(made.iter().all(|coins| *coins == made[0]));
    let list: Vec<_> = made[0].iter().map(|coin| (coin.number, coin.name.as_ref().map(CoinName::ticker))).collect();
    assert_eq!(list, vec![(1, None), (2, Some("BOAT"))]);

    // The checker that believes no machine agrees, and it finds a name that came one turn too early.
    let history = machines[3].history();
    let wrong = |history: &[Entry]| {
        let books = SecondBooks::count(history, &network.stakes());
        books.problems.iter().any(|(_, problem)| problem.contains("before the rules have names"))
    };
    assert!(!wrong(history));
    let mut early = history.to_vec();
    early[2 + first as usize - 1].events.push(boat(first - 1));
    assert!(wrong(&early));
    fs::remove_dir_all(&folder).unwrap();
}

/// A ledger of a network with one machine, written turn by turn.
struct OneMachine {
    network: Network,
    stamps: Stamps,
    ledger: Vec<Entry>,
}

impl OneMachine {
    fn new(bank: &KeyPair, rules: u32) -> Self {
        let network = open_with_stakes(bank, &[1_000]).0.with_rules(rules);
        let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
        OneMachine { stamps, ledger: network.opening.clone(), network }
    }

    /// The turn that comes next.
    fn turn(&self) -> u64 {
        self.ledger.len() as u64 - 2
    }

    fn books(&self) -> Accountant {
        Accountant::new_from_entries(self.ledger.clone(), None)
    }

    /// Write one turn with these in it, and say what everybody has then.
    fn write(&mut self, wishes: Vec<Transaction>) -> Accountant {
        let mut acc = self.books();
        wishes.into_iter().for_each(|tr| acc.process_transaction(tr).unwrap());
        record(acc, &mut self.ledger);
        self.books()
    }

    /// Turns in which nothing happens, up to this one.
    fn rest_until(&mut self, turn: u64) {
        while self.turn() < turn {
            let id = self.ledger[self.ledger.len() - 1].id;
            self.ledger.push(create_entry(&id, 0, vec![]));
        }
    }

    fn market(&self, bank: &KeyPair, supply: u64, ticker: &str) -> Transaction {
        let name = CoinName::new("Paper Boat", ticker).unwrap();
        Transaction::new_coin_with_market(bank, supply, name, self.stamps.make(self.turn()))
    }

    fn order(&self, who: &KeyPair, coin: Signature, order: Order, more: u64) -> Transaction {
        Transaction::new_trade(who, coin, order, self.turn() + more, self.stamps.make(self.turn()))
    }
}

#[test]
fn a_new_coin_can_change_its_price_in_every_turn_from_the_first_one() {
    let bank = KeyPair::new();
    let mut one = OneMachine::new(&bank, EVERY_TURN);
    let people: Vec<KeyPair> = (0..6).map(|_| KeyPair::new()).collect();
    let (ann, ben, rob) = (&people[0], &people[1], &people[2]);
    one.write(people.iter().map(|who| Transaction::new(&bank, who.pubkey(), 1_500, one.stamps.make(0))).collect());
    let made = one.market(&bank, 1_000_000, "BOAT");
    let coin = made.sig;
    let pool = |acc: &Accountant| *acc.coins.markets().get(&coin).unwrap().pool();
    let has = |acc: &Accountant, who: &KeyPair| acc.coins.balance(&coin, &who.pubkey());

    // Rob is there in the same turn as the coin itself, and has his at its end. A million coins count 5,000 threads.
    let early = one.order(rob, coin, buy(100), 0);
    let opened = one.turn();
    let first = one.write(vec![made, early]);
    assert_eq!((has(&first, rob), pool(&first).threads()), (99 * 1_000_000 / (5_000 + 2 * 99), 100));
    assert!(first.coins.markets().get(&coin).unwrap().waiting().is_empty());

    // In the next turn two order, and pay the same, in whatever order they stand there. It is more than rob paid.
    let pair = vec![one.order(ann, coin, buy(100), 0), one.order(ben, coin, buy(100), 0)];
    let price = pool(&first).price();
    let second = one.write(pair);
    let share = (99 * price.1 as u128 / (price.0 + 2 * 198) as u128) as u64;
    assert_eq!((has(&second, ann), has(&second, ben)), (share, share));
    assert!(share < has(&first, rob));
    // What everybody is shown is what the pool has after this turn, and nearly what those two paid: only the part of the
    // trade that stays in there makes a difference.
    let shown = pool(&second).price();
    let (paid, now) = ((price.0 + 2 * 198) as f64 / price.1 as f64, shown.0 as f64 / shown.1 as f64);
    assert!(now >= paid * 0.9999 && now < paid * 1.001, "{} and {}", paid, now);
    let list = Prices::new(&second.coins, &one.ledger, &[0; 16]);
    let text = decimal((shown.0.into(), shown.1.into()));
    assert_eq!((list.coins[0].price_in_threads.clone(), list.coins[0].is_opening), (Some(text), false));

    // The same money buys less and less, turn after turn. When somebody sells, it gets cheaper at once.
    let mut last = share;
    for _ in 0..5 {
        let before = has(&one.books(), ann);
        let now = has(&one.write(vec![one.order(ann, coin, buy(100), 0)]), ann) - before;
        assert!(now < last);
        last = now;
    }
    let rounds = Trades::read(&one.ledger).remove(&coin).unwrap();
    let turns: Vec<u64> = rounds.iter().map(|round| round.turn).collect();
    assert_eq!(turns, (opened..opened + 7).collect::<Vec<_>>());
    let dear = pool(&one.books()).price();
    let cheap = pool(&one.write(vec![one.order(rob, coin, sell(has(&first, rob)), 0)])).price();
    assert!(u128::from(cheap.0) * u128::from(dear.1) < u128::from(dear.0) * u128::from(cheap.1));
    let told = explain(&one.ledger, &one.network.seed).join("\n");
    assert!(told.contains("settles this turn, with one price for all") && !told.contains("a round of"), "{}", told);

    // The two limits still hold: the last turn, and the least. Whoever wants too much has everything back at once.
    let late = Transaction::new_trade(ann, coin, buy(5), one.turn() - 1, one.stamps.make(one.turn()));
    assert_eq!(one.books().process_transaction(late), Err(AccountingError::Market(TradeError::TooLate)));
    let had = one.books().get_balance(&ben.pubkey());
    let picky = one.order(ben, coin, Order { least: 900_000, ..buy(100) }, 0);
    assert_eq!(one.write(vec![picky]).get_balance(&ben.pubkey()), had);

    // What the maker buys is counted for the first 3600 turns, and all of it together.
    let part = |acc: &Accountant, part| acc.coins.markets().get(&coin).unwrap().part(part);
    one.write(vec![one.order(&bank, coin, buy(50), 0)]);
    one.rest_until(opened + COUNTED - 1);
    let counted = one.write(vec![one.order(&bank, coin, buy(50), 0)]);
    assert_eq!(part(&counted, MarketPart::MakerBought), has(&counted, &bank));
    let after = one.write(vec![one.order(&bank, coin, buy(50), 0)]);
    assert!(has(&after, &bank) > has(&counted, &bank));
    assert_eq!(part(&after, MarketPart::MakerBought), has(&counted, &bank));
    assert_eq!(part(&after, MarketPart::CountedUntil), opened + COUNTED - 1);

    // Everybody sells all of it. The pool is not empty after that, and nobody got a thread that was only counted.
    let all: Vec<Transaction> = people.iter().chain(Some(&bank)).filter(|who| has(&after, who) > 0)
        .map(|who| one.order(who, coin, sell(has(&after, who)), 0)).collect();
    let end = pool(&one.write(all));
    assert!(end.coins() == 1_000_000 && end.threads() > 0 && end.price().0 == 5_000 + end.threads(), "{:?}", end);
    let books = SecondBooks::count(&one.ledger, &one.network.stakes());
    assert!(books.problems.is_empty(), "{:?}", books.problems);
}

#[test]
fn a_cheating_machine_earns_little_from_an_order_with_a_close_limit() {
    let bank = KeyPair::new();
    let mut one = OneMachine::new(&bank, EVERY_TURN);
    let (ann, mallory) = (KeyPair::new(), KeyPair::new());
    one.write([&ann, &mallory].iter().map(|who| Transaction::new(&bank, who.pubkey(), 4_000, one.stamps.make(0))).collect());
    let made = one.market(&bank, 1_000_000, "BOAT");
    let coin = made.sig;
    one.write(vec![made]);
    let look = |one: &OneMachine, side, brings| {
        Preview::new(one.books().coins.markets().get(&coin).unwrap(), side, brings, one.turn()).unwrap()
    };
    let has = |acc: &Accountant, who: &KeyPair| acc.coins.balance(&coin, &who.pubkey());
    let threads_of = |acc: &Accountant, who: &KeyPair| acc.get_balance(&who.pubkey()).unwrap();

    // What a machine could earn from orders of different sizes in a new market, for each limit.
    println!("{:>8}{:>8}{:>12}{:>12}{:>12}{:>12}", "threads", "usual", "at usual", "within 1", "within 5", "no limit");
    let rows: Vec<Vec<u64>> = [10, 50, 100, 200, 400, 1_000, 5_000].iter().map(|brings| {
        let preview = look(&one, Side::Buy, *brings);
        let earns = |percent| preview.squeezed(preview.within(percent));
        let row = vec![*brings, preview.usual(), earns(preview.usual()), earns(1), earns(5), preview.squeezed(1)];
        println!("{:>8}{:>8}{:>12}{:>12}{:>12}{:>12}", row[0], row[1], row[2], row[3], row[4], row[5]);
        // A closer limit never leaves it more.
        assert!(row[3] <= row[4] && row[4] <= row[5] && row[2] <= row[4], "{:?}", row);
        row
    }).collect();
    // Nobody can earn anything from small orders. From big ones without a limit it is a lot.
    assert!(rows[..2].iter().all(|row| row[1] == 5 && row[5] == 0), "{:?}", rows);
    assert!(rows[4][1] == 1 && rows[4][5] > 3 * rows[4][2], "{:?}", rows);

    // Now it really does that, with orders in a ledger. Ann looks and signs. Mallory's machine leaves her order out and
    // buys first, as much as is best for it. It sells in the turns after hers.
    let mut cheat = |ann_wants: &dyn Fn(&Preview) -> u64, more: u64| {
        let preview = look(&one, Side::Buy, 400);
        let least = ann_wants(&preview);
        let pool = *one.books().coins.markets().get(&coin).unwrap().pool();
        let best = squeeze(&pool, &Order { side: Side::Buy, brings: 400, least });
        let start = one.books();
        let before = one.write(vec![one.order(&mallory, coin, buy(best.brings + more), 0)]);
        let after = one.write(vec![one.order(&ann, coin, Order { least, ..buy(400) }, 0)]);
        let (bought, mut left) = (has(&after, &ann) - has(&before, &ann), has(&after, &mallory));
        for i in 0..4 {
            let part = left / (4 - i);
            left -= part;
            one.write(vec![one.order(&mallory, coin, sell(part), 0)]);
        }
        let end = one.books();
        assert_eq!(has(&end, &mallory), 0);
        let earned = threads_of(&end, &mallory) - threads_of(&start, &mallory);
        // Ann goes out again, so that the next one starts in nearly the same market.
        let hers = has(&end, &ann);
        if hers > 0 {
            one.write(vec![one.order(&ann, coin, sell(hers), 0)]);
        }
        println!("shown {}, insists on {}, gets {}. mallory brings {} and earns {} of {}", preview.gets, least, bought,
            best.brings + more, earned, best.gains);
        (preview, least, bought, earned, best.gains as i64)
    };
    let (_, _, careless, much, expected) = cheat(&|_| 1, 0);
    // The estimate counts the part of the maker for the machine. Mallory didn't make this coin.
    assert!(much > 0 && much <= expected && expected - much <= 10, "{} and {}", much, expected);
    let (_, least, careful, little, _) = cheat(&Preview::least, 0);
    assert!(careful >= least && careful > careless && little < much / 3, "{} and {}", little, much);
    // If it buys more than that, ann has her threads back, and it pays for all of this itself.
    let (_, _, nothing, lost, _) = cheat(&Preview::least, 60);
    assert!(nothing == 0 && lost < 0, "{} and {}", nothing, lost);

    // Many small orders leave it nothing. The same goes for the other side: somebody who sells.
    let cheap: Vec<u64> = (0..8).map(|_| {
        let small = look(&one, Side::Buy, 50);
        one.write(vec![one.order(&ann, coin, buy(50), 0)]);
        small.squeezed(small.least())
    }).collect();
    assert_eq!(cheap, vec![0; 8]);
    let hers = has(&one.books(), &ann);
    let (small, all) = (look(&one, Side::Sell, hers / 20), look(&one, Side::Sell, hers));
    assert_eq!((small.usual(), small.squeezed(small.least())), (5, 0));
    assert!(all.squeezed(1) > all.squeezed(all.least()) && all.usual() < 5, "{:?}", all);

    // A close limit costs something too. Ten robots rush into a new market with 100 threads each, two in every turn. An order of
    // ann needs two turns after she looked. While they push she isn't settled, and with more room she is.
    let mut pool = Pool::new(1_000_000).unwrap();
    let mut shown = vec![];
    let mut got = vec![];
    for turn in 0..8 {
        if turn > 1 {
            let gets = |least: u64| pool.clone().settle(&[Order { least, ..buy(40) }]).gets[0];
            let before: u64 = shown[turn - 2];
            let within = |percent: u64| (before * (100 - percent) + 99) / 100;
            got.push((gets(within(5)).is_some(), gets(within(20)).is_some()));
            println!("turn {}: ann was shown {}, and it would be {} now", turn, before, gets(1).unwrap());
        }
        shown.push(pool.clone().settle(&[buy(40)]).gets[0].unwrap());
        if turn < 5 {
            let robots = pool.settle(&[buy(100), buy(100)]).gets;
            println!("turn {}: two robots get {:?} each", turn, robots[0].unwrap());
        }
    }
    println!("settled within 5 and within 20 percent: {:?}", got);
    assert_eq!(got.iter().map(|got| got.0).collect::<Vec<_>>(), vec![false, false, false, false, false, true]);
    assert!(got.iter().all(|got| got.1));
    let quiet = look(&one, Side::Buy, 40);
    assert_eq!((quiet.usual(), quiet.within(0), quiet.within(100), quiet.within(500)), (5, quiet.gets, 1, 1));

    // The wallet says all of this before it signs, and doesn't take another word for a number.
    let told = look(&one, Side::Buy, 400);
    let lines = told.explain_limit("BOAT-1", told.least()).join("\n");
    assert!(lines.contains(&format!("less than {} of BOAT-1", told.least())) && lines.contains("could earn up to about"), "{}", lines);
    assert!(quiet.explain_limit("BOAT-1", quiet.least()).join("\n").contains("earn nothing"));
    for wrong in &[&["within", "100"][..], &["within", "few"], &["until", "5"]] {
        let mut words = vec!["buy", "no-wallet", "no-machine", "BOAT", "40"];
        words.extend(*wrong);
        let (is_done, text) = wallet_says("otter", &words);
        assert!(!is_done && text.contains("behind"), "{}", text);
    }
}

#[test]
fn a_second_count_comes_to_the_same_when_every_turn_is_settled() {
    let bank = KeyPair::new();
    let mut one = OneMachine::new(&bank, EVERY_TURN);
    let people: Vec<KeyPair> = (0..6).map(|_| KeyPair::new()).collect();
    let markets: Vec<Transaction> = vec![(SUPPLY.0, "BOAT"), (1_000_000, "SHIP"), (SUPPLY.1, "RAFT")].into_iter()
        .map(|(supply, ticker)| one.market(&bank, supply, ticker)).collect();
    let coins: Vec<Signature> = markets.iter().map(|tr| tr.sig).collect();
    let mut acc = one.write(people.iter().map(|who| Transaction::new(&bank, who.pubkey(), 1_500, one.stamps.make(0)))
        .chain(markets).collect());
    let mut dice = solana::dice::Dice::new(2_018, "every turn");
    let (mut written, mut back) = (0, 0);
    for _ in 0..150 {
        let mut wishes: Vec<Transaction> = vec![];
        for (i, who) in people.iter().enumerate().filter(|_| dice.below(3) == 0).collect::<Vec<_>>() {
            let coin = coins[(dice.below(2) as usize + i) % 3];
            let (tokens, has) = (acc.get_balance(&who.pubkey()).unwrap() as u64, acc.coins.balance(&coin, &who.pubkey()));
            let side = if has > 0 && dice.below(2) == 0 { sell(dice.between(1, has)) } else { buy(dice.between(1, 200)) };
            let (threads_in, coins_in) = acc.coins.markets().get(&coin).unwrap().pool().price();
            let fair = match side.side {
                Side::Buy => side.brings as u128 * coins_in as u128 / threads_in as u128,
                Side::Sell => side.brings as u128 * threads_in as u128 / coins_in as u128,
            } as u64;
            let least = (fair / 100 * dice.between(60, 101)).max(1);
            if side.side == Side::Sell || side.brings <= tokens {
                wishes.push(one.order(who, coin, Order { least, ..side }, 0));
            }
        }
        written += wishes.len();
        acc = one.write(wishes);
        // Nothing waits for another turn.
        assert!(acc.coins.markets().iter().all(|(_, market)| market.waiting().is_empty()));
        assert_eq!(acc.coins.markets().threads(), acc.coins.markets().iter().map(|(_, market)| market.pool().threads()).sum::<u64>());
    }
    for round in Trades::read(&one.ledger).values().flat_map(|rounds| rounds) {
        back += round.refused;
    }
    println!("{} orders, and {} of them wanted too much", written, back);
    assert!(written > 200 && back > 10 && back < written / 2);
    let books = SecondBooks::count(&one.ledger, &one.network.stakes());
    assert!(books.problems.is_empty(), "{:?}", books.problems);
    assert_eq!(books.look_into_markets(), Vec::<String>::new());
    assert_eq!((books.traded.orders, books.in_markets), (written, acc.coins.markets().threads() as i128));
    let root = |coins, programs| holding::tree(coins, programs).root();
    assert_eq!(root(&acc.coins, &acc.programs), root(&books.coins, &books.programs));
}

#[test]
fn a_running_market_goes_over_to_every_turn_and_nobody_loses_an_order() {
    let bank = KeyPair::new();
    let (network, mints) = open_with_stakes(&bank, &[1_000; 4]);
    let network = network.with_rules(SHORT_TURNS);
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let mut machines: Vec<Machine> = mints.iter().map(|mint| {
        let mut machine = network.machine(mint.keypair()).unwrap();
        machine.know_version(SHORT_TURNS);
        machine
    }).collect();
    let all = [0, 1, 2, 3];
    let hand_in = |machines: &mut Vec<Machine>, tr: &Transaction, turn: u64| {
        all.iter().for_each(|i| drop(machines[*i].receive(Message::Event(Event::Transaction(tr.clone())), turn)));
    };
    let books = |machine: &Machine| Accountant::replay(machine.history(), &network.seed, None).unwrap();
    let market = |ticker: &str, turn: u64| {
        Transaction::new_coin_with_market(&bank, 1_000_000, CoinName::new("Paper Boat", ticker).unwrap(), stamps.make(turn))
    };
    let order = |who: &KeyPair, coin: Signature, order: Order, turn: u64| {
        Transaction::new_trade(who, coin, order, turn + 500, stamps.make(turn))
    };
    let (ann, ben, cat) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    for who in &[&ann, &ben, &cat] {
        hand_in(&mut machines, &Transaction::new(&bank, who.pubkey(), 1_500, stamps.make(0)), 0);
    }

    // One market is out of its opening when the rules change. The others are still in it: in one somebody waits, and in
    // one nobody does.
    let old = market("OLD", 3);
    (0..3).for_each(|turn| live_through(&mut machines, &all, turn));
    hand_in(&mut machines, &old, 3);
    (3..110).for_each(|turn| live_through(&mut machines, &all, turn));
    machines.iter_mut().for_each(|machine| machine.know_version(EVERY_TURN));
    (110..130).for_each(|turn| live_through(&mut machines, &all, turn));
    let change = machines[0].next_version().unwrap();
    assert_eq!(change.1, EVERY_TURN);
    let change = change.0;
    let (full, empty) = (market("FULL", 130), market("EMPTY", 130));
    hand_in(&mut machines, &full, 130);
    hand_in(&mut machines, &empty, 130);
    (130..140).for_each(|turn| live_through(&mut machines, &all, turn));
    hand_in(&mut machines, &order(&ann, full.sig, buy(100), 140), 140);
    (140..change - 1).for_each(|turn| live_through(&mut machines, &all, turn));
    hand_in(&mut machines, &order(&ann, old.sig, buy(100), change - 1), change - 1);
    live_through(&mut machines, &all, change - 1);

    // This is the first turn with the new rules. Ann's two orders still wait, and each of them has the turn that it was told.
    // Nobody waited in the third market, so that one is over there already.
    let now = books(&machines[0]);
    let of = |acc: &Accountant, tr: &Transaction| {
        let market = acc.coins.markets().get(&tr.sig).unwrap();
        (market.is_quick(), market.waiting().len(), market.settles_in(change), market.pool().price().0 - market.pool().threads())
    };
    let ends = now.coins.markets().get(&full.sig).unwrap().opening_ends().unwrap();
    let round = now.coins.markets().get(&old.sig).unwrap().settles_in(change);
    assert!(round > change && round < change + ROUND && ends > change + ROUND, "{} {} {}", change, round, ends);
    assert_eq!(of(&now, &old), (false, 1, round, FIRST_THREADS_BEFORE));
    assert_eq!(of(&now, &full), (false, 1, ends, FIRST_THREADS_BEFORE));
    assert_eq!(of(&now, &empty), (true, 0, change, FIRST_THREADS_BEFORE));

    // Ben joins both, and gets the same price as ann. In the third one he has his coins in the same turn.
    let new = market("NEW", change);
    for coin in &[&old, &full, &empty] {
        hand_in(&mut machines, &order(&ben, coin.sig, buy(100), change), change);
    }
    hand_in(&mut machines, &new, change);
    live_through(&mut machines, &all, change);
    let now = books(&machines[0]);
    let has = |acc: &Accountant, coin: &Transaction, who: &KeyPair| acc.coins.balance(&coin.sig, &who.pubkey());
    assert_eq!((has(&now, &empty, &ben), has(&now, &old, &ben), has(&now, &full, &ben)),
        (99 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 99), 0, 0));
    assert_eq!(of(&now, &new), (true, 0, change, FIRST_THREADS));
    (change + 1..round + 1).for_each(|turn| live_through(&mut machines, &all, turn));
    let now = books(&machines[0]);
    let share = 99 * 1_000_000 / (FIRST_THREADS_BEFORE + 4 * 99);
    assert_eq!((has(&now, &old, &ann), has(&now, &old, &ben), of(&now, &old).0), (share, share, true));
    assert_eq!((has(&now, &full, &ann), of(&now, &full).0), (0, false));

    // From here on the first market settles every turn: ben's next order doesn't wait.
    hand_in(&mut machines, &order(&ben, old.sig, buy(100), round + 1), round + 1);
    live_through(&mut machines, &all, round + 1);
    assert!(has(&books(&machines[0]), &old, &ben) > share);
    // The last one keeps its promise until the end of its opening, and goes over then.
    (round + 2..ends + 1).for_each(|turn| live_through(&mut machines, &all, turn));
    hand_in(&mut machines, &order(&cat, full.sig, buy(100), ends + 1), ends + 1);
    live_through(&mut machines, &all, ends + 1);
    let end = books(&machines[3]);
    assert_eq!((has(&end, &full, &ann), has(&end, &full, &ben)), (share, share));
    assert!(has(&end, &full, &cat) > 0 && has(&end, &full, &cat) < share);
    assert!(end.coins.markets().iter().all(|(_, market)| market.is_quick() && market.waiting().is_empty()));

    // All machines have the same history, and whoever reads it afterwards comes to the same amounts and the same turns.
    assert!(machines.iter().all(|machine| machine.history() == machines[0].history()));
    let second = SecondBooks::count(machines[0].history(), &network.stakes());
    assert!(second.problems.is_empty(), "{:?}", second.problems);
    assert_eq!(second.look_into_markets(), Vec::<String>::new());
    assert_eq!(holding::tree(&second.coins, &second.programs).root(), holding::tree(&end.coins, &end.programs).root());
    let trades = Trades::read(machines[0].history());
    let turns = |tr: &Transaction| trades[&tr.sig].iter().map(|round| round.turn).collect::<Vec<_>>();
    assert_eq!((turns(&old), turns(&full), turns(&empty)), (vec![round, round + 1], vec![ends, ends + 1], vec![change]));
}

/// Threads in the pool that aren't there count too: this times the coins may never get smaller.
fn worth(pool: &Pool) -> u128 {
    let (threads, coins) = pool.price();
    u128::from(threads) * u128::from(coins)
}

fn buy(brings: u64) -> Order {
    Order { side: Side::Buy, brings, least: 1 }
}

fn sell(brings: u64) -> Order {
    Order { side: Side::Sell, brings, least: 1 }
}

#[test]
fn many_small_trades_never_take_out_more_than_they_put_in() {
    assert_eq!((Pool::new(SUPPLY.0 - 1), Pool::new(SUPPLY.1 + 1)), (None, None));
    let mut dice = solana::dice::Dice::new(2_018, "small trades");
    // Each size with the threads that a new pool counts, and with those that the first markets counted.
    let sizes = vec![SUPPLY.0, 21_000, 1_000_000_007, SUPPLY.1];
    for (supply, counted) in sizes.iter().flat_map(|supply| vec![(*supply, FIRST_THREADS), (*supply, FIRST_THREADS_BEFORE)]) {
        let mut pool = Pool::counting(supply, counted).unwrap();
        assert_eq!((pool.threads(), pool.coins(), pool.price()), (0, supply, (counted, supply)));

        // Somebody else bought before, and holds on to it. There is something to steal now.
        let theirs = pool.settle(&[buy(500)]).gets[0].unwrap();
        let (started_with, before) = (100_000, pool);

        // A thief trades back and forth, in pieces of every size, and with up to five wallets in one round.
        let (mut threads, mut coins) = (started_with, 0);
        for _ in 0..3_000 {
            let mut orders = vec![];
            let (mut free_threads, mut free_coins) = (threads, coins);
            for _ in 0..dice.between(1, 5) {
                let most = if dice.below(2) == 0 { 3 } else { 5_000 };
                if dice.below(2) == 0 && free_threads > 0 {
                    orders.push(buy(dice.between(1, free_threads.min(most))));
                    free_threads -= orders.last().unwrap().brings;
                } else if free_coins > 0 {
                    // Just enough coins for the smallest numbers of threads, where rounding matters most.
                    let (price, of) = pool.price();
                    let some = (u128::from(most) * u128::from(of) / u128::from(price)) as u64 + 1;
                    orders.push(sell(dice.between(1, free_coins.min(some))));
                    free_coins -= orders.last().unwrap().brings;
                }
            }
            let (was_worth, had) = (worth(&pool), (pool.threads(), pool.coins()));
            let round = pool.settle(&orders);
            for (order, gets) in orders.iter().zip(round.gets) {
                match (order.side, gets) {
                    (Side::Buy, Some(gets)) => { threads -= order.brings; coins += gets; }
                    (Side::Sell, Some(gets)) => { coins -= order.brings; threads += gets; }
                    (_, None) => {}
                }
            }
            assert!(worth(&pool) >= was_worth, "{:?} from {:?}", orders, had);
            assert_eq!((pool.threads() + threads, pool.coins() + coins + theirs), (500 + started_with, supply));
        }
        // In the end the thief sells all of it, and has less than at the start.
        while coins > 0 {
            match pool.settle(&[sell(coins)]).gets[0] {
                Some(gets) => { threads += gets; coins = 0; }
                None => break,
            }
        }
        assert!(threads < started_with, "{} of {}", threads, started_with);
        assert!(pool.threads() > before.threads());

        // Even if every coin comes back, there are threads left. And no amount of money buys the last coin.
        pool.settle(&[sell(theirs)]);
        assert!(pool.threads() > 0);
        pool.settle(&[buy(1_000_000_000_000_000)]);
        assert!(pool.coins() > 0);
    }
}

#[test]
fn everybody_in_a_round_gets_the_same_price_in_any_order() {
    assert_eq!(Pool::new(1_000_000).unwrap().price(), (5_000, 1_000_000));
    for counted in vec![FIRST_THREADS, FIRST_THREADS_BEFORE] {
        same_price_in_any_order(Pool::counting(1_000_000, counted).unwrap());
    }
}

fn same_price_in_any_order(mut pool: Pool) {
    let counted = pool.price().0;
    // Being first is worth nothing, and neither is being four people.
    let gets = pool.clone().settle(&[buy(100), buy(400), buy(100), buy(100), buy(100), buy(100)]).gets;
    assert_eq!(gets[0], gets[2]);
    assert!(gets[2..].iter().map(|gets| gets.unwrap()).sum::<u64>() <= gets[1].unwrap());
    // The first price is there although nobody put in anything: 99 of these 100 threads count.
    assert_eq!(pool.settle(&[buy(100)]).gets, vec![Some(99 * 1_000_000 / (counted + 2 * 99))]);

    // Whoever asks for more than there is gets everything back, and changes nothing for the others.
    let (cheap, dear) = (Order { least: 80_000, ..buy(100) }, Order { least: 500, ..sell(1_000) });
    let plain = [buy(100), sell(20_000), buy(300)];
    let without = pool.clone().settle(&plain);
    let mut orders = vec![plain[0], cheap, plain[1], dear, plain[2], buy(0), Order { least: 0, ..buy(5) }];
    let with = pool.clone().settle(&orders);
    assert_eq!(with.price, without.price);
    assert_eq!(with.gets, vec![without.gets[0], None, without.gets[1], None, without.gets[2], None, None]);

    // However they are shuffled, each gets the same, and nobody gets less than they said.
    let mut dice = solana::dice::Dice::new(2_018, "shuffled");
    for _ in 0..300 {
        orders.truncate(0);
        for _ in 0..dice.between(1, 12) {
            orders.push(if dice.below(2) == 0 {
                Order { least: dice.between(1, 100_000), ..buy(dice.between(1, 200)) }
            } else {
                Order { least: dice.between(1, 100), ..sell(dice.between(1, 7_000)) }
            });
        }
        let mut first = pool.clone();
        let round = first.settle(&orders);
        let mut places: Vec<usize> = (0..orders.len()).collect();
        for i in (1..places.len()).rev() {
            places.swap(i, dice.below(i as u64 + 1) as usize);
        }
        let mut second = pool.clone();
        let shuffled: Vec<Order> = places.iter().map(|place| orders[*place]).collect();
        let other = second.settle(&shuffled);
        assert_eq!((first, round.price), (second, other.price));
        for (place, gets) in places.iter().zip(other.gets) {
            assert_eq!(gets, round.gets[*place]);
            assert!(gets.map_or(true, |gets| gets >= orders[*place].least), "{:?}: {:?}", orders[*place], gets);
        }
    }
}

#[test]
fn whoever_comes_last_in_the_opening_pays_what_the_first_one_pays() {
    let bank = KeyPair::new();
    let (network, mints) = open_with_stakes(&bank, &[1_000; 4]);
    let network = network.with_rules(MARKETS);
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let mut machines: Vec<Machine> = mints.iter().map(|mint| {
        let mut machine = network.machine(mint.keypair()).unwrap();
        machine.know_version(MARKETS);
        machine
    }).collect();
    let all = [0, 1, 2, 3];
    // They have to hear in which turn it comes. One that thinks it is still the turn before would take a stamp
    // of a new period for one from the future.
    let hand_in = |machines: &mut Vec<Machine>, tr: Transaction, turn: u64| {
        all.iter().for_each(|i| drop(machines[*i].receive(Message::Event(Event::Transaction(tr.clone())), turn)));
    };
    // Four robots, one who wants too much, somebody who sees every message and always goes ahead, and ann.
    let people: Vec<KeyPair> = (0..7).map(|_| KeyPair::new()).collect();
    let (ann, picky) = (&people[6], &people[5]);
    for person in &people {
        hand_in(&mut machines, Transaction::new(&bank, person.pubkey(), 500, stamps.make(0)), 0);
    }
    (0..5).for_each(|turn| live_through(&mut machines, &all, turn));

    let name = CoinName::new("Paper Boat", "BOAT").unwrap();
    let made = Transaction::new_coin_with_market(&bank, 1_000_000, name, stamps.make(5));
    let coin = made.sig;
    hand_in(&mut machines, made, 5);
    let order = |who: &KeyPair, order: Order, last: u64, turn: u64| {
        Transaction::new_trade(who, coin, order, last, stamps.make(turn))
    };
    // The robots don't even wait until the market is there.
    for robot in &people[..5] {
        hand_in(&mut machines, order(robot, buy(100), 1_000, 5), 5);
    }
    hand_in(&mut machines, order(picky, Order { least: 500_000, ..buy(100) }, 1_000, 5), 5);
    (5..20).for_each(|turn| live_through(&mut machines, &all, turn));
    let books = |machine: &Machine| Accountant::replay(machine.history(), &network.seed, None).unwrap();
    let ends = books(&machines[0]).coins.markets().get(&coin).map(Market::opening_ends).unwrap();
    let ends = ends.unwrap();
    assert!(ends >= 5 + OPENING - 1 && ends < 10 + OPENING);

    // Ann thinks about it for nearly two minutes. Until the opening is over, nobody has any of it, also its maker.
    // Somebody whose order can't be settled in time isn't written down at all.
    (20..ends - 4).for_each(|turn| live_through(&mut machines, &all, turn));
    let late = order(ann, buy(7), ends - 1, ends - 4);
    assert!(machines[0].hand_on(Event::Transaction(late.clone()), true, ends - 4).is_empty());
    hand_in(&mut machines, late.clone(), ends - 4);
    hand_in(&mut machines, order(ann, buy(100), ends, ends - 4), ends - 4);
    (ends - 4..ends).for_each(|turn| live_through(&mut machines, &all, turn));
    let before = books(&machines[0]);
    assert_eq!(before.coins.iter().count(), 0);
    assert_eq!((before.coins.markets().threads(), before.get_balance(&ann.pubkey())), (700, Some(400)));

    let mut votes = vec![];
    for turn in ends..ends + ROUND + 5 {
        votes.extend(live_and_listen(&mut machines, &all, turn));
    }
    let after = books(&machines[0]);
    let has = |acc: &Accountant, who: &KeyPair| {
        (acc.get_balance(&who.pubkey()).unwrap(), acc.coins.balance(&coin, &who.pubkey()))
    };
    let share = 99 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 6 * 99);
    let same: Vec<_> = people[..5].iter().chain(Some(ann)).map(|who| has(&after, who)).collect();
    assert_eq!(same, vec![(400, share); 6]);
    assert_eq!((has(&after, picky), has(&after, &bank).1), ((500, 0), 0));
    let written = |tr: &Transaction| {
        machines[0].history().iter().any(|entry| entry.events.contains(&Event::Transaction(tr.clone())))
    };
    assert!(!written(&late));

    // What the machines signed covers the market, and whoever reads the ledger comes to the same tree.
    let vote = votes.iter().filter_map(|(_, message)| match *message {
        Message::Vote(ref vote) => Some(vote),
        _ => None,
    }).last().unwrap();
    let then = &machines[0].history()[..vote.slot as usize + 2];
    let second = SecondBooks::count(then, &network.stakes());
    assert_eq!(vote.holdings, Some(holding::tree(&second.coins, &second.programs).root()));
    assert!(second.problems.is_empty(), "{:?}", second.problems);
    let told = explain(machines[0].history(), &network.seed).join("\n");
    assert!(told.contains("Paper Boat, BOAT-1") && told.contains("and all 1000000 of it are in its market"), "{}", told);

    // Then everybody wants to get out at the same time. All coins go back, and all get the same for them. That pushes the
    // price down for all of them, so it is much less than they paid. The rest is still in there.
    let now = ends + ROUND + 5;
    for who in people[..5].iter().chain(Some(ann)) {
        hand_in(&mut machines, order(who, sell(share), now + 100, now), now);
    }
    (now..now + 2 * ROUND + 5).for_each(|turn| live_through(&mut machines, &all, turn));
    let end = books(&machines[3]);
    let same: Vec<_> = people[..5].iter().chain(Some(ann)).map(|who| has(&end, who)).collect();
    let back = same[0].0 - 400;
    assert_eq!(same, vec![(400 + back, 0); 6]);
    let (threads_in, coins_in) = (FIRST_THREADS_BEFORE + 600 - 3, 1_000_000 - 6 * share);
    let worth = share * threads_in / (coins_in + 2 * 6 * share);
    assert_eq!(back as u64, worth * 99 / 100);
    assert!(back == 55, "{}", back);
    let pool = *end.coins.markets().get(&coin).unwrap().pool();
    // Since makers get a part, that is missing from the rest. The bank started with 10000, and gave away 7 times 500.
    let makers = end.coins.markets().get(&coin).unwrap().maker_got();
    assert_eq!(end.get_balance(&bank.pubkey()), Some(10_000 - 7 * 500 + makers as i64));
    assert!(makers == 4, "{}", makers);
    assert_eq!((pool.coins(), pool.threads()), (1_000_000, 6 * (100 - back as u64) - makers));
    let second = SecondBooks::count(machines[3].history(), &network.stakes());
    assert!(second.problems.is_empty(), "{:?}", second.problems);
}

#[test]
fn markets_pay_the_same_when_somebody_counts_a_second_time() {
    let bank = KeyPair::new();
    let network = open_with_stakes(&bank, &[1_000]).0;
    let seed = network.seed;
    let stamps = Stamps::with_period(&seed, &network.stakes(), 10);
    let coin = |ticker: &str| CoinName::new("Paper Boat", ticker).unwrap();
    let small = Transaction::new_coin_with_market(&bank, SUPPLY.0, coin("BOAT"), stamps.make(0));
    let large = Transaction::new_coin_with_market(&bank, SUPPLY.1, coin("SHIP"), stamps.make(0));
    let coins = [small.sig, large.sig];

    // The rules of today don't have this yet. And a market that is too small or too big can't be made.
    let mut acc = Accountant::new_from_entries(network.clone().with_rules(MARKETS - 1).opening, None);
    assert_eq!(acc.process_transaction(small.clone()), Err(AccountingError::TooEarly));
    let mut ledger = network.clone().with_rules(MARKETS).opening;
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    for supply in &[SUPPLY.0 - 1, SUPPLY.1 + 1] {
        let bad = Transaction::new_coin_with_market(&bank, *supply, coin("BOAT"), stamps.make(0));
        assert_eq!(acc.process_transaction(bad), Err(AccountingError::InvalidTransfer));
    }
    let nowhere = Transaction::new_trade(&bank, small.sig, buy(5), 500, stamps.make(0));
    assert_eq!(acc.process_transaction(nowhere), Err(AccountingError::Market(TradeError::NoSuchMarket)));
    let people: Vec<KeyPair> = (0..6).map(|_| KeyPair::new()).collect();
    acc.process_transaction(small.clone()).unwrap();
    for person in &people {
        acc.process_transaction(Transaction::new(&bank, person.pubkey(), 1_500, stamps.make(0))).unwrap();
    }
    record(acc, &mut ledger);

    // People order whatever comes to their mind, some of it too picky or too late. The second market opens later.
    let mut dice = solana::dice::Dice::new(2_018, "markets");
    let (mut settled, mut refused, mut late) = (0, 0, 0);
    for turn in 1..OPENING + 60 {
        let mut acc = Accountant::new_from_entries(ledger.clone(), None);
        if turn == 15 {
            acc.process_transaction(large.clone()).unwrap();
        }
        for _ in 0..dice.below(5) {
            let who = &people[dice.below(6) as usize];
            let coin = coins[dice.below(2) as usize];
            let (tokens, has) = (acc.get_balance(&who.pubkey()).unwrap() as u64, acc.coins.balance(&coin, &who.pubkey()));
            let (threads_in, coins_in) = match acc.coins.markets().get(&coin) {
                Some(market) => market.pool().price(),
                None => continue,
            };
            let mut order = if has > 0 && dice.below(2) == 0 {
                sell(dice.between(1, has))
            } else {
                buy(dice.between(1, 60).min(tokens.max(1)))
            };
            // About what they would get if nobody else came. Some want a little more, and some a little less.
            let fair = match order.side {
                Side::Buy => order.brings as u128 * coins_in as u128 / threads_in as u128,
                Side::Sell => order.brings as u128 * threads_in as u128 / coins_in as u128,
            };
            if dice.below(3) > 0 {
                order.least = (fair as u64 / 100 * dice.between(50, 110)).max(1);
            }
            let last = turn + dice.below(OPENING);
            let is_there = tokens >= order.brings || order.side == Side::Sell;
            match acc.process_transaction(Transaction::new_trade(who, coin, order, last, stamps.make(turn))) {
                Ok(()) => settled += 1,
                Err(AccountingError::Market(TradeError::TooLate)) => late += 1,
                Err(AccountingError::InsufficientFunds) if !is_there => refused += 1,
                // The same order again in the same turn has the same signature.
                Err(AccountingError::InvalidTransferSignature) => {}
                Err(error) => panic!("{:?} for {:?}", error, order),
            }
        }
        record(acc, &mut ledger);
    }
    println!("{} orders, {} too late, {} without money", settled, late, refused);
    assert!(settled > 100 && late > 10);

    let acc = Accountant::replay(&ledger, &seed, None).unwrap();
    let books = SecondBooks::count(&ledger, &network.stakes());
    assert!(books.problems.is_empty(), "{:?}", books.problems);
    let markets = acc.coins.markets();
    assert_eq!((books.in_markets, books.found()), (markets.threads() as i128, 10_000 + 1_000));
    assert!(books.in_markets > 0);
    let root = |coins, programs| holding::tree(coins, programs).root();
    assert_eq!(root(&acc.coins, &acc.programs), root(&books.coins, &books.programs));
    for (tr, supply) in &[(&small, SUPPLY.0), (&large, SUPPLY.1)] {
        let market = markets.get(&tr.sig).unwrap();
        let out: u64 = acc.coins.iter().filter(|(coin, _, _)| *coin == tr.sig).map(|(_, _, amount)| amount).sum();
        let wait: u64 = market.waiting().iter().filter(|(_, order)| order.side == Side::Sell)
            .map(|(_, order)| order.brings).sum();
        assert_eq!(out + wait + market.pool().coins(), *supply);
        assert!(out > 0);
    }

    // Break the ledger on purpose. Coins that nobody has are sold, and an order is there that comes too late.
    let turn = ledger.len() as u64 - 2;
    let wrong = |tr: Transaction| {
        let mut broken = ledger.clone();
        broken.push(create_entry(&ledger[ledger.len() - 1].id, 0, vec![Event::Transaction(tr)]));
        assert!(Accountant::replay(&broken, &seed, None).is_err());
        let books = SecondBooks::count(&broken, &network.stakes());
        books.problems.iter().any(|(_, problem)| problem.contains("a market that can't take it"))
    };
    assert!(wrong(Transaction::new_trade(&bank, small.sig, sell(5), turn + 500, stamps.make(turn))));
    assert!(wrong(Transaction::new_trade(&bank, small.sig, buy(5), turn - 1, stamps.make(turn))));
    // And a market is there before the rules have any.
    let mut early = ledger.clone();
    early[1] = network.clone().with_rules(MARKETS - 1).opening[1].clone();
    let books = SecondBooks::count(&early, &network.stakes());
    assert!(books.problems.iter().any(|(_, problem)| problem.contains("before the rules have markets")));

    // Twenty thousand people who all want too much, each a little more than the last, don't keep a machine busy.
    let crowd: Vec<Order> = (0..20_000).map(|i| Order { least: 1_000_000 + i, ..buy(100) }).collect();
    let start = Instant::now();
    let round = Pool::new(1_000_000).unwrap().settle(&crowd);
    assert!(round.gets.iter().all(Option::is_none) && start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

#[test]
fn a_maker_earns_from_trades_and_shows_a_picture_that_never_changes() {
    // A boat on the sea, typed by hand.
    let row = |i: usize| match i {
        4..=15 => format!("{}1{}{}", "c".repeat(15), "4".repeat(i - 3), "c".repeat(19 - i)),
        18..=22 => format!("{}{}{}", "c".repeat(i - 13), "f".repeat(58 - 2 * i), "c".repeat(i - 13)),
        23..=31 => "a".repeat(32),
        _ => "c".repeat(32),
    };
    let typed: String = (0..DOTS).map(|i| row(i) + "\n").collect();
    let boat = Picture::read(&typed).unwrap();
    assert_eq!(boat.write(), typed);
    for bad in &[typed.replace("4", "g"), typed.replace("4", ""), typed.clone() + &row(0), String::new()] {
        assert!(Picture::read(bad).is_err());
    }
    // As a file it says how big it is, and the first dot in it is the lower left one, which is the sea.
    let file = boat.to_bmp();
    assert_eq!((&file[..2], file[2..6].to_vec(), file.len()), (&b"BM"[..], (118u32 + 512).to_le_bytes().to_vec(), 630));
    assert_eq!((file[10], file[18], file[22], file[28], file[118]), (118, 32, 32, 4, 0xaa));
    assert_eq!(file[54 + 4 * 10..54 + 4 * 10 + 3], [COLORS[10][2], COLORS[10][1], COLORS[10][0]]);

    // The text can't be a link, break a page or hide something.
    let words = "It's only paper, but it floats! (100% of the time)";
    let look = CoinLook::new(words, Some(boat.clone())).unwrap();
    let long = "a".repeat(201);
    for bad in &["see http://x", "write to a@b", "<b>", "a  b", " a", "a\nb", "b\u{200b}oat", &long] {
        assert!(CoinLook::new(bad, None).is_err(), "{:?}", bad);
    }

    let bank = KeyPair::new();
    let network = open_with_stakes(&bank, &[1_000]).0.with_rules(MARKETS);
    let seed = network.seed;
    let stamps = Stamps::with_period(&seed, &network.stakes(), 10);
    let (mia, ann, rex) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let name = || CoinName::new("Paper Boat", "BOAT").unwrap();
    let made = Transaction::new_coin_with_look(&mia, 1_000_000, name(), look.clone(), stamps.make(0));
    let coin = made.sig;
    let mut ledger = network.opening.clone();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    for person in &[&mia, &ann, &rex] {
        acc.process_transaction(Transaction::new(&bank, person.pubkey(), 3_000, stamps.make(0))).unwrap();
    }
    // Another picture under the same signature is refused. So is one of another size, also if it was signed like that.
    let bytes = serialize(&made.plan).unwrap();
    let place = bytes.windows(4).position(|part| part == [0xcc; 4]).unwrap();
    let mut painted = bytes.clone();
    painted[place] = 0;
    let mut other = made.clone();
    other.plan = deserialize(&painted).unwrap();
    assert_eq!(acc.process_transaction(other), Err(AccountingError::InvalidTransfer));
    let mut short_one = bytes[..place - 8].to_vec();
    short_one.extend(serialize(&vec![0xccu8; 511]).unwrap());
    let mut other = made.clone();
    other.plan = deserialize(&short_one).unwrap();
    other.sign(&mia);
    assert_eq!(acc.process_transaction(other), Err(AccountingError::InvalidTransfer));
    acc.process_transaction(made.clone()).unwrap();
    record(acc, &mut ledger);

    // Mia has to buy her own coin like everybody else, for the same price. Everyone can see how much she took.
    let mut turn = 1;
    let mut trade = |ledger: &mut Vec<Entry>, orders: &[(&KeyPair, Order)]| {
        let mut acc = Accountant::new_from_entries(ledger.clone(), None);
        for (who, order) in orders {
            let tr = Transaction::new_trade(who, coin, *order, 5_000, stamps.make(turn));
            acc.process_transaction(tr).unwrap();
        }
        record(acc, ledger);
        turn += 1;
        // Wait until it is settled.
        while turn < OPENING || (turn - OPENING) % ROUND != 0 {
            let id = ledger[ledger.len() - 1].id;
            ledger.push(create_entry(&id, 0, vec![]));
            turn += 1;
        }
        Accountant::new_from_entries(ledger.clone(), None)
    };
    let part = |acc: &Accountant, part| acc.coins.markets().get(&coin).unwrap().part(part);
    let has = |acc: &Accountant, who: &KeyPair| {
        (acc.get_balance(&who.pubkey()).unwrap(), acc.coins.balance(&coin, &who.pubkey()))
    };
    let acc = trade(&mut ledger, &[(&ann, buy(1_000)), (&mia, buy(1_000)), (&rex, buy(1_000))]);
    let share = 990 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 3 * 990);
    assert_eq!((has(&acc, &ann), has(&acc, &rex)), ((2_000, share), (2_000, share)));
    assert_eq!(has(&acc, &mia), (2_000 + 15, share));
    assert_eq!((part(&acc, MarketPart::MakerBought), part(&acc, MarketPart::Traded)), (share, 3_000));
    // The maker's part comes out of what the trades leave in the pool. Nobody pays more for it.
    assert_eq!(part(&acc, MarketPart::Threads), 3_000 - 15);

    // She earns when others trade, and what she buys later doesn't count as the opening. Trades that are too small for a
    // whole thread add up.
    let had = has(&acc, &mia).0;
    let mut acc = acc;
    for _ in 0..20 {
        acc = trade(&mut ledger, &[(&ann, buy(20))]);
    }
    assert_eq!((has(&acc, &mia).0 - had, part(&acc, MarketPart::Traded)), (2, 3_400));
    let gross = |acc: &Accountant, coins: u64| {
        let (threads_in, coins_in) = acc.coins.markets().get(&coin).unwrap().pool().price();
        coins as u128 * threads_in as u128 / (coins_in + 2 * coins) as u128
    };
    let (worth, before) = (gross(&acc, 100_000) as i64, has(&acc, &rex).0);
    acc = trade(&mut ledger, &[(&rex, sell(100_000))]);
    assert_eq!((has(&acc, &rex).0 - before, has(&acc, &mia).0 - had), (worth * 99 / 100, (3_400 + worth) / 200 - 15));
    assert_eq!(part(&acc, MarketPart::MakerBought), share);

    // To look busy, she buys and sells with herself. Each time she has less than before.
    let mine = has(&acc, &mia);
    let mut left = mine.0;
    for _ in 0..5 {
        acc = trade(&mut ledger, &[(&mia, buy(300))]);
        let more = has(&acc, &mia).1 - mine.1;
        acc = trade(&mut ledger, &[(&mia, sell(more))]);
        assert!(has(&acc, &mia).0 < left && has(&acc, &mia).1 == mine.1);
        left = has(&acc, &mia).0;
    }
    // Everyone gets out, and there is still something in there.
    let all: Vec<(&KeyPair, Order)> = [&mia, &ann, &rex].iter().map(|who| (*who, sell(has(&acc, who).1))).collect();
    acc = trade(&mut ledger, &all);
    assert_eq!(part(&acc, MarketPart::Coins), 1_000_000);
    assert!(part(&acc, MarketPart::Threads) > 0);

    // Whoever reads the ledger sees the same picture, reads the same words, and counts the same money.
    let read = Accountant::replay(&ledger, &seed, None).unwrap();
    let there = read.coins.about(&coin).unwrap();
    assert_eq!(there.look, Some(look));
    let card = CoinCard::new(there, &read.coins, &ledger, &[0; 16]).unwrap();
    assert!(card.explain().contains(&format!("  its maker says: {}", words)));
    let told = explain(&ledger, &seed).join("\n");
    assert!(told.contains(&format!("in its market. it has a picture. its maker says: {}", words)), "{}", told);
    let books = SecondBooks::count(&ledger, &network.stakes());
    assert!(books.problems.is_empty(), "{:?}", books.problems);
    assert_eq!((books.in_markets, books.found()), (read.coins.markets().threads() as i128, 11_000));
}

/// With this much a cheat earns the most from ben. With as much as he brings, it would already lose.
const CUT: u64 = 800;

/// What came out when a machine tried to earn something by cutting in line.
#[derive(Debug)]
struct Cutting {
    /// The coins that everybody got for 1000 threads in the opening: whoever cut in line, a robot with one wallet, one
    /// with twenty, and ann, who came last.
    opening: [u64; 4],
    /// A robot with one wallet sells all of its coins right after the opening, before anybody else. It gets this.
    first_out: u64,
    /// What the pool has after that.
    pool: Pool,
    /// The coins that ben got for 2000 threads later, and what the cheat had at the end more than before.
    ben: u64,
    cheat: i64,
}

/// Four machines, and one of them cheats for mallory. Ben wants to buy in the last turn of a round, which is hers. If he
/// is careful, he waits for the `best_turn`.
fn cut_in(is_careful: bool) -> Cutting {
    let bank = KeyPair::new();
    let mints: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank, 1_000_000, &stakes, 0, 10, 0).with_rules(MARKETS);
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let mut machines: Vec<Machine> = mints.iter().map(|mint| {
        let mut machine = network.machine(mint.keypair()).unwrap();
        machine.know_version(MARKETS);
        machine
    }).collect();
    let all = [0, 1, 2, 3];
    let hand_in = |machines: &mut Vec<Machine>, tr: &Transaction, turn: u64| {
        all.iter().for_each(|i| drop(machines[*i].receive(Message::Event(Event::Transaction(tr.clone())), turn)));
    };
    let leader = |machines: &[Machine], turn| mints.iter().position(|mint| mint.pubkey() == machines[0].leader(turn)).unwrap();
    let books = |machines: &[Machine]| Accountant::replay(machines[0].history(), &network.seed, None).unwrap();

    let name = CoinName::new("Paper Boat", "BOAT").unwrap();
    let made = Transaction::new_coin_with_market(&bank, 1_000_000, name, stamps.make(0));
    let coin = made.sig;
    hand_in(&mut machines, &made, 0);
    let (mallory, robot, ann, ben) = (KeyPair::new(), KeyPair::new(), KeyPair::new(), KeyPair::new());
    let many: Vec<KeyPair> = (0..20).map(|_| KeyPair::new()).collect();
    for (who, tokens) in many.iter().map(|who| (who, 50))
        .chain(vec![(&mallory, 5_000), (&robot, 1_000), (&ann, 1_000), (&ben, 2_000)])
    {
        hand_in(&mut machines, &Transaction::new(&bank, who.pubkey(), tokens, stamps.make(0)), 0);
    }
    (0..5).for_each(|turn| live_through(&mut machines, &all, turn));
    let ends = books(&machines).coins.markets().get(&coin).unwrap().opening_ends().unwrap();
    // Ben comes in the last turn of the second round after the opening. Whoever has that turn is the cheat.
    let close = ends + 2 * ROUND;
    let cheat = leader(&machines, close);
    let trade = |who: &KeyPair, order: Order, turn: u64| {
        Transaction::new_trade(who, coin, order, turn + 500, stamps.make(turn))
    };

    // The robots are ready in a turn that belongs to the cheat, so mallory is written down before all of them.
    let rush = (5..).find(|turn| leader(&machines, *turn) == cheat).unwrap();
    (5..rush).for_each(|turn| live_through(&mut machines, &all, turn));
    hand_in(&mut machines, &trade(&robot, buy(1_000), rush), rush);
    many.iter().for_each(|who| hand_in(&mut machines, &trade(who, buy(50), rush), rush));
    let first = Event::Transaction(trade(&mallory, buy(1_000), rush));
    cut_in_line(&mut machines[cheat], &[first.clone()], &[]);
    live_through(&mut machines, &all, rush);
    let events = &machines[3 - cheat].history().last().unwrap().events;
    assert!(events[0] == first && events.len() >= 22, "{}", events.len());
    // Ann comes in the last turn that is still good.
    let late = ends - SPARE;
    (rush + 1..late).for_each(|turn| live_through(&mut machines, &all, turn));
    let there = books(&machines);
    let market = there.coins.markets().get(&coin).unwrap();
    assert_eq!((market.best_turn(late), market.best_turn(late + 1)), (late, ends + 1));
    hand_in(&mut machines, &trade(&ann, buy(1_000), late), late);
    (late..ends + 1).for_each(|turn| live_through(&mut machines, &all, turn));
    let opened = books(&machines);
    let has = |acc: &Accountant, who: &KeyPair| acc.coins.balance(&coin, &who.pubkey());
    let opening = [has(&opened, &mallory), has(&opened, &robot), many.iter().map(|who| has(&opened, who)).sum(),
        has(&opened, &ann)];
    hand_in(&mut machines, &trade(&robot, sell(opening[1]), ends + 1), ends + 1);
    (ends + 1..close).for_each(|turn| live_through(&mut machines, &all, turn));
    let before = books(&machines);
    let first_out = before.get_balance(&robot.pubkey()).unwrap() as u64;
    let pool = *before.coins.markets().get(&coin).unwrap().pool();
    let threads = |acc: &Accountant| acc.get_balance(&mallory.pubkey()).unwrap();

    // The cheat looks at what everybody sends. When there is something from ben, it buys, and keeps him out of all its
    // turns. In the next round it sells what it got.
    let start = if is_careful { before.coins.markets().get(&coin).unwrap().best_turn(close) } else { close };
    assert_eq!(start, if is_careful { close + 1 } else { close });
    (close..start).for_each(|turn| live_through(&mut machines, &all, turn));
    let order = trade(&ben, buy(2_000), start);
    hand_in(&mut machines, &order, start);
    let mine = trade(&mallory, buy(CUT), start);
    if is_careful {
        hand_in(&mut machines, &mine, start);
    }
    let bought = if is_careful { close + ROUND } else { close };
    let order = Event::Transaction(order);
    for turn in start..bought + 1 {
        if leader(&machines, turn) == cheat {
            let is_new = !machines[cheat].history().iter().any(|entry| entry.events.contains(&Event::Transaction(mine.clone())));
            let first: Vec<Event> = Some(Event::Transaction(mine.clone())).into_iter().filter(|_| is_new).collect();
            cut_in_line(&mut machines[cheat], &first, &[order.clone()]);
        }
        live_through(&mut machines, &all, turn);
    }
    let more = has(&books(&machines), &mallory) - opening[0];
    assert!(more > 0, "mallory didn't get in");
    hand_in(&mut machines, &trade(&mallory, sell(more), bought + 1), bought + 1);
    (bought + 1..bought + ROUND + 1).for_each(|turn| live_through(&mut machines, &all, turn));
    let after = books(&machines);
    assert_eq!(has(&after, &mallory), opening[0]);
    let second = SecondBooks::count(machines[0].history(), &stakes);
    assert!(second.problems.is_empty(), "{:?}", second.problems);
    Cutting { opening, first_out, pool, ben: has(&after, &ben), cheat: threads(&after) - threads(&before) }
}

#[test]
fn a_machine_that_cuts_in_line_gains_nothing_from_whoever_is_careful() {
    let careless = cut_in(false);
    let careful = cut_in(true);
    println!("{:?}\n{:?}", careless, careful);

    // In the opening, being first is worth nothing. Neither are twenty wallets, they only lose more by rounding.
    let [first, robot, many, ann] = careful.opening;
    assert_eq!((first, robot), (ann, ann));
    assert!(many <= ann && many > ann * 98 / 100, "{} and {}", many, ann);
    // The same crowd where each has their own price: whoever is first gets several times what ann gets.
    let mut crowd = vec![buy(1_000); 2];
    crowd.extend(vec![buy(50); 20]);
    crowd.push(buy(1_000));
    let mut pool = Elsewhere::like(&Pool::counting(1_000_000, FIRST_THREADS_BEFORE).unwrap());
    let elsewhere: Vec<u64> = crowd.iter().map(|order| pool.trade(order)).collect();
    let (first, last) = (elsewhere[0], elsewhere[22]);
    println!("one after another, the first gets {} and ann {}. here both get {}", first, last, ann);
    assert!(first > 9 * last && ann > 2 * last);
    // Being the first to sell again is worth nothing either, although the others only pushed the price up. With one
    // price after another, the first one takes the money of those who came later.
    let elsewhere = pool.trade(&sell(first));
    println!("selling at once: elsewhere 1000 threads become {}, here {}", elsewhere, careful.first_out);
    assert!(elsewhere > 2_000 && careful.first_out < 1_000 && careful.first_out > 500);

    // Later, elsewhere: buy before ben, and sell after him.
    let (threads, coins) = careful.pool.price();
    let mut pool = Elsewhere { threads: threads.into(), coins: coins.into() };
    let alone = Elsewhere { threads: pool.threads, coins: pool.coins }.trade(&buy(2_000));
    let gets = pool.trade(&buy(CUT));
    let ben = pool.trade(&buy(2_000));
    let back = pool.trade(&sell(gets));
    let here = careful.pool.clone().settle(&[buy(2_000)]).gets[0].unwrap();
    println!("ben gets {} elsewhere, or {} without a cheat. here it is {} or {}, and {} without one", ben, alone,
        careless.ben, careful.ben, here);
    println!("cutting in before ben: elsewhere {}, here {} if he comes in the last turn, {} if he waits",
        back as i64 - CUT as i64, careless.cheat, careful.cheat);
    assert!(back as i64 - CUT as i64 > 500 && ben < alone * 4 / 5);
    // Here it works a little if ben shows his order in the last turn of a round, because the machine that has this turn
    // can leave him out of it. If he waits for one turn, the others write him down, and it costs the cheat something.
    assert_eq!(careless.pool, careful.pool);
    assert!(careless.cheat > 150 && careless.cheat < 400, "{}", careless.cheat);
    assert!(careful.cheat < -100, "{}", careful.cheat);
    // What it earns from the careless one comes out of the pool. Ben gets no less than without a cheat.
    assert!(careless.ben >= here, "{} and {}", careless.ben, here);

    // In any pool and any crowd: whoever joins in and sells right after has less than before.
    let mut dice = solana::dice::Dice::new(2_018, "joining a crowd");
    for _ in 0..3_000 {
        let mut pool = Pool::new(dice.between(SUPPLY.0, 10_000_000)).unwrap();
        pool.settle(&[buy(dice.between(2, 100_000))]);
        let mine = dice.between(2, 50_000);
        let mut orders = vec![buy(mine)];
        for _ in 0..dice.below(6) {
            let outside = 1 + pool.coins() / 10;
            orders.push(if dice.below(3) > 0 { buy(dice.between(1, 100_000)) } else { sell(dice.between(1, outside)) });
        }
        if let Some(coins) = pool.settle(&orders).gets[0] {
            let back = pool.settle(&[sell(coins)]).gets[0].unwrap_or(0);
            assert!(back < mine, "{} became {} in {:?}", mine, back, orders);
        }
    }

    // How often does one of four equal machines have the last turn of a round, and how often all of the last ones?
    let stakes: HashMap<PublicKey, i64> = (0..4).map(|_| (KeyPair::new().pubkey(), 1)).collect();
    let (schedule, cheat) = (LeaderSchedule::new(&stakes, hash(b"cutting")).unwrap(), *stakes.keys().next().unwrap());
    let has = |turn: u64| schedule.leader(turn) == cheat;
    let ends = || (1..10_001).map(|round| round * ROUND);
    let one = ends().filter(|end| has(*end)).count();
    let whole = ends().filter(|end| (end + 1 - SPARE..end + 1).all(has)).count();
    println!("of 10000 rounds it can cheat a careless buyer in {}, and a careful one in {} at most", one, whole);
    assert!(one > 2_200 && one < 2_800 && whole < 100);
}

#[test]
fn a_running_network_goes_over_to_markets_in_the_same_turn() {
    // This network is older than the markets, and its coins only have names. Its machines know nothing that came later.
    assert!(VERSION >= MARKETS);
    let folder = std::env::temp_dir().join(format!("loomi-market-rules-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let ann = KeyPair::new();
    let (network, mints) = open_with_stakes(&ann, &[1_000; 4]);
    let network = network.with_rules(MARKETS - 1);
    let ledger = |i: usize| folder.join(format!("ledger-{}", i));
    let switch_on = |i: usize, version| {
        let mut machine = network.machine(mints[i].keypair()).unwrap();
        machine.know_version(version);
        machine.keep_ledger(&ledger(i)).unwrap();
        machine.keep_promises(&folder.join(format!("promises-{}", i))).unwrap();
        machine
    };
    // Nobody gave the fourth machine the new program. The others have the one that everybody gets.
    let old = MARKETS - 1;
    let mut machines: Vec<Machine> = (0..4).map(|i| switch_on(i, if i < 3 { MARKETS } else { old })).collect();
    let all = [0, 1, 2, 3];
    let first = (1 + NOTICE) * 10;
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let hand_in = |machines: &mut Vec<Machine>, tr: &Transaction, turn: u64| {
        let event = Event::Transaction(tr.clone());
        machines.iter_mut().for_each(|machine| drop(machine.receive(Message::Event(event.clone()), turn)));
    };
    let has = |machine: &Machine, tr: &Transaction| {
        let event = Event::Transaction(tr.clone());
        machine.history().iter().any(|entry| entry.events.contains(&event))
    };
    let name = |ticker| CoinName::new("Paper Boat", ticker).unwrap();
    let (bob, cat) = (KeyPair::new(), KeyPair::new());

    // Before the change a coin works like it always did, and nobody writes a market down.
    let plain = Transaction::new_named_coin(&ann, 100, name("BOAT"), stamps.make(0));
    let early = Transaction::new_coin_with_market(&ann, 1_000_000, name("SHIP"), stamps.make(0));
    let gifts: Vec<Transaction> =
        [&bob, &cat].iter().map(|who| Transaction::new(&ann, who.pubkey(), 1_000, stamps.make(0))).collect();
    gifts.iter().chain(vec![&plain, &early]).for_each(|tr| hand_in(&mut machines, tr, 0));
    (0..first - 1).for_each(|turn| live_through(&mut machines, &all, turn));
    let last_one = Transaction::new_coin_with_market(&ann, 1_000_000, name("SHIP"), stamps.make(first - 1));
    hand_in(&mut machines, &last_one, first - 1);
    live_through(&mut machines, &all, first - 1);
    assert_eq!(machines.iter().map(Machine::next_version).collect::<Vec<_>>(), vec![None; 4]);
    assert_eq!(machines[0].version_at(first - 1), old);
    assert!(has(&machines[0], &plain) && !has(&machines[0], &early) && !has(&machines[0], &last_one));

    // In the first turn with the new rules a coin opens with its market. The fourth machine stops right before that.
    let ship = Transaction::new_coin_with_market(&ann, 1_000_000, name("SHIP"), stamps.make(first));
    let coin = ship.sig;
    hand_in(&mut machines, &ship, first);
    live_through(&mut machines, &all, first);
    assert_eq!(machines[0].version_at(first), MARKETS);
    let bobs = Transaction::new_trade(&bob, coin, buy(500), 1_000, stamps.make(first + 1));
    hand_in(&mut machines, &bobs, first + 1);
    (first + 1..first + 20).for_each(|turn| live_through(&mut machines, &all, turn));
    assert!(machines[..3].iter().all(|machine| has(machine, &ship) && has(machine, &bobs)));
    assert_eq!((machines[3].too_old(), machines[3].history().len() as u64), (Some((first, MARKETS)), first + 2));

    // It gets the new program and goes on from its own folder. Then the second one is off for a while in the middle of
    // the opening. Bob's order waits in both of them like in the others.
    machines.truncate(3);
    machines.push(switch_on(3, MARKETS));
    (first + 20..first + 50).for_each(|turn| live_through(&mut machines, &all, turn));
    let cats = Transaction::new_trade(&cat, coin, buy(500), 1_000, stamps.make(first + 50));
    hand_in(&mut machines, &cats, first + 50);
    (first + 50..first + 60).for_each(|turn| live_through(&mut machines, &all, turn));
    drop(machines.remove(1));
    machines.insert(1, switch_on(1, MARKETS));
    let books = |machine: &Machine| Accountant::replay(machine.history(), &network.seed, None).unwrap();
    for machine in &machines {
        let books = books(machine);
        let market = books.coins.markets().get(&coin).unwrap();
        assert_eq!((market.waiting().len(), books.coins.balance(&coin, &bob.pubkey())), (2, 0));
    }
    let ends = books(&machines[0]).coins.markets().get(&coin).unwrap().opening_ends().unwrap();
    (first + 60..ends + 15).for_each(|turn| live_through(&mut machines, &all, turn));

    // All of them paid out the same, and the old coin is still where it was. It has no market.
    let share = 495 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 2 * 495);
    for machine in &machines {
        assert!(machine.history() == machines[0].history() && machine.too_old().is_none());
        let books = books(machine);
        let coins = |who: &KeyPair| books.coins.balance(&coin, &who.pubkey());
        assert_eq!((coins(&bob), coins(&cat), coins(&ann)), (share, share, 0));
        assert_eq!(books.coins.balance(&plain.sig, &ann.pubkey()), 100);
        assert!(books.coins.markets().get(&plain.sig).is_none());
    }

    // The checker reads what they left on the disk. It comes to what the voters signed, and to the same turn for the
    // change.
    drop(machines);
    let paths: Vec<_> = (0..4).map(ledger).collect();
    let ledgers: Vec<(&str, &std::path::Path)> = vec!["one", "two", "three", "four"].into_iter()
        .zip(paths.iter().map(|path| path.as_path())).collect();
    let verdict = judge(&evidence(&network, &ledgers));
    assert!(verdict.is_good(), "{}", verdict.explain().join("\n"));
    assert_eq!(verdict.rules, vec![(0, old), (first, MARKETS)]);
    assert_eq!(verdict.money.in_markets, 1_000 - 5);
    fs::remove_dir_all(&folder).unwrap();

    // A network that slept through a change goes through both, one after the other. And a wallet that only knows the
    // rules before stops paying.
    let (network, mints) = open_with_stakes(&ann, &[1_000; 3]);
    let network = network.with_rules(MARKETS - 2);
    let mut machines: Vec<Machine> = mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    machines.iter_mut().for_each(|machine| machine.know_version(MARKETS));
    (0..2 * first + 30).for_each(|turn| live_through(&mut machines, &[0, 1, 2], turn));
    let books = SecondBooks::count(machines[0].history(), &network.stakes());
    assert_eq!(books.rules().iter().map(|(_, version)| *version).collect::<Vec<_>>(), vec![2, 3, 4]);
    assert_eq!(machines[0].version_at(2 * first + 30), MARKETS);
    let newest = network.with_rules(MARKETS);
    let mut wallet = Wallet::new(KeyPair::new(), newest.seed, newest.stakes(), &[]).unwrap();
    wallet.learn(&newest);
    assert_eq!(wallet.too_old(), None);
    wallet.know_version(old);
    assert_eq!(wallet.too_old(), Some((0, MARKETS)));
}

#[test]
fn a_preview_says_what_an_order_will_get() {
    let bank = KeyPair::new();
    let network = open_with_stakes(&bank, &[1_000]).0.with_rules(MARKETS);
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let made = Transaction::new_coin_with_market(&bank, 1_000_000, CoinName::new("Paper Boat", "BOAT").unwrap(), stamps.make(0));
    let coin = made.sig;
    let mut ledger = network.opening.clone();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.process_transaction(made).unwrap();
    record(acc, &mut ledger);
    // Go on to this turn, with one order in it, and say what the bank has then.
    let mut go_on = |order: Option<Order>, to: u64| {
        if let Some(order) = order {
            let turn = ledger.len() as u64 - 2;
            let mut acc = Accountant::new_from_entries(ledger.clone(), None);
            acc.process_transaction(Transaction::new_trade(&bank, coin, order, to + 500, stamps.make(turn))).unwrap();
            record(acc, &mut ledger);
        }
        while (ledger.len() as u64) < to + 2 {
            let id = ledger[ledger.len() - 1].id;
            ledger.push(create_entry(&id, 0, vec![]));
        }
        Accountant::new_from_entries(ledger.clone(), None)
    };
    let has = |acc: &Accountant| acc.coins.balance(&coin, &bank.pubkey());
    let look = |acc: &Accountant, side, brings, turn| Preview::new(acc.coins.markets().get(&coin).unwrap(), side, brings, turn);

    // In the opening it counts who is there already, and says how much the price moves.
    let acc = go_on(Some(buy(500)), 50);
    let preview = look(&acc, Side::Buy, 1_000, 50).unwrap();
    assert_eq!((preview.is_opening, preview.start, preview.end), (true, 50, OPENING - 1));
    assert_eq!(preview.gets, 990 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * (990 + 495)));
    assert_eq!(preview.least(), preview.gets / 2);
    // It may take a minute longer on its way, so that a slow computer doesn't lose it.
    assert_eq!(preview.last(), OPENING - 1 + 60);
    assert!(preview.worse > 290 && preview.worse < 310 && preview.back < 700, "{:?}", preview);
    let told = preview.explain("BOAT-1").join("\n");
    assert!(told.contains("percent worse than the price now") && told.contains(&format!("you would have {} threads left", preview.back)));
    let before = has(&acc);
    let acc = go_on(Some(buy(1_000)), OPENING);
    // Both orders were from the bank, and one got half of what the other did.
    assert_eq!(has(&acc) - before, preview.gets + 495 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * (990 + 495)));

    // Later it is right to the last coin, also about selling again. Whoever comes near the end of a round is told to wait.
    let turn = OPENING;
    let preview = look(&acc, Side::Buy, 300, turn).unwrap();
    assert_eq!((preview.is_opening, preview.start, preview.end), (false, turn, OPENING - 1 + ROUND));
    assert_eq!(look(&acc, Side::Buy, 300, turn + 7).unwrap().start, turn + ROUND);
    let (before, end) = (has(&acc), preview.end + 1);
    let acc = go_on(Some(buy(300)), end);
    assert_eq!(has(&acc) - before, preview.gets);
    let threads = acc.get_balance(&bank.pubkey()).unwrap();
    let acc = go_on(Some(sell(preview.gets)), end + ROUND);
    // The bank made the coin, so one thread more can be its part.
    let back = (acc.get_balance(&bank.pubkey()).unwrap() - threads) as u64;
    assert!(back >= preview.back && back <= preview.back + 2, "{} and {:?}", back, preview);
    // Next to nothing gets nothing, and very little moves nothing.
    assert_eq!(look(&acc, Side::Sell, 1, end + ROUND), None);
    let small = look(&acc, Side::Buy, 1_000_000, end + ROUND).unwrap();
    assert!(small.gets < 1_000_000 / 2 && small.worse > 1_000);

    // The key for a market is always the same for one wallet and coin, and it isn't the ordinary one.
    let secret = Mint::new(1);
    let open = |key: KeyPair| Wallet::new(key, network.seed, network.stakes(), &[]).unwrap();
    let (wallet, again, other) = (open(secret.keypair()), open(secret.keypair()), open(KeyPair::new()));
    let key = |wallet: &Wallet, coin: &Signature| wallet.market_key(coin).pubkey();
    assert_eq!(key(&wallet, &coin), key(&again, &coin));
    let all: HashSet<PublicKey> = vec![key(&wallet, &coin), key(&other, &coin), key(&wallet, &Signature::default()), wallet.pubkey()]
        .into_iter().collect();
    assert_eq!(all.len(), 4);

    // What somebody typed about a coin, on two lines, with a picture or without.
    let picture = vec!["c".repeat(32); 32].join("\n");
    let look = CoinLook::read(&format!("a boat\nof paper\n\n{}\n", picture)).unwrap();
    assert_eq!((look.text(), look.picture().is_some()), ("a boat of paper", true));
    assert!(CoinLook::read("only words\n").unwrap().picture().is_none());
    assert!(CoinLook::read("words\n\nccc\nccc").unwrap_err().contains("32 rows"));
}

#[test]
fn a_wallet_opens_a_market_and_nobody_sees_who_buys() {
    let folder = std::env::temp_dir().join(format!("loomi-market-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = homes_in(&folder, &["machine"], 8_000).remove(0);
    let names = ["bank", "mia", "ann", "rob", "dan"];
    let keys: Vec<KeyPair> = names.iter()
        .map(|name| key_file::open_or_create_locked(&folder.join(name), "otter").unwrap()).collect();
    let stakes = Some((home.card().key, 1_000)).into_iter().collect();
    let network = Network::open_with_stakes(&keys[0], 100_000, &stakes, 2, 600, 0).with_rules(SHORT_TURNS);
    // This network still has the old rules. The turns are long, so that all these wallets are done while the opening still runs.
    let paper = Invitation::new(network, Duration::from_millis(500), vec![home.card().clone()]);
    home.join(&paper).unwrap();
    let place = folder.join("machine");
    let machine = OnItsOwn::start(&place, folder.join("said"));
    machine.wait_until_it_says("settled up to turn");
    let run = |who: &str, what: &str, more: &[&str]| {
        let wallet = folder.join(who);
        let mut words = vec![what, wallet.to_str().unwrap(), place.to_str().unwrap()];
        words.extend(more);
        wallet_says("otter", &words)
    };
    let does = |who: &str, what: &str, more: &[&str], lines: &[&str]| {
        let (is_done, text) = run(who, what, more);
        assert!(is_done, "{} {:?}\n{}", what, more, text);
        println!("{} {} {:?}\n{}", who, what, more, text);
        lines.iter().for_each(|line| assert!(text.contains(line), "{:?} is missing in\n{}", line, text));
        text
    };
    let fails = |who: &str, what: &str, more: &[&str], line: &str| {
        let (is_done, text) = run(who, what, more);
        assert!(!is_done && text.contains(line), "{} {:?}, and not {:?}\n{}", what, more, line, text);
        assert!(!folder.join(format!("{}.unsent", who)).exists());
    };
    // The first number after these words.
    let number = |text: &str, words: &str| -> u64 {
        let rest = text.split(words).nth(1).unwrap_or_else(|| panic!("{:?} is missing in\n{}", words, text));
        rest.split(|c: char| !c.is_ascii_digit()).find(|word| !word.is_empty()).unwrap().parse().unwrap()
    };

    // Everybody only has secret money, like after asking for test money.
    does("bank", "hide", &["20000"], &[]);
    for key in &keys[1..4] {
        does("bank", "pay", &[&spelled::hidden(&ReceiverKeys::from_keypair(key).address()), "1500"], &[]);
    }
    // Mia makes the coin and opens its market in one command.
    let about = folder.join("about");
    fs::write(&about, format!("It's only paper, but it floats!\n\n{}", "cccccccccccccccc4444444444444444\n".repeat(32))).unwrap();
    let about = about.to_str().unwrap();
    fails("mia", "open-market", &["999", "BOAT", "Paper", "Boat"], "at least 1000");
    let text = does("mia", "open-market", &["1000000", "BOAT", "Paper", "Boat", "about", about],
        &["you made BOAT-1, Paper Boat, and its market is open", "you have none", "pays the same price"]);
    let ends = number(&text, "until the end of turn");
    does("ann", "find-coin", &["BOAT"], &["its maker says: It's only paper, but it floats!", "it has a picture"]);

    // Rob buys at once. Ann looks first, and that sends nothing.
    does("rob", "buy", &["BOAT", "1000"], &["come out of hiding for this, to a key that this wallet only uses for this coin",
        "it can't be taken back", "it is settled after turn"]);
    let told = does("ann", "price", &["BOAT", "buy", "1000"], &["percent worse", "whoever is first", "this only looked"]);
    let expected = number(&told, "you would get");
    does("ann", "show", &[], &["in secret: 1500 threads"]);
    does("ann", "buy", &["BOAT", "1000", "1"], &["it is settled after turn"]);
    does("ann", "show", &[], &["an order of yours waits at the market of BOAT-1, Paper Boat, with 1000 threads"]);
    while paper.clock().turn().unwrap() < ends + 4 {
        sleep(Duration::from_millis(50));
    }
    let mine = |who: &str| number(&does(who, "show", &[], &[]), "from the market of BOAT-1, Paper Boat:");
    let has = mine("ann");
    assert_eq!((has, mine("rob")), (expected, expected));
    assert_eq!(has, 990 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 2 * 990));

    // She sells half of it. The wallet waits until it is settled, and hides what she got.
    fails("ann", "sell", &["BOAT", "999999"], "doesn't have that much of BOAT-1");
    let secret = number(&does("ann", "show", &[], &[]), "in secret:");
    let half = (has / 2).to_string();
    does("ann", "sell", &["BOAT", &half], &[&format!("you sold {} of BOAT-1", half), "went back into hiding"]);
    let now = number(&does("ann", "show", &[], &[]), "in secret:");
    assert!(now > secret && now < secret + 1_000, "{} and {}", secret, now);
    // She wants too much for the rest, and has it back.
    does("ann", "sell", &["BOAT", "all", "5000"], &["nothing happened"]);
    assert_eq!(mine("ann"), has - has / 2);
    // And she gives some to dan, who sells it. That was on his open address, so it stays in the open.
    does("ann", "send-coin", &["BOAT", &spelled::open(&keys[4].pubkey()), "9000"], &["you sent 9000 of BOAT-1"]);
    assert_eq!(mine("ann"), has - has / 2 - 9_000);
    does("bank", "pay-openly", &[&spelled::open(&keys[4].pubkey()), "10"], &[]);
    does("dan", "sell", &["BOAT", "all"], &["you sold 9000 of BOAT-1", "these coins were on your open address"]);
    // The maker earned something, and has none.
    does("mia", "price", &["BOAT"], &["its maker bought 0 of it in the opening", "got 1"]);

    // The ledger shows orders, and nowhere the open addresses of ann and rob.
    drop(machine);
    let ledger = place.join("ledger");
    let mut reader = paper.network.machine(KeyPair::new()).unwrap();
    reader.keep_ledger(&ledger).unwrap();
    let bytes = serialize(&reader.history().to_vec()).unwrap();
    let is_there = |key: &KeyPair| bytes.windows(32).any(|part| part == &key.pubkey()[..]);
    assert_eq!(keys.iter().map(is_there).collect::<Vec<_>>(), vec![true, true, false, false, true]);
    let verdict = judge(&evidence(&paper.network, &[("machine", &ledger)]));
    assert!(verdict.is_good(), "{:?}", verdict.explain());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_explorer_shows_how_a_price_came_about() {
    assert_eq!((decimal((1, 4)), decimal((12, 4)), decimal((1_000, 1_000_000_000_000_000)), decimal((2, 3))),
        ("0.25".to_string(), "3".to_string(), "0.000000000001".to_string(), "0.666666666666666".to_string()));
    let bank = KeyPair::new();
    let network = open_with_stakes(&bank, &[1_000]).0.with_rules(MARKETS);
    let seed = network.seed;
    let stamps = Stamps::with_period(&seed, &network.stakes(), 10);
    let (mia, ann, rex, max) = (KeyPair::new(), KeyPair::new(), KeyPair::new(), KeyPair::new());
    let look = CoinLook::new("It floats", Some(Picture::read(&"cccccccccccccccc4444444444444444\n".repeat(32)).unwrap())).unwrap();
    let made = Transaction::new_coin_with_look(&mia, 1_000_000, CoinName::new("Paper Boat", "BOAT").unwrap(), look, stamps.make(0));
    let coin = made.sig;
    let mut ledger = network.opening.clone();
    // One turn with these in it, and then empty ones until this many turns are over.
    let turn = |ledger: &mut Vec<Entry>, wishes: Vec<Transaction>, until: u64| {
        let mut acc = Accountant::new_from_entries(ledger.clone(), None);
        wishes.into_iter().for_each(|tr| acc.process_transaction(tr).unwrap());
        record(acc, ledger);
        while (ledger.len() as u64) < until + 2 {
            let id = ledger[ledger.len() - 1].id;
            ledger.push(create_entry(&id, 0, vec![]));
        }
    };
    let mut start: Vec<Transaction> = [&mia, &ann, &rex, &max].iter()
        .map(|who| Transaction::new(&bank, who.pubkey(), 2_000, stamps.make(0))).collect();
    start.push(made);
    turn(&mut ledger, start, 1);
    let order = |who: &KeyPair, order: Order, now: u64| Transaction::new_trade(who, coin, order, 5_000, stamps.make(now));
    let picky = Order { least: 900_000, ..buy(1_000) };
    turn(&mut ledger, vec![order(&ann, buy(1_000), 1), order(&max, picky, 1), order(&rex, buy(1_000), 1)], OPENING);
    turn(&mut ledger, vec![order(&ann, sell(100_000), OPENING), order(&rex, buy(200), OPENING)], OPENING + 3 * ROUND);
    turn(&mut ledger, vec![order(&rex, buy(40), OPENING + 3 * ROUND)], 0);

    // Two rounds are settled, and the empty ones between them aren't listed. Everybody got what the accountant gave them.
    let acc = Accountant::replay(&ledger, &seed, None).unwrap();
    let rounds = Trades::read(&ledger).remove(&coin).unwrap();
    let share = 990 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 1_980);
    let (threads_in, coins_in) = (FIRST_THREADS_BEFORE + 2_000 - 10, 1_000_000 - 2 * share);
    let later = (u128::from(threads_in + 2 * 198), u128::from(coins_in + 200_000));
    let counted: Vec<_> = rounds.iter().map(|round| {
        (round.turn, round.is_opening, round.price, (round.buys, round.sells, round.refused))
    }).collect();
    assert_eq!(counted, vec![
        (OPENING - 1, true, (4_960, 1_000_000), (2, 0, 1)),
        (OPENING + ROUND - 1, false, later, (1, 1, 0)),
    ]);
    let worth = 100_000 * later.0 / later.1;
    assert_eq!((&rounds[0].price_in_threads[..], &rounds[0].threads_traded[..], rounds[0].maker_got), ("0.00496", "2000", 10));
    assert_eq!(rounds[1].threads_traded, (200 + worth).to_string());
    let has = |who: &KeyPair| (acc.get_balance(&who.pubkey()).unwrap(), acc.coins.balance(&coin, &who.pubkey()));
    let (got, bought) = (worth as i64 * 99 / 100, (198 * later.1 / later.0) as u64);
    assert_eq!((has(&ann), has(&rex).1, has(&max)), ((1_000 + got, share - 100_000), share + bought, (2_000, 0)));
    let makers: u64 = rounds.iter().map(|round| round.maker_got).sum();
    assert_eq!(has(&mia).0, 2_000 + makers as i64);

    // The history says it in the turn in which it happened, also if nothing was written there.
    let short_of = |who: &KeyPair| short(&who.pubkey());
    let label = format!("BOAT-1 ({})", short(&coin));
    let told = explain(&ledger, &seed);
    let place = told.iter().position(|line| line == &format!("entry {}:", OPENING + 1)).unwrap();
    assert_eq!(&told[place + 1..place + 7], &[
        format!("  the opening of the market of {} is over, with one price for all: one thread is worth about 202 of it", label),
        format!("    {} gets {} of it for 1000 threads", short_of(&ann), share),
        format!("    {} wanted more for that, and has 1000 threads back", short_of(&max)),
        format!("    {} gets {} of it for 1000 threads", short_of(&rex), share),
        format!("    {} made this coin, and gets 10 threads for it", short_of(&mia)),
        format!("entry {}:", OPENING + 2),
    ]);
    let hers = explain_person(&ledger, &seed, &ann.pubkey()).join("\n");
    assert!(hers.contains(&format!("{} gets {} threads for 100000 of it", short_of(&ann), got)), "{}", hers);
    assert!(!hers.contains(&short_of(&rex)) && !hers.contains("wanted more"), "{}", hers);
    // It doesn't guess when it can't know: from the middle, after a change, or if somebody sells more than there is.
    let knows = |lines: Vec<String>| lines.iter().filter(|line| line.contains("one price for all")).count();
    assert_eq!((knows(explain(&ledger, &seed)), knows(explain(&ledger[2..], &ledger[1].id))), (2, 0));
    let mut changed = ledger.clone();
    changed[OPENING as usize + 5].num_hashes += 1;
    assert_eq!(knows(explain(&changed, &seed)), 1);
    let mut wild = ledger.clone();
    for who in &[&ann, &rex] {
        wild[4].events.push(Event::Transaction(order(who, sell(u64::max_value()), 2)));
        wild[4].events.push(Event::Transaction(order(who, buy(i64::max_value() as u64), 2)));
    }
    assert_eq!(Trades::read(&wild).remove(&coin), Some(rounds.clone()));

    // For a website: the price with what is behind it, the picture itself, and nobody who traded.
    let about = acc.coins.about(&coin).unwrap();
    let card = CoinCard::new(about, &acc.coins, &ledger, &[0; 16]).unwrap();
    let json: serde_json::Value = serde_json::from_str(&card.to_json()).unwrap();
    let market = &json["market"];
    let price = decimal((acc.coins.markets().get(&coin).unwrap().pool().price().0.into(),
        acc.coins.markets().get(&coin).unwrap().pool().price().1.into()));
    assert_eq!((&market["price_in_threads"], &market["is_opening"], &market["rounds"]), (&price[..].into(), &false.into(), &2.into()));
    assert_eq!((&market["waiting_threads"], &market["maker_got"]), (&"40".into(), &makers.to_string()[..].into()));
    assert_eq!(market["newest_rounds"][0]["turn"], OPENING - 1);
    let link = json["picture"].as_str().unwrap();
    assert!(link.starts_with("data:image/bmp;base64,Qk12Ag") && link.len() == 22 + 840, "{}", link);
    let list = Prices::new(&acc.coins, &ledger, &[0; 16]);
    assert_eq!((list.coins[0].price_in_threads.clone(), list.coins[0].last_settled), (Some(price), Some(OPENING + ROUND - 1)));
    assert_eq!(list.up_to_turn, OPENING + 3 * ROUND);
    for who in &[&ann, &rex, &max] {
        for text in &[card.to_json(), list.to_json()] {
            assert!(!text.contains(&spelled::open(&who.pubkey())) && !text.contains(&short_of(who)));
        }
    }
    // In the opening nobody paid anything yet, so there is no price that could fool somebody.
    let early = &ledger[..OPENING as usize - 5];
    let then = Accountant::replay(early, &seed, None).unwrap();
    let list = Prices::new(&then.coins, early, &[0; 16]);
    assert_eq!((list.coins[0].is_opening, list.coins[0].price_in_threads.clone(), list.coins[0].last_settled), (true, None, None));
    // The dearest round has the longest bar.
    let drawn = card.market.as_ref().unwrap().draw(20);
    let bars: Vec<usize> = drawn[1..3].iter().map(|line| line.matches('#').count()).collect();
    assert!(bars[0] == 30 && bars[1] < 30 && bars[1] > 0, "{}", drawn.join("\n"));
    assert!(drawn[1].contains("the opening") && drawn[1].contains("2 bought, 0 sold, 1 wanted more"), "{}", drawn[1]);
    assert!(card.market.unwrap().draw(1)[0].contains("the newest 1 of 2 turns in which orders were settled"));
}

/// What the test saw itself when some orders were settled.
struct Tick {
    turn: u64,
    price: (u64, u64),
    buys: usize,
    sells: usize,
    traded: u64,
}

/// The candles again, worked out the slow way: for each stretch of turns, look at all trades there ever were.
fn slow_candles(ticks: &[Tick], start: (u64, u64), size: u64, turns: u64) -> Vec<Candle> {
    let text = |price: (u64, u64)| decimal((price.0.into(), price.1.into()));
    let order = |one: &(u64, u64), other: &(u64, u64)| {
        (u128::from(one.0) * u128::from(other.1)).cmp(&(u128::from(other.0) * u128::from(one.1)))
    };
    (0..turns / size + 1).filter_map(|i| {
        let (first_turn, last_turn) = (i * size, i * size + size - 1);
        let inside: Vec<&Tick> = ticks.iter().filter(|tick| tick.turn >= first_turn && tick.turn <= last_turn).collect();
        let open = ticks.iter().filter(|tick| tick.turn < first_turn).last().map_or(start, |tick| tick.price);
        let prices: Vec<(u64, u64)> = Some(open).into_iter().chain(inside.iter().map(|tick| tick.price)).collect();
        inside.first()?;
        Some(Candle {
            first_turn,
            last_turn,
            is_over: last_turn < turns,
            open: text(open),
            high: text(*prices.iter().max_by(|one, other| order(one, other)).unwrap()),
            low: text(*prices.iter().min_by(|one, other| order(one, other)).unwrap()),
            close: text(prices[prices.len() - 1]),
            threads_traded: inside.iter().map(|tick| tick.traded).sum::<u64>().to_string(),
            buys: inside.iter().map(|tick| tick.buys).sum(),
            sells: inside.iter().map(|tick| tick.sells).sum(),
        })
    }).collect()
}

#[test]
fn the_candles_of_a_coin_add_up_trade_by_trade() {
    let bank = KeyPair::new();
    let mut one = OneMachine::new(&bank, EVERY_TURN);
    let people: Vec<KeyPair> = (0..4).map(|_| KeyPair::new()).collect();
    one.write(people.iter().map(|who| Transaction::new(&bank, who.pubkey(), 2_400, one.stamps.make(0))).collect());
    one.rest_until(5);
    let supply = 1_000_000;
    let made = one.market(&bank, supply, "BOAT");
    let coin = made.sig;
    let mut checker = SecondMarket::open(bank.pubkey(), supply, 5, false).unwrap();
    let mut books = one.write(vec![made]);
    let start = books.coins.markets().get(&coin).unwrap().pool().price();
    assert_eq!((start, cap(start, supply)), ((5_000, supply), 5_000));
    let has = |books: &Accountant, who: &KeyPair| books.coins.balance(&coin, &who.pubkey());
    let chart_of = |one: &OneMachine, books: &Accountant| {
        Chart::new(books.coins.about(&coin).unwrap(), &books.coins, &one.ledger).unwrap()
    };
    assert_eq!(chart_of(&one, &books).candles(10, 100), Some((0, vec![])));

    // First people buy and sell as the dice say, then all of them buy a lot, and in the end everybody gets out.
    let mut dice = 7u64;
    let mut roll = |sides: u64| {
        dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (dice >> 33) % sides
    };
    let mut ticks: Vec<Tick> = vec![];
    for step in 0..42 {
        let turn = one.turn();
        let mut wishes = vec![];
        for who in &people {
            let owns = has(&books, who);
            let left = books.get_balance(&who.pubkey()).unwrap() as u64;
            let wish = match step {
                0..=29 => match roll(8) {
                    0 if left > 90 => Some(buy(10 + roll(80))),
                    1 if owns > 1_000 => Some(sell(1 + roll(owns))),
                    2 if left > 90 => Some(Order { least: 900_000, ..buy(90) }),
                    _ => None,
                },
                30..=39 if left > 220 => Some(buy(220)),
                41 if owns > 0 => Some(sell(owns)),
                _ => None,
            };
            if let Some(order) = wish {
                checker.add(who.pubkey(), order.side == Side::Buy, order.brings, order.least);
                wishes.push((who, order));
            }
        }
        // The second market shares no code with the first one. Both have to come to the same price in every turn.
        let part = |books: &Accountant, part| books.coins.markets().get(&coin).unwrap().part(part);
        let before = part(&books, MarketPart::Traded);
        books = one.write(wishes.iter().map(|(who, order)| one.order(who, coin, *order, 0)).collect());
        let paid = checker.settle();
        let price = (checker.threads_here() as u64 + 5_000, checker.coins_here() as u64);
        assert_eq!(books.coins.markets().get(&coin).unwrap().pool().price(), price);
        let count = |side: Side| wishes.iter().zip(&paid).filter(|((_, order), (_, threads, coins))| {
            order.side == side && *(if side == Side::Buy { coins } else { threads }) > 0
        }).count();
        let (buys, sells) = (count(Side::Buy), count(Side::Sell));
        if buys + sells > 0 {
            ticks.push(Tick { turn, price, buys, sells, traded: part(&books, MarketPart::Traded) - before });
        }
    }
    let refused = Trades::read(&one.ledger)[&coin].iter().filter(|round| round.buys + round.sells == 0).count();
    assert!(ticks.len() > 25 && ticks.len() < 42 && refused > 0, "{} and {}", ticks.len(), refused);

    // Candles of every size say the same as all trades, and each one opens where the one before it closed.
    let chart = chart_of(&one, &books);
    for &size in &[1, 2, 7, 10, 60, u64::max_value()] {
        let (left_out, candles) = chart.candles(size, 1_000).unwrap();
        if size < 100 {
            assert_eq!((left_out, &candles), (0, &slow_candles(&ticks, start, size, one.turn())), "{}", size);
        }
        assert!(candles.windows(2).all(|pair| pair[0].close == pair[1].open));
        let all: u64 = candles.iter().map(|candle| candle.threads_traded.parse::<u64>().unwrap()).sum();
        assert_eq!(all, ticks.iter().map(|tick| tick.traded).sum::<u64>());
        let (left_out, newest) = chart.candles(size, 2).unwrap();
        assert_eq!((left_out + newest.len(), &newest[..]), (candles.len(), &candles[left_out..]));
    }
    assert_eq!(chart.candles(0, 10), None);

    // Whoever asks for a few prices at a time, and goes on where they are told to, gets each of them once.
    let (mut found, mut turn) = (vec![], 0);
    while turn < one.turn() {
        let (prices, next) = chart.since(turn, 4);
        assert!(prices.len() <= 4 && next > turn);
        found.extend(prices);
        turn = next;
    }
    assert_eq!(chart.since(turn, 4), (vec![], turn));
    let told: Vec<_> = found.iter().map(|moved| (moved.turn, moved.price_in_threads.clone(), moved.market_cap_in_threads.clone(),
        moved.threads_in_market.clone(), moved.threads_traded.clone(), moved.buys, moved.sells)).collect();
    let seen: Vec<_> = ticks.iter().map(|tick| (tick.turn, decimal((tick.price.0.into(), tick.price.1.into())),
        cap(tick.price, supply).to_string(), (tick.price.0 - 5_000).to_string(), tick.traded.to_string(), tick.buys, tick.sells)).collect();
    assert_eq!(told, seen);

    // The website learns when all of the coin first cost 10,000 and 25,000. That stays, although now it is less than either again. How
    // little money it took stands next to it. Nothing says who traded.
    let about = books.coins.about(&coin).unwrap();
    let card = CoinCard::new(about, &books.coins, &one.ledger, &[0; 16]).unwrap();
    let json: serde_json::Value = serde_json::from_str(&card.to_json()).unwrap();
    let list: serde_json::Value = serde_json::from_str(&Prices::new(&books.coins, &one.ledger, &[0; 16]).to_json()).unwrap();
    for (i, mark) in [10_000u64, 25_000].iter().enumerate() {
        let first = ticks.iter().find(|tick| tick.price.0 * supply >= mark * tick.price.1).unwrap();
        let reached = &json["market"]["reached"][i];
        assert_eq!((&reached["market_cap_in_threads"], &reached["in_turn"]), (&mark.to_string()[..].into(), &first.turn.into()));
        let inside = first.price.0 - 5_000;
        assert_eq!(reached["with_threads_in_market"], inside.to_string()[..]);
        assert!(inside < mark / 2, "{}", inside);
        assert_eq!(&list["coins"][0]["reached"][i], reached);
        let line = format!("  that was {} threads for the first time in turn {}, with {} threads in there", mark, first.turn, inside);
        assert!(card.market.as_ref().unwrap().explain_cap().contains(&line), "{}", line);
    }
    let now = cap(ticks[ticks.len() - 1].price, supply);
    assert_eq!((&json["market"]["market_cap_in_threads"], now < 10_000), (&now.to_string()[..].into(), true));
    assert_eq!(list["coins"][0]["market_cap_in_threads"], json["market"]["market_cap_in_threads"]);
    let early = Accountant::new_from_entries(one.ledger[..10].to_vec(), None);
    let card = CoinCard::new(about, &early.coins, &one.ledger[..10], &[0; 16]).unwrap().market.unwrap();
    assert!(card.reached.iter().all(|mark| mark.in_turn.is_none()) && card.explain_cap().len() == 1);
}

#[test]
fn anyone_can_look_at_a_market_without_a_wallet() {
    let folder = std::env::temp_dir().join(format!("loomi-look-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let home = homes_in(&folder, &["machine"], 9_000).remove(0);
    let bank = key_file::open_or_create_locked(&folder.join("bank"), "otter").unwrap();
    let stakes = Some((home.card().key, 1_000)).into_iter().collect();
    let network = Network::open_with_stakes(&bank, 100_000, &stakes, 2, 600, 0).with_rules(VERSION);
    let paper = Invitation::new(network, Duration::from_millis(200), vec![home.card().clone()]);
    home.join(&paper).unwrap();
    let place = folder.join("machine");
    let machine = OnItsOwn::start(&place, folder.join("said"));
    machine.wait_until_it_says("settled up to turn");
    let wallet = |what: &str, more: &[&str]| {
        let wallet = folder.join("bank");
        let mut words = vec![what, wallet.to_str().unwrap(), place.to_str().unwrap()];
        words.extend(more);
        let (is_done, text) = wallet_says("otter", &words);
        assert!(is_done, "{}", text);
    };
    let explorer = |words: &[&str]| {
        let done = Command::new(env!("CARGO_BIN_EXE_explorer")).args(words).current_dir(&folder).output().unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (done.status.success(), text(done.stdout), text(done.stderr))
    };
    let about = folder.join("about");
    let dots = "cccccccccccccccc4444444444444444\n".repeat(32);
    fs::write(&about, format!("It floats\n\n{}", dots)).unwrap();
    wallet("hide", &["5000"]);
    wallet("make-coin", &["7"]);
    wallet("open-market", &["1000000", "BOAT", "Paper", "Boat", "about", about.to_str().unwrap()]);
    wallet("buy", &["BOAT", "1000"]);
    // It is settled in the turn in which it was written. Whoever looks may still ask a moment too early.
    let mut tries = 0;
    let json = loop {
        let (is_done, json, problem) = explorer(&["coin-json", "machine", "BOAT"]);
        assert!(is_done && problem.is_empty(), "{}", problem);
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        if json["market"]["rounds"] == 1 {
            break json;
        }
        tries += 1;
        assert!(tries < 200, "{}", json);
        sleep(Duration::from_millis(500));
    };
    assert_eq!(json["market"]["newest_rounds"][0]["price_in_threads"], "0.00698");
    let (is_done, text, _) = explorer(&["market", "machine", "BOAT"]);
    for line in &["coin BOAT-2, Paper Boat", "it has a market", "every turn so far in which orders were settled", "##############################  turn",
        "one thread is worth about 143 of it. 1 bought, 0 sold", "1000 threads ever changed sides here"]
    {
        assert!(is_done && text.contains(line), "{:?} is missing in\n{}", line, text);
    }
    // The same as candles, and as what is new since some turn. A website can work out the time of each turn.
    let turn = json["market"]["newest_rounds"][0]["turn"].as_u64().unwrap();
    let (is_done, text, problem) = explorer(&["candles-json", "machine", "BOAT", "5"]);
    assert!(is_done && problem.is_empty(), "{}", problem);
    let drawn: serde_json::Value = serde_json::from_str(&text).unwrap();
    let candle = &drawn["candles"][0];
    assert_eq!((&drawn["label"], &drawn["turn_ms"], &drawn["turns_in_each"]), (&"BOAT-2".into(), &200.into(), &5.into()));
    assert_eq!(drawn["first_turn_at_ms"], paper.started_at());
    assert_eq!((&candle["first_turn"], &candle["open"]), (&(turn / 5 * 5).into(), &"0.005".into()));
    assert_eq!((&candle["close"], &candle["high"], &candle["low"]), (&candle["high"], &json["market"]["price_in_threads"], &candle["open"]));
    let (is_done, text, _) = explorer(&["candles", "machine", "BOAT", "5"]);
    // For a thousand threads, the price goes from 5,000 to nearly 7,000 for all of it: the maker gets a bit, and it grows with the square.
    let all = json["market"]["market_cap_in_threads"].as_str().unwrap();
    assert_eq!(all, "6985");
    for line in &["coin BOAT-2, Paper Boat", "### went up", &format!("all of it together would cost {} threads", all)] {
        assert!(is_done && text.contains(line), "{:?} is missing in\n{}", line, text);
    }
    // Whoever only has the page finds all of these on it.
    let page = guide(&home.card().address, &paper);
    for words in &["candles", "candles-json", "since-json"] {
        assert!(page.contains(&format!("  cargo run --release --bin explorer {} my-machine\n", words)), "{}", page);
    }
    let (is_done, text, _) = explorer(&["since-json", "machine", "BOAT", &turn.to_string()]);
    let since: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(is_done && since["prices"].as_array().unwrap().len() == 1 && since["prices"][0]["turn"] == turn, "{}", text);
    let next = since["ask_next_from_turn"].to_string();
    let (_, text, _) = explorer(&["since-json", "machine", "BOAT", &next]);
    let since: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(since["prices"].as_array().unwrap().is_empty() && since["ask_next_from_turn"].as_u64() >= next.parse().ok(), "{}", text);
    for words in &[["candles-json", "machine", "BOAT", "0"], ["candles-json", "machine", "BOAT", "x"], ["since-json", "machine", "1", "0"]] {
        let (is_done, text, problem) = explorer(words);
        assert!(!is_done && text.is_empty() && !problem.is_empty(), "{:?}", words);
    }
    let (_, prices, _) = explorer(&["prices-json", "machine"]);
    let prices: serde_json::Value = serde_json::from_str(&prices).unwrap();
    assert_eq!((prices["coins"].as_array().unwrap().len(), &prices["coins"][0]["label"]), (1, &"BOAT-2".into()));
    let (_, text, _) = explorer(&["coins", "machine"]);
    assert!(text.contains("Paper Boat. there are 1000000 of it. one thread is worth about"), "{}", text);

    // The picture in the terminal has two dots in each sign, and the file is never written over something else.
    let (_, text, _) = explorer(&["picture", "machine", "BOAT"]);
    assert_eq!((text.lines().count(), text.matches('\u{2580}').count()), (16, 512));
    assert!(text.starts_with("\u{1b}[38;2;160;220;240;48;2;160;220;240m\u{2580}"), "{:?}", &text[..60]);
    assert!(explorer(&["picture", "machine", "BOAT", "boat.bmp"]).0);
    assert_eq!(fs::read(folder.join("boat.bmp")).unwrap(), Picture::read(&dots).unwrap().to_bmp());
    fs::write(folder.join("mine"), "mine").unwrap();
    assert!(!explorer(&["picture", "machine", "BOAT", "mine"]).0);
    assert_eq!(fs::read(folder.join("mine")).unwrap(), b"mine");
    assert!(!explorer(&["market", "machine", "1"]).0 && !explorer(&["picture", "machine", "1"]).0);

    // A wallet says what a machine that cheats could make of an order, and lets its owner choose the limit.
    let (bank, place) = (folder.join("bank"), place.to_str().unwrap());
    let trade = |words: &[&str]| {
        let all: Vec<&str> = [words[0], bank.to_str().unwrap(), place].iter().chain(&words[1..]).map(|word| *word).collect();
        let (is_done, text) = wallet_says("otter", &all);
        assert!(is_done, "{}", text);
        text
    };
    let text = trade(&["price", "BOAT", "buy", "400"]);
    assert!(text.contains("a machine that cheats could buy one turn before you") && text.contains("percent below"), "{}", text);
    let text = trade(&["sell", "BOAT", "5000", "within", "30"]);
    assert!(text.contains("you sold 5000 of BOAT-2") && text.contains("could sell one turn before you"), "{}", text);
    drop(machine);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_drawing_of_a_price_shows_every_high_and_low() {
    let candle = |first_turn: u64, prices: [&str; 4]| Candle {
        first_turn,
        last_turn: first_turn + 4,
        is_over: first_turn < 20,
        open: prices[0].to_string(),
        high: prices[1].to_string(),
        low: prices[2].to_string(),
        close: prices[3].to_string(),
        threads_traded: "7".to_string(),
        buys: 1,
        sells: 0,
    };
    let drawing = |candles: Vec<Candle>, most: usize| {
        let about = About {
            label: "BOAT-1".to_string(),
            id: String::new(),
            network: String::new(),
            up_to_turn: 22,
            first_turn_at_ms: 0,
            turn_ms: 1_000,
            note: "",
        };
        Candles { about, turns_in_each: 5, older_ones_left_out: 0, candles }.draw(most)
    };
    // It goes up, falls a lot after it was even higher, and stays where it is in the end. Nobody traded from turn 10 to 14.
    let all = vec![candle(0, ["0.005", "0.012", "0.005", "0.011"]), candle(5, ["0.011", "0.016", "0.007", "0.008"]),
        candle(15, ["0.008", "0.009", "0.006", "0.007"]), candle(20, ["0.007", "0.007", "0.007", "0.007"])];
    let lines = drawing(all.clone(), 24);
    let text = lines.join("\n");
    // In front of each line is a price, and behind that every candle has four signs.
    let rows: Vec<(f64, Vec<char>)> = lines.iter().filter_map(|line| {
        let price = line.split_whitespace().next()?.parse().ok()?;
        Some((price, line.chars().collect()))
    }).collect();
    assert!(rows.len() == 12 && rows.windows(2).all(|pair| pair[0].0 > pair[1].0), "{}", text);
    assert_eq!((rows[0].0, rows[11].0), (0.016, 0.005));
    let left = rows[11].1.iter().position(|c| *c == '#').unwrap();
    let number = |text: &str| text.parse::<f64>().unwrap();
    for (i, candle) in all.iter().enumerate() {
        let prices = |signs: &str| -> Vec<f64> {
            rows.iter().filter(|(_, row)| row.get(left + i * 4 + 1).map_or(false, |c| signs.contains(*c))).map(|row| row.0).collect()
        };
        let is_near = |one: f64, other: f64| (one - other).abs() < 0.000_51;
        let (whole, body) = (prices("#o|"), prices("#o"));
        assert!(is_near(whole[0], number(&candle.high)) && is_near(whole[whole.len() - 1], number(&candle.low)), "{}\n{}", i, text);
        let (open, close) = (number(&candle.open), number(&candle.close));
        assert!(is_near(body[0], open.max(close)) && is_near(body[body.len() - 1], open.min(close)), "{}\n{}", i, text);
        assert_eq!(prices("o").is_empty(), close >= open, "{}\n{}", i, text);
    }
    assert!(text.contains("from turn 0 to turn 24") && text.contains("nobody traded") && text.contains("can still change"), "{}", text);

    // With less room, it shows the newest ones and says what is missing. It also draws a price that never moved, or none.
    let lines = drawing(all.clone(), 2);
    assert!(lines.iter().any(|line| line.contains("from turn 15 to turn 24")), "{}", lines.join("\n"));
    assert!(lines.iter().any(|line| line.contains("2 older ones")), "{}", lines.join("\n"));
    let flat = drawing(vec![all[3].clone()], 24).join("\n");
    assert!(flat.contains("0.007") && flat.matches("###").count() == 2, "{}", flat);
    assert_eq!(drawing(vec![], 24), vec!["  nobody traded here so far"]);
}

#[test]
fn robots_and_a_machine_that_cuts_in_line_pay_the_same_as_ann() {
    let demo = Command::new(env!("CARGO_BIN_EXE_market-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    assert!(demo.status.success(), "{}\n{}", text, String::from_utf8_lossy(&demo.stderr));

    // These have to come in this order. What mia and ann type is on the page for strangers, or the demo stops.
    let mut rest = &text[..];
    for line in &[
        "mia types: cargo run --release --bin wallet open-market my-wallet my-machine 1000000 BOAT Paper Boat about about.txt",
        "you made BOAT-1, Paper Boat, and its market is open",
        "all 10 have ordered by now",
        "in front of 10 others",
        "ann types: cargo run --release --bin explorer coin my-machine BOAT",
        "its maker says: It's only paper, but it floats!",
        "ann types: cargo run --release --bin wallet price my-wallet my-machine BOAT buy 400",
        "ann types: cargo run --release --bin wallet buy my-wallet my-machine BOAT 400",
        "your order is written down",
        "one after another",
        "  mallory's machine ",
        "  robot 10 ",
        "  ann ",
        "mallory's machine cut in front of everybody, and ann came last",
        "ann sells half of hers",
        "you sold 18849 of BOAT-1",
        "nobody wrote down the 1000000 that weren't there",
        "you sold 18850 of BOAT-1",
        "all 1000000 boats are back in the market now",
        "ann types: cargo run --release --bin explorer market my-machine BOAT",
        "the opening: one thread is worth about 95.2 of it. 12 bought, 0 sold",
        "yes: every machine has the same history",
        "yes: all the money adds up",
        "yes: every wallet has what the ledger says",
        "25 orders were settled at 1 markets, in 4 goes with one price each",
        "what this doesn't do",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}\nafter that comes\n{}", line, text, rest));
        rest = &rest[place + line.len()..];
    }

    // The numbers behind each name are the turn, what they got here, and what they would get one after another.
    let row = |name: &str| -> Vec<u64> {
        text.lines().filter_map(|line| line.trim_start().strip_prefix(name)).find_map(|rest| {
            let numbers: Result<Vec<u64>, _> = rest.split_whitespace().map(|number| number.parse()).collect();
            numbers.ok().filter(|numbers| numbers.len() == 3)
        }).unwrap()
    };
    let (mallory, robot, ann) = (row("mallory's machine "), row("robot 10 "), row("ann "));
    let share = 396 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 12 * 396);
    assert_eq!((mallory[1], robot[1], ann[1]), (share, share, share));
    assert!(mallory[0] <= robot[0] && ann[0] > robot[0] + OPENING / 4, "{} {} {}", mallory[0], robot[0], ann[0]);
    assert!(mallory[2] > 20 * ann[2], "{} and {}", mallory[2], ann[2]);
}

#[test]
fn a_price_moves_from_the_first_turn_and_a_cheat_gains_little_from_a_careful_order() {
    // A machine that didn't make the coin and pays for its orders gets less than the estimate that a wallet shows. It also
    // can't bring more than it has. For a small order it isn't worth it at all.
    let mut pool = Pool::new(1_000_000).unwrap();
    pool.settle(&[buy(1_000)]);
    let (most, real) = (squeeze(&pool, &buy(2_000)), squeeze_with(&pool, &buy(2_000), u64::max_value(), 1));
    assert!(real.gains > 100 && real.gains < most.gains, "{:?} and {:?}", real, most);
    let poor = squeeze_with(&pool, &buy(2_000), 50, 1);
    assert!(poor.brings <= 50 && poor.gains < real.gains, "{:?}", poor);
    assert!(squeeze_with(&pool, &buy(2_000), u64::max_value(), 20).parts < real.parts);
    assert_eq!(squeeze_with(&pool, &buy(100), u64::max_value(), 1), Squeeze { brings: 0, parts: 0, gains: 0 });

    let demo = Command::new(env!("CARGO_BIN_EXE_price-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    assert!(demo.status.success(), "{}\n{}", text, String::from_utf8_lossy(&demo.stderr));
    let mut rest = &text[..];
    for line in &[
        "mia makes a coin for her paper boats",
        "robot 1 buys 19045 for 100 threads",
        "ann looks",
        "ann wanted more for that, and has it back",
        "the price ran away from ann",
        "ann buys ",
        "robot 1 sells 19045 for ",
        "ben buys ",
        "this is what each of them got",
        "it cheated on 0 of them",
        "mallory buys ",
        "ben buys ",
        "mallory sells ",
        "mallory's machine says: it bought for ",
        "ben sells ",
        "ann buys ",
        "her wallet said: if it comes to less than ",
        "so the same machine made ",
        "dan types: cargo run --release --bin explorer candles machine-1 BOAT 5",
        "coin BOAT-1, Paper Boat",
        "### went up",
        "that was 10000 threads for the first time in turn ",
        "are the ones that you saw above, turn by turn. none is missing, and none was added",
        "nothing in there says who bought or sold",
        "yes: every machine has the same history",
        "yes: all the money adds up",
        "yes: every wallet has what the ledger says",
        "what this doesn't do",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}\nafter that comes\n{}", line, text, rest));
        rest = &rest[place + line.len()..];
    }

    // The price of every turn is there, none is left out, and it moves nearly all the time: up first, and then down again.
    let first_part = &text[..text.find("this is what each of them got").unwrap()];
    let chart: Vec<(u64, f64)> = first_part.lines().filter_map(|line| line.trim_start().strip_prefix("turn ")).map(|line| {
        let mut words = line.split_whitespace();
        (words.next().unwrap().parse().unwrap(), words.next().unwrap().parse().unwrap())
    }).collect();
    assert!(chart.len() >= 14 && chart.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1), "{:?}", chart);
    let moves = chart.windows(2).filter(|pair| pair[0].1 != pair[1].1).count();
    let highest = chart.iter().map(|tick| tick.1).fold(0.0, f64::max);
    assert!(moves >= 10 && highest > 7.0 && chart[chart.len() - 1].1 < highest, "{:?}", chart);

    // Behind each name are the turn, what they got, what they sold it for, what is left and what that is worth now.
    let row = |name: &str| -> Vec<u64> {
        text.lines().filter_map(|line| line.strip_prefix("  ")?.strip_prefix(name)).find_map(|rest| {
            let numbers: Vec<u64> = rest.split_whitespace().map(|word| word.parse().unwrap_or(0)).collect();
            if numbers.len() == 5 { Some(numbers) } else { None }
        }).unwrap()
    };
    let (first, last, ann, ben) = (row("robot 1 "), row("robot 10 "), row("ann "), row("ben "));
    assert!(first[2] > 100 && first[3] == 0 && last[0] > first[0] && last[1] < first[1] * 4 / 5, "{:?} and {:?}", first, last);
    assert!(last[2] == 0 && last[3] == last[1] && last[4] < 100, "{:?}", last);
    assert!(ann[0] > first[0] && ann[3] == ann[1] && ben[1] > 0, "{:?} and {:?}", ann, ben);

    // Both ordered for the same money at the worst time. The limit makes nearly all of the difference.
    let line = text.lines().find(|line| line.starts_with("so the same machine made ")).unwrap();
    let numbers: Vec<i64> = line.split(|c: char| !c.is_ascii_digit() && c != '-').filter_map(|word| word.parse().ok()).collect();
    assert!(numbers[0] > 200 && numbers[1] < numbers[0] / 8 && numbers[2] > 200, "{}", line);
}

#[test]
fn the_checker_counts_every_coin_at_a_market() {
    let folder = std::env::temp_dir().join(format!("loomi-traders-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let bank = KeyPair::new();
    let mints: Vec<Mint> = (0..4).map(|_| Mint::new(10)).collect();
    let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
    let network = Network::open_with_stakes(&bank, 10_000, &stakes, 2, 10, 0).with_rules(SHORT_TURNS);
    let stamps = Stamps::with_period(&network.seed, &stakes, 10);
    let made = Transaction::new_coin_with_market(&bank, 1_000_000, CoinName::new("Paper Boat", "BOAT").unwrap(), stamps.make(0));
    let coin = made.sig;
    // Ann and rex buy with keys that only belong to this market, and rex sells a part of it later.
    let (ann, rex) = (KeyPair::new(), KeyPair::new());
    let keys = [market_key(&ann, &coin), market_key(&rex, &coin)];
    assert!(keys[0].pubkey() == market_key(&ann, &coin).pubkey() && keys[0].pubkey() != keys[1].pubkey());
    let money = |key: &KeyPair, turn| Transaction::new(&bank, key.pubkey(), 200, stamps.make(turn));
    let order = |key: &KeyPair, order, turn| Transaction::new_trade(key, coin, order, 5_000, stamps.make(turn));
    let mut turns: Vec<Vec<Transaction>> = vec![vec![]; (OPENING + 2 * ROUND) as usize];
    turns[0] = vec![made, money(&keys[0], 0), money(&keys[1], 0)];
    turns[2] = vec![order(&keys[0], buy(100), 2), order(&keys[1], buy(100), 2)];
    turns[OPENING as usize + 1] = vec![order(&keys[1], sell(1_000), OPENING + 1)];
    // Here is an order that nobody settles any more. It has to be found too.
    turns[(OPENING + ROUND) as usize + 5] = vec![order(&keys[0], sell(500), OPENING + ROUND + 5),
        order(&keys[1], buy(7), OPENING + ROUND + 5)];
    turns.truncate((OPENING + ROUND) as usize + 7);

    let write = |name: &str, turns: &[Vec<Transaction>]| {
        let mut history = network.opening.clone();
        for turn in turns {
            let events: Vec<Event> = turn.iter().cloned().map(Event::Transaction).collect();
            let (num_hashes, last) = (network.hashes_per_turn, history[history.len() - 1].id);
            history.push(Entry { num_hashes, id: next_hash(&last, num_hashes, &events), events });
        }
        let (path, ledger) = (folder.join(name), hash(name.as_bytes()));
        let mut file = LedgerFile::open(&path, &ledger).unwrap().0;
        for (i, entry) in history.iter().enumerate().skip(2) {
            let turn = Turn::new(&mints[0].keypair(), i as u64 - 2, history[i - 1].id, vec![entry.clone()]);
            file.add(&SavedTurn { turn, needed: 1, cut_sig: Signature::default() }).unwrap();
        }
        file.sync().unwrap();
        let proving = mints.iter().map(|mint| {
            let mut tower = Tower::new(network.seed, network.hashes_per_turn);
            SignedVote::new(&mut tower, &mint.keypair(), &history).unwrap().pledge(&mint.keypair())
        }).collect();
        SettledFile::new(&path).write(&Settled { ledger, deciding: vec![], proving, caught: vec![] }).unwrap();
        (path, history)
    };
    let (path, history) = write("good", &turns);
    let mut all = evidence(&network, &[("ann", &path)]);
    let found = coins_in(&network, &all.ledgers);
    assert_eq!(found.iter().map(|coin| coin.id).collect::<Vec<_>>(), vec![coin]);
    let acc = Accountant::replay(&history, &network.seed, None).unwrap();
    let claim = |i: usize, more: u64| Claim {
        who: format!("{} at the market of BOAT-1", ["ann", "rex"][i]),
        owner: keys[i].pubkey(),
        keys: ReceiverKeys::from_keypair([&ann, &rex][i]),
        open: acc.get_balance(&keys[i].pubkey()).unwrap() as u64,
        secret: 0,
        coins: vec![(coin, acc.coins.balance(&coin, &keys[i].pubkey()) + more)],
    };
    let share = 99 * 1_000_000 / (FIRST_THREADS_BEFORE + 2 * 198);
    assert_eq!(claim(0, 0).coins[0].1, share - 500);
    all.claims = vec![claim(0, 0), claim(1, 0)];
    let verdict = judge(&all);
    assert!(verdict.is_good(), "{:?}", verdict.explain());
    assert_eq!((verdict.traded.markets, verdict.traded.rounds, verdict.traded.orders), (1, 2, 3));
    assert!(verdict.explain().contains(&"3 orders were settled at 1 markets, in 2 goes with one price each".to_string()));
    // Many runs are added up from what each of them printed.
    let run = Run::read(&format!("the number of this run is 7. to play it again: long-run 7 200\n  {}\nnothing went wrong in \
        this run\n", verdict.explain().join("\n  "))).unwrap();
    assert_eq!((run.counts.good, run.counts.orders), (1, 3));
    assert!(tally::explain(&[run.clone(), run]).contains(&"6 orders were settled at markets".to_string()));
    all.claims = vec![claim(0, 0), claim(1, 1)];
    let verdict = judge(&all);
    let wrong = verdict.about(Question::WalletsAgree);
    assert!(wrong.len() == 1 && wrong[0].starts_with("rex at the market of BOAT-1 says"), "{:?}", verdict.explain());

    // It counts the coins wherever they are, in an offer too. One that is made up is noticed, and so is a missing thread.
    turns[OPENING as usize + 3] = vec![Transaction::new_offer(&keys[0], coin, 300, 5, stamps.make(OPENING + 3))];
    let history = write("offer", &turns).1;
    let mut books = SecondBooks::count(&history, &network.stakes());
    assert_eq!((books.problems.len(), books.coins.in_offers(&coin)), (0, 300));
    assert_eq!(books.look_into_markets(), Vec::<String>::new());
    books.in_markets += 1;
    assert_eq!(books.look_into_markets().len(), 1);
    assert!(books.coins.apply(&keys[0].pubkey(), &coin, &CoinAction::Create { supply: 1 }));
    // Now there is one with ann in place of all that she had.
    let problems = books.look_into_markets();
    assert!(problems.len() == 2 && problems[0].contains(&format!("there are {} of", 1_000_001 - (share - 800))), "{:?}", problems);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_order_that_came_too_late_does_not_hold_up_the_wallet() {
    // The stamp of this order is good for two minutes, and its last turn is much sooner. After that, no machine can write it
    // down any more. A wallet that goes by the stamp sends it again and again until then, and does nothing else.
    let bank = KeyPair::new();
    let network = open_with_stakes(&bank, &[1_000]).0.with_rules(MARKETS);
    let mut wallet = Wallet::new(bank, network.seed, network.stakes(), &[]).unwrap();
    wallet.only_sign();
    wallet.read_opening(&network.opening);
    wallet.it_is(5);
    let (coin, last) = (Signature::default(), 8);
    let orders = [wallet.trade(None, coin, buy(10), last), wallet.trade(None, coin, sell(10), last)];
    let paid = wallet.pay(KeyPair::new().pubkey(), 1);
    let ends = Stamps::with_period(&network.seed, &network.stakes(), 10).last_turn(paid.last_id().unwrap());
    assert_eq!(ends, 19);
    // It has proof of the turns up to the last one, so that one was the last chance.
    wallet.has_seen(last);
    assert!(orders.iter().all(|order| !wallet.is_too_late(order)));
    wallet.has_seen(last + 1);
    assert!(orders.iter().all(|order| wallet.is_too_late(order)) && !wallet.is_too_late(&paid));
    // An order for a turn that is far away still ends with its stamp.
    let far = wallet.trade(None, coin, buy(10), 5_000);
    wallet.has_seen(ends + 1);
    assert!(wallet.is_too_late(&far) && wallet.is_too_late(&paid));
}

#[test]
fn the_networks_own_money_is_called_threads() {
    assert_eq!((threads(1u64), threads(0i64), test_threads(100)),
        ("1 thread".to_string(), "0 threads".to_string(), "100 test threads".to_string()));
    assert_eq!((threads::read("35 threads"), threads::read("7"), threads::read("some")), (Some(35), Some(7), None));

    // Alice pays bob one, hides forty for herself, and makes a coin.
    let (alice, bob) = (Mint::new(1_000), KeyPair::new().pubkey());
    let (seed, key) = (alice.seed(), alice.keypair());
    let keys = ReceiverKeys::from_keypair(&key);
    let mut ledger = alice.create_entries();
    let before = serialize(&ledger).unwrap();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    acc.process_transaction(Transaction::new(&key, bob, 1, seed)).unwrap();
    let (coin, note) = CoinNote::new(&keys.address(), 40).unwrap();
    acc.process_hidden_deposit(HiddenDeposit::with_note(&key, &coin, Some(note), seed)).unwrap();
    let made = Transaction::new_coin(&key, 7, seed);
    let id = short(&made.sig);
    acc.process_transaction(made).unwrap();
    record(acc, &mut ledger);

    // Whoever reads it reads threads, with the keys or without. The coin isn't called that.
    let (a, b) = (short(&alice.pubkey()), short(&bob));
    let told = explain(&ledger, &seed).join("\n");
    for line in &[
        format!("{} starts with all the money, 1000 threads", a),
        format!("{} pays {} 1 thread\n", a, b),
        format!("{} turns 40 threads into a hidden coin", a),
        format!("{} makes a new coin, {}, and has all 7 of it", a, id),
    ] {
        assert!(told.contains(line), "{:?} is missing in\n{}", line, told);
    }
    let hers = explain_to_owner(&ledger, &seed, &alice.pubkey(), &keys).join("\n");
    assert!(hers.contains("you hide 40 threads. everyone can see that"), "{}", hers);
    // These are only words. The ledger has none of them in it, and what it had stays as it was.
    let bytes = serialize(&ledger).unwrap();
    assert!(bytes.windows(6).all(|part| part != b"thread"));
    assert_eq!(serialize(&ledger[..2].to_vec()).unwrap(), before);

    // The page for strangers says it too, and that it is worth nothing.
    let folder = std::env::temp_dir().join(format!("loomi-threads-{}", std::process::id()));
    let door = SocketAddr::from(([127, 0, 0, 1], 4_001));
    let card = Home::create(&folder, door).unwrap().card().clone();
    let paper = Invitation::open_with_price(&key, 1_000, vec![card], 2).unwrap().with_gift(100).unwrap();
    let page = guide(&door, &paper);
    assert!(page.contains("the money in here is called threads, and it is worth nothing"), "{}", page);
    assert!(page.contains("get 100 test threads."), "{}", page);
    fs::remove_dir_all(&folder).unwrap();
}

/// The same bytes with another date in them. A text has its length in front.
fn with_date(bytes: &[u8], old: &str, new: &str) -> Vec<u8> {
    let (old, new) = (serialize(old).unwrap(), serialize(new).unwrap());
    let place = bytes.windows(old.len()).position(|part| part == &old[..]).expect("the date is in there");
    [&bytes[..place], &new, &bytes[place + old.len()..]].concat()
}

/// The library that reads dates stops the whole thread at this one.
const DATE_THAT_BREAKS: &str = "+262143-12-31T23:59:59-23:59";
/// It reads this one, and writes it longer than it was.
const SHORT_DATE: &str = "2014-1-4T8:9:1Z";

/// One machine that is on by itself, and a wallet that can ask it something.
fn alone_on(road: Arc<dyn Road>, others: &[SocketAddr]) -> (Node, Wallet) {
    let (mint, key) = (Mint::new(1_000), Mint::new(10));
    let stakes: HashMap<_, _> = vec![(key.pubkey(), 10)].into_iter().collect();
    let machine = Machine::new(key.keypair(), &mint.create_entries(), &mint.seed(), &stakes, 50).unwrap();
    let clock = Clock::new(SystemTime::now(), Duration::from_millis(200));
    let node = Node::start_open_on(machine, road, others, clock).unwrap();
    let wallet = Wallet::new(mint.keypair(), mint.seed(), stakes, &[node.addr()]).unwrap();
    (node, wallet)
}

#[test]
fn a_date_in_a_message_cannot_stop_a_machine() {
    let key = KeyPair::new();
    let date = "2014-11-14T08:09:10Z";
    let noon = Utc.ymd(2014, 11, 14).and_hms(8, 9, 10);
    let event = Event::new_timestamp(&key, noon);
    let plan = Plan::new_future_payment(noon, 3, key.pubkey());
    let (events, plans) = (serialize(&event).unwrap(), serialize(&plan).unwrap());
    let wrong = [
        DATE_THAT_BREAKS, SHORT_DATE, "", "noon", "2014-11-14T08:09:10+00:00", "2014-11-14t08:09:10z",
        "2014-11-14 08:09:10Z", "2014-02-30T08:09:10Z", "2014-11-14T24:00:00Z", "2014-11-14T08:09:60Z",
        "2014-11-14T08:09:10.000Z", "2014-11-14T08:09:10.5Z", "1969-12-31T23:59:59Z", "+2014-11-14T08:09:10Z",
        "+10000-01-01T00:00:00Z", "-0014-11-14T08:09:10Z", "2014-11-14T08:09:+1Z", "2014-11-14T08:09:1\u{e9}Z",
    ];
    for text in &wrong {
        assert!(deserialize::<Event>(&with_date(&events, date, text)).is_err(), "{:?} was taken", text);
        assert!(deserialize::<Plan>(&with_date(&plans, date, text)).is_err(), "{:?} was taken", text);
    }
    // What was written before stays as it was, to the last byte, because signatures are over it.
    for nanos in &[0, 5_000_000, 5_000, 5, 999_999_999] {
        let exact = noon.with_nanosecond(*nanos).unwrap();
        let bytes = serialize(&Event::new_timestamp(&key, exact)).unwrap();
        with_date(&bytes, &exact.to_rfc3339_opts(SecondsFormat::AutoSi, true), date);
        let read: Event = deserialize(&bytes).unwrap();
        assert!(read.verify() && read == Event::new_timestamp(&key, exact));
    }

    // A stranger sends one of those to a machine that runs. Nobody signed it, and it doesn't matter.
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
    let (node, wallet) = alone_on(Arc::new(socket), &[]);
    let (bank, patience) = (wallet.pubkey(), Duration::from_secs(10));
    assert_eq!(wallet.balance_of(&bank, patience), Some(1_000));
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    let message = serialize(&Message::Event(event)).unwrap();
    stranger.send_to(&with_date(&message, date, DATE_THAT_BREAKS), node.addr()).unwrap();
    assert_eq!(wallet.balance_of(&bank, patience), Some(1_000), "it doesn't listen any more");
    node.stop();
}

#[test]
fn a_turn_with_a_short_date_is_not_cut_past_its_end() {
    let noon = Utc.ymd(2014, 11, 14).and_hms(8, 9, 10);
    let entry = create_entry(&Hash::default(), 5, vec![Event::new_timestamp(&KeyPair::new(), noon)]);
    let data = pack(&[entry.clone()]);
    assert_eq!(unpack(&data), Some(vec![entry]));
    assert_eq!(unpack(&with_date(&data, "2014-11-14T08:09:10Z", SHORT_DATE)), None);
}

/// A road that breaks whoever listens, or whoever sends.
struct Fragile {
    socket: UdpSocket,
    breaks_sender: bool,
}

const BREAKS: &[u8] = b"this one breaks you";

impl Road for Fragile {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> std::io::Result<usize> {
        assert!(!self.breaks_sender, "this is only a test");
        self.socket.send_to(packet, to)
    }

    fn recv_from(&self, buffer: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        let (len, from) = self.socket.recv_from(buffer)?;
        assert!(&buffer[..len] != BREAKS, "this is only a test");
        Ok((len, from))
    }

    fn has_more(&self) -> bool {
        false
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
    }
}

#[test]
fn a_machine_that_went_deaf_notices_and_listens_again() {
    let fragile = |breaks_sender| {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
        Arc::new(Fragile { socket, breaks_sender })
    };
    let (node, wallet) = alone_on(fragile(false), &[]);
    let (bank, patience) = (wallet.pubkey(), Duration::from_secs(10));
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    for _ in 0..3 {
        stranger.send_to(BREAKS, node.addr()).unwrap();
        assert_eq!(wallet.balance_of(&bank, patience), Some(1_000), "it doesn't listen any more");
    }
    // Its owner hears of it, once, and nobody is blamed.
    let told = node.take_findings();
    assert_eq!(told.len(), 1);
    let told = finding::explain(&told[0].0, &told[0].1);
    assert!(told.contains("the part of it that listens broke"), "{}", told);
    assert!(node.is_running());
    node.stop();

    // If what breaks is more than that, whoever started it can see it.
    let (node, _) = alone_on(fragile(true), &[stranger.local_addr().unwrap()]);
    let start = Instant::now();
    while node.is_running() {
        assert!(start.elapsed() < Duration::from_secs(20), "it should have stopped");
        sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_old_piece_makes_no_work_before_its_signature_is_checked() {
    // A turn that would follow this entry, with something different in it each time.
    let mut count = 0;
    let mut piece = |key: &KeyPair, number: u64, after: Hash| {
        count += 1;
        let turn = Turn::new(key, number, after, vec![next_tick(&after, 50 + count)]);
        Message::Piece(turn.cut(key).unwrap().remove(0))
    };
    let (bank, stranger) = (KeyPair::new(), KeyPair::new());

    // Everything is settled here. So nothing that leaves the history long before can count any more.
    let (network, mints) = open_with_stakes(&bank, &[1_000]);
    let mut alone = network.machine(mints[0].keypair()).unwrap();
    (0..60).for_each(|turn| drop(alone.take_turn(turn)));
    assert!(alone.certain().unwrap().slot >= 60);
    let ids: Vec<Hash> = alone.history()[2..].iter().map(|entry| entry.id).collect();
    for id in &ids[..45] {
        alone.receive(piece(&stranger, 60, *id), 60);
        alone.receive(piece(&mints[0].keypair(), 60, *id), 60);
    }
    assert_eq!(alone.sides(), (0, 0));

    // Here the other half is off, so nothing is settled, and it has to look at other branches.
    let (network, mints) = open_with_stakes(&bank, &[1_000, 1_000]);
    let mut half = network.machine(mints[0].keypair()).unwrap();
    (0..60).for_each(|turn| drop(half.take_turn(turn)));
    assert!(half.certain().is_none());
    let ends: Vec<Hash> = half.history()[2..].iter().map(|entry| entry.id).collect();
    for id in &ends[..40] {
        half.receive(piece(&stranger, 60, *id), 60);
    }
    assert_eq!(half.sides(), (0, 0), "nobody with a stake signed those");

    // The other one can put up a stake and lie. Then it gets a little work done in each turn, and no more.
    let other = mints[1].keypair();
    for now in 60..100 {
        for id in &ends[..40] {
            half.receive(piece(&other, now, *id), now);
        }
        let (kept, worked_out) = half.sides();
        assert!(kept <= 64 && worked_out <= 4 * (now as usize - 59), "{} kept, {} worked out", kept, worked_out);
    }
    // It isn't refused altogether, because this is how the other half would come back.
    assert!(half.sides().1 > 0);
    half.take_turn(100);
}

#[test]
fn a_made_up_proof_about_the_last_turn_of_all_stops_nobody() {
    let (bank, liar) = (KeyPair::new(), KeyPair::new());
    let (network, mints) = open_with_stakes(&bank, &[1_000, 1_000]);
    let mut machine = network.machine(mints[0].keypair()).unwrap();
    machine.take_turn(0);
    let last = |n| {
        let entry = next_tick(&network.seed, n);
        Turn::new(&liar, u64::max_value(), network.seed, vec![entry]).cut(&liar).unwrap().remove(0)
    };
    let stories = TwoStories::from_turns(liar.pubkey(), &last(1).signed(), &last(2).signed()).unwrap();
    machine.receive(Message::Caught(stories), 1);
    machine.receive(Message::Piece(last(1)), 1);
    assert!(machine.caught().is_empty());
}

#[test]
fn a_liar_with_impossible_stakes_cannot_stop_a_wallet() {
    let bank = Mint::new(10);
    let (network, mints) = open_with_stakes(&bank.keypair(), &[1_000]);
    let mut machine = network.machine(mints[0].keypair()).unwrap();
    (0..35).for_each(|turn| drop(machine.take_turn(turn)));
    let good = machine.statement(&bank.pubkey()).unwrap();

    // The wallet knows the opening, and what it asks about happened long after. So it reads what came between. The first
    // one that it asks shows it a turn in which somebody puts up more money than there is, three times. Nobody
    // voted for that, but the wallet only sees that when it has read all of it.
    let (key, last) = (KeyPair::new(), network.opening[1].id);
    let mut events: Vec<Event> = (0..3).map(|n| {
        Event::Transaction(Transaction::new_stake(&key, i64::max_value() - n, network.seed))
    }).collect();
    events.push(Event::Transaction(Transaction::new_stake_withdrawal(&key, 1, network.seed)));
    assert!(events.iter().all(Event::verify));
    let num_hashes = network.hashes_per_turn;
    let entry = Entry { num_hashes, id: next_hash(&last, num_hashes, &events), events };
    let votes = vec![SignedVote { slot: 1, id: entry.id, ..good.votes[0].clone() }];
    let page = Page { after: last, entries: vec![entry], votes };
    let liar = answer_with(move |message| match message {
        Message::Read(None) => vec![Message::Page(page.clone())],
        _ => vec![],
    });
    let honest = answer_with(move |message| machine.receive(message, 35));

    let mut wallet = Wallet::new(bank.keypair(), network.seed, network.stakes(), &[liar, honest]).unwrap();
    wallet.learn(&network);
    assert_eq!(wallet.balance_of(&bank.pubkey(), Duration::from_secs(20)), Some(10_000));
    assert_eq!((wallet.lies(&liar), wallet.lies(&honest)), (1, 0));
}

/// Do this, and say false if it broke.
fn survives<F: FnOnce()>(work: F) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_ok()
}

/// What kind of message this is, as it is written. An event has its own kind after that.
fn kinds_of(bytes: &[u8]) -> (u8, u8) {
    let is_event = bytes[0] == 0 || bytes[0] == 15;
    (bytes[0], if is_event { bytes[4] } else { 0 })
}

/// Four machines with a stake, and a bank that has all the money.
struct Crowd4 {
    network: Network,
    bank: Mint,
    mints: Vec<Mint>,
    machines: Vec<Machine>,
}

/// Good events of every kind, and good messages of every kind. All of one kind are in one list.
type Good = (Vec<Event>, Vec<Vec<Vec<u8>>>);

impl Crowd4 {
    /// They live through the turns before `now`.
    fn new(now: u64) -> Self {
        let (bank, mints) = (Mint::new(1), (0..4).map(|_| Mint::new(1)).collect::<Vec<_>>());
        let stakes: HashMap<_, _> = mints.iter().map(|mint| (mint.pubkey(), 1_000)).collect();
        let network = Network::open_with_stakes(&bank.keypair(), 100_000, &stakes, 0, 10, 40).with_rules(VERSION);
        let mut machines: Vec<Machine> =
            mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
        (0..now).for_each(|turn| live_through(&mut machines, &[0, 1, 2, 3], turn));
        Crowd4 { network, bank, mints, machines }
    }

    /// They write something of every kind down, and answer questions about it. This takes two turns.
    fn say_everything(&mut self, on: &[usize], now: u64) -> Good {
        let bank = self.bank.keypair();
        let stamps = Stamps::with_period(&self.network.seed, &self.network.stakes(), 10);
        let vote = self.machines[0].certain().unwrap().clone();
        let events = every_event(&bank, &stamps, now, &vote);
        for i in on {
            self.machines[*i].submit_all(events.clone());
        }
        (now..now + 2).for_each(|turn| live_through(&mut self.machines, on, turn));
        let address = SocketAddr::from(([127, 0, 0, 1], 9));
        let cards = self.mints.iter().map(|mint| Card { key: mint.pubkey(), address }).collect();
        let paper = Invitation::new(self.network.clone(), Duration::from_secs(1), cards).to_bytes();
        let hashes = self.network.hashes_per_turn;
        let made = every_message(&self.machines[0], &bank, address, &events, paper, now + 2, hashes);
        let mut messages: HashMap<(u8, u8), Vec<Vec<u8>>> = HashMap::new();
        for message in made {
            let bytes = serialize(&message).unwrap();
            assert_eq!(deserialize::<Message>(&bytes).unwrap(), message);
            messages.entry(kinds_of(&bytes)).or_default().push(bytes);
        }
        let mut messages: Vec<_> = messages.into_iter().collect();
        messages.sort_by_key(|(kinds, _)| *kinds);
        (events, messages.into_iter().map(|(_, all)| all).collect())
    }
}

/// The number that all the breaking comes from, and how many messages to break. The dice always fall the same way for the
/// same number. With LOOMI_BREAKS="7 100000" it tries others, and more of them.
fn how_to_break(count: usize) -> (u64, usize) {
    let said = std::env::var("LOOMI_BREAKS").unwrap_or_default();
    let mut said = said.split(' ').filter_map(|number| number.parse().ok());
    (said.next().unwrap_or(1), said.next().map_or(count, |count| count as usize))
}

#[test]
fn thousands_of_broken_messages_stop_no_machine() {
    let mut crowd = Crowd4::new(12);
    let (mut events, mut messages) = crowd.say_everything(&[0, 1, 2, 3], 12);
    // There are 24 kinds of messages, and 15 kinds of events.
    let missing = |all: u8, kinds: HashSet<u8>| (0..all).filter(|kind| !kinds.contains(kind)).collect::<Vec<_>>();
    let kinds: Vec<(u8, u8)> = messages.iter().map(|all| kinds_of(&all[0])).collect();
    assert_eq!(missing(24, kinds.iter().map(|(kind, _)| *kind).collect()), Vec::<u8>::new());
    let of_events = kinds.iter().filter(|(kind, _)| *kind == 0);
    assert_eq!(missing(15, of_events.map(|(_, event)| *event).collect()), Vec::<u8>::new());
    let written = crowd.machines[0].history().iter().flat_map(|entry| &entry.events);
    let written = written.filter(|event| events.contains(event)).count();
    assert!(written > 28, "only {} of {} are in the ledger", written, events.len());
    let (number, count) = how_to_break(30_000);
    let mut breaker = Breaker::new(number);
    let address = SocketAddr::from(([127, 0, 0, 1], 10));
    let mut turn = 13;
    let mut around = crowd.machines[0].neighbours(address, &[SocketAddr::from(([127, 0, 0, 1], 9))], turn);

    // The fourth machine has a stake like the others. It is off, and somebody has its key.
    let mallory = crowd.mints[3].keypair();
    let (keys, honest) = ([crowd.bank.keypair(), crowd.mints[3].keypair()], [0, 1, 2]);
    let (mut readable, mut broke) = (0, vec![]);
    let before = crowd.machines[0].history().len();
    for n in 0..count {
        let (one, other) = (breaker.pick(&messages), breaker.pick(&messages));
        let (one, other) = (breaker.pick(one), breaker.pick(other));
        let bytes = breaker.change(one, other);
        let (to, signer) = (breaker.below(3) as usize, breaker.below(3) as usize);
        let is_fine = survives(|| if let Ok(message) = deserialize::<Message>(&bytes) {
            readable += 1;
            let message = match keys.get(signer) {
                Some(key) => solana::breaker::sign_again(message, key),
                None => message,
            };
            around.receive(message.clone(), address, turn);
            crowd.machines[to].receive(message, turn);
        });
        if !is_fine {
            broke.push((n, kinds_of(one)));
        }
        if n % 500 != 0 {
            continue;
        }
        // Time goes by. If it is mallory's turn, she writes a few, with events in them that nobody meant like that.
        turn += 1;
        if crowd.machines[0].leader(turn) == mallory.pubkey() {
            let last = crowd.machines[0].history().last().unwrap().id;
            for _ in 0..10 {
                let changed: Vec<Event> = (0..40).filter_map(|_| {
                    let (one, other) = (breaker.pick(&events), breaker.pick(&events));
                    breaker.change_event(one, other, &keys[0]).filter(Event::verify)
                }).take(3).collect();
                let written = Turn::with_events(&mallory, turn, last, changed, crowd.network.hashes_per_turn);
                for piece in written.cut(&mallory).unwrap() {
                    for i in &honest {
                        let piece = Message::Piece(piece.clone());
                        if !survives(|| drop(crowd.machines[*i].receive(piece, turn))) {
                            broke.push((n, (99, *i as u8)));
                        }
                    }
                }
            }
        }
        // Payments run out after a while. So make new ones that are still in time.
        let is_fine = survives(|| if turn % 8 == 0 {
            let good = crowd.say_everything(&honest, turn);
            events = good.0;
            messages = good.1;
            turn += 1;
        } else {
            live_through(&mut crowd.machines, &honest, turn);
        });
        if !is_fine {
            broke.push((n, (100, 0)));
            break;
        }
    }
    assert!(broke.is_empty(), "{} broke something: {:?}", broke.len(), &broke[..broke.len().min(20)]);
    assert!(readable > count / 6, "only {} could be read at all", readable);

    let Crowd4 { network, bank, mut machines, .. } = crowd;
    let new = machines[0].history()[before..].iter().map(|entry| entry.events.len()).sum::<usize>();
    println!("{} broken, {} could be read, {} checks, {} findings, {} caught, {} new things in the ledger", count, readable,
        machines[0].checks(), machines[0].take_findings().len(), machines[0].caught().len(), new);

    // The three are still a network. They settle a payment, and have the same history and the same balances.
    let dave = KeyPair::new().pubkey();
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), 10);
    let paid = Transaction::new(&bank.keypair(), dave, 11, stamps.make(turn + 1));
    hand_to_all(&mut machines, &honest, paid);
    (turn + 1..turn + 25).for_each(|turn| live_through(&mut machines, &honest, turn));
    let certain = machines[0].certain().unwrap().slot;
    assert!(certain > turn + 15, "it is turn {}, and only {} are settled", turn + 24, certain);
    for machine in &machines[..3] {
        assert!(machine.history() == machines[0].history());
        assert_eq!((machine.balance(&dave), machine.hidden_total()), (11, machines[0].hidden_total()));
    }
}

#[test]
fn hundreds_of_broken_answers_stop_no_wallet() {
    let mut crowd = Crowd4::new(12);
    let (events, messages) = crowd.say_everything(&[0, 1, 2, 3], 12);
    (14..18).for_each(|turn| live_through(&mut crowd.machines, &[0, 1, 2, 3], turn));
    let Crowd4 { network, bank, mints, machines, .. } = crowd;
    let in_ledger = |event: &&Event| machines[0].history().iter().any(|entry| entry.events.contains(event));
    let paid = events.iter().rfind(in_ledger).unwrap().clone();
    let (has, hidden) = (machines[0].balance(&bank.pubkey()), machines[0].hidden_total());

    // Whatever somebody asks the first one, it gives the right answer, sixty times, and each time something is wrong
    // with it. Now and then it says something else altogether. It has a stake, and signs votes. The second one is honest.
    let mut machines = machines.into_iter();
    let (mut first, mut honest) = (machines.next().unwrap(), machines.next().unwrap());
    let (mut breaker, key) = (Breaker::new(how_to_break(0).0), mints[0].keypair());
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let liar = socket.local_addr().unwrap();
    spawn(move || {
        let mut buffer = vec![0; 65_536];
        while let Ok((len, from)) = socket.recv_from(&mut buffer) {
            let answers = first.receive(deserialize(&buffer[..len]).unwrap(), 18);
            for (answer, n) in answers.iter().flat_map(|answer| (0..60).map(move |n| (serialize(answer).unwrap(), n))) {
                let other = breaker.pick(&messages);
                let other = breaker.pick(other);
                let bytes = if n % 10 == 0 { breaker.change(other, &answer) } else { breaker.change(&answer, other) };
                let bytes = match deserialize::<Message>(&bytes) {
                    Ok(Message::Statement(mut statement)) if n % 2 == 0 => {
                        statement.votes = statement.votes.iter().map(|vote| vote.pledge(&key)).collect();
                        serialize(&Message::Statement(statement)).unwrap()
                    }
                    _ => bytes,
                };
                let _ = socket.send_to(&bytes, from);
            }
        }
    });
    let honest = answer_with(move |message| honest.receive(message, 18));

    let mut wallet = Wallet::new(bank.keypair(), network.seed, network.stakes(), &[liar, honest]).unwrap();
    wallet.learn(&network);
    let patience = Duration::from_secs(20);
    for n in 0..24 {
        match n % 4 {
            0 => assert_eq!(wallet.balance_of(&bank.pubkey(), patience), Some(has)),
            1 => assert_eq!(wallet.prove(&paid, patience).unwrap().receipt.event, paid),
            2 => assert_eq!(wallet.read_slot(&Signature::default(), 1, patience), Some(Value::Number(0))),
            _ => {
                let (purse, books) = wallet.with_books(&network.opening, network.hashes_per_turn, patience).unwrap();
                assert_eq!((books.hidden_total, books.get_balance(&bank.pubkey())), (hidden, Some(has)));
                assert!(purse.total() > 0);
            }
        }
    }
    assert!(wallet.lies(&liar) > 100 && wallet.lies(&honest) == 0, "{} lies", wallet.lies(&liar));
}

#[test]
fn broken_packets_do_not_cut_anybody_s_line() {
    let addrs = [SocketAddr::from(([127, 0, 0, 1], 1)), SocketAddr::from(([127, 0, 0, 1], 2))];
    let (network, start) = (hash(b"a network"), Instant::now());
    let (ann, ben) = (KeyPair::new(), KeyPair::new());
    let mut machine = Lines::new(Me::new(&ann, &network));

    // Ben calls, by hand. So he has every kind of packet, and can put anything into a letter.
    let packet = |kind: u8, parts: &[&[u8]]| [&[kind][..], b"loo", &parts.concat()].concat();
    let (call, first) = noise::Call::new(&Me::new(&ben, &network));
    let mut good = vec![packet(1, &[&[7; 8], &[0; 32], &first])];
    let token = machine.receive(&good[0], addrs[1], start).0.remove(0).0;
    good.push(packet(1, &[&[7; 8], &token[12..], &first]));
    let second = machine.receive(&good[1], addrs[1], start).0.remove(0).0;
    let (mut line, who, third) = call.finish(&second[20..]).unwrap();
    assert_eq!(who, Some(ann.pubkey()));
    good.push(packet(4, &[&second[12..20], &third]));
    assert_eq!(machine.receive(&good[2], addrs[1], start).0.len(), 1);
    good.extend(vec![token, second.clone()]);

    // Letters say how long they are, and long ones come in parts. This is one short one, and two of three parts.
    let short = [&5u32.to_le_bytes()[..], b"hello", &[0; 100]].concat();
    let part = |index: u8| {
        let head = [&[255; 4][..], &1u32.to_le_bytes(), &3_000u32.to_le_bytes(), &[3, index]].concat();
        [&head[..], &[9; 1_000]].concat()
    };
    let inside = vec![short.clone(), part(0), part(1)];
    let mut breaker = Breaker::new(how_to_break(0).0);
    let (mut broke, mut heard) = (vec![], 0);
    for n in 0..20_000u64 {
        let now = start + Duration::from_millis(n);
        let (one, other) = (breaker.pick(&inside), breaker.pick(&inside));
        let bytes = if n % 2 == 0 {
            packet(5, &[&second[12..20], &line.lock(&breaker.change(one, other))])
        } else {
            let (one, other) = (breaker.pick(&good), breaker.pick(&good));
            breaker.change(one, other)
        };
        if !survives(|| {
            heard += machine.receive(&bytes, addrs[1], now).1.map_or(0, |_| 1);
            machine.look_after(now);
        }) {
            broke.push(n);
        }
    }
    assert!(broke.is_empty(), "{} broke it: {:?}", broke.len(), &broke[..broke.len().min(20)]);
    assert!(heard > 1_000, "only {} letters came through", heard);
    // The line still works.
    let letter = packet(5, &[&second[12..20], &line.lock(&short)]);
    let heard = machine.receive(&letter, addrs[1], start + Duration::from_secs(20)).1;
    assert_eq!(heard, Some((b"hello".to_vec(), Sender::Machine(ben.pubkey()))));
}

#[test]
fn broken_invitations_and_old_requests_stop_nobody() {
    // Whoever wants to join asks one machine for the invitation, and that one can send anything.
    let mut breaker = Breaker::new(how_to_break(0).0);
    let (bank, mint, address) = (Mint::new(10_000), Mint::new(1), SocketAddr::from(([127, 0, 0, 1], 9)));
    let cards = vec![Card { key: mint.pubkey(), address }];
    let invitation = Invitation::open_with_stakes(&bank.keypair(), 1_000, cards, 1, 100, 1).unwrap().with_gift(9).unwrap();
    let (paper, name) = (invitation.to_bytes(), invitation.name());
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let liar = socket.local_addr().unwrap();
    let wire = Wire::locked(socket, Me::new(&mint.keypair(), &network_of(&invitation)));
    let whole = paper.clone();
    // A machine only has 256 lines for strangers from one computer, so don't ask more often than that.
    let papers: Vec<Vec<u8>> = (0..200).map(|_| breaker.change(&paper, &paper)).filter(|broken| *broken != whole).collect();
    let count = papers.len();
    spawn(move || {
        let (mut buffer, mut left) = (vec![0; 65_536], papers);
        loop {
            // An error is that this was only a part of the call.
            if let Ok((_, from, _)) = wire.receive(&mut buffer) {
                let paper = left.pop().unwrap_or_else(|| paper.clone());
                wire.answer(&serialize(&Message::Paper(paper)).unwrap(), from).unwrap();
            }
        }
    });
    let mut refused = 0;
    for n in 0..count {
        // With something behind it that nobody reads, it is still the right one. Its name shows that.
        match Invitation::ask(liar, &name, Duration::from_secs(10)) {
            Ok(found) => assert_eq!(found, invitation, "number {}", n),
            Err(ref err) => {
                assert!(err.kind() == ErrorKind::InvalidData, "number {}: {}", n, err);
                refused += 1;
            }
        }
    }
    assert!(refused > count * 3 / 4, "{} of {} were refused", refused, count);
    assert_eq!(Invitation::ask(liar, &name, Duration::from_secs(10)).unwrap(), invitation);

    // The server from 2018 reads messages of its own.
    let (seed, me) = (bank.seed(), bank.pubkey());
    let dated = Transaction::new_on_date(&bank.keypair(), mint.pubkey(), Utc::now(), 1, seed);
    let good: Vec<Vec<u8>> = vec![
        Request::Transaction(Transaction::new(&bank.keypair(), mint.pubkey(), 1, seed)),
        Request::Transaction(dated),
        Request::GetBalance { key: me },
        Request::GetId { is_last: true },
        Request::GetAccepted { sigs: vec![Signature::default(); 6] },
    ].iter().map(|request| serialize(request).unwrap()).collect();
    let mut server = AccountantSkel::new(Accountant::new(&bank, None), sink());
    for _ in 0..5_000 {
        let (one, other) = (breaker.pick(&good), breaker.pick(&good));
        let mut request = deserialize(&breaker.change(one, other)).ok();
        if let Some(Request::Transaction(ref mut tr)) = request {
            tr.from = me;
            tr.sign(&bank.keypair());
        }
        request.map(|request| server.process_request(request));
    }
    assert!(server.acc.get_balance(&me).unwrap() >= 0);
}

fn network_of(invitation: &Invitation) -> Hash {
    invitation.network.opening[1].id
}

/// The most that fits into one packet.
const PACKET: usize = 65_507;

/// Somebody reads the whole ledger from this machine, page by page. How long is the longest message?
fn longest_page(machine: &Machine, network: &Network) -> usize {
    let (mut end, mut longest) = (None, 0);
    while end != Some(network.opening[1].id) {
        let page = machine.page(end).expect("there is a page before this one");
        end = Some(page.after);
        longest = longest.max(serialize(&Message::Page(page)).unwrap().len());
    }
    longest
}

/// Eight hidden coins of this key, and a private payment with one of them that makes so many new ones.
fn pay_many(key: &KeyPair, stamps: &Stamps, turn: u64, count: usize) -> (Vec<Event>, Event) {
    let keys = ReceiverKeys::from_keypair(key);
    let made: Vec<_> = (0..RING_SIZE).map(|_| CoinNote::new(&keys.address(), 5).unwrap()).collect();
    let hidden = made.iter().map(|(coin, note)| {
        Event::HiddenDeposit(HiddenDeposit::with_note(key, coin, Some(*note), stamps.make(turn)))
    }).collect();
    let ring: Vec<_> = made.iter().map(|(coin, note)| (note.to, coin.commitment())).collect();
    let own = made[0].1.open(&keys, &made[0].0.commitment()).unwrap().0;
    let to: Vec<_> = (0..count).map(|i| (keys.address(), if i == 0 { 5 } else { 0 })).collect();
    let last_id = stamps.make(turn);
    let payment = RingPayment::new(&[(own, ring)], &to, &last_id).unwrap();
    (hidden, Event::RingPayment { payment, last_id })
}

#[test]
fn nobody_can_write_a_turn_that_a_wallet_cannot_read() {
    let bank = KeyPair::new();
    let (network, mints) = open_with_stakes(&bank, &[1_000; 4]);
    let network = network.with_rules(VERSION);
    let mut machines: Vec<Machine> =
        mints.iter().map(|mint| network.machine(mint.keypair()).unwrap()).collect();
    let (all, stamps) = ([0, 1, 2, 3], Stamps::with_period(&network.seed, &network.stakes(), 10));
    let is_there = |machine: &Machine, event: &Event| {
        machine.history().iter().any(|entry| entry.events.contains(event))
    };

    // Anybody can make a private payment with many new coins. This one is good, and it just fits into a packet. But
    // on a page of the ledger there are votes too.
    let (hidden, long) = pay_many(&bank, &stamps, 0, 81);
    let size = serialize(&Message::Event(long.clone())).unwrap().len();
    assert!(long.verify() && size < PACKET && size > PACKET - 1_000, "{} bytes", size);
    machines.iter_mut().for_each(|machine| drop(machine.submit_all(hidden.clone())));
    (0..4).for_each(|turn| live_through(&mut machines, &all, turn));
    assert!(hidden.iter().all(|event| is_there(&machines[0], event)));
    machines.iter_mut().for_each(|machine| drop(machine.receive(Message::Event(long.clone()), 4)));
    for turn in 4..8 {
        live_through(&mut machines, &all, turn);
        // The newest page has the votes on it, so look at each while it is the newest.
        let longest = longest_page(&machines[0], &network);
        assert!(longest <= PACKET, "a page is {} bytes long, and nobody can send that", longest);
    }
    assert!(!is_there(&machines[0], &long));
    assert!(machines[0].submit(long).is_none());

    // The fourth machine belongs to mallory. She writes a turn that is much too long, with good payments in it.
    let mallory = mints[3].keypair();
    let honest = [0, 1, 2];
    let hers = (8..).find(|turn| machines[0].leader(*turn) == mallory.pubkey()).unwrap();
    (8..hers).for_each(|turn| live_through(&mut machines, &honest, turn));
    let pay = |tokens: i64| Event::Transaction(Transaction::new(&bank, mallory.pubkey(), tokens, stamps.make(hers)));
    let events: Vec<Event> = (0..700).map(|_| pay(1)).collect();
    let last = machines[0].history().last().unwrap().id;
    let turn = Turn::with_events(&mallory, hers, last, events, network.hashes_per_turn);
    for piece in turn.cut(&mallory).unwrap() {
        for i in &honest {
            machines[*i].receive(Message::Piece(piece.clone()), hers);
        }
    }
    (hers + 1..hers + 12).for_each(|turn| live_through(&mut machines, &honest, turn));
    let longest = longest_page(&machines[0], &network);
    assert!(longest <= PACKET, "a page is {} bytes long, and nobody can send that", longest);
    assert_eq!(machines[0].balance(&mallory.pubkey()), 0);

    // The honest ones still fill their turns as far as they always did, and all of them take that.
    // These need four turns, and mallory is off. Turns are drawn by chance, so take nine where the honest ones have enough.
    let hers_of_nine = |now: &u64| (*now..now + 9).filter(|turn| machines[0].leader(*turn) == mallory.pubkey()).count();
    let now = (hers + 12..).find(|now| hers_of_nine(now) <= 4).unwrap();
    (hers + 12..now).for_each(|turn| live_through(&mut machines, &honest, turn));
    let dave = KeyPair::new().pubkey();
    // The clock of the first machine still says the turn before. If a new period begins now, it would refuse as too early
    // what was signed in this one. That happened when this began in turn 20.
    let crowd: Vec<Event> = (0..1_000).map(|_| {
        Event::Transaction(Transaction::new(&bank, dave, 1, stamps.make(now - 1)))
    }).collect();
    assert_eq!(machines[0].submit_all(crowd.clone()).len(), 1_000);
    for i in 1..3 {
        machines[i].receive(Message::Events(crowd.clone()), now);
    }
    (now..now + 9).for_each(|turn| live_through(&mut machines, &honest, turn));
    let fullest = machines[0].history().iter().map(packed::size).max().unwrap();
    assert!(fullest > 57_000 && longest_page(&machines[0], &network) <= PACKET, "{} bytes in a turn", fullest);
    for i in &honest {
        assert_eq!(machines[*i].balance(&dave), 1_000);
        assert!(machines[*i].history() == machines[0].history());
        assert!(machines[*i].certain().unwrap().slot > now + 5);
    }

    // A network from before that may have a long turn. It can still be read and checked, with the rules that it had.
    let with_long_turn = |version| {
        let mut history = network.clone().with_rules(version).opening;
        let events: Vec<Event> = (0..700).map(|_| {
            Event::Transaction(Transaction::new(&bank, dave, 1, stamps.make(0)))
        }).collect();
        history.push(create_entry(&history[1].id, 0, events));
        history
    };
    let (old, new) = (with_long_turn(SHORT_TURNS - 1), with_long_turn(SHORT_TURNS));
    let replay = |history: &[Entry]| Accountant::replay(history, &network.seed, None).map(|acc| acc.get_balance(&dave));
    assert_eq!((replay(&old), replay(&new)), (Ok(Some(700)), Err(AccountingError::TooLong)));
    let checked = |history: &[Entry]| SecondBooks::count(history, &network.stakes()).problems.len();
    assert_eq!((checked(&old), checked(&new), checked(machines[0].history())), (0, 1, 0));
}

#[test]
fn a_network_goes_on_settling_payments_under_twenty_thousand_broken_messages() {
    let demo = Command::new(env!("CARGO_BIN_EXE_broken-demo")).output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    assert!(demo.status.success(), "{}\n{}", text, String::from_utf8_lossy(&demo.stderr));
    let mut rest = &text[..];
    for line in &[
        "now mallory and two strangers begin",
        "payment 1, in the open: settled",
        "payment 4, in private: settled",
        "a new wallet asked mallory first",
        "asked ann, and got the right answer",
        "payment 12, in private: settled",
        "a strange date: ",
        "a piece of an old turn: ",
        "impossible stakes for a wallet: ",
        "too long for a page: ",
        "all four machines are still on, and no part of them broke",
        "all five machines have the same",
        "eve paid exactly that",
        "no thread is missing or made up",
        "now she has none",
        "so every wallet can read all of it",
        "what this doesn't show",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    // Each of the old troubles was really sent, and there were as many broken messages as it says.
    let after = |start: &str| -> usize {
        let words = text.split(start).nth(1).unwrap().split_whitespace().next().unwrap();
        words.parse().unwrap()
    };
    for what in &["a strange date: ", "a piece of an old turn: ", "impossible stakes for a wallet: ", "too long for a page: "] {
        assert!(after(what) > 0, "{}", what);
    }
    assert!(after("that was ") >= 20_000 && after("the four machines read ") > 10_000, "{}", text);
}

#[test]
fn one_liar_cannot_tell_an_owner_that_there_is_a_router() {
    let mint = Mint::new(100);
    let stakes = vec![(mint.pubkey(), 1)].into_iter().collect();
    let machine = Machine::new(mint.keypair(), &mint.create_entries(), &mint.seed(), &stakes, 10).unwrap();
    let at = |ip: [u8; 4], port: u16| SocketAddr::from((ip, port));
    let near = |port| at([127, 0, 0, 1], port);
    let start = |given: &[SocketAddr]| {
        let mut list = machine.neighbours(near(1), given, 0);
        assert_eq!(list.take_turn(1).len(), given.len());
        list
    };
    let answers = |list: &mut solana::neighbours::Neighbours, from, seen, now| {
        list.be_seen(&near(from), now, || machine.card(seen, now)).len()
    };

    // One of three says the same wrong thing again and again. It gets a card for that, and nobody hears of it.
    let mut list = start(&[near(2), near(3), near(4)]);
    for now in 1..40 {
        assert_eq!(answers(&mut list, 2, at([8, 8, 8, now as u8 % 3], 231), now), 1);
    }
    assert_eq!(list.take_news(), vec![]);
    // Nobody can be at these, so there isn't even a card.
    for wrong in vec![at([8, 8, 8, 8], 0), at([0, 0, 68, 9], 15_978), at([224, 0, 0, 1], 5), at([255, 255, 255, 255], 5)] {
        assert_eq!(answers(&mut list, 3, wrong, 41), 0, "{}", wrong);
    }

    // Two that see the same computer are enough, also if the router has another door for each.
    assert_eq!(answers(&mut list, 3, at([9, 9, 9, 9], 700), 42), 1);
    assert_eq!(list.take_news(), vec![]);
    assert_eq!(answers(&mut list, 4, at([9, 9, 9, 9], 800), 42), 1);
    assert_eq!(list.take_news(), vec![News::Outside { address: at([9, 9, 9, 9], 800) }]);

    // Whoever knows only one other has nobody else to ask.
    let mut list = start(&[near(2)]);
    assert_eq!(answers(&mut list, 2, at([9, 9, 9, 9], 700), 2), 1);
    assert_eq!(list.take_news(), vec![News::Outside { address: at([9, 9, 9, 9], 700) }]);
}

#[test]
fn real_machines_on_disk_come_through_the_same_flood_and_two_crashes() {
    let demo = Command::new(env!("CARGO_BIN_EXE_broken-demo")).arg("programs").output().unwrap();
    let text = String::from_utf8(demo.stdout).unwrap();
    assert!(demo.status.success(), "{}\n{}", text, String::from_utf8_lossy(&demo.stderr));
    let mut rest = &text[..];
    for line in &[
        "a program of its own, with its own folder",
        "now mallory and two strangers begin",
        "payment 1, in the open: settled",
        "cat's machine is killed",
        "cat's machine is started again",
        "all of them are right",
        "dan's machine is killed",
        "dan's machine is started again",
        "all of them are right",
        "all four machines are still on, and no part of them broke",
        "all five are killed",
        "yes: every ledger can be read",
        "yes: every machine has the same history",
        "yes: nothing that was settled ever went away again",
        "yes: no payment and no hidden coin was used twice",
        "yes: all the money adds up",
        "yes: every wallet has what the ledger says",
        "eve paid exactly that",
        "what this doesn't show",
    ] {
        let place = rest.find(line);
        let place = place.unwrap_or_else(|| panic!("{:?} is missing in\n{}", line, text));
        rest = &rest[place + line.len()..];
    }
    // Dan can come back before that or after it.
    assert!(text.contains("payment 12, in private: settled") && !text.contains("no, this isn't true"), "{}", text);
}

#[test]
fn names_that_only_look_the_same_get_a_warning() {
    let maker = KeyPair::new();
    let mut book = CoinBook::default();
    let mut make = |name: &str, ticker: &str, n: u8| {
        let name = CoinName::new(name, ticker).unwrap();
        let made = CoinAction::CreateNamed { supply: 10, name };
        assert!(book.apply(&maker.pubkey(), &Signature::clone_from_slice(&[n; 64]), &made));
    };
    for (n, (name, ticker)) in [("BOAT CLUB", "BOAT"), ("B0AT CLUB", "SHIP"), ("Bill", "BILL"), ("BiII", "PAY"),
        ("Modern Art", "MART"), ("modem art", "ART"), ("Sun", "SUN"), ("Moon", "MOON")].iter().enumerate() {
        make(name, ticker, n as u8 + 1);
    }
    let warned = |i: usize| coin_finder::warn(&book, &book.made()[i]);
    for (i, label) in ["SHIP-2", "BOAT-1", "PAY-4", "BILL-3", "ART-6", "MART-5"].iter().enumerate() {
        let warning = warned(i).expect("a warning");
        assert!(warning.contains(&format!("don't mix it up with {}. ", label)), "{}", warning);
    }
    // Others are left in peace, or nobody would read these any more.
    assert_eq!((warned(6), warned(7)), (None, None));
}
