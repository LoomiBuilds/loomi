//! A shop opens on a network of five machines. People buy things there, one parcel never comes,
//! and the members vote on what the shop does with its earnings. Run it with
//! `cargo run --bin shop-demo`. It takes a minute or two, and makes new keys every time.
//!
//! The rules are two programs in the ledger, see `shop` and `members`. The people only have
//! wallets, which talk to the machines over UDP, on this computer's own local connection. No
//! goods are sent anywhere, of course. That part is made up.

extern crate chrono;
extern crate solana;

use chrono::prelude::*;
use solana::accountant::Accountant;
use solana::entry::Entry;
use solana::event::Event;
use solana::explorer::explain;
use solana::machine::Machine;
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::program::Value;
use solana::program_book::ProgramId;
use solana::program_text;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use solana::{members, shop};
use std::collections::HashMap;
use std::net::UdpSocket;
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;

/// The two entries before the first turn.
const OPENING: usize = 2;

/// How long to wait for something that should happen, and for something that shouldn't.
const PATIENCE: Duration = Duration::from_secs(120);
const NOT_LONG: Duration = Duration::from_secs(4);

const BREAD: i64 = 1;
const HONEY: i64 = 2;
const DAY: i64 = 24 * 60 * 60;

fn give_up() -> ! {
    println!("\nthis took too long, so something went wrong. i stop here.");
    exit(1);
}

fn found<T>(thing: Option<T>) -> T {
    thing.unwrap_or_else(|| give_up())
}

/// Print this once there is proof that the event was written down.
fn done(wallet: &Wallet, event: &Event, what: &str) {
    found(wallet.prove(event, PATIENCE));
    println!("  {}.", what);
}

/// Print this if nobody can prove the event.
fn refused(wallet: &Wallet, event: &Event, what: &str) {
    if wallet.prove(event, NOT_LONG).is_some() {
        println!("  {}. it went through, and that should be impossible. i stop here.", what);
        exit(1);
    }
    println!("  {}. nobody could prove it, so it didn't happen.", what);
}

fn number(value: Option<Value>) -> i64 {
    match found(value) {
        Value::Number(number) => number,
        other => panic!("{:?} isn't a number", other),
    }
}

/// Buy one of an item. Returns the number of the order, which the wallet looks up with proof.
fn buy(shop_id: ProgramId, wallet: &Wallet, name: &str, item: i64, price: i64) -> i64 {
    let event = wallet.call(shop_id, price, shop::order(item));
    found(wallet.prove(&event, PATIENCE));
    let place = shop::newest_order_of(wallet.pubkey());
    let order = number(wallet.recall(&shop_id, place, PATIENCE));
    let what = if item == BREAD { "bread" } else { "honey" };
    println!("  {} buys {} for {}. it is order {}.", name, what, price, order);
    order
}

fn print_till(shop_id: ProgramId, wallet: &Wallet) {
    let holds = found(wallet.held_by(&shop_id, PATIENCE));
    let earned = number(wallet.read_slot(&shop_id, shop::EARNED, PATIENCE));
    println!("the shop holds {}. {} of it is earned, and {} is set aside for open orders.",
        holds, earned, holds as i64 - earned);
}

/// The part of its history that a machine has seen more than two thirds of the stake vote for.
fn decided(machine: &Machine) -> &[Entry] {
    machine
        .decided()
        .and_then(|vote| {
            let entries = machine.history().get(..OPENING + vote.slot as usize)?;
            Some(entries).filter(|entries| entries[entries.len() - 1].id == vote.id)
        })
        .unwrap_or(&[])
}

/// Shorten what the explorer says to one line for each event, and two where a program made
/// another one do something. The steps of programs are left out.
fn shorten(lines: &[String]) -> Vec<String> {
    let mut short = vec![];
    let mut heading = "";
    let mut rest = lines.iter().peekable();
    while let Some(line) = rest.next() {
        if !line.starts_with(' ') {
            heading = line;
            continue;
        }
        let mut details = vec![];
        while rest.peek().map_or(false, |next| next.starts_with("    ")) {
            details.push(rest.next().unwrap().trim());
        }
        let is_call = line.contains(" calls the program ");
        if !is_call || details.is_empty() {
            short.push(format!("{} {}", heading, line.trim()));
        }
        if is_call || line.contains(" publishes ") {
            // The first detail says what it means.
            short.extend(details.first().map(|detail| format!("{} {}", heading, detail)));
            let more = details.iter().skip(1).filter(|detail| detail.starts_with("the shop spends"));
            short.extend(more.map(|detail| format!("{} {}", heading, detail)));
        }
    }
    short
}

