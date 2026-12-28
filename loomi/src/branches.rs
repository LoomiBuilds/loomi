//! The `branches` crate keeps every turn a machine knows of, also when two of them follow the
//! same one, and picks the history to go on with.
//!
//! Start at the opening, and at every fork take the side that more stake voted for. A vote for
//! a turn also counts for all the turns before it, and only the newest vote of each voter
//! counts. This rule is called GHOST (Sompolinsky and Zohar, 2013, there with mined blocks
//! instead of votes). Solana picks its heaviest fork in much the same way, as far as I know.

use entry::Entry;
use event::Event;
use hash::Hash;
use plan::Plan;
use signature::PublicKey;
use stake_book::StakeAction;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use transaction::Transaction;
use turn::{Turn, TurnRules};

pub struct Branches {
    opening: Vec<Entry>,
    /// Every turn, by the id of its last entry.
    turns: HashMap<Hash, Turn>,
    /// Everyone who put up a stake in any of them.
    stakers: HashSet<PublicKey>,
}

impl Branches {
    /// All branches start with `opening`, which can't be empty.
    pub fn new(opening: Vec<Entry>) -> Self {
        assert!(!opening.is_empty(), "a history needs an opening");
        Branches {
            opening,
            turns: HashMap::new(),
            stakers: HashSet::new(),
        }
    }

    pub fn opening(&self) -> &[Entry] {
        &self.opening
    }

    /// The end of the opening.
    pub fn root(&self) -> Hash {
        self.opening[self.opening.len() - 1].id
    }

    pub fn contains(&self, id: &Hash) -> bool {
        *id == self.root() || self.turns.contains_key(id)
    }

    /// Everyone who put up a stake in one of the turns, on any branch. Those from the opening aren't in here.
    pub fn stakers(&self) -> impl Iterator<Item = &PublicKey> {
        self.stakers.iter()
    }

    /// The last entry among the first `count` turns of the history that ends with `end`, or `end` if it doesn't
    /// have more than that. None if it isn't known.
    pub fn last_before(&self, end: &Hash, count: u64) -> Option<Hash> {
        let mut id = *end;
        while let Some(turn) = self.turns.get(&id) {
            // Its last entry is the one with its number. The others are for turns that were missed.
            let first = (turn.number + 1).checked_sub(turn.entries.len() as u64)?;
            if count > first {
                let wanted = (count - first).min(turn.entries.len() as u64) as usize;
                return turn.entries.get(wanted - 1).map(|entry| entry.id);
            }
            id = turn.after;
        }
        Some(id).filter(|id| *id == self.root())
    }

    /// Is this entry in any turn, also in the middle of one? See `turn_with` for when that matters.
    pub fn has_entry(&self, id: &Hash) -> bool {
        let mut entries = self.turns.values().flat_map(|turn| &turn.entries);
        self.contains(id) || entries.any(|entry| entry.id == *id)
    }

    /// The turn that ends with `id`. None for the opening, or if it isn't known.
    pub fn turn(&self, id: &Hash) -> Option<&Turn> {
        self.turns.get(id)
    }

    /// The first turn that could follow the one that ends with `id`. None if it isn't known.
    pub fn next_turn(&self, id: &Hash) -> Option<u64> {
        match self.turns.get(id) {
            Some(turn) => Some(turn.number + 1),
            None if *id == self.root() => TurnRules::next_turn(&self.opening),
            None => None,
        }
    }

    /// The turns that nothing follows yet, the newest first, and no more than `most`.
    pub fn ends(&self, most: usize) -> Vec<Hash> {
        let followed: HashSet<&Hash> = self.turns.values().map(|turn| &turn.after).collect();
        let mut ends: Vec<_> = self.turns.iter().filter(|(id, _)| !followed.contains(id)).collect();
        ends.sort_by_key(|(id, turn)| (Reverse(turn.number), id.to_vec()));
        ends.into_iter().take(most).map(|(id, _)| *id).collect()
    }

    /// Add a turn that was checked. What it follows has to be in here already.
    pub fn add(&mut self, turn: Turn) {
        assert!(self.contains(&turn.after), "a turn has to follow a known one");
        for event in turn.entries.iter().flat_map(|entry| &entry.events) {
            if let Event::Transaction(Transaction { from, plan: Plan::Stake(StakeAction::Put), .. }) = event {
                self.stakers.insert(*from);
            }
        }
        if let Some(id) = turn.entries.last().map(|entry| entry.id) {
            self.turns.insert(id, turn);
        }
    }

