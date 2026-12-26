//! The `user_coin` crate lets anyone make a coin of their own and send it with an ordinary
//! `Transaction`. Whoever makes a coin gets all of it, and no more can be made later.
//!
//! The idea is from Solana's token program: one shared set of rules for every coin, so making
//! a new one takes a transaction and no new code. There, each coin has an account of its own.
//! Here a coin is named by the signature of the transaction that made it, which is
//! already in the ledger and which the accountant never accepts twice.

use signature::{PublicKey, Signature};
use std::collections::HashMap;

/// The signature of the transaction that made the coin.
pub type CoinId = Signature;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum CoinAction {
    /// Make a new coin. All of it goes to whoever signs.
    Create { supply: u64 },
    /// Move some of a coin from whoever signs to `to`.
    Send {
        coin: CoinId,
        amount: u64,
        to: PublicKey,
    },
    /// Set some of a coin aside for whoever pays `price` in ordinary tokens. The signature of
    /// this transaction becomes the offer's name.
    Offer {
        coin: CoinId,
        amount: u64,
        price: i64,
    },
    /// Take an offer. The transaction's `tokens` have to be exactly its price.
    Buy { offer: Signature },
    /// Take back an offer of your own that nobody bought.
    Withdraw { offer: Signature },
}

impl CoinAction {
    /// Check what can be checked without knowing who has what.
    pub fn verify(&self) -> bool {
        match *self {
            CoinAction::Create { supply } => supply > 0,
            CoinAction::Send { amount, .. } => amount > 0,
            CoinAction::Offer { amount, price, .. } => amount > 0 && price > 0,
            CoinAction::Buy { .. } | CoinAction::Withdraw { .. } => true,
        }
    }
}

/// Coins that are set aside until someone pays the price.
struct Offer {
    seller: PublicKey,
    coin: CoinId,
    amount: u64,
    price: i64,
}

/// Who has how much of each coin that people made, and what is for sale.
///
/// Trading in one step, so that nobody has to go first, is called an atomic swap. Exchanges
/// that run on Solana, such as Serum, match offers the same way in spirit, with far more to
/// them. Here a buyer picks one offer and takes all of it.
#[derive(Default)]
pub struct CoinBook {
    balances: HashMap<(CoinId, PublicKey), u64>,
    offers: HashMap<Signature, Offer>,
}

impl CoinBook {
    pub fn balance(&self, coin: &CoinId, owner: &PublicKey) -> u64 {
        self.balances.get(&(*coin, *owner)).cloned().unwrap_or(0)
    }

    /// Carry out an action signed by `from` in a transaction with the signature `sig`.
    /// The caller checks that signature, and that it hasn't been used before.
    /// Returns false, and changes nothing, if `from` doesn't have enough.
    /// Buying and withdrawing aren't done here. See `close_offer`.
    pub fn apply(&mut self, from: &PublicKey, sig: &Signature, action: &CoinAction) -> bool {
        match *action {
            CoinAction::Create { supply } => {
                self.balances.insert((*sig, *from), supply);
            }
            CoinAction::Send { coin, amount, to } => {
                let left = match self.balance(&coin, from).checked_sub(amount) {
                    Some(left) => left,
                    None => return false,
                };
                self.balances.insert((coin, *from), left);
                // This can't overflow. All the balances of a coin add up to its supply.
                *self.balances.entry((coin, to)).or_insert(0) += amount;
            }
        }
        true
    }
}
