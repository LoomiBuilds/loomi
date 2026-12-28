//! A network settles payments while thousands of broken messages come in. Some are from strangers. Others are from mallory,
//! who has a machine with a stake and signs whatever she likes. Four of these messages used to stop a machine or a
//! wallet, or hide a part of the ledger for good. Run it with `cargo run --bin broken-demo`. It takes about a minute, and makes
//! new keys each time.
//!
//! The machines are real ones, each with its own thread, and they talk over connections of this computer that are
//! locked. How the messages are broken is in `breaker`. At the end a machine that wasn't there before comes in, reads
//! everything and has to come to the same as the others.
//!
//! With the word `programs` after it, the four are the real machine program, each a process of its own with its own folder:
//!
//!     cargo run --bin broken-demo programs
//!
//! With a number after that, the messages break in other ways. Two of the machines are killed during the flood and started again from what is on their disk. At the end all are killed, and
//! the checker that believes no machine reads the ledgers, see `judge`.
//!
//! This doesn't prove that there is no message left that breaks something. It only shows that these don't.

extern crate bincode;
extern crate chrono;
extern crate solana;

#[path = "testnet.rs"]
mod testnet_program;

use bincode::{deserialize, serialize};
use chrono::prelude::*;
use solana::agreement::SignedVote;
use solana::breaker::{every_event, every_message, Breaker};
use solana::entry::{next_hash, Entry};
use solana::event::Event;
use solana::finding::Finding;
use solana::hash::Hash;
use solana::home::{Card, Home, Invitation};
use solana::judge::{judge, Claim, Evidence, Sighting};
use solana::leader_schedule::LeaderSchedule;
use solana::machine::Message;
use solana::network_file::Network;
use solana::node::{Clock, Node};
use solana::noise::Me;
use solana::one_time_address::ReceiverKeys;
use solana::page::Page;
use solana::plan::{Payment, Plan};
use solana::purse::Purse;
use solana::road::Road;
use solana::second_books::SecondBooks;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::spelled;
use solana::stamp::Stamps;
use solana::threads::threads;
use solana::transaction::Transaction;
use solana::turn::{Turn, TurnRules};
use solana::versions::VERSION;
use solana::wallet::Wallet;
use solana::wire::{Sender, Wire};
use std::collections::{HashMap, HashSet};
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, OpenOptions};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{scope, sleep};
use std::time::{Duration, Instant, SystemTime};

const HONEST: [&str; 4] = ["ann", "ben", "cat", "dan"];
const TURN: Duration = Duration::from_millis(700);
const PERIOD: u64 = 10;
const STAKE: i64 = 1_000;
const BANK: i64 = 100_000;

/// The flood goes on until there were at least so many payments and so many broken messages.
const PAYMENTS: usize = 12;
const BROKEN: usize = 20_000;

/// How long eve waits before she pays again, and how many broken messages go out at once.
const PAUSE: Duration = Duration::from_secs(1);
const AT_ONCE: usize = 24;
const BREATH: Duration = Duration::from_millis(25);

/// Every so many payments one is private. Before this payment, a new wallet asks mallory something.
const PRIVATE: usize = 4;
const ASKS_MALLORY: usize = 6;
const PRICE_OPEN: i64 = 3;
const PRICE_PRIVATE: u64 = 5;

/// If the machines are programs, before which payment one is killed, and which one. It stays off for so long. The first time
/// mallory still has a say, and the second time her turns are on the disk already.
const CRASHES: [(usize, usize); 2] = [(5, 2), (11, 3)];
const OFF: Duration = Duration::from_secs(4);

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// The most that fits into one packet.
const PACKET: usize = 65_507;

/// How many payments mallory puts into the turn that is too long.
const TOO_MANY: usize = 700;

const DATE: &str = "2018-03-28T12:00:00Z";
/// The library that read dates before stopped the thread that listens at this one.
const STRANGE_DATE: &str = "+262143-12-31T23:59:59-23:59";

fn good<T, E: Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up("this took too long, or something is missing"))
}

fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    exit(1);
}

/// Who sends broken things, once they do.
#[derive(Default)]
struct Attackers(RwLock<HashSet<SocketAddr>>);

/// A socket that counts what came from the attackers and was really read here. The computer throws some of it away.
struct Counting {
    socket: UdpSocket,
    attackers: Arc<Attackers>,
    count: Arc<AtomicUsize>,
}

impl Road for Counting {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        self.socket.send_to(packet, to)
    }

    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let (len, from) = self.socket.recv_from(buffer)?;
        if self.attackers.0.read().unwrap().contains(&from) {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
        Ok((len, from))
    }

    fn has_more(&self) -> bool {
        Road::has_more(&self.socket)
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }
}

struct Town {
    network: Network,
    clock: Clock,
    stamps: Stamps,
    /// The honest ones, and mallory's is the last.
    cards: Vec<Card>,
    attackers: Arc<Attackers>,
    read: Arc<AtomicUsize>,
}

impl Town {
    fn turn(&self) -> u64 {
        self.clock.turn().unwrap_or(0)
    }

    fn id(&self) -> Hash {
        self.network.opening[1].id
    }

