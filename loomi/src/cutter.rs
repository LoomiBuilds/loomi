//! The `cutter` crate makes a machine cut in line, to try what it gets for that at a `market`. It is only there for
//! trying. The program `machine` doesn't use it.
//!
//! Whoever has a turn decides what is written in it, and in which order. Nobody can prove that a machine left something
//! out, because it may never have heard of it. So the rules can't forbid it, and it has to be worth nothing.
//!
//! Where each trade has its own price, it is worth a lot. The machine sees that somebody wants to buy, buys right before
//! them, and sells right after them for the price that they pushed up. On Ethereum this is called a sandwich, and there are
//! programs that do nothing else. `Elsewhere` is that way of trading, to compare with.

use event::Event;
use home::Home;
use machine::Machine;
use node::{Node, PAUSE};
use plan::Plan;
use pool::{Order, Side, FIRST_THREADS, POOL_PART};
use price::period_in;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use stamp::Stamps;
use std::io::Result;
use std::thread::sleep;
use transaction::Transaction;
use user_coin::{CoinAction, CoinId};

/// Before the machine takes its turn: put these at the front of its line, and throw those out. The others still have them,
/// so whoever has the next turn writes them down.
pub fn cut_in_line(machine: &mut Machine, first: &[Event], leave_out: &[Event]) {
    let line = machine.line();
    leave_out.iter().for_each(|event| line.remove(&event.seal()));
    line.push_front(first);
}

/// A pool where each trade has its own price, the way that Uniswap made known (2018) and that most places use, as far as I
/// know. It starts like ours, and as much of each trade stays in it.
pub struct Elsewhere {
    pub threads: u128,
    pub coins: u128,
}

impl Elsewhere {
    pub fn new(supply: u64) -> Self {
        Elsewhere { threads: u128::from(FIRST_THREADS), coins: u128::from(supply) }
    }

    /// Whoever comes next gets this. Threads times coins stays the same, apart from the part that is left here.
    pub fn trade(&mut self, order: &Order) -> u64 {
        let brings = u128::from(order.brings);
        let without_part = |threads: u128| threads * u128::from(1_000 - POOL_PART) / 1_000;
        let gets = match order.side {
            Side::Buy => {
                let counts = without_part(brings);
                let gets = counts * self.coins / (self.threads + counts);
                self.threads += brings;
                self.coins -= gets;
                gets
            }
            Side::Sell => {
                let gets = without_part(brings * self.threads / (self.coins + brings));
                self.coins += brings;
                self.threads -= gets;
                gets
            }
        };
        gets as u64
    }
}
