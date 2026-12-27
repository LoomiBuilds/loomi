//! The `one_time_address` crate lets someone be paid without the ledger showing that it was them.
//!
//! These are the one-time addresses from CryptoNote (Nicolas van Saberhagen, 2013), which
//! Monero uses. A receiver hands out one address with two public keys, A = a * G and B = b * G.
//! For each payment the sender picks a new secret r and works out
//!
//!   key = Hash(r * A) * G + B, published together with the hint R = r * G.
//!
//! The receiver gets the same hash from a * R, because r * A = a * R (Diffie and Hellman, 1976).
//! Everyone else sees two points that look random. The secret behind the key is Hash(a * R) + b.
//! The sender knows the hash but not b, so they can make the key and still not use it.
//!
//! That secret can sign a message, and anyone can check the signature against the one-time
//! address. It is a Schnorr signature (Claus Schnorr, 1989), made non-interactive with a hash
//! (Fiat and Shamir, 1986).
//!
//! The `addressed_payment` crate pays to these addresses, and the `coin_record` crate asks
//! for the signature when such a coin is spent.

use commitment::Blinding;
use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::{CompressedRistretto, RistrettoPoint};
use curve25519_dalek::scalar::Scalar;
use hash::Hash;
use hidden_payment::Coin;
use sha2::{Digest, Sha512};
use signature::KeyPair;

/// What a receiver keeps to themselves. Like Blinding, it can't be printed or put in the
/// ledger by accident.
pub struct ReceiverKeys {
    view: Scalar,
    spend: Scalar,
}

/// What a receiver hands out. It can be used for any number of payments.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct Address {
    view: [u8; 32],
    spend: [u8; 32],
}

impl Address {
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        [self.view, self.spend].concat()
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 64 {
            return None;
        }
        let mut address = Address { view: [0; 32], spend: [0; 32] };
        address.view.copy_from_slice(&bytes[..32]);
        address.spend.copy_from_slice(&bytes[32..]);
        Some(address)
    }
}

/// Where a single payment goes, as everyone sees it.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct OneTimeAddress {
    pub(crate) key: [u8; 32],
    hint: [u8; 32],
}

/// The point that only the sender and the receiver of one payment can work out.
pub(crate) struct SharedSecret(RistrettoPoint);

const ADDRESS_LABEL: &[u8] = b"loomi one-time address";

/// The secret behind a single one-time address.
#[derive(Clone)]
pub struct OneTimeKey(pub(crate) Scalar);

/// Shows that whoever signed knows the secret behind a one-time address.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct OneTimeSignature {
    nonce_point: [u8; 32],
    response: [u8; 32],
}

impl ReceiverKeys {
    pub fn new() -> Self {
        ReceiverKeys {
            view: Blinding::random().0,
            spend: Blinding::random().0,
        }
    }

    /// The keys that belong to an ordinary key, so that one key file is enough for both.
    ///
    /// They come from a signature that nobody else can make, and that is always the same. Some
    /// wallets for other chains get extra keys in this way too. It means that this message must
    /// never be signed for anyone: whoever has the signature has the keys.
    pub fn from_keypair(keypair: &KeyPair) -> Self {
        let secret = keypair.sign(b"loomi hidden keys, never sign this for anyone");
        ReceiverKeys {
            view: number(b"loomi view key", &[secret.as_ref()]),
            spend: number(b"loomi spend key", &[secret.as_ref()]),
        }
    }

    /// The coin for a deposit of your own. Its secret comes from the keys and from things that
    /// are in the ledger, so it can always be worked out again. Use each `last_id` only once.
    pub fn deposit_coin(&self, tokens: u64, last_id: &Hash) -> Coin {
        let view = self.view.to_bytes();
        let secret = number(b"loomi deposit", &[&view, &tokens.to_le_bytes(), last_id]);
        Coin {
            tokens,
            blinding: Blinding(secret),
            key: None,
        }
    }

    pub fn address(&self) -> Address {
        Address {
            view: public(&self.view),
            spend: public(&self.spend),
        }
    }

    /// Return the secret for a one-time address, or None if it belongs to someone else.
    pub fn key_for(&self, to: &OneTimeAddress) -> Option<OneTimeKey> {
        self.key_and_secret(to).map(|(key, _)| key)
    }

    /// Also return the secret shared with the sender, for reading what they left with it.
    pub(crate) fn key_and_secret(&self, to: &OneTimeAddress) -> Option<(OneTimeKey, SharedSecret)> {
        let shared = SharedSecret(point(&to.hint)? * self.view);
        let key = OneTimeKey(shared.number(ADDRESS_LABEL) + self.spend);
        if key.opens(to) {
            Some((key, shared))
        } else {
            None
        }
    }
}

