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

/// One account, or a fork with something on both sides. It never changes once it is there.
enum Node {
    Leaf(Account, OnceLock<Hash>),
    Fork {
        /// The keys below this are the same up to this bit, and here they aren't.
        bit: usize,
        /// The lowest key below this.
        first: PublicKey,
        sides: [Arc<Node>; 2],
        hash: OnceLock<Hash>,
    },
}

/// The first bit in which two keys differ. None if they are the same.
fn first_difference(one: &PublicKey, other: &PublicKey) -> Option<usize> {
    let byte = one.iter().zip(other.iter()).position(|(a, b)| a != b)?;
    Some(byte * 8 + (one[byte] ^ other[byte]).leading_zeros() as usize)
}

/// The side of a fork that a key is on.
fn side(key: &PublicKey, bit: usize) -> usize {
    (key[bit / 8] >> (7 - bit % 8) & 1) as usize
}

impl Node {
    fn leaf(account: Account) -> Arc<Node> {
        Arc::new(Node::Leaf(account, OnceLock::new()))
    }

    fn fork(bit: usize, sides: [Arc<Node>; 2]) -> Arc<Node> {
        let (first, hash) = (*sides[0].first(), OnceLock::new());
        Arc::new(Node::Fork { bit, first, sides, hash })
    }

    /// For accounts in the order of their keys. There has to be at least one.
    fn build(accounts: &[Account]) -> Arc<Node> {
        let (first, last) = (&accounts[0], &accounts[accounts.len() - 1]);
        match first_difference(&first.owner, &last.owner) {
            None => Node::leaf(first.clone()),
            Some(bit) => {
                let lefts = accounts.iter().take_while(|account| side(&account.owner, bit) == 0);
                let (left, right) = accounts.split_at(lefts.count());
                Node::fork(bit, [Node::build(left), Node::build(right)])
            }
        }
    }

    fn first(&self) -> &PublicKey {
        match *self {
            Node::Leaf(ref account, _) => &account.owner,
            Node::Fork { ref first, .. } => first,
        }
    }

    fn last(&self) -> &Account {
        match *self {
            Node::Leaf(ref account, _) => account,
            Node::Fork { ref sides, .. } => sides[1].last(),
        }
    }

    /// Everybody in here, in order. It stops when there are more than `most`.
    fn collect(&self, accounts: &mut Vec<Account>, most: usize) {
        match *self {
            _ if accounts.len() > most => {}
            Node::Leaf(ref account, _) => accounts.push(account.clone()),
            Node::Fork { ref sides, .. } => sides.iter().for_each(|side| side.collect(accounts, most)),
        }
    }

    /// Worked out when somebody asks for it, and only once. So many accounts can change before
    /// anything above them is hashed.
    fn hash(&self) -> Hash {
        match *self {
            Node::Leaf(ref account, ref hash) => *hash.get_or_init(|| account.leaf()),
            Node::Fork { ref sides, ref hash, .. } => {
                *hash.get_or_init(|| pair(&sides[0].hash(), &sides[1].hash()))
            }
        }
    }

    /// The last account that comes before `key`, or that has this key itself if `or_at` is true.
    fn before(&self, key: &PublicKey, or_at: bool) -> Option<&Account> {
        match *self {
            Node::Leaf(ref account, _) => {
                let is_before = account.owner.as_slice() < key.as_slice();
                Some(account).filter(|_| is_before || (or_at && account.owner == *key))
            }
            Node::Fork { bit, ref first, ref sides, .. } => match first_difference(first, key) {
                // The key is on one side of everything in here.
                Some(other) if other < bit => Some(self.last()).filter(|_| side(key, other) == 1),
                _ if side(key, bit) == 0 => sides[0].before(key, or_at),
                _ => sides[1].before(key, or_at).or_else(|| Some(sides[0].last())),
            },
        }
    }

    /// The same tree with this account in it, in the place of any other with that key.
    fn with(self: &Arc<Self>, account: Account) -> Arc<Node> {
        let key = account.owner;
        let difference = first_difference(self.first(), &key);
        match (&**self, difference) {
            (Node::Fork { bit, sides, .. }, other) if other.map_or(true, |other| other >= *bit) => {
                let mut sides = sides.clone();
                let side = side(&key, *bit);
                sides[side] = sides[side].with(account);
                Node::fork(*bit, sides)
            }
            (_, None) => Node::leaf(account),
            (_, Some(bit)) => {
                let new = Node::leaf(account);
                let sides = if side(&key, bit) == 0 {
                    [new, self.clone()]
                } else {
                    [self.clone(), new]
                };
                Node::fork(bit, sides)
            }
        }
    }

