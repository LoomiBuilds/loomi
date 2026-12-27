//! The `commitment` crate provides functionality for hiding an amount while still being able to add it up.
//!
//! These are Pedersen commitments (Torben Pedersen, 1991), the idea Confidential Transactions
//! and Monero use for hidden amounts: C = tokens * G + blinding * H.
//! The blinding hides the number. Adding two commitments adds the numbers inside them.
//!
//! A commitment alone doesn't show that its amount is in range. That needs a range proof.

use curve25519_dalek::constants::{RISTRETTO_BASEPOINT_COMPRESSED, RISTRETTO_BASEPOINT_POINT};
use curve25519_dalek::ristretto::{CompressedRistretto, RistrettoPoint};
use curve25519_dalek::scalar::Scalar;
use sha2::{Digest, Sha512};
use std::fs::File;
use std::io::Read;

/// The secret that hides an amount. It has no Debug or Serialize, so it can't be
/// printed or put in the ledger by accident.
#[derive(Clone)]
pub struct Blinding(pub(crate) Scalar);

/// Fill this from the operating system's random source (unix only). Panics if there is none.
pub(crate) fn random_bytes(bytes: &mut [u8]) {
    File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(bytes))
        .expect("read random bytes");
}

impl Blinding {
    /// Return a new secret from the operating system's random source (unix only).
    /// Use each one for a single commitment. Panics rather than go on without randomness.
    pub fn random() -> Self {
        let mut bytes = [0u8; 64];
        random_bytes(&mut bytes);
        Blinding(Scalar::from_bytes_mod_order_wide(&bytes))
    }

    /// Return the secret that opens the sum of two commitments.
    pub fn plus(&self, other: &Blinding) -> Blinding {
        Blinding(self.0 + other.0)
    }

    /// Return the secret that is left after taking another one away.
    pub fn minus(&self, other: &Blinding) -> Blinding {
        Blinding(self.0 - other.0)
    }
}

/// A hidden amount, stored as a compressed Ristretto point.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct Commitment(pub(crate) [u8; 32]);

impl Commitment {
    pub fn new(tokens: u64, blinding: &Blinding) -> Self {
        let point = RISTRETTO_BASEPOINT_POINT * Scalar::from(tokens) + blinding_base() * blinding.0;
        Commitment(point.compress().to_bytes())
    }

    /// Check a claimed amount against this commitment.
    pub fn opens_to(&self, tokens: u64, blinding: &Blinding) -> bool {
        *self == Commitment::new(tokens, blinding)
    }

    /// Add two hidden amounts without opening either. None if one isn't a valid point.
    pub fn plus(&self, other: &Commitment) -> Option<Commitment> {
        let sum = self.point()? + other.point()?;
        Some(Commitment(sum.compress().to_bytes()))
    }

    pub(crate) fn point(&self) -> Option<RistrettoPoint> {
        CompressedRistretto(self.0).decompress()
    }
}

/// The second base point, H. It is hashed from a fixed label and G, so that nobody
/// knows a number x with H = x * G. Whoever knew one could open a commitment to any amount.
pub(crate) fn blinding_base() -> RistrettoPoint {
    let mut hasher = Sha512::default();
    hasher.input(b"loomi pedersen blinding base");
    hasher.input(RISTRETTO_BASEPOINT_COMPRESSED.as_bytes());
    let mut bytes = [0u8; 64];
    bytes.copy_from_slice(&hasher.result());
    RistrettoPoint::from_uniform_bytes(&bytes)
}
