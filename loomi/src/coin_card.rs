//! The `coin_card` crate has everything that anyone can say about one coin, for people to read or for a website.
//!
//! All of it is in the ledger, and none of it ever changes, apart from `like`: somebody can make another coin with the
//! same words at any time. A page that shows a coin should show its number and `like` next to the name, or it
//! helps whoever copies one. Names can only have plain letters, numbers and spaces in them, see `coin_name`, so they
//! can't break a page.
//!
//! If the coin has a market, its price is in here too, see `market_card`, with the newest prices.
//!
//! What it leaves out is who has how much, and who traded. Everyone can work that out from the ledger, but there is no need to
//! put a list of people next to each coin.

use coin_finder;
use entry::Entry;
use market_card::{rounds_of, MarketCard};
use serde_json;
use spelled;
use trades::Trades;
use user_coin::{CoinBook, MadeCoin};

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct CoinCard {
    /// The short way to say which one it is, such as BOAT-2.
    pub label: String,
    pub number: u64,
    /// Coins from before there were names have neither of these.
    pub ticker: Option<String>,
    pub name: Option<String>,
    /// What its maker says about it. Nobody checked that. It can't have a link in it, or anything that breaks a page.
    pub text: Option<String>,
    pub id: String,
    /// The open address of whoever made it.
    pub maker: String,
    /// How many there are, as text. A browser rounds a number that is bigger than about nine thousand million million.
    pub supply: String,
    pub made_in_turn: u64,
    /// The labels of all other coins with the same ticker or name.
    pub like: Vec<String>,
    /// A link with the whole picture inside, see `Picture::to_link`. A page can put it where the address of a picture goes.
    pub picture: Option<String>,
    /// Coins that somebody made without a market have none.
    pub market: Option<MarketCard>,
    /// Which network this is in, and the last turn that this knows of.
    pub network: String,
    pub up_to_turn: u64,
}

impl CoinCard {
    /// `history` is the whole ledger, `book` has its coins, and `network` is the `Invitation::name`. None if the coin
    /// isn't in there.
    pub fn new(coin: &MadeCoin, book: &CoinBook, history: &[Entry], network: &[u8; 16]) -> Option<Self> {
        let is_it = |entry: &Entry| entry.events.iter().any(|event| event.seal() == coin.id.to_vec());
        let made_in = history.iter().position(is_it)?.checked_sub(2)? as u64;
        let turns = history.len().checked_sub(2)? as u64;
        let rounds = match book.markets().get(&coin.id) {
            Some(_) => rounds_of(&Trades::read(history), &coin.id),
            None => vec![],
        };
        Self::of_rounds(coin, book, made_in, &rounds, turns, network)
    }

    /// The same if somebody read the ledger already. The coin was made in the turn `made_in`, `rounds` come from a `TradeLog`,
    /// and so many `turns` are settled.
    pub fn of_rounds(
        coin: &MadeCoin,
        book: &CoinBook,
        made_in: u64,
        rounds: &[Round],
        turns: u64,
        network: &[u8; 16],
    ) -> Option<Self> {
        let market = book.markets().get(&coin.id).map(|market| MarketCard::new(market, coin.supply, turns, rounds));
        Some(CoinCard {
            label: coin_finder::label(coin),
            number: coin.number,
            ticker: coin.name.as_ref().map(|name| name.ticker().to_string()),
            name: coin.name.as_ref().map(|name| name.name().to_string()),
            text: coin.look.as_ref().map(|look| look.text().to_string()).filter(|text| !text.is_empty()),
            id: spelled::coin(&coin.id),
            maker: spelled::open(&coin.maker),
            supply: coin.supply.to_string(),
            made_in_turn: place.checked_sub(2)? as u64,
            like: coin_finder::like(book, coin).into_iter().map(coin_finder::label).collect(),
            picture: coin.look.as_ref().and_then(|look| look.picture()).map(|picture| picture.to_link()),
            market,
            network: spelled::network(network),
            up_to_turn: turns.checked_sub(1)?,
        })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("this is only text and numbers")
    }

    pub fn explain(&self) -> Vec<String> {
        let mut lines = vec![
            match self.name {
                Some(ref name) => format!("coin {}, {}", self.label, name),
                None => format!("coin number {}, without a name", self.number),
            },
            format!("  made by {} in turn {}", self.maker, self.made_in_turn),
            format!("  there are {} of it, and there will never be more", self.supply),
        ];
        if let Some(ref text) = self.text {
            lines.push(format!("  its maker says: {}", text));
        }
        if !self.like.is_empty() {
            lines.push(format!("  {}", coin_finder::warn_of(&self.like)));
        }
        if self.picture.is_some() {
            lines.push(format!("  it has a picture. to see it, say: picture <machine> {}", self.label));
        }
        lines.extend(self.market.iter().flat_map(|market| market.explain()));
        lines.push(format!("  its id is {}", self.id));
        lines
    }
}
