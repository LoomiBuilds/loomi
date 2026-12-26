//! The `balance_tree` crate puts all balances under one hash, so that a vote can cover them.
//! Then one machine can show what somebody has, and nobody has to believe it.
//!
//! The path from an account to the root is checked in the same way as in `receipt`. Each account
//! also names the next one. So the one before a gap shows that there is nobody in
//! the gap, and "this person has nothing" can be proven too. The names for that are a sorted
//! or indexed Merkle tree. DNSSEC shows in the same way that a name doesn't exist.
//!
//! The tree forks where keys differ: at the first bit that isn't the same for all of them, zero
//! goes left and one goes right. So its shape only depends on who is in it, and not on the order
//! they came in. A change makes new forks from that account up to the root, about ten for a
//! thousand accounts, and everything else is shared with the tree before it. That is also why a
//! copy costs next to nothing. This is a crit-bit or Patricia tree, and Ethereum keeps its
//! accounts in one of that family.
//!
//! In Solana a vote covers a hash of the accounts too, as far as I know. How it gets that hash
//! is different. People's own coins and what programs hold are in a second one. See `holding`.

use bincode::serialize;
use hash::{hash, Hash};
use program::Value;
use receipt::{pair, top, Step};
use signature::PublicKey;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use user_coin::CoinId;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Account {
    pub owner: PublicKey,
    pub tokens: i64,
    /// Who is here, if it isn't about an amount. Only what a program remembers can be a person.
    pub person: Option<PublicKey>,
    /// Which coin is here. That is only for what a program remembers too.
    pub coin: Option<CoinId>,
    /// The next owner in order. None for the last one.
    pub next: Option<PublicKey>,
}

impl Account {
    /// What this says about someone: the balance if it is theirs, and nothing at all if they
    /// would be between this one and the next. None if it doesn't say anything about them.
    pub fn balance_of(&self, owner: &PublicKey) -> Option<i64> {
        match self.value_of(owner)? {
            Value::Number(tokens) => Some(tokens),
            _ => None,
        }
    }

    /// The same for something that can also be a person.
    pub fn value_of(&self, owner: &PublicKey) -> Option<Value> {
        if self.owner == *owner {
            let person = self.person.map(Value::Person);
            let other = person.or_else(|| self.coin.map(Value::Coin));
            return Some(other.unwrap_or(Value::Number(self.tokens)));
        }
        let is_before = self.next.map_or(true, |next| owner.as_slice() < next.as_slice());
        if self.owner.as_slice() < owner.as_slice() && is_before {
            Some(Value::Number(0))
        } else {
            None
        }
    }

    /// The root of the tree that has this account at the end of `path`.
    pub fn root(&self, path: &[Step]) -> Hash {
        top(self.leaf(), path)
    }

    /// Events start with 0 and pairs with 1. See `receipt`.
    fn leaf(&self) -> Hash {
        let mut data = vec![2];
        data.extend(serialize(self).unwrap());
        hash(&data)
    }
}

/// All accounts at one point in the history.
pub struct BalanceTree {
    accounts: Vec<Account>,
    root: Hash,
}

impl BalanceTree {
    pub fn new(balances: &HashMap<PublicKey, i64>) -> Self {
        Self::with_values(balances.iter().map(|(owner, tokens)| (*owner, Value::Number(*tokens))))
    }

    /// The same for values that can also be people. No key may come twice.
    pub fn with_values<I: Iterator<Item = (PublicKey, Value)>>(values: I) -> Self {
        // An account with nothing in it is left out, so it doesn't matter if it ever existed.
        let mut owners: Vec<_> = values.filter(|&(_, value)| value != Value::Number(0)).collect();
        owners.sort_by(|a, b| a.0.as_slice().cmp(b.0.as_slice()));

        // The gap before the first account needs one in front of it, with the lowest key.
        let lowest = PublicKey::default();
        if owners.first().map(|first| first.0) != Some(lowest) {
            owners.insert(0, (lowest, Value::Number(0)));
        }
        let nexts = owners.iter().skip(1).map(|next| Some(next.0)).chain(Some(None));
        let accounts: Vec<Account> = owners
            .iter()
            .zip(nexts)
            .map(|(&(owner, value), next)| {
                let (tokens, person, coin) = match value {
                    Value::Number(tokens) => (tokens, None, None),
                    Value::Person(person) => (0, Some(person), None),
                    Value::Coin(coin) => (0, None, Some(coin)),
                };
                Account { owner, tokens, person, coin, next }
            })
            .collect();
        let leaves = accounts.iter().map(Account::leaf).collect();
        let (root, _) = climb(leaves, 0).expect("there is always one account");
        BalanceTree { accounts, root }
    }

    pub fn root(&self) -> Hash {
        self.root
    }

    /// The account that shows what someone has, and the way from there to the root.
    pub fn prove(&self, owner: &PublicKey) -> (Account, Vec<Step>) {
        let index = self.accounts
            .iter()
            .rposition(|account| account.owner.as_slice() <= owner.as_slice())
            .expect("nobody comes before the lowest key");
        let leaves = self.accounts.iter().map(Account::leaf).collect();
        let (_, path) = climb(leaves, index).expect("there is always one account");
        (self.accounts[index].clone(), path)
    }
}
