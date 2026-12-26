//! The `hidden_deposit` crate provides a way to turn public money into a hidden coin.
//!
//! The amount going in is public, because it leaves a public balance. Zcash calls this
//! shielding. What the coin is used for afterwards is where the hiding starts.
//!
//! The sender has to prove that the coin is worth what they paid. The public amount is
//! written as a commitment with a blinding of zero, which anyone can work out, and the
//! usual balance proof shows that it equals the coin.

use balance_proof::BalanceProof;
use bincode::serialize;
use coin_note::CoinNote;
use commitment::{Blinding, Commitment};
use curve25519_dalek::scalar::Scalar;
use hash::Hash;
use hidden_payment::Coin;
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct HiddenDeposit {
    pub from: PublicKey,
    pub tokens: u64,
    pub coin: Commitment,
    /// The coin's one-time address. Without one it can't be in a ring, so the payment that uses
    /// it has to name it.
    pub note: Option<CoinNote>,
    pub proof: BalanceProof,
    pub last_id: Hash,
    pub sig: Signature,
}

impl HiddenDeposit {
    /// Pay for `coin` from the public balance of `from_keypair`.
    pub fn new(from_keypair: &KeyPair, coin: &Coin, last_id: Hash) -> Self {
        Self::with_note(from_keypair, coin, None, last_id)
    }

    /// The same for a coin that was made together with a note. This doesn't check that they
    /// belong together, and if they don't, the coin is lost.
    pub fn with_note(
        from_keypair: &KeyPair,
        coin: &Coin,
        note: Option<CoinNote>,
        last_id: Hash,
    ) -> Self {
        let from = from_keypair.pubkey();
        let commitment = coin.commitment();
        let secret = Blinding(Scalar::ZERO).minus(&coin.blinding);
        let message = proof_message(&from, &last_id);
        let proof = BalanceProof::new(&[in_public(coin.tokens)], &[commitment], &secret, &message);
        let mut deposit = HiddenDeposit {
            from,
            tokens: coin.tokens,
            coin: commitment,
            note,
            proof,
            last_id,
            sig: Signature::default(),
        };
        deposit.sign(from_keypair);
        deposit
    }

    /// The label keeps this signature from being read as one for something else.
    fn get_sign_data(&self) -> Vec<u8> {
        let label = "loomi hidden deposit";
        let coin = (self.tokens, &self.coin, &self.note);
        serialize(&(label, &self.from, coin, &self.proof, &self.last_id)).unwrap()
    }

    pub fn sign(&mut self, keypair: &KeyPair) {
        let sign_data = self.get_sign_data();
        self.sig = Signature::clone_from_slice(keypair.sign(&sign_data).as_ref());
    }

    /// Check the signature and that the coin is worth `tokens`. Whether the sender has
    /// that much is for the accountant to check.
    pub fn verify(&self) -> bool {
        let message = proof_message(&self.from, &self.last_id);
        self.sig.verify(&self.from, &self.get_sign_data())
            && self.proof
                .verify(&[in_public(self.tokens)], &[self.coin], &message)
    }
}

/// A commitment that hides nothing.
pub(crate) fn in_public(tokens: u64) -> Commitment {
    Commitment::new(tokens, &Blinding(Scalar::ZERO))
}

/// The proof names the sender, so nobody else can use a copy of it.
fn proof_message(from: &PublicKey, last_id: &Hash) -> Vec<u8> {
    serialize(&("loomi hidden deposit proof", from, last_id)).unwrap()
}
