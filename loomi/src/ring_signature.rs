//! The `ring_signature` crate lets one owner out of a group sign without showing which one it was.
//!
//! The group is a list of one-time addresses, called a ring. The signer needs the key for one
//! of them, and nothing from the others. Ring signatures are from Rivest, Shamir and
//! Tauman (2001). This is the kind Monero started its hidden amounts with: the linkable one from
//! Liu, Wei and Wong (2004), in the shorter form by Adam Back (2015).
//!
//! For each address P in the ring there is a response s, and a challenge c that is hashed from
//! the step before it:
//!
//!   L = s * G + c * P,  R = s * Hp(P) + c * I,  next c = Hash(ring, I, message, L, R)
//!
//! The last step has to lead back to the first challenge. Only someone who knows the secret x
//! behind one of the addresses can close that circle, and it looks the same at every address.
//!
//! I = x * Hp(P) is the key image, from CryptoNote (Nicolas van Saberhagen, 2013). It is always
//! the same for the same key, so using a key twice shows, but not whose key it was.
//!
//! This only signs. A payment also has to show that its amount is the one in the coin that was
//! really spent, and `coin_ring` does both at once. A coin that is spent openly uses this with
//! a ring of one, to leave the same mark. A small ring hides little, and choosing the others
//! well is up to the caller.

use commitment::Blinding;
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::Identity;
use one_time_address::{point, OneTimeAddress, OneTimeKey};
use sha2::{Digest, Sha512};

/// The mark that a key leaves on everything it signs here.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub struct KeyImage(pub(crate) [u8; 32]);

impl KeyImage {
    pub(crate) fn new(key: &OneTimeKey) -> Self {
        let address = (RISTRETTO_BASEPOINT_POINT * key.0).compress().to_bytes();
        KeyImage((hash_to_point(&address) * key.0).compress().to_bytes())
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct RingSignature {
    pub image: KeyImage,
    /// The challenge for the first address. The others follow from it.
    challenge: [u8; 32],
    /// One for each address in the ring, in the same order.
    responses: Vec<[u8; 32]>,
}

impl RingSignature {
    /// Sign for the whole ring with the key for one address in it. None if the key fits none
    /// of them, or if one isn't a valid point.
    pub fn new(key: &OneTimeKey, ring: &[OneTimeAddress], message: &[u8]) -> Option<Self> {
        let signer = ring.iter().position(|to| key.opens(to))?;
        let keys = ring_points(ring)?;
        let image = hash_to_point(&ring[signer].key) * key.0;
        let compressed = KeyImage(image.compress().to_bytes());
        let transcript = transcript(ring, &compressed, message);

        // Start at the signer with a nonce, and go around with random responses for the others.
        // A nonce used twice would give the key away, so always draw a new one.
        let nonce = Blinding::random().0;
        let mut responses: Vec<_> = ring.iter().map(|_| Blinding::random().0).collect();
        let mut challenge = next_challenge(
            &transcript,
            &(RISTRETTO_BASEPOINT_POINT * nonce),
            &(hash_to_point(&ring[signer].key) * nonce),
        );
        let mut first = challenge;
        for step in 1..ring.len() {
            let i = (signer + step) % ring.len();
            if i == 0 {
                first = challenge;
            }
            let to = (&ring[i], &keys[i]);
            challenge = follow(&transcript, to, &image, &responses[i], &challenge);
        }
        if signer == 0 {
            first = challenge;
        }

        // Back at the signer, the key gives the one response that fits the nonce.
        responses[signer] = nonce - challenge * key.0;
        Some(RingSignature {
            image: compressed,
            challenge: first.to_bytes(),
            responses: responses.iter().map(Scalar::to_bytes).collect(),
        })
    }

    /// Check that the owner of one address in `ring` signed `message`. Whether the image was
    /// seen before is for the caller to check.
    pub fn verify(&self, ring: &[OneTimeAddress], message: &[u8]) -> bool {
        self.closes(ring, message).unwrap_or(false)
    }

    /// None if some part isn't a valid point or number.
    fn closes(&self, ring: &[OneTimeAddress], message: &[u8]) -> Option<bool> {
        // An empty ring would lead back to its start without anyone signing.
        if ring.is_empty() || ring.len() != self.responses.len() {
            return Some(false);
        }
        // An image of zero belongs to no real key.
        let image = point(&self.image.0)?;
        if image == RistrettoPoint::identity() {
            return Some(false);
        }

        let keys = ring_points(ring)?;
        let transcript = transcript(ring, &self.image, message);
        let first = number(&self.challenge)?;
        let mut challenge = first;
        for (to, response) in ring.iter().zip(&keys).zip(&self.responses) {
            challenge = follow(&transcript, to, &image, &number(response)?, &challenge);
        }
        Some(challenge == first)
    }
}

/// Go from the challenge for one address to the challenge for the next.
fn follow(
    transcript: &Sha512,
    (to, key): (&OneTimeAddress, &RistrettoPoint),
    image: &RistrettoPoint,
    response: &Scalar,
    challenge: &Scalar,
) -> Scalar {
    let left = RISTRETTO_BASEPOINT_POINT * response + key * challenge;
    let right = hash_to_point(&to.key) * response + image * challenge;
    next_challenge(transcript, &left, &right)
}

/// Hash what stays the same all the way around. The number of addresses goes in first, so
/// that part of the message can't be read as one more address.
fn transcript(ring: &[OneTimeAddress], image: &KeyImage, message: &[u8]) -> Sha512 {
    let mut hasher = Sha512::default();
    hasher.input(b"loomi ring signature");
    hasher.input(&Scalar::from(ring.len() as u64).to_bytes());
    for to in ring {
        hasher.input(&to.key);
    }
    hasher.input(&image.0);
    hasher.input(message);
    hasher
}

fn next_challenge(transcript: &Sha512, left: &RistrettoPoint, right: &RistrettoPoint) -> Scalar {
    let mut hasher = transcript.clone();
    hasher.input(left.compress().as_bytes());
    hasher.input(right.compress().as_bytes());
    Scalar::from_bytes_mod_order_wide(&finish(hasher))
}

/// Hp, a point for each address that nobody knows the secret of. With a known one,
/// everybody could work out the images and see who signed.
pub(crate) fn hash_to_point(key: &[u8; 32]) -> RistrettoPoint {
    let mut hasher = Sha512::default();
    hasher.input(b"loomi key image base");
    hasher.input(key);
    RistrettoPoint::from_uniform_bytes(&finish(hasher))
}

pub(crate) fn finish(hasher: Sha512) -> [u8; 64] {
    let mut bytes = [0u8; 64];
    bytes.copy_from_slice(&hasher.result());
    bytes
}

fn ring_points(ring: &[OneTimeAddress]) -> Option<Vec<RistrettoPoint>> {
    ring.iter().map(|to| point(&to.key)).collect()
}

pub(crate) fn number(bytes: &[u8; 32]) -> Option<Scalar> {
    Scalar::from_canonical_bytes(*bytes).into()
}