    fn start(&self, key: KeyPair, socket: UdpSocket, others: &[SocketAddr]) -> Node {
        good(socket.set_read_timeout(Some(Duration::from_millis(10))));
        let road = Counting { socket, attackers: self.attackers.clone(), count: self.read.clone() };
        let machine = self.network.machine(key).unwrap_or_else(|_| give_up("the opening isn't valid"));
        good(Node::start_on(machine, Arc::new(road), others, self.clock))
    }

    /// A wallet that asks these machines, in this order.
    fn wallet(&self, key: KeyPair, cards: &[Card]) -> Wallet {
        let addrs: Vec<SocketAddr> = cards.iter().map(|card| card.address).collect();
        let mut wallet = good(Wallet::new(key, self.network.seed, self.network.stakes(), &addrs));
        wallet.lock(&self.id(), cards);
        wallet.learn(&self.network);
        wallet.it_is(self.turn());
        wallet
    }

    fn wait_for_turn(&self, turn: u64) {
        while self.turn() < turn {
            sleep(Duration::from_millis(20));
        }
    }
}

/// The machines that get all of it. They are threads in here, or programs of their own.
enum Machines {
    Threads(Vec<Node>),
    Programs(Programs),
}

impl Machines {
    /// One to look at from here. Mallory can see the same with a machine of her own.
    fn window(&self) -> &Node {
        match *self {
            Machines::Threads(ref nodes) => &nodes[0],
            Machines::Programs(ref programs) => &programs.guest,
        }
    }

    /// What was new, for the owners of these machines, and if one of them refused a whole turn by this leader for what is
    /// in it.
    fn hear(&self, findings: &Mutex<Vec<Finding>>, by: &PublicKey) -> bool {
        match *self {
            Machines::Threads(ref nodes) => {
                let new: Vec<Finding> =
                    nodes.iter().flat_map(|node| node.take_findings()).map(|(_, finding)| finding).collect();
                let is_refused = new.iter().any(|finding| match *finding {
                    Finding::Impossible { ref leader, .. } => leader == by,
                    _ => false,
                });
                findings.lock().unwrap().extend(new);
                is_refused
            }
            Machines::Programs(ref programs) => {
                let start = format!("{} signed turn ", spelled::open(by));
                (0..HONEST.len()).any(|i| programs.screen(i).lines().any(|line| {
                    line.starts_with(&start) && line.contains("something in it can't be done")
                }))
            }
        }
    }
}

/// Real machines, each a process with a folder. They end when this program does, however that happens.
struct Programs {
    folder: PathBuf,
    running: Mutex<Vec<Option<Child>>>,
    /// Without a stake, and only here to look at. It has no part in any of the results at the end.
    guest: Node,
}

/// The name of whoever has machine `i`. The last one comes later.
fn name(i: usize) -> &'static str {
    HONEST.get(i).cloned().unwrap_or("the fifth machine")
}

fn home_of(folder: &Path, i: usize) -> PathBuf {
    folder.join(format!("machine-{}", i + 1))
}

impl Programs {
    fn start(&self, i: usize) {
        let path = self.folder.join(format!("screen-{}", i + 1));
        let screen = good(OpenOptions::new().create(true).append(true).open(path));
        let mut command = Command::new(good(current_exe()));
        command.arg(testnet_program::ONE).arg(home_of(&self.folder, i));
        command.stdin(Stdio::piped()).stdout(good(screen.try_clone())).stderr(screen);
        let machine = good(command.spawn());
        let mut running = self.running.lock().unwrap();
        while running.len() <= i {
            running.push(None);
        }
        running[i] = Some(machine);
    }

    /// It gets no time to put anything away.
    fn kill(&self, i: usize) {
        if let Some(mut machine) = self.running.lock().unwrap()[i].take() {
            good(machine.kill());
            good(machine.wait());
        }
    }

    /// Everything that this machine printed.
    fn screen(&self, i: usize) -> String {
        read_to_string(self.folder.join(format!("screen-{}", i + 1))).unwrap_or_default()
    }

    fn are_on(&self) -> bool {
        self.running.lock().unwrap().iter_mut().all(|machine| match *machine {
            Some(ref mut machine) => good(machine.try_wait()).is_none(),
            None => false,
        })
    }

    /// Kill one, wait a while, start it again and pass on what it says about its ledger.
    fn crash(&self, i: usize) {
        self.kill(i);
        println!("{}'s machine is killed, in the middle of all this. only its folder is left", name(i));
        sleep(OFF);
        let before = self.screen(i).lines().count();
        self.start(i);
        let began = Instant::now();
        let said = loop {
            let screen = self.screen(i);
            let line = screen.lines().skip(before).find(|line| line.contains("turns in its ledger"));
            if let Some(line) = line {
                break line.to_string();
            }
            if began.elapsed() > PATIENCE {
                give_up("a machine didn't come back");
            }
            sleep(Duration::from_millis(50));
        };
        println!("{}'s machine is started again. it says: {}", name(i), said);
    }

    fn sighting(&self, i: usize, now: u64) -> Option<Sighting> {
        Sighting::read(name(i), &home_of(&self.folder, i).join("ledger"), now)
    }
}

/// What was sent so far.
#[derive(Default)]
struct Sent {
    broken: AtomicUsize,
    dates: AtomicUsize,
    old_pieces: AtomicUsize,
    impossible: AtomicUsize,
    long_turns: AtomicUsize,
    strange_turns: AtomicUsize,
    /// Did an honest machine say that it got the long turn and refused it?
    is_long_refused: AtomicBool,
    is_over: AtomicBool,
}

