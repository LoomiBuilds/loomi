//! The `ring_payment` crate provides a hidden payment that doesn't show which coins it uses up.
//!
//! An `AddressedPayment` names its old coins, so anyone can follow a coin from one payment to the
//! next. Here each old coin is one of eight, and a `CoinRing` shows that one of them is the
//! sender's. The payment itself uses up a stand-in with the same amount, and the proofs for that
//! are the ones from before. Together this is what Monero calls RingCT.
//!
//! Nobody knows which coins are gone, so the record can't cross them out. It remembers the mark
//! that each spent coin left behind, and refuses a second one.
//!
//! What still shows: the eight coins, and how many were used. Eight is not much. Someone who
//! knows that a few of the others were spent elsewhere, or that one coin is far newer than the
//! rest, can guess better than one in eight. Which others are picked matters a lot. See `crowd`.

use addressed_payment::AddressedPayment;
use bincode::serialize;
use coin_note::CoinNote;
use coin_ring::{CoinRing, Member};
use commitment::Commitment;
use hidden_payment::{all_different, Coin};
use one_time_address::Address;
use ring_signature::KeyImage;
use signature::PublicKey;
use std::collections::HashSet;

/// It is the same for everyone, because a payment with a ring of its own size would stand out.
pub const RING_SIZE: usize = 8;

/// Money that comes out of hiding. Everyone sees who gets it and how much, but not from whom.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Payout {
    pub to: PublicKey,
    pub tokens: u64,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct RingPayment {
    /// Its old coins are the stand-ins. They are in no record, and nobody has to sign for them.
    pub hidden: AddressedPayment,
    /// For each stand-in the coins that it may stand for.
    pub rings: Vec<Vec<Commitment>>,
    pub proofs: Vec<CoinRing>,
    /// This much is missing from `hidden`, as in a `HiddenWithdrawal`.
    pub payout: Option<Payout>,
    /// This is missing too, and nobody gets it. It has to be what `fee` says.
    pub fee: u64,
}

impl RingPayment {
    /// Use up coins to pay each address its amount. Each coin comes with its ring, and has to be
    /// in there. The order in the ring doesn't matter. None if the amounts don't add up,
    /// a ring has the wrong size, or a coin isn't the owner's copy.
    pub fn new(
        spent: &[(Coin, Vec<Member>)],
        to: &[(Address, u64)],
        message: &[u8],
    ) -> Option<Self> {
        Self::with_payout(spent, to, None, message)
    }

    /// The same, but also pay somebody in public.
    pub fn with_payout(
        spent: &[(Coin, Vec<Member>)],
        to: &[(Address, u64)],
        payout: Option<Payout>,
        message: &[u8],
    ) -> Option<Self> {
        Self::with_fee(spent, to, payout, 0, message)
    }

    /// The same for a network where this costs something. What is spent has to cover the fee too.
    pub fn with_fee(
        spent: &[(Coin, Vec<Member>)],
        to: &[(Address, u64)],
        payout: Option<Payout>,
        fee: u64,
        message: &[u8],
    ) -> Option<Self> {
        let made = to.iter().map(|(address, tokens)| CoinNote::new(address, *tokens));
        let (created, notes): (Vec<_>, Vec<_>) = made.collect::<Option<Vec<_>>>()?.into_iter().unzip();
        Self::with_coins(spent, &created, notes, payout, fee, message)
    }

