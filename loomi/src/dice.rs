//! The `dice` crate makes choices that can be made again. All of them come from one number, so whoever has that
//! number gets the same ones. Never use this for a secret: a key from here could be worked out by anybody.
//!
//! FoundationDB is tested like this, with made-up days that can be played again from their number. There even
//! the time is made up. Here the programs are real, so what comes first can still differ between two runs.

use bincode::serialize;
use hash::hash;

pub struct Dice {
    number: u64,
    name: String,
    thrown: u64,
}

impl Dice {
    /// Everyone who has another `name` gets their own throws. So if one of them throws more often, that changes
    /// nothing for the others.
    pub fn new(number: u64, name: &str) -> Self {
        Dice { number, name: name.to_string(), thrown: 0 }
    }

    /// A number from `least` up to `most`, both included.
    pub fn throw(&mut self, least: u64, most: u64) -> u64 {
        let bytes = hash(&serialize(&("loomi dice", self.number, &self.name, self.thrown)).unwrap());
        self.thrown += 1;
        let number = bytes[..8].iter().fold(0, |number: u64, byte| number << 8 | u64::from(*byte));
        least + number % (most.max(least) - least + 1)
    }

    /// This happens so many times out of a hundred.
    pub fn happens(&mut self, percent: u64) -> bool {
        self.throw(1, 100) <= percent
    }

    /// One of so many, counted from zero.
    pub fn pick(&mut self, count: usize) -> usize {
        self.throw(0, count.max(1) as u64 - 1) as usize
    }
}
