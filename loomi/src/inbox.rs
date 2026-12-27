//! The `inbox` crate holds what came in over the network until a machine gets to it.
//!
//! The computer itself only keeps a few packets for a program that is busy, and throws the rest
//! away without a word. Checking payments takes long, so in a flood most of them got lost like
//! that. Now a thread that does nothing else puts them in here at once.
//!
//! There are four piles. The machines of the network have their own, so whatever strangers send,
//! it can't take the room of a vote. And payments can wait, but a vote or a turn that comes too
//! late is of no use, so those have a pile for themselves and go first most of the time.
//! Solana's machines take in votes and payments through separate doors too, as far as I know.
//!
//! In each pile the senders take turns, one message each. A sender who has a thousand messages in
//! line makes others wait for one of them, not for all. That is Nagle's fair queueing. And when a
//! pile is full, whoever takes up the most room there loses their newest message, so there is
//! always room for someone who sends little. That comes from McKenney's stochastic fairness
//! queueing.
//!
//! A sender is an address here, and one person can have many, or make them up. So a stranger can
//! still slow down other strangers by pretending to be a crowd. With the address of a machine on
//! their packets, they could even get into its pile, and UDP does nothing against that. If the
//! machines lock what they say, see `wire`, that doesn't work any more.

use machine::Message;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::mem::size_of;
use std::net::SocketAddr;
use std::sync::{Condvar, Mutex, RwLock};
use std::time::Duration;

/// How many bytes one pile can hold. When more comes in, somebody loses something.
pub const MAX_PILE_BYTES: usize = 16 * 1024 * 1024;

/// How many urgent messages may go first in a row while others wait. If there were no end to it,
/// one bad machine could keep everybody from paying.
const URGENT_IN_A_ROW: usize = 8;

/// What one sender has in a pile.
#[derive(Default)]
struct Line {
    messages: VecDeque<(Message, usize)>,
    bytes: usize,
}

#[derive(Default)]
struct Pile {
    lines: HashMap<SocketAddr, Line>,
    /// Whose turn it is. Everyone with a line is in here once.
    order: VecDeque<SocketAddr>,
    /// The same senders, with how much room they take up. The biggest is last.
    sizes: BTreeSet<(usize, SocketAddr)>,
    bytes: usize,
}

impl Pile {
    /// Somebody's line became this much longer or shorter.
    fn resize(&mut self, from: SocketAddr, before: usize, after: usize) {
        self.sizes.remove(&(before, from));
        if after > 0 {
            self.sizes.insert((after, from));
        }
        self.bytes = self.bytes + after - before;
    }

    fn add(&mut self, message: Message, from: SocketAddr, bytes: usize) -> bool {
        // A tiny packet takes more room in memory than it did on the way.
        let bytes = bytes.max(size_of::<(Message, usize)>());
        let own = self.lines.get(&from).map_or(0, |line| line.bytes);
        while self.bytes + bytes > MAX_PILE_BYTES {
            match self.sizes.iter().next_back().cloned() {
                Some((most, biggest)) if most > own + bytes => self.drop_newest(biggest),
                _ => return false,
            }
        }
        let line = self.lines.entry(from).or_default();
        if line.messages.is_empty() {
            self.order.push_back(from);
        }
        line.messages.push_back((message, bytes));
        line.bytes += bytes;
        self.resize(from, own, own + bytes);
        true
    }

    fn drop_newest(&mut self, from: SocketAddr) {
        let line = self.lines.get_mut(&from).expect("they have a line");
        let (_, bytes) = line.messages.pop_back().expect("a line isn't empty");
        let before = line.bytes;
        line.bytes -= bytes;
        if line.messages.is_empty() {
            self.lines.remove(&from);
            self.order.retain(|sender| *sender != from);
        }
        self.resize(from, before, before - bytes);
    }

    fn take(&mut self) -> Option<(Message, SocketAddr)> {
        let from = self.order.pop_front()?;
        let line = self.lines.get_mut(&from).expect("they have a line");
        let (message, bytes) = line.messages.pop_front().expect("a line isn't empty");
        let before = line.bytes;
        line.bytes -= bytes;
        if line.messages.is_empty() {
            self.lines.remove(&from);
        } else {
            self.order.push_back(from);
        }
        self.resize(from, before, before - bytes);
        Some((message, from))
    }
}

#[derive(Default)]
struct Piles {
    /// Votes and turns from the machines of the network, and what they ask each other.
    urgent: Pile,
    /// How many of those went first since something else did.
    in_a_row: usize,
    /// What strangers ask, the payments that machines pass on, and those that strangers send.
    /// These three take turns.
    others: [Pile; 3],
    next: usize,
}

impl Piles {
    fn take(&mut self) -> Option<(Message, SocketAddr)> {
        if self.in_a_row < URGENT_IN_A_ROW {
            if let Some(urgent) = self.urgent.take() {
                self.in_a_row += 1;
                return Some(urgent);
            }
        }
        self.in_a_row = 0;
        for _ in 0..self.others.len() {
            let pile = self.next;
            self.next = (pile + 1) % self.others.len();
            if let Some(message) = self.others[pile].take() {
                return Some(message);
            }
        }
        self.urgent.take()
    }
}

/// The default one knows nobody, so everyone is a stranger.
#[derive(Default)]
pub struct Inbox {
    machines: RwLock<HashSet<SocketAddr>>,
    piles: Mutex<Piles>,
    arrived: Condvar,
}

impl Inbox {
    /// `machines` are the addresses of the other machines of the network.
    pub fn new(machines: &[SocketAddr]) -> Self {
        let inbox = Self::default();
        inbox.know(machines);
        inbox
    }

    /// From now on, these are the machines of the network.
    pub fn know(&self, machines: &[SocketAddr]) {
        *self.machines.write().unwrap() = machines.iter().cloned().collect();
    }

    /// Keep a message that was this many `bytes` long. False if there is no room for it.
    pub fn add(&self, message: Message, from: SocketAddr, bytes: usize) -> bool {
        let mut piles = self.piles.lock().unwrap();
        let is_payment = match message {
            Message::Event(_) | Message::Events(_) | Message::Quiet(_) => true,
            Message::Wish(_) | Message::QuietWish(_) => true,
            _ => false,
        };
        let is_machine = self.machines.read().unwrap().contains(&from);
        let has_room = match (is_machine, is_payment) {
            (true, false) => piles.urgent.add(message, from, bytes),
            (false, false) => piles.others[0].add(message, from, bytes),
            (true, true) => piles.others[1].add(message, from, bytes),
            (false, true) => piles.others[2].add(message, from, bytes),
        };
        self.arrived.notify_one();
        has_room
    }

    /// The next message. If there is none, wait this long.
    pub fn take(&self, patience: Duration) -> Option<(Message, SocketAddr)> {
        let mut piles = self.piles.lock().unwrap();
        if let Some(next) = piles.take() {
            return Some(next);
        }
        piles = self.arrived.wait_timeout(piles, patience).unwrap().0;
        piles.take()
    }
}