impl Sent {
    fn count(&self) -> usize {
        [&self.broken, &self.dates, &self.old_pieces, &self.impossible, &self.long_turns, &self.strange_turns].iter()
            .map(|count| count.load(Ordering::Relaxed)).sum()
    }
}

fn add(count: &AtomicUsize) {
    count.fetch_add(1, Ordering::Relaxed);
}

/// Everything that mallory and the strangers use.
struct Gang<'a> {
    town: &'a Town,
    machines: &'a Machines,
    sent: &'a Sent,
    findings: &'a Mutex<Vec<Finding>>,
    key: KeyPair,
    /// Among the good messages is proof that whoever signed them told two stories. Until her long turn was refused,
    /// mallory uses this key for them, or she would be caught too soon.
    other_key: KeyPair,
    /// Mallory talks over the lines that her machine had. One stranger has a line without a name, and one talks in the open.
    own: Wire,
    nameless: Wire,
    open: UdpSocket,
    breaker: Breaker,
    /// Good events, and good messages by their kind. Broken ones are made from these.
    events: Vec<Event>,
    messages: Vec<Vec<Vec<u8>>>,
    strange_date: Vec<u8>,
}

impl<'a> Gang<'a> {
    /// Payments run out after a while, so this has to be done again and again.
    fn make_good_ones(&mut self) {
        let now = self.town.turn();
        // She could ask any machine for all of this. It is quicker to look.
        let vote = found(self.machines.window().look(|machine| machine.certain().cloned()));
        let key = if self.is_refused() { &self.key } else { &self.other_key };
        self.events = every_event(key, &self.town.stamps, now, &vote);
        let address = self.town.cards[0].address;
        let paper = Invitation::new(self.town.network.clone(), TURN, self.town.cards.clone()).to_bytes();
        let hashes = self.town.network.hashes_per_turn;
        let events = &self.events;
        let made = self.machines.window().look(|machine| every_message(machine, key, address, events, paper, now, hashes));
        let mut messages: HashMap<Vec<u8>, Vec<Vec<u8>>> = HashMap::new();
        for bytes in made.iter().map(|message| good(serialize(message))) {
            // The first number is the kind of message. In an event, the kind of event is next.
            let kind = bytes[..if bytes[0] == 0 || bytes[0] == 15 { 8 } else { 4 }].to_vec();
            messages.entry(kind).or_default().push(bytes);
        }
        let mut messages: Vec<_> = messages.into_iter().collect();
        messages.sort();
        self.messages = messages.into_iter().map(|(_, all)| all).collect();
    }

    /// Did an honest machine say by now that it got the long turn and refused it?
    fn is_refused(&self) -> bool {
        self.sent.is_long_refused.load(Ordering::Relaxed)
    }

    fn victim(&mut self) -> Card {
        self.town.cards[self.breaker.below(HONEST.len() as u64) as usize].clone()
    }

    fn say(&self, message: &Message, to: &Card) {
        let _ = self.own.send(&good(serialize(message)), to.address, Some(to.key));
    }

    /// One broken message, in one of three ways.
    fn send_broken(&mut self) {
        let to = self.victim();
        let (one, other) = (self.breaker.pick(&self.messages), self.breaker.pick(&self.messages));
        let (one, other) = (self.breaker.pick(one), self.breaker.pick(other));
        // Once she signs these, the others soon catch her, and she has no turn any more. So she waits for the long one.
        let signs = self.is_refused();
        let result = match self.breaker.below(3) {
            0 => self.open.send_to(&self.breaker.change(one, other), to.address).map(|_| ()),
            1 => self.nameless.send(&self.breaker.change(one, other), to.address, Some(to.key)),
            _ => {
                let signed = if signs { self.breaker.change_message(one, other, &self.key) } else { None };
                // If nobody can read it any more, there is nothing to sign. Then she sends it as it is.
                let bytes = match signed {
                    Some(message) => good(serialize(&message)),
                    None => self.breaker.change(one, other),
                };
                self.own.send(&bytes, to.address, Some(to.key))
            }
        };
        if result.is_ok() {
            add(&self.sent.broken);
        }
    }

    /// The ones that used to break something.
    fn send_old_enemies(&mut self) {
        let to = self.victim();
        if self.open.send_to(&self.strange_date, to.address).is_ok() {
            add(&self.sent.dates);
        }
        // A piece of a turn that would follow an entry from long ago, and another entry each time.
        let now = self.town.turn();
        // In her own turn that would be a second story.
        if !self.is_refused() && self.machines.window().look(|machine| machine.leader(now)) == self.key.pubkey() {
            return;
        }
        let history = self.breaker.below(now.max(3) - 2);
        let id = self.machines.window().look(|machine| machine.history().get(history as usize + 1).map(|entry| entry.id));
        if let Some(id) = id {
            let turn = Turn::with_events(&self.key, now, id, vec![], 1);
            for piece in turn.cut(&self.key).into_iter().flat_map(|pieces| pieces.into_iter().take(1)) {
                self.say(&Message::Piece(piece), &to);
                add(&self.sent.old_pieces);
            }
        }
    }

