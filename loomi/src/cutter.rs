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

/// For so many turns it waits for the order that it left out. If that doesn't come, it goes out again without it.
const WAITS: u64 = 10;

/// A machine gets nothing for the last few coins if they are worth less than a thread. It gives up on them after so many tries.
const MOST_SALES: usize = 20;

/// It plans to buy in this turn of its own, because of what somebody wants in the next one.
struct Plot {
    turn: u64,
    /// The last entry of the history when it made this plan. With another one it has to think again.
    after: Hash,
    coin: CoinId,
    mine: Event,
    theirs: Event,
    order: Order,
    squeeze: Squeeze,
    /// The threads it had before.
    had: i64,
}

/// What somebody else brings to a market, if this is an order to buy.
fn order_of(event: &Event) -> Option<(CoinId, Order)> {
    match *event {
        Event::Transaction(ref tr) => match tr.plan {
            Plan::Coin(CoinAction::MarketBuy { coin, least, .. }) => {
                Some((coin, Order { side: Side::Buy, brings: tr.tokens.max(0) as u64, least }))
            }
            _ => None,
        },
        _ => None,
    }
}

/// In which turn was this written down? It only looks at the newest ones.
fn turn_of(machine: &Machine, event: &Event) -> Option<u64> {
    let newest = machine.history().iter().enumerate().rev().take(100);
    newest.filter(|(_, entry)| entry.events.contains(event)).map(|(i, _)| (i as u64).saturating_sub(2)).next()
}

/// Whoever squeezes orders, with the key that has the money for it.
struct Squeezer<'a> {
    key: &'a KeyPair,
    me: PublicKey,
    stamps: Stamps,
    fee: u64,
    plot: Option<Plot>,
    /// The orders that it looked at already and that weren't worth it.
    left_alone: HashSet<Vec<u8>>,
}

impl<'a> Squeezer<'a> {
    fn trade(&self, coin: CoinId, order: Order, last: u64, now: u64) -> Event {
        Event::Transaction(Transaction::new_trade(self.key, coin, order, last, self.stamps.make(now)))
    }

    /// If this machine has the next turn, see who wants to buy, and whether it is worth it to leave them out and buy first.
    /// Everybody else has that order as well, so whoever writes the turn after that puts it in there.
    fn look_ahead(&mut self, machine: &mut Machine, now: u64) -> Vec<String> {
        let (next, owner) = (now + 1, self.key.pubkey());
        if self.plot.as_ref().map_or(false, |plot| plot.turn <= now) {
            // That turn is here, and it can't change its mind any more.
            return vec![];
        }
        let after = match machine.history().last() {
            Some(entry) if machine.leader(next) == self.me => entry.id,
            _ => return vec![],
        };
        if self.plot.as_ref().map_or(false, |plot| (plot.turn, plot.after) == (next, after)) {
            // An order that is left out can come in again, from somebody else.
            self.cut(machine);
            return vec![];
        }
        let old = self.plot.take();
        let mut orders: Vec<Event> = machine.line().iter().filter(|event| buys(event).map_or(false, |(_, who)| who != owner))
            .cloned().collect();
        if let Some(old) = old {
            machine.line().remove(&old.mine.seal());
            if !orders.contains(&old.theirs) && turn_of(machine, &old.theirs).is_none() {
                orders.push(old.theirs);
            }
        }
        let had = machine.balance(&owner);
        // It has to be able to pay for getting out again.
        let has = (had.max(0) as u64).saturating_sub(self.fee * WAITS * 2);
        let mut said = vec![];
        let mut best: Option<Plot> = None;
        for theirs in orders {
            let (coin, order) = match order_of(&theirs) {
                Some(order) => order,
                None => continue,
            };
            let pool = match machine.coins().markets().get(&coin) {
                Some(market) if market.is_quick() => *market.pool(),
                _ => continue,
            };
            let squeeze = squeeze_with(&pool, &order, has, self.fee);
            if squeeze.gains == 0 {
                if self.left_alone.insert(theirs.seal()) {
                    said.push(format!("an order for {} came by, and cheating on it would earn nothing", threads(order.brings)));
                }
            } else if best.as_ref().map_or(true, |best| squeeze.gains > best.squeeze.gains) {
                let mine = self.trade(coin, Order { side: Side::Buy, brings: squeeze.brings, least: 1 }, next, next);
                best = Some(Plot { turn: next, after, coin, mine, theirs, order, squeeze, had });
            }
        }
        self.plot = best;
        self.cut(machine);
        said
    }

