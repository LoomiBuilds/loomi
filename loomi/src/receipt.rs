//! The `receipt` crate shows that something is in the history without handing over the history.
//!
//! This is a Merkle tree (Ralph Merkle, 1979), used the way Bitcoin's light wallets use one.
//! Hash every event, then hash the hashes in pairs, and those in pairs, until one is left: the
//! root. A receipt holds one event and the hashes it was paired with on the way up. That is
//! ten for a thousand events, and twenty for a million.
//!
//! A receipt is worth as much as the root it is checked against. Get the root from your own
//! copy of the history or from someone you trust. It shows that an event was written down, not
//! that the accountant would accept it, and not where in the history it is.

use bincode::serialize;
use entry::Entry;
use event::Event;
use hash::{hash, Hash};

/// A hash to pair with, and the side it goes on.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum Step {
    Left(Hash),
    Right(Hash),
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Receipt {
    pub event: Event,
    /// From the event up to the root.
    pub path: Vec<Step>,
}

impl Receipt {
    /// Write a receipt for `event`. None if it isn't in `entries`.
    pub fn new(entries: &[Entry], event: &Event) -> Option<Self> {
        let mut events = entries.iter().flat_map(|entry| &entry.events);
        let index = events.position(|other| other == event)?;
        let (_, path) = climb(leaves(entries), index)?;
        Some(Receipt {
            event: event.clone(),
            path,
        })
    }

    /// Check that the event is in the history with this `root`, and that it is properly signed.
    pub fn verify(&self, root: &Hash) -> bool {
        top(leaf(&self.event), &self.path) == *root && self.event.verify()
    }
}

/// One hash that stands for every event in `entries` and their order. None if there are none.
pub fn history_root(entries: &[Entry]) -> Option<Hash> {
    climb(leaves(entries), 0).map(|(root, _)| root)
}

/// The same root for a history that keeps growing. New events are added to what is here, so
/// nobody has to hash the old ones again.
///
/// It only remembers the tops of the full trees so far. For 13 events those are trees of 8, 4
/// and 1. This is known as a Merkle mountain range (Peter Todd).
#[derive(Default)]
pub struct RunningRoot {
    count: usize,
    /// The biggest tree first.
    tops: Vec<Hash>,
}

impl RunningRoot {
    pub fn new(entries: &[Entry]) -> Self {
        let mut running = RunningRoot::default();
        running.add(entries);
        running
    }

    pub fn add(&mut self, entries: &[Entry]) {
        for mut top in leaves(entries) {
            // Two trees of the same size become one. The bits of the count say which there are.
            let mut trees = self.count;
            while trees % 2 == 1 {
                let left = self.tops.pop().expect("there is a tree for every bit");
                top = pair(&left, &top);
                trees /= 2;
            }
            self.tops.push(top);
            self.count += 1;
        }
    }

    /// The `history_root` of everything that was added.
    pub fn root(&self) -> Option<Hash> {
        let mut tops = self.tops.iter().rev();
        let last = *tops.next()?;
        Some(tops.fold(last, |right, left| pair(left, &right)))
    }
}

/// Go up from a leaf with what it was paired with, and return the root that this leads to.
pub(crate) fn top(leaf: Hash, path: &[Step]) -> Hash {
    path.iter().fold(leaf, |id, step| match *step {
        Step::Left(ref other) => pair(other, &id),
        Step::Right(ref other) => pair(&id, other),
    })
}

/// Hash in pairs until one is left. Return it, and what the hash at `index` met on the way.
pub(crate) fn climb(mut level: Vec<Hash>, mut index: usize) -> Option<(Hash, Vec<Step>)> {
    let mut path = vec![];
    while level.len() > 1 {
        path.extend(partner(&level, index));
        level = next_level(&level);
        index /= 2;
    }
    level.first().map(|root| (*root, path))
}

/// The same for every leaf, without hashing it all again for each.
pub(crate) fn climb_all(leaves: Vec<Hash>) -> Option<(Hash, Vec<Vec<Step>>)> {
    let count = leaves.len();
    let mut paths = vec![vec![]; count];
    let (mut level, mut height) = (leaves, 0);
    while level.len() > 1 {
        for (index, path) in paths.iter_mut().enumerate() {
            path.extend(partner(&level, index >> height));
        }
        level = next_level(&level);
        height += 1;
    }
    level.first().map(|root| (*root, paths))
}

/// What the hash at `index` is paired with. None if it has no partner.
fn partner(level: &[Hash], index: usize) -> Option<Step> {
    if index % 2 == 1 {
        Some(Step::Left(level[index - 1]))
    } else {
        level.get(index + 1).map(|other| Step::Right(*other))
    }
}

/// One without a partner moves up as it is. Bitcoin pairs it with itself, which let two
/// different lists have the same root.
fn next_level(level: &[Hash]) -> Vec<Hash> {
    level
        .chunks(2)
        .map(|two| if two.len() == 2 { pair(&two[0], &two[1]) } else { two[0] })
        .collect()
}

fn leaves(entries: &[Entry]) -> Vec<Hash> {
    let events = entries.iter().flat_map(|entry| &entry.events);
    events.map(leaf).collect()
}

/// Events and pairs start with a different byte, so that one can't pass for the other.
/// Certificate Transparency (RFC 6962) does the same.
fn leaf(event: &Event) -> Hash {
    let mut data = vec![0];
    data.extend(serialize(event).unwrap());
    hash(&data)
}

pub(crate) fn pair(left: &Hash, right: &Hash) -> Hash {
    let mut data = vec![1];
    data.extend_from_slice(left);
    data.extend_from_slice(right);
    hash(&data)
}