    /// This is mallory's turn. First she writes one that is too long to read. When that was refused, she writes
    /// three, with broken events in them that have a good signature.
    fn write_turns(&mut self, now: u64) {
        // The turn before may still be on its way. There are two entries before the first turn.
        let began = Instant::now();
        while began.elapsed() < TURN / 3 && self.machines.window().look(|machine| machine.history().len() as u64) < now + 2 {
            sleep(Duration::from_millis(5));
        }
        // If somebody missed a turn, she has to make up for it, or hers is refused for that.
        let (history, stakes): (Vec<Entry>, HashMap<PublicKey, i64>) = self.machines.window().look(|machine| {
            (machine.history().to_vec(), machine.staked().into_iter().map(|key| (key, machine.stake(&key))).collect())
        });
        let network = &self.town.network;
        let rules = TurnRules::new(found(LeaderSchedule::new(&stakes, network.seed)), network.hashes_per_turn);
        let is_first = !self.is_refused();
        let mut turns: Vec<Vec<Event>> = vec![];
        if is_first {
            turns.push((0..TOO_MANY).map(|_| {
                Event::Transaction(Transaction::new(&self.key, self.key.pubkey(), 1, self.town.stamps.make(now)))
            }).collect());
        } else {
            for _ in 0..3 {
                turns.push((0..40).filter_map(|_| {
                    let (one, other) = (self.breaker.pick(&self.events), self.breaker.pick(&self.events));
                    self.breaker.change_event(one, other, &self.key).filter(Event::verify)
                }).take(3).collect());
            }
        }
        for events in turns {
            // None if she was too slow, and somebody else has the next turn already.
            let turn = match rules.write(&history, &self.key, now, events) {
                Some(turn) => turn,
                None => return,
            };
            for (i, piece) in turn.cut(&self.key).unwrap_or_default().into_iter().enumerate() {
                let message = Message::Piece(piece);
                self.town.cards[..HONEST.len()].iter().for_each(|card| self.say(&message, card));
                // Too many at once would get lost.
                if i % 4 == 0 {
                    sleep(Duration::from_millis(2));
                }
            }
            add(if is_first { &self.sent.long_turns } else { &self.sent.strange_turns });
        }
    }

    fn flood(mut self) {
        let (mut last_turn, mut was_refused) = (0, false);
        while !self.sent.is_over.load(Ordering::Relaxed) {
            let now = self.town.turn();
            if self.messages.is_empty() || (now != last_turn && now % 8 == 0) || was_refused != self.is_refused() {
                was_refused = self.is_refused();
                self.make_good_ones();
            }
            if now != last_turn {
                last_turn = now;
                if self.machines.hear(self.findings, &self.key.pubkey()) {
                    self.sent.is_long_refused.store(true, Ordering::Relaxed);
                }
                if self.machines.window().look(|machine| machine.leader(now)) == self.key.pubkey() {
                    self.write_turns(now);
                }
            }
            (0..AT_ONCE).for_each(|_| self.send_broken());
            self.send_old_enemies();
            sleep(BREATH);
        }
    }
}

/// Read what comes back, or there are no lines. If a wallet asks mallory for the newest turns, it gets impossible stakes. A
/// wallet doesn't wait for long, so this has a thread of its own.
fn listen(wire: &Wire, impossible: &Message, sent: &Sent) {
    let mut buffer = vec![0; PACKET + 1];
    while !sent.is_over.load(Ordering::Relaxed) {
        if let Ok((bytes, from, Sender::Nameless)) = wire.receive(&mut buffer) {
            if let Ok(Message::Read(None)) = deserialize(&bytes) {
                let _ = wire.answer(&good(serialize(impossible)), from);
                add(&sent.impossible);
            }
        }
    }
}

/// The page that a wallet gets from mallory: a turn in which somebody puts up more money than there is, three times.
fn impossible_page(town: &Town, vote: &SignedVote) -> Message {
    let (key, last) = (KeyPair::new(), town.id());
    let mut events: Vec<Event> = (0..3).map(|n| {
        Event::Transaction(Transaction::new_stake(&key, i64::max_value() - n, town.network.seed))
    }).collect();
    events.push(Event::Transaction(Transaction::new_stake_withdrawal(&key, 1, town.network.seed)));
    let num_hashes = town.network.hashes_per_turn;
    let entry = Entry { num_hashes, id: next_hash(&last, num_hashes, &events), events };
    let votes = vec![SignedVote { slot: 1, id: entry.id, ..vote.clone() }];
    Message::Page(Page { after: last, entries: vec![entry], votes })
}

/// A clock reading with that date in it. Nobody signed it like this, but it was read before anybody looked at that.
fn strange_date(key: &KeyPair) -> Vec<u8> {
    let bytes = good(serialize(&Message::Event(Event::new_timestamp(key, Utc.ymd(2018, 3, 28).and_hms(12, 0, 0)))));
    let (old, new) = (good(serialize(DATE)), good(serialize(STRANGE_DATE)));
    let place = found(bytes.windows(old.len()).position(|part| part == &old[..]));
    [&bytes[..place], &new, &bytes[place + old.len()..]].concat()
}

/// A payment before and after it was broken, for whoever watches.
fn show_one(breaker: &mut Breaker, key: &KeyPair) {
    let good_one = Event::Transaction(Transaction::new(key, KeyPair::new().pubkey(), 5, Hash::default()));
    let bytes = good(serialize(&good_one));
    for _ in 0..100_000 {
        let broken = breaker.change(&bytes, &bytes);
        if let Ok(Event::Transaction(Transaction { plan: Plan::Pay(Payment { tokens, .. }), .. })) = deserialize(&broken) {
            if tokens != 5 && broken.len() == bytes.len() {
                println!("  for example, a payment of 5 threads is {} bytes. with a few of them changed, it says {} threads.",
                    bytes.len(), tokens);
                return;
            }
        }
    }
}

