//! The `market` crate is where a coin that somebody made can be bought and sold. One transaction makes the coin and
//! its market, and all of the coin is in there. Its maker has none, and has to buy like everybody else.
//!
//! Every turn settles the orders that are in it, from the first one on, so the price can move about once in a second.
//! All orders in one turn get one price, in whatever order they stand there, and it is the price that the pool has
//! afterwards. How it is worked out is in `pool`. When people buy, whoever came a turn earlier paid less. That is
//! on purpose. So a program that orders in the very first turn, before people have seen the coin, does get
//! the best price.
//!
//! What the maker earns is a part of each trade, in threads, for as long as people trade. The market pays it by itself,
//! and it is the same for every coin. On Ethereum, as far as I know, a maker's part is often only a request, which
//! whoever runs the shop can leave out. Here there is no way around it. So a maker gets nothing for a coin that nobody
//! wants, and has no pile of free coins to throw at the others. What they buy in the first `COUNTED` turns is counted,
//! and everybody can see it. Makers trade a little cheaper than others, because their part comes back to them, but
//! trading with themselves still costs them something.
//!
//! What that can't catch is a maker who buys with another key, or who waits until the counting is over. Nobody can
//! know that it is the same person.
//!
//! Nobody has a key to a market. It counts in turns because a clock could be wrong, or somebody could set it.
//!
//! Whoever orders signs two limits: the least they want for what they bring, and the last turn in which it may be
//! settled. An order that can't be settled by then is refused at once. If they would get less than they said, they get
//! back what they brought, in the same turn. Nobody can take an order back.
//!
//! Being first in a turn is worth nothing. Being a turn earlier can be. One machine decides over a whole turn: it can
//! leave an order out, buy in its own turn, and sell after that order made the coin dearer in the next one. No rule
//! can stop that, because nobody can prove that it had heard of the order. The least that somebody wants still holds,
//! so an order that is content with much less than the price it saw is the one that is worth waiting for.
//!
//! What stays: all orders are in the open, who it was, how much they brought, and the least they want. Somebody can
//! place a big order that asks for too much, only to look like a crowd. They get everything back, except the fee.
//!
//! Before `versions::EVERY_TURN` it was different. The first `OPENING` turns had one price for all, and after that there
//! was one for every `ROUND` turns. Old ledgers have that in them, so it is still in here. A market from
//! that time first settles what waits in it when it was told, and then goes over, see `settle_every_turn`.

use pool::{Order, Pool, Side, FIRST_LOOMS, FIRST_THREADS_BEFORE};
use signature::PublicKey;
use std::collections::{HashMap, HashSet};
use std::mem::replace;
use user_coin::CoinId;

/// In the first so many turns, what the maker buys is counted, with the key that made the coin. That is about an hour. It
/// was the opening before, two minutes, but there is no opening any more. With so few turns a maker could just wait a moment.
pub const COUNTED: u64 = 3_600;

/// How many turns the opening had, before `versions::EVERY_TURN`.
pub const OPENING: u64 = 120;

/// After that, the orders of so many turns were settled together in the old rules.
pub const ROUND: u64 = 10;

/// With fewer turns than this after it, an order should wait for the next round, in the old rules. With four equal machines, one of them
/// has the last turn in one round of four, and the last four turns in one of 256.
pub const SPARE: u64 = 4;

/// How much of each trade the maker gets, in thousandths. This comes out of the `POOL_PART`, so nobody pays more for it,
/// and the rest of that stays in the pool.
pub const MAKER_PART: u64 = 5;

/// The numbers of a market that votes cover, so a wallet can check them.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub enum MarketPart {
    /// What is in the pool, without the orders that wait.
    Threads,
    Coins,
    WaitingThreads,
    WaitingCoins,
    /// The last turn in which the maker is counted. In the old rules that is the end of the opening. Zero if there is
    /// no such market.
    CountedUntil,
    /// How many coins the maker bought until then, with the key that made the coin.
    MakerBought,
    /// All threads that ever changed sides here.
    Traded,
}

pub const PARTS: [MarketPart; 7] = [
    MarketPart::Threads,
    MarketPart::Coins,
    MarketPart::WaitingThreads,
    MarketPart::WaitingCoins,
    MarketPart::CountedUntil,
    MarketPart::MakerBought,
    MarketPart::Traded,
];

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum TradeError {
    NoSuchMarket,
    /// It would be settled after the last turn that whoever signed agreed to.
    TooLate,
    /// They don't have what they want to sell.
    NotEnough,
}

/// How an order ended.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Settled {
    pub coin: CoinId,
    pub owner: PublicKey,
    pub order: Order,
    /// None if they wanted more than that. Then they have back what they brought.
    pub gets: Option<u64>,
}

