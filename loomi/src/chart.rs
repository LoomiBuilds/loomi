//! The `chart` crate has what a website needs to draw how the price of a coin moved: candles, every price since some turn,
//! and what all of the coin would cost together.
//!
//! A candle sums up a few turns: the price before them, the highest and the lowest one, the price after them, and how much
//! was traded. The price is always the one that the pool has after a turn, because that is what the next one starts from. So each
//! candle opens where the one before it closed, and nothing can hide in between.
//!
//! All prices come out of the ledger, see `trades`, and only turns that are settled are in here. So what is over never
//! changes, and a website can keep it.
//!
//! What all of a coin would cost at the newest price is often called its market cap. It is a big number that takes little
//! money: nobody ever paid that much, and nobody can get it out. So the threads that are really in the market always stand next
//! to it. Whoever wants a coin to look popular can also push it there with their own threads.
//!
//! Nothing in here says who traded.
//!
//! `Candles::draw` makes a picture of plain letters, so nobody needs a website to see a price move.

use coin_finder;
use entry::Entry;
use home::Invitation;
use pool::FIRST_LOOMS;
use serde_json;
use spelled;
use std::borrow::Cow;
use threads::LOOM;
use trades::{decimal, Round, Trades};
use user_coin::{CoinBook, MadeCoin};

/// A page has the newest candles, or the next prices, up to so many.
pub const MOST: usize = 1_000;

/// When all of a coin costs so many threads together, a website may want to say so. A new coin starts at 5,000. In a network that
/// counts in looms, all three are looms.
pub const MARKS: [u64; 2] = [10_000, 25_000];

/// How many lines a drawing has.
const LINES: usize = 12;

/// So many threads for so many coins.
pub type Price = (u64, u64);

fn in_threads(price: Price) -> String {
    decimal((price.0.into(), price.1.into()))
}

fn is_dearer(one: Price, other: Price) -> bool {
    u128::from(one.0) * u128::from(other.1) > u128::from(other.0) * u128::from(one.1)
}

/// What all of a coin would cost at this price, in whole threads.
pub fn cap(price: Price, supply: u64) -> u128 {
    u128::from(price.0) * u128::from(supply) / u128::from(price.1)
}

/// When all of a coin first cost so much. It stays here, also if it is worth less later.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Reached {
    pub market_cap_in_threads: String,
    /// None if that never happened so far.
    pub in_turn: Option<u64>,
    /// How many threads were really in the market then.
    pub with_threads_in_market: Option<String>,
}

/// `rounds` are all that were ever settled for this coin, and its pool only counts so many threads, see `Pool::counted`.
pub fn reached(supply: u64, counted: u64, rounds: &[Round]) -> Vec<Reached> {
    let unit = if counted == FIRST_LOOMS { LOOM } else { 1 };
    MARKS.iter().map(|mark| mark * unit).map(|mark| {
        let first = rounds.iter().find(|round| cap(round.after, supply) >= u128::from(mark));
        Reached {
            market_cap_in_threads: mark.to_string(),
            in_turn: first.map(|round| round.turn),
            with_threads_in_market: first.map(|round| round.threads_in_market.to_string()),
        }
    }).collect()
}

/// Threads are text, because a browser rounds big numbers.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Candle {
    pub first_turn: u64,
    pub last_turn: u64,
    /// The newest one can still change, until its last turn is settled.
    pub is_over: bool,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
    pub threads_traded: String,
    pub buys: usize,
    pub sells: usize,
}

/// The price after one turn in which somebody traded.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Moved {
    pub turn: u64,
    pub price_in_threads: String,
    pub market_cap_in_threads: String,
    pub threads_in_market: String,
    pub threads_traded: String,
    pub buys: usize,
    pub sells: usize,
}

/// Everything that was ever traded of one coin.
pub struct Chart<'a> {
    supply: u64,
    /// What it cost before anybody bought it.
    start: Price,
    /// Only the turns in which something changed sides.
    rounds: Vec<Cow<'a, Round>>,
    /// How many turns are settled.
    turns: u64,
}

impl<'a> Chart<'a> {
    /// `history` is the whole ledger, and `book` has its coins. None if this coin has no market.
    pub fn new(coin: &MadeCoin, book: &CoinBook, history: &[Entry]) -> Option<Self> {
        let rounds = Trades::read(history).remove(&coin.id).unwrap_or_default();
        Self::open(coin, book, rounds.into_iter().map(Cow::Owned), history.len().saturating_sub(2) as u64)
    }