fn main() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());

    println!("five machines start, and take turns writing one ledger. all of them check it.");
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

    let open = |key| Wallet::new(key, seed, stakes.clone(), &addrs).unwrap();
    let new_wallet = || open(KeyPair::new());
    let (alice, bob, carol, kate) = (new_wallet(), new_wallet(), new_wallet(), new_wallet());
    let (baker, bank) = (KeyPair::new().pubkey(), open(mint.keypair()));
    println!("alice, bob and carol have a wallet, and no copy of the ledger. a wallet only \
        believes what more than two thirds of the machines voted for. each step below is printed \
        when there is proof of it.");
    let customers = [("alice", &alice), ("bob", &bob), ("carol", &carol)];
    let gifts: Vec<Event> = customers.iter().map(|who| bank.pay(who.1.pubkey(), 100)).collect();
    for (gift, (name, _)) in gifts.iter().zip(&customers) {
        done(&bank, gift, &format!("the bank pays {} 100", name));
    }
    let tell_time = |day: i64| {
        let time = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0).timestamp() + day * DAY;
        let event = Event::new_timestamp(&mint.keypair(), Utc.timestamp(time, 0));
        bank.hand_in(&event);
        done(&bank, &event, &format!("the bank tells the ledger that it is {}",
            Utc.timestamp(time, 0).format("%B %-d").to_string().to_lowercase()));
    };
    tell_time(0);

    println!("\nkate opens a shop. its rules are a program, and she can't change them later.");
    let text = shop::text(&kate.pubkey(), 3 * DAY);
    let code = program_text::parse_long(&text).unwrap();
    let published = found(kate.publish_long(&code, PATIENCE));
    let shop_id = published.get_signature().unwrap();
    println!("  she publishes it. it has {} steps, so it went into the ledger in parts.", code.len());
    println!("this is the part that gives a buyer their money back:");
    let start = text.find("money-back:\n").unwrap();
    let end = text.find("close:\n").unwrap();
    text[start..end].trim().lines().for_each(|line| println!("    {}", line.trim()));

    println!("\nthe shop should belong to its customers. kate makes 100 shares and hands them out.");
    let made = kate.make_coin(100);
    let share = made.get_signature().unwrap();
    done(&kate, &made, "kate makes a coin, and there are 100 of it");
    let hand_out = [("alice", &alice, 40), ("bob", &bob, 35), ("carol", &carol, 25)];
    let sent: Vec<Event> = hand_out.iter()
        .map(|(_, wallet, amount)| kate.send_coin(share, wallet.pubkey(), *amount))
        .collect();
    for (event, (name, _, amount)) in sent.iter().zip(&hand_out) {
        done(&kate, event, &format!("{} gets {}", name, amount));
    }
    let text = members::text(&shop_id, &share, 100, 7 * DAY);
    let code = program_text::parse_long(&text).unwrap();
    let published = found(kate.publish_long(&code, PATIENCE));
    let vote_id = published.get_signature().unwrap();
    println!("  she publishes a second program, where people vote with their shares.");
    let given = kate.call(shop_id, 0, shop::belong_to(vote_id));
    done(&kate, &given, "from now on only that program can spend what the shop earns");

    println!("\nkate fills the shelves, and the first people come in.");
    let shelves = [
        kate.call(shop_id, 0, shop::stock(BREAD, 5, 10)),
        kate.call(shop_id, 0, shop::stock(HONEY, 30, 2)),
    ];
    done(&kate, &shelves[0], "there are 10 loaves of bread for 5 each");
    done(&kate, &shelves[1], "there are 2 jars of honey for 30 each");
    let alices = buy(shop_id, &alice, "alice", HONEY, 30);
    let bobs = buy(shop_id, &bob, "bob", BREAD, 5);
    let carols = buy(shop_id, &carol, "carol", HONEY, 30);
    print_till(shop_id, &carol);
    let came = [
        alice.call(shop_id, 0, shop::arrived(alices)),
        bob.call(shop_id, 0, shop::arrived(bobs)),
    ];
    done(&alice, &came[0], "alice says that her honey arrived");
    done(&bob, &came[1], "bob says that his bread arrived");
    print_till(shop_id, &carol);

    println!("\ntwo people try something that is against the rules.");
    let money_back = carol.call(shop_id, 0, shop::money_back(carols));
    refused(&carol, &money_back, "carol asks for her money back at once");
    let grab = kate.call(shop_id, 0, shop::spend(kate.pubkey(), 35));
    refused(&kate, &grab, "kate tries to take the earnings");

    println!("\nmachine 5 is switched off. the other four go on.");
    let off = nodes.pop().unwrap().stop();
    println!("carol's honey never comes. nobody waits for three real days here. the clock in the \
        ledger is what counts, and the bank is trusted with it.");
    tell_time(3);
    // The same request as before. It was only too early.
    done(&carol, &money_back, "carol asks again, and now the shop has to pay");
    let has = found(carol.balance_of(&carol.pubkey(), PATIENCE));
    println!("  carol has {} again.", has);

    println!("\nthe members decide about the earnings. alice wants to pay the baker.");
    let joined = [
        alice.call_with_coins(vote_id, 0, (share, 40), vec![]),
        bob.call_with_coins(vote_id, 0, (share, 35), vec![]),
    ];
    done(&alice, &joined[0], "alice puts her 40 shares into the vote");
    done(&bob, &joined[1], "bob puts in his 35");
    let proposed = alice.call(vote_id, 0, members::propose(baker, 20));
    found(alice.prove(&proposed, PATIENCE));
    let place = members::newest_proposal_of(alice.pubkey());
    let proposal = number(bob.recall(&vote_id, place, PATIENCE));
    println!("  alice makes proposal {}: the shop pays the baker 20.", proposal);
    done(&alice, &alice.call(vote_id, 0, members::yes(proposal)), "alice says yes");
    let yes = number(bob.recall(&vote_id, members::yes_for(proposal), PATIENCE));
    let bakers = found(bob.balance_of(&baker, PATIENCE));
    println!("  {} of 100 shares have said yes, and the baker has {}.", yes, bakers);
    let last = bob.call(vote_id, 0, members::yes(proposal));
    found(bob.prove(&last, PATIENCE));
    let bakers = found(bob.balance_of(&baker, PATIENCE));
    println!("  bob says yes with 35. the baker has {}. that was more than half, so the vote made \
        the shop pay.", bakers);
    print_till(shop_id, &bob);

    println!("\nmachine 5 is switched on again.");
    let before = off.history().len();
    let socket = UdpSocket::bind(addrs[MACHINES - 1]).unwrap();
    nodes.push(Node::start(off, socket, &addrs, clock).unwrap());
    let start = Instant::now();
    let has_last = |machine: &Machine| {
        decided(machine).iter().any(|entry| entry.events.contains(&last))
    };
    while !nodes.iter().all(|node| node.look(&has_last)) {
        if start.elapsed() > PATIENCE {
            give_up();
        }
        sleep(Duration::from_millis(50));
    }
    let now = nodes[MACHINES - 1].look(|machine| machine.history().len());
    println!("it asks the others for the {} turns it missed, and checks them. it has all of it now.",
        now - before);

    println!("\nsomebody without a key reads the whole ledger. the explorer knows the two programs \
        by their steps, so it can say what the numbers in them mean. the names are only put in \
        here, to make it easier to follow.");
    let visitor = Visitor::new(stakes.clone(), &addrs).unwrap();
    while visitor.find(&last.seal()).is_none() {
        if start.elapsed() > PATIENCE {
            give_up();
        }
    }
    let history = found(visitor.whole_history(&opening, HASHES_PER_TURN, PATIENCE));
    let people = vec![
        ("alice", alice.pubkey()),
        ("bob", bob.pubkey()),
        ("carol", carol.pubkey()),
        ("kate", kate.pubkey()),
        ("the baker", baker),
        ("the bank", mint.pubkey()),
    ];
    let mut names: Vec<(String, &str)> =
        people.iter().map(|&(name, ref key)| (short(key), name)).collect();
    names.extend(vec![(short(&shop_id), "corner"), (short(&vote_id), "vote")]);
    names.push((short(&share), "shares"));
    // Only this program's shop sells anything here, so the items can have names too.
    names.extend(vec![("item 1".to_string(), "bread"), ("item 2".to_string(), "honey")]);
    for line in shorten(&explain(&history, &seed)) {
        let line = names.iter().fold(line, |line, (key, name)| line.replace(&key[..], name));
        println!("  {}", line);
    }

    println!("\nall five are switched off, and their ledgers are laid side by side.");
    let machines: Vec<Machine> = nodes.into_iter().map(|node| node.stop()).collect();
    // One may have heard the last votes a moment before another.
    let shared = machines.iter().map(|machine| decided(machine).len()).min().unwrap();
    let history = &decided(&machines[0])[..shared];
    for (i, machine) in machines.iter().enumerate() {
        let copy = &decided(machine)[..shared];
        assert!(copy == history, "machine {} has a different history", i + 1);
        // Check everything again, from nothing but this machine's own copy.
        let acc = Accountant::replay(copy, &seed, None).expect("the ledger doesn't add up");
        let held = acc.programs.get(&shop_id).unwrap().held;
        let money: Vec<_> = people.iter()
            .map(|(name, key)| format!("{} {}", name, acc.get_balance(key).unwrap_or(0)))
            .collect();
        println!("  machine {} says: {}, the shop {}", i + 1, money.join(", "), held);
        let total = acc.balances.values().sum::<i64>() + held;
        assert_eq!(total, mint.tokens, "money appeared or was lost");
    }
    println!("all five have the same {} turns. that is {} in all, the same as at the start.",
        shared - OPENING, mint.tokens);
    println!("\nwhat this can't do: the ledger never sees a parcel. carol could have said that \
        nothing came while eating the honey, and the shop would have had to pay.");
}

/// The explorer shows the first four bytes of a key or a signature.
fn short(bytes: &[u8]) -> String {
    bytes[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}