impl Settled {
    /// The threads that belong to the owner now.
    pub fn threads(&self) -> u64 {
        match (self.order.side, self.gets) {
            (Side::Sell, Some(gets)) => gets,
            (Side::Buy, None) => self.order.brings,
            _ => 0,
        }
    }

    /// The same for coins.
    pub fn coins(&self) -> u64 {
        match (self.order.side, self.gets) {
            (Side::Buy, Some(gets)) => gets,
            (Side::Sell, None) => self.order.brings,
            _ => 0,
        }
    }
}

/// Which orders were settled together. The first two are from the old rules.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Kind {
    Opening,
    Round,
    Turn,
}

/// What happened when the orders of a market were settled together.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Closed {
    pub coin: CoinId,
    pub kind: Kind,
    /// So many threads for so many coins.
    pub price: (u128, u128),
    /// In the order in which they were written.
    pub orders: Vec<Settled>,
    pub maker: PublicKey,
    /// The threads that the maker gets for this.
    pub maker_part: u64,
}

pub struct Market {
    pool: Pool,
    maker: PublicKey,
    maker_bought: u64,
    traded: u128,
    counted_until: u64,
    /// Does it settle in every turn? A market from before may still have to go over to that.
    is_quick: bool,
    /// These are all settled in the same turn.
    waiting: Vec<(PublicKey, Order)>,
}

impl Market {
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    pub fn waiting(&self) -> &[(PublicKey, Order)] {
        &self.waiting
    }

    /// Does it settle its orders in every turn?
    pub fn is_quick(&self) -> bool {
        self.is_quick
    }

    /// The last turn in which it is counted what the maker buys.
    pub fn counted_until(&self) -> u64 {
        self.counted_until
    }

    /// The last turn of the opening. Only a market with the old rules has one.
    pub fn opening_ends(&self) -> Option<u64> {
        if self.is_quick { None } else { Some(self.counted_until) }
    }

    /// Would an order that is written in `turn` be in the opening?
    pub fn is_opening(&self, turn: u64) -> bool {
        self.opening_ends().map_or(false, |ends| turn <= ends)
    }

    /// At the end of which turn is an order settled that is written in `turn`?
    pub fn settles_in(&self, turn: u64) -> u64 {
        match self.opening_ends() {
            Some(ends) => ends + (turn.saturating_sub(ends) + ROUND - 1) / ROUND * ROUND,
            None => turn,
        }
    }

    /// When should somebody hand in an order who wants to do it in `turn`? At once. In the old rules, sometimes only in the
    /// first turn of the next round. Until then they shouldn't show it to anybody.
    pub fn best_turn(&self, turn: u64) -> u64 {
        let end = self.settles_in(turn);
        if !self.is_quick && end - turn < SPARE { end + 1 } else { turn }
    }

    pub fn maker(&self) -> &PublicKey {
        &self.maker
    }

    /// What the maker got so far. It is worked out from everything that was ever traded, so what is too little for a
    /// whole thread today counts later. This can't be more than what the trades left here: each of them leaves
    /// twice as much, and at least one thread.
    pub fn maker_got(&self) -> u64 {
        (self.traded * u128::from(MAKER_PART) / 1_000) as u64
    }

    /// All threads that ever changed sides here.
    pub(crate) fn traded(&self) -> u128 {
        self.traded
    }

    /// Settle all orders that wait.
    fn close(&mut self, coin: CoinId, turn: u64) -> Closed {
        let waiting = replace(&mut self.waiting, vec![]);
        let orders: Vec<Order> = waiting.iter().map(|(_, order)| *order).collect();
        let round = self.pool.settle(&orders);
        let orders: Vec<Settled> = waiting.into_iter().zip(round.gets)
            .map(|((owner, order), gets)| Settled { coin, owner, order, gets })
            .collect();
        let got = self.maker_got();
        self.traded += round.traded;
        let maker_part = self.maker_got() - got;
        self.pool.take_out(maker_part);
        if turn <= self.counted_until {
            // In each turn that is less than there are of the coin, so all of them together are far from too many to count.
            let theirs = orders.iter().filter(|settled| settled.owner == self.maker && settled.order.side == Side::Buy);
            self.maker_bought += theirs.map(Settled::coins).sum::<u64>();
        }
        let kind = match self.opening_ends() {
            None => Kind::Turn,
            Some(ends) if ends == turn => Kind::Opening,
            Some(_) => Kind::Round,
        };
        Closed { coin, kind, price: round.price, orders, maker: self.maker, maker_part }
    }

