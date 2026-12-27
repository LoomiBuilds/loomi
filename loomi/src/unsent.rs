//! The `unsent` crate keeps what a wallet signed until there is proof that it was written down.
//!
//! A wallet can stop right after it sent a payment. If its owner then pays again, that could be
//! paid twice. And if the payment is secret, the second one hides the same coin in another crowd,
//! and the real one is the coin that is in both, see `crowd`. So a payment goes into this file
//! before it goes out, and the wallet sends the very same one again later.
//!
//! The file says that this person made this payment, which nobody else can see. So it is locked
//! with the password of the wallet, and it is gone as soon as there is proof. Deleting a file
//! may leave its bytes on the disk, but those are locked as well.

use bincode::{deserialize, serialize};
use event::Event;
use hash::Hash;
use key_file::{lock_text, open_text, write_new};
use promises::sync_folder;
use settled::with_end;
use std::fs::{read, remove_file};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

pub struct Unsent {
    path: PathBuf,
}

impl Unsent {
    /// The file that goes with the wallet in this file.
    pub fn next_to(wallet: &Path) -> Self {
        Unsent { path: with_end(wallet, ".unsent") }
    }

    /// Write these down before they are sent. `seed` says for which network they are. This fails
    /// if there are some already, because those come first.
    pub fn write(&self, seed: &Hash, events: &[Event], password: &str) -> Result<()> {
        if self.path.exists() {
            let problem = "this wallet still has to send another payment first";
            return Err(Error::new(ErrorKind::AlreadyExists, problem));
        }
        // It gets this name when all of it is there. If it stops before, nothing was sent yet.
        replace(&self.path, &lock_text(&serialize(&(seed, events)).unwrap(), password)?)
    }

    /// None if there is nothing left to send.
    pub fn read(&self, seed: &Hash, password: &str) -> Result<Option<Vec<Event>>> {
        let text = match read(&self.path) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let wrong = |problem| Error::new(ErrorKind::InvalidData, problem);
        let (for_seed, events): (Hash, Vec<Event>) = deserialize(&open_text(&text, password)?)
            .map_err(|_| wrong("the payment that this wallet still has to send can't be read"))?;
        if for_seed != *seed {
            return Err(wrong("this wallet still has to send a payment in another network"));
        }
        Ok(Some(events))
    }

    /// Call this when there is proof, or when somebody gives up on it.
    pub fn clear(&self) -> Result<()> {
        match remove_file(&self.path) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => Ok(()),
            result => result.and_then(|_| sync_folder(&self.path)),
        }
    }
}
