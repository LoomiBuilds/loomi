//! The `checked` crate remembers which events a machine has already checked. The same payment
//! comes in many times: from the wallet, which asks until it's written, from other machines, and
//! in the turn of whoever wrote it. The proofs of a hidden payment take long, so once is enough.
//!
//! Only good events are remembered, and only what `Event::verify` says, which is the same
//! forever. Whether the coins are still there is up to the ledger, and is always looked up again.
//! Bitcoin keeps such a memory of signatures. Each machine has its own and trusts no other.

use bincode::serialize;
use event::Event;
use hash::{hash, Hash};
use rayon::prelude::*;
use std::collections::{HashSet, VecDeque};

/// How many events to remember. The oldest one makes room for a new one.
const MAX_CHECKED: usize = 20_000;

#[derive(Default)]
pub struct Checked {
    known: HashSet<Hash>,
    /// The same ones, the oldest first.
    order: VecDeque<Hash>,
    count: usize,
}

impl Checked {
    /// The same answer as `Event::verify`, but quick if it was good before. The hash covers all
    /// of the event. Its seal wouldn't do, since that can be just a signature, and somebody
    /// could change the rest.
    pub fn verify(&mut self, event: &Event) -> bool {
        let id = hash(&serialize(event).unwrap());
        if self.known.contains(&id) {
            return true;
        }
        self.count += 1;
        if !event.verify() {
            return false;
        }
        if self.order.len() >= MAX_CHECKED {
            let oldest = self.order.pop_front().expect("it is full");
            self.known.remove(&oldest);
        }
        self.known.insert(id);
        self.order.push_back(id);
        true
    }

    /// How many events had to be checked in full.
    pub fn count(&self) -> usize {
        self.count
    }
}
