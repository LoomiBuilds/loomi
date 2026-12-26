//! People pay each other in private on a network of five machines. Then the same ledger is read
//! twice: by a stranger, and by the people in it. Run it with `cargo run --bin private-demo`.
//! It takes a minute or two, and makes new keys every time.
//!
//! The machines talk over UDP, on this computer's own local connection. The wallets and the
//! stranger have no copy of the ledger. They ask the machines for it and check what they get.

extern crate solana;

use solana::accountant::Accountant;
use solana::event::Event;
use solana::machine::Machine;
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::ring_payment::RING_SIZE;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::two_views::explain_to_stranger;
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// How much each person hides. Alice, Bob and Carol come first. The others only live here, but
/// without them there would be nobody to hide among.
const HIDDEN: [u64; RING_SIZE] = [60, 20, 30, 25, 40, 35, 15, 45];

/// The stories print the first four bytes of a key.
fn short(key: &PublicKey) -> String {
    key[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn give_up(why: &str) -> ! {
    println!("\n{}, so something went wrong. i stop here.", why);
    exit(1);
}

/// Wait until everyone in `wallets` has seen proof that this was written down.
fn prove(wallets: &[&Wallet], event: &Event, what: &str) {
    if wallets.iter().any(|wallet| wallet.prove(event, PATIENCE).is_none()) {
        give_up("this took too long");
    }
    println!("  {}. there is proof that it was written down.", what);
}

/// The lines of a story, by the turn that they are about.
fn by_turn(story: Vec<String>) -> Vec<(String, Vec<String>)> {
    let mut turns: Vec<(String, Vec<String>)> = vec![];
    for line in story {
        if !line.starts_with(' ') {
            turns.push((line, vec![]));
        } else if let Some(turn) = turns.last_mut() {
            turn.1.push(line.trim().to_string());
        }
    }
    turns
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

    let open = |key| Wallet::new(key, seed, stakes.clone(), &addrs).unwrap();
    let bank = open(mint.keypair());
    let people: Vec<Wallet> = HIDDEN.iter().map(|_| open(KeyPair::new())).collect();
    let (alice, bob, carol) = (&people[0], &people[1], &people[2]);
    let mut names = vec!["alice".to_string(), "bob".to_string(), "carol".to_string()];
    names.extend((1..RING_SIZE - 2).map(|number| format!("neighbour {}", number)));
    let keys: Vec<String> = people.iter().map(|who| short(&who.pubkey())).collect();
    let with_names = |line: &str| {
        let pairs = keys.iter().zip(&names);
        pairs.fold(line.to_string(), |line, (key, name)| line.replace(key, name))
    };
    let purse = |wallet: &Wallet| {
        let purse = wallet.purse(&opening, HASHES_PER_TURN, PATIENCE);
        purse.unwrap_or_else(|| give_up("nobody showed the whole ledger"))
    };

    println!("\nthe bank pays eight people, and each of them hides some of it. everyone sees this.");
    let paid: Vec<Event> = people.iter().map(|who| bank.pay(who.pubkey(), 60)).collect();
    if paid.iter().any(|event| bank.prove(event, PATIENCE).is_none()) {
        give_up("this took too long");
    }
    println!("  the bank pays each of them 60. there is proof that it was all written down.");
    for ((who, tokens), name) in people.iter().zip(&HIDDEN).zip(&names) {
        prove(&[who], &who.hide(*tokens), &format!("{} hides {}", name, tokens));
    }

    println!("\nnow the secret part. this program knows the amounts, but the ledger doesn't say.");
    let old_purse = purse(alice);
    let first = alice.pay_hidden(&old_purse, &bob.hidden_address(), 12);
    let first = first.unwrap_or_else(|| give_up("alice couldn't pay"));
    prove(&[alice, bob], &first, "alice pays bob 12");
    let second = bob.pay_hidden(&purse(bob), &carol.hidden_address(), 15);
    let second = second.unwrap_or_else(|| give_up("bob couldn't pay"));
    prove(&[bob, carol], &second, "bob pays carol 15");
    let taken = carol.unhide(&purse(carol), carol.pubkey(), 10);
    let taken = taken.unwrap_or_else(|| give_up("carol couldn't take it out"));
    prove(&[carol], &taken, "carol takes 10 out of hiding");

    println!("\nsomeone copies carol's request, and makes it 100 instead of 10.");
    let mut forged = taken.clone();
    if let Event::RingPayment { ref mut payment, .. } = forged {
        payment.payout.as_mut().expect("she took something out").tokens = 100;
    }
    for (number, node) in (1..).zip(&nodes) {
        if node.submit(forged.clone()) {
            give_up("a machine took it");
        }
        println!("  machine {}: it isn't honest, and i won't write it down.", number);
    }

    println!("\nalice tries to spend the coin again that she paid bob with.");
    let again = alice.pay_hidden(&old_purse, &carol.hidden_address(), 50);
    let again = again.unwrap_or_else(|| give_up("alice couldn't even try"));
    if alice.prove(&again, Duration::from_secs(5)).is_some() {
        give_up("it went through");
    }
    println!("  each coin leaves a mark when it is spent, and this mark was there already.");
    println!("  nobody could prove it, so it didn't happen.");
    println!("  but she gave something away: the machines saw her coin among two different crowds.");

    println!("\na stranger without any key reads the whole ledger. then alice, bob and carol read the \
        same one, each with their own key.");
    let stranger = Visitor::new(stakes.clone(), &addrs).unwrap();
    // Whoever has seen this proof takes no ledger that ends before it.
    let start = Instant::now();
    while stranger.find(&taken.seal()).is_none() {
        if start.elapsed() > PATIENCE {
            give_up("the stranger found nothing");
        }
    }
    let history = stranger.whole_history(&opening, HASHES_PER_TURN, PATIENCE);
    let history = history.unwrap_or_else(|| give_up("nobody showed the whole ledger"));
    let stories: Vec<_> = people[..3].iter()
        .zip(&names)
        .map(|(who, name)| {
            let story = who.hidden_story(&opening, HASHES_PER_TURN, PATIENCE);
            (name, by_turn(story.unwrap_or_else(|| give_up("nobody showed the whole ledger"))))
        })
        .collect();
    for (turn, lines) in by_turn(explain_to_stranger(&history, &seed)) {
        println!("\n  {}", turn);
        for line in lines {
            println!("    a stranger reads: {}", with_names(&line));
        }
        for (name, story) in &stories {
            for line in story.iter().filter(|other| other.0 == turn).flat_map(|other| &other.1) {
                println!("    {} reads: {}", name, with_names(line));
            }
        }
    }

    println!("\nwhat they have in hiding now, which each can only see for themselves:");
    let totals: Vec<_> = people[..3].iter()
        .zip(&names)
        .map(|(who, name)| format!("{} has {}", name, purse(who).total()))
        .collect();
    println!("  {}.", totals.join(", "));

    // The machines are still writing, so compare up to where the stranger stopped reading.
    let end = history.len();
    let start = Instant::now();
    let agrees = |node: &Node| node.look(|m| m.history().get(..end) == Some(&history[..]));
    while !nodes.iter().all(agrees) {
        if start.elapsed() > PATIENCE {
            give_up("the machines don't agree");
        }
        sleep(Duration::from_millis(100));
    }
    let last_turn = end - opening.len() - 1;
    println!("\nall five machines have the same history, up to turn {}.", last_turn);
    let acc = Accountant::replay(&history, &seed, None).expect("the ledger doesn't add up");
    let public = acc.balances.values().sum::<i64>();
    let total = public + acc.hidden_total as i64;
    assert_eq!(total, mint.tokens, "money appeared or was lost");
    println!("  {} is in public and {} is hidden. that is {} in all, the same as at the start.",
        public, acc.hidden_total, total);

    println!("\nwhat a stranger can still see:");
    println!("  who hides money and who gets some out, when, and how much.");
    println!("  that there was a payment, and when.");
    println!("  eight coins that a spent coin may be, and who hid some of them. that helps to guess.");
    println!("  the most that a payment can be worth.");
    println!("  the machine you hand a payment to can also see where on the network it came from.");
    println!("no expert has checked any of this, so it is something to learn from and not to rely on.");
    nodes.into_iter().for_each(|node| drop(node.stop()));
}
