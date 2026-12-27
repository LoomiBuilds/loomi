//! The `vote_tower` crate decides when a voter may change its mind. When two versions of the
//! history exist, each voter picks one. A vote is a promise not to vote for a history without
//! it for a while, and every vote stacked on top doubles that wait. Switching is easy after one
//! vote and soon takes so long that everyone can rely on the choice.
//!
//! This is the lockout rule of Solana's Tower BFT, written from memory of the published design.
//! Time is counted in hashes, as Proof of History does, so nobody can shorten a wait by
//! changing a clock. Only after a long time when nobody was there it goes on in slots without them,
//! see `turn`. Left out for now: signing votes, sending them to other machines, and
//! checking how much of the network agrees.

use entry::Entry;
use hash::Hash;
use ledger::verify_slice;

/// After this many votes on top, a vote is settled and can never be taken back.
/// As far as I know, Solana uses 31 too.
pub const MAX_VOTES: usize = 31;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Vote {
    /// How far along the history was, in slots of a fixed number of hashes.
    pub slot: u64,
    /// The last entry of the history that was voted for.
    pub id: Hash,
    /// The wait is two to this power. It starts at one and grows with the votes on top.
    pub confirmations: u32,
}

impl Vote {
    /// The last slot in which this vote still holds.
    pub fn locked_until(&self) -> u64 {
        self.slot.saturating_add(1 << self.confirmations)
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum VoteError {
    /// The history is empty, or its hashes don't follow from the start.
    BadHistory,
    /// The history is no further along than the last vote.
    NotNewer,
    /// An earlier vote is for a different history, and it holds through this slot.
    LockedOut { until: u64 },
    /// The history leaves out something that was settled for good.
    Settled,
}

/// One voter's votes that still hold, oldest first.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Tower {
    start_hash: Hash,
    hashes_per_slot: u64,
    votes: Vec<Vote>,
    settled: Option<Vote>,
}

impl Tower {
    pub fn new(start_hash: Hash, hashes_per_slot: u64) -> Self {
        assert!(hashes_per_slot > 0, "a slot needs at least one hash");
        Tower {
            start_hash,
            hashes_per_slot,
            votes: vec![],
            settled: None,
        }
    }

    pub fn start_hash(&self) -> &Hash {
        &self.start_hash
    }

    /// Is the other one for the same ledger, and does it count time in the same way?
    pub fn is_like(&self, other: &Tower) -> bool {
        (self.start_hash, self.hashes_per_slot) == (other.start_hash, other.hashes_per_slot)
    }

    pub fn votes(&self) -> &[Vote] {
        &self.votes
    }

    /// The newest vote that can never be taken back.
    pub fn settled(&self) -> Option<&Vote> {
        self.settled.as_ref()
    }

    /// Vote for a whole history, from the start up to its last entry.
    /// If the vote is refused, the tower stays as it was.
    pub fn vote(&mut self, history: &[Entry]) -> Result<Vote, VoteError> {
        // Redo the hashes first. The slot is only worth something if the work was really done.
        if !verify_slice(history, &self.start_hash) {
            return Err(VoteError::BadHistory);
        }
        self.vote_for_checked(history)
    }

    /// The same for a history whose `verify_slice` already returned true. A machine checks each
    /// turn when it comes in, and all of them again for every vote would take too long.
    pub(crate) fn vote_for_checked(&mut self, history: &[Entry]) -> Result<Vote, VoteError> {
        let last = history.last().ok_or(VoteError::BadHistory)?;
        // A turn from a time when nobody was there has no hashes, but it does take up a slot.
        let before = Some(&self.start_hash).into_iter().chain(history.iter().map(|entry| &entry.id));
        let hashes = history.iter().zip(before).fold(0u64, |sum, (entry, before)| {
            let is_silent = entry.is_silent(before);
            sum.saturating_add(if is_silent { self.hashes_per_slot } else { entry.num_hashes })
        });
        let slot = hashes / self.hashes_per_slot;
        if self.votes.last().map_or(false, |vote| slot <= vote.slot) {
            return Err(VoteError::NotNewer);
        }

        // Most of them are for something near the end.
        let includes = |vote: &Vote| history.iter().rev().any(|entry| entry.id == vote.id);
        if !self.settled.iter().all(&includes) {
            return Err(VoteError::Settled);
        }

        // Votes at the top have the shortest waits, so the ones that ran out come off from there.
        // The rest still hold, and the oldest one that is missing takes longest to run out.
        let expired = self.votes
            .iter()
            .rev()
            .take_while(|vote| vote.locked_until() < slot)
            .count();
        let holding = self.votes.len() - expired;
        if let Some(vote) = self.votes[..holding].iter().find(|vote| !includes(vote)) {
            return Err(VoteError::LockedOut {
                until: vote.locked_until(),
            });
        }

        self.votes.truncate(holding);
        if self.votes.len() == MAX_VOTES {
            self.settled = Some(self.votes.remove(0));
        }
        let vote = Vote {
            slot,
            id: last.id,
            confirmations: 1,
        };
        self.votes.push(vote.clone());
        self.double_waits();
        Ok(vote)
    }

    /// Double the wait of each vote that now has more votes on top than it ever had before.
    /// After some votes run out, new ones have to rebuild that height before older waits grow.
    fn double_waits(&mut self) {
        let height = self.votes.len();
        for (i, vote) in self.votes.iter_mut().enumerate() {
            if height - i > vote.confirmations as usize {
                vote.confirmations += 1;
            }
        }
    }
}
