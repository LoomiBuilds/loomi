//! The `coin_record` crate remembers which hidden coins exist and which are already spent.
//!
//! A hidden payment can prove that it adds up, but not that its coins are real or still
//! there. Bitcoin's nodes keep a set of unspent coins for that (Satoshi Nakamoto, 2008),
//! and Confidential Transactions and Mimblewimble do the same with hidden ones.
//!
//! Spent coins stay in the record, so it only grows. A `RingPayment` doesn't say which coin it
//! uses, and then nobody can cross that coin out. What it leaves is a key image, and those are
//! kept here too, as Monero does. A coin with an address always leaves the same one, also when it
//! is spent openly, so it works only once.
//!
//! The sender of a coin knows its secret, so the secret alone can't be what makes someone the
//! owner. A coin that came with a note is recorded with its one-time address, and only a
//! signature from that address can spend it. A coin without an address, like one from a
//! deposit, can be spent by whoever knows its secret.
//!
//! The accountant adds coins here when public money is hidden, and moves them when it
//! processes a hidden payment.

use addressed_payment::AddressedPayment;
use bincode::serialize;
use checked::Memory;
use coin_ring::Member;
use commitment::Commitment;
use hash::{hash, Hash};
use hidden_payment::{all_different, HiddenPayment};
use hidden_withdrawal::HiddenWithdrawal;
use one_time_address::OneTimeAddress;
use rayon::prelude::*;
use ring_payment::RingPayment;
use ring_signature::KeyImage;
use std::collections::{HashMap, HashSet};
use std::mem;
use std::result;
use waiting::Backing;

#[derive(Debug, PartialEq, Eq)]
pub enum CoinError {
    UnknownCoin,
    AlreadySpent,
    AlreadyCreated,
    InvalidPayment,
    NotSignedByOwner,
}

pub type Result<T> = result::Result<T, CoinError>;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct State {
    /// The address that has to sign for the coin, if it has one.
    owner: Option<OneTimeAddress>,
    /// True once a payment named it. A coin that was spent in a ring isn't known to be spent.
    is_spent: bool,
}

impl State {
    fn new(owner: Option<OneTimeAddress>) -> Self {
        State {
            owner,
            is_spent: false,
        }
    }
}

pub struct CoinRecord {
    coins: HashMap<[u8; 32], State>,
    /// The marks of all the coins with an address that were ever spent.
    images: HashSet<KeyImage>,
    /// The payments whose ring signatures were good. Nothing in the record depends on it, it
    /// only saves time.
    rings: Memory,
}

/// A payment, what it was made for, and the coins in its rings with their addresses.
type Signed<'a> = (&'a RingPayment, &'a [u8], Vec<Vec<Member>>);

fn signed_id(signed: &Signed) -> Hash {
    hash(&serialize(signed).unwrap())
}

impl CoinRecord {
    /// Start with coins that are taken on trust, the way the mint's first deposit is.
    /// Nothing here checks what they are worth.
    pub fn new(coins: &[Commitment]) -> Self {
        CoinRecord {
            coins: coins
                .iter()
                .map(|coin| (coin.0, State::new(None)))
                .collect(),
            images: HashSet::new(),
            rings: Memory::default(),
        }
    }

    /// Is the coin here, and has no payment named it yet? Nobody can tell whether it was the
    /// one that was really spent in some ring.
    pub fn is_unspent(&self, coin: &Commitment) -> bool {
        self.coins.get(&coin.0).map_or(false, |state| !state.is_spent)
    }

    /// Was this coin ever here, spent or not?
    pub(crate) fn contains(&self, coin: &Commitment) -> bool {
        self.coins.contains_key(&coin.0)
    }

    /// The coin that a payment uses up, for its place in line. None if one of its coins is spent.
    /// If there are several, the first one stands for all. This doesn't look at the signatures of
    /// coins with an address, so someone who sent a coin can still get in its new owner's way.
    pub(crate) fn backing(&self, payment: &HiddenPayment) -> Option<Backing> {
        let first = payment.inputs.first()?;
        if payment.inputs.iter().any(|coin| self.contains(coin) && !self.is_unspent(coin)) {
            return None;
        }
        let is_here = payment.inputs.iter().all(|coin| self.contains(coin));
        Some(Backing::once("coin", &first.0, is_here))
    }

