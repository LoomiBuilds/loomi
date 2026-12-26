//! The `proof` crate shows someone without a copy of the ledger that the network wrote something
//! down. It is a receipt for the event, and the votes for the history that the receipt is from.
//! A `Statement` shows in the same way what somebody has.
//!
//! Whoever checks it only has to know the machines and their stakes, so it doesn't matter who
//! hands it over. This is the idea of a light client, which Bitcoin's paper calls simplified
//! payment verification. There the work in the blocks takes the place of the votes.
//!
//! Honest machines only vote for a history that their accountant accepts. So if more than two
//! thirds did, the payment was also possible, and not just written down. What stays true of any
//! vote here: a voter may still switch once its wait is over. The more turns have followed, the
//! longer those waits are, and a proof doesn't say how many did.

use agreement::{agreed, SignedVote};
use balance_tree::Account;
use receipt::{Receipt, Step};
use signature::PublicKey;
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Proof {
    pub receipt: Receipt,
    pub votes: Vec<SignedVote>,
}

impl Proof {
    /// The history that enough of the stake voted for, if the event is in it. None if this
    /// proves nothing. Look at `receipt.event` too, to see that it is about the right one.
    pub fn verify(&self, stakes: &HashMap<PublicKey, i64>) -> Option<&SignedVote> {
        let decision = agreed(&self.votes, stakes)?;
        if self.receipt.verify(&decision.root?) {
            Some(decision)
        } else {
            None
        }
    }
}
