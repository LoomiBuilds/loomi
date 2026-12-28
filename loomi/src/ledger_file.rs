//! The `ledger_file` crate keeps every turn that a machine has checked in a file. The others can
//! be asked for the history too, but not when all of them were switched off at once.
//!
//! The file only ever gets longer. It starts with the name of the ledger, and then the turns come
//! one after the other. Each has its length in front and a hash, so that damage shows. Solana's
//! first ledger on disk (version 0.10, in 2018) was also a file like this, with lengths in front.
//! That one had a second file that says where each entry starts, which this doesn't need yet.
//!
//! A computer can stop halfway through writing. Then the last turn in the file is cut off, and
//! that is the only thing that ever gets thrown away. Nobody was told that it was safe, because
//! a machine calls `sync` before it votes. Anything else that is wrong is damage. A reader that
//! just stopped there would make a damaged ledger look like a short one, so `open` fails and
//! says where it is. If whole turns are gone from the end, nothing in here can show that, but the
//! votes in `settled` can.
//!
//! `salvage` is for a damaged file. It finds the good turns on both sides of the damage, and the
//! machine writes those to a new file, which then takes the place of the old one. The old one
//! stays next to it under another name, because nothing in it should ever be lost by mending.
//!
//! What is in the file is what everyone on the network can read anyway: turns, with their leader's
//! signatures. It never says who handed in a payment, from which address, or when. Payments
//! that are still waiting for a turn aren't in here, so those get lost when a machine stops.

use bincode::{deserialize, serialize};
use hash::{hash, Hash};
use packed::{pack, unpack_up_to};
use promises::sync_folder;
use settled::with_end;
use signature::Signature;
use std::fs::{copy, hard_link, read, rename, File, OpenOptions, TryLockError};
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use turn::Turn;

/// What every file starts with. The number is for when the format changes.
const MARK: &[u8] = b"loomi ledger 1\n";

/// The length of a turn, and the start of a hash of that length. Without the hash, a damaged
/// length could look like a turn that was cut off, and then all turns after it would be lost.
const LENGTH_BYTES: usize = 4 + 4;

const SEAL_BYTES: usize = 32;

/// A turn, and what it takes to cut it into the same pieces again. Only its leader could sign
/// those, and somebody who was away may ask for them.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct SavedTurn {
    pub turn: Turn,
    pub needed: u8,
    pub cut_sig: Signature,
}

impl SavedTurn {
    fn to_bytes(&self) -> Vec<u8> {
        let turn = &self.turn;
        let signed = (turn.number, turn.after, turn.sig);
        serialize(&(signed, self.needed, self.cut_sig, pack(&turn.entries))).unwrap()
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (signed, needed, cut_sig, entries): (_, _, _, Vec<u8>) = deserialize(bytes).ok()?;
        let (number, after, sig) = signed;
        // It can't have missed more turns than there were.
        let entries = unpack_up_to(&entries, number)?;
        Some(SavedTurn { turn: Turn { number, after, entries, sig }, needed, cut_sig })
    }
}

/// What was in a file when it was opened.
#[derive(Debug, PartialEq, Eq)]
pub struct Contents {
    /// In the order they were written, each with the place where it starts. Nobody has checked
    /// yet whether they follow each other.
    pub turns: Vec<(u64, SavedTurn)>,
    /// How many bytes there were of a turn that was cut off. They are gone now.
    pub unfinished: u64,
}

/// A place in the file where something is wrong.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Damage {
    /// Where it starts, and how many bytes can't be read from there. If there are none, the file
    /// looks fine there, but at least one turn is missing.
    pub place: u64,
    pub bytes: u64,
    /// How many good turns there are in front of it.
    pub good_before: usize,
}

/// What can still be read of a damaged file. Nobody else can open it while this is around.
pub(crate) struct Salvage {
    pub contents: Contents,
    pub damage: Vec<Damage>,
    _file: Locked,
}

pub struct LedgerFile {
    file: Locked,
    /// Where the next turn goes.
    end: u64,
    /// Is there anything that may not be on the disk yet?
    is_ahead: bool,
    /// Did writing ever go wrong? See `sync`.
    is_broken: bool,
}