/// Everything that one machine has at the end.
#[derive(PartialEq)]
struct State {
    history: Vec<Entry>,
    balances: Vec<i64>,
    hidden: u64,
}

fn state_of(node: &Node, people: &[PublicKey]) -> State {
    node.look(|machine| State {
        history: machine.history().to_vec(),
        balances: people.iter().map(|person| machine.balance(person)).collect(),
        hidden: machine.hidden_total(),
    })
}

/// Read the whole ledger from this machine. How long is the longest message with a page in it?
fn longest_page(node: &Node, town: &Town) -> usize {
    let (mut end, mut longest) = (None, 0);
    while end != Some(town.id()) {
        let page = found(node.look(|machine| machine.page(end)));
        end = Some(page.after);
        longest = longest.max(good(serialize(&Message::Page(page))).len());
    }
    longest
}

fn main() {
    let word = args().nth(1);
    match word.as_ref().map(|word| &word[..]) {
        // Each of the programs is this same one, with that word in front.
        Some(testnet_program::ONE) => testnet_program::run_with(&args_os().skip(1).collect::<Vec<OsString>>()),
        Some("programs") => {
            let folder = temp_dir().join(format!("loomi-broken-{}", id()));
            good(create_dir(&folder));
            let number = args().nth(2).map_or(1, |text| good(text.parse::<u64>().map_err(|_| "say a number after programs")));
            show(Some(&folder), number);
            good(remove_dir_all(&folder));
        }
        None => show(None, 1),
        Some(_) => give_up("say nothing after the name of this program, or the word programs"),
    }
}

/// An address that a machine can have again after it was killed. Systems give the ports above these to whoever asks.
fn free_addresses(count: usize) -> Vec<SocketAddr> {
    let first = 20_000 + (id() % 10_000) as u16;
    let addrs = (first..32_768).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(count).collect()
}

