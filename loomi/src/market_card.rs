//! The `market_card` crate has what anyone can say about the `market` of one coin, for people to read or for a website.
//!
//! A price alone can fool people. One small order in an empty market makes a price too, and it says nothing about what
//! somebody would get who wants to sell a lot. So the price never comes alone: next to it is how many threads
//! are really in there, and how many ever changed sides. The price is always the one that the pool has after the newest
//! turn. Only a market with the old rules has none in its opening, because nobody paid one yet.

use chart::{cap, reached, Reached};
use coin_finder;
use entry::Entry;
use market::{Market, MarketPart};
use preview::price_in_words;
use serde_json;
use spelled;
use std::collections::HashMap;
use threads::threads;
use trades::{decimal, Round, Trades};
use user_coin::{CoinBook, CoinId};

/// A card has the newest prices, up to so many. A market that runs for years has millions.
pub const NEWEST: usize = 100;

/// How long the longest bar of a drawing is.
const BAR: usize = 30;

/// Threads and coins are text, because a browser rounds big numbers.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct MarketCard {
    /// Only in a market with the old rules: everybody who buys until the end of this turn pays the same price.
    pub opening_until_turn: Option<u64>,
    pub is_opening: bool,
    /// What one coin costs now, for somebody who wants very little of it. It is missing in the opening.
    pub price_in_threads: Option<String>,
    /// What all of the coin would cost at that price. Nobody ever paid this much, and nobody can get it out, see `chart`.
    pub market_cap_in_threads: Option<String>,
    /// When it first got to certain numbers.
    pub reached: Vec<Reached>,
    /// What is in the market, without the orders that wait.
    pub threads: String,
    pub coins: String,
    pub waiting_threads: String,
    pub waiting_coins: String,
    pub threads_traded: String,
    /// How many the maker bought until the end of this turn, with the key that made the coin. Nobody can see what they
    /// bought with another key.
    pub maker_counted_until_turn: u64,
    pub maker_bought_early: String,
    pub maker_got: String,
    /// How often orders were settled here. Each time is one turn, or ten with the old rules, and has one price for everybody.
    pub rounds: usize,
    /// The oldest of these comes first.
    pub newest_rounds: Vec<Round>,
    #[serde(skip_serializing)]
    price: (u128, u128),
    #[serde(skip_serializing)]
    now: u64,
}

impl MarketCard {
    /// There are `supply` of the coin. `now` is the turn after the last one that is settled, and `rounds` come from
    /// `Trades::read`.
    pub fn new(market: &Market, supply: u64, now: u64, rounds: &[Round]) -> Self {
        let part = |part: MarketPart| market.part(part).to_string();
        let price = market.pool().price();
        let price = (u128::from(price.0), u128::from(price.1));
        let is_opening = market.is_opening(now);
        MarketCard {
            opening_until_turn: market.opening_ends(),
            is_opening,
            price_in_threads: if is_opening { None } else { Some(decimal(price)) },
            market_cap_in_threads: if is_opening { None } else { Some(cap(market.pool().price(), supply).to_string()) },
            reached: reached(supply, rounds),
            threads: part(MarketPart::Threads),
            coins: part(MarketPart::Coins),
            waiting_threads: part(MarketPart::WaitingThreads),
            waiting_coins: part(MarketPart::WaitingCoins),
            threads_traded: part(MarketPart::Traded),
            maker_counted_until_turn: market.counted_until(),
            maker_bought_early: part(MarketPart::MakerBought),
            maker_got: market.maker_got().to_string(),
            rounds: rounds.len(),
            newest_rounds: rounds[rounds.len().saturating_sub(NEWEST)..].to_vec(),
            price,
            now,
        }
    }

    pub fn explain(&self) -> Vec<String> {
        let count = |text: &str| threads(text.parse::<u64>().unwrap_or(0));
        let early = match self.opening_until_turn {
            Some(_) => "in the opening".to_string(),
            None => format!("until turn {}", self.maker_counted_until_turn),
        };
        vec![
            match self.opening_until_turn {
                Some(ends) if self.is_opening => {
                    format!("  its market is opening. everybody who buys until the end of turn {} pays the same price. it \
                        is turn {} now", ends, self.now)
                }
                _ => format!("  it has a market. {}", price_in_words(self.price)),
            },
            format!("  {} and {} of the coin are in there. nobody can take them out without a trade", count(&self.threads),
                self.coins),
            format!("  its maker bought {} of it {} with the key that made it, and got {} from the trades of \
                everybody. nobody can see what they bought with another key", self.maker_bought_early, early,
                count(&self.maker_got)),
        ]
    }

    /// What all of it would cost, and when it got to certain numbers.
    pub fn explain_cap(&self) -> Vec<String> {
        let count = |text: &str| threads(text.parse::<u64>().unwrap_or(0));
        let mut lines: Vec<String> = self.market_cap_in_threads.iter().map(|all| {
            format!("  all of it together would cost {} at this price. nobody could get that for it, because only {} are in \
                there", count(all), count(&self.threads))
        }).collect();
        lines.extend(self.reached.iter().filter_map(|mark| {
            let (turn, inside) = (mark.in_turn?, mark.with_threads_in_market.as_ref()?);
            Some(format!("  that was {} for the first time in turn {}, with {} in there", count(&mark.market_cap_in_threads),
                turn, count(inside)))
        }));
        lines
    }

