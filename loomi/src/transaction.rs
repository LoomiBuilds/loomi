//! The `transaction` crate provides functionality for creating log transactions.

use bincode::serialize;
use chrono::prelude::*;
use coin_look::CoinLook;
use coin_name::CoinName;
use hash::Hash;
use plan::{Condition, Payment, Plan};
use pool::{Order, Side};
use program::{check, Op, SomeCoins, Value};
use program_book::{cut, ProgramAction, ProgramId};
use stake_book::StakeAction;
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};
use user_coin::{CoinAction, CoinId};

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Transaction {
    pub from: PublicKey,
    pub plan: Plan,
    pub tokens: i64,
    pub last_id: Hash,
    pub sig: Signature,
}

impl Transaction {
    pub fn new(from_keypair: &KeyPair, to: PublicKey, tokens: i64, last_id: Hash) -> Self {
        let from = from_keypair.pubkey();
        let plan = Plan::Pay(Payment { tokens, to });
        let mut tr = Transaction {
            from,
            plan,
            tokens,
            last_id,
            sig: Signature::default(),
        };
        tr.sign(from_keypair);
        tr
    }

    pub fn new_on_date(
        from_keypair: &KeyPair,
        to: PublicKey,
        dt: DateTime<Utc>,
        tokens: i64,
        last_id: Hash,
    ) -> Self {
        let from = from_keypair.pubkey();
        let plan = Plan::Race(
            (Condition::Timestamp(dt), Payment { tokens, to }),
            (Condition::Signature(from), Payment { tokens, to: from }),
        );
        let mut tr = Transaction {
            from,
            plan,
            tokens,
            last_id,
            sig: Signature::default(),
        };
        tr.sign(from_keypair);
        tr
    }

    /// Pay for something that hasn't arrived yet. See `Plan::new_purchase`.
    pub fn new_purchase(
        from_keypair: &KeyPair,
        to: PublicKey,
        tokens: i64,
        last_id: Hash,
    ) -> Self {
        let from = from_keypair.pubkey();
        let mut tr = Transaction {
            from,
            plan: Plan::new_purchase(from, tokens, to),
            tokens,
            last_id,
            sig: Signature::default(),
        };
        tr.sign(from_keypair);
        tr
    }

    /// Pay `to` if both `signers` agree by `dt`. See `Plan::new_joint_payment`.
    pub fn new_joint_payment(
        from_keypair: &KeyPair,
        signers: (PublicKey, PublicKey),
        to: PublicKey,
        tokens: i64,
        dt: DateTime<Utc>,
        last_id: Hash,
    ) -> Self {
        let from = from_keypair.pubkey();
        let mut tr = Transaction {
            from,
            plan: Plan::new_joint_payment(signers, dt, from, tokens, to),
            tokens,
            last_id,
            sig: Signature::default(),
        };
        tr.sign(from_keypair);
        tr
    }

    /// Make a coin of your own. The signature of this transaction becomes its name.
    pub fn new_coin(from_keypair: &KeyPair, supply: u64, last_id: Hash) -> Self {
        Self::new_coin_action(from_keypair, CoinAction::Create { supply }, 0, last_id)
    }

    /// The same, with a name for people.
    pub fn new_named_coin(from_keypair: &KeyPair, supply: u64, name: CoinName, last_id: Hash) -> Self {
        Self::new_coin_action(from_keypair, CoinAction::CreateNamed { supply, name }, 0, last_id)
    }

    /// Make a coin that is all in its own market. Nobody has any of it yet, also whoever signs this.
    pub fn new_coin_with_market(from_keypair: &KeyPair, supply: u64, name: CoinName, last_id: Hash) -> Self {
        Self::new_coin_with_look(from_keypair, supply, name, CoinLook::default(), last_id)
    }

    /// The same, and say or show something about it.
    pub fn new_coin_with_look(
        from_keypair: &KeyPair,
        supply: u64,
        name: CoinName,
        look: CoinLook,
        last_id: Hash,
    ) -> Self {
        Self::new_coin_action(from_keypair, CoinAction::CreateWithMarket { supply, name, look }, 0, last_id)
    }

