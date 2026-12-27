//! The `network_file` crate writes down what makes a network that network: how its history opens,
//! who has a stake in it, and how long a turn is. All machines have to start with the same. If
//! two files differ in any of it, their machines belong to two networks, and neither will take a
//! ledger from the other.
//!
//! Everything in here is public. There is no secret key in it, only the public keys of machines
//! and of whoever got the first money. It is JSON, so that people can look at it. Other chains have
//! such a file too, and call it the genesis.

use accountant::AccountingError;
use commitment::random_bytes;
use entry::{create_entry, Entry};
use event::Event;
use hash::{hash, Hash};
use machine::Machine;
use price::price_in;
use serde_json;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use std::collections::HashMap;
use std::fs::{read, OpenOptions};
use std::io::{Error, ErrorKind, Result, Write};
use std::path::Path;
use stake_book::stakes_in;
use stamp::PERIOD;
use transaction::Transaction;
use versions::{explain_too_new, rules_in, VERSION};

/// The least work there is in a turn of a network from `Network::open`. More would make it slower
/// to catch up after a gap or to check a saved ledger, and less would make it easier to write a false history.
const HASHES_PER_TURN: u64 = 1_000;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Network {
    pub seed: Hash,
    pub opening: Vec<Entry>,
    stakes: Vec<(PublicKey, i64)>,
    pub hashes_per_turn: u64,
    /// Does a payment need a `stamp`? The files from before that don't say anything about it.
    #[serde(default)]
    pub is_stamped: bool,
}

impl Network {
    /// Start a new history in which `owner` has all the money there will ever be. Everyone who
    /// gets this file can read how much that is, and whose it is.
    ///
    /// The seed is random, so no two networks have the same history. Each payment has to say which
    /// network it is for, and runs out after a while. See `stamp`.
    pub fn open(owner: &KeyPair, tokens: i64, stakes: &HashMap<PublicKey, i64>) -> Self {
        Self::open_with_price(owner, tokens, stakes, 0)
    }

    /// The same for a network where everything that is written costs a little. See `fee`. If the
    /// price is zero, nothing costs anything.
    pub fn open_with_price(
        owner: &KeyPair,
        tokens: i64,
        stakes: &HashMap<PublicKey, i64>,
        price: u64,
    ) -> Self {
        Self::open_with_period(owner, tokens, stakes, price, PERIOD)
    }

    /// The same with periods of another length. The price can only change from one to the next, and a
    /// payment runs out after two of them. See `price` and `stamp`.
    pub fn open_with_period(
        owner: &KeyPair,
        tokens: i64,
        stakes: &HashMap<PublicKey, i64>,
        price: u64,
        period: u64,
    ) -> Self {
        Self::open_with(owner, tokens, stakes, price, period, None)
    }

    /// The same, but the stakes are money in the ledger. It comes on top of the `tokens`, and
    /// machines share up to `reward` new tokens in each period for being there. See `stake_book`.
    pub fn open_with_stakes(
        owner: &KeyPair,
        tokens: i64,
        stakes: &HashMap<PublicKey, i64>,
        price: u64,
        period: u64,
        reward: u64,
    ) -> Self {
        Self::open_with(owner, tokens, stakes, price, period, Some(reward))
    }

    fn open_with(
        owner: &KeyPair,
        tokens: i64,
        stakes: &HashMap<PublicKey, i64>,
        price: u64,
        period: u64,
        reward: Option<u64>,
    ) -> Self {
        let mut random = [0; 32];
        random_bytes(&mut random);
        let seed = hash(&random);
        // The same two entries that a `Mint` makes, but for a key that somebody has already.
        let first = create_entry(&seed, 0, vec![]);
        let gift = Transaction::new(owner, owner.pubkey(), tokens, seed);
        let mut start = vec![Event::Transaction(gift)];
        if price > 0 {
            start.push(Event::Price(price));
        }
        if (price > 0 || reward.is_some()) && period != PERIOD {
            start.push(Event::Period(period));
        }
        if let Some(reward) = reward {
            let mut stakes: Vec<_> = stakes.iter().map(|(owner, stake)| (*owner, *stake)).collect();
            stakes.sort();
            start.push(Event::FirstStakes { stakes, reward });
        }
        let second = create_entry(&first.id, 0, start);
        let network = Self::new(seed, vec![first, second], stakes, HASHES_PER_TURN);
        Network { is_stamped: true, ..network }
    }

