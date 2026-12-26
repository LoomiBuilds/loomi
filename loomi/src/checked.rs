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
//!
//! The range proofs of hidden payments are added up. The points in those are of another kind,
//! Ristretto, which was made to have no such strange cases. See `range_proof`.

use bincode::serialize;
use event::Event;
use hash::{hash, Hash};
use hidden_payment::HiddenPayment;
use range_proof::RangeProof;
use rayon;
use rayon::prelude::*;
use signature::{PublicKey, Signature, SignatureUtil};
use std::collections::{HashSet, VecDeque};

/// How many good ones to remember. The oldest one makes room for a new one.
const MAX_KNOWN: usize = 20_000;

/// Don't split hidden payments over more cores if that leaves fewer than this in one sum.
const MIN_IN_SUM: usize = 4;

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
    /// Is each of these good? `id` hashes one, and `are_good` checks some in full and answers
    /// for each. What is in here twice is checked once.
    pub fn check_all<T, I, G>(&mut self, items: &[T], id: I, are_good: G) -> Vec<bool>
    where
        T: Sync,
        I: Fn(&T) -> Hash + Sync,
        G: Fn(&[&T]) -> Vec<bool>,
    {
        // For a single one, handing it to another core takes longer than it saves.
        if items.len() == 1 {
            return vec![self.check(id(&items[0]), || are_good(&[&items[0]])[0])];
        }
        let ids: Vec<Hash> = items.par_iter().map(|item| id(item)).collect();
        let mut seen = HashSet::new();
        let (new_ids, new): (Vec<Hash>, Vec<&T>) = ids.iter()
            .zip(items)
            .filter(|(id, _)| !self.known.contains(*id) && seen.insert(**id))
            .unzip();
        self.count += new.len();
        let answers = are_good(&new);
        let good = new_ids.into_iter().zip(answers).filter(|(_, is_good)| *is_good);
        let good: Vec<Hash> = good.map(|(id, _)| id).collect();

        // Answer first. If there are very many, remembering the new ones pushes out others.
        let fresh: HashSet<&Hash> = good.iter().collect();
        let answers = ids.iter().map(|id| self.known.contains(id) || fresh.contains(id)).collect();
        good.iter().for_each(|id| self.remember(*id));
        answers
    }

    /// Was this one good when it was checked before?
    pub fn knows(&self, id: &Hash) -> bool {
        self.known.contains(id)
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

    /// Forget all of them, but not how many there were.
    pub fn forget(&mut self) {
        self.known.clear();
        self.order.clear();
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

    /// Forget them, so that each has to be checked again.
    pub fn forget(&mut self) {
        self.0.forget();
    }

    /// How many had to be checked in full, good or bad.
    pub fn count(&self) -> usize {
        self.0.count()
    }
}

/// This covers all of the event. Its seal wouldn't do, since that can be just a signature.
fn id(event: &Event) -> Hash {
    hash(&serialize(event).unwrap())
}

/// Would `Event::verify` be true for each of these?
fn are_good(events: &[&Event]) -> Vec<bool> {
    let mut answers: Vec<bool> = events.par_iter().map(|event| event.verify_rest()).collect();
    // What is left are the range proofs, for those that have any.
    let hidden: Vec<(usize, &HiddenPayment)> = events.iter()
        .enumerate()
        .filter(|(i, _)| answers[*i])
        .filter_map(|(i, event)| Some((i, event.hidden_payment()?)))
        .collect();
    let cores = rayon::current_num_threads();
    let share = ((hidden.len() + cores - 1) / cores).max(MIN_IN_SUM);
    let good: Vec<bool> = hidden.par_chunks(share).flat_map(ranges_are_good).collect();
    for ((i, _), is_good) in hidden.into_iter().zip(good) {
        answers[i] = is_good;
    }
    answers
}

/// One sum for all of them. If that is wrong, one bad payment shouldn't cost the others their
/// place, so each is looked at alone. Then it takes a little longer than it would have without.
fn ranges_are_good(payments: &[(usize, &HiddenPayment)]) -> Vec<bool> {
    let ranges: Vec<_> = payments.iter().flat_map(|(_, payment)| payment.ranges()).collect();
    if RangeProof::verify_all(&ranges) {
        return vec![true; payments.len()];
    }
    let is_good = |payment: &HiddenPayment| {
        payment.ranges().all(|(range, amount)| range.verify(amount))
    };
    payments.iter().map(|(_, payment)| is_good(payment)).collect()
}

#[derive(Default)]
pub struct Checked(Memory);

impl Checked {
    /// The same answer as `Event::verify`, but quick if it was good before.
    pub fn verify(&mut self, event: &Event) -> bool {
        self.0.check(id(event), || event.verify())
    }

    /// The same answers as `verify` gives one by one, but on all processor cores at once, and
    /// with one sum for the range proofs of several hidden payments.
    pub fn verify_all(&mut self, events: &[&Event]) -> Vec<bool> {
        self.0.check_all(events, |event| id(event), |events| {
            let events: Vec<&Event> = events.iter().map(|event| **event).collect();
            are_good(&events)
        })
    }

    /// How many events had to be checked in full.
    pub fn count(&self) -> usize {
        self.0.count()
    }
}
