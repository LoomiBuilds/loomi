//! The `hidden_withdrawal` crate turns hidden coins back into public money.
//!
//! The amount has to be public again, since it is added to a balance that everyone can see. What
//! was in the coins, and what is left as change, stays hidden. Zcash calls this unshielding.
//!
//! It is a hidden payment where one of the amounts coming out is known. That amount is written
//! as a commitment that hides nothing, as in a `HiddenDeposit`, and then the usual proof shows
//! that both sides are the same.
//!
//! An amount that goes in and comes out again gives away a lot. If someone hides 137 and a
//! little later 137 comes out, it isn't hard to guess who that was.

use addressed_payment::AddressedPayment;
use bincode::serialize;
use hash::Hash;
use hidden_payment::Coin;
use one_time_address::Address;
use signature::PublicKey;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct HiddenWithdrawal {
    /// Uses up the old coins and makes one for the change. `tokens` is missing from it.
    pub payment: AddressedPayment,
    pub to: PublicKey,
    pub tokens: u64,
    pub last_id: Hash,
}

impl HiddenWithdrawal {
    /// Give `tokens` out of the coins in `spent` to `to` in public, and send the rest to the
    /// hidden address `change`. None if there isn't enough, or nothing is asked for.
    pub fn new(
        spent: &[Coin],
        change: &Address,
        to: PublicKey,
        tokens: u64,
        last_id: Hash,
    ) -> Option<Self> {
        let sum = spent.iter().try_fold(0u64, |sum, coin| sum.checked_add(coin.tokens))?;
        let left = sum.checked_sub(tokens)?;
        if tokens == 0 {
            return None;
        }
        let message = message(&to, tokens, &last_id);
        let payment =
            AddressedPayment::new_with_public(spent, &[(*change, left)], tokens, &message)?;
        Some(HiddenWithdrawal {
            payment,
            to,
            tokens,
            last_id,
        })
    }

    /// Check everything that can be checked without the ledger.
    pub fn verify(&self) -> bool {
        self.tokens > 0 && self.payment.verify_with_public(self.tokens, &self.message())
    }

    /// See `HiddenPayment::verify_rest`.
    pub(crate) fn verify_rest(&self) -> bool {
        self.tokens > 0 && self.payment.verify_rest(self.tokens, &self.message())
    }

    /// What the proof and the signatures are made for. Nobody can send the money to someone
    /// else, or use a part of this as an ordinary hidden payment.
    pub(crate) fn message(&self) -> Vec<u8> {
        message(&self.to, self.tokens, &self.last_id)
    }
}

fn message(to: &PublicKey, tokens: u64, last_id: &Hash) -> Vec<u8> {
    serialize(&("loomi hidden withdrawal", to, tokens, last_id)).unwrap()
}
