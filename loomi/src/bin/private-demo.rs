//! People pay each other in private on a network of five machines. Then the same ledger is read
//! by a stranger, and by each of them. Run it with `cargo run --bin private-demo`. It takes a
//! minute or two, and makes new keys every time.
//!
//! The machines check that no money is made up and no coin is spent twice. In a secret payment
//! they see neither the amounts nor who is in it. That is done with Pedersen commitments, range proofs,
//! one-time addresses and ring signatures, as in Monero. No expert has reviewed any of it.

extern crate bincode;
extern crate solana;

use bincode::serialize;
use solana::accountant::Accountant;
use solana::commitment::Commitment;
use solana::entry::Entry;
use solana::event::Event;
use solana::machine::Machine;
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::purse::Purse;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::stranger::Stranger;
use solana::two_views::explain_to_stranger;
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::process::exit;
use std::thread::{scope, sleep};
use std::time::{Duration, Instant, SystemTime};

const NAMES: [&str; 5] = ["alice", "bob", "carol", "dave", "the bank"];
const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;

/// The mint writes two entries before the first turn.
const OPENING: usize = 2;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

struct Demo {
    nodes: Vec<Node>,
    opening: Vec<Entry>,
    /// In the same order as `NAMES`.
    people: Vec<PublicKey>,
}

impl Demo {
    /// Wait until this is in the ledger of every machine. None of them takes over a turn without
    /// checking everything in it.
    fn done(&self, wallet: &Wallet, event: &Event, what: &str) {
        found(wallet.prove(event, PATIENCE));
        wait_until(|| {
            self.nodes.iter().all(|node| node.look(|machine| has(decided(machine), event)))
        });
        println!("  {}. all five machines checked it and wrote it down.", what);
    }

    fn purse(&self, wallet: &Wallet) -> Purse {
        found(wallet.purse(&self.opening, HASHES_PER_TURN, PATIENCE))
    }

    /// Nobody tells a receiver about a payment. Their wallet reads the ledger until it finds it.
    fn wait_for_more(&self, wallet: &Wallet, before: u64) -> Purse {
        let start = Instant::now();
        loop {
            let purse = self.purse(wallet);
            if purse.total() > before {
                return purse;
            }
            if start.elapsed() > PATIENCE {
                give_up();
            }
        }
    }

    /// How many machines say that this is valid?
    fn accepted_by(&self, event: &Event) -> usize {
        self.nodes.iter().filter(|node| node.submit(event.clone())).count()
    }

    /// The ledger has the first four bytes of a key where this puts the name.
    fn with_names(&self, line: &str) -> String {
        let known = NAMES.iter().zip(&self.people);
        known.fold(line.to_string(), |line, (name, key)| {
            let short: String = key[..4].iter().map(|byte| format!("{:02x}", byte)).collect();
            line.replace(&short, name)
        })
    }

    /// Print each turn as everybody reads it. The first reader is the one who has no keys, and
    /// all of what the others can read is about turns that the first one sees too.
    fn print_side_by_side(&self, readers: &[(&str, Vec<String>)]) {
        for heading in readers[0].1.iter().filter(|line| !line.starts_with(' ')) {
            println!("  {}", heading);
            for (name, lines) in readers {
                let lines = lines.iter().skip_while(|line| *line != heading).skip(1);
                for line in lines.take_while(|line| line.starts_with(' ')) {
                    println!("    {}: {}", name, self.with_names(line.trim()));
                }
            }
        }
    }

    /// Who hid these coins? Everyone can see that. The number is how many of them were made in
    /// secret payments, so that nobody can tell.
    fn makers(&self, history: &[Entry], coins: &[Commitment]) -> (Vec<&'static str>, usize) {
        let events = history.iter().flat_map(|entry| &entry.events);
        let makers: Vec<PublicKey> = events
            .filter_map(|event| match *event {
                Event::HiddenDeposit(ref made) if coins.contains(&made.coin) => Some(made.from),
                _ => None,
            })
            .collect();
        let known = NAMES.iter().zip(&self.people);
        let names = known.filter(|(_, key)| makers.contains(key)).map(|(name, _)| *name);
        (names.collect(), coins.len() - makers.len())
    }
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

fn has(entries: &[Entry], event: &Event) -> bool {
    entries.iter().any(|entry| entry.events.contains(event))
}

fn wait_until<F: Fn() -> bool>(is_done: F) {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() > PATIENCE {
            give_up();
        }
        sleep(Duration::from_millis(50));
    }
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up())
}

