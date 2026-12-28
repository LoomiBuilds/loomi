//! The `threads` crate gives the network's own money its name. This code is called Loom, so what it moves are
//! threads: 1 thread, 100 threads. There is nothing smaller than one.
//!
//! This only changes the words that people read. The ledger still has nothing but the number. Coins that somebody
//! made are something else, and an amount of those never goes through here.

use std::fmt::Display;

/// So much of the network's own money, in words.
pub fn threads<T: Display + PartialEq + From<u8>>(amount: T) -> String {
    let name = if amount == T::from(1) { "thread" } else { "threads" };
    format!("{} {}", amount, name)
}

/// The same, where it is given away or explained to a stranger. It says that this is only for trying things out.
pub fn test_threads(amount: u64) -> String {
    let name = if amount == 1 { "thread" } else { "threads" };
    format!("{} test {}", amount, name)
}

/// The number at the start of such words, however they go on. None if there is none.
pub fn read(text: &str) -> Option<u64> {
    text.split(' ').next()?.parse().ok()
}
