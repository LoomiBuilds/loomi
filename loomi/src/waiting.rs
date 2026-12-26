//! The `waiting` crate is the line that events stand in until a machine writes them down. First
//! come, first served.
//!
//! The same event comes in from many sides, so it has to be quick to see that one is here
//! already, and to take one out of the middle once somebody else has written it. Every event gets
//! a number, and an index says which numbers belong to a seal. So nobody has to walk past the
//! whole line. Bitcoin's nodes call this place the mempool, and look things up in it by hash too.

use event::Event;
use std::collections::{BTreeMap, HashMap};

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
