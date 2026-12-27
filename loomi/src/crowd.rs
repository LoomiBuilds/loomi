//! The `crowd` crate picks the other coins that a spent coin hides among.
//!
//! People often spend what they got not long ago. If the others were picked evenly from the
//! whole ledger, most of them would be old, and the newest coin in a ring would usually be the
//! real one. That was found out about Monero (Möser and others, 2018), which now picks new coins
//! more often. Here every doubling of the age is equally likely: as many come from the last one
//! to two coins as from the last thirty to sixty. That is a guess. Nobody has measured how people
//! spend on this ledger.
//!
//! What this doesn't help against: a payment that is made a second time with a new crowd, because
//! the first got lost. The real coin is then the one that is in both. So send the same
//! payment again instead. And whoever owns many coins in the ledger knows that those weren't
//! spent, which makes every crowd smaller for them.

use coin_ring::Member;
use commitment::{Blinding, Commitment};
use one_time_address::OneTimeAddress;
use ring_payment::RING_SIZE;

/// All coins that could be the real one in somebody's ring, oldest first.
#[derive(Default)]
pub struct Crowd {
    members: Vec<Member>,
}

impl Crowd {
    /// Add a new coin. One whose address isn't a real point is left out, because no ring with that
    /// in it can be signed. Otherwise anyone could spoil other people's payments with it.
    pub fn add(&mut self, to: &OneTimeAddress, coin: &Commitment) {
        if to.is_valid() {
            self.members.push((*to, *coin));
        }
    }

    /// Take out coins that a payment named. Everyone knows that those are gone.
    pub fn remove(&mut self, coins: &[Commitment]) {
        self.members.retain(|member| !coins.contains(&member.1));
    }

    pub(crate) fn contains(&self, coin: &Commitment) -> bool {
        self.members.iter().any(|member| member.1 == *coin)
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// A ring for this coin. None if it isn't here, or if there aren't enough others.
    pub fn around(&self, coin: &Commitment) -> Option<Vec<Member>> {
        let real = self.members.iter().position(|member| member.1 == *coin)?;
        if self.len() < RING_SIZE {
            return None;
        }
        let mut places = vec![real];
        while places.len() < RING_SIZE {
            let place = self.draw();
            if !places.contains(&place) {
                places.push(place);
            }
        }
        Some(places.into_iter().map(|place| self.members[place]).collect())
    }

    /// Pick a doubling first, and then a coin in it: the last one, the two before that, the
    /// four before those, and so on.
    fn draw(&self) -> usize {
        let doublings = 64 - (self.len() as u64).leading_zeros() as u64;
        loop {
            let first = (1u64 << random_below(doublings)) - 1;
            let age = first + random_below(first + 1);
            // The last doubling may not be full.
            if age < self.len() as u64 {
                return self.len() - 1 - age as usize;
            }
        }
    }
}

/// The remainder favours small numbers a little, but far too little to notice.
pub(crate) fn random_below(end: u64) -> u64 {
    let bytes = Blinding::random().0.to_bytes();
    bytes[..8].iter().fold(0, |number: u64, byte| number << 8 | u64::from(*byte)) % end
}
