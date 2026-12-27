//! The `purse` crate finds somebody's hidden coins in the history. Nobody else can do that, and
//! nobody can say how much is in there without the keys.
//!
//! Everything is worked out again from the ledger and the keys, so there is nothing to lose
//! besides the key itself. Monero and Zcash wallets read the ledger in the same way.
//!
//! What a stranger still sees: who hid public money and how much of it, who got public money
//! back and how much, how many coins each payment uses up, and for each of them eight coins that it
//! may have been. If there are few people around, that can still be enough for a good guess.

use addressed_payment::AddressedPayment;
use coin_ring::Member;
use commitment::{Blinding, Commitment};
use crowd::Crowd;
use entry::Entry;
use event::Event;
use fee::{steps, steps_of_coins};
use hash::Hash;
use hidden_payment::Coin;
use one_time_address::{Address, ReceiverKeys};
use price::Prices;
use ring_payment::RingPayment;
use ring_signature::KeyImage;
use signature::PublicKey;
use std::collections::HashSet;

/// The hidden coins that somebody could still spend at the end of a history.
pub struct Purse {
    /// Oldest first, and with the mark that each will leave. A deposit without an address
    /// leaves none, and this can't spend it without naming it.
    coins: Vec<(Option<KeyImage>, Coin)>,
    /// The marks of all coins that were ever in here.
    seen: HashSet<KeyImage>,
    /// Everybody's coins, to hide among.
    crowd: Crowd,
    /// None if it wasn't given the whole history. It doesn't know what anything costs then.
    prices: Option<Prices>,
    /// The turn it is now, see `it_is`.
    now: u64,
    /// The marks of coins that are in a payment on its way. `pick` leaves them out.
    held: HashSet<KeyImage>,
}

impl Purse {
    /// Read a whole history. This believes what is in it, so check it before.
    pub fn new(history: &[Entry], owner: &PublicKey, keys: &ReceiverKeys) -> Self {
        let mut purse = Self::empty();
        for event in history.iter().flat_map(|entry| &entry.events) {
            purse.read(event, owner, keys);
        }
        purse.prices = Prices::of_history(history);
        purse.now = purse.prices.as_ref().map_or(0, |prices| prices.turns());
        purse
    }

    pub(crate) fn empty() -> Self {
        Purse {
            coins: vec![],
            seen: HashSet::new(),
            crowd: Crowd::default(),
            prices: None,
            now: 0,
            held: HashSet::new(),
        }
    }

    /// Read what comes next in the history. The owner and the keys have to stay the same.
    pub(crate) fn read(&mut self, event: &Event, owner: &PublicKey, keys: &ReceiverKeys) {
        match *event {
            Event::HiddenDeposit(ref deposit) => {
                if let Some(ref note) = deposit.note {
                    self.crowd.add(&note.to, &deposit.coin);
                    let opened = note.open(keys, &deposit.coin);
                    opened.into_iter().for_each(|(coin, _)| self.add(coin));
                    return;
                }
                if deposit.from != *owner {
                    return;
                }
                let coin = keys.deposit_coin(deposit.tokens, &deposit.last_id);
                // Someone who made the coin in another way knows about it themselves.
                if coin.commitment() == deposit.coin {
                    self.add(coin);
                }
            }
            Event::AddressedPayment { ref payment, .. } => self.follow(payment, keys),
            Event::RingPayment { ref payment, .. } => {
                // Only the owner knows this mark, and so which coin is gone.
                let spent: HashSet<_> = payment.images().map(Some).collect();
                self.coins.retain(|(image, _)| !spent.contains(image));
                self.follow(&payment.hidden, keys);
            }
            Event::HiddenWithdrawal(ref taken) => self.follow(&taken.payment, keys),
            Event::HiddenPayment { ref payment, .. } => self.remove(&payment.inputs),
            _ => {}
        }
    }

    /// Read the next turn of a history that this began with `new`.
    pub(crate) fn read_turn(&mut self, entry: &Entry, owner: &PublicKey, keys: &ReceiverKeys) {
        entry.events.iter().for_each(|event| self.read(event, owner, keys));
        if let Some(ref mut prices) = self.prices {
            prices.end_turn(entry);
            self.now = self.now.max(prices.turns());
        }
    }

    /// Did a coin that was in here pay for this?
    pub(crate) fn paid(&self, payment: &RingPayment) -> bool {
        payment.images().any(|image| self.seen.contains(&image))
    }

    /// Is this coin in the ledger, whoever has it? One that a payment named isn't found any more.
    pub(crate) fn has_seen(&self, coin: &Commitment) -> bool {
        self.crowd.contains(coin)
    }

    /// Are the coins that paid for this gone?
    pub(crate) fn has_spent(&self, payment: &RingPayment) -> bool {
        let is_here = |image| self.coins.iter().any(|(known, _)| *known == Some(image));
        payment.images().any(|image| !is_here(image))
    }

    /// Don't pay with the coins in this payment again, because it is on its way.
    pub(crate) fn hold(&mut self, payment: &RingPayment) {
        self.held.extend(payment.images());
    }

    /// This payment isn't on its way any more.
    pub(crate) fn let_go(&mut self, payment: &RingPayment) {
        payment.images().for_each(|image| drop(self.held.remove(&image)));
    }

