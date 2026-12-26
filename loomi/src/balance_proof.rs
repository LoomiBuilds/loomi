//! The `balance_proof` crate provides a proof that hidden amounts going in equal hidden amounts coming out.
//!
//! Subtract the outputs from the inputs. If the amounts cancel, no G is left, only
//! blinding * H. The sender proves they know that blinding with a Schnorr proof
//! (Claus Schnorr, 1989), made non-interactive with a hash (Fiat and Shamir, 1986).
//! Mimblewimble's kernels and Zcash Sapling's binding signature use the same idea.
//!
//! This doesn't show that each amount is in range. An output of minus 500 would still
//! balance, so a payment needs a range proof as well.

use commitment::{blinding_base, Blinding, Commitment};
use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::Identity;
use sha2::{Digest, Sha512};

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct BalanceProof {
    nonce_point: [u8; 32],
    response: [u8; 32],
}

impl BalanceProof {
    /// `secret` is the sum of the input blindings minus the sum of the output blindings.
    /// If the amounts don't balance, this still returns a proof, but it won't verify.
    pub fn new(
        inputs: &[Commitment],
        outputs: &[Commitment],
        secret: &Blinding,
        message: &[u8],
    ) -> Self {
        // A nonce used twice would give the secret away, so always draw a new one.
        let nonce = Blinding::random().0;
        let nonce_point = (blinding_base() * nonce).compress().to_bytes();
        let response = nonce + challenge(inputs, outputs, &nonce_point, message) * secret.0;
        BalanceProof {
            nonce_point,
            response: response.to_bytes(),
        }
    }

    /// Check the proof against the hidden amounts and the message it was made for.
    pub fn verify(&self, inputs: &[Commitment], outputs: &[Commitment], message: &[u8]) -> bool {
        let response: Option<Scalar> = Scalar::from_canonical_bytes(self.response).into();
        match (response, sum(inputs), sum(outputs)) {
            (Some(response), Some(spent), Some(created)) => {
                let challenge = challenge(inputs, outputs, &self.nonce_point, message);
                let expected = blinding_base() * response - (spent - created) * challenge;
                expected.compress().to_bytes() == self.nonce_point
            }
            _ => false,
        }
    }
}

/// Add up commitments. None if one isn't a valid point.
fn sum(commitments: &[Commitment]) -> Option<RistrettoPoint> {
    let mut total = RistrettoPoint::identity();
    for commitment in commitments {
        total += commitment.point()?;
    }
    Some(total)
}

/// Hash everything the proof is about, so it can't be reused for another payment.
/// The counts keep an input from being read as an output.
fn challenge(
    inputs: &[Commitment],
    outputs: &[Commitment],
    nonce_point: &[u8; 32],
    message: &[u8],
) -> Scalar {
    let mut hasher = Sha512::default();
    hasher.input(b"loomi balance proof");
    for side in &[inputs, outputs] {
        hasher.input(&(side.len() as u64).to_le_bytes());
        for commitment in side.iter() {
            hasher.input(&commitment.0);
        }
    }
    hasher.input(nonce_point);
    hasher.input(message);
    let mut bytes = [0u8; 64];
    bytes.copy_from_slice(&hasher.result());
    Scalar::from_bytes_mod_order_wide(&bytes)
}
