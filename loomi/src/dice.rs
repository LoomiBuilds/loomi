//! The `dice` crate makes choices that can be made again. They all come from one number, so a run in which
//! something went wrong can be played once more. Anyone who knows the number knows every choice. So this is only
//! for trying things out, and never for a key or for anything that should stay hidden. Those come from
//! `commitment::random_bytes`.

use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct Dice {
    number: u64,
    name: String,
    count: u64,
}

impl Dice {
    /// With another name it makes other choices. So what one person does changes nothing for the next.
    pub fn new(number: u64, name: &str) -> Self {
        Dice { number, name: name.to_string(), count: 0 }
    }

    /// A number from 0 up to the one before `end`. That has to be above 0. The small ones come up a tiny bit more
    /// often if `end` is huge.
    pub fn below(&mut self, end: u64) -> u64 {
        let mut hasher = Sha256::default();
        hasher.input(b"loomi dice");
        hasher.input(&self.number.to_be_bytes());
        hasher.input(&self.count.to_be_bytes());
        hasher.input(self.name.as_bytes());
        self.count += 1;
        hasher.result()[..8].iter().fold(0, |number: u64, byte| number << 8 | u64::from(*byte)) % end
    }

    /// From `first` to `last`, and both can come up.
    pub fn between(&mut self, first: u64, last: u64) -> u64 {
        first + self.below(last - first + 1)
    }
}
