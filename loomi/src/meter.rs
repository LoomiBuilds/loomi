//! The `meter` crate is a stopwatch that knows what a machine is busy with. It is hard to guess
//! what makes a program slow, so this measures it.
//!
//! There is one watch, and it is always on one kind of work at most. When one kind needs
//! another, like looking at the signatures while checking a turn, the time goes to the inner one
//! until that is done. So nothing is counted twice, and all the parts together are never more
//! than the time that went by. Profilers call this self time.
//!
//! A machine never decides anything by this watch, or two machines could disagree. It doesn't
//! tell anyone either. How long something takes can give away what was in it, so these numbers
//! are only for whoever runs the machine.

use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Work {
    /// Is each event signed, and are the proofs of the hidden ones right? This includes who
    /// signed for the coins of a private payment, if those coins are in the ledger already.
    Checking,
    /// Making the hashes of a turn, or doing them again to see that they are right.
    Hashing,
    /// Moving the money. If a private payment uses coins from the same turn, who signed for them
    /// can only be checked now, so it counts here.
    Moving,
    /// Working out the two hashes that stand for everything that anyone has.
    Balances,
    /// Cutting turns into pieces, checking those, and putting them back together.
    Pieces,
    /// Counting votes, and picking the history to follow.
    Voting,
    /// Writing to the disk, and waiting until it has everything. Only a machine that keeps its
    /// ledger or its promises in a file does this.
    Saving,
}

/// What every machine does. `Work::Saving` isn't in here, because some keep nothing on disk.
pub const ALL_WORK: [Work; 6] = [
    Work::Checking,
    Work::Hashing,
    Work::Moving,
    Work::Balances,
    Work::Pieces,
    Work::Voting,
];

/// How many kinds there are. The last one is `Saving`.
const KINDS: usize = Work::Saving as usize + 1;

pub struct Meter {
    times: [Duration; KINDS],
    /// What it is busy with. None while it waits for something to do.
    now: Option<Work>,
    since: Instant,
}

impl Default for Meter {
    fn default() -> Self {
        Meter {
            times: [Duration::from_secs(0); KINDS],
            now: None,
            since: Instant::now(),
        }
    }
}

impl Meter {
    /// From now on the time goes to `work`. Returns what it went to before, to go back to that
    /// afterwards.
    pub fn switch(&mut self, work: Option<Work>) -> Option<Work> {
        let now = Instant::now();
        let before = self.now;
        if let Some(before) = before {
            self.times[before as usize] += now - self.since;
        }
        self.now = work;
        self.since = now;
        before
    }

    /// How long this took so far. What is still going on counts when it is done.
    pub fn time(&self, work: Work) -> Duration {
        self.times[work as usize]
    }

    pub fn total(&self) -> Duration {
        self.times.iter().sum()
    }

    /// The kind of work that took the longest. That is the one to make faster.
    pub fn slowest(&self) -> Work {
        let work = ALL_WORK.iter().chain(&[Work::Saving]);
        *work.max_by_key(|work| self.time(**work)).expect("there is work")
    }
}
