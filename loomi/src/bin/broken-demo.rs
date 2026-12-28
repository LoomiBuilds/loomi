//! A network settles payments while thousands of broken messages come in. Some are from strangers. Others are from mallory,
//! who has a machine with a stake and signs whatever she likes. Four of these messages used to stop a machine or a
//! wallet, or hide a part of the ledger for good. Run it with `cargo run --bin broken-demo`. It takes about a minute and a half,
//! and makes new keys each time.
//!
//! The machines are the real program, each a process of its own with a folder of its own. They talk over connections of this
//! computer that are locked. How the messages are broken is in `breaker`. In the middle of the flood one machine is killed,
//! and starts again from what is in its folder. At the end one that wasn't there before comes in and reads everything.
//! Then all are switched off, and a checker that believes none of them reads the five folders, see `judge`.
//!
//! This doesn't prove that there is no message left that breaks something. It only shows that these don't.

extern crate bincode;
extern crate chrono;
extern crate solana;

#[path = "machine.rs"]
mod machine_program;

use bincode::{deserialize, serialize};
use chrono::prelude::*;
use solana::agreement::SignedVote;
use solana::breaker::{every_event, every_message, Breaker};
use solana::entry::{next_hash, Entry};
use solana::event::Event;
use solana::hash::Hash;
use solana::home::{Card, Home, Invitation};
use solana::key_file;
use solana::judge::{judge, Claim, Evidence, Sighting};
use solana::leader_schedule::LeaderSchedule;
use solana::machine::Message;
use solana::network_file::Network;
use solana::node::{Clock, Node};
use solana::noise::Me;
use solana::one_time_address::ReceiverKeys;
use solana::page::Page;
use solana::plan::{Payment, Plan};
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::spelled;
use solana::stamp::Stamps;
use solana::threads::threads;
use solana::transaction::Transaction;
use solana::turn::{Turn, TurnRules};
use solana::versions::VERSION;
use solana::wallet::Wallet;
use solana::wire::{Sender, Wire};
use std::collections::HashMap;
use std::env::{args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, OpenOptions};
use std::io::{copy, sink, stdin};
use std::net::{SocketAddr, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{scope, sleep, spawn};
use std::time::{Duration, Instant};

const HONEST: [&str; 4] = ["ann", "ben", "cat", "dan"];
const TURN: Duration = Duration::from_millis(700);
const PERIOD: u64 = 10;
const STAKE: i64 = 1_000;
const BANK: i64 = 100_000;

/// The flood goes on until there were at least so many payments and so many broken messages.
const PAYMENTS: usize = 12;
const BROKEN: usize = 20_000;

/// Whose machine is killed, and after how many more payments it starts again. The flood goes on for as many after that.
const KILLED: usize = 2;
const WITHOUT: usize = 4;

/// The first word for a process that is a machine.
const MACHINE: &str = "machine";

/// How long eve waits before she pays again, and how many broken messages go out at once.
const PAUSE: Duration = Duration::from_secs(1);
const AT_ONCE: usize = 24;
const BREATH: Duration = Duration::from_millis(25);

/// Every so many payments one is private. Before this payment, a new wallet asks mallory something.
const PRIVATE: usize = 4;
const ASKS_MALLORY: usize = 6;
const PRICE_OPEN: i64 = 3;
const PRICE_PRIVATE: u64 = 5;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// The most that fits into one packet.
const PACKET: usize = 65_507;

/// How many payments mallory puts into the turn that is too long.
const TOO_MANY: usize = 480;

const DATE: &str = "2018-03-28T12:00:00Z";
/// The library that read dates before stopped the thread that listens at this one.
const STRANGE_DATE: &str = "+262143-12-31T23:59:59-23:59";

fn good<T, E: Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up("this took too long, or something is missing"))
}

/// This switches off everything that is still running, because each `Running` is dropped on the way.
fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    resume_unwind(Box::new(()))
}

