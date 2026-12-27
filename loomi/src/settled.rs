//! The `settled` crate keeps the votes that settled a machine's history, in a file next to its
//! ledger. The turns in there say what happened, but not that it can't be undone any more. For
//! that it takes the signatures of the others, and when everyone was switched off at once, nobody
//! is left to ask. With this file a machine can prove a payment again as soon as it is back.
//!
//! The proof against each machine that told two stories is in here too. Without it, a liar would
//! only have to wait until everyone was switched off, and then nobody would know any more.
//!
//! Only the newest votes are kept, because they are for everything that came before them as well.
//! So this file is made new each time, and stays small. It says how far the ledger has to go, so
//! it also shows when whole turns are missing from the end of that.
//!
//! None of this is a promise, and all of it can be heard again from others. So the machine doesn't
//! wait for the disk here. After a power failure the file can be older than the ledger, or broken.
//! Then it is put aside. Whoever reads the file learns nothing about people: votes are always in
//! the open, and they name machines and not payments.

use agreement::SignedVote;
use bincode::{deserialize, serialize};
use check_up::KeptVotes;
use hash::Hash;
use promises::{seal, unseal};
use std::fs::{read, rename, write};
use std::io::{ErrorKind, Result};
use std::path::{Path, PathBuf};
use two_stories::TwoStories;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Settled {
    /// The name of the ledger that it is about.
    pub ledger: Hash,
    /// The votes of the first round.
    pub deciding: Vec<SignedVote>,
    /// The pledges of the second. See `agreement` for why there are two. They can arrive before the turn that they
    /// are for. Until that is in the ledger, the ones for the last turn that is in there come before them.
    pub proving: Vec<SignedVote>,
    pub caught: Vec<TwoStories>,
}

pub struct SettledFile {
    path: PathBuf,
}

impl SettledFile {
    /// The file that goes with the ledger in `ledger_path`.
    pub fn new(ledger_path: &Path) -> Self {
        SettledFile { path: with_end(ledger_path, ".votes") }
    }

    /// What was written last. None if there is nothing, or if it can't be read or is about another
    /// ledger. In that case the file gets another name, so that somebody can still look at it.
    /// This doesn't check the signatures.
    pub fn read(&self, ledger: &Hash) -> Result<Option<Settled>> {
        let (kept, settled) = self.look(ledger)?;
        if kept == KeptVotes::Unreadable {
            let aside = with_end(&self.path, ".damaged");
            warn!("the votes in {:?} can't be used, so they are now in {:?}", self.path, aside);
            rename(&self.path, &aside)?;
        }
        Ok(settled)
    }

    /// The same, but if it can't be read, leave it where it is.
    pub(crate) fn look(&self, ledger: &Hash) -> Result<(KeptVotes, Option<Settled>)> {
        let bytes = match read(&self.path) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => {
                return Ok((KeptVotes::Nothing, None));
            }
            result => result?,
        };
        let settled = unseal(&bytes).and_then(|bytes| deserialize(&bytes).ok());
        let settled = settled.filter(|settled: &Settled| settled.ledger == *ledger);
        let kept = settled.as_ref().map_or(KeptVotes::Unreadable, |_| KeptVotes::Good);
        Ok((kept, settled))
    }

    /// Replace what was in there. If the machine stops halfway, the old one is still whole.
    pub fn write(&self, settled: &Settled) -> Result<()> {
        let new = with_end(&self.path, ".new");
        write(&new, seal(serialize(settled).unwrap()))?;
        rename(&new, &self.path)
    }
}

pub(crate) fn with_end(path: &Path, end: &str) -> PathBuf {
    let mut name = path.to_path_buf().into_os_string();
    name.push(end);
    name.into()
}
