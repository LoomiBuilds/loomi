//! The `password` crate locks a few secret bytes with a password. Whoever has the locked bytes can
//! try passwords for as long as they like, on their own computers, so each try has to be costly.
//! It takes a lot of memory, which is what the machines that are built for guessing have too
//! little of for each try. That is the idea of scrypt (Percival, 2009, and RFC 7914).
//!
//! What scrypt makes of the password is two keys. One is for ChaCha20 (Bernstein, 2008, and RFC
//! 8439), which hides the bytes. The other is for a HMAC (RFC 2104) over what comes out, so that a
//! wrong password or a change shows before anything is opened. Ethereum's key files are built from
//! the same kinds of parts.
//!
//! I wrote these from how they are published, because there is no library for them here, and
//! checked them against the published answers. That shows that they are correct, but not that they
//! are careful: how long they take could tell something to someone on the same computer, and the
//! keys stay in memory after use. And no lock helps against a password that is easy to guess.

use hash::hash;
use std::io::{stdin, Result};

/// How much each try costs: two to the power of this times one kilobyte of memory. That makes 16
/// megabytes. It is written down next to the secret, so new files can cost more later on.
const COST: u8 = 14;

/// Above this, a changed file could use up all memory. This is one gigabyte.
const MAX_COST: u8 = 20;

const BLOCK_SIZE: usize = 8;

