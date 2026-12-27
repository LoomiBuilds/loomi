//! The `tap` crate hands out test money, one drop at a time. The network of Solana's authors had a "drone" for
//! that, and other test networks have a faucet. Those limit how much one person gets, so they have to know
//! who asked: an address on the internet or an account somewhere.
//!
//! This one doesn't know anybody. It gives one gift every few turns, always the same amount, to the `Wish` with
//! the most work in it. So whoever wants all of it has to work harder than everyone else together, all the time, and
//! even then gets no more than one gift every few turns. That is the limit, and it is the same for everyone.
//! Somebody who can wait a little and works a bit longer still gets one in between.
//!
//! It gives hidden coins, and each gift is a payment like any other: one coin goes in, hidden among eight, and
//! two come out. Nobody who reads the ledger can tell a gift from what two friends pay each other.
//!
//! It keeps no list and writes no file. All that it needs after a restart is in the ledger: which payments
//! it made, and when the last one was. Wishes that it didn't get to are forgotten, and people ask again.
//!
//! What it does know: which coins were gifts. When such a coin turns up in the ring of a payment, it is one of
//! eight for a stranger. Whoever has the money here knows more, because they can leave out all coins of their
//! own. In a small network they often see for certain which gift was spent. They still can't see who had it. The
//! `giver` crate counts how much that is. And somebody with much faster computers than all others can take every gift for as long as they
//! go on. Then the others wait.

use coin_note::CoinNote;
use crowd::random_below;
use entry::Entry;
use event::Event;
use hidden_deposit::HiddenDeposit;
use one_time_address::ReceiverKeys;
use purse::Purse;
use ring_payment::RingPayment;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use stamp::Stamps;
use std::collections::HashMap;
use wish::Wish;

/// How many wishes can wait. If there are more, the ones with the least work are dropped.
const MAX_WAITING: usize = 1_000;

/// How many turns there are from one gift to the next in a network from `machine open`. With a turn in each
/// second that is 17,280 gifts in a day at most.
pub const EVERY: u64 = 5;

/// So many hidden coins to give from. Eight are needed to hide among, and a coin that is in a gift can't be
/// used for the next one until that is written down.
const PARTS: u64 = 16;

pub struct Tap {
    owner: PublicKey,
    keys: ReceiverKeys,
    stamps: Stamps,
    /// How much a gift is, and how many turns there are from one to the next.
    tokens: u64,
    every: u64,
    purse: Purse,
    /// How many entries of the history it has read.
    read: usize,
    waiting: Vec<(u32, Wish)>,
    /// Gifts that aren't in the ledger yet.
    under_way: Vec<Event>,
    /// Coins that were paid into, until the wishes for them run out. Otherwise the same wish would work twice.
    given: HashMap<[u8; 32], u64>,
    /// The turn of the last gift.
    last: Option<u64>,
}

impl Tap {
    /// Give away the hidden money that belongs to this key, `tokens` at a time. `history` is what is certain
    /// by now, from the opening on. None if it has no opening.
    pub fn new(
        keypair: &KeyPair,
        history: &[Entry],
        stamps: Stamps,
        tokens: u64,
        every: u64,
    ) -> Option<Self> {
        let (owner, keys) = (keypair.pubkey(), ReceiverKeys::from_keypair(keypair));
        let mut tap = Tap {
            purse: Purse::new(history.get(..2)?, &owner, &keys),
            owner,
            keys,
            stamps,
            tokens,
            every,
            read: 2,
            waiting: vec![],
            under_way: vec![],
            given: HashMap::new(),
            last: None,
        };
        tap.read(history);
        Some(tap)
    }

    /// Hide the open money of this key, if it is enough for a gift. `open` is how much there is. Everyone sees who
    /// does this and how much it is. But that is what whoever opened the network was given anyway.
    pub fn fill(&self, keypair: &KeyPair, open: u64, now: u64) -> Vec<Event> {
        let last_id = self.stamps.make(now);
        let for_fees = self.purse.price_with(&last_id).saturating_mul(PARTS);
        let left = open.saturating_sub(for_fees);
        if left < self.tokens.max(PARTS) || keypair.pubkey() != self.owner {
            return vec![];
        }
        (0..PARTS).filter_map(|i| {
            let tokens = left / PARTS + (i < left % PARTS) as u64;
            let (coin, note) = CoinNote::new(&self.keys.address(), tokens)?;
            let id = self.stamps.make(now);
            Some(Event::HiddenDeposit(HiddenDeposit::with_note(keypair, &coin, Some(note), id)))
        }).collect()
    }

    /// How much there is left to give away.
    pub fn total(&self) -> u64 {
        self.purse.total()
    }

