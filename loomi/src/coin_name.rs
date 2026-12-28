//! The `coin_name` crate says what somebody may call a coin that they made.
//!
//! A name is there to fool people with, so it has narrow limits. Only plain letters, numbers and single
//! spaces can be in it. The alphabets of the world have many letters that look the same and aren't, and there are
//! letters that nobody can see at all. Internet addresses had that trouble when they got more alphabets. The cost
//! is that most languages can't be written properly in here.
//!
//! A ticker is the short word for the coin, in three to six capital letters. There are no numbers in it, so
//! nobody has to tell a zero from an O.
//!
//! Two coins may have the same name and the same ticker. If the first one owned it, somebody could take every
//! good word on the first day, and the owner of a ticker would look like the real one although nobody checked that.
//! What can't be the same is a coin's number and its id, see `user_coin`. Whoever shows a name to people has to
//! show the number next to it. On Ethereum and Solana, as far as I know, names can be the same too, and
//! only the address of a coin tells it from its copies.
//!
//! There are two words that nobody gets: threads and LOOM, for the network's own money, see `threads`.

use std::result::Result;

/// The shortest and the longest that each may be.
pub const NAME_LETTERS: (usize, usize) = (3, 30);
pub const TICKER_LETTERS: (usize, usize) = (3, 6);

/// What a coin is called. Nothing in the ledger can change it.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct CoinName {
    name: String,
    ticker: String,
}

impl CoinName {
    /// The error says in plain words what is wrong.
    pub fn new(name: &str, ticker: &str) -> Result<Self, String> {
        let coin_name = CoinName { name: name.to_string(), ticker: ticker.to_string() };
        coin_name.check()?;
        if coin_name.sounds_like_looms() {
            return Err("only the network's own money is called LOOM".to_string());
        }
        Ok(coin_name)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn ticker(&self) -> &str {
        &self.ticker
    }

    /// Somebody else may have put this together, so every machine looks at it again.
    pub fn check(&self) -> Result<(), String> {
        let is_long = |text: &str, (least, most): (usize, usize)| text.len() >= least && text.len() <= most;
        let has_only = |good: fn(char) -> bool, text: &str| text.chars().all(good);
        if !has_only(|c| c.is_ascii_alphanumeric() || c == ' ', &self.name) {
            return Err("a coin's name can only have the letters a to z, numbers and spaces in it".to_string());
        }
        if !is_long(&self.name, NAME_LETTERS) {
            return Err(format!("a coin's name has {} to {} letters", NAME_LETTERS.0, NAME_LETTERS.1));
        }
        // Then a space at an end is found too, and two that look like one.
        if self.name.split(' ').any(|word| word.is_empty()) {
            return Err("a coin's name can only have single spaces, and only between words".to_string());
        }
        if !self.name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Err("a coin's name has to start with a letter".to_string());
        }
        if !has_only(|c| c.is_ascii_uppercase(), &self.ticker) || !is_long(&self.ticker, TICKER_LETTERS) {
            return Err(format!("a ticker has {} to {} capital letters, and nothing else",
                TICKER_LETTERS.0, TICKER_LETTERS.1));
        }
        if sounds_like_threads(&self.name) || sounds_like_threads(&self.ticker) {
            return Err("only the network's own money is called threads".to_string());
        }
        Ok(())
    }

    /// Would somebody take this for a million threads? The machines only refuse that since `versions::LOOMS`, so `check` can't
    /// do it. Only the whole word counts, because there are honest words with it inside, such as heirloom.
    pub fn sounds_like_looms(&self) -> bool {
        let is_it = |text: &str| {
            let word = text.to_ascii_lowercase().replace('0', "o");
            word == "loom" || word == "looms"
        };
        is_it(&self.ticker) || is_it(&self.name.replace(' ', "")) || self.name.split(' ').any(is_it)
    }
}

/// Is the word in there, also with spaces between, or with numbers that look like letters? This also refuses a
/// few honest names. It can't find everything that reminds somebody of it.
fn sounds_like_threads(text: &str) -> bool {
    let letters: String = text.chars().filter(|c| *c != ' ').map(|c| match c.to_ascii_lowercase() {
        '3' => 'e',
        '4' => 'a',
        '7' => 't',
        c => c,
    }).collect();
    letters.contains("thread") || letters == "thrd" || letters == "thrds"
}