impl LedgerFile {
    /// Open the file, or make a new one if there is none. `name` says which ledger it should be
    /// for. This never changes a file that has anything else in it, or that is damaged, and only
    /// one machine can have it open at a time.
    pub fn open(path: &Path, name: &Hash) -> Result<(Self, Contents)> {
        let (mut file, mut bytes) = read_locked(path)?;
        let header = [MARK, name].concat();
        if !bytes.starts_with(&header) {
            // It can also have stopped while it wrote the very first bytes.
            if !header.starts_with(&bytes) {
                return Err(not_a_ledger());
            }
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header)?;
            file.sync_all()?;
            sync_folder(path)?;
            bytes = header.clone();
        }

        let (contents, damage) = read_turns(&bytes, header.len());
        if let Some(damage) = damage.first() {
            let problem = format!(
                "the ledger is damaged at byte {}, after {} good turns",
                damage.place, damage.good_before
            );
            return Err(Error::new(ErrorKind::InvalidData, problem));
        }
        let end = bytes.len() as u64 - contents.unfinished;
        if contents.unfinished > 0 {
            file.set_len(end)?;
            file.sync_all()?;
        }
        file.seek(SeekFrom::Start(end))?;
        let ledger = LedgerFile { file, end, is_ahead: false, is_broken: false };
        Ok((ledger, contents))
    }

    /// Read every good turn, also behind places that are damaged. This changes nothing. Damage in
    /// the name of the ledger can't be told from the name of another one, so that is an error.
    pub(crate) fn salvage(path: &Path, name: &Hash) -> Result<Salvage> {
        let (file, bytes) = read_locked(path)?;
        let (contents, damage) = read_damaged(&bytes, name)?;
        Ok(Salvage { contents, damage, _file: file })
    }

    /// The same, also while a machine is using the file. What it is writing at that moment can
    /// look unfinished then.
    pub(crate) fn look(path: &Path, name: &Hash) -> Result<(Contents, Vec<Damage>)> {
        read_damaged(&read(path)?, name)
    }

    /// Let this file, which is at `here`, take the place of the one at `path`. The old one stays,
    /// and this returns where. If the machine stops halfway, there is a whole file at `path` all
    /// the same, either the old one or this.
    pub(crate) fn replace(&mut self, here: &Path, path: &Path) -> Result<PathBuf> {
        self.sync()?;
        let mut aside = with_end(path, ".damaged");
        let mut count = 1;
        while aside.exists() {
            count += 1;
            aside = with_end(path, &format!(".damaged-{}", count));
        }
        // A second name for the same file costs nothing, but not every disk can do that.
        if hard_link(path, &aside).is_err() {
            copy(path, &aside)?;
            File::open(&aside)?.sync_all()?;
        }
        sync_folder(path)?;
        rename(here, path)?;
        sync_folder(path)?;
        Ok(aside)
    }

    /// Write a turn at the end. It is only safe after the next `sync`.
    pub fn add(&mut self, turn: &SavedTurn) -> Result<()> {
        self.check()?;
        let body = turn.to_bytes();
        let mut record = length_of(body.len() as u32).to_vec();
        record.extend_from_slice(&hash(&body));
        record.extend(body);
        self.is_ahead = true;
        if let Err(err) = self.file.write_all(&record) {
            self.is_broken = true;
            // Part of it may be in there. If this fails too, the next `open` cuts it off.
            let _ = self.file.set_len(self.end);
            return Err(err);
        }
        self.end += record.len() as u64;
        Ok(())
    }

    /// Wait until everything in here is really on the disk. This is slow, so it does nothing when
    /// nothing was added since the last time. Returns whether it had to wait.
    ///
    /// After one failure this never succeeds again. The system may have thrown away what it
    /// couldn't write, and then a second try can look fine although a turn is missing. That
    /// happened to PostgreSQL, which now stops as well, as far as I know.
    pub fn sync(&mut self) -> Result<bool> {
        self.check()?;
        let has_to_wait = self.is_ahead;
        if has_to_wait {
            if let Err(err) = self.file.sync_data() {
                self.is_broken = true;
                return Err(err);
            }
            self.is_ahead = false;
        }
        Ok(has_to_wait)
    }

    fn check(&self) -> Result<()> {
        if self.is_broken {
            return Err(Error::new(ErrorKind::Other, "the ledger could not be written before"));
        }
        Ok(())
    }
}