    /// The same tree without this key, which has to be in it. None if nothing is left.
    fn without(&self, key: &PublicKey) -> Option<Arc<Node>> {
        match *self {
            Node::Leaf(..) => None,
            Node::Fork { bit, ref sides, .. } => {
                let mut sides = sides.clone();
                let side = side(key, bit);
                match sides[side].without(key) {
                    Some(rest) => {
                        sides[side] = rest;
                        Some(Node::fork(bit, sides))
                    }
                    None => Some(sides[1 - side].clone()),
                }
            }
        }
    }
}

fn account(owner: PublicKey, value: Value, next: Option<PublicKey>) -> Account {
    let (tokens, person, coin) = match value {
        Value::Number(tokens) => (tokens, None, None),
        Value::Person(person) => (0, Some(person), None),
        Value::Coin(coin) => (0, None, Some(coin)),
    };
    Account { owner, tokens, person, coin, next }
}

/// Some accounts that are next to each other in the tree, and the way from there to the root.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Group {
    pub accounts: Vec<Account>,
    pub path: Vec<Step>,
}

impl Group {
    /// The root of the tree that has all of these at the end of `path`. None if there is nobody in here.
    pub fn root(&self) -> Option<Hash> {
        Some(self.accounts.first()).map(|first| first.map(|_| top(Node::build(&self.accounts).hash(), &self.path)))?
    }
}

/// All accounts at one point in the history. A copy stays as it is when this one changes.
#[derive(Clone)]
pub struct BalanceTree(Arc<Node>);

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
        let accounts = owners.iter().zip(nexts).map(|(&(owner, value), next)| {
            account(owner, value, next)
        });
        BalanceTree(Node::build(&accounts.collect::<Vec<_>>()))
    }

    /// Change what one account has. This leads to the same tree as making a new one with the
    /// new value in it.
    pub fn set(&mut self, owner: PublicKey, value: Value) {
        let old = self.at_or_before(&owner).clone();
        let is_here = old.owner == owner;
        if value != Value::Number(0) || owner == PublicKey::default() {
            self.0 = self.0.with(account(owner, value, old.next));
            if !is_here {
                self.0 = self.0.with(Account { next: Some(owner), ..old });
            }
        } else if is_here {
            // Nobody may name an account that is gone.
            let before = self.0.before(&owner, false).expect("the lowest key stays").clone();
            let rest = self.0.without(&owner).expect("the lowest key stays");
            self.0 = rest.with(Account { next: old.next, ..before });
        }
    }

    fn at_or_before(&self, owner: &PublicKey) -> &Account {
        self.0.before(owner, true).expect("nobody comes before the lowest key")
    }

    pub fn root(&self) -> Hash {
        self.0.hash()
    }

    /// The account that shows what someone has, and the way from there to the root.
    pub fn prove(&self, owner: &PublicKey) -> (Account, Vec<Step>) {
        let account = self.at_or_before(owner);
        let (mut node, mut path) = (&self.0, vec![]);
        while let Node::Fork { bit, ref sides, .. } = **node {
            let side = side(&account.owner, bit);
            let other = sides[1 - side].hash();
            path.push(if side == 0 { Step::Right(other) } else { Step::Left(other) });
            node = &sides[side];
        }
        path.reverse();
        (account.clone(), path)
    }

    /// Everybody whose key starts with these digits, each of them half a byte, and the one before them. So whoever
    /// asks can look for one of them without saying which, also if that one has nothing. None if there are more than
    /// `most`.
    ///
    /// Zcash's light wallets once asked for their transactions by a prefix like this too, as far as I know. How well it
    /// hides somebody depends on how many others there are.
    pub fn groups(&self, digits: &[u8], most: usize) -> Option<Vec<Group>> {
        let mut low = [0; 32];
        for (i, digit) in digits.iter().take(64).enumerate() {
            low[i / 2] |= (digit & 15) << (4 - 4 * (i % 2));
        }
        let (low, bits) = (PublicKey::clone_from_slice(&low), 4 * digits.len());
        let (mut node, mut path) = (&self.0, vec![]);
        while let Node::Fork { bit, ref sides, .. } = **node {
            if bit >= bits {
                break;
            }
            let side = side(&low, bit);
            let other = sides[1 - side].hash();
            path.push(if side == 0 { Step::Right(other) } else { Step::Left(other) });
            node = &sides[side];
        }
        path.reverse();
        let mut groups = vec![];
        // They all start like the first one, and that may be in another way.
        if first_difference(node.first(), &low).map_or(true, |bit| bit >= bits) {
            let mut accounts = vec![];
            node.collect(&mut accounts, most);
            if accounts.len() > most {
                return None;
            }
            groups.push(Group { accounts, path });
        }
        let (before, path) = self.prove(&low);
        if groups.first().map_or(true, |group| group.accounts[0] != before) {
            groups.insert(0, Group { accounts: vec![before], path });
        }
        Some(groups)
    }
}
