//! The `stamp` crate says for which network a payment is, and until when.
//!
//! Without the first, somebody who got paid on a test network could hand in the same payment again on
//! another one where the sender has money too. Ethereum had to mend that (EIP-155). Without the second,
//! a payment that got lost could turn up a year later. In Solana a payment names a recent
//! entry of the ledger, which does both. But then everyone can see how far the ledger had come
//! when a wallet last looked, and that can tell wallets apart. Zcash's payments expire at a height,
//! and its wallets should all use the same distance for that reason (ZIP 203).
//!
//! Here the stamp is the `last_id`, which every kind of payment signs already. It has the number of a
//! period of turns, part of a hash that stands for the network, and random bytes, so that two payments
//! that are the same otherwise can be told apart. Everyone who pays in the same period writes the same
//! number, so it says no more than the place in the ledger does. A payment can be written down in
//! its own period and in the next one.
//!
//! The network is its seed and who has a stake in it. With the same seed and other stakes it would
//! be another network, and somebody could open one just to get payments for it.
//!
//! What has no stamp: a clock reading, which is as true in every network, and the approval of somebody
//! else's payment, which names that payment.

use bincode::serialize;
use commitment::random_bytes;
use event::Event;
use hash::{hash, Hash};
use signature::PublicKey;
use std::collections::HashMap;

/// How many turns a period has. With a turn in each second that is ten minutes. So everyone has time
/// for a slow way through the network, and a lost payment is over soon. An opening can say another number.
pub const PERIOD: u64 = 600;

const PERIOD_BYTES: usize = 4;
const NETWORK_BYTES: usize = 16;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Stamps {
    network: [u8; NETWORK_BYTES],
    /// How many turns a period has here.
    period: u64,
}

impl Stamps {
    pub fn new(seed: &Hash, stakes: &HashMap<PublicKey, i64>) -> Self {
        Self::with_period(seed, stakes, PERIOD)
    }

    /// For a network with other periods. Its opening says how long they are.
    pub fn with_period(seed: &Hash, stakes: &HashMap<PublicKey, i64>, period: u64) -> Self {
        // A HashMap has a different order on every machine, so sort.
        let mut stakes: Vec<_> = stakes.iter().filter(|(_, stake)| **stake > 0).collect();
        stakes.sort();
        let all = hash(&serialize(&("loomi stamp", seed, stakes)).unwrap());
        let mut network = [0; NETWORK_BYTES];
        network.copy_from_slice(&all[..NETWORK_BYTES]);
        Stamps { network, period }
    }

    /// A new one for something that is signed in this turn. No two are the same.
    pub fn make(&self, turn: u64) -> Hash {
        let mut random = [0; 32 - PERIOD_BYTES - NETWORK_BYTES];
        random_bytes(&mut random);
        let period = ((turn / self.period) as u32).to_be_bytes();
        Hash::clone_from_slice(&[&period[..], &self.network, &random].concat())
    }

    /// May this be written down in this turn?
    pub fn allows(&self, event: &Event, turn: u64) -> bool {
        let id = match event.last_id() {
            Some(id) => id,
            None => return true,
        };
        self.is_in_time(id, turn)
    }

    /// The same for a stamp on something that isn't written down, such as a `Wish`.
    pub(crate) fn is_in_time(&self, id: &Hash, turn: u64) -> bool {
        let is_ours = id[PERIOD_BYTES..PERIOD_BYTES + NETWORK_BYTES] == self.network;
        is_ours && turn / self.period >= number(id) && turn <= self.last_turn(id)
    }

    /// The last turn in which something with this stamp can be written down.
    pub fn last_turn(&self, id: &Hash) -> u64 {
        (number(id) + 2) * self.period - 1
    }
}

/// The number of the period that is in a stamp.
pub(crate) fn number(id: &Hash) -> u64 {
    id[..PERIOD_BYTES].iter().fold(0, |number, byte| number << 8 | u64::from(*byte))
}

/// The same in a network with ordinary periods.
pub fn last_turn(id: &Hash) -> u64 {
    (number(id) + 2) * PERIOD - 1
}