    /// Throw out a turn and everything that follows it.
    pub fn remove(&mut self, id: &Hash) {
        self.turns.remove(id);
        let next: Vec<Hash> = self.turns
            .iter()
            .filter(|&(_, turn)| turn.after == *id)
            .map(|(id, _)| *id)
            .collect();
        for id in next {
            self.remove(&id);
        }
    }

    /// The turns from the opening up to the one that ends with `id`. None if it isn't known.
    pub fn path(&self, id: &Hash) -> Option<Vec<(Hash, &Turn)>> {
        let mut path = vec![];
        let mut id = *id;
        while id != self.root() {
            let turn = self.turns.get(&id)?;
            path.push((id, turn));
            id = turn.after;
        }
        path.reverse();
        Some(path)
    }

    /// The whole history up to the turn that ends with `id`.
    pub fn history(&self, id: &Hash) -> Option<Vec<Entry>> {
        let path = self.path(id)?;
        let mut history = self.opening.clone();
        for (_, turn) in path {
            history.extend_from_slice(&turn.entries);
        }
        Some(history)
    }

    /// The turn before `end`, or `end` itself, that has this entry in it. That isn't always the last
    /// entry of the turn. When a turn with nothing in it gets lost, the next leader makes up for it
    /// with the same hashes, so then the same entry comes back inside a bigger turn. The lost one
    /// may still be known here, but on a branch of its own that nobody follows.
    pub fn turn_with(&self, entry: &Hash, end: &Hash) -> Option<Hash> {
        let path = self.path(end)?;
        let mut turns = path.into_iter().rev();
        turns.find(|(_, turn)| turn.entries.iter().any(|other| other.id == *entry)).map(|(id, _)| id)
    }

    /// How much stake stands behind each turn. `votes` has the newest vote of each voter. The
    /// ones for a turn that isn't known here can't be placed, so they don't count yet.
    fn weights(
        &self,
        votes: &HashMap<PublicKey, Hash>,
        stakes: &HashMap<PublicKey, i64>,
    ) -> HashMap<Hash, u128> {
        let mut weights = HashMap::new();
        for (voter, id) in votes {
            let stake = stakes.get(voter).map_or(0, |stake| (*stake).max(0) as u128);
            for (id, _) in self.path(id).unwrap_or_default() {
                *weights.entry(id).or_insert(0) += stake;
            }
        }
        weights
    }

    /// The stake that voted for this turn or for something after it.
    pub fn support(
        &self,
        id: &Hash,
        votes: &HashMap<PublicKey, Hash>,
        stakes: &HashMap<PublicKey, i64>,
    ) -> u128 {
        self.weights(votes, stakes).get(id).cloned().unwrap_or(0)
    }

    /// The end of the history to go on with. When two sides have as many votes, everyone takes
    /// the earlier turn, and then the one with the lower id, so they still pick the same.
    pub fn heaviest(
        &self,
        votes: &HashMap<PublicKey, Hash>,
        stakes: &HashMap<PublicKey, i64>,
    ) -> Hash {
        self.heaviest_after(&self.root(), votes, stakes)
    }

    /// The same, but only among the histories that go on after the turn that ends with `start`.
    pub fn heaviest_after(
        &self,
        start: &Hash,
        votes: &HashMap<PublicKey, Hash>,
        stakes: &HashMap<PublicKey, i64>,
    ) -> Hash {
        let weights = self.weights(votes, stakes);
        let mut next: HashMap<Hash, Vec<(&Hash, &Turn)>> = HashMap::new();
        for (id, turn) in &self.turns {
            next.entry(turn.after).or_insert_with(Vec::new).push((id, turn));
        }

        let mut end = *start;
        while let Some(sides) = next.get(&end) {
            let best = sides.iter().max_by_key(|&&(id, turn)| {
                let weight = weights.get(id).cloned().unwrap_or(0);
                (weight, Reverse(turn.number), Reverse(id.to_vec()))
            });
            end = *best.expect("every list in there has a turn").0;
        }
        end
    }
}
