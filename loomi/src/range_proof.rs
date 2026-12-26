//! The `range_proof` crate provides a proof that a hidden amount is between 0 and 2^64 - 1.
//!
//! The amount is split into 64 bits and each bit gets its own Pedersen commitment. Added up
//! with weights 1, 2, 4 and so on, they must give the commitment to the whole amount.
//! For each bit, the sender proves it is 0 or 1 without saying which. That is an OR of two
//! Schnorr proofs (Cramer, Damgard and Schoenmakers, 1994): one is real, the other is made
//! up backwards, and nobody can tell them apart. A hash picks the challenge (Fiat and Shamir, 1986).
//! The first Confidential Transactions design also proved ranges digit by digit.
//!
//! This is the simple way, and it is big: about 8 KB for each amount. Bulletproofs do the same
//! job in under 1 KB. Making a proof also branches on the secret bits, so its timing may leak them.

use commitment::{blinding_base, Blinding, Commitment};
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::Identity;
use sha2::{Digest, Sha512};

const BITS: usize = 64;

/// A hidden bit, and the proof that it is 0 or 1. The challenge for the "it is 1" side isn't
/// stored: the two sides must add up to the shared challenge, so only one can be chosen freely.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
struct BitProof {
    commitment: Commitment,
    zero_challenge: [u8; 32],
    zero_response: [u8; 32],
    one_response: [u8; 32],
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct RangeProof {
    challenge: [u8; 32],
    bits: Vec<BitProof>,
}

impl RangeProof {
    /// Prove the range of `Commitment::new(tokens, blinding)`.
    pub fn new(tokens: u64, blinding: &Blinding) -> Self {
        let base = blinding_base();
        let keys = split(blinding);
        let mut commitments = vec![];
        let mut nonce_points = vec![];
        let mut secrets = vec![];
        for (i, key) in keys.iter().enumerate() {
            let bit = (tokens >> i) & 1;
            let commitment = Commitment::new(bit, key);
            let point = base * key.0 + RISTRETTO_BASEPOINT_POINT * Scalar::from(bit);

            // The true side gets a fresh nonce. The false side picks its answer first
            // and works back to the nonce point that fits.
            let nonce = Blinding::random().0;
            let fake_challenge = Blinding::random().0;
            let fake_response = Blinding::random().0;
            let real_point = base * nonce;
            nonce_points.push(if bit == 0 {
                let fake = point - RISTRETTO_BASEPOINT_POINT;
                [real_point, base * fake_response - fake * fake_challenge]
            } else {
                [base * fake_response - point * fake_challenge, real_point]
            });
            commitments.push(commitment);
            secrets.push((bit, nonce, fake_challenge, fake_response));
        }

        let whole = Commitment::new(tokens, blinding);
        let challenge = challenge(&whole, &commitments, &nonce_points);
        let mut bits = vec![];
        for (i, &(bit, nonce, fake_challenge, fake_response)) in secrets.iter().enumerate() {
            let real_challenge = challenge - fake_challenge;
            let real_response = nonce + real_challenge * keys[i].0;
            let (zero_challenge, zero_response, one_response) = if bit == 0 {
                (real_challenge, real_response, fake_response)
            } else {
                (fake_challenge, fake_response, real_response)
            };
            bits.push(BitProof {
                commitment: commitments[i],
                zero_challenge: zero_challenge.to_bytes(),
                zero_response: zero_response.to_bytes(),
                one_response: one_response.to_bytes(),
            });
        }
        RangeProof {
            challenge: challenge.to_bytes(),
            bits,
        }
    }

    /// Check that the amount hidden in `commitment` is in range.
    pub fn verify(&self, commitment: &Commitment) -> bool {
        self.check(commitment).unwrap_or(false)
    }

    /// None if some part isn't a valid point or number.
    fn check(&self, whole: &Commitment) -> Option<bool> {
        if self.bits.len() != BITS {
            return Some(false);
        }
        let base = blinding_base();
        let shared = scalar(self.challenge)?;
        let mut total = RistrettoPoint::identity();
        let mut commitments = vec![];
        let mut nonce_points = vec![];
        // From the highest bit down, doubling the total each time, gives bit i the weight 2^i.
        for bit in self.bits.iter().rev() {
            let point = bit.commitment.point()?;
            total = total + total + point;
            let zero_challenge = scalar(bit.zero_challenge)?;
            let one_challenge = shared - zero_challenge;
            nonce_points.push([
                base * scalar(bit.zero_response)? - point * zero_challenge,
                base * scalar(bit.one_response)?
                    - (point - RISTRETTO_BASEPOINT_POINT) * one_challenge,
            ]);
            commitments.push(bit.commitment);
        }
        commitments.reverse();
        nonce_points.reverse();
        let adds_up = whole.point()? == total;
        Some(adds_up && challenge(whole, &commitments, &nonce_points) == shared)
    }
}

/// Split a secret into one for each bit, so that the weighted sum gives the secret back.
fn split(blinding: &Blinding) -> Vec<Blinding> {
    let mut keys: Vec<Blinding> = (0..BITS).map(|_| Blinding::random()).collect();
    let mut first = blinding.0;
    for (i, key) in keys.iter().enumerate().skip(1) {
        first -= key.0 * Scalar::from(1u64 << i);
    }
    keys[0] = Blinding(first);
    keys
}

fn scalar(bytes: [u8; 32]) -> Option<Scalar> {
    Scalar::from_canonical_bytes(bytes).into()
}

/// Hash the whole amount's commitment, every bit and every nonce point, so that nothing
/// can be changed after the challenge is known.
fn challenge(
    whole: &Commitment,
    commitments: &[Commitment],
    nonce_points: &[[RistrettoPoint; 2]],
) -> Scalar {
    let mut hasher = Sha512::default();
    hasher.input(b"loomi range proof");
    hasher.input(&whole.0);
    for (commitment, points) in commitments.iter().zip(nonce_points) {
        hasher.input(&commitment.0);
        hasher.input(points[0].compress().as_bytes());
        hasher.input(points[1].compress().as_bytes());
    }
    let mut bytes = [0u8; 64];
    bytes.copy_from_slice(&hasher.result());
    Scalar::from_bytes_mod_order_wide(&bytes)
}
