//! The `preview` crate says what an order at a `market` would do, before anybody signs it.
//!
//! It takes the pool as it is after the newest turn, and settles this order on a copy. The price can move in every turn,
//! so until the order has its own turn, what it gets can change. Nobody can know that before. So an order needs a limit too.
//! In a market that still goes by the old rules, the orders that wait already are settled together with it.
//!
//! A big order moves the price a lot, see `pool`. People find that out too late if nobody tells them. So this says two
//! things in plain numbers: how much worse the price is than the one that stands there now, and what would be
//! left if they sold all of it again right away.
//!
//! The limit is what keeps a machine that cheats from earning much, see `squeeze`. Too tight a limit has a price too: as
//! soon as somebody else buys first, the order comes back and only the fee is gone. A small order is not worth cheating
//! for, so it can have more room than a big one. The wallet picks the widest limit up to `WIDEST` percent at which a
//! machine would earn nothing, and the owner can always say another one.

use market::Market;
use pool::{Order, Pool, Side};
use squeeze::squeeze;
use threads::{threads, LOOM};

/// An order may take so many turns longer than it should. It goes through a few machines quietly first, some of them may be
/// off or busy, and the wallet needs a moment to sign. It was 10 before, and on a slow computer some orders ran out on the
/// way. Longer costs nothing: whenever it is settled, the least that somebody wants still holds.
pub const ON_ITS_WAY: u64 = 60;

/// So many percent less than what it says now is fine, if nobody says another number and the order is small.
pub const WIDEST: u64 = 5;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Preview {
    pub side: Side,
    pub brings: u64,
    /// So many coins or threads, if nobody else comes.
    pub gets: u64,
    /// How much worse that is than the price before, in percent.
    pub worse: u64,
    /// The threads that a buyer would have back after selling all of it alone right after.
    pub back: u64,
    /// Is it settled in the turn in which it is written?
    pub is_quick: bool,
    pub is_opening: bool,
    /// The first turn in which it's good to send it, and the one at whose end it is settled.
    pub start: u64,
    pub end: u64,
    /// What is in the market when this order comes, with those that wait already.
    pool: Pool,
}

impl Preview {
    /// None if this is too little to get anything.
    pub fn new(market: &Market, side: Side, brings: u64, turn: u64) -> Option<Self> {
        let start = market.best_turn(turn);
        let mut pool: Pool = *market.pool();
        let mut orders: Vec<Order> = market.waiting().iter().map(|(_, order)| *order).collect();
        if start > turn {
            // Those are settled before this one comes.
            pool.settle(&orders);
            orders.clear();
        }
        let (threads_in, coins_in) = pool.price();
        let before = pool;
        orders.push(Order { side, brings, least: 1 });
        let gets = pool.settle(&orders).gets.pop()??;
        let (threads_in, coins_in) = (u128::from(threads_in), u128::from(coins_in));
        let (brought, got) = (u128::from(brings), u128::from(gets));
        let (worse, back) = match side {
            Side::Buy => {
                let back = pool.settle(&[Order { side: Side::Sell, brings: gets, least: 1 }]).gets[0];
                ((brought * coins_in * 100 / (got * threads_in)).saturating_sub(100), back.unwrap_or(0))
            }
            Side::Sell => (100 - (got * coins_in * 100 / (brought * threads_in)).min(100), 0),
        };
        let (is_quick, is_opening, end) = (market.is_quick(), market.is_opening(start), market.settles_in(start));
        Some(Preview { side, brings, gets, worse: worse as u64, back, is_quick, is_opening, start, end, pool: before })
    }

    /// How many percent less than this is still fine, if somebody doesn't say it. In the opening many others may still come,
    /// and each of them makes it dearer for all, so there it is half. In a market that settles every turn, it is less for
    /// orders that are worth cheating for, but never less than one percent. Otherwise hardly any would get through.
    pub fn usual(&self) -> u64 {
        match (self.is_opening, self.is_quick) {
            (true, _) => 50,
            (_, false) => WIDEST,
            _ => (1..=WIDEST).rev().find(|percent| self.squeezed(self.within(*percent)) == 0).unwrap_or(1),
        }
    }

