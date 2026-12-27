//! Mallory tries to break a network in two ways. First she has a lot of money, and floods it with junk
//! until the money is gone, while Alice pays Bob in secret. Then her own machine tells two stories about
//! one turn, and loses what it put up. Run it with `cargo run --bin honest-demo`. It takes a minute or
//! two, and makes new keys every time.
//!
//! Five machines run here, each with its own threads, socket and copy of the ledger. The rules are the
//! ones of every network with stakes, but a period has only 10 turns instead of 600. So the price
//! moves while you watch. See `fee`, `price`, `stake_book` and `two_stories`.

extern crate bincode;
extern crate solana;

use bincode::serialize;
use solana::accountant::Accountant;
use solana::coin_note::CoinNote;
use solana::entry::Entry;
use solana::event::Event;
use solana::hidden_deposit::HiddenDeposit;
use solana::leader_schedule::LeaderSchedule;
use solana::machine::{Machine, Message};
use solana::mint::Mint;
use solana::network_file::Network;
use solana::node::{Clock, Node};
use solana::one_time_address::{Address, ReceiverKeys};
use solana::packed;
use solana::price::Prices;
use solana::program::{Op, Value};
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::stake_book::LOCKED;
use solana::stamp::Stamps;
use solana::transaction::Transaction;
use solana::turn::TurnRules;
use solana::two_stories::TwoStories;
use solana::two_views::explain_to_stranger;
use solana::wallet::Wallet;
use std::net::{SocketAddr, UdpSocket};
use std::process::exit;
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant, SystemTime};

const MACHINES: usize = 5;
/// It counts from zero, but on the screen it is machine 5.
const LIAR: usize = 4;
const STAKE: i64 = 1_000;

const PERIOD: u64 = 10;
/// What all machines share in a period.
const REWARD: u64 = 100;
const PRICE: u64 = 40;

const BANK: i64 = 1_000_000;
/// What Mallory burns, and what she keeps for later.
const FLOOD: i64 = 150_000;
const POCKET: i64 = 500;
const LOOT: i64 = 400;

/// Junk in each turn. That is a little more than fits.
const JUNK: usize = 125;
/// How many bytes fit into a turn.
const TURN_BYTES: usize = 56 * 1024;

/// Hidden coins of other people. Alice hides among them.
const CROWD: usize = 9;
const PAID: u64 = 25;

/// Stop with an error when something takes longer than this.
const PATIENCE: Duration = Duration::from_secs(120);

/// A program that is built to find mistakes in is many times slower, so it gets more time.
fn turn_length() -> Duration {
    Duration::from_millis(if cfg!(debug_assertions) { 1_000 } else { 250 })
}

fn give_up(what: &str) -> ! {
    println!("\n{} went wrong or took too long. i stop here.", what);
    exit(1);
}

/// Wait until this returns something.
fn wait_for<T, F: FnMut() -> Option<T>>(what: &str, mut look: F) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        if start.elapsed() > PATIENCE {
            give_up(what);
        }
        sleep(Duration::from_millis(20));
    }
}

