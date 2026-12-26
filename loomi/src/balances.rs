//! The `balances` crate keeps what everyone has, next to the tree that stands for it in a vote.
//!
//! A turn changes a few accounts, and there can be very many that it doesn't touch. So this
//! remembers whose balance changed, and only brings those up to date in the tree. Balances can be
//! read like any other map, but only `give` and `take` change them, so none can be forgotten.

use balance_tree::BalanceTree;
use program::Value;
use signature::PublicKey;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;

pub struct Balances {
    amounts: HashMap<PublicKey, i64>,
    /// Who has another amount than `tree` says.
    changed: HashSet<PublicKey>,
    tree: BalanceTree,
}

impl Default for Balances {
    fn default() -> Self {
        let amounts = HashMap::new();
        Balances { tree: BalanceTree::new(&amounts), amounts, changed: HashSet::new() }
    }
}

impl Deref for Balances {
    type Target = HashMap<PublicKey, i64>;

    fn deref(&self) -> &Self::Target {
        &self.amounts
    }
}

impl Balances {
    pub fn give(&mut self, owner: PublicKey, tokens: i64) {
        *self.amounts.entry(owner).or_insert(0) += tokens;
        self.changed.insert(owner);
    }

    /// The caller has to know that there is enough. Nothing happens to someone who isn't here.
    pub fn take(&mut self, owner: PublicKey, tokens: i64) {
        if let Some(amount) = self.amounts.get_mut(&owner) {
            *amount -= tokens;
            self.changed.insert(owner);
        }
    }

    /// The tree of all balances as they are now.
    pub fn tree(&mut self) -> BalanceTree {
        for owner in self.changed.drain() {
            self.tree.set(owner, Value::Number(self.amounts[&owner]));
        }
        self.tree.clone()
    }
}