    pub fn part(&self, part: MarketPart) -> u64 {
        let waits = |side: Side| -> u64 {
            self.waiting.iter().filter(|(_, order)| order.side == side).map(|(_, order)| order.brings).sum()
        };
        match part {
            MarketPart::Threads => self.pool.threads(),
            MarketPart::Coins => self.pool.coins(),
            MarketPart::WaitingThreads => waits(Side::Buy),
            MarketPart::WaitingCoins => waits(Side::Sell),
            MarketPart::CountedUntil => self.counted_until,
            MarketPart::MakerBought => self.maker_bought,
            MarketPart::Traded => self.traded.min(u128::from(u64::max_value())) as u64,
        }
    }
}

/// All markets. What is in here belongs to nobody, and only an order that is settled gets something out.
#[derive(Default)]
pub struct MarketBook {
    markets: HashMap<CoinId, Market>,
    /// Does the next turn have the rules of `versions::EVERY_TURN`?
    every_turn: bool,
    /// Does this network count its money in looms? See `versions::LOOMS`.
    in_looms: bool,
    /// Which markets have orders to settle at the end of a turn.
    due: HashMap<u64, Vec<CoinId>>,
    /// All threads in here, also the ones that wait.
    threads: u64,
    changed: HashSet<CoinId>,
}

impl MarketBook {
    pub fn get(&self, coin: &CoinId) -> Option<&Market> {
        self.markets.get(coin)
    }

    pub fn iter<'a>(&'a self) -> impl Iterator<Item = (&'a CoinId, &'a Market)> + 'a {
        self.markets.iter()
    }

    pub fn threads(&self) -> u64 {
        self.threads
    }

    pub(crate) fn take_changed(&mut self) -> HashSet<CoinId> {
        replace(&mut self.changed, HashSet::new())
    }

    /// From the next turn on, orders are settled in the turn in which they are written. A market where some wait
    /// already first settles those when it was told, together with whoever still comes until then. So
    /// nobody loses an order, and none is settled in another turn than its owner was shown.
    pub(crate) fn settle_every_turn(&mut self) {
        if !self.every_turn {
            self.every_turn = true;
            self.markets.values_mut().filter(|market| market.waiting.is_empty()).for_each(|market| market.is_quick = true);
        }
    }

    /// The network opened with the rules of `versions::LOOMS`. This has to be said before any market is there.
    pub(crate) fn count_in_looms(&mut self) {
        self.in_looms = true;
    }

    /// Returns false, and does nothing, if a coin of this size can't have one, or has one already.
    pub(crate) fn open(&mut self, coin: CoinId, maker: PublicKey, supply: u64, turn: u64) -> bool {
        let is_quick = self.every_turn;
        let (pool, counted) = match is_quick {
            true if self.in_looms => (Pool::counting(supply, FIRST_LOOMS), COUNTED),
            true => (Pool::new(supply), COUNTED),
            false => (Pool::counting(supply, FIRST_THREADS_BEFORE), OPENING),
        };
        match pool {
            Some(pool) if !self.markets.contains_key(&coin) => {
                let (maker_bought, traded, waiting) = (0, 0, vec![]);
                let market = Market { pool, maker, maker_bought, traded, counted_until: turn + counted - 1, is_quick, waiting };
                self.markets.insert(coin, market);
                self.changed.insert(coin);
                true
            }
            _ => false,
        }
    }

    /// Would an order be settled in time if it was written now?
    pub fn check(&self, coin: &CoinId, last: u64, turn: u64) -> Result<(), TradeError> {
        let market = self.markets.get(coin).ok_or(TradeError::NoSuchMarket)?;
        if market.settles_in(turn) > last {
            return Err(TradeError::TooLate);
        }
        Ok(())
    }

    /// The caller takes what the order brings away from its owner, and makes sure that it is there.
    pub(crate) fn add(
        &mut self,
        coin: CoinId,
        owner: PublicKey,
        order: Order,
        last: u64,
        turn: u64,
    ) -> Result<(), TradeError> {
        self.check(&coin, last, turn)?;
        let market = self.markets.get_mut(&coin).ok_or(TradeError::NoSuchMarket)?;
        if market.waiting.is_empty() {
            self.due.entry(market.settles_in(turn)).or_insert_with(Vec::new).push(coin);
        }
        if order.side == Side::Buy {
            self.threads += order.brings;
        }
        market.waiting.push((owner, order));
        self.changed.insert(coin);
        Ok(())
    }

    /// This turn is over. Settle what is due. The caller hands out what the owners get. Every order here paid its
    /// fee when it came, and settling it takes about as long as sorting it.
    pub(crate) fn end_turn(&mut self, turn: u64) -> Vec<Closed> {
        let mut done = vec![];
        for coin in self.due.remove(&turn).unwrap_or_default() {
            let market = self.markets.get_mut(&coin).expect("a market never goes away");
            let closed = market.close(coin, turn);
            market.is_quick = self.every_turn;
            self.threads -= closed.orders.iter().map(Settled::threads).sum::<u64>() + closed.maker_part;
            done.push(closed);
            self.changed.insert(coin);
        }
        done
    }
}