    /// The same with new coins and notes that were made before, such as by the one who gets them. This
    /// doesn't check that they belong together.
    pub(crate) fn with_coins(
        spent: &[(Coin, Vec<Member>)],
        created: &[Coin],
        notes: Vec<CoinNote>,
        payout: Option<Payout>,
        fee: u64,
        message: &[u8],
    ) -> Option<Self> {
        let stand_ins: Vec<Coin> = spent.iter().map(|(coin, _)| Coin::new(coin.tokens)).collect();
        let public = add_up(&payout, fee)?;
        let hidden_message = hidden_message(&payout, fee, message);
        let hidden = AddressedPayment::build(&stand_ins, created, notes, public, &hidden_message)?;
        // Sorted, so that the place in the ring doesn't tell which one was put in first.
        let mut members: Vec<Vec<Member>> = spent.iter().map(|(_, ring)| ring.clone()).collect();
        members.iter_mut().for_each(|ring| ring.sort_by_key(|member| (member.1).0));

        let mut payment = RingPayment {
            hidden,
            rings: members.iter().map(|ring| ring.iter().map(|m| m.1).collect()).collect(),
            proofs: vec![],
            payout,
            fee,
        };
        let sign_data = payment.get_sign_data(message);
        payment.proofs = spent.iter()
            .zip(&members)
            .zip(&stand_ins)
            .map(|(((coin, _), ring), stand_in)| CoinRing::new(coin, ring, stand_in, &sign_data))
            .collect::<Option<_>>()?;
        Some(payment).filter(|payment| payment.is_well_formed())
    }

    /// Check everything that can be checked without the ledger. The addresses of the old coins are
    /// in there, so the `coin_record` crate checks the rings.
    pub fn verify(&self, message: &[u8]) -> bool {
        let hidden_message = hidden_message(&self.payout, self.fee, message);
        self.is_well_formed() && self.hidden.verify_with_public(self.public(), &hidden_message)
    }

    /// See `HiddenPayment::verify_rest`.
    pub(crate) fn verify_rest(&self, message: &[u8]) -> bool {
        let hidden_message = hidden_message(&self.payout, self.fee, message);
        self.is_well_formed() && self.hidden.verify_rest(self.public(), &hidden_message)
    }

    /// How much isn't hidden any more after this: the payout and the fee.
    pub fn public(&self) -> u64 {
        add_up(&self.payout, self.fee).unwrap_or(u64::max_value())
    }

    fn is_well_formed(&self) -> bool {
        let count = self.hidden.payment.inputs.len();
        let mut images = HashSet::new();
        // Paying out nothing would only add an empty account.
        self.payout.as_ref().map_or(true, |payout| payout.tokens > 0)
            && add_up(&self.payout, self.fee).is_some()
            && count > 0 && self.rings.len() == count && self.proofs.len() == count
            && self.rings.iter().all(|ring| ring.len() == RING_SIZE && all_different(ring))
            && self.proofs.iter().all(|proof| images.insert(proof.image))
            && self.hidden.signatures.iter().all(Option::is_none)
            && self.hidden.images.iter().all(Option::is_none)
    }

    /// Check who signed. `members` are the coins in the rings, with their addresses.
    pub(crate) fn verify_rings(&self, members: &[Vec<Member>], message: &[u8]) -> bool {
        let sign_data = self.get_sign_data(message);
        members.len() == self.proofs.len()
            && self.proofs
                .iter()
                .zip(members)
                .zip(&self.hidden.payment.inputs)
                .all(|((proof, ring), stand_in)| proof.verify(ring, stand_in, &sign_data))
    }

    pub fn images<'a>(&'a self) -> impl Iterator<Item = KeyImage> + 'a {
        self.proofs.iter().map(|proof| proof.image)
    }

    /// Every ring proof covers the whole payment and all the rings.
    fn get_sign_data(&self, message: &[u8]) -> Vec<u8> {
        let hidden = self.hidden.get_sign_data(message);
        serialize(&("loomi ring payment", hidden, &self.rings, &self.payout, self.fee)).unwrap()
    }
}

/// The label keeps the inner payment from being used without its rings, and nobody can send what
/// comes out to someone else.
fn hidden_message(payout: &Option<Payout>, fee: u64, message: &[u8]) -> Vec<u8> {
    serialize(&("loomi payment with rings", payout, fee, message)).unwrap()
}

/// None if it is more than anybody could count.
fn add_up(payout: &Option<Payout>, fee: u64) -> Option<u64> {
    payout.as_ref().map_or(0, |payout| payout.tokens).checked_add(fee)
}