/// It is gone when the demo is over, also when something went wrong.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = remove_dir_all(&self.0);
    }
}

/// The program `machine`, with a folder of its own. What it says goes to a file next to that.
struct Running {
    process: Child,
    home: PathBuf,
    screen: PathBuf,
    /// How long the file was when this one started.
    from: usize,
}

impl Running {
    fn start(home: &Path) -> Self {
        let screen = home.with_extension("screen");
        let file = good(OpenOptions::new().create(true).append(true).open(&screen));
        let from = good(read_to_string(&screen)).len();
        let errors = good(file.try_clone());
        let mut command = Command::new(good(current_exe()));
        command.args(&[MACHINE, "start"]).arg(home);
        // It keeps the other end of this pipe open, and stops when that is gone. So no machine is left behind.
        let process = good(command.stdin(Stdio::piped()).stdout(file).stderr(errors).spawn());
        Running { process, home: home.to_path_buf(), screen, from }
    }

    fn ledger(&self) -> PathBuf {
        self.home.join("ledger")
    }

    /// Everything that it said, also before it was killed.
    fn said(&self) -> String {
        good(read_to_string(&self.screen))
    }

    /// The first line with this in it, since it was started.
    fn wait_for(&mut self, what: &str) -> String {
        let start = Instant::now();
        loop {
            let text = self.said();
            if let Some(line) = text[self.from..].lines().find(|line| line.contains(what)) {
                return line.to_string();
            }
            if !self.is_on() || start.elapsed() > PATIENCE {
                give_up(&format!("no {:?} in\n{}", what, text));
            }
            sleep(Duration::from_millis(50));
        }
    }

    /// Up to which turn everything is settled that it has itself, and how many things there are in that. It says so when
    /// something new was written.
    fn settled(&self) -> Option<(u64, usize)> {
        let text = self.said();
        let line = text[self.from..].lines().rfind(|line| line.starts_with("settled up to turn "))?;
        let mut numbers = line.split(|c: char| !c.is_ascii_digit()).filter_map(|number| number.parse().ok());
        Some((numbers.next()?, numbers.next()? as usize))
    }

    fn is_on(&mut self) -> bool {
        good(self.process.try_wait()).is_none()
    }

    /// Like pulling the plug, whatever it is doing right now.
    fn kill(&mut self) {
        good(self.process.kill());
        good(self.process.wait());
    }

