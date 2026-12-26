//! The `promises` crate writes down what a machine has promised, before anyone else hears of it.
//!
//! A vote promises not to vote for something else for a while, a pledge promises that for much
//! longer, and a turn promises that there is no other one with the same number. A machine that stops halfway and starts again may have lost
//! everything it knew, and then it could break both without meaning to. For the others that looks
//! just like a thief, see `two_stories`. The ledger can be asked for again, but nobody else can
//! tell a machine what it said. Solana's validators keep a file with their tower for the same
//! reason, as far as I know.
//!
//! A computer can also stop halfway through writing a file. So the new version goes into a file
//! next to the old one, and takes its name only when all of it is on the disk. After that the
//! machine may speak. If it stops in between, it made a promise that nobody heard, and keeping
//! that does no harm.
//!
//! This only helps if the file is still there and belongs to one machine. Someone who deletes it,
//! puts back an old copy, or runs two machines with the same key can still end up as a liar.

use agreement::SignedVote;
use bincode::{deserialize, serialize};
use hash::hash;
use signature::PublicKey;
use std::fs::{read, rename, File};
use std::io::{Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use vote_tower::Tower;

/// Everything a machine has to remember to stay honest.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Promises {
    pub owner: PublicKey,
    /// The votes that still hold, and which ledger they are for.
    pub tower: Tower,
    /// The newest vote, as it was sent. Maybe nobody got it.
    pub last_vote: Option<SignedVote>,
    /// The last turn that the machine wrote. It never writes one twice.
    pub last_written: Option<u64>,
    /// The newest pledge. See `agreement` for what that is.
    pub pledge: Option<SignedVote>,
    /// The slot of its last vote on a history that it went away from.
    pub left: u64,
}

/// How often `PromiseFile::write` waits for the disk: for the file, and for its new name.
pub(crate) const WAITS: usize = 2;

/// Where the promises of one machine are.
pub struct PromiseFile {
    path: PathBuf,
}

impl PromiseFile {
    pub fn new(path: &Path) -> Self {
        PromiseFile { path: path.to_path_buf() }
    }

    /// What was promised before. None only if there is no file at all. If it is damaged, someone
    /// has to look at it, because a machine that goes on as if it was new could break its word.
    pub fn read(&self) -> Result<Option<Promises>> {
        let bytes = match read(&self.path) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let damaged = || Error::new(ErrorKind::InvalidData, "the file with promises is damaged");
        let promises = unseal(&bytes).ok_or_else(&damaged)?;
        deserialize(&promises).map(Some).map_err(|_| damaged())
    }

    /// Write them down. When this returns, they are on the disk.
    pub fn write(&self, promises: &Promises) -> Result<()> {
        let bytes = seal(serialize(promises).unwrap());

        let mut name = self.path.clone().into_os_string();
        name.push(".new");
        let mut file = File::create(&name)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        rename(&name, &self.path)?;
        sync_folder(&self.path)
    }
}

/// Put a hash in front, so that damage shows.
pub(crate) fn seal(bytes: Vec<u8>) -> Vec<u8> {
    // A `Hash` would come with a length in front that nobody looks at. Here every byte counts.
    let mut seal = [0; 32];
    seal.copy_from_slice(&hash(&bytes));
    serialize(&(seal, bytes)).unwrap()
}

/// What was sealed. None if it changed since then.
pub(crate) fn unseal(bytes: &[u8]) -> Option<Vec<u8>> {
    let (seal, bytes): ([u8; 32], Vec<u8>) = deserialize(bytes).ok()?;
    Some(bytes).filter(|bytes| hash(bytes)[..] == seal)
}

/// The name of a new file is written in its folder, and that has to be on the disk too.
#[cfg(unix)]
pub(crate) fn sync_folder(path: &Path) -> Result<()> {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    File::open(folder.unwrap_or_else(|| Path::new(".")))?.sync_all()
}

// Other systems have other rules for this, and I haven't looked into them.
#[cfg(not(unix))]
pub(crate) fn sync_folder(_path: &Path) -> Result<()> {
    Ok(())
}
