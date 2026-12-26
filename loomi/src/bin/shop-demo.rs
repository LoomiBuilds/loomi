//! A shop opens on a network of five machines, and it belongs to its customers. Run it with
//! `cargo run --bin shop-demo`. It takes a minute or two, and makes new keys every time.
//!
//! What the shop may do is written in two programs in the ledger, see `shop` and `members`.
//! Every machine runs them and checks what the others wrote. People only have a wallet, and
//! believe nothing that comes without proof.

extern crate chrono;
extern crate solana;

use chrono::prelude::*;
use solana::accountant::Accountant;
use solana::entry::Entry;
use solana::event::Event;
use solana::explorer::{explain, explain_person};
use solana::machine::Machine;
use solana::members;
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::program::Value;
use solana::program_book::ProgramId;
use solana::program_text;
use solana::shop;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;

/// The mint writes two entries before the first turn.
const OPENING: usize = 2;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// How long to wait for something that should not.
const DOUBT: Duration = Duration::from_secs(4);

/// How many seconds an order may take. This is short, so that nobody has to watch for days.
const WAIT: i64 = 20;

/// How many seconds a vote may take.
const PERIOD: i64 = 600;

const BREAD: i64 = 1;
const HONEY: i64 = 2;
const SHARES: i64 = 100;

/// What the program needs to print things with names instead of keys.
#[derive(Default)]
struct Names(Vec<(String, String)>);

impl Names {
    fn add(&mut self, key: &[u8], name: &str) {
        self.0.push((short(key), name.to_string()));
    }

    fn put_into(&self, line: &str) -> String {
        let names = self.0.iter();
        let line = names.fold(line.to_string(), |line, (short, name)| line.replace(short, name));
        // Its name says what it is already.
        line.replace("the shop the shop", "the shop").replace("the program the shop", "the shop")
    }

    fn print(&self, lines: &[String]) {
        lines.iter().for_each(|line| println!("  {}", self.put_into(line)));
    }
}

