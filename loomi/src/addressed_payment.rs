//! The `addressed_payment` crate provides a hidden payment that tells each receiver which coin is theirs.
//!
//! Every new coin comes with a note that has a one-time address and a masked amount. Monero's
//! transactions and Zcash's shielded notes carry the same kind of thing. A receiver tries
//! their keys on every note, and only the ones meant for them open.
//!
//! The notes are part of the message that the balance proof is made for. If someone changes
//! a note on the way, the proof no longer fits.
//!
//! The ledger holds the notes along with the payment, so a receiver needs nothing but the
//! ledger and their own keys to find their coins.
//!
//! A coin that came with a note is spent with a signature from its one-time address, over
//! the whole payment. In Bitcoin and in Monero a signature covers the new coins too, so
//! nobody can send the money somewhere else. `verify` can't check the signatures, because the
//! addresses are in earlier payments. The `coin_record` crate does that.
//!
//! A sender can still write a note that nobody can read, and `verify` won't notice.

use bincode::serialize;
use coin_note::CoinNote;
use hidden_payment::{Coin, HiddenPayment};
use one_time_address::{Address, OneTimeAddress, OneTimeKey, OneTimeSignature, ReceiverKeys};
use ring_signature::RingSignature;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct AddressedPayment {
    pub payment: HiddenPayment,
    /// One for each output, in the same order.
    pub notes: Vec<CoinNote>,
    /// One for each input, in the same order. None for a coin that has no address.
    pub signatures: Vec<Option<OneTimeSignature>>,
    /// The mark that a coin with an address leaves when it is spent, proven with a ring of one.
    /// Without this, the same coin could be spent again in a `RingPayment`.
    pub images: Vec<Option<RingSignature>>,
}

impl AddressedPayment {
    /// Use up the coins in `spent` to pay each address its amount. Change is an output to
    /// the sender's own address. None if the amounts don't add up or an address isn't valid.
    pub fn new(spent: &[Coin], to: &[(Address, u64)], message: &[u8]) -> Option<Self> {
        Self::new_with_public(spent, to, 0, message)
    }

    /// See `HiddenPayment::new_with_public`.
    pub(crate) fn new_with_public(
        spent: &[Coin],
        to: &[(Address, u64)],
        public: u64,
        message: &[u8],
    ) -> Option<Self> {
        let mut created = vec![];
        let mut notes = vec![];
        for &(ref address, tokens) in to {
            let (coin, note) = CoinNote::new(address, tokens)?;
            created.push(coin);
            notes.push(note);
        }
        Self::build(spent, &created, notes, public, message)
    }

    /// Use coins and notes that were made earlier. This doesn't check that they belong together.
    pub fn with_notes(
        spent: &[Coin],
        created: &[Coin],
        notes: Vec<CoinNote>,
        message: &[u8],
    ) -> Option<Self> {
        Self::build(spent, created, notes, 0, message)
    }

    /// The same for `new_with_public`.
    pub(crate) fn build(
        spent: &[Coin],
        created: &[Coin],
        notes: Vec<CoinNote>,
        public: u64,
        message: &[u8],
    ) -> Option<Self> {
        let proof_message = proof_message(&notes, message);
        let payment = HiddenPayment::new_with_public(spent, created, public, &proof_message)?;
        let mut addressed = AddressedPayment {
            payment,
            notes,
            signatures: vec![],
            images: vec![],
        };
        let sign_data = addressed.get_sign_data(message);
        addressed.signatures = spent
            .iter()
            .map(|coin| coin.key.as_ref().map(|key| key.sign(&sign_data)))
            .collect();
        addressed.images = spent
            .iter()
            .map(|coin| {
                let key = coin.key.as_ref()?;
                RingSignature::new(key, &[key.address()], &sign_data)
            })
            .collect();
        Some(addressed)
    }

    /// Check the payment, and that its notes are the ones the sender wrote.
    pub fn verify(&self, message: &[u8]) -> bool {
        self.verify_with_public(0, message)
    }

    pub(crate) fn verify_with_public(&self, public: u64, message: &[u8]) -> bool {
        match self.proof_message(message) {
            Some(proof_message) => self.payment.verify_with_public(public, &proof_message),
            None => false,
        }
    }

    /// See `HiddenPayment::verify_rest`.
    pub(crate) fn verify_rest(&self, public: u64, message: &[u8]) -> bool {
        match self.proof_message(message) {
            Some(proof_message) => self.payment.verify_rest(public, &proof_message),
            None => false,
        }
    }

    /// Return what the owners of the old coins sign: everything but the signatures.
    pub(crate) fn get_sign_data(&self, message: &[u8]) -> Vec<u8> {
        serialize(&("loomi spend", &self.payment, &self.notes, message)).unwrap()
    }

    /// Did the owner of the old coin at this place sign, and leave its mark?
    pub(crate) fn is_signed_by(&self, i: usize, owner: &OneTimeAddress, sign_data: &[u8]) -> bool {
        match (&self.signatures[i], &self.images[i]) {
            (&Some(ref sig), &Some(ref image)) => {
                owner.verify(sign_data, sig) && image.verify(&[*owner], sign_data)
            }
            _ => false,
        }
    }

    /// Return the message that the balance proof has to be made for. None unless there is
    /// one note for each output and one place for a signature for each input.
    pub(crate) fn proof_message(&self, message: &[u8]) -> Option<Vec<u8>> {
        if self.notes.len() != self.payment.outputs.len()
            || self.signatures.len() != self.payment.inputs.len()
            || self.images.len() != self.payment.inputs.len()
        {
            return None;
        }
        Some(proof_message(&self.notes, message))
    }

    /// Return the coins that belong to `keys`, each with the key for its address.
    /// This doesn't check the payment, so call `verify` first.
    pub fn coins_for(&self, keys: &ReceiverKeys) -> Vec<(Coin, OneTimeKey)> {
        self.notes
            .iter()
            .zip(&self.payment.outputs)
            .filter_map(|(note, output)| note.open(keys, &output.amount))
            .collect()
    }
}

/// The label keeps this proof from being read as one for a payment without notes.
fn proof_message(notes: &[CoinNote], message: &[u8]) -> Vec<u8> {
    serialize(&("loomi addressed payment", notes, message)).unwrap()
}
