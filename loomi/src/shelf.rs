//! The `shelf` crate has everything that a website can ask about a network, ready to be handed out, see `door`.
//!
//! It reads each turn once, when that is settled, and keeps books of its own. So nothing that it says is ever taken back, and
//! the machine behind it has no work with the questions. It never learns who asks, so it couldn't say.
//!
//! The money is written as text, because a browser rounds big numbers.
//!
//! What it says about a price or a coin has no proof with it. Whoever doesn't trust the machine can ask another one too, or read
//! the ledger, as `explorer` does.
//!
//! A wallet needs more than that. For it there is everything that was written down, and what everybody has, with the votes of the
//! machines. It gets the same as all others and looks for its own part by itself, see `browser_ledger`. That is how light wallets
//! work in Zcash. Nothing is left out to make it shorter, so whoever comes for the first time has a lot to read when the
//! ledger is long.

use accountant::Accountant;
use balance_tree::BalanceTree;
use bincode::serialize;
use chart::{Candles, Chart, Since};
use coin_card::CoinCard;
use coin_finder;
use entry::Entry;
use home::Invitation;
use market_card::{MarketCard, Quote};
use proof::Sure;
use serde::Serialize;
use serde_json;
use signature::PublicKey;
use spelled;
use std::cell::RefCell;
use std::collections::HashMap;
use std::result::Result;
use trades::TradeLog;

/// So many coins are in one answer.
pub const COINS: usize = 100;

/// It remembers its answers until the next turn is settled, up to so many bytes. Everybody looks at the same few coins.
const MOST_REMEMBERED: usize = 8 * 1024 * 1024;

/// So many bytes of the ledger are in one answer, and a bit more if a turn is long.
const MOST_WRITTEN: usize = 128 * 1024;

/// So many accounts are in one answer. If there are more, whoever asks has to say more about which ones.
const MOST_ACCOUNTS: usize = 1_000;

/// And so much they can say: half a byte with each digit. Somebody who says more only gives themselves away.
const MOST_DIGITS: usize = 2;

const NOTE: &str = "this is a test network, and its money is worth nothing";

/// Why there is no answer.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Problem {
    /// There is no such thing.
    Missing(String),
    /// Nobody could answer this question.
    Senseless(String),
}

/// What time it is, and what the network is like.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Now {
    pub network: String,
    /// The turn that it is by the clock of this machine. It is missing before the first one.
    pub turn: Option<u64>,
    /// The last turn that is settled. It is missing before there is one.
    pub up_to_turn: Option<u64>,
    /// When turn 0 started, in milliseconds since 1970, and how long each turn takes.
    pub first_turn_at_ms: u64,
    pub turn_ms: u64,
    /// The version of the rules that count now.
    pub rules: u32,
    /// What a small payment costs now. Something bigger costs a few times that.
    pub fee_in_threads: String,
    /// How much test money somebody gets who asks for it. It is missing where nobody gives any.
    pub gift_in_threads: Option<String>,
    pub note: &'static str,
}

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Coins {
    pub network: String,
    pub up_to_turn: Option<u64>,
    pub note: &'static str,
    /// Missing if these are the last ones.
    pub ask_next_from_number: Option<u64>,
    /// Those that have a market, in the order in which they were made.
    pub coins: Vec<Quote>,
}

/// A machine that has a say.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Voter {
    pub key: String,
    pub stake_in_threads: String,
    /// Is this the one that answers?
    pub is_this_one: bool,
}

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Machines {
    pub network: String,
    pub up_to_turn: Option<u64>,
    /// Those with more at stake lead and vote more. The addresses aren't in here.
    pub machines: Vec<Voter>,
}

/// The opening of the network, which its name is a hash of.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Opening {
    pub network: String,
    pub opening: String,
}

/// What was written down in some turns, each thing as bytes in hex.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Written {
    pub network: String,
    pub up_to_turn: u64,
    pub ask_next_from_turn: u64,
    pub events: Vec<String>,
    /// In which turns they were written: the number of the turn, and how many there are in it. A turn with nothing in it isn't here.
    pub turns: Vec<(u64, usize)>,
    /// The votes for the ledger that ends here. They are missing if there is more to ask for.
    pub votes: Option<Vec<String>>,
}

