//! The `waiting` crate is the line that events stand in until a machine writes them down. First
//! come, first served.
//!
//! The same event comes in from many sides, so it has to be quick to see that one is here
//! already, and to take one out of the middle once somebody else has written it. Every event gets
//! a number, and an index says which numbers belong to a seal. So nobody has to walk past the
//! whole line. Bitcoin's nodes call this place the mempool, and look things up in it by hash too.
//!
//! The line can only get so long. When it is full, whoever has the most in it makes room for
//! someone who has less, by losing what they put in last. Nobody can tell who made a private
//! payment, so those can't be shared out like that. Instead, half of the line is theirs: they
//! can always have that much, and open payments can always have the other half. That keeps
//! the two apart, but one person can still fill up the private half for all others.

use event::Event;
use signature::PublicKey;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Default)]
pub struct Waiting {
    /// The lowest number is first in line.
    events: BTreeMap<i64, Event>,
    /// Which numbers have this `Event::seal`. That is nearly always one. But a seal can be just a
    /// signature, so two events that differ could share it, and then both are kept.
    places: HashMap<Vec<u8>, Vec<i64>>,
    /// The places of everyone who signed something. None stands for all who didn't say who
    /// they are.
    owners: HashMap<Option<PublicKey>, BTreeSet<i64>>,
    /// How much each of them has here, the most last. The nameless ones aren't in this.
    counts: BTreeSet<(usize, PublicKey)>,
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

    /// Do the same if the line is shorter than `limit`, or if somebody has to make room. True
    /// if the event is in line now. Only for events that were checked, or anyone could take room
    /// in somebody else's name.
    pub fn push_within(&mut self, event: Event, limit: usize) -> bool {
        if self.contains(&event) {
            return true;
        }
        while self.len() >= limit {
            match self.who_makes_room(&event.signer(), limit) {
                Some(place) => self.take(place),
                None => return false,
            };
        }
        self.push(event);
        true
    }

    /// Which event has to go if `newcomer` wants to get into a full line? None if it is the
    /// newcomer who has to stay out.
    fn who_makes_room(&self, newcomer: &Option<PublicKey>, limit: usize) -> Option<i64> {
        let count = |owner| self.owners.get(owner).map_or(0, |places| places.len());
        let hidden = count(&None);
        let half = limit / 2;
        let loser = match *newcomer {
            None if hidden >= half => return None,
            Some(_) if hidden > half => None,
            _ => {
                let &(most, biggest) = self.counts.iter().next_back()?;
                if newcomer.is_some() && most <= count(newcomer) + 1 {
                    return None;
                }
                Some(biggest)
            }
        };
        self.owners.get(&loser)?.iter().next_back().cloned()
    }

    /// Take out everything that `is_hopeless`.
    pub fn drop_hopeless<F: Fn(&Event) -> bool>(&mut self, is_hopeless: F) {
        let hopeless = self.events.iter().filter(|(_, event)| is_hopeless(event));
        let places: Vec<i64> = hopeless.map(|(place, _)| *place).collect();
        for place in places {
            self.take(place);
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
            if let Some(event) = self.events.remove(&place) {
                self.count(&event, place, false);
            }
        }
    }

    /// Keep track of who has what, when this comes in or goes out.
    fn count(&mut self, event: &Event, place: i64, comes_in: bool) {
        let signer = event.signer();
        let places = self.owners.entry(signer).or_default();
        let before = places.len();
        if comes_in {
            places.insert(place);
        } else {
            places.remove(&place);
        }
        let after = places.len();
        if after == 0 {
            self.owners.remove(&signer);
        }
        if let Some(signer) = signer {
            self.counts.remove(&(before, signer));
            if after > 0 {
                self.counts.insert((after, signer));
            }
        }
    }

    fn insert(&mut self, place: i64, event: Event) {
        self.count(&event, place, true);
        self.places.entry(event.seal()).or_insert_with(Vec::new).push(place);
        self.events.insert(place, event);
    }

    fn take(&mut self, place: i64) -> Option<Event> {
        let event = self.events.remove(&place)?;
        self.count(&event, place, false);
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
