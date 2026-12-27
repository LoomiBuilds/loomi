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
    keypair(&read_plain(path)?)
}

/// The same for a file that is locked with a password. A new one is locked from the start, so the
/// key never touches the disk without it.
pub fn open_or_create_locked(path: &Path, password: &str) -> Result<KeyPair> {
    match open_locked(path, password) {
        Err(ref err) if err.kind() == ErrorKind::NotFound => {
            let pkcs8 = new_pkcs8()?;
            write_new(path, &lock_text(&pkcs8, password)?)?;
            keypair(&pkcs8)
        }
        result => result,
    }
}

pub fn open_locked(path: &Path, password: &str) -> Result<KeyPair> {
    keypair(&read_locked(path, password)?)
}

/// Put a password on a file that has none. The bytes from before may still be somewhere on the
/// disk, and in backups. If somebody could have seen those, a new wallet is better.
pub fn lock(path: &Path, password: &str) -> Result<()> {
    let pkcs8 = read_plain(path)?;
    // Don't lock something that is broken, because after that it is harder to repair.
    keypair(&pkcs8)?;
    replace(path, &lock_text(&pkcs8, password)?)
}

/// An old copy of the file still opens with the old password.
pub fn change_password(path: &Path, old: &str, new: &str) -> Result<()> {
    let pkcs8 = read_locked(path, old)?;
    replace(path, &lock_text(&pkcs8, new)?)
}

fn read_text(path: &Path) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    check_private(&file)?;
    let mut text = vec![];
    file.read_to_end(&mut text)?;
    Ok(text)
}

fn read_plain(path: &Path) -> Result<Vec<u8>> {
    let text = read_text(path)?;
    if serde_json::from_slice::<Locked>(&text).is_ok() {
        return Err(Error::new(ErrorKind::PermissionDenied, "this key is locked with a password"));
    }
    read(&text)
}

fn read_locked(path: &Path, password: &str) -> Result<Vec<u8>> {
    let text = read_text(path)?;
    if read(&text).is_ok() {
        // Going on would let somebody believe that their key is locked.
        let problem = "this key isn't locked with a password yet";
        return Err(Error::new(ErrorKind::InvalidInput, problem));
    }
    open_text(&text, password)
}

/// What is in a text from `lock_text`.
pub(crate) fn open_text(text: &[u8], password: &str) -> Result<Vec<u8>> {
    let locked: Locked = serde_json::from_slice(text).map_err(|_| damaged())?;
    if !locked.is_intact() {
        return Err(damaged());
    }
    let wrong = || Error::new(ErrorKind::PermissionDenied, "this isn't the right password");
    locked.open(password).ok_or_else(wrong)
}

/// Lock any bytes with a password. They get a new random salt each time.
pub(crate) fn lock_text(secret: &[u8], password: &str) -> Result<Vec<u8>> {
    if password.is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "an empty password locks nothing"));
    }
    let mut salt = [0; 32];
    random_bytes(&mut salt);
    Ok(serde_json::to_vec(&Locked::new(secret, password, salt))?)
}

/// Whatever happens in between, there is a whole file with the key at `path`.
pub(crate) fn replace(path: &Path, text: &[u8]) -> Result<()> {
    let new = with_end(path, ".new");
    match remove_file(&new) {
        // This is from an earlier try that never got as far as taking the place of the real one.
        Err(ref err) if err.kind() == ErrorKind::NotFound => {}
        result => result?,
    }
    write_new(&new, text)?;
    rename(&new, path)?;
    sync_folder(path)
}

/// Make a new key and write it down. If there is a file already, this leaves it alone and fails.
pub fn create(path: &Path) -> Result<KeyPair> {
    let pkcs8 = new_pkcs8()?;
    write_new(path, &serde_json::to_vec(&pkcs8)?)?;
    keypair(&pkcs8)
}

fn new_pkcs8() -> Result<Vec<u8>> {
    let pkcs8 = KeyPair::generate_pkcs8(&SystemRandom::new());
    let problem = "there was nothing random to make a key from";
    pkcs8.map(|pkcs8| pkcs8.to_vec()).map_err(|_| Error::new(ErrorKind::Other, problem))
}

/// Write a file that only its owner can read. Fails if there is one already.
fn write_new(path: &Path, text: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    only_for_owner(&mut options);
    let mut file = options.open(path)?;
    // Wait until it is really on the disk. Someone may send money to this key right after.
    if let Err(err) = file.write_all(text).and_then(|_| file.sync_all()) {
        // Nobody has seen a new key yet, and an old one still has its file, so nothing is lost.
        let _ = remove_file(path);
        return Err(err);
    }
    sync_folder(path)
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
