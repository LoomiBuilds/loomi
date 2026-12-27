//! Cat pays ben in private, twice, and somebody listens right outside her door. The first time her machine
//! talks in the open, like all of them did at first. The second time everything is locked, she is behind a
//! home router, on a slow line that loses things, and her address changes while the payment is on its way.
//! Run it with `cargo run --bin wire-demo`. It takes about a minute, and makes new keys each time.
//!
//! The machines and the wallets are the real ones, and so is everything that the listener gets to see. The
//! router and the bad line are imitated, see `road`, because all of this runs on one computer.

extern crate bincode;
extern crate solana;

use bincode::deserialize;
use solana::entry::Entry;
use solana::event::Event;
use solana::home::Card;
use solana::machine::{Machine, Message};
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::one_time_address::ReceiverKeys;
use solana::purse::Purse;
use solana::road::{BadLine, Line, Road, Router};
use solana::signature::PublicKey;
use solana::two_views::explain_to_stranger;
use solana::wallet::Wallet;
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::process::exit;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

const NAMES: [&str; 3] = ["ann", "ben", "cat"];
const ANN: usize = 0;
const BEN: usize = 1;
const CAT: usize = 2;

const HASHES_PER_TURN: u64 = 50;
const PRICE: u64 = 12;
const GIFT: u64 = 50;
const PATIENCE: Duration = Duration::from_secs(120);

const LINE: Line = Line {
    delay: Duration::from_millis(200),
    shuffle: Duration::from_millis(100),
    lost: 50,
    is_narrow: true,
};

// The listener.

/// One packet that went by.
struct Note {
    bytes: Vec<u8>,
    is_out: bool,
    other: SocketAddr,
}

type Notes = Arc<Mutex<Vec<Note>>>;

/// A road with somebody next to it who writes down everything that goes by.
struct Tapped {
    road: Arc<dyn Road>,
    notes: Notes,
}

impl Tapped {
    fn note(&self, packet: &[u8], is_out: bool, other: SocketAddr) {
        self.notes.lock().unwrap().push(Note { bytes: packet.to_vec(), is_out, other });
    }
}

impl Road for Tapped {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        self.note(packet, true, to);
        self.road.send_to(packet, to)
    }

    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let (len, from) = self.road.recv_from(buffer)?;
        self.note(&buffer[..len], false, from);
        Ok((len, from))
    }

    fn has_more(&self) -> bool {
        self.road.has_more()
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.road.local_addr()
    }
}

/// The road of a machine that has a wallet at home with it. What those two say never goes out of the door.
struct AtHome {
    inside: UdpSocket,
    wallets: Mutex<HashSet<SocketAddr>>,
    outside: Arc<dyn Road>,
}

impl AtHome {
    fn new(outside: Arc<dyn Road>) -> Self {
        let inside = bind();
        good(inside.set_nonblocking(true));
        AtHome { inside, wallets: Mutex::default(), outside }
    }
}

impl Road for AtHome {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        if self.wallets.lock().unwrap().contains(&to) {
            return self.inside.send_to(packet, to);
        }
        self.outside.send_to(packet, to)
    }

    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        if let Ok((len, from)) = self.inside.recv_from(buffer) {
            self.wallets.lock().unwrap().insert(from);
            return Ok((len, from));
        }
        self.outside.recv_from(buffer)
    }

    fn has_more(&self) -> bool {
        self.outside.has_more()
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.outside.local_addr()
    }
}

/// What the listener can read in a packet, if it makes sense at all.
fn read(note: &Note) -> Option<Message> {
    deserialize(&note.bytes).ok()
}

fn events_in(message: Message) -> Vec<Event> {
    match message {
        Message::Event(event) | Message::Quiet(event) => vec![event],
        Message::Events(events) => events,
        _ => vec![],
    }
}

fn is_private_payment(event: &Event) -> bool {
    match *event {
        Event::RingPayment { .. } => true,
        _ => false,
    }
}

/// In a few words, or nothing for what would only be confusing here.
fn in_words(message: &Message) -> Option<String> {
    match *message {
        Message::Vote(ref vote) => Some(format!("i vote for turn {}", vote.slot - 1)),
        Message::Pledge(ref vote) => Some(format!("i won't go back on turn {}", vote.slot - 1)),
        Message::Piece(ref piece) => Some(format!("this is a piece of turn {}", piece.number)),
        Message::Quiet(ref event) if is_private_payment(event) => {
            Some("here is a private payment. pass it on quietly".to_string())
        }
        _ => None,
    }
}