/// With a folder, the machines are programs that live in there. With another number, the messages break in other ways.
fn show(folder: Option<&Path>, number: u64) {
    let (bank, eve, baker) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let homes: Vec<Home> = folder.iter().flat_map(|folder| {
        let addrs = free_addresses(HONEST.len());
        addrs.into_iter().enumerate().map(move |(i, addr)| good(Home::create(&home_of(folder, i), addr)))
    }).collect();
    // A program finds its key in its folder.
    let mut keys: Vec<KeyPair> = (homes.len()..=HONEST.len()).map(|_| KeyPair::new()).collect();
    let sockets: Vec<UdpSocket> = keys.iter().map(|_| good(UdpSocket::bind("127.0.0.1:0"))).collect();
    let cards: Vec<Card> = homes.iter().map(|home| home.card().clone()).chain(keys.iter().zip(&sockets).map(|(key, socket)| {
        Card { key: key.pubkey(), address: good(socket.local_addr()) }
    })).collect();
    let stakes: HashMap<PublicKey, i64> = cards.iter().map(|card| (card.key, STAKE)).collect();
    let network = Network::open_with_stakes(&bank, BANK, &stakes, 0, PERIOD, 0).with_rules(VERSION);
    let invitation = Invitation::new(network.clone(), TURN, cards.clone());
    let town = Town {
        clock: invitation.clock(),
        stamps: Stamps::with_period(&network.seed, &stakes, PERIOD),
        network,
        cards,
        attackers: Arc::default(),
        read: Arc::default(),
    };
    println!("five people open a network. each has the same stake, and a turn takes 0.7 seconds. ann, ben, cat and dan switch \
        their machines on. the fifth is mallory, and she has other plans.");
    if folder.is_some() {
        println!("each of the four is the real machine program: a program of its own, with its own folder and its own ledger on \
            the disk.");
    }
    let mallory_key = found(keys.pop());
    let addrs: Vec<SocketAddr> = town.cards.iter().map(|card| card.address).collect();
    let mut sockets = sockets.into_iter();
    let nodes: Vec<Node> = keys.into_iter().zip(&mut sockets).map(|(key, socket)| town.start(key, socket, &addrs)).collect();
    let mallory = town.cards[HONEST.len()].clone();
    let honest = &town.cards[..HONEST.len()];
    let machines = match folder {
        None => Machines::Threads(nodes),
        Some(folder) => {
            homes.iter().for_each(|home| good(home.join(&invitation)));
            let guest = town.start(KeyPair::new(), good(UdpSocket::bind("127.0.0.1:0")), &addrs[..HONEST.len()]);
            let programs = Programs { folder: folder.to_path_buf(), running: Mutex::default(), guest };
            (0..HONEST.len()).for_each(|i| programs.start(i));
            Machines::Programs(programs)
        }
    };

    let bank_wallet = town.wallet(bank, honest);
    let gifts = [(eve.pubkey(), 1_000), (mallory.key, 5_000)];
    let gifts: Vec<Event> = gifts.iter().map(|(to, tokens)| bank_wallet.pay(*to, *tokens)).collect();
    if !gifts.iter().all(|gift| bank_wallet.prove(gift, PATIENCE).is_some()) {
        give_up("the first payments weren't written down");
    }
    let baker_keys = ReceiverKeys::from_keypair(&baker);
    let eve_keys = ReceiverKeys::from_keypair(&eve);
    let mut wallet = town.wallet(eve, honest);
    let hidden: Vec<Event> = (0..9).map(|_| wallet.hide(20)).collect();
    if !hidden.iter().all(|event| wallet.prove(event, PATIENCE).is_some()) {
        give_up("eve couldn't hide any money");
    }
    println!("eve has {} and a wallet. she hides {} of that, so that she can pay in private too.", threads(1_000), 9 * 20);
    // A new wallet has to read what happened since the opening once two periods are over. Mallory waits for that.
    town.wait_for_turn(2 * PERIOD + 2);

    // Mallory never runs a real machine. All she needs is its address, its key and its stake.
    let sent = Sent::default();
    let findings = Mutex::new(vec![]);
    let own_socket = found(sockets.next());
    let (quiet, open) = (good(UdpSocket::bind("127.0.0.1:0")), good(UdpSocket::bind("127.0.0.1:0")));
    let bad = [mallory.address, good(quiet.local_addr()), good(open.local_addr())];
    town.attackers.0.write().unwrap().extend(bad.iter());
    [&own_socket, &quiet].iter().for_each(|socket| good(socket.set_read_timeout(Some(Duration::from_millis(1)))));
    let vote = found(machines.window().look(|machine| machine.certain().cloned()));
    let me = Me::new(&mallory_key, &town.id());
    let mut breaker = Breaker::new(number);
    println!("\nnow mallory and two strangers begin. they take a good message of every kind, break it, and send it to one \
        of the four, again and again. mallory signs hers after that, so her signature is good and the rest isn't.");
    show_one(&mut breaker, &mallory_key);
    println!("  among them are four that used to work: a date that made a machine deaf for good, pieces of old turns that kept \
        it busy, stakes that crashed a wallet, and a turn so long that no wallet could read past it.\n");
    let own = Wire::locked(own_socket, me);
    let nameless = Wire::locked(quiet, Me::nobody(&town.id()));
    let (her_ears, their_ears, impossible) = (own.clone(), nameless.clone(), impossible_page(&town, &vote));
    let gang = Gang {
        strange_date: strange_date(&mallory_key),
        town: &town,
        machines: &machines,
        sent: &sent,
        findings: &findings,
        key: mallory_key,
        other_key: KeyPair::new(),
        own,
        nameless,
        open,
        breaker,
        events: vec![],
        messages: vec![],
    };

    let (start, mut paid) = (Instant::now(), (0, 0));
    let mut number = 0;
    let (mut proven, sightings) = (vec![], Mutex::new(vec![]));
    scope(|scope| {
        scope.spawn(|| gang.flood());
        scope.spawn(|| listen(&her_ears, &impossible, &sent));
        scope.spawn(|| listen(&their_ears, &impossible, &sent));
        let is_done = |number: usize| {
            number >= PAYMENTS && sent.count() >= BROKEN && sent.is_long_refused.load(Ordering::Relaxed)
                && machines.window().look(|machine| machine.stake(&mallory.key)) == 0
        };
        if let Machines::Programs(ref programs) = machines {
            let (town, sent, sightings) = (&town, &sent, &sightings);
            // What was settled at some moment, for the checker.
            scope.spawn(move || while !sent.is_over.load(Ordering::Relaxed) {
                let now = town.turn();
                let seen: Vec<_> = (0..HONEST.len()).filter_map(|i| programs.sighting(i, now)).collect();
                sightings.lock().unwrap().extend(seen);
                town.wait_for_turn(now + 1);
            });
        }
        while !is_done(number) {
            if start.elapsed() > PATIENCE * 4 {
                give_up("the flood took too long");
            }
            number += 1;
            if number == ASKS_MALLORY {
                ask_mallory_first(&town, &mallory);
            }
            if let Machines::Programs(ref programs) = machines {
                let crash = CRASHES.iter().find(|(before, _)| *before == number);
                crash.into_iter().for_each(|&(_, i)| drop(scope.spawn(move || programs.crash(i))));
            }
            let is_private = number % PRIVATE == 0;
            let (opening, hashes) = (&town.network.opening, town.network.hashes_per_turn);
            let mut began = Instant::now();
            loop {
                wallet.it_is(town.turn());
                let payment = if is_private {
                    // To pay in private, a wallet reads the whole ledger first. That isn't in the time below.
                    let purse = found(wallet.purse(opening, hashes, PATIENCE));
                    began = Instant::now();
                    found(wallet.pay_hidden(&purse, &baker_keys.address(), PRICE_PRIVATE))
                } else {
                    wallet.pay(baker.pubkey(), PRICE_OPEN)
                };
                // It asks for proof until there is some, or until nobody can write the payment down any more.
                let is_settled = loop {
                    if wallet.prove(&payment, 2 * TURN).is_some() {
                        break true;
                    }
                    if wallet.ask_for_rules(hashes, 2 * TURN) && wallet.is_too_late(&payment) {
                        break wallet.prove(&payment, 2 * TURN).is_some();
                    }
                    if began.elapsed() > PATIENCE {
                        give_up("a payment wasn't settled");
                    }
                };
                if is_settled {
                    proven.push(("eve".to_string(), payment.seal()));
                    break;
                }
                println!("payment {} ran out before anybody wrote it down. eve pays again", number);
            }
            if is_private {
                paid.1 += PRICE_PRIVATE;
            } else {
                paid.0 += PRICE_OPEN;
            }
            let took = began.elapsed().as_millis();
            println!("payment {}, {}: settled after {}.{} seconds. {} broken messages so far", number,
                if is_private { "in private" } else { "in the open" }, took / 1_000, took % 1_000 / 100, sent.count());
            sleep(PAUSE);
        }
        sent.is_over.store(true, Ordering::Relaxed);
    });
    let count = |count: &AtomicUsize| count.load(Ordering::Relaxed);
    println!("\nthat was {} broken messages in {} seconds.", sent.count(), start.elapsed().as_secs());
    if folder.is_none() {
        println!("the four machines read {} packets from mallory and the strangers. a long message takes several, and one that \
            came too fast can get lost.", count(&town.read));
    }
    println!("this is how many there were of the ones that used to break something:");
    println!("  a strange date: {}", count(&sent.dates));
    println!("  a piece of an old turn: {}", count(&sent.old_pieces));
    println!("  impossible stakes for a wallet: {}", count(&sent.impossible));
    println!("  a turn with {} payments, too long for a page: {}", TOO_MANY, count(&sent.long_turns));
    println!("  turns that mallory signed, with broken things in them: {}", count(&sent.strange_turns));

    let nodes = match machines {
        Machines::Threads(nodes) => nodes,
        Machines::Programs(programs) => {
            let paid = (paid.0, paid.1, number);
            let bakers = town.wallet(baker, honest);
            let people = vec![("eve", &wallet, eve_keys), ("the baker", &bakers, baker_keys)];
            check_programs(&town, programs, &invitation, people, paid, proven, sightings.into_inner().unwrap());
            say_what_is_missing();
            return;
        }
    };
    // Did anything break that mended itself?
    let mut all = findings.into_inner().unwrap();
    all.extend(nodes.iter().flat_map(|node| node.take_findings()).map(|(_, finding)| finding));
    let deaf = all.iter().filter(|finding| **finding == Finding::Deaf).count();
    if deaf > 0 || !nodes.iter().all(Node::is_running) {
        give_up("a part of a machine broke");
    }
    println!("all four machines are still on, and no part of them broke and had to start again.");

    println!("\na fifth machine comes in, with a new key. it only knows ann's address, and reads everything from the \
        first turn on, also what mallory wrote.");
    let newcomer = town.start(KeyPair::new(), good(UdpSocket::bind("127.0.0.1:0")), &addrs[..1]);
    let machines: Vec<&Node> = nodes.iter().chain(Some(&newcomer)).collect();
    let people = [wallet.pubkey(), baker.pubkey(), mallory.key, bank_wallet.pubkey()];
    let (waiting, after) = (Instant::now(), town.turn() + 3);
    let state = loop {
        // They don't all have the newest turn in the same moment.
        let states: Vec<State> = machines.iter().map(|node| state_of(node, &people)).collect();
        let is_far = |node: &&Node| node.look(|machine| machine.certain().map_or(false, |vote| vote.slot > after));
        if states.iter().all(|state| *state == states[0]) && machines.iter().all(is_far) {
            break states.into_iter().next();
        }
        if waiting.elapsed() > PATIENCE {
            give_up("the machines don't have the same history");
        }
        sleep(Duration::from_millis(20));
    };
    let state = found(state);
    let things: usize = state.history.iter().map(|entry| entry.events.len()).sum();
    println!("\nall five machines have the same {} turns with {} things in them, and the same balances:",
        state.history.len() - 2, things);
    let secret = Purse::new(&state.history, &baker.pubkey(), &baker_keys).total();
    println!("  the baker has {} in the open and {} in secret. eve paid exactly that, in {} payments.", state.balances[1], secret,
        number);
    if (state.balances[1], secret) != paid {
        give_up("the baker has something else than what eve paid");
    }
    let books = SecondBooks::count(&state.history, &town.network.stakes());
    if let Some((_, problem)) = books.problems.first() {
        give_up(&format!("the checker found something: {}", problem));
    }
    println!("  a checker of its own went through the ledger. every turn follows the rules, and no thread is missing or made up.");
    println!("  mallory had a fifth of the votes. she signed two things that can't both be true, the others caught her, and now \
        she has none.");
    let longest = longest_page(&nodes[0], &town);
    if longest > PACKET {
        give_up("there is a page that nobody can send");
    }
    println!("  the longest page of the ledger is {} bytes, and {} fit in a packet. so every wallet can read all of it.", longest,
        PACKET);
    nodes.into_iter().chain(Some(newcomer)).for_each(|node| drop(node.stop()));

    say_what_is_missing();
}

