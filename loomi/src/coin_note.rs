//! The `coin_note` crate lets a sender tell the receiver what is inside a hidden coin.
//!
//! To use a coin, its owner has to know the amount and the blinding. Monero has the sender
//! and the receiver work these out from the secret they already share through the one-time
//! address, and this does the same. The blinding is a hash of that secret, so it is never
//! sent. The amount is sent, mixed (XOR) with another hash of it.
//!
//! The sender knows the blinding as well, but not the key for the one-time address. Spending
//! the coin takes both. The `addressed_payment` crate sends the notes along with a payment.

use commitment::{Blinding, Commitment};
use hidden_payment::Coin;
use one_time_address::{Address, OneTimeAddress, OneTimeKey, ReceiverKeys, SharedSecret};

/// What everyone sees next to a coin. Only its receiver can read the amount.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct CoinNote {
    pub to: OneTimeAddress,
    masked_tokens: u64,
}

impl CoinNote {
    /// Make a coin for the owner of `address`, and the note that lets them read it.
    /// None if `address` isn't made of valid points.
    pub fn new(address: &Address, tokens: u64) -> Option<(Coin, Self)> {
        let (to, shared) = OneTimeAddress::with_secret(address)?;
        let coin = Coin {
            tokens,
            blinding: blinding(&shared),
            key: None,
        };
        let note = CoinNote {
            to,
            masked_tokens: tokens ^ mask(&shared),
        };
        Some((coin, note))
    }

    /// Return the coin and the key for its address. None if the note is for someone else,
    /// or if the sender wrote down something other than what is in `commitment`.
    pub fn open(&self, keys: &ReceiverKeys, commitment: &Commitment) -> Option<(Coin, OneTimeKey)> {
        let (key, shared) = keys.key_and_secret(&self.to)?;
        let coin = Coin {
            tokens: self.masked_tokens ^ mask(&shared),
            blinding: blinding(&shared),
            key: Some(key.clone()),
        };
        if commitment.opens_to(coin.tokens, &coin.blinding) {
            Some((coin, key))
        } else {
            None
        }
    }
}

fn blinding(shared: &SharedSecret) -> Blinding {
    Blinding(shared.number(b"loomi coin blinding"))
}

/// The number that hides the amount. Every note has a new secret, so it is used only once.
fn mask(shared: &SharedSecret) -> u64 {
    shared.bytes(b"loomi coin amount")[..8]
        .iter()
        .fold(0, |mask, byte| mask << 8 | u64::from(*byte))
}