    /// Buy or sell some of a coin at its market. It has to be settled in the turn `last` or before.
    pub fn new_trade(from_keypair: &KeyPair, coin: CoinId, order: Order, last: u64, last_id: Hash) -> Self {
        let Order { side, brings, least } = order;
        let (action, tokens) = match side {
            Side::Buy => (CoinAction::MarketBuy { coin, least, last }, brings as i64),
            Side::Sell => (CoinAction::MarketSell { coin, amount: brings, least, last }, 0),
        };
        Self::new_coin_action(from_keypair, action, tokens, last_id)
    }

    /// Send some of a coin that somebody made.
    pub fn new_coin_payment(
        from_keypair: &KeyPair,
        coin: CoinId,
        to: PublicKey,
        amount: u64,
        last_id: Hash,
    ) -> Self {
        Self::new_coin_action(from_keypair, CoinAction::Send { coin, amount, to }, 0, last_id)
    }

    /// Offer some of a coin for `price`. The signature of this transaction names the offer.
    pub fn new_offer(
        from_keypair: &KeyPair,
        coin: CoinId,
        amount: u64,
        price: i64,
        last_id: Hash,
    ) -> Self {
        let action = CoinAction::Offer {
            coin,
            amount,
            price,
        };
        Self::new_coin_action(from_keypair, action, 0, last_id)
    }

    /// Pay the price of an offer and get its coins, both or neither.
    pub fn new_offer_payment(
        from_keypair: &KeyPair,
        offer: Signature,
        price: i64,
        last_id: Hash,
    ) -> Self {
        Self::new_coin_action(from_keypair, CoinAction::Buy { offer }, price, last_id)
    }

    /// Take back an offer of your own.
    pub fn new_offer_withdrawal(from_keypair: &KeyPair, offer: Signature, last_id: Hash) -> Self {
        Self::new_coin_action(from_keypair, CoinAction::Withdraw { offer }, 0, last_id)
    }

    fn new_coin_action(
        from_keypair: &KeyPair,
        action: CoinAction,
        tokens: i64,
        last_id: Hash,
    ) -> Self {
        let mut tr = Transaction {
            from: from_keypair.pubkey(),
            plan: Plan::Coin(action),
            tokens,
            last_id,
            sig: Signature::default(),
        };
        tr.sign(from_keypair);
        tr
    }

    /// Publish a program. The signature of this transaction becomes its address.
    pub fn new_program(from_keypair: &KeyPair, code: Vec<Op>, last_id: Hash) -> Self {
        Self::new_program_action(from_keypair, ProgramAction::Publish { code }, 0, last_id)
    }

    /// Publish a program that may be too long for one message. The transactions have to be
    /// written down in this order. The signature of the last one becomes its address.
    pub fn new_long_program(from_keypair: &KeyPair, code: &[Op], last_id: Hash) -> Vec<Self> {
        if check(code) {
            return vec![Self::new_program(from_keypair, code.to_vec(), last_id)];
        }
        let parts = cut(code);
        let count = parts.len();
        let mut trs: Vec<Self> = vec![];
        for (i, code) in parts.into_iter().enumerate() {
            let action = match trs.last().map(|tr| tr.sig) {
                Some(after) if i + 1 == count => ProgramAction::Finish { after, code },
                after => ProgramAction::Part { after, code },
            };
            trs.push(Self::new_program_action(from_keypair, action, 0, last_id));
        }
        trs
    }

    /// Run a program that is in the ledger, and give it `tokens`. If it fails, they stay
    /// where they are.
    pub fn new_program_call(
        from_keypair: &KeyPair,
        program: ProgramId,
        tokens: i64,
        input: Vec<Value>,
        last_id: Hash,
    ) -> Self {
        let action = ProgramAction::Call { program, input };
        Self::new_program_action(from_keypair, action, tokens, last_id)
    }

    /// Run a program, and give it some of a coin that people made besides the `tokens`.
    pub fn new_program_call_with_coins(
        from_keypair: &KeyPair,
        program: ProgramId,
        tokens: i64,
        coins: SomeCoins,
        input: Vec<Value>,
        last_id: Hash,
    ) -> Self {
        let action = ProgramAction::CallWithCoins { program, coins, input };
        Self::new_program_action(from_keypair, action, tokens, last_id)
    }

