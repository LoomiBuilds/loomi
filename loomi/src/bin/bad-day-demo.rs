//! Seven machines have a terrible day. One of them belongs to Mallory, who spends the same money
//! twice. Between the machines, three in ten messages get lost. One machine stops while it is
//! telling the others about its turn, and strangers flood all of them with junk. Meanwhile people
//! go on paying each other. Run it with `cargo run --bin bad-day-demo`. It usually takes less
//! than a minute, and makes new keys every time, so no two days are the same.
//!
//! Every machine has its own threads, socket and copy of the ledger. They run on one computer and
//! talk over its own local connection, which hardly ever loses anything. So there is a `Post`
//! between them that does it on purpose. People and strangers reach the machines directly.

extern crate bincode;
extern crate solana;

use bincode::{deserialize, serialize};
use solana::accountant::Accountant;
use solana::agreement::SignedVote;
use solana::entry::Entry;
use solana::event::Event;
use solana::hash::{hash, Hash};
use solana::leader_schedule::LeaderSchedule;
use solana::machine::{Machine, Message};
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::promises::PromiseFile;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::transaction::Transaction;
use solana::turn::TurnRules;
use solana::two_stories::TwoStories;
use solana::visitor::Visitor;
use solana::vote_tower::Tower;
use solana::wallet::Wallet;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::env::temp_dir;
use std::fs;
use std::net::{SocketAddr, UdpSocket};
use std::process::{exit, id};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

const MACHINES: usize = 7;
const HASHES_PER_TURN: u64 = 1_000;

/// These count from zero, but on the screen they count from one.
const THIEF: usize = 6;
const STOPPER: usize = 4;

/// How many of a hundred messages between machines get lost.
const LOST: u64 = 30;

/// How many of the others hear of its last turn before the one machine stops.
const HEARD: usize = 3;

/// How many turns it stays off.
const AWAY: u64 = 6;

const NAMES: [&str; 4] = ["alice", "dave", "erin", "frank"];
const GIFT: i64 = 500;
const LOOT: i64 = 900;

/// How many payments everyone makes at least.
const PAYMENTS: usize = 4;

const STRANGERS: usize = 3;

/// Stop with an error when something takes longer than this.
const PATIENCE: Duration = Duration::from_secs(150);

/// A program that is built to find mistakes in is many times slower, so it gets more time for a
/// turn, and less junk.
fn turn_length() -> Duration {
    Duration::from_millis(if cfg!(debug_assertions) { 1_000 } else { 300 })
}

/// How long each stranger waits before they send junk to everyone again.
fn junk_pause() -> Duration {
    Duration::from_millis(if cfg!(debug_assertions) { 100 } else { 5 })
}

fn give_up(what: &str) -> ! {
    println!("\n{} took too long, so something went wrong. i stop here.", what);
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
        sleep(Duration::from_millis(10));
    }
}

/// Something like "machines 1, 2 and 3".
fn list<'a, I: IntoIterator<Item = &'a usize>>(machines: I) -> String {
    let mut numbers: Vec<String> = machines.into_iter().map(|i| (i + 1).to_string()).collect();
    match numbers.pop() {
        Some(ref last) if !numbers.is_empty() => {
            format!("machines {} and {}", numbers.join(", "), last)
        }
        Some(last) => format!("machine {}", last),
        None => "nobody".to_string(),
    }
}

