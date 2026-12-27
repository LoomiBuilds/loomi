//! The `quiet` crate decides how a payment travels before everyone hears of it.
//!
//! If the machine that somebody hands a payment to told all others at once, they would all know
//! where it came from: whoever says it first. So it goes to one other machine only. That one
//! passes it on to one more, or tells everyone, and picks by chance. Whoever hears it, quietly or
//! not, can't see if it started there or was only passing through. This is Dandelion (Bojja
//! Venkatakrishnan, Fanti and Viswanath, 2017), named after the stem and the seeds.
//!
//! A machine that was handed a payment by a wallet always passes it on, also when it comes back.
//! And nobody writes a payment into a turn of their own while they only know it quietly, because
//! the turn would tell everyone who knew it first.
//!
//! The next one may be switched off, or swallow what it gets. So everyone on the way waits a while,
//! and if nobody told everyone by then, sends it another way once, and then says it aloud. How
//! long they wait is picked by chance, so that it isn't always the first one who runs out.
//!
//! What this doesn't hide: the machine that a wallet uses knows what it was handed, so it is best
//! to run your own. The very next machine on the way is right if it guesses that the one before
//! was the first, and it can't know when it is. With few machines, that happens often. And whoever
//! tells everyone is hardly ever the first, so a clever spy leaves that one out. Several
//! spies who work together see more. What the machines say to each other can be locked, see `wire`.
//! Somebody who can watch all the wires still sees who sends something when, and can guess from that.

//!
//! A `Wish` for test money travels in the same way. Whoever hands out the money hears it from everyone who told
//! all others, and that says nothing about who asked.

use crowd::random_below;
use event::Event;
use std::collections::HashMap;
use wish::Wish;

/// One in this many tells everyone, so a payment goes to about this many machines before. The
/// first version of Dandelion used one in ten, for a network of thousands.
const ONE_IN: u64 = 4;

/// Everyone waits for this many turns at least. Usually all is over long before.
const LEAST_WAIT: u64 = 2;
const MOST_WAIT: u64 = 10;

/// How many payments to remember like this. The ones before still have it if one is refused.
const MAX_HELD: usize = 1_000;

/// What to do with a payment now.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Next {
    /// Give it to one other machine.
    PassOn,
    TellEveryone,
    Nothing,
}

/// What can travel like this.
pub trait Secret: Clone {
    /// The same for every copy, and different for everything else.
    fn seal(&self) -> Vec<u8>;
}

impl Secret for Event {
    fn seal(&self) -> Vec<u8> {
        Event::seal(self)
    }
}

impl Secret for Wish {
    fn seal(&self) -> Vec<u8> {
        Wish::seal(self)
    }
}

struct Held<T> {
    event: T,
    /// Did it come from a wallet, and not from another machine?
    is_first: bool,
    /// The turn in which it stops waiting.
    until: u64,
    is_second_way: bool,
}

/// The payments that this machine heard of quietly, by their `Event::seal`. Or the wishes.
pub struct Quiet<T> {
    held: HashMap<Vec<u8>, Held<T>>,
}

impl<T> Default for Quiet<T> {
    fn default() -> Self {
        Quiet { held: HashMap::new() }
    }
}

impl<T: Secret> Quiet<T> {
    /// Somebody handed this over quietly. It has to be valid, and nobody told everyone yet.
    pub fn hear(&mut self, event: &Event, is_first: bool, now: u64) -> Next {
        let seal = event.seal();
        let known = self.held.get(&seal).map(|held| held.is_first);
        match known {
            // The wallet asks again because it has no proof yet.
            Some(_) if is_first => return Next::Nothing,
            None if self.held.len() >= MAX_HELD => return Next::Nothing,
            _ => {}
        }
        if !is_first && known != Some(true) && random_below(ONE_IN) == 0 {
            self.held.remove(&seal);
            return Next::TellEveryone;
        }
        if known.is_none() {
            let until = now + wait();
            let event = event.clone();
            self.held.insert(seal, Held { event, is_first, until, is_second_way: false });
        }
        Next::PassOn
    }

    /// Everyone knows about this now.
    pub fn forget(&mut self, seal: &[u8]) {
        self.held.remove(seal);
    }

    /// The ones that took too long, and what to do with each.
    pub fn overdue(&mut self, now: u64) -> Vec<(Event, Next)> {
        let mut late = vec![];
        self.held.retain(|_, held| {
            if held.until > now {
                return true;
            }
            let next = if held.is_second_way { Next::TellEveryone } else { Next::PassOn };
            late.push((held.event.clone(), next));
            held.until = now + wait();
            held.is_second_way = true;
            next == Next::PassOn
        });
        late
    }
}

/// After the least, each turn may be the last with the same chance. So how long somebody has
/// waited already says nothing about how much longer it will take.
fn wait() -> u64 {
    (LEAST_WAIT..MOST_WAIT).find(|_| random_below(2) == 0).unwrap_or(MOST_WAIT)
}