fn say_what_is_missing() {
    println!("\nwhat this doesn't show: these are four kinds of trouble that i know, and many broken messages made by chance. \
        there can be others that i don't know. somebody who sends far more than a computer can read still slows it down, and \
        all of this ran on one computer.");
}

/// The end of it if the machines are programs. A new one joins, all are killed, and then only the files count.
fn check_programs(
    town: &Town,
    programs: Programs,
    invitation: &Invitation,
    people: Vec<(&str, &Wallet, ReceiverKeys)>,
    paid: (i64, u64, usize),
    proven: Vec<(String, Vec<u8>)>,
    mut sightings: Vec<Sighting>,
) {
    let broke = |i: usize| programs.screen(i).lines().find(|line| {
        line.contains("listens broke") || line.contains("in this machine broke") || line.contains("panicked")
    }).map(|line| line.to_string());
    if let Some(line) = (0..HONEST.len()).filter_map(&broke).next() {
        give_up(&format!("a part of a machine broke. it said: {}", line));
    }
    if !programs.are_on() {
        give_up("a machine stopped by itself");
    }
    if (0..HONEST.len()).any(|i| programs.screen(i).contains("there seems to be a router")) {
        give_up("mallory made a machine tell its owner that there is a router");
    }
    println!("all four machines are still on, and no part of them broke and had to start again.");

    println!("\na fifth machine comes in, with a new key and an empty folder. it only knows ann's address, and reads everything \
        from the first turn on, also what mallory wrote.");
    let (last, door) = (HONEST.len(), town.cards[0].address);
    let address = found(free_addresses(1).pop());
    good(good(Home::create(&home_of(&programs.folder, last), address)).join_at(invitation, door));
    programs.start(last);
    let (began, after) = (Instant::now(), town.turn() + 3);
    while !(0..=last).all(|i| programs.sighting(i, 0).map_or(false, |seen| seen.turn > after)) {
        if began.elapsed() > PATIENCE {
            give_up("a machine doesn't get to where the others are");
        }
        sleep(Duration::from_millis(100));
    }
    let end = town.turn();
    sightings.extend((0..=last).filter_map(|i| programs.sighting(i, end)));

    // What the wallets say, for the checker to compare.
    let claims: Vec<Claim> = people.into_iter().map(|(who, wallet, keys)| Claim {
        who: who.to_string(),
        owner: wallet.pubkey(),
        keys,
        open: found(wallet.balance_of(&wallet.pubkey(), PATIENCE)) as u64,
        secret: found(wallet.purse(&town.network.opening, town.network.hashes_per_turn, PATIENCE)).total(),
        coins: vec![],
    }).collect();
    if !programs.are_on() || broke(last).is_some() {
        give_up("a machine stopped by itself");
    }
    (0..=last).for_each(|i| programs.kill(i));
    println!("\nall five are killed. from here on only the files in their folders count. a checker that believes no machine reads \
        all five ledgers. it also knows {} payments that eve had proof of, and what was settled at {} moments:", proven.len(),
        sightings.len());

    let ledgers: Vec<(String, PathBuf)> =
        (0..=last).map(|i| (name(i).to_string(), home_of(&programs.folder, i).join("ledger"))).collect();
    let patience = (PATIENCE.as_millis() / TURN.as_millis()) as u64;
    let (network, bakers) = (&town.network, (claims[1].open as i64, claims[1].secret));
    let verdict = judge(&Evidence {
        network, ledgers: ledgers.clone(), sightings, proven, claims, awake: vec![(0, end)], patience,
    });
    verdict.explain().iter().for_each(|line| println!("  {}", line));
    if !verdict.is_good() {
        give_up(&format!("the checker found something. the folders are still in {}", programs.folder.display()));
    }
    // The checker shares as little with the machines as it can. This one does it like the machines, and looks at what isn't
    // settled too.
    for (who, ledger) in &ledgers {
        let reader = network.machine(KeyPair::new()).unwrap_or_else(|_| give_up("the opening isn't valid"));
        let check_up = good(reader.check_ledger(ledger));
        if !check_up.is_whole() {
            give_up(&format!("the ledger of {} isn't whole: {}", who, check_up.explain().join(". ")));
        }
    }
    println!("\nthe files hold {} turns with {} things in them. check-ledger says that each of the five is whole.",
        verdict.settled.map_or(0, |turn| turn + 1), verdict.written);
    if bakers != (paid.0, paid.1) {
        give_up("the baker has something else than what eve paid");
    }
    println!("the baker has {} in the open and {} in secret. eve paid exactly that, in {} payments.", bakers.0, bakers.1, paid.2);
    if verdict.caught.iter().any(|one| one.liar == town.cards[last].key) {
        println!("mallory signed two things that can't both be true. that is in the ledger. of the {} that she put up, {} are \
            still locked, and she has no vote any more.", STAKE, verdict.stakes.get(&town.cards[last].key).cloned().unwrap_or(0));
    } else {
        give_up("mallory got away with it");
    }
}

/// Somebody new asks mallory first what they have, and then ann. If mallory is too slow, the wallet goes on without her,
/// and then somebody else tries.
fn ask_mallory_first(town: &Town, mallory: &Card) {
    if !(0..5).any(|_| hears_a_lie(town, mallory)) {
        give_up("no new wallet ever heard mallory's lie");
    }
    println!("a new wallet asked mallory first. she showed it stakes of {} threads, three times. it counted that as a \
        lie, asked ann, and got the right answer", i64::max_value());
}

fn hears_a_lie(town: &Town, mallory: &Card) -> bool {
    let key = KeyPair::new();
    let owner = key.pubkey();
    let wallet = town.wallet(key, &[mallory.clone(), town.cards[0].clone()]);
    if wallet.balance_of(&owner, PATIENCE) != Some(0) {
        give_up("a new wallet didn't get the right answer");
    }
    wallet.lies(&mallory.address) > 0
}
