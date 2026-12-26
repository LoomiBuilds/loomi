//! The `rough_road` crate decides what goes wrong with messages on their way. Some get lost, some
//! arrive twice, and some are held up for so long that newer ones pass them.
//!
//! A real network does all of that, but rarely while somebody is looking. So this is for finding
//! out what happens to machines on a bad day. It is made with numbers from a simple formula
//! (SplitMix64, by Steele, Lea and Flood) that only look random: the same start gives the same bad
//! day again. They are no good for keys or anything else that should stay a secret.

#[derive(Debug, Clone)]
pub struct RoughRoad {
    state: u64,
    /// Of a hundred messages, how many get lost.
    pub lost: u64,
    /// Of a hundred that don't, how many come twice.
    pub repeated: u64,
    /// The longest that a message can be held up.
    pub delay: u64,
}

impl RoughRoad {
    pub fn new(start: u64, lost: u64, repeated: u64, delay: u64) -> Self {
        RoughRoad { state: start, lost, repeated, delay }
    }

    /// One that brings everything at once.
    pub fn smooth() -> Self {
        Self::new(0, 0, 0, 0)
    }

    /// A number below `limit`, which can't be 0.
    pub fn pick(&mut self, limit: u64) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut number = self.state;
        number = (number ^ (number >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        number = (number ^ (number >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (number ^ (number >> 31)) % limit
    }

    /// What happens to the next message: how long each copy of it takes to arrive. None are left
    /// if it got lost.
    pub fn send(&mut self) -> Vec<u64> {
        if self.pick(100) < self.lost {
            return vec![];
        }
        let copies = if self.pick(100) < self.repeated { 2 } else { 1 };
        (0..copies).map(|_| self.pick(self.delay + 1)).collect()
    }
}