    /// The same if somebody read the ledger already, see `TradeLog`. So many turns are settled.
    pub fn of_rounds(coin: &MadeCoin, book: &CoinBook, rounds: &'a [Round], turns: u64) -> Option<Self> {
        Self::open(coin, book, rounds.iter().map(Cow::Borrowed), turns)
    }

    fn open<I: Iterator<Item = Cow<'a, Round>>>(coin: &MadeCoin, book: &CoinBook, rounds: I, turns: u64) -> Option<Self> {
        let market = book.markets().get(&coin.id)?;
        let rounds: Vec<_> = rounds.filter(|round| round.buys + round.sells > 0).collect();
        let start = match rounds.first() {
            // In the old rules, the opening was over before there was any price.
            Some(first) if first.is_opening => first.after,
            _ => (market.pool().counted(), coin.supply),
        };
        Some(Chart { supply: coin.supply, start, rounds, turns })
    }

    /// The newest candles with so many turns in each, the oldest first, and how many older ones are left out. Candles start
    /// at turns that can be divided by `size`, so everybody gets the same ones. If one is missing in between, nobody
    /// traded, and the price stayed where it was. None if the size is zero.
    pub fn candles(&self, size: u64, most: usize) -> Option<(usize, Vec<Candle>)> {
        if size == 0 {
            return None;
        }
        let mut groups: Vec<&[Cow<Round>]> = vec![];
        let mut rest = &self.rounds[..];
        while let Some(first) = rest.first() {
            let end = rest.iter().position(|round| round.turn / size != first.turn / size).unwrap_or(rest.len());
            groups.push(&rest[..end]);
            rest = &rest[end..];
        }
        let left_out = groups.len().saturating_sub(most);
        let mut open = self.start;
        let candles: Vec<Candle> = groups.into_iter().map(|rounds| {
            let candle = self.candle(size, open, rounds);
            open = rounds[rounds.len() - 1].after;
            candle
        }).skip(left_out).collect();
        Some((left_out, candles))
    }

    /// There is at least one of these rounds.
    fn candle(&self, size: u64, open: Price, rounds: &[Cow<Round>]) -> Candle {
        let (mut high, mut low, mut close) = (open, open, open);
        for round in rounds {
            close = round.after;
            if is_dearer(close, high) {
                high = close;
            }
            if is_dearer(low, close) {
                low = close;
            }
        }
        let first_turn = rounds[0].turn / size * size;
        let last_turn = first_turn.saturating_add(size - 1);
        Candle {
            first_turn,
            last_turn,
            is_over: last_turn < self.turns,
            open: in_threads(open),
            high: in_threads(high),
            low: in_threads(low),
            close: in_threads(close),
            threads_traded: rounds.iter().map(|round| round.traded).sum::<u128>().to_string(),
            buys: rounds.iter().map(|round| round.buys).sum(),
            sells: rounds.iter().map(|round| round.sells).sum(),
        }
    }

    /// Every price from this turn on, the oldest first, and the turn to ask for next time. Whoever does that never misses
    /// one and never gets one twice. If a turn is missing in between, the price stayed where it was.
    pub fn since(&self, turn: u64, most: usize) -> (Vec<Moved>, u64) {
        let mut later = self.rounds.iter().skip_while(|round| round.turn < turn);
        let moved: Vec<Moved> = later.by_ref().take(most).map(|round| Moved {
            turn: round.turn,
            price_in_threads: in_threads(round.after),
            market_cap_in_threads: cap(round.after, self.supply).to_string(),
            threads_in_market: round.threads_in_market.to_string(),
            threads_traded: round.traded.to_string(),
            buys: round.buys,
            sells: round.sells,
        }).collect();
        let next = later.next().map_or(self.turns.max(turn), |round| round.turn);
        (moved, next)
    }
}

/// What this is about.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct About {
    pub label: String,
    pub id: String,
    pub network: String,
    pub up_to_turn: u64,
    /// When turn 0 started, in milliseconds since 1970, and how long each turn takes. So a website can show the time.
    pub first_turn_at_ms: u64,
    pub turn_ms: u64,
    pub note: &'static str,
}

