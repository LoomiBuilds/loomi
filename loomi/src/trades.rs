//! The `trades` crate goes through a ledger and finds out what happened at the markets in it: when orders were settled,
//! at which price, and who got what.
//!
//! The ledger only has the orders. The price comes out of a rule that everybody knows, see `pool`, so writing it down as
//! well would only be a second place where it could be wrong. A machine keeps what a `market` has now, and forgets
//! what was before. Whoever wants to see them works them out again with this, and no machine has to do it for them.
//!
//! This doesn't look at who had the money. The accountant does that. It only leaves out what can't be, so that a
//! ledger that somebody made up can't break the sums.

use entry::Entry;
use market::{Closed, Kind, MarketBook};
use plan::Plan;
use pool::{Order, Pool, Side};
use preview::price_in_words;
use signature::PublicKey;
use stake_book::StakeBook;
use std::collections::HashMap;
use threads::threads;
use transaction::Transaction;
use user_coin::{CoinAction, CoinId};
use versions::{rules_in, EVERY_TURN, LOOMS};

/// What came out when the orders of one market were settled together. It says how many orders there were, and
/// not whose. Everybody can look that up, see `explorer`, but a page about a coin doesn't have to be a list of people.
///
/// Threads and coins are text here, because a browser rounds big numbers.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Round {
    /// It was settled at the end of this turn.
    pub turn: u64,
    pub is_opening: bool,
    /// What one coin cost, for everybody who was settled together.
    pub price_in_threads: String,
    pub buys: usize,
    pub sells: usize,
    /// So many wanted more than that, and got back what they brought.
    pub refused: usize,
    pub threads_traded: String,
    pub maker_got: u64,
    /// So many threads for so many coins.
    #[serde(skip_serializing)]
    pub price: (u128, u128),
    /// The price that the pool has after this. A `chart` is made of these.
    #[serde(skip_serializing)]
    pub after: (u64, u64),
    #[serde(skip_serializing)]
    pub threads_in_market: u64,
    #[serde(skip_serializing)]
    pub traded: u128,
}

impl Round {
    fn new(closed: &Closed, turn: u64, traded: u128, pool: &Pool) -> Self {
        let count = |side: Side| closed.orders.iter()
            .filter(|settled| settled.gets.is_some() && settled.order.side == side).count();
        let (buys, sells) = (count(Side::Buy), count(Side::Sell));
        Round {
            turn,
            is_opening: closed.kind == Kind::Opening,
            price_in_threads: decimal(closed.price),
            buys,
            sells,
            refused: closed.orders.len() - buys - sells,
            threads_traded: traded.to_string(),
            maker_got: closed.maker_part,
            price: closed.price,
            after: pool.price(),
            threads_in_market: pool.threads(),
            traded,
        }
    }
}

