//! The `cutter` crate makes a machine cut in line, to try what it gets for that at a `market`. It is only there for
//! trying. The program `machine` doesn't use it.
//!
//! Whoever has a turn decides what is written in it, and in which order. Nobody can prove that a machine left something
//! out, because it may never have heard of it. So the rules can't forbid it, and it has to be worth nothing.
//!
//! Where each trade has its own price, it is worth a lot. The machine sees that somebody wants to buy, buys right before
//! them, and sells right after them for the price that they pushed up. On Ethereum this is called a sandwich, and there are
//! programs that do nothing else. `one_after_another` is that way of trading, to compare with.

use event::Event;
use machine::Machine;
use pool::{Order, Pool};

/// Before the machine takes its turn: put these at the front of its line, and throw those out. The others still have them,
/// so whoever has the next turn writes them down.
pub fn cut_in_line(machine: &mut Machine, first: &[Event], leave_out: &[Event]) {
    let line = machine.line();
    leave_out.iter().for_each(|event| line.remove(&event.seal()));
    line.push_front(first);
}

/// Settle these the way it is mostly done elsewhere: each one alone, in the order in which they are written. The formula
/// is the same, so all that differs is that there isn't one price for all.
pub fn one_after_another(pool: &mut Pool, orders: &[Order]) -> Vec<Option<u64>> {
    orders.iter().map(|order| pool.settle(&[*order]).gets[0]).collect()
}