/// A private payment that went out of the door and never came in. So it was made in there. This is all
/// the listener has to do.
fn made_here(notes: &[Note]) -> Option<Event> {
    let mut came_in = HashSet::new();
    for note in notes {
        let events = read(note).map_or(vec![], events_in);
        for event in events.into_iter().filter(is_private_payment) {
            if !note.is_out {
                came_in.insert(event.seal());
            } else if !came_in.contains(&event.seal()) {
                return Some(event);
            }
        }
    }
    None
}

// The network.

struct Demo {
    keys: Vec<Mint>,
    bank: Mint,
    opening: Vec<Entry>,
    stakes: HashMap<PublicKey, i64>,
    clock: Clock,
}

impl Demo {
    fn new() -> Self {
        // A mint is only used here because it can give the same key more than once.
        let keys: Vec<Mint> = NAMES.iter().map(|_| Mint::new(1)).collect();
        let bank = Mint::new(1_000);
        Demo {
            stakes: keys.iter().map(|key| (key.pubkey(), 10)).collect(),
            opening: bank.create_entries(),
            clock: Clock::new(SystemTime::now(), Duration::from_secs(1)),
            keys,
            bank,
        }
    }

    fn machine(&self, i: usize) -> Machine {
        let key = self.keys[i].keypair();
        good(Machine::new(key, &self.opening, &self.bank.seed(), &self.stakes, HASHES_PER_TURN)
            .map_err(|_| "the opening isn't valid"))
    }

    /// The wallet of whoever has this key. It only talks to machine `i`, at this address. The keys of the
    /// people here are those of their machines, only to keep this short.
    fn wallet(&self, key: &Mint, i: usize, address: SocketAddr, is_locked: bool) -> Wallet {
        let stakes = self.stakes.clone();
        let mut wallet = good(Wallet::new(key.keypair(), self.bank.seed(), stakes, &[address]));
        if is_locked {
            wallet.lock(&self.opening[1].id, &[Card { key: self.keys[i].pubkey(), address }]);
        }
        found(wallet.hand_to_one(PATIENCE));
        wallet
    }

    fn purse(&self, wallet: &Wallet) -> Purse {
        found(wallet.purse(&self.opening, HASHES_PER_TURN, PATIENCE))
    }

    /// Wait until there is this much in a wallet.
    fn wait_for(&self, wallet: &Wallet, tokens: u64) -> Purse {
        let start = Instant::now();
        loop {
            let purse = self.purse(wallet);
            if purse.total() == tokens {
                return purse;
            }
            if start.elapsed() > PATIENCE {
                give_up("the money didn't arrive");
            }
            sleep(Duration::from_millis(200));
        }
    }

    /// The turn that this was written down in, as far as that is settled.
    fn turn_of(&self, node: &Node, event: &Event) -> Option<usize> {
        node.look(|machine| {
            let slot = machine.certain().map_or(0, |vote| vote.slot as usize);
            let turns = machine.history().iter().skip(self.opening.len()).take(slot);
            turns.map(|entry| &entry.events).position(|events| events.contains(event))
        })
    }

    fn who(&self, addrs: &[SocketAddr], address: &SocketAddr) -> &'static str {
        addrs.iter().position(|addr| addr == address).map_or("somebody", |i| NAMES[i])
    }
}

fn bind() -> UdpSocket {
    let socket = good(UdpSocket::bind("127.0.0.1:0"));
    good(socket.set_read_timeout(Some(Duration::from_millis(10))));
    socket
}

fn wait_until<F: Fn() -> bool>(is_done: F) {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() > PATIENCE {
            give_up("this took too long");
        }
        sleep(Duration::from_millis(20));
    }
}

fn settled(node: &Node) -> u64 {
    node.look(|machine| machine.certain().map_or(0, |vote| vote.slot))
}

fn good<T, E: Display>(result: ::std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up("this took too long, or something is missing"))
}

fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    exit(1);
}

fn check(is_right: bool, problem: &str) {
    if !is_right {
        give_up(problem);
    }
}

fn main() {
    let demo = Demo::new();
    let (machines, first, addrs) = in_the_open(&demo);
    locked(&demo, machines, &first, addrs);
}

