//! The `coin_finder` crate finds a coin by what people say, and says which one it is.
//!
//! Anyone can give a coin the same name and ticker as another one. So a coin is always shown with its number
//! right behind the ticker, such as BOAT-2. That is short enough to say on the phone, and nobody can choose
//! the number. Its id says the same, and nobody can copy that either.
//!
//! What this can't know is which of two coins somebody means, or that the first one is the honest one. So with a
//! ticker alone it only picks a coin while there is no other with that ticker. Otherwise it stops and shows all of them.

use spelled;
use std::result::Result;
use user_coin::{CoinBook, MadeCoin};

/// The short way to say which coin this is: BOAT-2. A coin without a name only has its number.
pub fn label(coin: &MadeCoin) -> String {
    match coin.name {
        Some(ref name) => format!("{}-{}", name.ticker(), coin.number),
        None => coin.number.to_string(),
    }
}

/// The same with the whole name.
pub fn title(coin: &MadeCoin) -> String {
    match coin.name {
        Some(ref name) => format!("{}, {}", label(coin), name.name()),
        None => format!("number {}, without a name", coin.number),
    }
}

/// Every coin that somebody can mean by this, the oldest first, and at least one: a ticker, a ticker with a number,
/// only the number, or an id. The error says in plain words what is wrong.
pub fn find<'a>(book: &'a CoinBook, text: &str) -> Result<Vec<&'a MadeCoin>, String> {
    let text = text.trim();
    if text.starts_with("coin-") {
        let id = spelled::read_coin(text)?;
        return book.about(&id).map(|coin| vec![coin]).ok_or("there is no coin with this id".to_string());
    }
    let mut parts = text.splitn(2, '-');
    let (first, second) = (parts.next().unwrap_or(""), parts.next());
    let (ticker, number) = match second {
        Some(number) => (Some(first.to_uppercase()), Some(number)),
        None if first.starts_with(|c: char| c.is_ascii_digit()) => (None, Some(first)),
        None => (Some(first.to_uppercase()), None),
    };
    let number = match number {
        Some(number) => number,
        None => {
            let ticker = ticker.unwrap_or_default();
            let found = book.with_ticker(&ticker);
            let problem = format!("there is no coin with the ticker {}", ticker);
            return Some(found).filter(|found| !found.is_empty()).ok_or(problem);
        }
    };
    let problem = "say which coin with its ticker, such as BOAT, or with its number too, such as BOAT-2, or \
        with its id";
    let place = number.parse::<usize>().ok().and_then(|number| number.checked_sub(1)).ok_or(problem.to_string())?;
    let coin = book.made().get(place).ok_or(format!("there is no coin with the number {}", number))?;
    // Whoever got one of the two wrong should notice before they send the wrong coin.
    let has_it = |ticker: &String| coin.name.as_ref().map_or(false, |name| name.ticker() == ticker);
    if ticker.as_ref().map_or(false, |ticker| !has_it(ticker)) {
        return Err(format!("{} isn't right. the coin with that number is {}", text, title(coin)));
    }
    Ok(vec![coin])
}

/// The one coin that this means. If there is more than one, the error shows all of them.
pub fn pick<'a>(book: &'a CoinBook, text: &str) -> Result<&'a MadeCoin, String> {
    let found = find(book, text)?;
    if found.len() == 1 {
        return Ok(found[0]);
    }
    let all: Vec<String> = found.iter()
        .map(|coin| format!("{}, made by {}", title(coin), spelled::open(&coin.maker)))
        .collect();
    Err(format!("{} coins have this ticker: {}. say which one, with its number. if you don't know, ask \
        whoever told you about it", found.len(), all.join(", and ")))
}

/// Words that look alike come out the same: BOAT CLUB, B0AT CLUB and boat club. Spaces and capital letters don't
/// count, a number stands for the letter that it looks like, and some letters side by side look like one other. This
/// is the idea of the "skeleton" in Unicode's report on security (UTS #39), for the few letters that a name can
/// have here. It can't know everything that somebody could mix up.
fn looks(words: &str) -> String {
    let letters: String = words.chars().filter(|c| *c != ' ').map(|c| match c.to_ascii_lowercase() {
        '0' => 'o',
        '1' | 'i' => 'l',
        '2' => 'z',
        '3' => 'e',
        '4' => 'a',
        '5' => 's',
        '6' | '9' => 'g',
        '7' => 't',
        '8' => 'b',
        c => c,
    }).collect();
    letters.replace("rn", "m").replace("vv", "w")
}

/// Other coins that somebody could take for this one, because the ticker looks the same, or the name.
pub fn like<'a>(book: &'a CoinBook, coin: &MadeCoin) -> Vec<&'a MadeCoin> {
    let name = match coin.name {
        Some(ref name) => name,
        None => return vec![],
    };
    book.made().iter().filter(|other| other.id != coin.id && other.name.as_ref().map_or(false, |its| {
        looks(its.ticker()) == looks(name.ticker()) || looks(its.name()) == looks(name.name())
    })).collect()
}

/// What to say next to a coin that others look like. None if there are no such ones.
pub fn warn(book: &CoinBook, coin: &MadeCoin) -> Option<String> {
    let like: Vec<String> = like(book, coin).into_iter().map(label).collect();
    if like.is_empty() {
        return None;
    }
    Some(warn_of(&like))
}

/// The same for the labels of some coins that look like it.
pub fn warn_of(like: &[String]) -> String {
    format!("don't mix it up with {}. anyone can use the same words, or some that look the same, and nobody checked \
        who is who", like.join(", "))
}