    /// What to insist on if somebody doesn't say it.
    pub fn least(&self) -> u64 {
        self.within(self.usual())
    }

    /// What to insist on if so many percent less is still fine. Rounded up, so it isn't more percent than they said.
    pub fn within(&self, percent: u64) -> u64 {
        let part = u128::from(100 - percent.min(100));
        (((u128::from(self.gets) * part + 99) / 100) as u64).max(1)
    }

    /// The threads that a machine could earn by going in front of this order, if its owner insists on so much. This is for
    /// a market that settles every turn, and one machine that has one turn before it.
    pub fn squeezed(&self, least: u64) -> u64 {
        squeeze(&self.pool, &Order { side: self.side, brings: self.brings, least }).gains
    }

    /// The last turn to sign for. That is a little more, in case the way through the network takes long.
    pub fn last(&self) -> u64 {
        self.end + ON_ITS_WAY
    }

    /// What it means to insist on so much.
    pub fn explain_limit(&self, coin: &str, least: u64) -> Vec<String> {
        let mut lines = vec![format!("if it comes to less than {}, you get back what you brought", match self.side {
            Side::Buy => format!("{} of {}", least, coin),
            Side::Sell => threads(least),
        })];
        if self.is_quick {
            let cheat = match self.side {
                Side::Buy => "a machine that cheats could buy one turn before you and sell after you",
                Side::Sell => "a machine that cheats could sell one turn before you and buy again after you",
            };
            lines.push(match self.squeezed(least) {
                0 => format!("{}. with this limit it would earn nothing from that", cheat),
                gains => format!("{}. with this limit it could earn up to about {} from that. it earns less if you make \
                    several small orders, one after another", cheat, threads(gains)),
            });
        }
        lines
    }

    pub fn explain(&self, coin: &str) -> Vec<String> {
        let mut lines = vec![match self.side {
            Side::Buy => format!("for {} you would get {} of {}, if nobody else comes", threads(self.brings), self.gets, coin),
            Side::Sell => format!("for {} of {} you would get {}, if nobody else comes", self.brings, coin, threads(self.gets)),
        }];
        lines.push(match self.worse {
            0 | 1 => "that is about the price that it has now".to_string(),
            worse => format!("an order of this size moves the price. you pay for that: it is {} percent worse than the \
                price now", worse),
        });
        if self.side == Side::Buy {
            lines.push(format!("if you sold all of it again right after, you would have {} left", threads(self.back)));
        }
        lines.push(if self.is_quick {
            "that is at the newest price. every turn can move it, so it can change until your order has its turn. all orders \
                in one turn get the same price".to_string()
        } else if self.is_opening {
            format!("this is the opening. everybody who buys until the end of turn {} pays the same price, whoever is \
                first. the more come, the fewer coins each one gets", self.end)
        } else {
            format!("all orders up to turn {} get the same price", self.end)
        });
        lines
    }
}

/// What the coin costs now, for somebody who wants very little of it.
pub fn price(pool: &Pool) -> String {
    let (threads_in, coins_in) = pool.price();
    price_in_words((u128::from(threads_in), u128::from(coins_in)))
}

/// The same for a price of so many threads for so many coins.
pub fn price_in_words((threads_in, coins_in): (u128, u128)) -> String {
    let round = |number: f64| if number < 100.0 { format!("{:.1}", number) } else { format!("{:.0}", number) };
    let (one, looms) = (threads_in as f64 / coins_in as f64, threads_in as f64 / LOOM as f64);
    if coins_in >= threads_in {
        format!("one thread is worth about {} of it", round(1.0 / one))
    } else if one >= LOOM as f64 {
        format!("one of it is worth about {} LOOM", round(looms / coins_in as f64))
    } else if one >= 1_000.0 {
        // Nobody thinks in thousands of threads.
        format!("one LOOM is worth about {} of it", round(coins_in as f64 / looms))
    } else {
        format!("one of it is worth about {} threads", round(threads_in as f64 / coins_in as f64))
    }
}
