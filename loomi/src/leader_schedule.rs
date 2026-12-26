//! The `leader_schedule` crate decides whose turn it is to write the history. Every machine
//! with the same history works out the same answer, so nobody has to be asked.
//!
//! The idea is Solana's leader schedule: turns are drawn at random, and holding twice the stake
//! gets you twice the turns on average. As far as I know, Solana draws them with a random number
//! generator, a few slots at a time, from stakes that settled well before. Here each turn is
//! drawn with one hash, and all of an account's balance counts as its stake.
//!
//! Whoever writes the entry that `seed` comes from can try several and keep the one that suits
//! them. This doesn't prevent that.

use hash::{extend_and_hash, Hash};
use signature::PublicKey;
use std::collections::HashMap;

pub struct LeaderSchedule {
    seed: Hash,
    /// Everyone with a stake, laid end to end on a line. The number is where their part ends.
    ends: Vec<(u128, PublicKey)>,
    total: u128,
}

impl LeaderSchedule {
    /// Take both from the same point in the history: the balances there, and the hash of its
    /// last entry. Payments made later don't change the turns. None if nobody has a stake.
    pub fn new(balances: &HashMap<PublicKey, i64>, seed: Hash) -> Option<Self> {
        // A HashMap has a different order on every machine, so sort.
        let mut stakes: Vec<_> = balances.iter().filter(|&(_, stake)| *stake > 0).collect();
        stakes.sort_by(|a, b| a.0.as_slice().cmp(b.0.as_slice()));

        let mut total = 0;
        let mut ends = vec![];
        for (owner, stake) in stakes {
            total += *stake as u128;
            ends.push((total, *owner));
        }
        if ends.is_empty() {
            return None;
        }
        Some(LeaderSchedule { seed, ends, total })
    }

    /// Whose turn is it? Pick a spot on the line, and see whose part it is in.
    pub fn leader(&self, turn: u64) -> PublicKey {
        let random = extend_and_hash(&self.seed, &turn.to_be_bytes());
        // 16 bytes is far more than any total, so the remainder favours nobody noticeably.
        let number = random[..16].iter().fold(0, |n: u128, byte| n << 8 | u128::from(*byte));
        let spot = number % self.total;
        let index = self.ends.iter().position(|&(end, _)| spot < end).unwrap();
        self.ends[index].1
    }
}
