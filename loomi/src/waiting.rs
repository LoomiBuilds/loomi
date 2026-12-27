//! The `waiting` crate is the line that events stand in until a machine writes them down. First
//! come, first served.
//!
//! The same event comes in from many sides, so it has to be quick to see that one is here
//! already, and to take one out of the middle once somebody else has written it. Every event gets
//! a number, and an index says which numbers belong to a seal. So nobody has to walk past the
//! whole line. Bitcoin's nodes call this place the mempool, and look things up in it by hash too.
//!
//! The line can't be endless, and it costs nothing to sign a payment without having the money. So
//! when it gets too long, `make_room` looks at what stands behind each event. Those that can be
//! paid with what is there now keep nearly all the room. The others may only be early, like
//! spending money that is still on its way, so a few of them stay. Ethereum's nodes keep two such
//! groups too, as far as I know. In both, whoever has the most in line loses their newest first.
//!
//! What this doesn't stop: someone who really has money can spread it over many accounts. Where
//! nothing costs anything, they can hold a place with each token. Where things have a `fee`, a place
//! takes enough money for that, and it is gone when the event is written. But waiting costs nothing.
//! And a crowd of made-up people can push out someone else whose money hasn't come in yet.

use bincode::serialize;
use event::Event;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// What pays for an event. For open money that is somebody's balance. A hidden coin only pays
/// once, so each one is a purse of its own, and nobody has to know whose it is.
pub(crate) struct Backing {
    purse: Vec<u8>,
    /// What is in the purse now, and what the event takes out of it.
    has: i64,
    cost: i64,
}

impl Backing {
    /// `kind` keeps two sorts of purses apart, even if their owners look the same. Something
    /// that is free counts as one token, so nobody holds more places than they have tokens.
    pub fn new<T: Serialize>(kind: &str, owner: &T, has: i64, cost: i64) -> Self {
        let purse = serialize(&(kind, owner)).unwrap();
        Backing { purse, has, cost: cost.max(1) }
    }

    /// For what can be done once or not at all.
    pub fn once<T: Serialize>(kind: &str, owner: &T, is_possible: bool) -> Self {
        Self::new(kind, owner, is_possible as i64, 1)
    }
}

#[derive(Default)]
pub struct Waiting {
    /// The lowest number is first in line.
    events: BTreeMap<i64, Event>,
    /// Which numbers have this `Event::seal`. That is nearly always one. But a seal can be just a
    /// signature, so two events that differ could share it, and then both are kept.
    places: HashMap<Vec<u8>, Vec<i64>>,
}

impl Waiting {
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn contains(&self, event: &Event) -> bool {
        self.place(event).is_some()
    }

    fn place(&self, event: &Event) -> Option<i64> {
        let places = self.places.get(&event.seal())?;
        places.iter().cloned().find(|place| self.events[place] == *event)
    }

    /// Put an event at the end of the line, unless it is in it already.
    pub fn push(&mut self, event: Event) {
        if !self.contains(&event) {
            let place = self.events.keys().next_back().map_or(0, |last| last + 1);
            self.insert(place, event);
        }
    }

    /// Put these ahead of everyone else, in this order. One that was in line already moves up.
    pub fn push_front(&mut self, events: &[Event]) {
        for event in events.iter().rev() {
            if let Some(place) = self.place(event) {
                self.take(place);
            }
            let place = self.events.keys().next().map_or(0, |first| first - 1);
            self.insert(place, event.clone());
        }
    }

    /// Everything in line that can be paid with what is there now, the first ones first.
    pub(crate) fn payable<'a, F>(&'a self, backing: F) -> impl Iterator<Item = &'a Event>
    where
        F: Fn(&Event) -> Option<Backing> + 'a,
    {
        self.events.values().filter(move |event| backing(event).map_or(false, |paid| paid.has >= paid.cost))
    }

    pub fn first(&self) -> Option<&Event> {
        self.events.values().next()
    }

    pub fn pop(&mut self) -> Option<Event> {
        let place = *self.events.keys().next()?;
        self.take(place)
    }

    /// Take out whatever has this seal, because it was written down.
    pub fn remove(&mut self, seal: &[u8]) {
        for place in self.places.remove(seal).unwrap_or_default() {
            self.events.remove(&place);
        }
    }

    /// Leave no more than `room` events, and among those no more than `unsure` that can't be paid
    /// with what is there now. `backing` says what pays for an event, or None if it can't happen
    /// any more. Everyone who stays keeps their place in line.
    pub(crate) fn make_room<F>(&mut self, room: usize, unsure: usize, backing: F)
    where
        F: Fn(&Event) -> Option<Backing>,
    {
        // How much of each purse is promised to those further ahead, and how many events of each
        // sort it has in line.
        let mut purses: HashMap<Vec<u8>, (i64, [usize; 2])> = HashMap::new();
        let (mut gone, mut sorts) = (vec![], [vec![], vec![]]);
        for (place, event) in &self.events {
            let Backing { purse, has, cost } = match backing(event) {
                Some(backing) => backing,
                None => {
                    gone.push(*place);
                    continue;
                }
            };
            let (promised, counts) = purses.entry(purse).or_insert((0, [0, 0]));
            let is_paid = has - *promised >= cost;
            if is_paid {
                *promised += cost;
            }
            let sort = is_paid as usize;
            sorts[sort].push((counts[sort], *place));
            counts[sort] += 1;
        }
        // The first event of everybody comes before the second one of anybody.
        sorts.iter_mut().for_each(|sort| sort.sort());
        let [early, paid] = sorts;
        let kept = early.len().min(unsure);
        let too_many = early.into_iter().skip(kept).chain(paid.into_iter().skip(room - kept));
        gone.extend(too_many.map(|(_, place)| place));
        for place in gone {
            self.take(place);
        }
    }

    fn insert(&mut self, place: i64, event: Event) {
        self.places.entry(event.seal()).or_insert_with(Vec::new).push(place);
        self.events.insert(place, event);
    }

    fn take(&mut self, place: i64) -> Option<Event> {
        let event = self.events.remove(&place)?;
        let seal = event.seal();
        let is_last = self.places.get_mut(&seal).map_or(false, |places| {
            places.retain(|other| *other != place);
            places.is_empty()
        });
        if is_last {
            self.places.remove(&seal);
        }
        Some(event)
    }
}