/// Accounts next to each other, in the order of their keys, and what they are hashed with on the way to the root.
#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Neighbours {
    pub accounts: Vec<String>,
    pub path: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq, Eq, Clone)]
pub struct Accounts {
    pub network: String,
    pub up_to_turn: u64,
    /// Then there are none in here, and somebody has to ask with one more digit.
    pub too_many: bool,
    pub groups: Vec<Neighbours>,
    pub votes: Vec<String>,
}

/// All events that were settled, one after the other. The machine has these too, but then it would have work with everybody
/// who asks.
#[derive(Default)]
struct WrittenDown {
    bytes: Vec<u8>,
    /// Where each event ends, and how many there were when each turn was over.
    ends: Vec<usize>,
    turns: Vec<usize>,
}

pub struct Shelf {
    invitation: Invitation,
    /// The key of the machine that this stands next to.
    own: PublicKey,
    books: Accountant,
    log: TradeLog,
    /// In which turn each coin was made.
    made_in: Vec<u64>,
    turns: u64,
    written: WrittenDown,
    /// The newest turn that it has the votes for.
    sure: Option<Sure>,
    remembered: RefCell<HashMap<String, String>>,
}

impl WrittenDown {
    fn add(&mut self, entry: &Entry) {
        for event in &entry.events {
            self.bytes.extend(serialize(event).unwrap());
            self.ends.push(self.bytes.len());
        }
        self.turns.push(self.ends.len());
    }

    fn end_of(&self, event: usize) -> usize {
        event.checked_sub(1).map_or(0, |before| self.ends[before])
    }

    /// The events from this turn on and before `end`, how many of them are in which turn, and the turn after the last of them.
    fn from(&self, turn: usize, end: usize) -> (Vec<String>, Vec<(u64, usize)>, usize) {
        let before = |turn: usize| turn.checked_sub(1).map_or(0, |last| self.turns[last]);
        let (first, mut next) = (before(turn), turn);
        while next < end && (next == turn || self.end_of(before(next)) - self.end_of(first) < MOST_WRITTEN) {
            next += 1;
        }
        let events = (first..before(next)).map(|event| hex(&self.bytes[self.end_of(event)..self.ends[event]]));
        let counts = (turn..next).map(|turn| (turn as u64, before(turn + 1) - before(turn))).filter(|(_, count)| *count > 0);
        (events.collect(), counts.collect(), next)
    }
}

fn hex(bytes: &[u8]) -> String {
    let digit = |half: u8| b"0123456789abcdef"[half as usize] as char;
    bytes.iter().flat_map(|byte| vec![digit(byte >> 4), digit(byte & 15)]).collect()
}

fn all_in_hex<T: Serialize>(items: &[T]) -> Vec<String> {
    items.iter().map(|item| hex(&serialize(item).unwrap())).collect()
}

fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("this is only text and numbers")
}

fn number(text: &str) -> Result<u64, Problem> {
    // Only digits. A plus in front would be read too.
    let is_plain = text.bytes().all(|byte| byte.is_ascii_digit());
    text.parse().ok().filter(|_| is_plain).ok_or(Problem::Senseless("a number belongs at the end of this".to_string()))
}

impl Shelf {
    /// None if the opening of this network breaks the rules.
    pub fn new(invitation: Invitation, own: PublicKey) -> Option<Self> {
        let books = Accountant::replay(&invitation.network.opening, &invitation.network.seed, None).ok()?;
        let log = TradeLog::new(&invitation.network.opening[1]);
        Some(Shelf { invitation, own, books, log, made_in: vec![], turns: 0, written: WrittenDown::default(), sure: None,
            remembered: RefCell::default() })
    }

    /// How many turns it has read.
    pub fn turns(&self) -> u64 {
        self.turns
    }

