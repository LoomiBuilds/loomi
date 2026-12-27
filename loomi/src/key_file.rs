//! The `key_file` crate keeps a key in a file, so that a wallet is still there the next time.
//!
//! The file is a list of numbers in JSON. As far as I know, Solana's command line wallet writes
//! its keys like that too, but the numbers here are in another format (PKCS#8), the one that a
//! `Mint` uses. It has the public key next to the secret one, so damage to either shows.
//!
//! Without a password the key is not encrypted, and whoever can read the file can spend the money.
//! With one, see `password`, they have to guess it first. A locked file also doesn't say whose it
//! is. If the file is gone or the password forgotten, so is the money. There is no other copy.

use commitment::random_bytes;
use password::Locked;
use promises::sync_folder;
use ring::rand::SystemRandom;
use serde_json;
use settled::with_end;
use signature::KeyPair;
use std::fs::{remove_file, rename, File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::Path;
use untrusted::Input;

/// Take the key from this file, or make a new one if there is no such file.
pub fn open_or_create(path: &Path) -> Result<KeyPair> {
    match open(path) {
        // Only when it isn't there at all. A damaged key may be worth repairing.
        Err(ref err) if err.kind() == ErrorKind::NotFound => create(path),
        result => result,
    }
}

pub fn open(path: &Path) -> Result<KeyPair> {
    let mut file = File::open(path)?;
    check_private(&file)?;
    let mut text = vec![];
    file.read_to_end(&mut text)?;
    keypair(&read(&text)?)
}

/// Make a new key and write it down. If there is a file already, this leaves it alone and fails.
pub fn create(path: &Path) -> Result<KeyPair> {
    let pkcs8 = KeyPair::generate_pkcs8(&SystemRandom::new())
        .map_err(|_| Error::new(ErrorKind::Other, "there was nothing random to make a key from"))?;
    let text = serde_json::to_vec(&pkcs8.to_vec())?;

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    only_for_owner(&mut options);
    let mut file = options.open(path)?;
    // Wait until it is really on the disk. Someone may send money to this key right after.
    if let Err(err) = file.write_all(&text).and_then(|_| file.sync_all()) {
        // Nobody has seen this key yet, so nothing is lost with it.
        let _ = remove_file(path);
        return Err(err);
    }
    keypair(&pkcs8)
}

/// The bytes that the numbers in a key file stand for.
pub fn read(text: &[u8]) -> Result<Vec<u8>> {
    serde_json::from_slice(text).map_err(|_| damaged())
}

fn keypair(pkcs8: &[u8]) -> Result<KeyPair> {
    KeyPair::from_pkcs8(Input::from(pkcs8)).map_err(|_| damaged())
}

/// This doesn't say what is wrong, because that could show a part of the key.
fn damaged() -> Error {
    Error::new(ErrorKind::InvalidData, "this file doesn't have a whole key in it")
}

#[cfg(unix)]
fn only_for_owner(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600);
}

/// SSH refuses a key that others can read, for the same reason.
#[cfg(unix)]
fn check_private(file: &File) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if file.metadata()?.permissions().mode() & 0o077 != 0 {
        let problem = "other people on this computer can get at this key";
        return Err(Error::new(ErrorKind::PermissionDenied, problem));
    }
    Ok(())
}

// Other systems have other rules for this, and I haven't looked into them.
#[cfg(not(unix))]
fn only_for_owner(_options: &mut OpenOptions) {}

#[cfg(not(unix))]
fn check_private(_file: &File) -> Result<()> {
    Ok(())
}