/// The explorer shows the first four bytes of a key or a signature.
fn short(bytes: &[u8]) -> String {
    bytes[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn give_up() -> ! {
    println!("\nthis took too long, so something went wrong. i stop here.");
    exit(1);
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up())
}

fn number(value: Option<Value>) -> i64 {
    match found(value) {
        Value::Number(number) => number,
        other => panic!("{:?} should be a number", other),
    }
}

/// Wait for proof that this was written down, and stop everything if there is none.
fn done(wallet: &Wallet, event: &Event, what: &str) {
    found(wallet.prove(event, PATIENCE));
    println!("  {}.", what);
}

/// Try something that the rules don't allow, and stop everything if it works.
fn refused(wallet: &Wallet, event: &Event, what: &str) {
    if wallet.prove(event, DOUBT).is_some() {
        println!("  {}. it went through, and that should be impossible. i stop here.", what);
        exit(1);
    }
    println!("  {}. nobody could prove it, so it didn't happen.", what);
}

/// The ledger's clock only knows what the bank tells it. This is the real time.
fn tell_time(bank: &Wallet, mint: &Mint) {
    let time = Event::new_timestamp(&mint.keypair(), Utc::now());
    bank.hand_in(&time);
    found(bank.prove(&time, PATIENCE));
}

fn print_till(wallet: &Wallet, shop: &ProgramId) {
    let held = found(wallet.held_by(shop, PATIENCE)) as i64;
    let earned = number(wallet.read_slot(shop, shop::EARNED, PATIENCE));
    println!("  the shop holds {}. {} of it is earned, and {} is set aside for orders.",
        held, earned, held - earned);
}

fn print_balance(wallet: &Wallet, name: &str, key: &PublicKey) {
    println!("  {} has {}.", name, found(wallet.balance_of(key, PATIENCE)));
}

/// The part of its history that a machine has seen more than two thirds of the stake vote for.
/// Empty if there is none yet, or if it heard votes for something it doesn't have.
fn decided(machine: &Machine) -> &[Entry] {
    machine
        .decided()
        .and_then(|vote| {
            let entries = machine.history().get(..OPENING + vote.slot as usize)?;
            Some(entries).filter(|entries| entries[entries.len() - 1].id == vote.id)
        })
        .unwrap_or(&[])
}

/// Wait until every machine that is on has this in the history that was voted for.
fn everyone_has(nodes: &[Node], event: &Event) {
    let start = Instant::now();
    let has = |machine: &Machine| decided(machine).iter().any(|e| e.events.contains(event));
    while !nodes.iter().all(|node| node.look(&has)) {
        if start.elapsed() > PATIENCE {
            give_up();
        }
        sleep(Duration::from_millis(50));
    }
}

fn main() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());

    println!("five machines start, and take turns writing one ledger.");
    let keys: Vec<KeyPair> = (0..MACHINES).map(|_| KeyPair::new()).collect();
    let stakes: HashMap<PublicKey, i64> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..MACHINES).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let mut nodes = vec![];
    for (key, socket) in keys.into_iter().zip(sockets) {
        let machine = Machine::new(key, &opening, &seed, &stakes, HASHES_PER_TURN).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }

    let open = |key| Wallet::new(key, seed, stakes.clone(), &addrs).expect("no wallet");
    let bank = open(mint.keypair());
    let (keeper, baker) = (open(KeyPair::new()), open(KeyPair::new()));
    let (ann, ben, cat) = (open(KeyPair::new()), open(KeyPair::new()), open(KeyPair::new()));
    let people = [
        ("the bank", bank.pubkey()),
        ("the keeper", keeper.pubkey()),
        ("ann", ann.pubkey()),
        ("ben", ben.pubkey()),
        ("cat", cat.pubkey()),
        ("the baker", baker.pubkey()),
    ];
    let mut names = Names::default();
    people.iter().for_each(|(name, key)| names.add(key, name));
    let gifts: Vec<_> = people[2..5].iter().map(|(_, key)| bank.pay(*key, 100)).collect();
    for (gift, (name, _)) in gifts.iter().zip(&people[2..5]) {
        done(&bank, gift, &format!("the bank pays {} 100", name));
    }

    println!("\nthe keeper opens a shop. its rules are a program in the ledger.");
    let code = program_text::parse_long(&shop::text(&keeper.pubkey(), WAIT)).unwrap();
    let publish = found(keeper.publish_long(&code, PATIENCE));
    let shop_id = publish.get_signature().unwrap();
    names.add(&shop_id, "the shop");
    println!("  the rules of the shop have {} steps, and they are published.", code.len());
    let made = keeper.make_coin(SHARES as u64);
    let share = made.get_signature().unwrap();
    names.add(&share, "shares");
    done(&keeper, &made, &format!("the keeper makes {} shares in the shop", SHARES));
    let text = members::text(&shop_id, &share, SHARES, PERIOD);
    let code = program_text::parse_long(&text).unwrap();
    let publish = found(keeper.publish_long(&code, PATIENCE));
    let members_id = publish.get_signature().unwrap();
    names.add(&members_id, "vote");
    println!("  the rules for voting have {} steps, and they are published.", code.len());
    let belong = keeper.call(shop_id, 0, shop::belong_to(members_id));
    done(&keeper, &belong, "from now on, only a vote can spend what the shop earns");
    let gifts = [("ann", ann.pubkey(), 40), ("ben", ben.pubkey(), 35), ("cat", cat.pubkey(), 25)];
    let sent: Vec<_> = gifts.iter().map(|gift| keeper.send_coin(share, gift.1, gift.2)).collect();
    for (event, gift) in sent.iter().zip(&gifts) {
        done(&keeper, event, &format!("{} gets {} of the shares", gift.0, gift.2));
    }
    let bread = keeper.call(shop_id, 0, shop::stock(BREAD, 5, 3));
    let honey = keeper.call(shop_id, 0, shop::stock(HONEY, 12, 2));
    done(&keeper, &bread, "there are 3 breads for 5 each");
    done(&keeper, &honey, "there are 2 jars of honey for 12 each");

    println!("\nann doesn't take the keeper's word for it. she reads the ledger first. it only \
        says this about a program if every step of it is the way it should be:");
    let visitor = Visitor::new(stakes.clone(), &addrs).unwrap();
    // With proof of the last thing that happened, nobody shows an older ledger than this.
    found(visitor.find(&honey.seal()));
    let history = found(visitor.whole_history(&opening, HASHES_PER_TURN, PATIENCE));
    let lines: Vec<_> = explain(&history, &seed)
        .into_iter()
        .filter(|line| line.contains("this is ") || line.contains("makes a new coin"))
        .map(|line| line.trim().to_string())
        .collect();
    names.print(&lines);

    println!("\nann buys bread.");
    tell_time(&bank, &mint);
    done(&ann, &ann.call(shop_id, 5, shop::order(BREAD)), "ann orders bread for 5");
    print_till(&ann, &shop_id);
    let newest = |wallet: &Wallet| {
        number(wallet.recall(&shop_id, shop::newest_order_of(wallet.pubkey()), PATIENCE))
    };
    let arrived = ann.call(shop_id, 0, shop::arrived(newest(&ann)));
    done(&ann, &arrived, "ann says that her bread came");
    print_till(&ann, &shop_id);

    println!("\nben buys honey, and it never comes.");
    tell_time(&bank, &mint);
    done(&ben, &ben.call(shop_id, 12, shop::order(HONEY)), "ben orders honey for 12");
    let ordered = Instant::now();
    print_balance(&ben, "ben", &ben.pubkey());
    let money_back = ben.call(shop_id, 0, shop::money_back(newest(&ben)));
    refused(&ben, &money_back, "ben asks for his money back right away");
    println!("  he has to give the shop {} seconds.", WAIT);

    println!("\nmachine 5 is switched off. the shop stays open on the other four.");
    let off = nodes.pop().unwrap().stop();
    done(&cat, &cat.call(shop_id, 12, shop::order(HONEY)), "cat orders honey for 12");
    let arrived = cat.call(shop_id, 0, shop::arrived(newest(&cat)));
    done(&cat, &arrived, "cat says that her honey came");
    if let Some(left) = Duration::from_secs(WAIT as u64 + 1).checked_sub(ordered.elapsed()) {
        sleep(left);
    }
    tell_time(&bank, &mint);
    println!("  {} seconds have passed since ben's order.", ordered.elapsed().as_secs());
    // This hands in the same request again. A second one would be refused if a machine still had
    // the first, because an order can only be paid back once.
    done(&ben, &money_back, "ben asks again, and gets his money back");
    print_balance(&ben, "ben", &ben.pubkey());
    print_till(&ben, &shop_id);

    println!("\nmachine 5 is switched on again.");
    let before = off.history().len();
    let knew = off.balance(&cat.pubkey());
    let socket = UdpSocket::bind(addrs[MACHINES - 1]).unwrap();
    nodes.push(Node::start(off, socket, &addrs, clock).unwrap());
    everyone_has(&nodes, &money_back);
    let (after, knows) = nodes[MACHINES - 1]
        .look(|machine| (machine.history().len(), machine.balance(&cat.pubkey())));
    println!("  it had {} turns, and now it has {}. it thought that cat has {}, and now it says {}.",
        before - OPENING, after - OPENING, knew, knows);

    println!("\nwhat happens to the earnings? the keeper has an idea.");
    let take = keeper.call(shop_id, 0, shop::spend(keeper.pubkey(), 17));
    refused(&keeper, &take, "the keeper tries to take 17 for himself");

    println!("\nann has another one: the shop should pay the baker 10. so the members vote.");
    let join = |wallet: &Wallet, amount| {
        wallet.call_with_coins(members_id, 0, (share, amount), vec![])
    };
    let (anns, bens) = (join(&ann, 40), join(&ben, 35));
    done(&ann, &anns, "ann puts in her 40 shares");
    done(&ben, &bens, "ben puts in his 35 shares");
    let propose = ann.call(members_id, 0, members::propose(baker.pubkey(), 10));
    done(&ann, &propose, "ann proposes it");
    let place = members::newest_proposal_of(ann.pubkey());
    let proposal = number(ben.recall(&members_id, place, PATIENCE));
    found(ann.prove(&ann.call(members_id, 0, members::yes(proposal)), PATIENCE));
    let yes = number(ann.recall(&members_id, members::yes_for(proposal), PATIENCE));
    println!("  ann says yes, and {} of {} shares are for it. it takes more than half.", yes, SHARES);
    print_balance(&baker, "the baker", &baker.pubkey());
    let last = ben.call(members_id, 0, members::yes(proposal));
    done(&ben, &last, "ben says yes too, and his vote also makes the shop pay");
    // The baker's wallet has to have seen as much as ben's, or an older answer would be good too.
    found(baker.prove(&last, PATIENCE));
    print_balance(&baker, "the baker", &baker.pubkey());
    print_till(&ben, &shop_id);

    println!("\nanyone can look all of this up. this is what happened to ben:");
    found(visitor.find(&last.seal()));
    let history = found(visitor.whole_history(&opening, HASHES_PER_TURN, PATIENCE));
    names.print(&explain_person(&history, &seed, &ben.pubkey()));

    println!("\nall five are switched off, and their ledgers are laid side by side.");
    everyone_has(&nodes, &last);
    let machines: Vec<Machine> = nodes.into_iter().map(|node| node.stop()).collect();
    // One may have heard the last votes a moment before another.
    let shared = machines.iter().map(|machine| decided(machine).len()).min().unwrap();
    let history = &decided(&machines[0])[..shared];
    assert!(!history.iter().any(|entry| entry.events.contains(&take)), "the keeper took it");
    for (i, machine) in machines.iter().enumerate() {
        let copy = &decided(machine)[..shared];
        assert!(copy == history, "machine {} has a different history", i + 1);
        // Run every program again, from nothing but this machine's own copy.
        let acc = Accountant::replay(copy, &seed, None).expect("the ledger doesn't add up");
        let held = acc.programs.get(&shop_id).expect("the shop is gone").held;
        let money: Vec<_> = people.iter()
            .map(|(name, key)| format!("{} {}", name, acc.get_balance(key).unwrap_or(0)))
            .collect();
        println!("  machine {} says: {}, the shop {}", i + 1, money.join(", "), held);
        let total = acc.balances.values().sum::<i64>() + held;
        assert_eq!(total, mint.tokens, "money appeared or was lost");
    }
    println!("all five have the same {} turns. that is {} in all, the same as at the start.",
        shared - OPENING, mint.tokens);
    println!("\nwhat the rules can't do: the ledger can't see a parcel, so it believes the buyer. \
        someone could get the honey, say that it never came, and keep both. the ledger also only \
        knows the time because the bank tells it.");
}
