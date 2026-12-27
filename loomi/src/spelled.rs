//! The `spelled` crate writes addresses as text, so that people can hand them to each other.
//!
//! There are two kinds, and each says what it is. Everyone sees what is paid to an open address,
//! and nobody sees who got what was paid to a hidden one. The last eight letters are a check, so
//! that a typing mistake doesn't send money to nobody. Bitcoin's addresses have a check like that
//! too. The name of a network is written in the same way.

use hash::hash;
use one_time_address::{Address, OneTimeAddress};
use signature::{PublicKey, Signature};
use std::result::Result;

const HIDDEN: &str = "hidden-";
const OPEN: &str = "open-";
const NETWORK: &str = "network-";
const COIN: &str = "coin-";
const PROGRAM: &str = "program-";
const CHECK_BYTES: usize = 4;

const MISTAKE: &str = "this isn't a whole address. there is a typing mistake in it, or a part of \
    it is missing";

pub fn hidden(address: &Address) -> String {
    spell(HIDDEN, &address.to_bytes())
}

pub fn open(key: &PublicKey) -> String {
    spell(OPEN, key)
}

/// The error says in plain words what is wrong.
pub fn read_hidden(text: &str) -> Result<Address, String> {
    if text.trim().starts_with(OPEN) {
        return Err("this is an open address, and everyone would see what is paid to it. ask for \
            the hidden one, or say pay-openly".to_string());
    }
    let address = read(HIDDEN, text).and_then(|bytes| Address::from_bytes(&bytes));
    // An address that isn't made of real points can't be paid to.
    address.filter(|address| OneTimeAddress::new(address).is_some()).ok_or(MISTAKE.to_string())
}

pub fn read_open(text: &str) -> Result<PublicKey, String> {
    if text.trim().starts_with(HIDDEN) {
        return Err("this is a hidden address, and it can only be paid in secret".to_string());
    }
    let bytes = read(OPEN, text).filter(|bytes| bytes.len() == 32);
    bytes.map(|bytes| PublicKey::clone_from_slice(&bytes)).ok_or(MISTAKE.to_string())
}

/// See `Invitation::name`.
pub fn network(name: &[u8; 16]) -> String {
    spell(NETWORK, name)
}

pub fn read_network(text: &str) -> Result<[u8; 16], String> {
    let problem = "this isn't the name of a network. there is a typing mistake in it, or a part of \
        it is missing";
    let bytes = read(NETWORK, text).filter(|bytes| bytes.len() == 16).ok_or(problem.to_string())?;
    let mut name = [0; 16];
    name.copy_from_slice(&bytes);
    Ok(name)
}

/// The name of a coin that somebody made. That is the signature with which they did it.
pub fn coin(id: &Signature) -> String {
    spell(COIN, id)
}

/// The same for a program that somebody published.
pub fn program(id: &Signature) -> String {
    spell(PROGRAM, id)
}

pub fn read_coin(text: &str) -> Result<Signature, String> {
    read_signature(COIN, text, "a coin")
}

pub fn read_program(text: &str) -> Result<Signature, String> {
    read_signature(PROGRAM, text, "a program")
}

fn read_signature(kind: &str, text: &str, what: &str) -> Result<Signature, String> {
    let bytes = read(kind, text).filter(|bytes| bytes.len() == 64);
    bytes.map(|bytes| Signature::clone_from_slice(&bytes)).ok_or_else(|| {
        format!("this isn't the name of {}. there is a typing mistake in it, or a part of it is missing", what)
    })
}

fn spell(kind: &str, bytes: &[u8]) -> String {
    let all = [bytes, &check(kind, bytes)].concat();
    let letters: String = all.iter().map(|byte| format!("{:02x}", byte)).collect();
    kind.to_string() + &letters
}

fn read(kind: &str, text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if !text.starts_with(kind) {
        return None;
    }
    let letters = text[kind.len()..].as_bytes();
    // Only one way to write each address, so small letters only.
    let digit = |letter: &u8| match *letter {
        b'0'...b'9' => Some(letter - b'0'),
        b'a'...b'f' => Some(letter - b'a' + 10),
        _ => None,
    };
    let digits: Option<Vec<u8>> = letters.iter().map(digit).collect();
    let digits = digits.filter(|digits| digits.len() % 2 == 0)?;
    let all: Vec<u8> = digits.chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect();
    let (bytes, end) = all.split_at(all.len().checked_sub(CHECK_BYTES)?);
    Some(bytes.to_vec()).filter(|bytes| check(kind, bytes)[..] == *end)
}

fn check(kind: &str, bytes: &[u8]) -> [u8; CHECK_BYTES] {
    let mut check = [0; CHECK_BYTES];
    check.copy_from_slice(&hash(&[b"loomi ", kind.as_bytes(), bytes].concat())[..CHECK_BYTES]);
    check
}
