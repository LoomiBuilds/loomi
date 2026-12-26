//! Five machines keep one ledger together, also while one of them is off. Run it with
//! `cargo run --bin network-demo`. It takes about half a minute and makes new keys every time.
//!
//! Each machine has its own thread, socket and copy of the ledger. They only talk over UDP, on
//! this computer's own local connection.

extern crate solana;

use solana::accountant::Accountant;
use solana::entry::Entry;
use solana::event::Event;
use solana::explorer::explain;
use solana::hash::Hash;
use solana::machine::Machine;
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::transaction::Transaction;
use std::net::{SocketAddr, UdpSocket};
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

const NAMES: [&str; 5] = ["alice", "bob", "carol", "dave", "the mint"];
const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;

/// The mint writes two entries before the first turn.
const OPENING: usize = 2;

struct Network {
    nodes: Vec<Node>,
    addrs: Vec<SocketAddr>,
    clock: Clock,
    seed: Hash,
    /// The people in `NAMES`, and then the machines.
    people: Vec<PublicKey>,
    machines: Vec<PublicKey>,
    /// How many turns were printed.
    shown: usize,
    /// The turns that the last machine was off for: all from the first up to the second.
    away: (u64, u64),
}

impl Network {
    /// Print each turn when it is decided, until `done` is true for every machine that is on.
    fn run_until<F: Fn(&Machine) -> bool>(&mut self, done: F) {
        let start = Instant::now();
        loop {
            let is_done = self.nodes.iter().all(|node| node.look(&done));
            self.print_turns();
            if is_done {
                return;
            }
            if start.elapsed() > Duration::from_secs(120) {
                println!("\nthis took too long, so something went wrong. i stop here.");
                exit(1);
            }
            sleep(Duration::from_millis(50));
        }
    }

    /// The turns that the first machine has heard enough votes for since the last time.
    fn print_turns(&mut self) {
        let from = OPENING + self.shown;
        let entries = self.nodes[0].look(|machine| {
            let entries = decided(machine).get(from - 1..).unwrap_or(&[]);
            entries.to_vec()
        });
        for pair in entries.windows(2) {
            let turn = self.shown as u64;
            let leader = self.nodes[0].look(|machine| machine.leader(turn));
            let leader = self.machines.iter().position(|key| *key == leader).unwrap();
            let is_off = leader == MACHINES - 1 && turn >= self.away.0 && turn < self.away.1;
            let what = if is_off {
                "is off, so this turn is skipped".to_string()
            } else if pair[1].events.is_empty() {
                "nothing to write down".to_string()
            } else {
                // The explorer checks the entry too. Its first line is only a heading.
                let lines = explain(&pair[1..], &pair[0].id);
                let lines: Vec<_> = lines[1..].iter().map(|line| self.with_names(line)).collect();
                lines.join(", ")
            };
            println!("  turn {}, machine {}: {}", turn, leader + 1, what);
            self.shown += 1;
        }
    }

    /// The explorer shows the first four bytes of a key. Put the name there.
    fn with_names(&self, line: &str) -> String {
        let known = NAMES.iter().zip(&self.people);
        known.fold(line.trim().to_string(), |line, (name, key)| {
            let short: String = key[..4].iter().map(|byte| format!("{:02x}", byte)).collect();
            line.replace(&short, name)
        })
    }

    /// Hand a payment to one machine. That one tells the others.
    fn hand_in(&self, number: usize, payment: &Event, what: &str) {
        println!("  {}. machine {} is told.", what, number);
        assert!(self.nodes[number - 1].submit(payment.clone()), "the machine refused it");
    }

    fn print_money(&self) {
        for (i, node) in self.nodes.iter().enumerate() {
            println!("  {}", node.look(|machine| self.money(i, |key| machine.balance(key))));
        }
    }

