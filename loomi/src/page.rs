//! The `page` crate hands out the history a few turns at a time, to someone who has no copy.
//!
//! A vote names the last entry of a history, and each entry can only be made from the one
//! before it. So whoever knows how a history ends can redo the hashes of a page and see that it
//! leads there. The page then says where the one before it has to end, and so on, back to the
//! first turn. Bitcoin's block headers can be followed back in the same way.

use agreement::SignedVote;
use entry::Entry;
use event::Event;
use hash::Hash;
use ledger::verify_hashes;
use packed;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Page {
    /// The entry that comes before these.
    pub after: Hash,
    /// One for each turn.
    #[serde(with = "packed::entries")]
    pub entries: Vec<Entry>,
    /// What decided on the last entry. Empty if somebody asked for an earlier page.
    pub votes: Vec<SignedVote>,
}

impl Page {
    /// Is this exactly what comes before `end`, up to and including it?
    ///
    /// The same hashes can be divided over more entries or fewer, and then the turns would get
    /// the wrong numbers. So each entry has to be as long as a turn is, or say that it is from a
    /// time when nobody was there, which has another hash. If those are where they may be is for
    /// the machines that voted to check, because it takes more than one page to see it.
    pub fn leads_to(&self, end: &Hash, hashes_per_turn: u64) -> bool {
        self.leads_to_with(end, hashes_per_turn, |event| event.verify())
    }

    /// The same, for someone who may have checked some of the events before. `is_good` has to
    /// say what `Event::verify` would. The hashes come first, so that a made-up page doesn't
    /// cost more than that.
    pub fn leads_to_with<F>(&self, end: &Hash, hashes_per_turn: u64, is_good: F) -> bool
    where
        F: FnMut(&Event) -> bool,
    {
        let before = Some(&self.after).into_iter().chain(self.entries.iter().map(|entry| &entry.id));
        self.entries.last().map(|entry| entry.id) == Some(*end)
            && self.entries.iter().zip(before).all(|(entry, id)| entry.is_a_turn(id, hashes_per_turn))
            && verify_hashes(&self.entries, &self.after)
            && self.entries.iter().flat_map(|entry| &entry.events).all(is_good)
    }
}

/// Turns that follow each other, put together from pages that were checked.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Chapter {
    /// The number of the first turn in here.
    pub first: u64,
    /// The entry that comes before it.
    pub after: Hash,
    pub entries: Vec<Entry>,
}