/// Returns the machines, the payment that the listener found out about, and where the machines are.
fn in_the_open(demo: &Demo) -> (Vec<Machine>, Event, Vec<SocketAddr>) {
    println!("ann, ben and cat have a machine each. it takes all three to settle anything. cat got {} in \
        secret from a bank, and she wants to pay ben {} of it, also in secret. somebody listens on the \
        wire outside her house.", GIFT, PRICE);
    let sockets: Vec<UdpSocket> = NAMES.iter().map(|_| bind()).collect();
    let addrs: Vec<SocketAddr> = sockets.iter().map(|socket| good(socket.local_addr())).collect();
    let notes = Notes::default();
    let mut inside = None;
    let nodes: Vec<Node> = sockets.into_iter().enumerate().map(|(i, socket)| {
        let mut road: Arc<dyn Road> = Arc::new(socket);
        if i == CAT {
            let home = AtHome::new(Arc::new(Tapped { road, notes: notes.clone() }));
            inside = Some(good(home.inside.local_addr()));
            road = Arc::new(home);
        }
        good(Node::start_open_on(demo.machine(i), road, &addrs, demo.clock))
    }).collect();
    let bank = demo.wallet(&demo.bank, ANN, addrs[ANN], false);
    let hidden = bank.hide_in_parts(&demo.purse(&bank), 800);
    hidden.iter().for_each(|event| drop(found(bank.prove(event, PATIENCE))));
    let cat = demo.wallet(&demo.keys[CAT], CAT, found(inside), false);
    let coins = demo.wait_for(&bank, 800);
    let gift = found(bank.pay_hidden(&coins, &cat.hidden_address(), GIFT));
    found(bank.prove(&gift, PATIENCE));
    let coins = demo.wait_for(&cat, GIFT);

    println!("\nfirst the old way: the machines talk in the open.\n");
    notes.lock().unwrap().clear();
    let ben = demo.keys[BEN].keypair();
    let to_ben = ReceiverKeys::from_keypair(&ben).address();
    let paid = found(cat.pay_hidden(&coins, &to_ben, PRICE));
    found(cat.prove(&paid, PATIENCE));
    sleep(Duration::from_secs(1));

    let heard = std::mem::replace(&mut *notes.lock().unwrap(), vec![]);
    let mut told = HashSet::new();
    for note in &heard {
        let words = read(note).and_then(|message| match message {
            // It comes back to her when somebody passes it on. That tells the listener nothing.
            Message::Quiet(_) if !note.is_out => None,
            message => in_words(&message),
        });
        // One of each kind and direction is enough.
        let kind = |words: &str| words.trim_end_matches(char::is_numeric).to_string();
        let words = words.filter(|words| told.insert((kind(words), note.is_out)));
        if let Some(words) = words.filter(|_| told.len() <= 7) {
            let other = demo.who(&addrs, &note.other);
            let (from, to) = if note.is_out { ("cat", other) } else { (other, "cat") };
            println!("  {} to {}: {}", from, to, words);
        }
    }
    let clear = heard.iter().filter(|note| read(note).is_some()).count();
    println!("\nthe listener could read {} of {} messages.", clear, heard.len());
    check(clear == heard.len(), "some messages in the open made no sense");
    let known = found(made_here(&heard));
    check(known == paid, "the listener found another payment");
    let turn = found(demo.turn_of(&nodes[ANN], &known));
    let history = nodes[ANN].look(|machine| machine.history().to_vec());
    let lines = explain_to_stranger(&history, &demo.bank.seed());
    println!("\none of them is a private payment. in the ledger it says:");
    println!("  {}", found(lines.iter().rev().find(|line| line.contains("secret"))).trim());
    println!("so the ledger doesn't tell who paid. but the listener heard it leave cat's house, before it \
        came in from anywhere. now they know that the private payment in turn {} is hers.", turn);
    drop((bank, cat));
    (nodes.into_iter().map(Node::stop).collect(), known, addrs)
}

