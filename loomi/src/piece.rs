//! The `piece` crate cuts a stretch of history into pieces that can be sent separately.
//! Some of them can get lost on the way, and the rest still rebuild all of it.
//!
//! The method is a Reed-Solomon erasure code (Reed and Solomon, 1960). Solana's Turbine uses
//! one for its "shreds". This is a small version of that idea, not their format: it leaves out
//! the tree of machines that passes the pieces along.
//!
//! Take the first byte of each real piece as the heights of a curve at 0, 1, 2 and so on. An
//! extra piece holds the height further along. With `needed` real pieces, any `needed` points
//! are enough to draw the same curve again. Do the same for every other byte.
//!
//! Checking a signature takes much longer than hashing. So the leader doesn't sign each piece,
//! but the root of a tree of all of them, the same kind as in `receipt`. Each piece brings its
//! path to that root, so it can still be checked alone, and the signature only once for all.
//! As far as I know, Solana's shreds went from one signature each to such a tree too.

use bincode::{deserialize, serialize};
use checked::Signatures;
use entry::Entry;
use hash::{hash, Hash};
use receipt::{climb_all, top, Step};
use signature::{KeyPair, PublicKey, Signature, SignatureUtil};

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Piece {
    /// The hash of everything that was cut up. Pieces that share it belong together.
    pub batch: Hash,
    /// How many bytes were cut up. The last real pieces may be padded with zeros.
    pub len: u64,
    /// How many different pieces it takes to rebuild the history.
    pub needed: u8,
    /// Where on the curve this piece is. Below `needed`, it is a real piece.
    pub index: u8,
    pub bytes: Vec<u8>,
    /// From this piece up to the root of all that were cut together.
    pub path: Vec<Step>,
    /// Whoever cut it signed that root, so a forged piece can be left out before rebuilding.
    pub sig: Signature,
}

impl Piece {
    /// Events start with 0, pairs with 1 and accounts with 2, so none can pass for another.
    fn leaf(&self) -> Hash {
        let mut data = vec![3];
        let parts = (&self.batch, self.len, self.needed, self.index, &self.bytes);
        data.extend(serialize(&parts).unwrap());
        hash(&data)
    }

    /// The root that whoever cut it has signed. It is the same for all that were cut together.
    pub fn root(&self) -> Hash {
        top(self.leaf(), &self.path)
    }

    /// Sign this one alone, as a tree with nothing else in it.
    pub fn sign(&mut self, leader: &KeyPair) {
        self.path = vec![];
        self.sig = sign_root(&self.leaf(), leader);
    }

    pub fn verify(&self, leader: &PublicKey) -> bool {
        self.verify_with(leader, &mut Signatures::default())
    }

    /// The same, for someone who may have seen other pieces with this signature.
    pub fn verify_with(&self, leader: &PublicKey, signatures: &mut Signatures) -> bool {
        self.needed > 0
            && self.bytes.len() as u64 == piece_size(self.len, self.needed)
            && signatures.verify(leader, &sign_data(&self.root()), &self.sig)
    }
}

/// The label keeps this signature from being read as one for something else.
fn sign_data(root: &Hash) -> Vec<u8> {
    serialize(&("loomi pieces", root)).unwrap()
}

fn sign_root(root: &Hash, leader: &KeyPair) -> Signature {
    Signature::clone_from_slice(leader.sign(&sign_data(root)).as_ref())
}

/// `len` split `needed` ways, rounded up.
fn piece_size(len: u64, needed: u8) -> u64 {
    let needed = u64::from(needed);
    len / needed + if len % needed == 0 { 0 } else { 1 }
}

/// Cut `entries` into `needed` real pieces and add `extra` ones. Any `needed` of them will do.
/// None if no real pieces are asked for, or more than the 256 that a byte can number.
pub fn split(entries: &[Entry], needed: u8, extra: u8, leader: &KeyPair) -> Option<Vec<Piece>> {
    split_bytes(serialize(entries).unwrap(), needed, extra, leader)
}

/// The same for anything that was turned into bytes already.
pub fn split_bytes(
    data: Vec<u8>,
    needed: u8,
    extra: u8,
    leader: &KeyPair,
) -> Option<Vec<Piece>> {
    let (root, pieces) = cut(data, needed, extra)?;
    Some(with_sig(pieces, sign_root(&root, leader)))
}

