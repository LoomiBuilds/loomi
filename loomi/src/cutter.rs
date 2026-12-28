//! The `cutter` crate makes a machine cut in line, to try what it gets for that at a `market`. It is only there for
//! trying. The program `machine` doesn't use it.
//!
//! Whoever has a turn decides what is written in it, and in which order. Nobody can prove that a machine left something
//! out, because it may never have heard of it. So the rules can't forbid it, and it has to be worth nothing.
//!
//! Where each trade has its own price, it is worth a lot. The machine sees that somebody wants to buy, buys right before
//! them, and sells right after them for the price that they pushed up. On Ethereum this is called a sandwich, and there are
//! programs that do nothing else. `Elsewhere` is that way of trading, to compare with.
//!
//! In a market that settles every turn, there is something like that too, over more than one turn: see `squeeze` for how it
//! works, and `squeeze_orders` for a machine that really does it. Nothing there breaks a rule that anybody could check.

use event::Event;
use hash::Hash;
use home::Home;
use machine::Machine;
use node::{Node, PAUSE};
use plan::Plan;
use pool::{Order, Pool, Side, POOL_PART};
use price::{period_in, price_in};
use signature::{KeyPair, KeyPairUtil, PublicKey};
use squeeze::{squeeze_with, Squeeze};
use stamp::Stamps;
use std::collections::HashSet;
use std::io::Result;
use std::thread::sleep;
use threads::threads;
use transaction::Transaction;
use user_coin::{CoinAction, CoinId};

/// Before the machine takes its turn: put these at the front of its line, and throw those out. The others still have them,
/// so whoever has the next turn writes them down.
pub fn cut_in_line(machine: &mut Machine, first: &[Event], leave_out: &[Event]) {
    let line = machine.line();
    leave_out.iter().for_each(|event| line.remove(&event.seal()));
    line.push_front(first);
}

/// How its order was written down.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Cut {
    pub turn: u64,
    pub coin: CoinId,
    /// So many orders of other people came after it in the same turn.
    pub behind: usize,
}

/// Is this an order to buy a coin? Which one, and whose is it?
fn buys(event: &Event) -> Option<(CoinId, PublicKey)> {
    match *event {
        Event::Transaction(ref tr) => match tr.plan {
            Plan::Coin(CoinAction::MarketBuy { coin, .. }) => Some((coin, tr.from)),
            _ => None,
        },
        _ => None,
    }
}

/// Switch this machine on. As soon as it has the next turn and somebody wants to buy a coin, it buys as well, with this
/// `key` and for so many threads, and puts that in front of everybody else. It comes back when that is written down. The
/// machine goes on after that like any other.
pub fn cut_once<F: FnMut(String)>(home: &Home, key: &KeyPair, threads: u64, tell: F) -> Result<(Node, Cut)> {
    let (invitation, me, buyer) = (home.invitation()?, home.card().key, key.pubkey());
    let (network, clock) = (&invitation.network, invitation.clock());
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), network.opening.get(1).map_or(1, period_in));
    let node = home.start(false, tell)?;
    let mut own: Option<(CoinId, Event)> = None;
    loop {
        sleep(PAUSE);
        let now = clock.turn().unwrap_or(0);
        let cut = node.meddle(|machine| {
            if let Some((coin, ref event)) = own {
                let newest = machine.history().iter().enumerate().rev().take(100);
                let place = newest.filter_map(|(i, entry)| {
                    let place = entry.events.iter().position(|other| other == event)?;
                    let behind = entry.events[place + 1..].iter().filter(|event| buys(event).is_some()).count();
                    Some(Cut { turn: (i as u64).saturating_sub(2), coin, behind })
                }).next();
                if place.is_some() {
                    return place;
                }
            }
            if machine.leader(now + 1) != me {
                return None;
            }
            // It sees all orders that wait for somebody to write them down, and who wants to buy.
            let coin = machine.line().iter().filter_map(buys).find(|(_, owner)| *owner != buyer).map(|(coin, _)| coin)?;
            if own.is_none() {
                let order = Order { side: Side::Buy, brings: threads, least: 1 };
                let order = Transaction::new_trade(key, coin, order, now + 1_000, stamps.make(now + 1));
                own = Some((coin, Event::Transaction(order)));
            }
            let event = own.as_ref().map(|(_, event)| event.clone())?;
            if machine.line().first() != Some(&event) {
                cut_in_line(machine, &[event], &[]);
            }
            None
        });
        if let Some(cut) = cut {
            return Ok((node, cut));
        }
    }
}

/// A pool where each trade has its own price, the way that Uniswap made known (2018) and that most places use, as far as I
/// know. It can start like ours, and as much of each trade stays in it.
pub struct Elsewhere {
    pub threads: u128,
    pub coins: u128,
}

impl Elsewhere {
    /// With as much in it as this one has now.
    pub fn like(pool: &Pool) -> Self {
        let (threads, coins) = pool.price();
        Elsewhere { threads: u128::from(threads), coins: u128::from(coins) }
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