fn locked(demo: &Demo, machines: Vec<Machine>, first: &Event, addrs: Vec<SocketAddr>) {
    println!("\nnow everyone starts their machine again, and it locks what it says. cat's machine is \
        behind a home router now, and nobody can call it first. its line is slow, mixes up the order, and \
        loses one packet in twenty and all that are too long.");
    let mut machines = machines.into_iter();
    let mut start = |i: usize| {
        let socket = good(UdpSocket::bind(addrs[i]));
        good(Node::start_locked(found(machines.next()), socket, &addrs[..2], demo.clock))
    };
    let (ann, ben) = (start(ANN), start(BEN));
    let notes = Notes::default();
    let router = Arc::new(Router::new(SocketAddr::from(([192, 168, 1, 7], 4_001)), false));
    let tapped = Tapped { road: router.clone(), notes: notes.clone() };
    let line = Arc::new(BadLine::new(Arc::new(tapped), LINE));
    let home = AtHome::new(line.clone());
    let inside = good(home.inside.local_addr());
    let before = settled(&ann);
    let machine = found(machines.next());
    let cat = good(Node::start_on(machine, Arc::new(home), &addrs[..2], demo.clock));
    let is_here = |node: &Node| {
        let door = router.outside().first().cloned();
        door.map_or(false, |door| node.others().contains(&door))
    };
    // Without her, nothing is settled. So this shows that she takes part.
    wait_until(|| is_here(&ann) && is_here(&ben) && settled(&ann) > before + 2);
    for news in cat.take_news() {
        println!("\nher machine says: {}.", news.explain());
    }
    [&ann, &ben].iter().for_each(|node| drop(node.take_news()));
    println!("\nit takes part: turn {} is settled, and that took her vote.", settled(&ann) - 1);

    let cats = demo.wallet(&demo.keys[CAT], CAT, inside, true);
    let bens = demo.wallet(&demo.keys[BEN], BEN, addrs[BEN], true);
    let coins = demo.wait_for(&cats, GIFT - PRICE);
    demo.wait_for(&bens, PRICE);
    println!("\ncat pays ben {} again.", PRICE);
    let (start, first_note) = (Instant::now(), notes.lock().unwrap().len());
    let paid = found(cats.pay_hidden(&coins, &bens.hidden_address(), PRICE));
    let old = found(router.outside().first().cloned());
    router.restart();
    println!("in the same moment her router starts again, and gives her another address.");
    wait_until(|| is_here(&ann) && is_here(&ben));
    let new = found(router.outside().first().cloned());
    check(old != new, "the address is still the same");
    for news in ann.take_news() {
        println!("  ann's machine says: {}.", news.explain());
    }
    found(cats.prove(&paid, PATIENCE));
    demo.wait_for(&bens, 2 * PRICE);
    println!("ben opens his wallet, and finds {} in it. that took {} seconds.", 2 * PRICE,
        start.elapsed().as_secs());
    let (all, lost) = line.count();
    println!("her line lost {} of {} packets on the way.", lost, all);

    println!("\nthis is what the listener wrote down right after she paid. the first 20 bytes of each only \
        say which line it is on, and count up, so they are left out:\n");
    let heard = std::mem::replace(&mut *notes.lock().unwrap(), vec![]);
    let moved = heard.iter().position(|note| note.is_out && note.bytes.len() > 1_000);
    for note in heard.iter().skip(moved.unwrap_or(0)).take(7) {
        let other = demo.who(&addrs, &note.other);
        let (from, to) = if note.is_out { ("cat", other) } else { (other, "cat") };
        let start: Vec<String> =
            note.bytes.iter().skip(20).take(16).map(|byte| format!("{:02x}", byte)).collect();
        println!("  {} to {}: {}... and so on, {} bytes", from, to, start.join(" "), note.bytes.len());
    }
    let clear = heard.iter().filter(|note| read(note).is_some()).count();
    println!("\nthe listener could read {} of {} messages. there is another private payment in the ledger, \
        and they didn't hear where it came from.", clear, heard.len());
    check(clear == 0 && made_here(&heard).is_none(), "the listener could read something");
    let has = |what: &[u8]| {
        heard.iter().any(|note| note.bytes.windows(what.len()).any(|part| part == what))
    };
    check(!has(&paid.seal()) && !has(&first.seal()), "a payment went by in the open");
    let names = demo.keys.iter().chain(Some(&demo.bank));
    check(!names.into_iter().any(|key| has(&key.pubkey())), "a name went by in the open");

    let slot = settled(&ann).min(settled(&ben)).min(settled(&cat)) as usize;
    let history = |node: &Node| {
        node.look(|machine| machine.history()[..slot + demo.opening.len()].to_vec())
    };
    let anns = history(&ann);
    check(anns == history(&ben) && anns == history(&cat), "the machines don't agree");
    println!("\nall three machines have the same {} turns.", slot);

    println!("\nwhat a listener still sees: which addresses talk, when, and about how much. they see her \
        old address and the new one, and can guess that it is the same house. when it gets busy there \
        right before a private payment is in the ledger, they can guess again. ann or ben can guess too, \
        because her machine hands the payment to one of them first. the router and the bad line are only \
        imitated here, and all of this ran on one computer.");
    drop((cats, bens));
    vec![ann, ben, cat].into_iter().for_each(|node| drop(node.stop()));
}