/// Cut the same bytes the same way as before, without the leader. The signature from then still
/// fits, because it is for the root, and that comes out the same. This doesn't check it.
pub(crate) fn split_again(
    data: Vec<u8>,
    needed: u8,
    extra: u8,
    sig: Signature,
) -> Option<Vec<Piece>> {
    cut(data, needed, extra).map(|(_, pieces)| with_sig(pieces, sig))
}

fn with_sig(mut pieces: Vec<Piece>, sig: Signature) -> Vec<Piece> {
    for piece in &mut pieces {
        piece.sig = sig;
    }
    pieces
}

/// The `Piece::root` that these bytes have when they are cut honestly. A leader can also sign
/// good and broken pieces together. Then it depends on which ones arrive whether they can be put
/// together, and everyone would believe something else. So whoever has put them together should
/// cut them again and compare. Then either all pieces of a cut are good, or nobody takes it.
/// HoneyBadger BFT (Miller and others, 2016) checks it like this.
pub(crate) fn root_of(data: Vec<u8>, needed: u8, extra: u8) -> Option<Hash> {
    cut(data, needed, extra).map(|(root, _)| root)
}

/// Everything about cutting but the signature.
fn cut(mut data: Vec<u8>, needed: u8, extra: u8) -> Option<(Hash, Vec<Piece>)> {
    let total = u16::from(needed) + u16::from(extra);
    if needed == 0 || total > 256 {
        return None;
    }
    let (batch, len) = (hash(&data), data.len() as u64);
    let size = piece_size(len, needed) as usize;
    data.resize(size * needed as usize, 0);

    let real: Vec<(u8, &[u8])> = (0..needed).zip(data.chunks(size)).collect();
    let shares = shares_of(&real);
    let mut pieces: Vec<Piece> = (0..total)
        .map(|index| Piece {
            batch,
            len,
            needed,
            index: index as u8,
            bytes: match real.get(index as usize) {
                Some(piece) => piece.1.to_vec(),
                None => point_on_curve(&real, &shares, index as u8),
            },
            path: vec![],
            sig: Signature::default(),
        })
        .collect();

    let (root, paths) = climb_all(pieces.iter().map(Piece::leaf).collect())?;
    for (piece, path) in pieces.iter_mut().zip(paths) {
        piece.path = path;
    }
    Some((root, pieces))
}

/// Rebuild the history from any `needed` different pieces that `leader` signed. The first good
/// piece decides which history that is, and pieces of any other are left out.
/// This only undoes `split`. Check the entries with `verify_slice` before trusting them.
pub fn join(pieces: &[Piece], leader: &PublicKey) -> Option<Vec<Entry>> {
    deserialize(&join_bytes(pieces, leader)?).ok()
}

/// The same for what `split_bytes` cut.
pub fn join_bytes(pieces: &[Piece], leader: &PublicKey) -> Option<Vec<u8>> {
    let mut signatures = Signatures::default();
    let mut good = pieces.iter().filter(|piece| piece.verify_with(leader, &mut signatures));
    let first = good.next()?;
    let needed = first.needed as usize;
    let mut points = vec![(first.index, &first.bytes[..])];
    for piece in good {
        let same = (piece.batch, piece.len, piece.needed) == (first.batch, first.len, first.needed);
        let repeated = points.iter().any(|&(index, _)| index == piece.index);
        if points.len() < needed && same && !repeated {
            points.push((piece.index, &piece.bytes[..]));
        }
    }
    if points.len() < needed {
        return None;
    }

    let mut data = rebuild(&points);
    data.truncate(first.len as usize);
    if hash(&data) != first.batch {
        return None;
    }
    Some(data)
}

/// All the real pieces in a row, from as many different ones as there are real ones.
fn rebuild(points: &[(u8, &[u8])]) -> Vec<u8> {
    let shares = shares_of(points);
    let mut data = vec![];
    for index in 0..points.len() as u8 {
        // A real piece that arrived is used as it is. Only the missing ones are worked out.
        match points.iter().find(|point| point.0 == index) {
            Some(point) => data.extend_from_slice(point.1),
            None => data.extend(point_on_curve(points, &shares, index)),
        }
    }
    data
}