    /// How many messages it skipped, as far as it said so. It begins at zero each time it starts.
    fn skipped(&self) -> usize {
        let (mut all, mut last) = (0, 0);
        for line in self.said().lines() {
            let count = line.strip_prefix("it skipped ").and_then(|rest| rest.split(' ').next()?.parse().ok());
            if let Some(count) = count {
                if count < last {
                    all += last;
                }
                last = count;
            }
        }
        all + last
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Town {
    invitation: Invitation,
    network: Network,
    clock: Clock,
    stamps: Stamps,
    /// The honest ones, and mallory's is the last.
    cards: Vec<Card>,
}

impl Town {
    fn turn(&self) -> u64 {
        self.clock.turn().unwrap_or(0)
    }

    fn id(&self) -> Hash {
        self.network.opening[1].id
    }

    /// Mallory needs to see the ledger. Anybody can have a machine without a stake that reads along, so she has one too.
    fn spy(&self) -> Node {
        let socket = good(UdpSocket::bind("127.0.0.1:0"));
        good(socket.set_read_timeout(Some(Duration::from_millis(10))));
        let machine = self.network.machine(KeyPair::new()).unwrap_or_else(|_| give_up("the opening isn't valid"));
        let addrs: Vec<SocketAddr> = self.cards[..HONEST.len()].iter().map(|card| card.address).collect();
        good(Node::start_locked(machine, socket, &addrs, self.clock))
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

/// When eve is done, or something went wrong, the others have to stop as well.
struct Over<'a>(&'a Sent);

impl<'a> Drop for Over<'a> {
    fn drop(&mut self) {
        self.0.is_over.store(true, Ordering::Relaxed);
    }
}

/// Everything that mallory and the strangers use.
struct Gang<'a> {
    town: &'a Town,
    spy: &'a Node,
    sent: &'a Sent,
    /// What the honest machines say.
    screens: Vec<PathBuf>,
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
    /// The payments for the turn that is too long. Signing them takes a while, so she does it before she has a turn.
    too_many: Vec<Event>,
}

impl<'a> Gang<'a> {
    /// Payments run out after a while, so this has to be done again and again.
    fn make_good_ones(&mut self) {
        let now = self.town.turn();
        let vote = found(self.spy.look(|machine| machine.certain().cloned()));
        let key = if self.is_refused() { &self.key } else { &self.other_key };
        self.events = every_event(key, &self.town.stamps, now, &vote);
        self.too_many = if self.is_refused() { vec![] } else {
            (0..TOO_MANY).map(|_| {
                Event::Transaction(Transaction::new(&self.key, self.key.pubkey(), 1, self.town.stamps.make(now)))
            }).collect()
        };
        let address = self.town.cards[0].address;
        let paper = self.town.invitation.to_bytes();
        let hashes = self.town.network.hashes_per_turn;
        let events = &self.events;
        let made = self.spy.look(|machine| every_message(machine, key, address, events, paper, now, hashes));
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
        if !self.is_refused() && self.spy.look(|machine| machine.leader(now)) == self.key.pubkey() {
            return;
        }
        let history = self.breaker.below(now.max(3) - 2);
        let id = self.spy.look(|machine| machine.history().get(history as usize + 1).map(|entry| entry.id));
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
        while began.elapsed() < TURN / 3 && self.spy.look(|machine| machine.history().len() as u64) < now + 2 {
            sleep(Duration::from_millis(5));
        }
        // If somebody missed a turn, she has to make up for it, or hers is refused for that.
        let (history, stakes): (Vec<Entry>, HashMap<PublicKey, i64>) = self.spy.look(|machine| {
            (machine.history().to_vec(), machine.staked().into_iter().map(|key| (key, machine.stake(&key))).collect())
        });
        let network = &self.town.network;
        let rules = TurnRules::new(found(LeaderSchedule::new(&stakes, network.seed)), network.hashes_per_turn);
        let is_first = !self.is_refused();
        let mut turns: Vec<Vec<Event>> = vec![];
        if is_first {
            turns.push(self.too_many.clone());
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
                if !self.is_refused() {
                    let refused = format!("{} signed turn ", spelled::open(&self.key.pubkey()));
                    let is_it = |line: &str| line.contains(&refused) && line.contains("can't be done");
                    let says_so = |screen: &PathBuf| good(read_to_string(screen)).lines().any(is_it);
                    self.sent.is_long_refused.store(self.screens.iter().any(says_so), Ordering::Relaxed);
                }
                if self.spy.look(|machine| machine.leader(now)) == self.key.pubkey() {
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

/// Six ports in a row that nobody uses. Two of these programs that start in the same moment have neighbouring numbers, so each
/// number has sixteen ports of its own.
fn free_addresses() -> Vec<SocketAddr> {
    let first = 20_000 + (id() % 600 * 16) as u16;
    let count = HONEST.len() as u16 + 2;
    let is_free = |port: u16| UdpSocket::bind(("127.0.0.1", port)).is_ok();
    let first = found((first..32_000).find(|port| (0..count).all(|i| is_free(port + i))));
    (first..first + count).map(|port| SocketAddr::from(([127, 0, 0, 1], port))).collect()
}

fn main() {
    // Every machine that this starts is this same program, with one more word in front.
    if args_os().nth(1).map_or(false, |word| word == MACHINE) {
        spawn(|| {
            let _ = copy(&mut stdin(), &mut sink());
            exit(0);
        });
        return machine_program::run(&args_os().skip(2).collect::<Vec<OsString>>());
    }
    let folder = Folder(temp_dir().join(format!("loomi-broken-demo-{}", id())));
    good(create_dir(&folder.0));
    show(&folder.0);
}

fn show(folder: &Path) {
    let (bank, baker) = (KeyPair::new(), KeyPair::new());
    let eve = good(key_file::open_or_create(&folder.join("eve")));
    let addrs = free_addresses();
    let homes: Vec<Home> = HONEST.iter().zip(&addrs).map(|(name, addr)| good(Home::create(&folder.join(name), *addr))).collect();
    let (mallory_key, her_address, door) = (KeyPair::new(), addrs[HONEST.len()], addrs[HONEST.len() + 1]);
    let mallory = Card { key: mallory_key.pubkey(), address: her_address };
    let cards: Vec<Card> = homes.iter().map(|home| home.card().clone()).chain(Some(mallory.clone())).collect();
    let stakes: HashMap<PublicKey, i64> = cards.iter().map(|card| (card.key, STAKE)).collect();
    let network = Network::open_with_stakes(&bank, BANK, &stakes, 0, PERIOD, 0).with_rules(VERSION);
    let invitation = Invitation::new(network.clone(), TURN, cards.clone());
    homes.iter().for_each(|home| good(home.join(&invitation)));
    let town = Town {
        clock: invitation.clock(),
        stamps: Stamps::with_period(&network.seed, &stakes, PERIOD),
        invitation,
        network,
        cards,
    };
    println!("five people open a network. each has the same stake, and a turn takes 0.7 seconds. ann, ben, cat and dan switch \
        their machines on. each is a program of its own, with its own folder. the fifth is mallory, and she has other plans.");
    let mut running: Vec<Running> = HONEST.iter().map(|name| Running::start(&folder.join(name))).collect();
    running.iter_mut().for_each(|machine| drop(machine.wait_for("it is on")));
    let honest = &town.cards[..HONEST.len()];

    let bank_wallet = town.wallet(bank, honest);
    let gifts = [(eve.pubkey(), 1_000), (mallory.key, 5_000)];
    let gifts: Vec<Event> = gifts.iter().map(|(to, tokens)| bank_wallet.pay(*to, *tokens)).collect();
    if !gifts.iter().all(|gift| bank_wallet.prove(gift, PATIENCE).is_some()) {
        give_up("the first payments weren't written down");
    }
    let baker_keys = ReceiverKeys::from_keypair(&baker);
    let eve_key = good(key_file::open_or_create(&folder.join("eve")));
    let mut wallet = town.wallet(eve_key, honest);
    let hidden: Vec<Event> = (0..9).map(|_| wallet.hide(20)).collect();
    if !hidden.iter().all(|event| wallet.prove(event, PATIENCE).is_some()) {
        give_up("eve couldn't hide any money");
    }
    println!("eve has {} and a wallet. she hides {} of that, so that she can pay in private too.", threads(1_000), 9 * 20);
    // A new wallet has to read what happened since the opening once two periods are over. Mallory waits for that.
    town.wait_for_turn(2 * PERIOD + 2);

    // Mallory never switches on the machine that has the stake. All she needs is its address and its key.
    let sent = Sent::default();
    let spy = town.spy();
    let start = Instant::now();
    while !spy.look(|machine| machine.certain().map_or(false, |vote| vote.slot > PERIOD)) {
        if start.elapsed() > PATIENCE {
            give_up("the machine that reads along doesn't get the ledger");
        }
        sleep(Duration::from_millis(50));
    }
    let own_socket = good(UdpSocket::bind(her_address));
    let (quiet, open) = (good(UdpSocket::bind("127.0.0.1:0")), good(UdpSocket::bind("127.0.0.1:0")));
    [&own_socket, &quiet].iter().for_each(|socket| good(socket.set_read_timeout(Some(Duration::from_millis(1)))));
    let vote = found(spy.look(|machine| machine.certain().cloned()));
    let me = Me::new(&mallory_key, &town.id());
    let mut breaker = Breaker::new(1);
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
        too_many: vec![],
        town: &town,
        spy: &spy,
        sent: &sent,
        screens: running.iter().map(|machine| machine.screen.clone()).collect(),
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
    // After which payment the machine was killed, and whether it is back.
    let (mut killed_at, mut is_back): (Option<usize>, bool) = (None, false);
    // What somebody saw settled on the way, and what eve had proof of. The checker looks if it is still there at the end.
    let (mut sightings, mut proven): (Vec<Sighting>, Vec<(String, Vec<u8>)>) = (vec![], vec![]);
    scope(|scope| {
        let over = Over(&sent);
        let flood = scope.spawn(|| gang.flood());
        scope.spawn(|| listen(&her_ears, &impossible, &sent));
        scope.spawn(|| listen(&their_ears, &impossible, &sent));
        let has_no_say = || spy.look(|machine| machine.stake(&mallory.key)) == 0;
        let is_done = |number: usize, killed_at: Option<usize>, is_back: bool| {
            is_back && number >= PAYMENTS.max(killed_at.unwrap_or(0) + 2 * WITHOUT) && sent.count() >= BROKEN
        };
        while !is_done(number, killed_at, is_back) {
            if start.elapsed() > PATIENCE * 4 {
                give_up("the flood took too long");
            }
            if flood.is_finished() {
                give_up("mallory's part broke down");
            }
            for (name, machine) in HONEST.iter().zip(&mut running) {
                if !machine.is_on() && (killed_at.is_none() || is_back || *name != HONEST[KILLED]) {
                    give_up(&format!("the machine of {} stopped by itself:\n{}", name, machine.said()));
                }
                sightings.extend(Sighting::read(name, &machine.ledger(), town.turn()));
            }
            // With mallory's stake still there, three of five wouldn't be enough to settle anything.
            if killed_at.is_none() && number >= ASKS_MALLORY && has_no_say() {
                running[KILLED].kill();
                killed_at = Some(number);
                println!("mallory was caught and has no say any more. in the middle of all this, somebody pulls the plug of {}'s \
                    machine", HONEST[KILLED]);
            }
            if killed_at.map_or(false, |at| number == at + WITHOUT) && !is_back {
                let home = running[KILLED].home.clone();
                running[KILLED] = Running::start(&home);
                is_back = true;
                let found = running[KILLED].wait_for("turns in its ledger");
                println!("{}'s machine is switched on again, while the flood goes on. it says: {}", HONEST[KILLED], found);
            }
            number += 1;
            if number == ASKS_MALLORY {
                ask_mallory_first(&town, &mallory);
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
        drop(over);
    });
    let count = |count: &AtomicUsize| count.load(Ordering::Relaxed);
    // The machines say this now and then, so it can be a few more.
    let skipped: usize = running.iter().map(Running::skipped).sum();
    println!("\nthat was {} broken messages in {} seconds. the four machines read {} messages that made no sense or were none of \
        their business, and skipped them. the rest looked good enough to be checked, or got lost on the way. this is how many \
        there were of the ones that used to break something:", sent.count(), start.elapsed().as_secs(), skipped);
    println!("  a strange date: {}", count(&sent.dates));
    println!("  a piece of an old turn: {}", count(&sent.old_pieces));
    println!("  impossible stakes for a wallet: {}", count(&sent.impossible));
    println!("  a turn with {} payments, too long for a page: {}", TOO_MANY, count(&sent.long_turns));
    println!("  turns that mallory signed, with broken things in them: {}", count(&sent.strange_turns));

    // Did anything break that mended itself?
    let broke = |machine: &Running| machine.said().contains("the part of it that listens broke");
    if running.iter().any(broke) || !running.iter_mut().all(Running::is_on) {
        give_up("a part of a machine broke");
    }
    println!("all four machines are still on, and no part of them broke by itself.");

    println!("\na fifth machine comes in, with a new key. it only knows ann's address, and reads everything from the \
        first turn on, also what mallory wrote.");
    let fay = good(Home::create(&folder.join("fay"), door));
    good(fay.join_at(&town.invitation, town.cards[0].address));
    running.push(Running::start(&folder.join("fay")));
    let names: Vec<&str> = HONEST.iter().cloned().chain(Some("fay")).collect();
    // Eve pays once more. When every machine has that and nothing less than another, fay has read all there is.
    let (waiting, after) = (Instant::now(), town.turn());
    wallet.it_is(after);
    let last_one = wallet.pay(baker.pubkey(), PRICE_OPEN);
    if wallet.prove(&last_one, PATIENCE).is_none() {
        give_up("the last payment wasn't settled");
    }
    proven.push(("eve".to_string(), last_one.seal()));
    paid.0 += PRICE_OPEN;
    loop {
        let settled: Vec<(u64, usize)> = running.iter().filter_map(Running::settled).collect();
        let is_there = |(turn, count): &(u64, usize)| *turn >= after && *count == settled[0].1;
        if settled.len() == names.len() && settled.iter().all(is_there) {
            break;
        }
        if waiting.elapsed() > PATIENCE {
            let said: Vec<String> = running.iter().map(Running::said).collect();
            give_up(&format!("not all machines got to the same turn:\n{}", said.join("\n---\n")));
        }
        sleep(Duration::from_millis(100));
    }
    let longest = longest_page(&spy, &town);
    drop(spy.stop());

    // Nobody can tell the checker anything now but the files.
    running.iter_mut().for_each(Running::kill);
    let ledgers: Vec<(String, PathBuf)> =
        names.iter().zip(&running).map(|(name, machine)| (name.to_string(), machine.ledger())).collect();
    let claim = |who: &str, key: &KeyPair, open: i64, secret: u64| Claim {
        who: who.to_string(), owner: key.pubkey(), keys: ReceiverKeys::from_keypair(key), open: open as u64, secret, coins: vec![],
    };
    // This is worked out from what eve did, and not from any ledger.
    let hidden = 9 * 20;
    let claims = vec![
        claim("the baker", &baker, paid.0, paid.1),
        claim("eve", &eve, 1_000 - hidden as i64 - paid.0, hidden - paid.1),
    ];
    let payments = proven.len();
    let verdict = judge(&Evidence { network: &town.network, ledgers, sightings, proven, claims, awake: vec![], patience: 0 });
    if !verdict.is_good() {
        give_up(&format!("the checker found something:\n{}", verdict.explain().join("\n")));
    }
    println!("\nthen the plug is pulled on all of them. a checker that believes no machine reads the five folders. all five \
        machines have the same history, with {} turns and {} things in it. it says:", found(verdict.settled) + 1, verdict.written);
    // It wasn't told when enough machines were on, so it can't say anything about that.
    verdict.explain().iter().filter(|line| !line.contains("the network went on")).for_each(|line| println!("  {}", line));
    println!("  the baker has {} in the open and {} in secret. eve paid exactly that, in {} payments, and no thread is missing or \
        made up.", paid.0, paid.1, payments);
    println!("  mallory had a fifth of the votes. she signed two things that can't both be true, the others caught her, and now \
        she has none.");
    if longest > PACKET {
        give_up("there is a page that nobody can send");
    }
    println!("  the longest page of the ledger is {} bytes, and {} fit in a packet. so every wallet can read all of it.", longest,
        PACKET);

    println!("\nwhat this doesn't show: these are four kinds of trouble that i know, and many broken messages made by chance. \
        there can be others that i don't know. somebody who sends far more than a computer can read still slows it down, and \
        all of this ran on one computer.");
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