    /// Its own order goes in front, and all others for this coin have to wait.
    fn cut(&self, machine: &mut Machine) {
        if let Some(ref plot) = self.plot {
            let is_theirs = |event: &&Event| **event != plot.mine && order_of(event).map_or(false, |(coin, _)| coin == plot.coin);
            let others: Vec<Event> = machine.line().iter().filter(is_theirs).cloned().collect();
            if !others.is_empty() || machine.line().first() != Some(&plot.mine) {
                cut_in_line(machine, &[plot.mine.clone()], &others);
            }
        }
    }

    /// Its turn is over. Wait for the order that it left out, and sell again after that, one part in each turn.
    fn get_out(&self, node: &Node, plot: &Plot, now: &Fn() -> u64) -> String {
        let wait_for = |event: &Event, last: u64| loop {
            let turn = node.look(|machine| turn_of(machine, event));
            if turn.is_some() || now() > last {
                return turn;
            }
            sleep(PAUSE);
        };
        let what = format!("somebody's order for {}", threads(plot.order.brings));
        let bought = match wait_for(&plot.mine, plot.turn + WAITS) {
            Some(turn) => turn,
            None => return format!("it wanted to buy in front of {}, and was too late", what),
        };
        let theirs = wait_for(&plot.theirs, bought + WAITS);
        let owner = self.key.pubkey();
        let coins = || node.look(|machine| machine.coins().balance(&plot.coin, &owner));
        let mut parts = plot.squeeze.parts;
        for _ in 0..MOST_SALES {
            let left = coins();
            if left == 0 {
                break;
            }
            let order = Order { side: Side::Sell, brings: (left + parts - 1) / parts, least: 1 };
            let last = now() + 60;
            let sale = self.trade(plot.coin, order, last, now());
            node.submit(sale.clone());
            wait_for(&sale, last);
            parts = (parts - 1).max(1);
        }
        let more = node.look(|machine| machine.balance(&owner)) - plot.had;
        let theirs = theirs.map_or("never came".to_string(), |turn| format!("came in turn {}", turn));
        format!("it bought for {} in turn {}, in front of {}, which {}. then it sold all of that again. now it has {} {} than \
            before", threads(plot.squeeze.brings), bought, what, theirs, threads(more.abs()), if more < 0 { "less" } else { "more" })
    }
}

/// Switch this machine on, and earn from the orders of others wherever that brings more than its own fees. The `key` has the
/// money for that. It says what it did with each order, and goes on until the program ends or something breaks.
pub fn squeeze_orders<F: FnMut(String)>(home: &Home, key: &KeyPair, mut tell: F) -> Result<()> {
    let (invitation, me) = (home.invitation()?, home.card().key);
    let (network, clock) = (&invitation.network, invitation.clock());
    let opening = network.opening.get(1);
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), opening.map_or(1, period_in));
    // An order is an ordinary payment, so it costs one step.
    let fee = opening.map_or(0, price_in);
    let node = home.start(false, &mut tell)?;
    let now = || clock.turn().unwrap_or(0);
    let mut squeezer = Squeezer { key, me, stamps, fee, plot: None, left_alone: HashSet::new() };
    while node.is_running() {
        sleep(PAUSE);
        node.meddle(|machine| squeezer.look_ahead(machine, now())).into_iter().for_each(&mut tell);
        if squeezer.plot.as_ref().map_or(false, |plot| plot.turn < now()) {
            let done = squeezer.plot.take().map(|plot| squeezer.get_out(&node, &plot, &now));
            done.into_iter().for_each(&mut tell);
        }
    }
    Ok(())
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
