//! The `seen` crate keeps how far a wallet has read the ledger, from one use to the next.
//!
//! A machine that is cut off from the others shows an old ledger, and all of it is true. Somebody can also do that
//! on purpose. A wallet that believes it doesn't know what it paid since then, so it would use the same coin once
//! more. No machine takes that. But both payments have the same mark on them, and the real coin is one that is in
//! both crowds, so whoever sees the two can tell which coin it was. See `crowd`.
//!
//! So the wallet writes down how many turns were settled, and never takes anything older afterwards. When it has
//! proof of a payment, this is on the disk before `unsent` forgets the payment. So at any moment one of
//! the two knows of it.
//!
//! The number says to within a turn or two when somebody paid, and the ledger says what happened then. So the file
//! is locked with the password of the wallet.
//!
//! What this can't notice: two copies of one wallet on two computers. Neither knows what the other one saw. And if
//! the file is deleted, the wallet is back to believing what it is shown.

use bincode::{deserialize, serialize};
use hash::Hash;
use key_file::{lock_text, open_text, replace};
use settled::with_end;
use std::fs::read;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

pub struct Seen {
    path: PathBuf,
    password: String,
    /// The seed of each network that this wallet was used in, and how many turns were settled there.
    turns: Vec<(Hash, u64)>,
}

impl Seen {
    /// Read the file that goes with the wallet in this file. It is fine if there is none yet. If there is one that
    /// can't be read, this fails, because then the wallet could be fooled.
    pub fn next_to(wallet: &Path, password: &str) -> Result<Self> {
        let path = with_end(wallet, ".seen");
        let turns = match read(&path) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => vec![],
            text => {
                let turns = open_text(&text?, password).ok().and_then(|bytes| deserialize(&bytes).ok());
                turns.ok_or_else(|| {
                    let problem = format!("{} can't be read. it says how far this wallet has read the ledger. if you \
                        delete it, the wallet still works, but the first time a machine that is behind could fool it",
                        path.display());
                    Error::new(ErrorKind::InvalidData, problem)
                })?
            }
        };
        Ok(Seen { path, password: password.to_string(), turns })
    }

    /// How many turns were settled in the network with this seed, as far as it knows.
    pub fn turns(&self, seed: &Hash) -> u64 {
        self.turns.iter().find(|(known, _)| known == seed).map_or(0, |(_, turns)| *turns)
    }

    /// Write down that there are so many now. This never goes back.
    pub fn note(&mut self, seed: &Hash, turns: u64) -> Result<()> {
        if turns <= self.turns(seed) {
            return Ok(());
        }
        self.turns.retain(|(known, _)| known != seed);
        self.turns.push((*seed, turns));
        replace(&self.path, &lock_text(&serialize(&self.turns).unwrap(), &self.password)?)
    }
}