fn short(bytes: &[u8]) -> String {
    bytes[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn bind() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("a free port");
    socket.set_read_timeout(Some(Duration::from_millis(50))).expect("a socket can wait");
    socket
}

/// What carries the messages between the machines. Each machine knows the others only by a
/// mailbox here, so every message comes through.
struct Post {
    /// `mailboxes[a][b]` is where machine `a` sends what is meant for `b`.
    mailboxes: Vec<Vec<UdpSocket>>,
    machines: Vec<SocketAddr>,
    rules: TurnRules,
    stopper: PublicKey,
    is_stormy: AtomicBool,
    lost: AtomicUsize,
    carried: AtomicUsize,
    /// The next turn that the one machine writes is the one where it stops.
    will_stop: AtomicBool,
    /// How many others still hear of that turn.
    may_hear: AtomicUsize,
    /// The turn in which it stopped, while it is off.
    stopped: Mutex<Option<u64>>,
    is_over: AtomicBool,
}

impl Post {
    /// The mailboxes that machine `i` knows as the others.
    fn others(&self, i: usize) -> Vec<SocketAddr> {
        let others = (0..MACHINES).filter(|j| *j != i);
        others.map(|j| self.mailboxes[i][j].local_addr().expect("it is bound")).collect()
    }

    /// Did the machine stop at this moment, or before? Then nothing comes from it any more.
    fn is_silent(&self, message: &[u8]) -> bool {
        let mut stopped = self.stopped.lock().unwrap();
        if stopped.is_some() || !self.will_stop.load(Ordering::SeqCst) {
            return stopped.is_some();
        }
        let turn = match deserialize(message) {
            Ok(Message::Piece(piece)) => piece.number,
            _ => return false,
        };
        // It may also be passing on what somebody else wrote.
        if self.rules.schedule.leader(turn) != self.stopper {
            return false;
        }
        if self.may_hear.load(Ordering::SeqCst) == 0 {
            *stopped = Some(turn);
            return true;
        }
        self.may_hear.fetch_sub(1, Ordering::SeqCst);
        false
    }

    /// Carry what `from` sends to `to`, until the day is over.
    fn carry(&self, from: usize, to: usize) {
        let mut buffer = vec![0; 65_536];
        let mut dice: Hash = hash(&serialize(&(from as u64, to as u64)).unwrap());
        while !self.is_over.load(Ordering::Relaxed) {
            let (len, sender) = match self.mailboxes[from][to].recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            if sender != self.machines[from] || (from == STOPPER && self.is_silent(&buffer[..len])) {
                continue;
            }
            dice = hash(&dice);
            let roll = (u64::from(dice[0]) << 8 | u64::from(dice[1])) % 100;
            if self.is_stormy.load(Ordering::Relaxed) && roll < LOST {
                self.lost.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            self.carried.fetch_add(1, Ordering::Relaxed);
            // The other one sees this as coming from its own mailbox for `from`.
            let _ = self.mailboxes[to][from].send_to(&buffer[..len], self.machines[to]);
        }
    }
}

/// What everyone has to know before the day starts.
#[derive(Clone)]
struct Start {
    seed: Hash,
    opening: Vec<Entry>,
    stakes: HashMap<PublicKey, i64>,
    clock: Clock,
}

impl Start {
    fn rules(&self) -> TurnRules {
        let schedule = LeaderSchedule::new(&self.stakes, self.seed).expect("they have a stake");
        TurnRules::new(schedule, HASHES_PER_TURN)
    }

    fn machine(&self, key: &Mint) -> Machine {
        Machine::new(key.keypair(), &self.opening, &self.seed, &self.stakes, HASHES_PER_TURN)
            .expect("a good opening")
    }

    fn wallet(&self, key: KeyPair, machines: &[SocketAddr]) -> Wallet {
        Wallet::new(key, self.seed, self.stakes.clone(), machines).expect("a free port")
    }

    fn now(&self) -> u64 {
        self.clock.turn().unwrap_or(0)
    }

    fn say(&self, what: &str) {
        println!("  turn {}: {}", self.now(), what);
    }
}

/// Mallory's machine works like the others, until it is told to strike. Then it writes its next
/// turn twice, and tells half of the machines one story and the other half the other one.
struct Thief {
    start: Start,
    key: Mint,
    socket: UdpSocket,
    others: Vec<SocketAddr>,
    /// The same money, once for Bob and once for Carol.
    payments: [Event; 2],
    strike: Arc<AtomicBool>,
    struck: Sender<u64>,
}

impl Thief {
    fn tell(&self, message: &Message, others: &[SocketAddr]) {
        let bytes = serialize(message).unwrap();
        for other in others {
            let _ = self.socket.send_to(&bytes, other);
        }
    }

    /// False if its own ledger isn't up to date enough to write this turn.
    fn tell_two_stories(&self, history: &[Entry], now: u64) -> bool {
        let (rules, key) = (self.start.rules(), self.key.keypair());
        for (payment, half) in self.payments.iter().zip(self.others.chunks(3)) {
            let turn = match rules.write(history, &key, now, vec![payment.clone()]) {
                Some(turn) => turn,
                None => return false,
            };
            // It votes for both stories too. An honest machine would never sign that.
            let believed: Vec<Entry> = history.iter().chain(&turn.entries).cloned().collect();
            let mut tower = Tower::new(self.start.seed, HASHES_PER_TURN);
            let vote = SignedVote::new(&mut tower, &key, &believed).expect("a good history");
            // Say it a few times, because its messages get lost like all others.
            for _ in 0..3 {
                for piece in turn.cut(&key).expect("a small turn") {
                    self.tell(&Message::Piece(piece), half);
                }
                self.tell(&Message::Vote(vote.clone()), half);
            }
        }
        true
    }

    fn run(self, is_over: &AtomicBool) {
        let mut machine = self.start.machine(&self.key);
        let (mut buffer, mut last_turn, mut is_done) = (vec![0; 65_536], None, false);
        while !is_over.load(Ordering::Relaxed) {
            let now = self.start.now();
            if last_turn != Some(now) {
                last_turn = Some(now);
                let is_own = machine.leader(now) == self.key.pubkey();
                if is_own && !is_done && self.strike.load(Ordering::SeqCst)
                    && self.tell_two_stories(machine.history(), now)
                {
                    is_done = true;
                    let _ = self.struck.send(now);
                } else {
                    let said = Message::pack(machine.take_turn(now));
                    said.iter().for_each(|message| self.tell(message, &self.others));
                }
            }
            let (len, from) = match self.socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            // It doesn't answer people.
            let message = deserialize(&buffer[..len]).ok();
            if let Some(message) = message.filter(|_| self.others.contains(&from)) {
                let is_question = match message {
                    Message::Ask(_) | Message::Answered(_) => true,
                    _ => false,
                };
                let asker = [from];
                let receivers = if is_question { &asker[..] } else { &self.others[..] };
                for answer in machine.receive(message, now) {
                    self.tell(&answer, receivers);
                }
            }
        }
    }
}

/// Send junk to every machine, until the day is over. Returns how many messages that was.
fn flood(machines: &[SocketAddr], unpaid: &[Event], is_over: &AtomicBool) -> usize {
    let (socket, mut sent) = (bind(), 0);
    for payment in unpaid.iter().cycle() {
        if is_over.load(Ordering::Relaxed) {
            break;
        }
        // Bytes that mean nothing, a question about nothing, and money that isn't there.
        let junk = vec![
            vec![7; 900],
            serialize(&Message::Find(vec![7; 500])).unwrap(),
            serialize(&Message::Event(payment.clone())).unwrap(),
        ];
        for machine in machines {
            for bytes in &junk {
                sent += socket.send_to(bytes, machine).is_ok() as usize;
            }
        }
        sleep(junk_pause());
    }
    sent
}

/// Pay the others in turn, and wait each time for proof that it was written down. Returns who
/// was paid, and how much.
fn go_on_paying(
    start: &Start,
    own: usize,
    wallet: &Wallet,
    people: &[PublicKey],
    is_enough: &AtomicBool,
) -> Vec<(usize, i64)> {
    let mut paid = vec![];
    while paid.len() < PAYMENTS || !is_enough.load(Ordering::SeqCst) {
        let to = (own + 1 + paid.len() % (NAMES.len() - 1)) % NAMES.len();
        let tokens = 1 + ((own * 5 + paid.len() * 3) % 9) as i64;
        let before = start.now();
        let payment = wallet.pay(people[to], tokens);
        if wallet.prove(&payment, PATIENCE).is_none() {
            give_up("a payment");
        }
        let turns = match start.now() - before {
            1 => "1 turn".to_string(),
            turns => format!("{} turns", turns),
        };
        let (from, to_name) = (NAMES[own], NAMES[to]);
        start.say(&format!("{} has proof that {} got {}. it took {}.", from, to_name, tokens, turns));
        paid.push((to, tokens));
        sleep(turn_length());
    }
    paid
}

/// Bob and Carol each sell a bike for 900, and only hand it over when there is proof of the
/// money. True if there was. The first one to be sure tells the other by setting `is_settled`.
fn sell_a_bike(
    start: &Start,
    name: &str,
    wallet: &Wallet,
    payment: &Event,
    is_settled: &AtomicBool,
) -> bool {
    let begin = Instant::now();
    while begin.elapsed() < PATIENCE {
        // Ask once more after the other one was sure, or this could be too early.
        let is_last = is_settled.load(Ordering::SeqCst);
        if wallet.prove(payment, turn_length() * 3).is_some() {
            is_settled.store(true, Ordering::SeqCst);
            start.say(&format!("{} has proof of the 900, and hands over the bike.", name));
            return true;
        }
        if is_last {
            start.say(&format!("{} still has no proof of the 900, and keeps the bike.", name));
            return false;
        }
    }
    give_up("the sale of the bikes")
}

/// The six honest machines, and what happened to them so far.
struct Day {
    start: Start,
    post: Arc<Post>,
    keys: Vec<Mint>,
    nodes: Vec<Option<Node>>,
    promises: std::path::PathBuf,
    caught: BTreeSet<usize>,
}

impl Day {
    fn switch_on(&mut self, i: usize, socket: UdpSocket) {
        let mut machine = self.start.machine(&self.keys[i]);
        if i == STOPPER {
            machine.keep_promises(&self.promises).expect("a file for promises");
        }
        let node = Node::start(machine, socket, &self.post.others(i), self.start.clock);
        self.nodes[i] = Some(node.expect("a machine that starts"));
    }

    /// Ask something of every machine that is on.
    fn look<T, F: Fn(&Machine) -> T>(&self, question: F) -> Vec<(usize, T)> {
        let nodes = self.nodes.iter().enumerate();
        let nodes = nodes.filter_map(|(i, node)| node.as_ref().map(|node| (i, node)));
        nodes.map(|(i, node)| (i, node.look(&question))).collect()
    }

    /// The proof against somebody that this machine has.
    fn proof_against(&self, liar: &PublicKey) -> Vec<(usize, Option<TwoStories>)> {
        self.look(|machine| {
            machine.caught().into_iter().find(|stories| stories.liar() == *liar).cloned()
        })
    }

    /// Play the bad part of the day, until the thief was caught by everyone and the machine that
    /// stopped is back.
    fn go_through(
        &mut self,
        struck: &Receiver<u64>,
        is_struck: &AtomicBool,
        (bob, carol): (PublicKey, PublicKey),
    ) {
        let thief = self.keys[THIEF].pubkey();
        let mut theft = None;
        let (mut for_bob, mut for_carol) = (BTreeSet::new(), BTreeSet::new());
        let (mut has_told, mut stopped, mut is_back) = (false, None, false);
        let begin = Instant::now();
        while !(is_back && has_told && self.caught.len() == THIEF) {
            if begin.elapsed() > PATIENCE {
                give_up("the bad part of the day");
            }
            let now = self.start.now();
            if let Ok(turn) = struck.try_recv() {
                theft = Some(turn);
                self.start.say("it is machine 7's turn, and it writes that turn twice. to three \
                    machines it says that bob got the 900, and to three that carol did.");
            }

            // For a moment they may not agree who has the money.
            for (i, (bob, carol)) in self.look(|m| (m.balance(&bob), m.balance(&carol))) {
                if bob > 0 && !has_told {
                    for_bob.insert(i);
                }
                if carol > 0 && !has_told {
                    for_carol.insert(i);
                }
            }
            if !has_told && theft.map_or(false, |turn| now > turn) {
                has_told = true;
                self.start.say(&format!("who believed which story by then? bob's: {}. \
                    carol's: {}.", list(&for_bob), list(&for_carol)));
                is_struck.store(true, Ordering::SeqCst);
            }

            for (i, proof) in self.proof_against(&thief) {
                if proof.is_some() && self.caught.insert(i) {
                    self.start.say(&format!("machine {} has proof that machine 7 lied.", i + 1));
                }
            }

            let silent = *self.post.stopped.lock().unwrap();
            if let Some(turn) = silent.filter(|_| stopped.is_none()) {
                // Everything that it knew goes away here. Only the file is left.
                drop(self.nodes[STOPPER].take().expect("it was on").stop());
                self.caught.remove(&STOPPER);
                stopped = Some(now);
                self.start.say(&format!("machine 5 stops while it tells the others about turn {}. \
                    only {} messages got out, and it forgets everything it knew.", turn, HEARD));
            }
            if !is_back && stopped.map_or(false, |turn| now >= turn + AWAY) {
                is_back = true;
                let old = PromiseFile::new(&self.promises).read().expect("a whole file");
                let old = old.and_then(|promises| promises.last_written).expect("it wrote a turn");
                self.start.say(&format!("machine 5 is switched on again. it only has a small file \
                    that says: i wrote turn {} already, so i must not write it again.", old));
                let socket = UdpSocket::bind(self.post.machines[STOPPER]).expect("its old address");
                self.post.will_stop.store(false, Ordering::SeqCst);
                *self.post.stopped.lock().unwrap() = None;
                self.switch_on(STOPPER, socket);
            }
            sleep(Duration::from_millis(5));
        }
        let end = self.start.now();
        wait_for("machine 5's way back", || {
            let certain = self.look(|m| m.certain().map_or(0, |vote| {
                let here = m.history().iter().any(|entry| entry.id == vote.id);
                if here { vote.slot } else { 0 }
            }));
            certain.iter().find(|(i, slot)| *i == STOPPER && *slot >= end).map(|_| ())
        });
        self.start.say("machine 5 asked the others for all it missed, and is up to date.");
    }
}

fn main() {
    let folder = temp_dir().join(format!("loomi-bad-day-demo-{}", id()));
    fs::create_dir_all(&folder).unwrap();
    let mint = Mint::new(10_000);
    let keys: Vec<Mint> = (0..MACHINES).map(|_| Mint::new(10)).collect();
    let start = Start {
        seed: mint.seed(),
        opening: mint.create_entries(),
        stakes: keys.iter().map(|key| (key.pubkey(), 10)).collect(),
        clock: Clock::new(SystemTime::now(), turn_length()),
    };

    println!("seven machines start, and take turns writing one ledger. machine 7 is mallory's.");
    let sockets: Vec<UdpSocket> = (0..MACHINES).map(|_| bind()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let post = Arc::new(Post {
        mailboxes: (0..MACHINES).map(|_| (0..MACHINES).map(|_| bind()).collect()).collect(),
        machines: addrs.clone(),
        rules: start.rules(),
        stopper: keys[STOPPER].pubkey(),
        is_stormy: AtomicBool::new(false),
        lost: AtomicUsize::new(0),
        carried: AtomicUsize::new(0),
        will_stop: AtomicBool::new(false),
        may_hear: AtomicUsize::new(HEARD),
        stopped: Mutex::new(None),
        is_over: AtomicBool::new(false),
    });
    let mut carriers = vec![];
    for from in 0..MACHINES {
        for to in (0..MACHINES).filter(|to| *to != from) {
            let post = post.clone();
            carriers.push(spawn(move || post.carry(from, to)));
        }
    }

    let (mallory, bob, carol) = (KeyPair::new(), KeyPair::new(), KeyPair::new());
    let (m, b, c) = (mallory.pubkey(), bob.pubkey(), carol.pubkey());
    let pay = |from: &KeyPair, to, tokens| {
        Event::Transaction(Transaction::new(from, to, tokens, start.seed))
    };
    let payments = [pay(&mallory, b, LOOT), pay(&mallory, c, LOOT)];
    let strike = Arc::new(AtomicBool::new(false));
    let (sender, struck) = channel();
    let mut sockets = sockets.into_iter();
    let mut day = Day {
        start: start.clone(),
        post: post.clone(),
        nodes: (0..MACHINES).map(|_| None).collect(),
        promises: folder.join("promises"),
        caught: BTreeSet::new(),
        keys,
    };
    (0..THIEF).zip(&mut sockets).for_each(|(i, socket)| day.switch_on(i, socket));
    let thief = Thief {
        start: start.clone(),
        key: deserialize(&serialize(&day.keys[THIEF]).unwrap()).unwrap(),
        socket: sockets.next().expect("the last one"),
        others: post.others(THIEF),
        payments: payments.clone(),
        strike: strike.clone(),
        struck: sender,
    };
    // A socket that waits long would make it miss its turn.
    thief.socket.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
    let is_over = Arc::new(AtomicBool::new(false));
    let thief_over = is_over.clone();
    let thief = spawn(move || thief.run(&thief_over));

    println!("\nthe bank gives four people {} each, and mallory {}.", GIFT, LOOT);
    let wallets: Vec<Wallet> =
        NAMES.iter().map(|_| start.wallet(KeyPair::new(), &addrs)).collect();
    let people: Vec<PublicKey> = wallets.iter().map(|wallet| wallet.pubkey()).collect();
    let bank = start.wallet(mint.keypair(), &addrs);
    let mut gifts: Vec<Event> = people.iter().map(|person| bank.pay(*person, GIFT)).collect();
    gifts.push(bank.pay(m, LOOT));
    if !gifts.iter().all(|gift| bank.prove(gift, PATIENCE).is_some()) {
        give_up("a gift");
    }

    println!("\nnow it gets bad. {} in 100 messages between the machines get lost, and {} \
        strangers send junk to all of them as fast as this program lets them.", LOST, STRANGERS);
    let junk = |_| {
        let poor = KeyPair::new();
        let unpaid: Vec<Event> = (1..101).map(|tokens| pay(&poor, b, tokens)).collect();
        let (addrs, is_over) = (addrs.clone(), is_over.clone());
        let from = poor.pubkey();
        (from, spawn(move || flood(&addrs, &unpaid, &is_over)))
    };
    let strangers: Vec<(PublicKey, JoinHandle<usize>)> = (0..STRANGERS).map(junk).collect();
    post.is_stormy.store(true, Ordering::SeqCst);
    post.will_stop.store(true, Ordering::SeqCst);
    strike.store(true, Ordering::SeqCst);

    let is_enough = Arc::new(AtomicBool::new(false));
    let payers: Vec<_> = wallets.into_iter().enumerate().map(|(own, wallet)| {
        let (start, people, is_enough) = (start.clone(), people.clone(), is_enough.clone());
        spawn(move || go_on_paying(&start, own, &wallet, &people, &is_enough))
    }).collect();
    let (is_struck, is_settled) =
        (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let sellers = vec![("bob", bob), ("carol", carol)].into_iter().zip(&payments);
    let sellers: Vec<_> = sellers.map(|((name, key), payment)| {
        let (start, wallet, payment) = (start.clone(), start.wallet(key, &addrs), payment.clone());
        let (is_struck, is_settled) = (is_struck.clone(), is_settled.clone());
        spawn(move || {
            wait_for("the theft", || Some(()).filter(|_| is_struck.load(Ordering::SeqCst)));
            sell_a_bike(&start, name, &wallet, &payment, &is_settled)
        })
    }).collect();

    day.go_through(&struck, &is_struck, (b, c));
    let sold: Vec<bool> = sellers.into_iter().map(|seller| seller.join().unwrap()).collect();
    assert_eq!(sold.iter().filter(|sold| **sold).count(), 1, "the same money was spent twice");
    is_enough.store(true, Ordering::SeqCst);
    let mut expected = vec![GIFT; NAMES.len()];
    let mut count = 0;
    for (own, payer) in payers.into_iter().enumerate() {
        for (to, tokens) in payer.join().unwrap() {
            expected[own] -= tokens;
            expected[to] += tokens;
            count += 1;
        }
    }
    let (lost, carried) = (post.lost.load(Ordering::SeqCst), post.carried.load(Ordering::SeqCst));

    println!("\nthe day is over, and the machines hear each other again.");
    is_over.store(true, Ordering::SeqCst);
    let (poor, junk): (HashSet<PublicKey>, Vec<usize>) =
        strangers.into_iter().map(|(from, thread)| (from, thread.join().unwrap())).unzip();
    thief.join().unwrap();
    post.is_stormy.store(false, Ordering::SeqCst);
    println!("  {} messages between the machines got lost, and {} arrived.", lost, carried);
    println!("  strangers sent {} pieces of junk.", junk.iter().sum::<usize>());
    println!("  the four people made {} payments, and have proof of every one.", count);

    println!("\nthis is the proof against machine 7. it signed both of these:");
    let liar = day.keys[THIEF].pubkey();
    let proofs = day.proof_against(&liar);
    match proofs[0].1.as_ref().expect("it was caught") {
        TwoStories::Turns { turns, .. } => for turn in turns {
            let (id, sig) = (short(&turn.id), short(&turn.sig));
            println!("  turn {} ends with {}. signed: {}", turn.number, id, sig);
        },
        TwoStories::Votes(votes) | TwoStories::Pledges(votes) => for vote in votes {
            println!("  my vote: after turn {} the ledger ends with {}. signed: {}",
                vote.slot - 1, short(&vote.id), short(&vote.sig));
        },
    }
    let good = proofs.iter().filter(|(_, proof)| proof.as_ref().map_or(false, |p| p.verify()));
    let good: Vec<usize> = good.map(|(i, _)| *i).collect();
    println!("  only one of them can be true. {} have proof like this, and anyone can \
        check it with machine 7's public key.", list(&good));
    assert_eq!(good.len(), THIEF, "somebody never heard who lied");
    let blamed = day.look(|m| m.caught().iter().filter(|stories| stories.liar() != liar).count());
    assert!(blamed.iter().all(|(_, count)| *count == 0), "an honest machine was blamed");
    println!("  nobody has anything against machine 5, because it kept to its file.");

    println!("\nwhat does each machine say that people have?");
    expected.extend(sold.iter().map(|sold| if *sold { LOOT } else { 0 }));
    expected.push(0);
    expected.push(mint.tokens - LOOT - GIFT * NAMES.len() as i64);
    let everyone: Vec<PublicKey> =
        people.iter().cloned().chain(vec![b, c, m, mint.pubkey()]).collect();
    let names: Vec<&str> =
        NAMES.iter().cloned().chain(vec!["bob", "carol", "mallory", "the bank"]).collect();
    let end = start.now();
    let certain = wait_for("the end of the day", || {
        let all = day.look(|machine| {
            let vote = machine.certain().filter(|vote| vote.slot > end)?;
            let is_here = machine.history().iter().any(|entry| entry.id == vote.id);
            Some(machine.history()[..2 + end as usize].to_vec()).filter(|_| is_here)
        });
        let all: Option<Vec<Vec<Entry>>> = all.into_iter().map(|(_, history)| history).collect();
        all.filter(|all| all.iter().all(|history| *history == all[0]))
    });
    for (i, has) in day.look(|m| everyone.iter().map(|who| m.balance(who)).collect::<Vec<_>>()) {
        let amounts: Vec<String> =
            names.iter().zip(&has).map(|(name, tokens)| format!("{} {}", name, tokens)).collect();
        println!("  machine {}: {}", i + 1, amounts.join(", "));
        assert_eq!(has, expected, "money is missing");
    }
    println!("  that is what it should be after all payments. the first {} turns are the same on \
        all {} machines.", certain[0].len() - 2, certain.len());

    println!("\nsomeone who has no copy reads the whole ledger, and works out all the money again.");
    let explorer = Visitor::new(start.stakes.clone(), &addrs).unwrap();
    let history = explorer.whole_history(&start.opening, HASHES_PER_TURN, PATIENCE);
    let history = history.unwrap_or_else(|| give_up("reading the ledger"));
    let acc = Accountant::replay(&history, &start.seed, None).expect("the ledger doesn't add up");
    let is_junk = |event: &&Event| match **event {
        Event::Transaction(ref tr) => poor.contains(&tr.from),
        _ => false,
    };
    let written = history.iter().flat_map(|entry| &entry.events).filter(is_junk).count();
    let total = acc.balances.values().sum::<i64>();
    println!("  there were {} at the start, and there are {} now. {} payments from the strangers \
        are in it.", mint.tokens, total, written);
    assert_eq!((total, written), (mint.tokens, 0));
    println!("\nwhat this doesn't show: all of it ran on one computer, and only one machine in \
        seven lied. if a third of them lied together, they could break this.");

    day.nodes.into_iter().flatten().for_each(|node| drop(node.stop()));
    post.is_over.store(true, Ordering::SeqCst);
    carriers.into_iter().for_each(|carrier| carrier.join().unwrap());
    fs::remove_dir_all(&folder).unwrap();
}
