//! The `price` crate says what one step costs at each moment, see `fee`. While the turns are more than
//! half full, it goes up a little, and while they are emptier it falls again, but never below what
//! the opening asks. So a flood makes the next flood more expensive, for as long as it lasts.
//!
//! The idea is Ethereum's (EIP-1559), and so is the most it can change at once, one eighth. There, a
//! payment names the most that it would pay, because the price may be another one when it is written
//! down. That number is different from wallet to wallet, and everyone can see it. Here it isn't
//! needed. The price stays the same for a whole period of the `stamp`, and a payment pays the price of the
//! period that is in its stamp, also when it is written down in the next one. So the price of a payment
//! is known before it is signed, and everyone who pays in the same period pays the same.
//!
//! The price of a period comes from how full the last one but one was. That one is long over
//! when somebody has to know the price, so all machines agree on it. It makes the price slow: a flood
//! has a whole period at the old price before it costs more. And right after a rise, a wallet could
//! still sign for the period before to save an eighth. Mine doesn't, because it would stand out.
//!
//! How full a turn is goes by its bytes, since that is what runs out. A turn that nobody took is empty.

use entry::Entry;
use event::Event;
use hash::Hash;
use machine::MAX_TURN_BYTES;
use packed;
use stamp::{number, PERIOD};

/// One part in this many is the most that the price can change from one period to the next.
const MOST_CHANGE: u128 = 8;

/// What the opening of a history asks for one step. Zero if it says nothing about it.
pub fn price_in(opening: &Entry) -> u64 {
    let mut prices = opening.events.iter().filter_map(|event| match *event {
        Event::Price(price) => Some(price),
        _ => None,
    });
    prices.next().unwrap_or(0)
}

/// How many turns a period has in a history that opens like this.
pub fn period_in(opening: &Entry) -> u64 {
    let mut periods = opening.events.iter().filter_map(|event| match *event {
        Event::Period(period) if period > 0 => Some(period),
        _ => None,
    });
    periods.next().unwrap_or(PERIOD)
}

pub struct Prices {
    /// What the opening asks. If that is zero, everything stays free.
    least: u64,
    period: u64,
    /// The price in each period where it can't change any more.
    fixed: Vec<u64>,
    /// How many turns there were.
    turns: u64,
    /// How many bytes were written since the period began.
    bytes: u64,
}

impl Prices {
    /// `opening` is the entry that says who has all the money.
    pub fn new(opening: &Entry) -> Self {
        let least = price_in(opening);
        // Nothing came before the first two that could change their price.
        Prices { least, period: period_in(opening), fixed: vec![least; 2], turns: 0, bytes: 0 }
    }

    /// The prices at the end of a whole history. It says nothing if that has no opening.
    pub fn of_history(history: &[Entry]) -> Option<Self> {
        let mut prices = Self::new(history.get(1)?);
        history[2..].iter().for_each(|entry| prices.end_turn(entry));
        Some(prices)
    }

    /// How many turns it has seen, which is also the number of the next one.
    pub fn turns(&self) -> u64 {
        self.turns
    }

    pub fn period(&self) -> u64 {
        self.period
    }

    /// Count a turn after its events. Each entry is one, also one that nobody took.
    pub fn end_turn(&mut self, entry: &Entry) {
        if !entry.events.is_empty() && self.least > 0 {
            self.bytes += packed::size(entry).min(MAX_TURN_BYTES) as u64;
        }
        self.turns += 1;
        if self.turns % self.period == 0 {
            let next = self.after(self.last_fixed(), self.bytes);
            self.fixed.push(next);
            self.bytes = 0;
        }
    }

    fn last_fixed(&self) -> u64 {
        self.fixed[self.fixed.len() - 1]
    }

    /// The price that follows on this one, if so many bytes were written in a period.
    fn after(&self, price: u64, bytes: u64) -> u64 {
        let half = self.period as u128 * MAX_TURN_BYTES as u128 / 2;
        let (old, bytes) = (price as u128, bytes as u128);
        // Rounded up, so that a small price can move too.
        let change = |far: u128| (old * far + half * MOST_CHANGE - 1) / (half * MOST_CHANGE);
        let new = if bytes > half {
            old + change(bytes - half)
        } else {
            old - change(half - bytes)
        };
        (new.min(u64::max_value() as u128) as u64).max(self.least)
    }

    /// The price in this turn. If it is so far ahead that the price isn't fixed yet, this is what it
    /// will be if nobody writes anything until then.
    pub fn at(&self, turn: u64) -> u64 {
        self.in_period(turn / self.period)
    }

    fn in_period(&self, period: u64) -> u64 {
        if let Some(price) = self.fixed.get(period as usize) {
            return *price;
        }
        let mut price = self.after(self.last_fixed(), self.bytes);
        // It can't fall any further than to the least, so this ends soon.
        for _ in self.fixed.len() as u64..period {
            if price == self.least {
                break;
            }
            price = self.after(price, 0);
        }
        price
    }

    /// What one step of this event costs. A clock reading or an approval has no stamp, so it pays the
    /// price of the turn that it is written in.
    pub fn of(&self, event: &Event) -> u64 {
        event.last_id().map_or_else(|| self.at(self.turns), |id| self.with_stamp(id))
    }

    pub fn with_stamp(&self, stamp: &Hash) -> u64 {
        self.in_period(number(stamp))
    }

    /// Could the price for this still be another one? Only for somebody who is behind.
    pub(crate) fn is_open_for(&self, event: &Event) -> bool {
        event.last_id().map_or(false, |id| number(id) >= self.fixed.len() as u64)
    }
}