    /// The next turn that is settled. False if it can't be right.
    pub fn read(&mut self, entry: &Entry) -> bool {
        if self.books.accept_entry(entry).is_err() {
            return false;
        }
        self.log.read(entry);
        self.written.add(entry);
        self.made_in.resize(self.books.coins.made().len(), self.turns);
        self.turns += 1;
        self.remembered.borrow_mut().clear();
        true
    }

    /// The machine has votes for this turn, and can prove what everybody has then. It only counts if that is the newest one here.
    pub fn trust(&mut self, sure: Sure) {
        let is_new = self.sure.as_ref().map_or(true, |known| known.turns < sure.turns);
        if is_new && sure.turns == self.turns {
            self.sure = Some(sure);
            self.remembered.borrow_mut().clear();
        }
    }

    fn sure(&self) -> Result<&Sure, Problem> {
        let problem = "this machine has no votes to show yet. ask again in a moment";
        self.sure.as_ref().filter(|sure| sure.turns > 0).ok_or(Problem::Missing(problem.to_string()))
    }

    /// What was written down from this turn on, as far as there are votes for it.
    fn written(&self, turn: u64) -> Result<Written, Problem> {
        let sure = self.sure()?;
        if turn > sure.turns {
            return Err(Problem::Missing(format!("this machine only knows the turns up to {}", sure.turns - 1)));
        }
        let (events, turns, next) = self.written.from(turn as usize, sure.turns as usize);
        let next = next as u64;
        let votes = Some(all_in_hex(&sure.votes)).filter(|_| next == sure.turns);
        Ok(Written { network: self.network(), up_to_turn: sure.turns - 1, ask_next_from_turn: next, events, turns, votes })
    }

    /// Everybody whose key starts like this. It says nothing about which of them somebody wants to know about.
    fn accounts(&self, start: &str, tree: fn(&Sure) -> &BalanceTree) -> Result<Accounts, Problem> {
        let digits: Option<Vec<u8>> = start.bytes().map(|letter| match letter {
            b'0'..=b'9' => Some(letter - b'0'),
            b'a'..=b'f' => Some(letter - b'a' + 10),
            _ => None,
        }).collect();
        let digits = digits.filter(|digits| digits.len() <= MOST_DIGITS).ok_or_else(|| {
            Problem::Senseless("say only the first one or two digits of a key here, or nothing at all. nobody has to know \
                which one you mean".to_string())
        })?;
        let sure = self.sure()?;
        // Nobody can say more than two digits, so then it is as long as it has to be.
        let most = if digits.len() < MOST_DIGITS { MOST_ACCOUNTS } else { usize::max_value() };
        let groups = tree(sure).groups(&digits, most);
        let too_many = groups.is_none();
        let groups = groups.unwrap_or_default().iter().map(|group| {
            Neighbours { accounts: all_in_hex(&group.accounts), path: all_in_hex(&group.path) }
        }).collect();
        Ok(Accounts { network: self.network(), up_to_turn: sure.turns - 1, too_many, groups, votes: all_in_hex(&sure.votes) })
    }

    fn network(&self) -> String {
        spelled::network(&self.invitation.name())
    }

    fn up_to_turn(&self) -> Option<u64> {
        self.turns.checked_sub(1)
    }

    /// What is at this path, as JSON.
    pub fn answer(&self, path: &str) -> Result<String, Problem> {
        if let Some(answer) = self.remembered.borrow().get(path) {
            return Ok(answer.clone());
        }
        let answer = self.look_up(path)?;
        // The clock doesn't wait for the next turn to be settled.
        if path != "/turn" {
            let mut remembered = self.remembered.borrow_mut();
            let size: usize = remembered.iter().map(|(path, answer)| path.len() + answer.len()).sum();
            if size + path.len() + answer.len() <= MOST_REMEMBERED {
                remembered.insert(path.to_string(), answer.clone());
            }
        }
        Ok(answer)
    }