    /// The same for a payment that doesn't say which coins it uses. Its mark stands for the coin.
    /// Anyone can make up a ring from coins that aren't theirs, so it only counts if the
    /// signatures were already found to be good.
    pub(crate) fn backing_of_ring(&self, payment: &RingPayment, message: &[u8]) -> Option<Backing> {
        let first = payment.images().next()?;
        if payment.images().any(|image| self.images.contains(&image)) {
            return None;
        }
        let members = self.ring_members(payment);
        let is_signed = members.map_or(false, |members| {
            self.rings.knows(&signed_id(&(payment, message, members)))
        });
        Some(Backing::once("mark", &first, is_signed))
    }

    /// These coins with their addresses, to make a ring from. None if one isn't here, or has no
    /// address. Coins that were spent openly are allowed, since that can happen at any moment.
    pub fn members(&self, coins: &[Commitment]) -> Option<Vec<Member>> {
        coins.iter().map(|coin| Some((self.coins.get(&coin.0)?.owner?, *coin))).collect()
    }

    /// Could one of these be used without showing which one it is? A coin that isn't here doesn't count.
    pub(crate) fn could_hide(&self, coins: &[Commitment]) -> bool {
        coins.iter().any(|coin| self.coins.get(&coin.0).map_or(false, |state| state.owner.is_some()))
    }

    /// Add a coin that has been paid for. The caller checks what it is worth.
    pub fn add(&mut self, coin: &Commitment) -> Result<()> {
        self.add_for(coin, None)
    }

    /// The same for a coin that has an address, if there is one.
    pub fn add_for(&mut self, coin: &Commitment, owner: Option<OneTimeAddress>) -> Result<()> {
        if self.coins.contains_key(&coin.0) {
            return Err(CoinError::AlreadyCreated);
        }
        self.coins.insert(coin.0, State::new(owner));
        Ok(())
    }

    /// Check a payment, then mark its old coins as spent and add the new ones. There is no
    /// place for a signature in it, so it can't spend a coin that has an address.
    pub fn process_payment(&mut self, payment: &HiddenPayment, message: &[u8]) -> Result<()> {
        self.process(payment, 0, message, |_, owner| owner.is_none())
    }

    /// Every check comes before the first change, so a refused payment leaves no trace.
    /// `may_spend` is asked about each input, by its position and the address it belongs to.
    fn process<F>(
        &mut self,
        payment: &HiddenPayment,
        public: u64,
        message: &[u8],
        may_spend: F,
    ) -> Result<()>
    where
        F: Fn(usize, &Option<OneTimeAddress>) -> bool,
    {
        for (i, input) in payment.inputs.iter().enumerate() {
            match self.coins.get(&input.0) {
                Some(state) if state.is_spent => return Err(CoinError::AlreadySpent),
                Some(state) => {
                    if !may_spend(i, &state.owner) {
                        return Err(CoinError::NotSignedByOwner);
                    }
                }
                None => return Err(CoinError::UnknownCoin),
            }
        }

        let created = self.new_coins(payment)?;

        // The proofs are the slow part, so they come after the lookups.
        if !payment.verify_with_public(public, message) {
            return Err(CoinError::InvalidPayment);
        }

        for input in &payment.inputs {
            self.coins.get_mut(&input.0).expect("it was looked up before").is_spent = true;
        }
        for coin in &created {
            self.coins.insert(coin.0, State::new(None));
        }
        Ok(())
    }

    /// A coin that was ever here can't be created again, even after it was spent. Otherwise the
    /// old payment that spent it would work a second time.
    fn new_coins(&self, payment: &HiddenPayment) -> Result<Vec<Commitment>> {
        let created: Vec<_> = payment.outputs.iter().map(|output| output.amount).collect();
        if !all_different(&created) || created.iter().any(|coin| self.coins.contains_key(&coin.0)) {
            return Err(CoinError::AlreadyCreated);
        }
        Ok(created)
    }