/// Only the bytes, for two who are sure of each other already, see `wire`. None for the same reasons as
/// in `split`.
pub(crate) fn cut_plain(mut data: Vec<u8>, needed: u8, extra: u8) -> Option<Vec<Vec<u8>>> {
    let total = u16::from(needed) + u16::from(extra);
    if needed == 0 || total > 256 || data.is_empty() {
        return None;
    }
    let size = piece_size(data.len() as u64, needed) as usize;
    data.resize(size * needed as usize, 0);
    let real: Vec<(u8, &[u8])> = (0..needed).zip(data.chunks(size)).collect();
    let shares = shares_of(&real);
    let spare = (u16::from(needed)..total).map(|x| point_on_curve(&real, &shares, x as u8));
    Some(real.iter().map(|piece| piece.1.to_vec()).chain(spare).collect())
}

/// Put together what `cut_plain` cut. `parts` are exactly as many as are needed, all different and equally
/// long, each with its place. `len` is how long it was.
pub(crate) fn join_plain(parts: &[(u8, Vec<u8>)], len: usize) -> Vec<u8> {
    let points: Vec<(u8, &[u8])> = parts.iter().map(|part| (part.0, &part.1[..])).collect();
    let mut data = rebuild(&points);
    data.truncate(len);
    data
}

/// The part of how much each point counts that is the same at every `x`. The points must all be at
/// different places. Dividing is slow, so gather everything to divide by and do it once.
fn shares_of(points: &[(u8, &[u8])]) -> Vec<u8> {
    let share = |&(here, _): &(u8, &[u8])| {
        let others = points.iter().filter(|point| point.0 != here);
        invert(others.fold(1, |below, &(there, _)| multiply(below, here ^ there)))
    };
    points.iter().map(share).collect()
}

/// Draw the curve through `points` and return its height at `x`, for every byte (Lagrange
/// interpolation). `shares` are the `shares_of` these points.
fn point_on_curve(points: &[(u8, &[u8])], shares: &[u8], x: u8) -> Vec<u8> {
    // For each point, the distances from `x` to all that come after it, multiplied.
    let mut after = vec![1; points.len()];
    for i in (1..points.len()).rev() {
        after[i - 1] = multiply(after[i], x ^ points[i].0);
    }
    let mut before = 1;
    let mut heights = vec![0; points[0].1.len()];
    for ((&(here, bytes), share), after) in points.iter().zip(shares).zip(after) {
        // How much this point counts at `x`: all of it if `x` is here, none at the others.
        let weight = multiply(multiply(before, after), *share);
        before = multiply(before, x ^ here);
        // A byte has only 256 values, so work out each answer once and look it up after that. Those with
        // one bit are multiplied. All others are a sum of two that are there already.
        let mut answers = [0; 256];
        for byte in 1..256usize {
            let rest = byte & (byte - 1);
            answers[byte] = match rest {
                0 => multiply(weight, byte as u8),
                _ => answers[rest] ^ answers[byte ^ rest],
            };
        }
        for (height, byte) in heights.iter_mut().zip(bytes) {
            *height ^= answers[*byte as usize];
        }
    }
    heights
}

/// Multiply in GF(256), the arithmetic AES uses. Every answer fits in one byte, and dividing
/// always works out exactly. Adding and subtracting are both xor.
fn multiply(mut a: u8, mut b: u8) -> u8 {
    let mut product = 0;
    while b != 0 {
        if b & 1 != 0 {
            product ^= a;
        }
        let overflow = a & 0x80 != 0;
        a <<= 1;
        if overflow {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    product
}

/// The number that gives 1 when multiplied by `a`. That is `a` to the power 254.
fn invert(a: u8) -> u8 {
    (0..254).fold(1, |power, _| multiply(power, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_byte_arithmetic() {
        assert_eq!(multiply(0x57, 0x83), 0xc1); // the example in the AES standard
        for a in 1..=255 {
            assert_eq!(multiply(a, invert(a)), 1);
        }
    }
}
