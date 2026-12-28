//! The `pool` crate is the inside of a market: some threads, all of one coin that nobody has yet, and the
//! sum that says what a trade gives. Nobody has to wait for somebody who wants the other side. Nothing here knows
//! about the ledger or about people.
//!
//! If you multiply the threads in here by the coins in here, no trade may make the result smaller. Uniswap made
//! that rule known (2018). Buying makes a coin dearer and selling makes it cheaper, and the last coin could never be
//! paid for.
//!
//! There, each trade has its own price, and whoever puts them in order can put their own in front of somebody else's.
//! Here all trades of a turn are settled together, at one price. The order in which they came isn't even in the
//! sum. Settling in batches is an old idea against being first (Budish, Cramton and Shim, 2015), and Penumbra and CoW
//! Swap do it on other chains, as far as I know.
//!
//! It matters which price that is. My first one was the lowest that the rule above allows: all threads with the
//! buyers' ones, divided by all coins with the sellers' ones. But after that the pool itself asks for much more
//! than everybody just paid. So whoever sold first in the next turn made money, and the others paid for it. I found that
//! when I let a machine try it, see `cutter`. Now everybody gets the price that the pool has afterwards. Nobody can buy
//! together with somebody else in one turn, sell right after, and be better off. Whoever buys a turn before somebody
//! else can be, because the price moves in between. This comes from Canidio and Fritsch (2023), who
//! call it a function-maximizing market maker.
//!
//! With T threads and C coins in the pool, A threads from buyers and S coins from sellers, that price is
//! (T + 2A) / (C + 2S). Then buyers get A (C + 2S) / (T + 2A) coins and sellers get S (T + 2A) / (C + 2S) threads, and what
//! is left has the same price again. No other price that all of them could have makes threads times coins larger.
//!
//! The cost is that a big order moves the price about twice as far as with the lowest one, and the pool keeps the
//! difference. If all who bought want to get out at once, they get much less than they paid. Whoever is in no hurry
//! does better with small orders in many turns.
//!
//! A pool with no threads in it would have no price. So every pool counts `FIRST_THREADS` that aren't
//! there, or `FIRST_LOOMS`. They only set the first price. Nobody put them in, and nobody can get them out: even if every coin came
//! back, that takes no more than the buyers paid.
//!
//! All rounding is in favor of the pool, so cutting a trade into many small ones never gives more.

use std::cmp::Ordering;
use threads::LOOM;

/// What a new pool counts as if it was there. It is the same for every coin, so there is nothing to set up in
/// a clever way. With a small number, the first few trades would already move the price a lot. A million coins start
/// at 0.005 threads each with this.
pub const FIRST_THREADS: u64 = 5_000;

/// The same in a network that counts its money in looms, see `versions::LOOMS`: 5,000 LOOM.
pub const FIRST_LOOMS: u64 = 5_000 * LOOM;

/// The same for markets that opened before `versions::EVERY_TURN`. They keep it for good.
pub const FIRST_THREADS_BEFORE: u64 = 1_000;

/// How much of each trade stays in the pool, in thousandths. It is taken from the threads, on both sides, and
/// rounded up.
pub const POOL_PART: u64 = 10;

/// How many of a coin there have to be, and may be, for a pool. With fewer, one of them would cost more than most
/// people have. With more, a browser would round the number.
pub const SUPPLY: (u64, u64) = (1_000, 1_000_000_000_000_000);

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Side {
    /// Bring threads, and get coins.
    Buy,
    /// Bring coins, and get threads.
    Sell,
}

/// Somebody wants to trade. Nobody can want more than `SUPPLY.1` coins, because there never are that many.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct Order {
    pub side: Side,
    pub brings: u64,
    /// They would rather have back what they brought than get less than this. It has to be at least one.
    pub least: u64,
}

/// What came out when some orders were settled together.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Round {
    /// The price was so many threads for so many coins.
    pub price: (u128, u128),
    /// What each order gets, in the same order as they were given. None if it didn't happen.
    pub gets: Vec<Option<u64>>,
    /// All threads that changed sides, those from buyers and those for sellers, before any part was taken.
    pub traded: u128,
}

/// The threads are more than are really there, by those that are only `counted`.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub struct Pool {
    threads: u64,
    coins: u64,
    counted: u64,
}

/// What is left of some threads without the part that stays here.
fn without_part(threads: u128) -> u128 {
    threads * u128::from(1_000 - POOL_PART) / 1_000
}

/// An order as the price sees it: some threads for some coins. That is the worst price it agrees to.
struct Limit {
    place: usize,
    threads: u128,
    coins: u128,
}

impl Limit {
    fn new(place: usize, order: &Order) -> Self {
        let (brings, least) = (u128::from(order.brings), u128::from(order.least));
        let (threads, coins) = match order.side {
            Side::Buy => (without_part(brings), least),
            // The fewest threads that still leave enough without the part.
            Side::Sell => {
                let keeps = u128::from(1_000 - POOL_PART);
                ((least * 1_000 + keeps - 1) / keeps, brings)
            }
        };
        Limit { place, threads, coins }
    }