fn give_up() -> ! {
    println!("\nthis took too long, so something went wrong. i stop here.");
    exit(1);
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
    let (mut alice, mut bob, mut carol, mut dave) = (new_wallet(), new_wallet(), new_wallet(), new_wallet());
    let bank = open(mint.keypair());
    let wallets = [&alice, &bob, &carol, &dave];
    let mut people: Vec<PublicKey> = wallets.iter().map(|wallet| wallet.pubkey()).collect();
    people.push(mint.pubkey());
    let demo = Demo { nodes, opening, people };

    println!("\nthe bank pays alice, bob and carol 100 each, and everyone can see that.");
    let gifts: Vec<Event> = wallets[..3].iter().map(|to| bank.pay(to.pubkey(), 100)).collect();
    gifts.iter().for_each(|gift| {
        found(bank.prove(gift, PATIENCE));
    });

    println!("\nthey hide some of it, in eight coins. everyone can see this too. it takes eight, \
        because each secret payment hides its coin among seven others.");
    let hide = [(0, 40), (0, 20), (0, 10), (1, 30), (1, 10), (1, 5), (2, 30), (2, 15)];
    let hidden: Vec<Event> = hide.iter().map(|(who, tokens)| wallets[*who].hide(*tokens)).collect();
    for ((who, tokens), event) in hide.iter().zip(&hidden) {
        demo.done(wallets[*who], event, &format!("{} hides {}", NAMES[*who], tokens));
    }

    println!("\nalice pays dave. he has never had any money, in public or in secret.");
    let first = found(alice.pay_hidden(&demo.purse(&alice), &dave.hidden_address(), 35));
    demo.done(&alice, &first, "alice pays dave 35 in secret");
    let daves = demo.wait_for_more(&dave, 0);
    println!("  dave's wallet finds {}. it isn't told who sent it.", daves.total());

    println!("\ndave uses what he got, and bob pays too.");
    let before = demo.purse(&bob);
    let second = found(dave.pay_hidden(&daves, &bob.hidden_address(), 12));
    demo.done(&dave, &second, "dave pays bob 12 in secret");
    let bobs = demo.wait_for_more(&bob, before.total());
    println!("  bob's wallet finds {}. it was {} before.", bobs.total(), before.total());
    let third = found(bob.pay_hidden(&bobs, &carol.hidden_address(), 20));
    demo.done(&bob, &third, "bob pays carol 20 in secret");

    println!("\ndave tries to cheat. he still has the old purse, from before he paid bob.");
    let twice = found(dave.pay_hidden(&daves, &alice.hidden_address(), 35));
    if dave.prove(&twice, Duration::from_secs(5)).is_some() {
        println!("  it went through, and that should be impossible. i stop here.");
        exit(1);
    }
    println!("  dave uses the coin with 35 in it again. nobody could prove it, so it didn't \
        happen. every coin leaves a mark when it is spent, and this mark is there already.");

    println!("\ncarol takes some money out again, and then tries to make it more.");
    let taken = found(carol.unhide(&demo.purse(&carol), carol.pubkey(), 25));
    demo.done(&carol, &taken, "carol takes out 25 in public");
    let mut forged = taken.clone();
    if let Event::RingPayment { ref mut payment, .. } = forged {
        payment.payout.as_mut().expect("she takes money out").tokens = 900;
    }
    println!("  the real one: {} of 5 machines say it is valid.", demo.accepted_by(&taken));
    let fooled = demo.accepted_by(&forged);
    println!("  with 900 instead of 25: {} of 5 machines say it is valid.", fooled);
    assert_eq!(fooled, 0, "a machine was fooled");

    println!("\nnow everyone reads the same ledger. names stand for public keys, to make it \
        easier to follow. only the wallets have keys to read the rest.");
    // With proof of the last payment, nobody reads an older ledger than this.
    let visitor = Visitor::new(stakes.clone(), &addrs).unwrap();
    wait_until(|| visitor.find(&taken.seal()).is_some());
    let history = found(visitor.whole_history(&demo.opening, HASHES_PER_TURN, PATIENCE));
    let mut readers = vec![("a stranger", explain_to_stranger(&history, &seed))];
    let mut purses = vec![];
    // Each of them checks the whole ledger, and they can all do that at the same time.
    let read = |wallet: &Wallet| {
        found(wallet.prove(&taken, PATIENCE));
        let story = wallet.hidden_story(&demo.opening, HASHES_PER_TURN, PATIENCE);
        (found(story), demo.purse(wallet).total())
    };
    let read = &read;
    let found_by_each: Vec<_> = scope(|threads| {
        let wallets = vec![&mut alice, &mut bob, &mut carol, &mut dave];
        let reading: Vec<_> =
            wallets.into_iter().map(|wallet| threads.spawn(move || read(wallet))).collect();
        reading.into_iter().map(|reader| reader.join().unwrap()).collect()
    });
    for (name, (story, total)) in NAMES.iter().zip(found_by_each) {
        readers.push((name, story));
        purses.push(total);
    }
    demo.print_side_by_side(&readers);

    println!("\nthe stranger looks for dave in all {} turns.", history.len() - OPENING);
    let bytes = serialize(&history).unwrap();
    let address = serialize(&dave.hidden_address()).unwrap();
    let mut keys = address.chunks(32).chain(Some(&demo.people[3][..]));
    let is_named = keys.any(|key| bytes.windows(key.len()).any(|part| part == key));
    assert!(!is_named, "the ledger names dave");
    println!("  dave isn't in there, neither his public key nor his hidden address.");
    println!("what each wallet finds in its own purse:");
    let amounts: Vec<_> = NAMES.iter().zip(&purses)
        .map(|(name, total)| format!("{} {}", name, total))
        .collect();
    println!("  {}", amounts.join(", "));

    println!("\nwhat can still be seen, and it is a lot:");
    println!("  - who hid money or took it out, how much, and when.");
    println!("  - when there was a secret payment, and a limit for how much it can have been.");
    let stranger = Stranger::new(&history);
    for (which, event) in [("first", &first), ("second", &second), ("third", &third)].iter() {
        if let Event::RingPayment { ref payment, .. } = **event {
            for image in payment.images() {
                let coins = stranger.candidates(&image).unwrap_or(&[]);
                let (names, unknown) = demo.makers(&history, coins);
                println!("  - the {} secret payment used one of {} coins. {} of them came from \
                    secret payments. if it is none of those, one of these hid the coin: {}.",
                    which, coins.len(), unknown, names.join(", "));
            }
        }
    }
    println!("  so with this few people, a stranger can make a good guess. a machine also sees \
        which computer hands a payment in, and this does nothing about that.");

    println!("\nall five are switched off, and their ledgers are laid side by side.");
    let machines: Vec<Machine> = demo.nodes.into_iter().map(|node| node.stop()).collect();
    // One may have heard the last votes a moment before another.
    let shared = machines.iter().map(|machine| decided(machine).len()).min().unwrap();
    let history = &decided(&machines[0])[..shared];
    assert!(has(history, &taken) && !has(history, &twice) && !has(history, &forged));
    // Check everything again, each time from nothing but that machine's own copy.
    let replayed: Vec<Accountant> = scope(|threads| {
        let copies = machines.iter().map(|machine| &decided(machine)[..shared]);
        let replays: Vec<_> = copies
            .map(|copy| threads.spawn(move || Accountant::replay(copy, &seed, None)))
            .collect();
        let checked = replays.into_iter().map(|replay| replay.join().unwrap());
        checked.map(|acc| acc.expect("the ledger doesn't add up")).collect()
    });
    for (i, (machine, acc)) in machines.iter().zip(&replayed).enumerate() {
        let copy = &decided(machine)[..shared];
        assert!(copy == history, "machine {} has a different history", i + 1);
        let money: Vec<_> = NAMES.iter().zip(&demo.people)
            .map(|(name, key)| format!("{} {}", name, acc.get_balance(key).unwrap_or(0)))
            .collect();
        println!("  machine {} says: {}, and {} is hidden",
            i + 1, money.join(", "), acc.hidden_total);
        let public = acc.balances.values().sum::<i64>();
        assert_eq!(public + acc.hidden_total as i64, mint.tokens, "money appeared or was lost");
        assert_eq!(purses.iter().sum::<u64>(), acc.hidden_total, "the purses don't add up");
    }
    println!("all five have the same {} turns. public and hidden money together are {}, the same \
        as at the start. the machines only know the sum of what is hidden, and the four purses \
        add up to it.", shared - OPENING, mint.tokens);
}
