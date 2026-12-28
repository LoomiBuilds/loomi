//! The `signature` crate provides functionality for public and private keys

use curve25519_dalek::edwards::EdwardsPoint;
use generic_array::GenericArray;
use generic_array::typenum::{U32, U64};
use ring::signature::Ed25519KeyPair;
use ring::{rand, signature};
use sha2::{Digest, Sha512};
use untrusted;

pub type KeyPair = Ed25519KeyPair;
pub type PublicKey = GenericArray<u8, U32>;
pub type Signature = GenericArray<u8, U64>;

pub trait KeyPairUtil {
    fn new() -> Self;
    fn pubkey(&self) -> PublicKey;
}

impl KeyPairUtil for Ed25519KeyPair {
    /// Return a new ED25519 keypair
    fn new() -> Self {
        let rng = rand::SystemRandom::new();
        let pkcs8_bytes = signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        signature::Ed25519KeyPair::from_pkcs8(untrusted::Input::from(&pkcs8_bytes)).unwrap()
    }

    /// Return the public key for the given keypair
    fn pubkey(&self) -> PublicKey {
        GenericArray::clone_from_slice(self.public_key_bytes())
    }
}

/// The key that always comes from the same secret bytes. The library only makes keys out of a whole file, and
/// that has the public key in it too. So this puts one together, and the library checks that both belong together.
pub fn from_secret(secret: &[u8; 32]) -> KeyPair {
    let rng = rand::SystemRandom::new();
    let mut pkcs8 = signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
    let mut scalar = [0; 32];
    scalar.copy_from_slice(&Sha512::digest(secret)[..32]);
    let public = EdwardsPoint::mul_base_clamped(scalar).compress();
    pkcs8[16..48].copy_from_slice(secret);
    pkcs8[53..].copy_from_slice(public.as_bytes());
    signature::Ed25519KeyPair::from_pkcs8(untrusted::Input::from(&pkcs8)).expect("the two keys belong together")
}

pub trait SignatureUtil {
    fn verify(&self, peer_public_key_bytes: &[u8], msg_bytes: &[u8]) -> bool;
}

impl SignatureUtil for GenericArray<u8, U64> {
    fn verify(&self, peer_public_key_bytes: &[u8], msg_bytes: &[u8]) -> bool {
        let peer_public_key = untrusted::Input::from(peer_public_key_bytes);
        let msg = untrusted::Input::from(msg_bytes);
        let sig = untrusted::Input::from(self);
        signature::verify(&signature::ED25519, peer_public_key, msg, sig).is_ok()
    }
}