    fn money<F: Fn(&PublicKey) -> i64>(&self, index: usize, balance: F) -> String {
        let people = NAMES.iter().zip(&self.people);
        let money = people.map(|(name, key)| format!("{} {}", name, balance(key)));
        let money: Vec<_> = money.collect();
        format!("machine {} says: {}", index + 1, money.join(", "))
    }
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

fn has(entries: &[Entry], event: &Event) -> bool {
    entries.iter().any(|entry| entry.events.contains(event))
}

fn have_all(machine: &Machine, events: &[Event]) -> bool {
    let entries = decided(machine);
    events.iter().all(|event| has(entries, event))
}

fn main() {
    let mint = Mint::new(1_000);
    let seed = mint.seed();
    let keys: Vec<KeyPair> = NAMES[..4].iter().map(|_| KeyPair::new()).collect();
    let (alice, bob, carol, dave) = (&keys[0], &keys[1], &keys[2], &keys[3]);
    let pay = |from: &KeyPair, to: &KeyPair, tokens| {
        Event::Transaction(Transaction::new(from, to.pubkey(), tokens, seed))
    };

    println!("five machines start. each has its own copy of the ledger, and the same say in it.");
    let machine_keys: Vec<KeyPair> = (0..MACHINES).map(|_| KeyPair::new()).collect();
    let machines: Vec<PublicKey> = machine_keys.iter().map(|key| key.pubkey()).collect();
    let stakes = machines.iter().map(|key| (*key, 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..MACHINES).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let mut nodes = vec![];
    for (key, socket) in machine_keys.into_iter().zip(sockets) {
        let opening = mint.create_entries();
        let machine = Machine::new(key, &opening, &seed, &stakes, HASHES_PER_TURN).unwrap();
        println!("  machine {} listens on {}", nodes.len() + 1, addrs[nodes.len()]);
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }
    let mut people: Vec<PublicKey> = keys.iter().map(|key| key.pubkey()).collect();
    people.push(mint.pubkey());
    let mut network = Network {
        nodes,
        addrs,
        clock,
        seed,
        people,
        machines,
        shown: 0,
        away: (0, 0),
    };

    println!("\nthe mint has all the money, and gives everyone some.");
    let gifts: Vec<Event> = keys.iter().map(|key| pay(&mint.keypair(), key, 100)).collect();
    for (i, gift) in gifts.iter().enumerate() {
        network.hand_in(i + 1, gift, &format!("the mint pays {} 100", NAMES[i]));
    }
    println!("they take turns writing. a turn is shown here when more than two thirds voted for it.");
    network.run_until(|machine| have_all(machine, &gifts));
    network.print_money();

    println!("\nbob has 100. he tries to spend 80 of it twice, at two different machines.");
    let (one, two) = (pay(bob, carol, 80), pay(bob, dave, 80));
    network.hand_in(2, &one, "bob pays carol 80");
    network.hand_in(4, &two, "bob pays dave 80");
    network.run_until(|machine| has(decided(machine), &one) || has(decided(machine), &two));
    let carol_got_it = network.nodes[0].look(|machine| has(decided(machine), &one));
    println!("only one could be written down. {} got the money, and every machine agrees:",
        if carol_got_it { "carol" } else { "dave" });
    network.print_money();

    println!("\nmachine 5 is switched off.");
    let off = network.nodes.pop().unwrap().stop();
    let left = network.clock.turn().unwrap() + 1;
    network.away = (left, u64::max_value());
    let missed: Vec<Event> = vec![pay(alice, carol, 30), pay(carol, dave, 15)];
    network.hand_in(1, &missed[0], "alice pays carol 30");
    network.hand_in(3, &missed[1], "carol pays dave 15");
    // Go on for ten turns, and until one was machine 5's, so that the others had to get past it.
    let gap = (left..).find(|turn| off.leader(*turn) == network.machines[MACHINES - 1]).unwrap();
    let until = OPENING + gap.max(left + 9) as usize + 1;
    network.run_until(|machine| have_all(machine, &missed) && decided(machine).len() > until);
    println!("the other four went on without it.");
    network.print_money();
    println!("machine 5 is still off, and doesn't know about any of this:");
    println!("  {}", network.money(MACHINES - 1, |key| off.balance(key)));

    println!("\nmachine 5 is switched on again.");
    let before = off.history().len();
    let start = Instant::now();
    let socket = UdpSocket::bind(network.addrs[MACHINES - 1]).unwrap();
    network.away.1 = network.clock.turn().unwrap();
    network.nodes.push(Node::start(off, socket, &network.addrs, network.clock).unwrap());
    network.run_until(|machine| have_all(machine, &missed));
    let now = network.nodes[MACHINES - 1].look(|machine| machine.history().len());
    println!("it asked the others for what it missed, and checked it. it had {} turns and now it \
        has {}. that took {:.1} seconds.",
        before - OPENING, now - OPENING, start.elapsed().as_millis() as f64 / 1000.0);
    println!("it can take payments again too.");
    let last = vec![pay(dave, alice, 5)];
    network.hand_in(5, &last[0], "dave pays alice 5");
    network.run_until(|machine| have_all(machine, &last));

    println!("\nall five are switched off, and their ledgers are laid side by side.");
    let nodes = network.nodes.split_off(0);
    let machines: Vec<Machine> = nodes.into_iter().map(|node| node.stop()).collect();
    // One may have heard the last votes a moment before another.
    let shared = machines.iter().map(|machine| decided(machine).len()).min().unwrap();
    let history = &decided(&machines[0])[..shared];
    for (i, machine) in machines.iter().enumerate() {
        let copy = &decided(machine)[..shared];
        assert!(copy == history, "machine {} has a different history", i + 1);
        // Work out the balances again, from nothing but this machine's own copy.
        let acc = Accountant::replay(copy, &network.seed, None).expect("the ledger doesn't add up");
        println!("  {}", network.money(i, |key| acc.get_balance(key).unwrap_or(0)));
        assert_eq!(acc.balances.values().sum::<i64>(), mint.tokens, "money appeared or was lost");
    }
    println!("all five have the same {} turns and the same balances. that is {} in all, the same \
        as at the start.", shared - OPENING, mint.tokens);
}