    /// The mark that each of these coins will leave, for whoever wants to follow their own.
    pub(crate) fn marks<'a>(&'a self) -> impl Iterator<Item = (KeyImage, Commitment)> + 'a {
        self.coins.iter().filter_map(|(image, coin)| image.map(|image| (image, coin.commitment())))
    }

    /// What is in each coin.
    pub(crate) fn amounts(&self) -> Vec<(Commitment, u64)> {
        self.coins.iter().map(|(_, coin)| (coin.commitment(), coin.tokens)).collect()
    }

    pub fn total(&self) -> u64 {
        self.coins.iter().map(|(_, coin)| coin.tokens).sum()
    }

    /// How many coins there are to hide among, with your own. It takes `RING_SIZE` to pay.
    pub fn crowd(&self) -> usize {
        self.crowd.len()
    }

    /// Your coins that have no address. They can't be in a ring, so `pick` leaves them out. See
    /// `Wallet::bring_in`.
    pub fn without_address(&self) -> Vec<Coin> {
        self.coins.iter().filter(|(image, _)| image.is_none()).map(|(_, coin)| coin.clone()).collect()
    }

    /// Take the oldest coins until there is enough, each with a ring around it. None if there
    /// isn't enough, or if there are too few coins to hide among.
    fn pick(&self, tokens: u64) -> Option<Vec<(Coin, Vec<Member>)>> {
        let (mut picked, mut sum) = (vec![], 0);
        let is_free = |image: &Option<KeyImage>| image.map_or(false, |image| !self.held.contains(&image));
        for (_, coin) in self.coins.iter().filter(|(image, _)| is_free(image)) {
            if sum >= tokens {
                break;
            }
            sum += coin.tokens;
            picked.push((coin.clone(), self.crowd.around(&coin.commitment())?));
        }
        Some(picked).filter(|_| sum >= tokens)
    }

    /// Say which turn it is, if the history ended before that. The price may have changed since.
    pub fn it_is(&mut self, turn: u64) {
        self.now = self.now.max(turn);
    }

    /// What an ordinary payment costs in this network now, open or private. See `fee` and `price`.
    pub fn price(&self) -> u64 {
        self.prices.as_ref().map_or(0, |prices| prices.at(self.now))
    }

    /// What this has to pay. That goes by its stamp, so it doesn't matter when anyone asks.
    /// If it calls a program, this is the least. It can cost more, depending on how long that runs.
    pub fn fee_of(&self, event: &Event) -> u64 {
        let price = self.prices.as_ref().map_or(0, |prices| prices.of(event));
        price.saturating_mul(steps(event).unwrap_or(0))
    }

    /// The same as `pick`, but enough for `tokens` and the fee of a payment that makes so many new coins. More
    /// coins can cost more, and then it may take one more coin to pay for that.
    pub fn pick_with_fee(
        &self,
        tokens: u64,
        made: usize,
    ) -> Option<(Vec<(Coin, Vec<Member>)>, u64)> {
        self.pick_at(self.price(), tokens, made)
    }

    /// What an ordinary payment with this stamp costs.
    pub(crate) fn price_with(&self, stamp: &Hash) -> u64 {
        self.prices.as_ref().map_or(0, |prices| prices.with_stamp(stamp))
    }

    /// The same for a payment that gets this stamp.
    pub fn pick_for(
        &self,
        stamp: &Hash,
        tokens: u64,
        made: usize,
    ) -> Option<(Vec<(Coin, Vec<Member>)>, u64)> {
        self.pick_at(self.price_with(stamp), tokens, made)
    }

    fn pick_at(
        &self,
        price: u64,
        tokens: u64,
        made: usize,
    ) -> Option<(Vec<(Coin, Vec<Member>)>, u64)> {
        let fee = |used| price.checked_mul(steps_of_coins(used, made));
        let mut guess = fee(1)?;
        loop {
            let picked = self.pick(tokens.checked_add(guess)?)?;
            let needed = fee(picked.len())?;
            if needed <= guess {
                return Some((picked, guess));
            }
            guess = needed;
        }
    }

    fn follow(&mut self, payment: &AddressedPayment, keys: &ReceiverKeys) {
        self.remove(&payment.payment.inputs);
        for (output, note) in payment.payment.outputs.iter().zip(&payment.notes) {
            self.crowd.add(&note.to, &output.amount);
        }
        let received = payment.coins_for(keys).into_iter();
        received.for_each(|(coin, _)| self.add(coin));
    }

    fn add(&mut self, coin: Coin) {
        // Someone can send two coins to the same one-time address. They leave the same mark, so
        // only one can ever be spent, and the other is worth nothing. Count the first.
        let image = coin.key.as_ref().map(KeyImage::new);
        let is_new = image.map_or(true, |image| self.seen.insert(image));
        // Change can be nothing at all. There is no use in spending that.
        if is_new && coin.tokens > 0 {
            self.coins.push((image, coin));
        }
    }

    fn remove(&mut self, spent: &[Commitment]) {
        self.crowd.remove(spent);
        self.coins.retain(|(_, coin)| !spent.contains(&coin.commitment()));
    }
}

/// Whom a payment goes to: the receiver, and the sender for the change. There is change even
/// when it is nothing, and the two are in a random order. So every payment has two new coins,
/// and nobody can tell from their place which one was the change.
pub(crate) fn with_change(to: (Address, u64), change: (Address, u64)) -> Vec<(Address, u64)> {
    if Blinding::random().0.to_bytes()[0] & 1 == 0 {
        vec![to, change]
    } else {
        vec![change, to]
    }
}
