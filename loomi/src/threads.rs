//! The `threads` crate gives the network's own money its name. This code is called Loom, so what it moves are
//! threads. There is nothing smaller than one, and a million of them are 1 LOOM. With whole threads only, a coin that costs
//! a little had hardly any prices to choose from, and a small fee was half of a small payment.
//!
//! This only changes the words that people read. The ledger still has nothing but the number of threads. From 0.1 LOOM on,
//! people see looms, and always to the last thread: nothing is rounded. Coins that somebody made are something else, and an
//! amount of those never goes through here.

use std::convert::TryInto;
use std::fmt::Display;

/// So many threads are 1 LOOM.
pub const LOOM: u64 = 1_000_000;

/// From here on, people see looms.
const MANY: i128 = 100_000;

/// The number and its unit. `kind` stands between the two.
fn words(amount: i128, kind: &str) -> String {
    if amount < MANY {
        return format!("{} {}{}", amount, kind, if amount == 1 { "thread" } else { "threads" });
    }
    let loom = i128::from(LOOM);
    let text = format!("{}.{:06}", amount / loom, amount % loom);
    format!("{} {}LOOM", text.trim_end_matches('0').trim_end_matches('.'), kind)
}

/// So much of the network's own money, in words.
pub fn threads<T: Display + TryInto<i128> + Copy>(amount: T) -> String {
    // Only what doesn't fit in there has no other words, and there never is so much.
    amount.try_into().map(|amount| words(amount, "")).unwrap_or_else(|_| format!("{} threads", amount))
}

/// The same, where it is given away or explained to a stranger. It says that this is only for trying things out.
pub fn test_threads(amount: u64) -> String {
    words(amount.into(), "test ")
}

/// How much is at the start of such words, however they go on? None if they don't start with an amount.
pub fn read(text: &str) -> Option<u64> {
    let mut words = text.split(' ');
    let number = words.next()?;
    let unit = words.find(|word| *word != "test").unwrap_or("");
    if unit.starts_with("LOOM") { looms(number) } else { whole(number) }
}

/// An amount that somebody typed: 40 or 40 threads, 2.5 LOOM or 2.5loom. A number alone is threads. If it was looms, then
/// whoever forgot the word pays too little and not too much. None if it is anything else, or can't be told to the last thread.
pub fn typed(text: &str) -> Option<u64> {
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    match &unit.strip_prefix(' ').unwrap_or(unit).to_ascii_lowercase()[..] {
        "loom" | "looms" => looms(number),
        "thread" | "threads" => whole(number),
        "" if unit.is_empty() => whole(number),
        _ => None,
    }
}

/// Put an amount and its unit together if they came as two words, such as 2.5 and LOOM. Everything else stays as it is.
pub fn join_words(words: &[String]) -> Vec<String> {
    let mut joined: Vec<String> = vec![];
    for word in words {
        let is_unit = ["loom", "looms", "thread", "threads"].iter().any(|unit| word.eq_ignore_ascii_case(unit));
        match joined.last_mut() {
            Some(ref mut last) if is_unit && last.starts_with(|c: char| c.is_ascii_digit()) && typed(&format!("{} {}", last, word)).is_some() => {
                last.push(' ');
                last.push_str(word);
            }
            _ => joined.push(word.clone()),
        }
    }
    joined
}

/// Digits and nothing else. Rust would also take a plus.
fn whole(text: &str) -> Option<u64> {
    text.parse().ok().filter(|_| text.chars().all(|c| c.is_ascii_digit()))
}

fn looms(text: &str) -> Option<u64> {
    let (before, after) = match text.split_once('.') {
        Some((before, after)) if !after.is_empty() && after.len() <= 6 => (before, after),
        Some(_) => return None,
        None => (text, "0"),
    };
    whole(before)?.checked_mul(LOOM)?.checked_add(whole(&format!("{:0<6}", after))?)
}