/// Let somebody type a password. It can be seen on the screen, so say that before. A program can
/// also hand one in, on a line of its own.
pub fn ask() -> Result<String> {
    let mut line = String::new();
    stdin().read_line(&mut line)?;
    Ok(line.trim_end_matches(&['\r', '\n'][..]).to_string())
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Locked {
    cost: u8,
    /// Random bytes that make every lock different, also for the same password. So nobody can work
    /// out a list of passwords in advance.
    salt: [u8; 32],
    secret: Vec<u8>,
    tag: [u8; 32],
    /// A hash of the rest. Anyone can make this one, so it is only against accidents. It lets a
    /// damaged file be told from a wrong password.
    seal: [u8; 32],
}

impl Locked {
    /// The `salt` has to be random, and never used before.
    pub(crate) fn new(secret: &[u8], password: &str, salt: [u8; 32]) -> Self {
        let mut locked = Locked {
            cost: COST,
            salt,
            secret: secret.to_vec(),
            tag: [0; 32],
            seal: [0; 32],
        };
        let (key, tag_key) = locked.keys(password);
        // With a new salt the key is new too, so there is nothing for a nonce to do.
        chacha20(&key, 0, &[0; 12], &mut locked.secret);
        locked.tag = hmac(&tag_key, &locked.signed());
        locked.seal = locked.make_seal();
        locked
    }

    /// Is it still as it was made? This needs no password.
    pub(crate) fn is_intact(&self) -> bool {
        self.seal == self.make_seal() && self.cost > 0 && self.cost <= MAX_COST
    }

    /// The secret. None if the password is wrong.
    pub(crate) fn open(&self, password: &str) -> Option<Vec<u8>> {
        if !self.is_intact() {
            return None;
        }
        let (key, tag_key) = self.keys(password);
        if hmac(&tag_key, &self.signed()) != self.tag {
            return None;
        }
        let mut secret = self.secret.clone();
        chacha20(&key, 0, &[0; 12], &mut secret);
        Some(secret)
    }

    fn keys(&self, password: &str) -> ([u8; 32], [u8; 32]) {
        let both = scrypt(password.as_bytes(), &self.salt, self.cost, BLOCK_SIZE, 1);
        let (mut key, mut tag_key) = ([0; 32], [0; 32]);
        key.copy_from_slice(&both[..32]);
        tag_key.copy_from_slice(&both[32..]);
        (key, tag_key)
    }

    fn signed(&self) -> Vec<u8> {
        [&b"loomi key"[..], &[self.cost], &self.salt, &self.secret].concat()
    }

    fn make_seal(&self) -> [u8; 32] {
        let mut seal = [0; 32];
        seal.copy_from_slice(&hash(&[&self.signed()[..], &self.tag].concat()));
        seal
    }
}

/// HMAC with SHA-256.
pub fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0; 64];
    if key.len() > block.len() {
        block[..32].copy_from_slice(&hash(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |with: u8| -> Vec<u8> { block.iter().map(|byte| byte ^ with).collect() };
    let inner = hash(&[&pad(0x36)[..], message].concat());
    let mut tag = [0; 32];
    tag.copy_from_slice(&hash(&[&pad(0x5c)[..], &inner].concat()));
    tag
}

/// PBKDF2 (RFC 8018) with one round, which is how scrypt uses it.
fn stretch(password: &[u8], salt: &[u8], len: usize) -> Vec<u8> {
    let mut bytes = vec![];
    let mut count: u32 = 1;
    while bytes.len() < len {
        bytes.extend_from_slice(&hmac(password, &[salt, &count.to_be_bytes()].concat()));
        count += 1;
    }
    bytes.truncate(len);
    bytes
}

/// 64 bytes that take `2 ^ cost * block_size * 128` bytes of memory to work out, and `rounds`
/// times as long as one round does. In the RFC these are N, r and p.
pub fn scrypt(password: &[u8], salt: &[u8], cost: u8, block_size: usize, rounds: usize) -> Vec<u8> {
    let round_bytes = block_size * 128;
    let mut bytes = stretch(password, salt, round_bytes * rounds);
    for round in bytes.chunks_mut(round_bytes) {
        let mut words: Vec<u32> = round.chunks(4).map(read_word).collect();
        fill_and_mix(&mut words, 1 << cost);
        for (out, word) in round.chunks_mut(4).zip(&words) {
            out.copy_from_slice(&word.to_le_bytes());
        }
    }
    stretch(password, &bytes, 64)
}

fn read_word(bytes: &[u8]) -> u32 {
    let mut word = [0; 4];
    word.copy_from_slice(bytes);
    u32::from_le_bytes(word)
}

/// Fill the memory with `count` steps, and then walk through it in an order that nobody knows
/// before they are there. Whoever kept less has to do steps again all the time.
fn fill_and_mix(words: &mut Vec<u32>, count: usize) {
    let len = words.len();
    let mut memory: Vec<u32> = Vec::with_capacity(len * count);
    let mut next = vec![0; len];
    for _ in 0..count {
        memory.extend_from_slice(words);
        mix_block(words, &mut next);
    }
    for _ in 0..count {
        // The first word of the last 64 bytes. `count` is a power of two, so more isn't needed.
        let place = words[len - 16] as usize % count;
        for (word, other) in words.iter_mut().zip(&memory[place * len..(place + 1) * len]) {
            *word ^= other;
        }
        mix_block(words, &mut next);
    }
}

/// Mix each 64 bytes with the ones before. The even ones go to the first half, the odd ones to the
/// second.
fn mix_block(words: &mut Vec<u32>, next: &mut Vec<u32>) {
    let (len, half) = (words.len(), words.len() / 32);
    let mut last = [0; 16];
    last.copy_from_slice(&words[len - 16..]);
    for (i, part) in words.chunks(16).enumerate() {
        for (word, other) in last.iter_mut().zip(part) {
            *word ^= other;
        }
        salsa8(&mut last);
        let place = (i / 2 + if i % 2 == 0 { 0 } else { half }) * 16;
        next[place..place + 16].copy_from_slice(&last);
    }
    ::std::mem::swap(words, next);
}

/// The Salsa20 core with 8 rounds.
fn salsa8(block: &mut [u32; 16]) {
    let mut x = *block;
    for _ in 0..4 {
        for &(a, b, c, d) in &[
            (0, 4, 8, 12), (5, 9, 13, 1), (10, 14, 2, 6), (15, 3, 7, 11),
            (0, 1, 2, 3), (5, 6, 7, 4), (10, 11, 8, 9), (15, 12, 13, 14),
        ] {
            x[b] ^= x[a].wrapping_add(x[d]).rotate_left(7);
            x[c] ^= x[b].wrapping_add(x[a]).rotate_left(9);
            x[d] ^= x[c].wrapping_add(x[b]).rotate_left(13);
            x[a] ^= x[d].wrapping_add(x[c]).rotate_left(18);
        }
    }
    for (word, other) in block.iter_mut().zip(&x) {
        *word = word.wrapping_add(*other);
    }
}

/// Hide `data`, or show it again, which is the same. Never use a key and nonce for two things.
pub fn chacha20(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    for (part, counter) in data.chunks_mut(64).zip(counter..) {
        let mut start = [0; 16];
        start[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
        for (word, bytes) in start[4..12].iter_mut().zip(key.chunks(4)) {
            *word = read_word(bytes);
        }
        start[12] = counter;
        for (word, bytes) in start[13..].iter_mut().zip(nonce.chunks(4)) {
            *word = read_word(bytes);
        }
        let mut x = start;
        for _ in 0..10 {
            for &(a, b, c, d) in &[
                (0, 4, 8, 12), (1, 5, 9, 13), (2, 6, 10, 14), (3, 7, 11, 15),
                (0, 5, 10, 15), (1, 6, 11, 12), (2, 7, 8, 13), (3, 4, 9, 14),
            ] {
                for &(left, right) in &[(16, 12), (8, 7)] {
                    x[a] = u32::wrapping_add(x[a], x[b]);
                    x[d] = u32::rotate_left(x[d] ^ x[a], left);
                    x[c] = u32::wrapping_add(x[c], x[d]);
                    x[b] = u32::rotate_left(x[b] ^ x[c], right);
                }
            }
        }
        let stream = x.iter().zip(&start).flat_map(|(one, other)| {
            u32::wrapping_add(*one, *other).to_le_bytes().to_vec()
        });
        part.iter_mut().zip(stream).for_each(|(byte, other)| *byte ^= other);
    }
}