    fn new_program_action(
        from_keypair: &KeyPair,
        action: ProgramAction,
        tokens: i64,
        last_id: Hash,
    ) -> Self {
        let mut tr = Transaction {
            from: from_keypair.pubkey(),
            plan: Plan::Program(action),
            tokens,
            last_id,
            sig: Signature::default(),
        };
        tr.sign(from_keypair);
        tr
    }

    /// Put up some money for the machine with this key. See `stake_book`.
    pub fn new_stake(from_keypair: &KeyPair, tokens: i64, last_id: Hash) -> Self {
        Self::new_stake_action(from_keypair, StakeAction::Put, tokens, last_id)
    }

    /// Ask to get some of that back. It takes a while.
    pub fn new_stake_withdrawal(from_keypair: &KeyPair, tokens: u64, last_id: Hash) -> Self {
        Self::new_stake_action(from_keypair, StakeAction::Take(tokens), 0, last_id)
    }

    fn new_stake_action(
        from_keypair: &KeyPair,
        action: StakeAction,
        tokens: i64,
        last_id: Hash,
    ) -> Self {
        let mut tr = Transaction {
            from: from_keypair.pubkey(),
            plan: Plan::Stake(action),
            tokens,
            last_id,
            sig: Signature::default(),
        };
        tr.sign(from_keypair);
        tr
    }

    fn get_sign_data(&self) -> Vec<u8> {
        serialize(&(&self.from, &self.plan, &self.tokens, &self.last_id)).unwrap()
    }

    pub fn sign(&mut self, keypair: &KeyPair) {
        let sign_data = self.get_sign_data();
        self.sig = Signature::clone_from_slice(keypair.sign(&sign_data).as_ref());
    }

    pub fn verify(&self) -> bool {
        self.tokens >= 0
            && self.sig.verify(&self.from, &self.get_sign_data())
            && self.plan.verify(self.tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bincode::{deserialize, serialize};

    #[test]
    fn test_claim() {
        let keypair = KeyPair::new();
        let zero = Hash::default();
        let tr0 = Transaction::new(&keypair, keypair.pubkey(), 42, zero);
        assert!(tr0.verify());
    }

    #[test]
    fn test_transfer() {
        let zero = Hash::default();
        let keypair0 = KeyPair::new();
        let keypair1 = KeyPair::new();
        let pubkey1 = keypair1.pubkey();
        let tr0 = Transaction::new(&keypair0, pubkey1, 42, zero);
        assert!(tr0.verify());
    }

    #[test]
    fn test_serialize_claim() {
        let plan = Plan::Pay(Payment {
            tokens: 0,
            to: Default::default(),
        });
        let claim0 = Transaction {
            from: Default::default(),
            plan,
            tokens: 0,
            last_id: Default::default(),
            sig: Default::default(),
        };
        let buf = serialize(&claim0).unwrap();
        let claim1: Transaction = deserialize(&buf).unwrap();
        assert_eq!(claim1, claim0);
    }

    #[test]
    fn test_bad_event_signature() {
        let zero = Hash::default();
        let keypair = KeyPair::new();
        let pubkey = keypair.pubkey();
        let mut tr = Transaction::new(&keypair, pubkey, 42, zero);
        tr.sign(&keypair);
        tr.tokens = 1_000_000; // <-- attack!
        assert!(!tr.verify());
    }

    #[test]
    fn test_hijack_attack() {
        let keypair0 = KeyPair::new();
        let keypair1 = KeyPair::new();
        let thief_keypair = KeyPair::new();
        let pubkey1 = keypair1.pubkey();
        let zero = Hash::default();
        let mut tr = Transaction::new(&keypair0, pubkey1, 42, zero);
        tr.sign(&keypair0);
        if let Plan::Pay(ref mut payment) = tr.plan {
            payment.to = thief_keypair.pubkey(); // <-- attack!
        };
        assert!(!tr.verify());
    }
}