fn length_of(len: u32) -> [u8; LENGTH_BYTES] {
    let mut bytes = [0; LENGTH_BYTES];
    bytes[..4].copy_from_slice(&len.to_le_bytes());
    let check = hash(&bytes[..4]);
    bytes[4..].copy_from_slice(&check[..4]);
    bytes
}

/// A file that nobody else can open while this is around. A program that is just being started has a copy of every open
/// file for an instant, and the lock would stay until that is closed too. So give it back on purpose.
struct Locked(File);

impl Drop for Locked {
    fn drop(&mut self) {
        // If this doesn't work, closing the file still does it.
        let _ = self.0.unlock();
    }
}

impl Deref for Locked {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl DerefMut for Locked {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.0
    }
}

/// Everything in this file, which nobody else can open from now on until it is closed.
fn read_locked(path: &Path) -> Result<(Locked, Vec<u8>)> {
    let mut file = OpenOptions::new().read(true).write(true).create(true).open(path)?;
    let problem = |kind, problem: &str| Err(Error::new(kind, problem));
    if !file.metadata()?.is_file() {
        return problem(ErrorKind::InvalidInput, "this isn't an ordinary file");
    }
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => {
            return problem(ErrorKind::WouldBlock, "another machine is using this ledger");
        }
        Err(TryLockError::Error(err)) => return Err(err),
        Ok(()) => {}
    }
    let mut file = Locked(file);
    let mut bytes = vec![];
    file.read_to_end(&mut bytes)?;
    Ok((file, bytes))
}

fn not_a_ledger() -> Error {
    let problem = "this file isn't a ledger, or it is one of another network";
    Error::new(ErrorKind::InvalidInput, problem)
}

fn read_damaged(bytes: &[u8], name: &Hash) -> Result<(Contents, Vec<Damage>)> {
    let start = MARK.len() + name.len();
    if bytes.len() < start || bytes[MARK.len()..start] != name[..] {
        return Err(not_a_ledger());
    }
    let (contents, mut damage) = read_turns(bytes, start);
    if !bytes.starts_with(MARK) {
        damage.insert(0, Damage { place: 0, bytes: MARK.len() as u64, good_before: 0 });
    }
    Ok((contents, damage))
}

/// Read all good turns from `start` on, and find out what is between them.
fn read_turns(bytes: &[u8], start: usize) -> (Contents, Vec<Damage>) {
    let (mut turns, mut damage, mut unfinished) = (vec![], vec![], 0);
    let mut place = start;
    while place < bytes.len() {
        if let Some((len, turn)) = good_record(&bytes[place..]) {
            turns.push((place as u64, turn));
            place += len;
            continue;
        }
        // The length can be what is broken, so look for the next good turn at every byte.
        let next = (place + 1..bytes.len()).find(|next| good_record(&bytes[*next..]).is_some());
        let end = next.unwrap_or(bytes.len());
        if next.is_none() && whole_record(&bytes[place..]) == Ok(None) {
            unfinished = (end - place) as u64;
        } else {
            let (place, bytes) = (place as u64, (end - place) as u64);
            damage.push(Damage { place, bytes, good_before: turns.len() });
        }
        place = end;
    }
    (Contents { turns, unfinished }, damage)
}

/// The turn that these bytes start with, and how long it is in the file.
fn good_record(bytes: &[u8]) -> Option<(usize, SavedTurn)> {
    let len = whole_record(bytes).ok()??;
    let (seal, body) = bytes[LENGTH_BYTES..len].split_at(SEAL_BYTES);
    if hash(body)[..] != *seal {
        return None;
    }
    SavedTurn::from_bytes(body).map(|turn| (len, turn))
}

/// How long the first turn in here is, with everything in front of it. None if there is none, or
/// if it was cut off. An error if the length is damaged.
fn whole_record(bytes: &[u8]) -> ::std::result::Result<Option<usize>, ()> {
    if bytes.len() < LENGTH_BYTES {
        return Ok(None);
    }
    let mut len = [0; 4];
    len.copy_from_slice(&bytes[..4]);
    let len = u32::from_le_bytes(len);
    if bytes[..LENGTH_BYTES] != length_of(len) {
        return Err(());
    }
    let len = LENGTH_BYTES + SEAL_BYTES + len as usize;
    Ok(Some(len).filter(|len| *len <= bytes.len()))
}