impl OneTimeAddress {
    /// Make a new address that only the owner of `address` will recognise. None if
    /// `address` isn't made of valid points.
    pub fn new(address: &Address) -> Option<Self> {
        Self::with_secret(address).map(|(to, _)| to)
    }

    /// Can this belong to anyone at all? What is in the ledger may be any 64 bytes.
    pub(crate) fn is_valid(&self) -> bool {
        point(&self.key).is_some()
    }

    /// Also return the secret shared with the receiver, for leaving them something to read.
    pub(crate) fn with_secret(address: &Address) -> Option<(Self, SharedSecret)> {
        // Using the same secret twice would give the same address and link the two payments.
        let secret = Blinding::random().0;
        let shared = SharedSecret(point(&address.view)? * secret);
        let offset = RISTRETTO_BASEPOINT_POINT * shared.number(ADDRESS_LABEL);
        let to = OneTimeAddress {
            key: (offset + point(&address.spend)?).compress().to_bytes(),
            hint: public(&secret),
        };
        Some((to, shared))
    }

    /// Check that the owner of this address signed `message`.
    pub fn verify(&self, message: &[u8], sig: &OneTimeSignature) -> bool {
        let response: Option<Scalar> = Scalar::from_canonical_bytes(sig.response).into();
        match (response, point(&self.key)) {
            (Some(response), Some(key)) => {
                let challenge = challenge(&self.key, &sig.nonce_point, message);
                let expected = RISTRETTO_BASEPOINT_POINT * response - key * challenge;
                expected.compress().to_bytes() == sig.nonce_point
            }
            _ => false,
        }
    }
}

impl OneTimeKey {
    pub fn opens(&self, to: &OneTimeAddress) -> bool {
        public(&self.0) == to.key
    }

    /// The address without its hint, which is only there for the receiver to find it.
    pub(crate) fn address(&self) -> OneTimeAddress {
        OneTimeAddress {
            key: public(&self.0),
            hint: [0; 32],
        }
    }

    pub fn sign(&self, message: &[u8]) -> OneTimeSignature {
        // A nonce used twice would give the key away, so always draw a new one.
        let nonce = Blinding::random().0;
        let nonce_point = public(&nonce);
        let response = nonce + challenge(&public(&self.0), &nonce_point, message) * self.0;
        OneTimeSignature {
            nonce_point,
            response: response.to_bytes(),
        }
    }
}

fn public(secret: &Scalar) -> [u8; 32] {
    (RISTRETTO_BASEPOINT_POINT * secret).compress().to_bytes()
}

/// A secret number from other secrets. Each use has its own label. The parts have to have a fixed
/// length, since nothing shows where one ends.
fn number(label: &[u8], parts: &[&[u8]]) -> Scalar {
    let mut hasher = Sha512::default();
    hasher.input(label);
    parts.iter().for_each(|part| hasher.input(part));
    let mut bytes = [0u8; 64];
    bytes.copy_from_slice(&hasher.result());
    Scalar::from_bytes_mod_order_wide(&bytes)
}

pub(crate) fn point(bytes: &[u8; 32]) -> Option<RistrettoPoint> {
    CompressedRistretto(*bytes).decompress()
}

impl SharedSecret {
    /// Hash the secret with a label. Each use has its own label, so that knowing one
    /// result says nothing about the others.
    pub(crate) fn bytes(&self, label: &[u8]) -> [u8; 64] {
        let mut hasher = Sha512::default();
        hasher.input(label);
        hasher.input(self.0.compress().as_bytes());
        let mut bytes = [0u8; 64];
        bytes.copy_from_slice(&hasher.result());
        bytes
    }

    pub(crate) fn number(&self, label: &[u8]) -> Scalar {
        Scalar::from_bytes_mod_order_wide(&self.bytes(label))
    }
}

/// Hash the key along with the message, so a signature can't be reused for another address.
fn challenge(key: &[u8; 32], nonce_point: &[u8; 32], message: &[u8]) -> Scalar {
    let mut hasher = Sha512::default();
    hasher.input(b"loomi one-time signature");
    hasher.input(key);
    hasher.input(nonce_point);
    hasher.input(message);
    let mut bytes = [0u8; 64];
    bytes.copy_from_slice(&hasher.result());
    Scalar::from_bytes_mod_order_wide(&bytes)
}
