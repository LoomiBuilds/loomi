//! The `bad_line` crate is a connection that can't be trusted. It loses some of what is sent over
//! it, brings some of it late and in another order, and some of it twice.
//!
//! Real networks do all of that, but hardly ever on one computer, and never when you are looking.
//! With this it happens as often as you like. The same seed makes the same trouble, as long as the
//! same things are sent. FoundationDB is tested in a simulated network like this, as far as I know.
//!
//! It has no clock. Time is a number that only goes up, in whatever unit the caller likes.

use hash::{extend_and_hash, Hash};
use std::collections::BTreeMap;

/// How much goes wrong. The first three are out of a hundred.
#[derive(Debug, Clone, Copy, Default)]
pub struct Trouble {
    pub lost: u64,
    pub late: u64,
    pub repeated: u64,
    /// The most time that something can be late.
    pub longest: u64,
}

/// What happened so far. Something can be repeated and also late.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mishaps {
    pub sent: usize,
    pub lost: usize,
    pub late: usize,
    pub repeated: usize,
}

pub struct BadLine<T> {
    /// It may be changed at any time. The default is a line where nothing goes wrong.
    pub trouble: Trouble,
    pub mishaps: Mishaps,
    seed: Hash,
    drawn: u64,
    /// By the time when it comes out, and then in the order in which it was sent.
    on_the_way: BTreeMap<(u64, u64), T>,
    placed: u64,
}

impl<T: Clone> BadLine<T> {
    pub fn new(seed: Hash, trouble: Trouble) -> Self {
        BadLine {
            trouble,
            mishaps: Mishaps::default(),
            seed,
            drawn: 0,
            on_the_way: BTreeMap::new(),
            placed: 0,
        }
    }

    /// A number below `end`.
    fn draw(&mut self, end: u64) -> u64 {
        self.drawn += 1;
        let random = extend_and_hash(&self.seed, &self.drawn.to_be_bytes());
        random[..8].iter().fold(0, |n, byte| n << 8 | u64::from(*byte)) % end
    }

    pub fn send(&mut self, item: T, now: u64) {
        self.mishaps.sent += 1;
        if self.draw(100) < self.trouble.lost {
            self.mishaps.lost += 1;
            return;
        }
        if self.draw(100) < self.trouble.repeated {
            self.mishaps.repeated += 1;
            self.place(item.clone(), now);
        }
        self.place(item, now);
    }

    fn place(&mut self, item: T, now: u64) {
        let mut arrival = now;
        if self.trouble.longest > 0 && self.draw(100) < self.trouble.late {
            self.mishaps.late += 1;
            arrival += 1 + self.draw(self.trouble.longest);
        }
        self.placed += 1;
        self.on_the_way.insert((arrival, self.placed), item);
    }

    /// Everything that comes out by now.
    pub fn arrived(&mut self, now: u64) -> Vec<T> {
        let later = self.on_the_way.split_off(&(now + 1, 0));
        let arrived = ::std::mem::replace(&mut self.on_the_way, later);
        arrived.into_iter().map(|(_, item)| item).collect()
    }
}
