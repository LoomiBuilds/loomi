//! The `inbox` crate holds what came in over the network until a machine gets to it.
//!
//! The computer itself only keeps a few packets for a program that is busy, and throws the rest
//! away without a word. Checking payments takes long, so in a flood most of them got lost like
//! that. Now a thread that does nothing else puts them in here at once.
//!
//! There are two piles. Payments can wait, but a vote or a turn that comes too late is of no use.
//! So those go first, and however many payments come in, they can't take the room of a vote.
//! Solana's machines take in votes and payments through separate doors too, as far as I know.

use machine::Message;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How many bytes one pile can hold. What comes in after that is lost.
pub const MAX_PILE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Pile {
    messages: VecDeque<(Message, SocketAddr, usize)>,
    bytes: usize,
}

impl Pile {
    fn add(&mut self, message: Message, from: SocketAddr, bytes: usize) -> bool {
        let has_room = self.bytes + bytes <= MAX_PILE_BYTES;
        if has_room {
            self.bytes += bytes;
            self.messages.push_back((message, from, bytes));
        }
        has_room
    }

    fn take(&mut self) -> Option<(Message, SocketAddr)> {
        let (message, from, bytes) = self.messages.pop_front()?;
        self.bytes -= bytes;
        Some((message, from))
    }
}

#[derive(Default)]
struct Piles {
    urgent: Pile,
    payments: Pile,
}

impl Piles {
    fn take(&mut self) -> Option<(Message, SocketAddr)> {
        self.urgent.take().or_else(|| self.payments.take())
    }
}

#[derive(Default)]
pub struct Inbox {
    piles: Mutex<Piles>,
    arrived: Condvar,
}

impl Inbox {
    /// Keep a message that was this many `bytes` long. False if there is no room for it.
    pub fn add(&self, message: Message, from: SocketAddr, bytes: usize) -> bool {
        let mut piles = self.piles.lock().unwrap();
        let has_room = match message {
            Message::Event(_) | Message::Events(_) => piles.payments.add(message, from, bytes),
            _ => piles.urgent.add(message, from, bytes),
        };
        self.arrived.notify_one();
        has_room
    }

    /// The next message, first come first served in each pile. If there is none, wait this long.
    pub fn take(&self, patience: Duration) -> Option<(Message, SocketAddr)> {
        let mut piles = self.piles.lock().unwrap();
        if let Some(next) = piles.take() {
            return Some(next);
        }
        piles = self.arrived.wait_timeout(piles, patience).unwrap().0;
        piles.take()
    }
}