fn short(bytes: &[u8]) -> String {
    bytes[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}

/// All that is certain on this machine.
fn certain(machine: &Machine) -> Option<&[Entry]> {
    let vote = machine.certain()?;
    let history = machine.history().get(..2 + vote.slot as usize)?;
    Some(history).filter(|history| history.last().map(|entry| entry.id) == Some(vote.id))
}

struct Show {
    network: Network,
    stamps: Stamps,
    began: SystemTime,
    keys: Vec<Mint>,
    addrs: Vec<SocketAddr>,
    nodes: Vec<Option<Node>>,
}

impl Show {
    fn new(bank: &KeyPair) -> Self {
        let keys: Vec<Mint> = (0..MACHINES).map(|_| Mint::new(1)).collect();
        let stakes = keys.iter().map(|key| (key.pubkey(), STAKE)).collect();
        let network = Network::open_with_stakes(bank, BANK, &stakes, PRICE, PERIOD, REWARD);
        let socket = |_| UdpSocket::bind("127.0.0.1:0").expect("a free port");
        let sockets: Vec<UdpSocket> = (0..MACHINES).map(socket).collect();
        let mut show = Show {
            stamps: Stamps::with_period(&network.seed, &stakes, PERIOD),
            network,
            began: SystemTime::now(),
            addrs: sockets.iter().map(|socket| socket.local_addr().unwrap()).collect(),
            keys,
            nodes: vec![],
        };
        for (key, socket) in show.keys.iter().zip(sockets) {
            let machine = show.network.machine(key.keypair()).expect("a good opening");
            let node = Node::start(machine, socket, &show.addrs, show.clock());
            show.nodes.push(Some(node.expect("a machine that starts")));
        }
        show
    }

    fn clock(&self) -> Clock {
        Clock::new(self.began, turn_length())
    }

    fn now(&self) -> u64 {
        self.clock().turn().unwrap_or(0)
    }

    fn say(&self, what: &str) {
        println!("  turn {}: {}", self.now(), what);
    }

    /// Look at a machine that is on.
    fn look<T, F: FnOnce(&Machine) -> T>(&self, i: usize, question: F) -> T {
        self.nodes[i].as_ref().expect("it is on").look(question)
    }

    /// Switch a machine off, and keep what it knows.
    fn stop(&mut self, i: usize) -> Machine {
        self.nodes[i].take().expect("it is on").stop()
    }

    fn start(&mut self, i: usize, machine: Machine) {
        let socket = UdpSocket::bind(self.addrs[i]).expect("its old address");
        let node = Node::start(machine, socket, &self.addrs, self.clock());
        self.nodes[i] = Some(node.expect("a machine that starts"));
    }

    fn wallet(&self, key: KeyPair) -> Wallet {
        let stakes = self.network.stakes();
        let mut wallet =
            Wallet::new(key, self.network.seed, stakes, &self.addrs).expect("a free port");
        wallet.learn(&self.network);
        wallet.only_sign();
        wallet
    }

    /// Wait until everything in here is written on every machine, and certain.
    fn settle(&self, events: &[Event]) {
        for i in 0..MACHINES {
            wait_for("a payment", || self.look(i, |machine| {
                let history = certain(machine)?;
                let is_there = |event| history.iter().any(|entry| entry.events.contains(event));
                Some(()).filter(|_| events.iter().all(is_there))
            }));
        }
    }
}

/// What it took to pay in secret once.
struct Secret {
    event: Event,
    fee: u64,
    /// The price for everyone at that moment.
    price: u64,
    turns: u64,
}

/// Alice reads the ledger, pays Bob, and waits for proof. She only talks to one machine.
fn pay_in_secret(wallet: &mut Wallet, network: &Network, clock: Clock, to: &Address) -> Secret {
    let now = || clock.turn().unwrap_or(0);
    let read = wallet.purse(&network.opening, network.hashes_per_turn, PATIENCE);
    let mut purse = read.unwrap_or_else(|| give_up("reading the ledger"));
    let begin = now();
    wallet.it_is(begin);
    purse.it_is(begin);
    let paid = wallet.pay_hidden(&purse, to, PAID);
    let event = paid.unwrap_or_else(|| give_up("a private payment"));
    if wallet.hand_to_one(PATIENCE).is_none() || wallet.prove(&event, PATIENCE).is_none() {
        give_up("a private payment");
    }
    let fee = match event {
        Event::RingPayment { ref payment, .. } => payment.fee,
        _ => 0,
    };
    Secret { fee, price: purse.price(), turns: now() - begin, event }
}

fn turns(count: u64) -> String {
    if count == 1 { "1 turn".to_string() } else { format!("{} turns", count) }
}

/// Send as many of these to every machine as one packet should hold, until all are sent.
fn hand_in(socket: &UdpSocket, events: &[Event], addrs: &[SocketAddr]) {
    for events in events.chunks(16) {
        let bytes = serialize(&Message::Events(events.to_vec())).unwrap();
        for addr in addrs {
            let _ = socket.send_to(&bytes, addr);
        }
    }
}

/// About the biggest thing that one fee can buy without much work: the start of a program that is too long
/// for one message. She never sends the rest.
fn junk(mallory: &KeyPair, stamps: &Stamps, turn: u64) -> Event {
    let code = vec![Op::Push(Value::Number(7)); 40];
    let parts = Transaction::new_long_program(mallory, &code, stamps.make(turn));
    Event::Transaction(parts.into_iter().next().expect("it has a first part"))
}

fn is_from(event: &Event, who: &PublicKey) -> bool {
    match *event {
        Event::Transaction(ref tr) => tr.from == *who,
        _ => false,
    }
}

/// The first part. Mallory floods the network until she can't pay any more, and Alice goes on paying.
fn flood(show: &Show, mallory: &KeyPair, mut alice: Wallet, bob: &Address) -> Vec<Secret> {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("a free port");
    let from = mallory.pubkey();
    // A period where everybody has the same price from the start.
    let first = (show.now() / PERIOD + 1) * PERIOD;
    let before = pay_in_secret(&mut alice, &show.network, show.clock(), bob);
    show.say(&format!("alice pays bob {} in secret. it costs {}, and she has proof after {}.", PAID,
        before.fee, turns(before.turns)));
    wait_for("the next period", || Some(()).filter(|_| show.now() >= first));
    println!("\nmallory has {}, and starts to flood the network. she pays for the biggest junk that one \
        fee can buy, more than fits into the turns.", FLOOD);

    // Alice goes on by herself in the meantime. Once at the old price, and once when it went up.
    let (network, clock, to) = (show.network.clone(), show.clock(), *bob);
    let alice = spawn(move || {
        let now = || clock.turn().unwrap_or(0);
        let mut paid = vec![before];
        for later in vec![5, 2 * PERIOD + 2] {
            wait_for("the flood", || Some(()).filter(|_| now() >= first + later));
            let secret = pay_in_secret(&mut alice, &network, clock, &to);
            println!("  turn {}: in the middle of it alice pays bob {} in secret. it costs {}, like \
                everything that is signed now, and she has proof after {}.", now(), PAID, secret.fee,
                turns(secret.turns));
            paid.push(secret);
        }
        paid
    });

    // Follow the ledger as it gets longer. What is certain stays.
    let mut prices = Prices::new(&show.network.opening[1]);
    let (mut read, mut bytes, mut sent, mut last_turn) = (2, 0, 0, 0);
    let start = Instant::now();
    loop {
        if start.elapsed() > PATIENCE {
            give_up("the flood");
        }
        let news = show.look(0, |machine| {
            certain(machine).and_then(|history| history.get(read..)).map(|news| news.to_vec())
        });
        for entry in news.unwrap_or_default() {
            if prices.turns() % PERIOD == 0 {
                bytes = 0;
            }
            bytes += packed::size(&entry);
            prices.end_turn(&entry);
            read += 1;
            if prices.turns() % PERIOD == 0 && prices.turns() > first {
                // The price is fixed one period ahead, so this is known already.
                let (full, next) = (bytes * 100 / (PERIOD as usize * TURN_BYTES), prices.turns());
                let left = show.look(0, |machine| machine.balance(&from));
                show.say(&format!("the last {} turns were {} of 100 full. from turn {} on a payment costs \
                    {}, and from turn {} on {}. mallory has {} left.", PERIOD, full, next,
                    prices.at(next), next + PERIOD, prices.at(next + PERIOD), left));
            }
        }
        let now = show.now();
        let left = show.look(0, |machine| machine.balance(&from));
        if let Some(full) = told.take() {
            // It is fixed one period ahead, so this is known already.
            let next = prices.turns();
            show.say(&format!("the last {} turns were {} of 100 full. from turn {} on a payment costs {}, \
                and from turn {} on {}. mallory has {} left.", PERIOD, full, next, prices.at(next),
                next + PERIOD, prices.at(next + PERIOD), left));
        }
        if (left as u64) < prices.at(now) {
            show.say(&format!("mallory has {} left. that isn't enough for one more, so the flood is \
                over.", left));
            break;
        }
        if now != last_turn {
            last_turn = now;
            let more: Vec<Event> = (0..JUNK).map(|_| junk(mallory, &show.stamps, now)).collect();
            hand_in(&socket, &more, &show.addrs);
            sent += more.len();
        }
        sleep(Duration::from_millis(20));
    }
    let paid = alice.join().unwrap_or_else(|_| give_up("alice's wallet"));

    // She can still try, but nobody writes that down.
    let count = || show.look(0, |machine| {
        let events = machine.history().iter().flat_map(|entry| &entry.events);
        events.filter(|event| is_from(event, &from)).count()
    });
    let (before, now) = (count(), show.now());
    let more: Vec<Event> = (0..JUNK).map(|_| junk(mallory, &show.stamps, now)).collect();
    hand_in(&socket, &more, &show.addrs);
    wait_for("the next turns", || Some(()).filter(|_| show.now() >= now + 5));
    println!("  she paid for {} pieces of junk and handed in {}. then she tries {} more without money, \
        and {} of them are written down.", before, sent, JUNK, count() - before);
    assert_eq!(count(), before, "somebody wrote down what she couldn't pay for");
    paid
}

/// The second part. Mallory's machine writes its turn twice. Returns the number of the turn.
fn tell_two_stories(show: &mut Show, pocket: &KeyPair, sellers: [PublicKey; 2]) -> u64 {
    let liar = show.keys[LIAR].keypair();
    let start = show.now() + 2;
    let theft = show.look(0, |machine| {
        (start..start + 500).find(|turn| machine.leader(*turn) == liar.pubkey())
    });
    let theft = theft.unwrap_or_else(|| give_up("the draw for the turns"));
    // Until just before its turn it is a machine like any other.
    let clock = show.clock();
    wait_for("machine 5's turn", || Some(()).filter(|_| clock.turn() >= Some(theft - 1)));
    sleep(turn_length() / 2);
    let machine = show.stop(LIAR);
    let schedule = LeaderSchedule::new(&show.network.stakes(), show.network.seed).unwrap();
    let rules = TurnRules::new(schedule, show.network.hashes_per_turn);
    let socket = UdpSocket::bind("127.0.0.1:0").expect("a free port");
    let stories: Vec<_> = sellers.iter().map(|to| {
        let payment = Transaction::new(pocket, *to, LOOT, show.stamps.make(theft));
        let events = vec![Event::Transaction(payment)];
        let turn = rules.write(machine.history(), &liar, theft, events);
        turn.unwrap_or_else(|| give_up("the lie"))
    }).collect();
    wait_for("machine 5's turn", || Some(()).filter(|_| clock.turn() >= Some(theft)));
    for (turn, others) in stories.iter().zip(show.addrs[..LIAR].chunks(2)) {
        for piece in turn.cut(&liar).expect("a small turn") {
            let bytes = serialize(&Message::Piece(piece)).unwrap();
            others.iter().for_each(|other| drop(socket.send_to(&bytes, other)));
        }
    }
    // After that it goes on as if nothing had happened.
    show.start(LIAR, machine);
    theft
}

/// Wait until the proof is written down, on all machines. Returns who showed it, and how long the
/// history was before that.
fn wait_for_proof(show: &Show, liar: &PublicKey) -> (TwoStories, PublicKey, usize) {
    let find = |history: &[Entry]| {
        history.iter().enumerate().find_map(|(place, entry)| {
            entry.events.iter().find_map(|event| match *event {
                Event::Caught { ref stories, by } => Some((stories.clone(), by, place)),
                _ => None,
            })
        })
    };
    let all: Vec<_> = (0..MACHINES).map(|i| {
        wait_for("the proof", || show.look(i, |machine| certain(machine).and_then(&find)))
    }).collect();
    let found = all[0].clone();
    assert!(all.iter().all(|other| *other == found), "they disagree about the proof");
    assert!(found.0.verify() && found.0.liar() == *liar, "an honest machine was blamed");
    found
}

fn main() {
    let (bank, mallory, pocket) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let mut show = Show::new(&bank);
    println!("five machines start one network. each puts up {} of its own money. writing something down \
        costs {}, and nobody gets that. machine 5 is mallory's.", STAKE, PRICE);

    let (alice, bob, carol) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let hidden = ReceiverKeys::from_keypair(&alice).address();
    let bob_keys = ReceiverKeys::from_keypair(&bob);
    let mut owners = vec![(hidden, 1_000)];
    owners.extend((0..CROWD).map(|_| (ReceiverKeys::new().address(), 1_000)));
    let mut gifts: Vec<Event> = owners.iter().map(|(owner, tokens)| {
        let (coin, note) = CoinNote::new(owner, *tokens).expect("an address");
        let id = show.stamps.make(show.now());
        Event::HiddenDeposit(HiddenDeposit::with_note(&bank, &coin, Some(note), id))
    }).collect();
    for (to, tokens) in vec![(mallory.pubkey(), FLOOD), (pocket.pubkey(), POCKET)] {
        let id = show.stamps.make(show.now());
        gifts.push(Event::Transaction(Transaction::new(&bank, to, tokens, id)));
    }
    let socket = UdpSocket::bind("127.0.0.1:0").expect("a free port");
    hand_in(&socket, &gifts, &show.addrs);
    show.settle(&gifts);
    let wallet = show.wallet(alice);
    let paid = flood(&show, &mallory, wallet, &bob_keys.address());

    let history = show.look(0, |machine| machine.history().to_vec());
    let place = |event: &Event| history.iter().position(|entry| entry.events.contains(event));
    let place = place(&paid[1].event).unwrap_or_else(|| give_up("alice's payment"));
    let seed = &show.network.seed;
    let (short_one, longer) = (&history[..place], &history[..place + 1]);
    let known = explain_to_stranger(short_one, seed);
    let lines = explain_to_stranger(longer, seed);
    println!("\nthis is all that a stranger can read about the payment that alice made in the flood:");
    let new_ones = lines.iter().filter(|line| !known.contains(*line));
    new_ones.filter(|line| line.contains("hidden")).for_each(|line| println!("  {}", line));
    let purse = solana::purse::Purse::new(&history, &bob.pubkey(), &bob_keys);
    println!("bob's wallet reads the same ledger, and finds {} payments with {} in them.", paid.len(),
        purse.total());
    assert_eq!(purse.total(), PAID * paid.len() as u64);
    assert!(paid.iter().all(|secret| secret.fee == secret.price));
    assert_eq!(paid[1].fee, PRICE, "the flood made it cost more too early");

    println!("\nmallory has {} in another pocket, and one machine. she wants to pay two people with the \
        same {}.", POCKET, LOOT);
    let liar = show.keys[LIAR].pubkey();
    let theft = tell_two_stories(&mut show, &pocket, [bob.pubkey(), carol.pubkey()]);
    show.say(&format!("machine 5 has turn {}, and signs it twice. it tells machines 1 and 2 that bob got \
        the {}, and machines 3 and 4 that carol did.", theft, LOOT));
    let (stories, by, place) = wait_for_proof(&show, &liar);
    let catcher = show.keys.iter().position(|key| key.pubkey() == by).expect("one of the five");
    show.say(&format!("they compared what they heard. machine {} wrote the proof into the ledger:",
        catcher + 1));
    match stories {
        TwoStories::Turns { ref turns, .. } => for turn in turns {
            println!("    machine 5 signs: turn {} ends with {}. signature {}", turn.number,
                short(&turn.id), short(&turn.sig));
        },
        TwoStories::Votes(ref votes) | TwoStories::Pledges(ref votes) => for vote in votes {
            println!("    machine 5 signs: after turn {} the ledger ends with {}. signature {}",
                vote.slot - 1, short(&vote.id), short(&vote.sig));
        },
    }
    println!("    only one of them can be true, and only machine 5 can sign like this.");
    let history = show.look(0, |machine| machine.history().to_vec());
    let books = |length: usize| {
        let books = Accountant::replay(&history[..length], &show.network.seed, None);
        books.unwrap_or_else(|_| give_up("adding up the ledger"))
    };
    let (before, after) = (books(place), books(place + 1));
    let lost = before.staked() - after.staked();
    // Rounding down, a machine gets its stake as one sum, so this is exact.
    let reward = lost - (after.destroyed() - before.destroyed());
    println!("    {} of its {} are gone at once. {} go to machine {} for showing it, and {} to nobody.",
        lost, STAKE, reward, catcher + 1, lost - reward);
    let has = |who: &KeyPair| show.look(0, |machine| machine.balance(&who.pubkey()));
    println!("    bob has {} in the open and carol has {}, so only one of them was paid.", has(&bob),
        has(&carol));
    assert_eq!(has(&bob) + has(&carol), LOOT, "the same money was spent twice");

    wait_for("the end of machine 5's say", || {
        let has_say = |i| show.look(i, |machine| machine.stake(&liar) > 0);
        Some(()).filter(|_| !(0..MACHINES).any(has_say))
    });
    let next = show.now();
    let is_out = |turn| show.look(0, |machine| machine.leader(turn) != liar);
    assert!((next..next + 100).all(is_out), "the liar still has turns");
    show.say("the others confirmed it. machine 5 is still on, but its votes don't count, and none of the \
        next 100 turns is its own.");

    println!("\nthe rest of its stake stays locked for {} periods, in case more lies turn up. to not make you \
        wait, i switch all five off and set their clocks ahead.", LOCKED);
    let ahead = (LOCKED + 1) * PERIOD;
    let machines: Vec<Machine> = (0..MACHINES).map(|i| show.stop(i)).collect();
    show.began -= turn_length() * ahead as u32;
    let target = show.now();
    machines.into_iter().enumerate().for_each(|(i, machine)| show.start(i, machine));
    let ends: Vec<Vec<Entry>> = (0..MACHINES).map(|i| wait_for("the start after the wait", || {
        show.look(i, |machine| {
            let history = certain(machine)?;
            Some(history.to_vec()).filter(|history| history.len() as u64 > target + 2)
        })
    })).collect();
    let length = ends.iter().map(|history| history.len()).min().unwrap_or(0);
    let is_same = ends.iter().all(|history| history[..length] == ends[0][..length]);
    assert!(is_same, "the machines have different histories");
    let history = &ends[0][..length];
    let books = Accountant::replay(history, &show.network.seed, None);
    let books = books.unwrap_or_else(|_| give_up("adding up the ledger"));
    show.say(&format!("they are on again, and have the same {} turns.", length - 2));
    for (i, key) in show.keys.iter().enumerate() {
        let stake = books.voters().get(&key.pubkey()).cloned().unwrap_or(0);
        let note = match i {
            LIAR => ". nothing of its stake came back",
            i if i == catcher => ". it showed the proof",
            _ => "",
        };
        println!("  machine {} has {} at stake, and {} that it earned{}", i + 1, stake,
            books.get_balance(&key.pubkey()).unwrap_or(0), note);
    }
    assert_eq!(books.staked(), STAKE as u64 * LIAR as u64, "the liar still has a stake");

    let open = books.balances.values().sum::<i64>() as u64;
    let hidden = show.look(0, |machine| machine.hidden_total());
    let (start, end) = (BANK as u64 + STAKE as u64 * MACHINES as u64,
        open + hidden + books.staked() + books.burned() + books.destroyed());
    println!("\nis all the money there? {} at the start and {} earned for being on, that is {}.", start,
        books.earned(), start + books.earned());
    println!("  {} in the open, {} in secret, {} at stake, {} gone in fees, and {} gone because of the lie. \
        that is {}.", open, hidden, books.staked(), books.burned(), books.destroyed(), end);
    assert_eq!(start + books.earned(), end, "money is missing");
    println!("  a payment costs {} again.", books.price());

    println!("\nwhat this doesn't show: all of it ran on one computer, with short periods. a flood still \
        makes others wait, because the line is first come, first served. somebody with much more money can \
        flood for longer, and everyone pays the higher price then. and if a third of the machines lied \
        together, they could stop the others.");
    show.nodes.into_iter().flatten().for_each(|node| drop(node.stop()));
}
