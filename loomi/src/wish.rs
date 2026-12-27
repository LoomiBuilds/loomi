//! The `wish` crate is how somebody asks for test money without saying who they are.
//!
//! Usually the one who pays makes the new coin, and needs an address for that. Here the one who asks makes
//! it: a one-time address out of their own hidden one, the secret that hides the amount, and the note with
//! which they find it later. All that whoever gives the money gets is that finished coin. They know what is
//! in it, because it is always the same amount, but not whose it is. They can't spend it either.
//!
//! Test money is free, so something has to keep one person from taking all of it. A list of who got some
//! would do it, and that is what nobody should have. So each wish costs work: a number has to be found that
//! makes a hash begin with many zeros, and nobody can find one faster than by trying. That is how Hashcash
//! kept away spam (Adam Back, 1997). Bitcoin's miners do the same. The work is for this one coin, so it is
//! of no use for another, and nobody can take over somebody else's.
//!
//! What this can't hide: whoever hears a wish sees which coin it is about. So they can find the payment for
//! it in the ledger, and know that this coin was a gift. They don't learn who has it. Somebody with more computers
//! gets more gifts, see `tap` for how many at most.

use bincode::serialize;
use coin_note::CoinNote;
use commitment::{Blinding, Commitment};
use curve25519_dalek::scalar::Scalar;
use hash::{hash, Hash};
use hidden_payment::Coin;
use one_time_address::Address;
use stamp::Stamps;

/// So many zeros have to be at the start of the hash. That is a quarter of a million tries, and takes an
/// ordinary computer about a second or less.
pub const LEAST_WORK: u32 = 18;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Wish {
    /// A `stamp`. It says for which network this is, and when it runs out.
    pub last_id: Hash,
    pub(crate) note: CoinNote,
    pub tokens: u64,
    /// The secret that hides the amount. It is needed to pay into this coin. It doesn't open it for spending.
    blinding: [u8; 32],
    /// What was found by trying.
    number: u64,
}

impl Wish {
    /// Ask for this much, to be paid to the owner of this address. The address isn't in the wish. None if
    /// it isn't a real one. It has no work in it yet, see `dig`.
    pub fn new(address: &Address, tokens: u64, last_id: Hash) -> Option<Self> {
        let (coin, note) = CoinNote::new(address, tokens)?;
        Some(Wish { last_id, note, tokens, blinding: coin.blinding.0.to_bytes(), number: 0 })
    }

    /// Try so many more numbers, and keep the best one. Whoever goes on for longer gets their gift earlier.
    pub fn dig(&mut self, tries: u64) {
        let start = self.start();
        let mut best = (work_of(&start, self.number), self.number);
        // The next ones after the best were tried already if this isn't the first time, so go far away.
        let from = u64::from_le_bytes(first_bytes(&Blinding::random().0.to_bytes()));
        for number in (0..tries).map(|i| from.wrapping_add(i)) {
            let work = work_of(&start, number);
            if work > best.0 {
                best = (work, number);
            }
        }
        self.number = best.1;
    }

    /// Dig until there is so much work in it.
    pub fn dig_until(&mut self, work: u32) {
        while self.work() < work {
            self.dig(10_000);
        }
    }

    /// The same for every copy of it. With more work in it, it is another one.
    pub fn seal(&self) -> Vec<u8> {
        hash(&serialize(self).unwrap()).to_vec()
    }

    /// How many zeros the hash begins with. Each one more takes twice as long to find.
    pub fn work(&self) -> u32 {
        work_of(&self.start(), self.number)
    }

    /// Everything but the number.
    fn start(&self) -> Hash {
        hash(&serialize(&("loomi wish", self.last_id, &self.note, self.tokens, self.blinding)).unwrap())
    }

    /// The coin that it is about, for whoever pays into it. None if there can't be one like that.
    pub(crate) fn coin(&self) -> Option<Coin> {
        let blinding: Option<Scalar> = Scalar::from_canonical_bytes(self.blinding).into();
        blinding.map(|blinding| Coin { tokens: self.tokens, blinding: Blinding(blinding), key: None })
    }

    /// The same as everyone sees it in the ledger.
    pub fn commitment(&self) -> Option<Commitment> {
        self.coin().map(|coin| coin.commitment())
    }

    /// Is this for the network with these stamps, still in time, and did somebody work for it? Every machine
    /// can tell, so nobody has to pass on junk. The work comes first, because it is the quickest to check.
    pub fn is_good(&self, stamps: &Stamps, now: u64) -> bool {
        self.work() >= LEAST_WORK
            && stamps.is_in_time(&self.last_id, now)
            && self.note.to.is_valid()
            && self.coin().is_some()
    }
}

fn work_of(start: &Hash, number: u64) -> u32 {
    let mut bytes = [0; 40];
    bytes[..32].copy_from_slice(start);
    bytes[32..].copy_from_slice(&number.to_le_bytes());
    let zeros = hash(&bytes);
    let whole = zeros.iter().take_while(|byte| **byte == 0).count();
    whole as u32 * 8 + zeros.get(whole).map_or(0, |byte| byte.leading_zeros())
}

fn first_bytes(bytes: &[u8]) -> [u8; 8] {
    let mut first = [0; 8];
    first.copy_from_slice(&bytes[..8]);
    first
}