    /// Take a payment that doesn't say which coins it uses. Its `verify` has to have returned
    /// true. Here come the marks and the rings, which need the coins. As before, the slow part
    /// comes last, and a refused payment leaves no trace.
    pub(crate) fn process_ring_payment(
        &mut self,
        payment: &RingPayment,
        message: &[u8],
    ) -> Result<()> {
        let members = self.ring_members(payment).ok_or(CoinError::UnknownCoin)?;
        if payment.images().any(|image| self.images.contains(&image)) {
            return Err(CoinError::AlreadySpent);
        }
        self.new_coins(&payment.hidden.payment)?;
        if !self.are_signed(&[(payment, message, members)])[0] {
            return Err(CoinError::NotSignedByOwner);
        }

        self.images.extend(payment.images());
        self.add_with_owners(&payment.hidden);
        Ok(())
    }

    pub(crate) fn ring_members(&self, payment: &RingPayment) -> Option<Vec<Vec<Member>>> {
        payment.rings.iter().map(|ring| self.members(ring)).collect()
    }

    /// Did the owner of one coin in each ring sign? The answer depends on nothing but the
    /// payment, what it was made for and who owns the coins, so all of that goes into the hash.
    /// On another branch of the history the same coin could have another address.
    fn are_signed(&mut self, payments: &[Signed]) -> Vec<bool> {
        self.rings.check_all(payments, signed_id, |payments| {
            let payments = payments.par_iter();
            payments.map(|(payment, message, members)| {
                payment.verify_rings(members, message)
            }).collect()
        })
    }

    /// Look at the signatures of many payments at once, before any of them moves a coin. The
    /// good ones don't have to be looked at when they do. One that uses coins that aren't here
    /// yet is skipped, and so is one that was spent already.
    pub(crate) fn check_rings(&mut self, payments: &[(&RingPayment, &Hash)]) {
        let ready: Vec<Signed> = payments.iter()
            .filter(|(payment, _)| !payment.images().any(|image| self.images.contains(&image)))
            .filter_map(|(payment, message)| {
                Some((*payment, &message[..], self.ring_members(payment)?))
            })
            .collect();
        self.are_signed(&ready);
    }

    /// How many times it had to look at the ring signatures of a payment.
    pub(crate) fn ring_checks(&self) -> usize {
        self.rings.count()
    }

    /// Take over what another record remembers about signatures, but not its coins.
    pub(crate) fn learn_rings_from(&mut self, other: &mut CoinRecord) {
        self.rings = mem::replace(&mut other.rings, Memory::default());
    }

    fn add_with_owners(&mut self, addressed: &AddressedPayment) {
        for (output, note) in addressed.payment.outputs.iter().zip(&addressed.notes) {
            self.coins.insert(output.amount.0, State::new(Some(note.to)));
        }
    }

    /// Do the same for a payment with notes. They have to be the ones the sender wrote, and
    /// every old coin that has an address needs a signature from it. The new coins are
    /// recorded with the addresses in their notes.
    pub fn process_addressed_payment(
        &mut self,
        addressed: &AddressedPayment,
        message: &[u8],
    ) -> Result<()> {
        self.process_with_public(addressed, 0, message)
    }

    /// Use up the coins in a withdrawal and add the change. The caller pays out the money.
    pub fn process_withdrawal(&mut self, withdrawal: &HiddenWithdrawal) -> Result<()> {
        if withdrawal.tokens == 0 {
            return Err(CoinError::InvalidPayment);
        }
        let message = withdrawal.message();
        self.process_with_public(&withdrawal.payment, withdrawal.tokens, &message)
    }

    fn process_with_public(
        &mut self,
        addressed: &AddressedPayment,
        public: u64,
        message: &[u8],
    ) -> Result<()> {
        let proof_message = addressed
            .proof_message(message)
            .ok_or(CoinError::InvalidPayment)?;
        // Two coins at the same address have the same mark, so only one of them can be spent.
        let mut images = HashSet::new();
        for proof in addressed.images.iter().flatten() {
            if self.images.contains(&proof.image) || !images.insert(proof.image) {
                return Err(CoinError::AlreadySpent);
            }
        }
        let sign_data = addressed.get_sign_data(message);
        self.process(&addressed.payment, public, &proof_message, |i, owner| match *owner {
            Some(ref owner) => addressed.is_signed_by(i, owner, &sign_data),
            None => addressed.signatures[i].is_none() && addressed.images[i].is_none(),
        })?;

        self.images.extend(images);
        self.add_with_owners(addressed);
        Ok(())
    }
}