    fn look_up(&self, path: &str) -> Result<String, Problem> {
        let parts: Vec<&str> = path.split('/').skip(1).collect();
        match parts[..] {
            ["turn"] => Ok(json(&self.now())),
            ["network"] => Ok(json(&Opening { network: self.network(), opening: hex(&self.invitation.to_bytes()) })),
            ["turns", from] => Ok(json(&self.written(number(from)?)?)),
            ["accounts", start] => Ok(json(&self.accounts(start, |sure| &sure.balances)?)),
            ["holdings", start] => Ok(json(&self.accounts(start, |sure| &sure.holdings)?)),
            ["machines"] => Ok(json(&self.machines())),
            ["coins", from] => Ok(json(&self.coins(number(from)?))),
            ["coin", coin] => self.coin(coin),
            ["candles", coin, turns] => {
                let turns = number(turns)?;
                self.chart(coin, |coin, chart| Candles::new(coin, chart, turns, &self.invitation).map(|candles| json(&candles)))
            }
            ["prices", coin, turn] => {
                let turn = number(turn)?;
                self.chart(coin, |coin, chart| Some(json(&Since::new(coin, chart, turn, &self.invitation))))
            }
            _ => Err(Problem::Missing("nothing is here. what this door answers is at /".to_string())),
        }
    }

    pub fn now(&self) -> Now {
        Now {
            network: self.network(),
            turn: self.invitation.clock().turn(),
            up_to_turn: self.up_to_turn(),
            first_turn_at_ms: self.invitation.started_at(),
            turn_ms: self.invitation.turn_length(),
            rules: self.books.version(),
            fee_in_threads: self.books.price().to_string(),
            gift_in_threads: self.invitation.gift.map(|gift| gift.to_string()),
            note: NOTE,
        }
    }

    pub fn machines(&self) -> Machines {
        let mut voters: Vec<(PublicKey, i64)> = self.books.voters().into_iter().filter(|(_, stake)| *stake > 0).collect();
        // Always in the same order.
        voters.sort();
        let machines = voters.into_iter().map(|(key, stake)| {
            Voter { key: spelled::open(&key), stake_in_threads: stake.to_string(), is_this_one: key == self.own }
        }).collect();
        Machines { network: self.network(), up_to_turn: self.up_to_turn(), machines }
    }

    /// The coins from this number on.
    pub fn coins(&self, from: u64) -> Coins {
        let book = &self.books.coins;
        let first = (from.saturating_sub(1) as usize).min(book.made().len());
        let mut coins = vec![];
        let mut ask_next_from_number = None;
        for coin in &book.made()[first..] {
            if let Some(market) = book.markets().get(&coin.id) {
                if coins.len() == COINS {
                    ask_next_from_number = Some(coin.number);
                    break;
                }
                let rounds = self.log.of(&coin.id);
                coins.push(Quote::new(coin, book, MarketCard::new(market, coin.supply, self.turns, rounds), rounds));
            }
        }
        Coins { network: self.network(), up_to_turn: self.up_to_turn(), note: NOTE, ask_next_from_number, coins }
    }

    fn coin(&self, text: &str) -> Result<String, Problem> {
        let book = &self.books.coins;
        let coin = coin_finder::pick(book, text).map_err(Problem::Missing)?;
        let made_in = self.made_in[coin.number as usize - 1];
        let card = CoinCard::of_rounds(coin, book, made_in, self.log.of(&coin.id), self.turns, &self.invitation.name());
        card.map(|card| json(&card)).ok_or(Problem::Missing("this coin isn't in the ledger".to_string()))
    }

    fn chart<F>(&self, text: &str, show: F) -> Result<String, Problem>
    where
        F: Fn(&::user_coin::MadeCoin, &Chart) -> Option<String>,
    {
        let book = &self.books.coins;
        let coin = coin_finder::pick(book, text).map_err(Problem::Missing)?;
        let chart = Chart::of_rounds(coin, book, self.log.of(&coin.id), self.turns);
        let chart = chart.ok_or(Problem::Missing("this coin has no market".to_string()))?;
        show(coin, &chart).ok_or(Problem::Senseless("a candle has at least one turn".to_string()))
    }
}