    /// The same network with the rules of this version from its first turn on, usually the newest
    /// `VERSION`. Without this it starts with the first ones, and its machines have to agree on the change
    /// while it runs. It is another network then, so say this before anybody has the file.
    pub fn with_rules(mut self, version: u32) -> Self {
        if let Some(last) = self.opening.pop() {
            let mut events = last.events;
            events.retain(|event| match *event {
                Event::Rules(_) => false,
                _ => true,
            });
            if version > 1 {
                events.push(Event::Rules(version));
            }
            let before = self.opening.last().map_or(self.seed, |entry| entry.id);
            self.opening.push(create_entry(&before, 0, events));
        }
        self
    }

    /// A network that takes payments without a `stamp`, as all of them did at first.
    pub fn new(
        seed: Hash,
        opening: Vec<Entry>,
        stakes: &HashMap<PublicKey, i64>,
        hashes_per_turn: u64,
    ) -> Self {
        let mut stakes: Vec<_> = stakes.iter().map(|(owner, stake)| (*owner, *stake)).collect();
        stakes.sort();
        Network { seed, opening, stakes, hashes_per_turn, is_stamped: false }
    }

    /// What an ordinary payment costs here at least. Zero if everything is free.
    pub fn price(&self) -> u64 {
        self.opening.get(1).map_or(0, price_in)
    }

    pub fn stakes(&self) -> HashMap<PublicKey, i64> {
        self.stakes.iter().cloned().collect()
    }

    /// A machine for this network that knows nothing but the opening.
    pub fn machine(&self, keypair: KeyPair) -> ::std::result::Result<Machine, AccountingError> {
        let (seed, stakes) = (&self.seed, self.stakes());
        let mut machine =
            Machine::new(keypair, &self.opening, seed, &stakes, self.hashes_per_turn)?;
        if self.is_stamped {
            machine.ask_for_stamps();
        }
        Ok(machine)
    }

    pub fn read(path: &Path) -> Result<Self> {
        let wrong = |problem| Error::new(ErrorKind::InvalidData, problem);
        let network: Self = serde_json::from_slice(&read(path)?)
            .map_err(|_| wrong("this file doesn't describe a network"))?;
        network.check()?;
        Ok(network)
    }

    /// These would stop the program later on, with a message that doesn't help anybody.
    pub(crate) fn check(&self) -> Result<()> {
        let wrong = |problem| Err(Error::new(ErrorKind::InvalidData, problem));
        if self.hashes_per_turn == 0 || !self.stakes.iter().any(|(_, stake)| *stake > 0) {
            return wrong("in this network nobody could ever write a turn");
        }
        if self.opening.is_empty() {
            return wrong("this network has no opening");
        }
        // A machine would stop before its first turn, and a wallet would pay by rules that don't count.
        let version = self.opening.get(1).map_or(1, rules_in);
        if version > VERSION {
            return Err(Error::new(ErrorKind::InvalidData, explain_too_new(version, VERSION)));
        }
        // Whoever changed one of the two would have a machine that agrees with nobody.
        if self.opening.get(1).and_then(stakes_in).map_or(false, |found| found.0 != &self.stakes[..]) {
            return wrong("the stakes in this file aren't the ones that the ledger opens with");
        }
        Ok(())
    }

    /// Write it to a new file. If there is one already, this leaves it alone and fails.
    pub fn write(&self, path: &Path) -> Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()
    }
}
