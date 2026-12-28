//! The `squeeze` crate works out how much a machine that cheats could earn from an order at a `market`.
//!
//! All orders in one turn have one price, so being first in a turn is worth nothing. But a machine that sees an order and
//! has the next turn can leave it out, buy in that turn, let the order make the coin dearer in the one after, and sell
//! then. On Ethereum this is called a sandwich. Nobody can prove that it was done, so no rule can forbid it.
//!
//! What an owner can do is say how much less than the price they saw is still fine. If the machine moves the price
//! further than that, the order isn't settled at all, and there is nobody to earn from. So this tries many sizes, on a copy
//! of the pool, and says what the best one brings.
//!
//! It takes the side of the machine. It counts as if nobody else trades in between, as if the machine can sell in
//! up to ten turns, and as if it also made the coin and has a part of each trade back. It leaves out the fees for its
//! orders. It doesn't cover everything: a machine that has two turns in a row can buy in both, and earn a bit more than
//! this. The limit of the owner holds there as well.

use market::MAKER_PART;
use pool::{Order, Pool, Side};
use std::cmp::Reverse;

/// In so many turns it can get out again. Selling all in one turn pushes the price back down against itself. But what each
/// part brings is rounded down to whole threads, so with little to sell, fewer parts are better. It tries all of these.
const PARTS: [u64; 6] = [1, 2, 3, 4, 6, 10];

/// How many sizes to try, and then again close to the best one.
const TRIES: u64 = 60;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Squeeze {
    /// What the machine brings to the market before the order comes: threads if that one buys, and coins if it sells.
    pub brings: u64,
    /// In so many turns it goes back out again.
    pub parts: u64,
    /// So many threads are left for it in the end.
    pub gains: u64,
}

/// Who cheats, and what that costs them.
struct Cheat {
    /// The most that they can bring.
    has: u64,
    /// The part of each trade that comes back to them, in thousandths.
    maker_part: u64,
    /// For each of their own orders.
    fee: u64,
}

/// The best that a machine can do that has one turn before this order. The pool is how it was when the order was signed.
pub fn squeeze(pool: &Pool, order: &Order) -> Squeeze {
    best(pool, order, &Cheat { has: u64::max_value(), maker_part: MAKER_PART, fee: 0 })
}

/// The same for a machine that didn't make the coin, brings no more than it `has`, and pays a `fee` for each of its
/// orders. That is what a real one would go by, see `cutter`.
pub fn squeeze_with(pool: &Pool, order: &Order, has: u64, fee: u64) -> Squeeze {
    best(pool, order, &Cheat { has, maker_part: 0, fee })
}

fn best(pool: &Pool, order: &Order, cheat: &Cheat) -> Squeeze {
    let mut best = Squeeze { brings: 0, parts: 0, gains: 0 };
    // More than this never pays, or nobody has it: it would move the price to several times what it was, or a part of that.
    let (threads, coins) = pool.price();
    let most = match order.side {
        Side::Buy => order.brings.saturating_mul(4).max(threads),
        Side::Sell => coins,
    }.min(cheat.has);
    // The more it brings, the less the order gets. Find where that is too little.
    let (mut fine, mut too_much) = (0, most.saturating_add(1));
    while too_much - fine > 1 {
        let middle = fine + (too_much - fine) / 2;
        match is_settled_after(pool, order, middle) {
            true => fine = middle,
            false => too_much = middle,
        }
    }
    let mut from = 0;
    let mut to = fine;
    for _ in 0..2 {
        let step = ((to - from) / TRIES).max(1);
        let mut brings = from;
        while brings <= to {
            let (parts, gains) = gains(pool, order, brings, cheat);
            if gains > best.gains {
                best = Squeeze { brings, parts, gains };
            }
            brings += step;
        }
        from = best.brings.saturating_sub(step);
        to = best.brings.saturating_add(step).min(fine);
    }
    best
}

fn first(pool: &mut Pool, order: Order) -> u64 {
    pool.settle(&[order]).gets[0].unwrap_or(0)
}

fn is_settled_after(pool: &Pool, order: &Order, brings: u64) -> bool {
    let mut pool = *pool;
    first(&mut pool, Order { side: order.side, brings, least: 1 });
    first(&mut pool, *order) > 0
}

/// In how many parts a machine should go out again that brings so much, one turn before this order, and the threads that are
/// left for it then.
fn gains(pool: &Pool, order: &Order, brings: u64, cheat: &Cheat) -> (u64, u64) {
    let ((threads, coins), mut pool) = (pool.price(), *pool);
    let got = first(&mut pool, Order { side: order.side, brings, least: 1 });
    if got == 0 || first(&mut pool, *order) == 0 {
        return (0, 0);
    }
    let other = if order.side == Side::Buy { Side::Sell } else { Side::Buy };
    let (gains, parts) = PARTS.iter().map(|parts| {
        let mut pool = pool;
        let back: u64 = (0..*parts).map(|i| {
            let part = got / parts + (i < got % parts) as u64;
            first(&mut pool, Order { side: other, brings: part, least: 1 })
        }).sum();
        let more = i128::from(back) - i128::from(brings);
        let (left, traded) = match order.side {
            Side::Buy => (more, brings + back),
            Side::Sell => (more * i128::from(threads) / i128::from(coins), got * 2),
        };
        let fees = i128::from(cheat.fee * (1 + parts));
        (left + i128::from(traded * cheat.maker_part / 1_000) - fees, Reverse(*parts))
    }).max().unwrap_or((0, Reverse(0)));
    (parts.0, gains.max(0) as u64)
}
