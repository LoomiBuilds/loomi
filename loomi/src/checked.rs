//! The `checked` crate remembers which events a machine has already checked. The same payment
//! comes in many times: from the wallet, which asks until it's written, from other machines, and
//! in the turn of whoever wrote it. The proofs of a hidden payment take long, so once is enough.
//!
//! Only good events are remembered, and only what `Event::verify` says, which is the same
//! forever. Whether the coins are still there is up to the ledger, and is always looked up again.
//! Bitcoin keeps such a memory of signatures. Each machine has its own and trusts no other.
//!
//! Whether one event is good has nothing to do with the others, so many can be checked at the
//! same time, each processor core taking some of them. Solana does this on graphics cards. There
//! is also a way to add many Ed25519 signatures up and check them in one sum. I don't use it,
//! because for a few strangely made signatures it can say something else than checking each
//! alone, and then two machines could disagree about a turn.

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

    /// The same answers as `verify` gives one by one, but on all processor cores at once. An
    /// event that is in here twice is checked once.
    pub fn verify_all(&mut self, events: &[&Event]) -> Vec<bool> {
        // For a single one, handing it to another core takes longer than it saves.
        if events.len() == 1 {
            return vec![self.verify(events[0])];
        }
        let ids: Vec<Hash> =
            events.par_iter().map(|event| hash(&serialize(event).unwrap())).collect();
        let mut seen = HashSet::new();
        let new: Vec<(Hash, &Event)> = ids.iter()
            .zip(events)
            .filter(|(id, _)| !self.known.contains(*id) && seen.insert(**id))
            .map(|(id, event)| (*id, *event))
            .collect();
        self.count += new.len();
        let good: Vec<Hash> =
            new.par_iter().filter(|(_, event)| event.verify()).map(|(id, _)| *id).collect();

        // Answer first. If there are very many, remembering the new ones pushes out others.
        let fresh: HashSet<&Hash> = good.iter().collect();
        let answers = ids.iter().map(|id| self.known.contains(id) || fresh.contains(id)).collect();
        good.iter().for_each(|id| self.remember(*id));
        answers
    }

    fn remember(&mut self, id: Hash) {
        if self.order.len() >= MAX_CHECKED {
            let oldest = self.order.pop_front().expect("it is full");
            self.known.remove(&oldest);
        }
        self.known.insert(id);
        self.order.push_back(id);
    }

    /// How many events had to be checked in full.
    pub fn count(&self) -> usize {
        self.count
    }
}