/// What one coin costs, such as 0.25. A coin can be worth very little, so there are 15 places, cut off and not rounded.
pub fn decimal((threads, coins): (u128, u128)) -> String {
    let places = 1_000_000_000_000_000;
    let all = threads * places / coins;
    let text = format!("{}.{:015}", all / places, all % places);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The markets in a ledger, one turn after the other from its beginning.
pub struct Trades {
    markets: MarketBook,
    /// The voters decide when the rules change, and with that, when orders are settled.
    voters: StakeBook,
    supplies: HashMap<CoinId, u64>,
}

impl Trades {
    /// `opening` is the entry that says who has all the money.
    pub fn new(opening: &Entry) -> Self {
        let (markets, supplies) = (MarketBook::default(), HashMap::new());
        let mut trades = Trades { markets, voters: StakeBook::new(opening), supplies };
        if rules_in(opening) >= LOOMS {
            trades.markets.count_in_looms();
        }
        trades.look_at_the_rules(0);
        trades
    }

    fn look_at_the_rules(&mut self, turn: u64) {
        if self.voters.version_at(turn) >= EVERY_TURN {
            self.markets.settle_every_turn();
        }
    }

    /// What the coin costs now: so many threads for so many coins. None if it has no market yet.
    pub fn price(&self, coin: &CoinId) -> Option<(u64, u64)> {
        self.markets.get(coin).map(|market| market.pool().price())
    }

    /// This was written in `turn`. Everything that isn't about a market is left out.
    pub fn hear(&mut self, tr: &Transaction, turn: u64) {
        let (coin, order, last) = match tr.plan {
            Plan::Coin(CoinAction::CreateWithMarket { supply, .. }) => {
                if self.markets.open(tr.sig, tr.from, supply, turn) {
                    self.supplies.insert(tr.sig, supply);
                }
                return;
            }
            Plan::Coin(CoinAction::MarketBuy { coin, least, last }) => {
                (coin, Order { side: Side::Buy, brings: tr.tokens.max(0) as u64, least }, last)
            }
            Plan::Coin(CoinAction::MarketSell { coin, amount, least, last }) => {
                (coin, Order { side: Side::Sell, brings: amount, least }, last)
            }
            _ => return,
        };
        // There can't be more coins than were made, or more threads than anybody can count.
        let (there, most) = match (order.side, self.markets.get(&coin)) {
            (Side::Buy, _) => (self.markets.threads(), i64::max_value() as u64),
            (Side::Sell, Some(market)) => {
                let waits = market.waiting().iter().filter(|(_, order)| order.side == Side::Sell);
                (market.pool().coins() + waits.map(|(_, order)| order.brings).sum::<u64>(), self.supplies[&coin])
            }
            (Side::Sell, None) => return,
        };
        if order.brings <= most.saturating_sub(there) {
            // An order that comes too late isn't there either.
            let _ = self.markets.add(coin, tr.from, order, last, turn);
        }
    }

    /// Everything that is settled at the end of this turn. `entry` is all that was written in it.
    pub fn end_turn(&mut self, turn: u64, entry: &Entry) -> Vec<Closed> {
        let done = self.markets.end_turn(turn);
        self.voters.read(entry);
        self.look_at_the_rules(turn + 1);
        done
    }

    /// Everything that was ever settled in a whole ledger, for each coin, and the oldest first. A turn without orders
    /// isn't in there.
    pub fn read(history: &[Entry]) -> HashMap<CoinId, Vec<Round>> {
        let mut log = match history.get(1) {
            Some(opening) => TradeLog::new(opening),
            None => return HashMap::new(),
        };
        history.iter().skip(2).for_each(|entry| log.read(entry));
        log.rounds
    }
}

/// The same, one turn after the other. Whoever watches a ledger grow doesn't have to start from its beginning each time.
pub struct TradeLog {
    trades: Trades,
    rounds: HashMap<CoinId, Vec<Round>>,
    traded: HashMap<CoinId, u128>,
    /// How many turns it has read.
    turns: u64,
}

impl TradeLog {
    /// `opening` is the entry that says who has all the money.
    pub fn new(opening: &Entry) -> Self {
        TradeLog { trades: Trades::new(opening), rounds: HashMap::new(), traded: HashMap::new(), turns: 0 }
    }

    /// All that was written in the next turn.
    pub fn read(&mut self, entry: &Entry) {
        let turn = self.turns;
        for event in &entry.events {
            if let ::event::Event::Transaction(ref tr) = *event {
                self.trades.hear(tr, turn);
            }
        }
        for closed in self.trades.end_turn(turn, entry) {
            let market = self.trades.markets.get(&closed.coin).expect("a market never goes away");
            let before = self.traded.insert(closed.coin, market.traded()).unwrap_or(0);
            let round = Round::new(&closed, turn, market.traded() - before, market.pool());
            self.rounds.entry(closed.coin).or_insert_with(Vec::new).push(round);
        }
        self.turns += 1;
    }

    /// What was settled for this coin so far, the oldest first.
    pub fn of(&self, coin: &CoinId) -> &[Round] {
        self.rounds.get(coin).map_or(&[], |rounds| rounds)
    }
}

/// Tell in plain words how some orders were settled. `name` is what to call the coin, and `short` what to call somebody. With
/// `only`, it leaves out everybody else, and there is nothing to tell if that one had no part in it.
pub fn tell(
    closed: &Closed,
    name: &str,
    only: Option<&PublicKey>,
    short: fn(&[u8]) -> String,
) -> Vec<String> {
    let is_told = |person: &PublicKey| only.map_or(true, |only| only == person);
    let mut lines = vec![];
    for settled in closed.orders.iter().filter(|settled| is_told(&settled.owner)) {
        let (who, brought) = (short(&settled.owner), settled.order.brings);
        lines.push(match (settled.order.side, settled.gets) {
            (Side::Buy, Some(gets)) => format!("    {} gets {} of it for {}", who, gets, threads(brought)),
            (Side::Sell, Some(gets)) => format!("    {} gets {} for {} of it", who, threads(gets), brought),
            (Side::Buy, None) => format!("    {} wanted more for that, and has {} back", who, threads(brought)),
            (Side::Sell, None) => format!("    {} wanted more for that, and has {} of it back", who, brought),
        });
    }
    if closed.maker_part > 0 && is_told(&closed.maker) {
        lines.push(format!("    {} made this coin, and gets {} for it", short(&closed.maker), threads(closed.maker_part)));
    }
    if !lines.is_empty() {
        let price = price_in_words(closed.price);
        lines.insert(0, match closed.kind {
            Kind::Opening => format!("  the opening of the market of {} is over, with one price for all: {}", name, price),
            Kind::Round => format!("  a round of the market of {} is over, with one price for all: {}", name, price),
            Kind::Turn => format!("  the market of {} settles this turn, with one price for all: {}", name, price),
        });
    }
    lines
}