    /// Is this price lower or higher than the other one?
    fn compare(&self, other: &Limit) -> Ordering {
        (self.threads * other.coins).cmp(&(other.threads * self.coins))
    }

    fn compare_to(&self, (threads, coins): (u128, u128)) -> Ordering {
        (self.threads * coins).cmp(&(threads * self.coins))
    }
}

/// Take away the last one, and everybody who said the same. Nobody is luckier than somebody else then. Returns how
/// much is gone. Counting everything again each time would let a few thousand picky orders keep all machines busy.
fn drop_last(limits: &mut Vec<Limit>, count: fn(&Limit) -> u128) -> u128 {
    let last = match limits.pop() {
        Some(last) => last,
        None => return 0,
    };
    let mut gone = count(&last);
    while limits.last().map_or(false, |limit| limit.compare(&last) == Ordering::Equal) {
        gone += limits.pop().map_or(0, |limit| count(&limit));
    }
    gone
}

impl Pool {
    /// A pool with all of a new coin in it, and no threads. None if there are too few or too many.
    pub fn new(supply: u64) -> Option<Self> {
        Pool::counting(supply, FIRST_THREADS)
    }

    /// The same with another number of threads that are only counted.
    pub fn counting(supply: u64, counted: u64) -> Option<Self> {
        if supply < SUPPLY.0 || supply > SUPPLY.1 {
            return None;
        }
        Some(Pool { threads: counted, coins: supply, counted })
    }

    /// How many threads are really in here.
    pub fn threads(&self) -> u64 {
        self.threads - self.counted
    }

    /// How many threads are only counted.
    pub fn counted(&self) -> u64 {
        self.counted
    }

    pub fn coins(&self) -> u64 {
        self.coins
    }

    /// The price as it stands: so many threads for so many coins. A trade moves it, so nobody gets quite this.
    pub fn price(&self) -> (u64, u64) {
        (self.threads, self.coins)
    }

    /// Take some threads out, from the parts of the trades that stayed here. Those aren't needed for the rule at the
    /// top, it holds without them. The caller must not take more than that.
    pub(crate) fn take_out(&mut self, threads: u64) {
        self.threads -= threads;
    }

    /// Settle all of these at one price. If somebody would get less than they said, their order doesn't happen, and
    /// the price is worked out again without it. The pickiest go first. So somebody can be left out although the last
    /// price would have been good enough, but nobody gets less than they agreed to.
    ///
    /// The caller has to be sure that the threads and the coins are really there. They can't add up to more than
    /// there are then, and the sums in here stay far from the end of a u128.
    pub fn settle(&mut self, orders: &[Order]) -> Round {
        // The least picky one comes first on each side.
        let limits = |side: Side| {
            let mut limits: Vec<Limit> = orders.iter().enumerate()
                .filter(|(_, order)| order.side == side && order.brings > 0 && order.least > 0)
                .filter(|(_, order)| side == Side::Sell || order.least <= SUPPLY.1)
                .map(|(place, order)| Limit::new(place, order))
                .collect();
            limits.sort_by(|one, other| match side {
                Side::Buy => other.compare(one),
                Side::Sell => one.compare(other),
            });
            limits
        };
        let (mut buys, mut sells) = (limits(Side::Buy), limits(Side::Sell));
        let total = |limits: &[Limit], count: fn(&Limit) -> u128| limits.iter().map(count).sum::<u128>();
        let (own_threads, own_coins) = (u128::from(self.threads), u128::from(self.coins));
        // What the orders bring counts twice, see above.
        let mut threads = own_threads + total(&buys, |limit| limit.threads) * 2;
        let mut coins = own_coins + total(&sells, |limit| limit.coins) * 2;
        loop {
            let price = (threads, coins);
            let is_too_high = buys.last().map_or(false, |buy| buy.compare_to(price) == Ordering::Less);
            let is_too_low = sells.last().map_or(false, |sell| sell.compare_to(price) == Ordering::Greater);
            if !is_too_high && !is_too_low {
                break;
            }
            // If it is both, then without one of the two it is even worse for the other.
            if is_too_high {
                threads -= drop_last(&mut buys, |limit| limit.threads) * 2;
            }
            if is_too_low {
                coins -= drop_last(&mut sells, |limit| limit.coins) * 2;
            }
        }

        let mut gets = vec![None; orders.len()];
        let mut traded = 0;
        for buy in &buys {
            let amount = (buy.threads * coins / threads) as u64;
            self.threads += orders[buy.place].brings;
            traded += u128::from(orders[buy.place].brings);
            gets[buy.place] = Some(amount);
        }
        for sell in &sells {
            self.coins += orders[sell.place].brings;
            let worth = sell.coins * threads / coins;
            traded += worth;
            gets[sell.place] = Some(without_part(worth) as u64);
        }
        // Only now, because the buyers can get more than the pool had before the sellers came.
        for (order, amount) in orders.iter().zip(&gets) {
            match order.side {
                Side::Buy => self.coins -= amount.unwrap_or(0),
                Side::Sell => self.threads -= amount.unwrap_or(0),
            }
        }
        Round { price: (threads, coins), gets, traded }
    }
}