impl About {
    fn new(coin: &MadeCoin, turns: u64, invitation: &Invitation) -> Self {
        About {
            label: coin_finder::label(coin),
            id: spelled::coin(&coin.id),
            network: spelled::network(&invitation.name()),
            up_to_turn: turns.saturating_sub(1),
            first_turn_at_ms: invitation.started_at(),
            turn_ms: invitation.turn_length(),
            note: "prices are in test threads, which are worth nothing",
        }
    }
}

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Candles {
    #[serde(flatten)]
    pub about: About,
    pub turns_in_each: u64,
    pub older_ones_left_out: usize,
    pub candles: Vec<Candle>,
}

impl Candles {
    pub fn new(coin: &MadeCoin, chart: &Chart, size: u64, invitation: &Invitation) -> Option<Self> {
        let (older_ones_left_out, candles) = chart.candles(size, MOST)?;
        let about = About::new(coin, chart.turns, invitation);
        Some(Candles { about, turns_in_each: size, older_ones_left_out, candles })
    }

    /// The newest candles as letters, up to so many, with a price in front of each line.
    pub fn draw(&self, most: usize) -> Vec<String> {
        let shown = &self.candles[self.candles.len().saturating_sub(most)..];
        let (first, last) = match (shown.first(), shown.last()) {
            (Some(first), Some(last)) => (first, last),
            _ => return vec!["  nobody traded here so far".to_string()],
        };
        let number = |text: &str| text.parse::<f64>().unwrap_or(0.0);
        let highest = shown.iter().map(|candle| number(&candle.high)).fold(0.0, f64::max);
        let lowest = shown.iter().map(|candle| number(&candle.low)).fold(highest, f64::min);
        // A price that never moved only needs one line.
        let top = if highest > lowest { LINES - 1 } else { 0 };
        let step = (highest - lowest) / top.max(1) as f64;
        let line_of = |text: &str| if top == 0 { 0 } else { ((number(text) - lowest) / step).round() as usize };
        // Three digits after the zeros are enough to tell the lines apart, or more if the price moved very little.
        let places = (2.0 - (if step > 0.0 { step } else { highest }).log10().floor()).max(0.0).min(15.0) as usize;
        let mut lines = vec!["  what one of it cost, in threads:".to_string()];
        lines.extend((0..top + 1).rev().map(|line| {
            let signs: Vec<&str> = shown.iter().map(|candle| {
                let (open, close) = (line_of(&candle.open), line_of(&candle.close));
                let is_up = number(&candle.close) >= number(&candle.open);
                match line {
                    _ if line >= open.min(close) && line <= open.max(close) => if is_up { "###" } else { "ooo" },
                    _ if line >= line_of(&candle.low) && line <= line_of(&candle.high) => " | ",
                    _ => "   ",
                }
            }).collect();
            format!("  {:.*}  {}", places, lowest + step * line as f64, signs.join(" ")).trim_end().to_string()
        }));
        lines.push(format!("  from turn {} to turn {}, with {} turns in each. ### went up, ooo went down, and | is how far it got in \
            between.", first.first_turn, last.last_turn, self.turns_in_each));
        let older = self.older_ones_left_out + self.candles.len() - shown.len();
        if older > 0 {
            lines.push(format!("  {} older ones aren't shown.", older));
        }
        if shown.windows(2).any(|pair| pair[0].last_turn.saturating_add(1) < pair[1].first_turn) {
            lines.push("  stretches in which nobody traded are left out. the price stayed where it was.".to_string());
        }
        if !last.is_over {
            lines.push(format!("  the last one can still change. everything up to turn {} is settled.", self.about.up_to_turn));
        }
        lines
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("this is only text and numbers")
    }
}

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Since {
    #[serde(flatten)]
    pub about: About,
    pub from_turn: u64,
    pub ask_next_from_turn: u64,
    pub prices: Vec<Moved>,
}

impl Since {
    pub fn new(coin: &MadeCoin, chart: &Chart, turn: u64, invitation: &Invitation) -> Self {
        let (prices, ask_next_from_turn) = chart.since(turn, MOST);
        let about = About::new(coin, chart.turns, invitation);
        Since { about, from_turn: turn, ask_next_from_turn, prices }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("this is only text and numbers")
    }
}