    /// What was settled last, one turn on each line, with a bar for the price. The longest bar is the dearest of them.
    pub fn draw(&self, most: usize) -> Vec<String> {
        let shown = &self.newest_rounds[self.newest_rounds.len().saturating_sub(most)..];
        let price = |round: &Round| round.price.0 as f64 / round.price.1 as f64;
        let highest = shown.iter().map(price).fold(0.0, f64::max);
        let mut lines = vec![match shown.len() {
            0 => "  nothing was settled here so far".to_string(),
            count if count < self.rounds => format!("  the newest {} of {} turns in which orders were settled. a longer bar is a dearer \
                coin:", count, self.rounds),
            _ => "  every turn so far in which orders were settled. a longer bar is a dearer coin:".to_string(),
        }];
        lines.extend(shown.iter().map(|round| {
            let bar = "#".repeat(((price(round) / highest * BAR as f64).round() as usize).max(1));
            let what = if round.is_opening { ", the opening" } else { "" };
            let refused = match round.refused {
                0 => String::new(),
                count => format!(", {} wanted more and got nothing", count),
            };
            format!("  {:<bar$}  turn {}{}: {}. {} bought, {} sold{}", bar, round.turn, what, price_in_words(round.price),
                round.buys, round.sells, refused, bar = BAR)
        }));
        let waiting = |text: &str| text != "0";
        if waiting(&self.waiting_threads) || waiting(&self.waiting_coins) {
            lines.push(format!("  {} and {} of the coin wait to be settled now", threads(self.waiting_threads.parse::<u64>()
                .unwrap_or(0)), self.waiting_coins));
        }
        lines
    }
}

/// One line in a list of prices.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Quote {
    pub label: String,
    pub id: String,
    pub ticker: Option<String>,
    pub name: Option<String>,
    /// Other coins with the same ticker or name. A page that leaves this out helps whoever copies a coin.
    pub like: Vec<String>,
    pub is_opening: bool,
    pub price_in_threads: Option<String>,
    pub market_cap_in_threads: Option<String>,
    pub reached: Vec<Reached>,
    pub threads: String,
    pub threads_traded: String,
    /// The last turn in which anything was settled here.
    pub last_settled: Option<u64>,
}

impl Quote {
    /// The `card` is about this coin, and `rounds` too.
    pub fn new(coin: &MadeCoin, book: &CoinBook, card: MarketCard, rounds: &[Round]) -> Self {
        Quote {
            label: coin_finder::label(coin),
            id: spelled::coin(&coin.id),
            ticker: coin.name.as_ref().map(|name| name.ticker().to_string()),
            name: coin.name.as_ref().map(|name| name.name().to_string()),
            like: coin_finder::like(book, coin).into_iter().map(coin_finder::label).collect(),
            is_opening: card.is_opening,
            price_in_threads: card.price_in_threads,
            market_cap_in_threads: card.market_cap_in_threads,
            reached: card.reached,
            threads: card.threads,
            threads_traded: card.threads_traded,
            last_settled: rounds.last().map(|round| round.turn),
        }
    }
}

/// All coins that have a market, in the order in which they were made. It isn't sorted by price or by how much people
/// trade, because then it would pay to make a coin look busy.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Prices {
    pub network: String,
    pub up_to_turn: u64,
    /// The money of a test network is worth nothing, and so are these prices.
    pub note: &'static str,
    pub coins: Vec<Quote>,
}

impl Prices {
    /// `history` is the whole ledger, `book` has its coins, and `network` is the `Invitation::name`.
    pub fn new(book: &CoinBook, history: &[Entry], network: &[u8; 16]) -> Self {
        let rounds = Trades::read(history);
        let turns = history.len().saturating_sub(2) as u64;
        let coins = book.made().iter().filter_map(|coin| {
            let rounds: &[Round] = rounds.get(&coin.id).map_or(&[], |rounds| rounds);
            let card = MarketCard::new(book.markets().get(&coin.id)?, coin.supply, turns, rounds);
            Some(Quote {
                label: coin_finder::label(coin),
                id: spelled::coin(&coin.id),
                ticker: coin.name.as_ref().map(|name| name.ticker().to_string()),
                name: coin.name.as_ref().map(|name| name.name().to_string()),
                like: coin_finder::like(book, coin).into_iter().map(coin_finder::label).collect(),
                is_opening: card.is_opening,
                price_in_threads: card.price_in_threads,
                market_cap_in_threads: card.market_cap_in_threads,
                reached: card.reached,
                threads: card.threads,
                threads_traded: card.threads_traded,
                last_settled: rounds.last().map(|round| round.turn),
            })
        }).collect();
        Prices {
            network: spelled::network(network),
            up_to_turn: turns.saturating_sub(1),
            note: "prices are in test threads, which are worth nothing",
            coins,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("this is only text and numbers")
    }
}

/// Everything that was settled for one coin, or nothing.
pub fn rounds_of(rounds: &HashMap<CoinId, Vec<Round>>, coin: &CoinId) -> Vec<Round> {
    rounds.get(coin).cloned().unwrap_or_default()
}