    /// Gifts that were made, but aren't written down yet. Hand these in again if they may be lost.
    pub fn under_way(&self) -> &[Event] {
        &self.under_way
    }

    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Read what came after the last time. All of this has to be certain, and to go on from what it read
    /// before.
    pub fn read(&mut self, history: &[Entry]) {
        for entry in history.iter().skip(self.read) {
            let turn = self.read as u64 - 2;
            self.read += 1;
            self.purse.read_turn(entry, &self.owner, &self.keys);
            for event in &entry.events {
                if let Event::RingPayment { ref payment, .. } = *event {
                    if self.purse.paid(payment) {
                        // This also counts what its owner paid from another wallet. Then the next gift is a little
                        // later.
                        self.last = self.last.max(Some(turn));
                        self.note(payment, turn);
                    }
                }
            }
        }
        let now = self.read as u64 - 2;
        let (stamps, purse) = (&self.stamps, &mut self.purse);
        self.under_way.retain(|gift| {
            let is_late = gift.last_id().map_or(true, |id| stamps.last_turn(id) < now);
            match *gift {
                Event::RingPayment { ref payment, .. } => {
                    // Somebody else can have made the same coin in the meantime. Then nobody takes this one.
                    let mut made = payment.hidden.payment.outputs.iter();
                    let is_over = is_late || purse.has_spent(payment)
                        || made.any(|output| purse.has_seen(&output.amount));
                    if is_over {
                        purse.let_go(payment);
                    }
                    !is_over
                }
                _ => true,
            }
        });
        self.given.retain(|_, last| *last >= now);
    }

    /// Nobody gets another gift for the coins that come out of this one.
    fn note(&mut self, payment: &RingPayment, turn: u64) {
        // A wish that was good in this turn has run out after the next period.
        let last = self.stamps.last_turn(&self.stamps.make(turn));
        for output in &payment.hidden.payment.outputs {
            self.given.insert(output.amount.0, last);
        }
    }

    /// No machine takes a payment that makes a coin which is there already.
    fn can_be_made(&self, wish: &Wish) -> bool {
        let coin = wish.commitment();
        coin.map_or(false, |coin| !self.given.contains_key(&coin.0) && !self.purse.has_seen(&coin))
    }

    /// Somebody wants something. False if this isn't a good wish, or if it was granted already. Asking again with
    /// more work is fine, and only the better one stays.
    pub fn hear(&mut self, wish: Wish, now: u64) -> bool {
        if wish.tokens != self.tokens || !wish.is_good(&self.stamps, now) {
            return false;
        }
        if !self.can_be_made(&wish) {
            return false;
        }
        let work = wish.work();
        if self.waiting.iter().any(|(other, known)| known.note == wish.note && *other >= work) {
            return true;
        }
        self.waiting.retain(|(_, known)| known.note != wish.note);
        // The best is last. Among equals the one who came first is better.
        let place = self.waiting.iter().position(|(other, _)| *other >= work);
        self.waiting.insert(place.unwrap_or(self.waiting.len()), (work, wish));
        if self.waiting.len() > MAX_WAITING {
            return self.waiting.remove(0).0 < work;
        }
        true
    }

    /// The next gift, if it is time for one and somebody waits for it. It has to be handed in like any payment.
    pub fn give(&mut self, now: u64) -> Option<Event> {
        if self.last.map_or(false, |last| now < last + self.every) {
            return None;
        }
        let stamps = &self.stamps;
        self.waiting.retain(|(_, wish)| stamps.is_in_time(&wish.last_id, now));
        self.purse.it_is(now);
        let last_id = self.stamps.make(now);
        let (spent, fee) = self.purse.pick_for(&last_id, self.tokens, 2)?;
        let wish = loop {
            let (_, wish) = self.waiting.pop()?;
            if self.can_be_made(&wish) {
                break wish;
            }
        };
        let sum: u64 = spent.iter().map(|(coin, _)| coin.tokens).sum();
        let (change, note) = CoinNote::new(&self.keys.address(), sum - self.tokens - fee)?;
        let mut made = vec![(wish.coin()?, wish.note), (change, note)];
        // Nobody should be able to tell from its place which one was the gift.
        if random_below(2) == 0 {
            made.reverse();
        }
        let (created, notes): (Vec<_>, Vec<_>) = made.into_iter().unzip();
        let payment = RingPayment::with_coins(&spent, &created, notes, None, fee, &last_id)?;
        self.purse.hold(&payment);
        self.note(&payment, now);
        self.last = Some(now);
        let gift = Event::RingPayment { payment, last_id };
        self.under_way.push(gift.clone());
        Some(gift)
    }
}
