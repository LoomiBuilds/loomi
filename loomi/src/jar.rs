//! The `jar` module is a program written in plain words, like `shop`. It is about the smallest one that is of any
//! use: people put money in, it remembers how much belongs to each, and nobody gets more out than that.
//!
//! Call it with some money and the input 0 to put that in, or with no money and an amount to get that much back.
//! Both at once works too. Everyone sees who has how much in it.

/// What to publish. It fits in one message, and is the same for every jar.
pub fn text() -> &'static str {
    "
    -1  input 0  less  require                     # nobody takes less than nothing out
    caller  0  recall  paid  add  input 0  subtract  store 0
    -1  load 0  less  require                      # or more than they have in here
    caller  0  load 0  remember
    caller  input 0  pay
    "
}
