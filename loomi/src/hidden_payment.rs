//! The `hidden_payment` crate provides a payment that anyone can check without seeing its amounts.
//!
//! It uses up some hidden coins and creates new ones, the way Confidential Transactions
//! (Greg Maxwell, 2015) and Mimblewimble do. The balance proof shows that nothing was made up,
//! and a range proof on every new coin shows that none of them is below zero.
//!
//! This only checks the payment itself. Whether the coins it uses exist and are unspent
//! is for the `coin_record` crate to check.

use balance_proof::BalanceProof;
use commitment::{Blinding, Commitment};
use curve25519_dalek::scalar::Scalar;
use hidden_deposit::in_public;
use one_time_address::OneTimeKey;
use range_proof::RangeProof;
use rayon::prelude::*;
use std::collections::HashSet;

/// What the owner of a hidden coin knows about it. Like Blinding, it can't be printed
/// or put in the ledger by accident.
#[derive(Clone)]
pub struct Coin {
    pub tokens: u64,
    pub blinding: Blinding,
    /// The key for the coin's one-time address. Only the receiver has it, so it is None in
    /// the sender's copy, and in a coin that was made without an address.
    pub(crate) key: Option<OneTimeKey>,
}

impl Coin {
    /// Return a coin with a new secret and no address.
    pub fn new(tokens: u64) -> Self {
        Coin {
            tokens,
            blinding: Blinding::random(),
            key: None,
        }
    }

    /// Return the part of the coin that everyone may see.
    pub fn commitment(&self) -> Commitment {
        Commitment::new(self.tokens, &self.blinding)
    }
}

/// A new coin as everyone else sees it.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct HiddenOutput {
    pub amount: Commitment,
    pub range: RangeProof,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct HiddenPayment {
    pub inputs: Vec<Commitment>,
    pub outputs: Vec<HiddenOutput>,
    pub balance: BalanceProof,
}

impl HiddenPayment {
    /// Use up the coins in `spent` to make the ones in `created`. None if the two sides
    /// don't add up to the same amount, or if a coin is spent twice.
    pub fn new(spent: &[Coin], created: &[Coin], message: &[u8]) -> Option<Self> {
        Self::new_with_public(spent, created, 0, message)
    }

    /// The same, but `public` of it comes out as an amount that everyone sees. It isn't written
    /// down in here, so `message` has to say what it is and who gets it.
    pub(crate) fn new_with_public(
        spent: &[Coin],
        created: &[Coin],
        public: u64,
        message: &[u8],
    ) -> Option<Self> {
        let inputs: Vec<_> = spent.iter().map(Coin::commitment).collect();
        if total(spent) != total(created) + u128::from(public) || !all_different(&inputs) {
            return None;
        }
        let amounts: Vec<_> = created.iter().map(Coin::commitment).collect();
        let secret = blinding_sum(spent).minus(&blinding_sum(created));
        let balance = BalanceProof::new(&inputs, &and_public(&amounts, public), &secret, message);
        let outputs = created
            .par_iter()
            .zip(amounts)
            .map(|(coin, amount)| HiddenOutput {
                amount,
                range: RangeProof::new(coin.tokens, &coin.blinding),
            })
            .collect();
        Some(HiddenPayment {
            inputs,
            outputs,
            balance,
        })
    }

    /// Check everything that can be checked without the ledger. The range proofs are
    /// the slow part, so they come last.
    pub fn verify(&self, message: &[u8]) -> bool {
        self.verify_with_public(0, message)
    }

    /// Check a payment from `new_with_public`.
    pub(crate) fn verify_with_public(&self, public: u64, message: &[u8]) -> bool {
        self.verify_rest(public, message)
            && self.outputs
                .par_iter()
                .all(|output| output.range.verify(&output.amount))
    }

    /// Check everything but the range proofs. `RangeProof::verify_all` can do those for many
    /// payments at once.
    pub(crate) fn verify_rest(&self, public: u64, message: &[u8]) -> bool {
        let amounts: Vec<_> = self.outputs.iter().map(|output| output.amount).collect();
        all_different(&self.inputs)
            && self.balance.verify(&self.inputs, &and_public(&amounts, public), message)
    }

    /// Each range proof, and the hidden amount it is about.
    pub(crate) fn ranges<'a>(&'a self) -> impl Iterator<Item = (&'a RangeProof, &'a Commitment)> {
        self.outputs.iter().map(|output| (&output.range, &output.amount))
    }
}

/// Everything that comes out: the hidden amounts, and the public one if there is one.
fn and_public(amounts: &[Commitment], public: u64) -> Vec<Commitment> {
    let public = if public == 0 { None } else { Some(in_public(public)) };
    amounts.iter().cloned().chain(public).collect()
}

/// The same coin listed twice would count double, and the proofs wouldn't notice.
pub(crate) fn all_different(coins: &[Commitment]) -> bool {
    let mut seen = HashSet::new();
    coins.iter().all(|coin| seen.insert(coin.0))
}

/// Add up in u128, where a list of u64 amounts can't overflow.
fn total(coins: &[Coin]) -> u128 {
    coins.iter().map(|coin| u128::from(coin.tokens)).sum()
}

fn blinding_sum(coins: &[Coin]) -> Blinding {
    coins
        .iter()
        .fold(Blinding(Scalar::ZERO), |sum, coin| sum.plus(&coin.blinding))
}
