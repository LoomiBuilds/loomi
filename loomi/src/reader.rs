//! The `reader` crate reads the whole ledger of a network for somebody who has no wallet, such as an explorer.
//!
//! It believes no machine: every page has to be voted for, and everything is worked out again from the opening. It has
//! no key and says no address. It also never says what it is looking for, because it always asks for
//! everything. A machine that isn't your own still sees which computer reads the ledger, and when.

use accountant::Accountant;
use entry::Entry;
use home::{Home, Invitation};
use std::io::{Error, ErrorKind, Result};
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;
use versions::{explain_too_new, VERSION};
use visitor::{Visitor, WAIT};

pub struct Reading {
    pub invitation: Invitation,
    /// Everything that is settled, with the opening.
    pub history: Vec<Entry>,
    /// What everyone has after that.
    pub books: Accountant,
}

/// Read all of it. `place` is the folder of your own machine, and then it asks nobody else. Or it is an invitation.
pub fn read(place: &Path, patience: Duration) -> Result<Reading> {
    let (invitation, machines, road) = if place.is_dir() {
        let home = Home::open(place)?;
        (home.invitation()?, vec![home.card().clone()], home.way_in(WAIT)?)
    } else {
        let invitation = Invitation::read(place)?;
        let machines = invitation.machines.clone();
        (invitation, machines, None)
    };
    let addrs: Vec<SocketAddr> = machines.iter().map(|card| card.address).collect();
    let network = invitation.network.clone();
    let mut visitor = Visitor::new(network.stakes(), &addrs)?;
    road.into_iter().for_each(|road| visitor.use_road(road));
    if let Some(last) = network.opening.last() {
        visitor.lock(&last.id, &machines);
    }
    let history = visitor.whole_history(&network.opening, network.hashes_per_turn, patience);
    // With rules that this doesn't know, it could tell something wrong.
    if let Some((_, version)) = visitor.first_beyond(VERSION).filter(|(first, _)| *first <= visitor.turns()) {
        return Err(Error::new(ErrorKind::InvalidData, explain_too_new(version, VERSION)));
    }
    let history = history.ok_or_else(|| {
        Error::new(ErrorKind::TimedOut, "nobody shows the whole ledger. is the machine on?")
    })?;
    let books = Accountant::replay(&history, &network.seed, None).map_err(|err| {
        Error::new(ErrorKind::InvalidData, format!("this ledger breaks the rules ({:?})", err))
    })?;
    Ok(Reading { invitation, history, books })
}
