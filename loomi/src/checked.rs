//! The `checked` crate remembers which events a machine has already checked. The same payment
//! comes in many times: from the wallet, which asks until it's written, from other machines, and
//! in the turn of whoever wrote it. The proofs of a hidden payment take long, so once is enough.
//!
//! Only good events are remembered, and only what `Event::verify` says, which is the same
//! forever. Whether the coins are still there is up to the ledger, and is always looked up again.
//! Bitcoin keeps such a memory of signatures. Each machine has its own and trusts no other. The
//! `coin_record` crate has one too, for who signed a private payment.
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
use signature::{PublicKey, Signature, SignatureUtil};
use signature::{PublicKey, Signature, SignatureUtil};
use std::collections::{HashSet, VecDeque};

/// How many good ones to remember. The oldest one makes room for a new one.
const MAX_KNOWN: usize = 20_000;

/// Remembers what was good. The hash of a thing has to cover everything that the check looks at,
/// or somebody could change the rest and it would still count as good.
#[derive(Default)]
pub(crate) struct Memory {
    known: HashSet<Hash>,
    /// The same ones, the oldest first.
    order: VecDeque<Hash>,
    count: usize,
}

impl Memory {
    /// Is each of these good? `id` hashes one, and `is_good` checks one in full. They run on
    /// all processor cores at once, and what is in here twice is checked once.
    pub fn check_all<T, I, G>(&mut self, items: &[T], id: I, is_good: G) -> Vec<bool>
    where
        T: Sync,
        I: Fn(&T) -> Hash + Sync,
        G: Fn(&T) -> bool + Sync,
    {
        // For a single one, handing it to another core takes longer than it saves.
        if items.len() == 1 {
            return vec![self.check(id(&items[0]), || is_good(&items[0]))];
        }
        let ids: Vec<Hash> = items.par_iter().map(|item| id(item)).collect();
        let mut seen = HashSet::new();
        let new: Vec<(Hash, &T)> = ids.iter()
            .zip(items)
            .filter(|(id, _)| !self.known.contains(*id) && seen.insert(**id))
            .map(|(id, item)| (*id, item))
            .collect();
        self.count += new.len();
        let good: Vec<Hash> =
            new.par_iter().filter(|(_, item)| is_good(item)).map(|(id, _)| *id).collect();

        // Answer first. If there are very many, remembering the new ones pushes out others.
        let fresh: HashSet<&Hash> = good.iter().collect();
        let answers = ids.iter().map(|id| self.known.contains(id) || fresh.contains(id)).collect();
        good.iter().for_each(|id| self.remember(*id));
        answers
    }

    fn check<G: FnOnce() -> bool>(&mut self, id: Hash, is_good: G) -> bool {
        if self.known.contains(&id) {
            return true;
        }
        self.count += 1;
        let is_good = is_good();
        if is_good {
            self.remember(id);
        }
        is_good
    }

    fn remember(&mut self, id: Hash) {
        if self.order.len() >= MAX_KNOWN {
            let oldest = self.order.pop_front().expect("it is full");
            self.known.remove(&oldest);
        }
        self.known.insert(id);
        self.order.push_back(id);
    }

    /// How many had to be checked in full, good or bad.
    pub fn count(&self) -> usize {
        self.count
    }
}

/// Remembers good signatures, for something that comes in many parts under the same one.
#[derive(Default)]
pub struct Signatures(Memory);

impl Signatures {
    /// Did `signer` sign this? What is remembered covers all three.
    pub fn verify(&mut self, signer: &PublicKey, data: &[u8], sig: &Signature) -> bool {
        let id = hash(&serialize(&(signer, data, sig)).unwrap());
        self.0.check(id, || sig.verify(signer, data))
    }

    /// How many had to be checked in full, good or bad.
    pub fn count(&self) -> usize {
        self.0.count()
    }
}

/// Remembers good signatures, for something that comes in many parts under the same one.
#[derive(Default)]
pub struct Signatures(Memory);

impl Signatures {
    /// Did `signer` sign this? What is remembered covers all three.
    pub fn verify(&mut self, signer: &PublicKey, data: &[u8], sig: &Signature) -> bool {
        let id = hash(&serialize(&(signer, data, sig)).unwrap());
        self.0.check(id, || sig.verify(signer, data))
    }

    /// How many had to be checked in full, good or bad.
    pub fn count(&self) -> usize {
        self.0.count()
    }
}

#[derive(Default)]
pub struct Checked(Memory);

impl Checked {
    /// The same answer as `Event::verify`, but quick if it was good before.
    pub fn verify(&mut self, event: &Event) -> bool {
        self.verify_all(&[event])[0]
    }

    /// The same answers as `verify` gives one by one, but on all processor cores at once. The
    /// hash covers all of the event. Its seal wouldn't do, since that can be just a signature.
    pub fn verify_all(&mut self, events: &[&Event]) -> Vec<bool> {
        let id = |event: &&Event| hash(&serialize(*event).unwrap());
        self.0.check_all(events, id, |event| event.verify())
    }

    /// How many events had to be checked in full.
    pub fn count(&self) -> usize {
        self.0.count()
    }
}
