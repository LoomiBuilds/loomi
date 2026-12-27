//! The `owner` crate is for somebody who has a machine and a wallet. The machine puts up money, earns
//! some, and gets it back. All of that is in the open, under the key of the machine, because everyone
//! has to know who votes and what they can lose. See `stake_book`.
//!
//! What nobody has to know is whose machine it is. So the money for it comes out of hiding, and what it
//! earns goes back into hiding, to an address that can be used once. The ledger shows that somebody
//! gave this machine money, and that it paid somebody. No open address of the owner is in there.
//!
//! What can still be seen: how much it was and when. If the machine puts up 1234 a minute after somebody
//! hid 1234, everyone can guess. And the payment that gave it the money used one of only eight coins.
//!
//! In Ethereum the money for a stake comes from an open address, and goes back to one.

use accountant::Accountant;
use coin_note::CoinNote;
use event::Event;
use hidden_deposit::HiddenDeposit;
use purse::Purse;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use transaction::Transaction;
use wallet::Wallet;

/// What the books say about one machine, and its key.
pub struct Owned {
    key: KeyPair,
    /// Open money that it has, and can use.
    pub open: u64,
    /// What it put up and didn't ask back. New stake is in here before it counts.
    pub stake: u64,
    /// What it asked back and didn't get yet.
    pub leaving: u64,
    /// The stake that turns and votes go by now.
    pub counts: u64,
    /// Not if stakes aren't in the ledger here, or if it told two stories.
    pub can_put: bool,
    /// Can it ask for all of its stake? Not if nobody else would be left.
    pub can_leave: bool,
}

impl Owned {
    pub fn new(key: KeyPair, books: &Accountant) -> Self {
        let owner = key.pubkey();
        let (stake, leaving) = books.stakes.stake_of(&owner);
        Owned {
            open: books.get_balance(&owner).unwrap_or(0).max(0) as u64,
            stake,
            leaving,
            counts: books.voters().get(&owner).cloned().unwrap_or(0).max(0) as u64,
            can_put: books.stakes.can_put(&owner),
            can_leave: books.stakes.can_take(&owner, stake),
            key,
        }
    }

    pub fn pubkey(&self) -> PublicKey {
        self.key.pubkey()
    }

    /// Put up this much. It needs that money first, see `missing`.
    pub fn put(&self, wallet: &Wallet, tokens: u64) -> Event {
        Event::Transaction(Transaction::new_stake(&self.key, tokens as i64, wallet.new_id()))
    }

    /// Ask to get this much back. It comes when it isn't locked any more.
    pub fn take(&self, wallet: &Wallet, tokens: u64) -> Event {
        Event::Transaction(Transaction::new_stake_withdrawal(&self.key, tokens, wallet.new_id()))
    }

    /// How much more open money does the machine need for this and the fee?
    pub fn missing(&self, purse: &Purse, event: &Event) -> u64 {
        let tokens = match *event {
            Event::Transaction(ref tr) => tr.tokens.max(0) as u64,
            _ => 0,
        };
        tokens.saturating_add(purse.fee_of(event)).saturating_sub(self.open)
    }

    /// Send all its open money to the hidden address of this wallet. Returns how much arrives there. None
    /// if there isn't more than the fee.
    pub fn collect(&self, wallet: &Wallet, purse: &Purse) -> Option<(Event, u64)> {
        let id = wallet.new_id();
        let send = |tokens| {
            let (coin, note) = CoinNote::new(&wallet.hidden_address(), tokens)?;
            let deposit = HiddenDeposit::with_note(&self.key, &coin, Some(note), id);
            Some(Event::HiddenDeposit(deposit))
        };
        // The fee doesn't depend on how much it is.
        let fee = purse.fee_of(&send(self.open)?);
        let tokens = self.open.checked_sub(fee).filter(|tokens| *tokens > 0)?;
        Some((send(tokens)?, tokens))
    }
}
