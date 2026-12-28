//! The `proof` crate shows someone without a copy of the ledger that the network wrote something
//! down. It is a receipt for the event, and the votes for the history that the receipt is from.
//! A `Statement` shows in the same way what somebody has.
//!
//! Whoever checks it only has to know the machines and their stakes, so it doesn't matter who
//! hands it over. This is the idea of a light client, which Bitcoin's paper calls simplified
//! payment verification. There the work in the blocks takes the place of the votes.
//!
//! Honest machines only vote for a history that their accountant accepts. So if more than two
//! thirds did, the payment was also possible, and not just written down. And only pledges count
//! here, which come after the votes and can't be taken back, see `agreement`. With votes alone,
//! somebody could be shown a payment that is undone a moment later.

use agreement::{certain, SignedVote};
use balance_tree::{Account, BalanceTree};
use hash::Hash;
use holding::Holding;
use program::Value;
use receipt::{Receipt, Step};
use signature::PublicKey;
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Proof {
    pub receipt: Receipt,
    pub votes: Vec<SignedVote>,
}

impl Proof {
    /// The history that enough of the stake pledged, if the event is in it. None if this
    /// proves nothing. Look at `receipt.event` too, to see that it is about the right one.
    pub fn verify(&self, stakes: &HashMap<PublicKey, i64>) -> Option<&SignedVote> {
        let decision = certain(&self.votes, stakes)?;
        if self.receipt.verify(&decision.root?) {
            Some(decision)
        } else {
            None
        }
    }
}

/// Everything that is needed to show what anybody has at the end of a history that is certain, for somebody who
/// shows it to many, such as a `shelf`.
#[derive(Clone)]
pub struct Sure {
    /// How many turns that history has.
    pub turns: u64,
    /// The pledges for it.
    pub votes: Vec<SignedVote>,
    pub balances: BalanceTree,
    pub holdings: BalanceTree,
}

/// What someone has at the end of a history that enough of the stake voted for. It was true
/// then, and says nothing about what came later. It can also be about a `Holding`.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Statement {
    pub account: Account,
    /// From the account up to the root of the `BalanceTree`.
    pub path: Vec<Step>,
    pub votes: Vec<SignedVote>,
}

impl Statement {
    /// The balance of `owner`, and the vote that says how old it is. None if this doesn't
    /// prove anything about them.
    pub fn verify(
        &self,
        owner: &PublicKey,
        stakes: &HashMap<PublicKey, i64>,
    ) -> Option<(i64, &SignedVote)> {
        self.verify_in(owner, stakes, |vote| vote.balances)
    }

    /// The same for the amount of a `Holding`.
    pub fn verify_holding(
        &self,
        holding: &Holding,
        stakes: &HashMap<PublicKey, i64>,
    ) -> Option<(u64, &SignedVote)> {
        let (amount, decision) = self.verify_in(&holding.key(), stakes, |vote| vote.holdings)?;
        Some((amount as u64, decision))
    }

    /// The same for something that can also be a person, such as what a program remembers.
    pub fn verify_value(
        &self,
        holding: &Holding,
        stakes: &HashMap<PublicKey, i64>,
    ) -> Option<(Value, &SignedVote)> {
        let value = self.account.value_of(&holding.key())?;
        Some((value, self.verify_root(stakes, |vote| vote.holdings)?))
    }

    /// Did the votes really decide on this, whatever it is about? An honest machine never sends
    /// one where they didn't, even if it is behind or answers something else.
    pub fn is_sound(&self, stakes: &HashMap<PublicKey, i64>) -> bool {
        let root = Some(self.account.root(&self.path));
        certain(&self.votes, stakes)
            .map_or(false, |vote| root == vote.balances || root == vote.holdings)
    }

    /// Look in the tree with the root that `root_of` takes from the vote.
    fn verify_in<F>(
        &self,
        key: &PublicKey,
        stakes: &HashMap<PublicKey, i64>,
        root_of: F,
    ) -> Option<(i64, &SignedVote)>
    where
        F: Fn(&SignedVote) -> Option<Hash>,
    {
        let tokens = self.account.balance_of(key)?;
        Some((tokens, self.verify_root(stakes, root_of)?))
    }

    /// The vote that decided on this, if the account is in the tree with that root.
    fn verify_root<F>(&self, stakes: &HashMap<PublicKey, i64>, root_of: F) -> Option<&SignedVote>
    where
        F: Fn(&SignedVote) -> Option<Hash>,
    {
        let decision = certain(&self.votes, stakes)?;
        if self.account.root(&self.path) == root_of(decision)? {
            Some(decision)
        } else {
            None
        }
    }
}
