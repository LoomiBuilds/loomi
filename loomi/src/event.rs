//! The `event` crate provides the data structures for log events.

use addressed_payment::AddressedPayment;
use agreement::SignedVote;
use bincode::serialize;
use chrono::prelude::*;
use date;
use hash::{hash, Hash};
use hidden_deposit::HiddenDeposit;
use hidden_payment::{Coin, HiddenPayment};
use hidden_withdrawal::HiddenWithdrawal;
use ring_payment::RingPayment;
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};
use transaction::Transaction;
use two_stories::TwoStories;
use versions::Ready;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum Event {
    Transaction(Transaction),
    Signature {
        from: PublicKey,
        tx_sig: Signature,
        sig: Signature,
    },
    Timestamp {
        from: PublicKey,
        #[serde(with = "date")]
        dt: DateTime<Utc>,
        sig: Signature,
    },
    /// A payment without its amounts. The proofs inside are made for this `last_id`.
    /// They don't show that the coins exist or are unspent.
    HiddenPayment {
        payment: HiddenPayment,
        last_id: Hash,
    },
    /// Public money turned into a hidden coin.
    HiddenDeposit(HiddenDeposit),
    /// A hidden payment with a note for each new coin, so its receiver can find it here.
    AddressedPayment {
        payment: AddressedPayment,
        last_id: Hash,
    },
    /// Hidden coins turned back into public money.
    HiddenWithdrawal(HiddenWithdrawal),
    /// A hidden payment that doesn't say which coins it uses. Whether its rings are right can
    /// only be checked with the ledger.
    RingPayment {
        payment: RingPayment,
        last_id: Hash,
    },
    /// What everything costs in this network. Only the opening can say that. See `fee`.
    Price(u64),
    /// How many turns a period of the `stamp` has in this network. Only for the opening too, after the
    /// price. Without it there are 600.
    Period(u64),
    /// What the first machines put up, and how many tokens there are to earn in each period. Only for the
    /// opening. This money comes on top of what the first person has. See `stake_book`.
    FirstStakes {
        stakes: Vec<(PublicKey, i64)>,
        reward: u64,
    },
    /// A vote that shows that somebody was there in this period.
    Here(SignedVote),
    /// Proof that a machine told two stories, and who gets the reward for showing it.
    Caught {
        stories: TwoStories,
        by: PublicKey,
    },
    /// Which version of the rules a machine knows. See `versions`.
    Ready(Ready),
    /// The version of the rules that this network opens with. Only the opening can say that, after
    /// everything else. Without it, that is the first one.
    Rules(u32),
}

impl Event {
    pub fn new_timestamp(from: &KeyPair, dt: DateTime<Utc>) -> Self {
        let sign_data = serialize(&dt).unwrap();
        let sig = Signature::clone_from_slice(from.sign(&sign_data).as_ref());
        Event::Timestamp {
            from: from.pubkey(),
            dt,
            sig,
        }
    }

    /// Use up the coins in `spent` to make the ones in `created`. None if they don't add up.
    pub fn new_hidden_payment(spent: &[Coin], created: &[Coin], last_id: Hash) -> Option<Self> {
        let payment = HiddenPayment::new(spent, created, &last_id)?;
        Some(Event::HiddenPayment { payment, last_id })
    }

    /// Return the bytes that seal this event into an entry's hash. A signature is enough where
    /// there is one. A hidden payment has none, and the same coins can have many valid proofs,
    /// so hash all of it.
    pub fn seal(&self) -> Vec<u8> {
        match self.get_signature() {
            Some(sig) => sig.to_vec(),
            None => hash(&serialize(self).unwrap()).to_vec(),
        }
    }

    // TODO: Rename this to transaction_signature().
    pub fn get_signature(&self) -> Option<Signature> {
        match *self {
            Event::Transaction(ref tr) => Some(tr.sig),
            Event::Signature { sig, .. } | Event::Timestamp { sig, .. } => Some(sig),
            Event::HiddenPayment { .. } | Event::AddressedPayment { .. } => None,
            Event::HiddenWithdrawal(_) | Event::RingPayment { .. } => None,
            Event::Price(_) | Event::Period(_) | Event::Rules(_) => None,
            Event::HiddenDeposit(ref deposit) => Some(deposit.sig),
            Event::Here(ref vote) => Some(vote.sig),
            Event::Ready(ref ready) => Some(ready.sig),
            Event::FirstStakes { .. } | Event::Caught { .. } => None,
        }
    }

    /// What makes this different from a second one that is the same otherwise. In most networks it is a
    /// `stamp`. None for what doesn't need one.
    pub fn last_id(&self) -> Option<&Hash> {
        match *self {
            Event::Transaction(ref tr) => Some(&tr.last_id),
            Event::Signature { .. } | Event::Timestamp { .. } => None,
            Event::FirstStakes { .. } | Event::Here(_) | Event::Caught { .. } => None,
            Event::Price(_) | Event::Period(_) | Event::Rules(_) => None,
            Event::Ready(ref ready) => Some(&ready.last_id),
            Event::HiddenDeposit(ref deposit) => Some(&deposit.last_id),
            Event::HiddenWithdrawal(ref withdrawal) => Some(&withdrawal.last_id),
            Event::HiddenPayment { ref last_id, .. } => Some(last_id),
            Event::AddressedPayment { ref last_id, .. } => Some(last_id),
            Event::RingPayment { ref last_id, .. } => Some(last_id),
        }
    }

    /// The hidden amounts in here, if there are any new ones. `verify` checks their range proofs,
    /// and `verify_rest` leaves them out.
    pub(crate) fn hidden_payment(&self) -> Option<&HiddenPayment> {
        match *self {
            Event::HiddenPayment { ref payment, .. } => Some(payment),
            Event::AddressedPayment { ref payment, .. } => Some(&payment.payment),
            Event::HiddenWithdrawal(ref withdrawal) => Some(&withdrawal.payment.payment),
            Event::RingPayment { ref payment, .. } => Some(&payment.hidden.payment),
            _ => None,
        }
    }

    /// Check everything but the range proofs of a `hidden_payment`.
    pub(crate) fn verify_rest(&self) -> bool {
        match *self {
            Event::HiddenPayment { ref payment, ref last_id } => payment.verify_rest(0, last_id),
            Event::AddressedPayment { ref payment, ref last_id } => payment.verify_rest(0, last_id),
            Event::HiddenWithdrawal(ref withdrawal) => withdrawal.verify_rest(),
            Event::RingPayment { ref payment, ref last_id } => payment.verify_rest(last_id),
            _ => self.verify(),
        }
    }

    pub fn verify(&self) -> bool {
        match *self {
            Event::Transaction(ref tr) => tr.verify(),
            Event::Signature { from, tx_sig, sig } => sig.verify(&from, &tx_sig),
            Event::Timestamp { from, dt, sig } => sig.verify(&from, &serialize(&dt).unwrap()),
            Event::HiddenPayment {
                ref payment,
                ref last_id,
            } => payment.verify(last_id),
            Event::HiddenDeposit(ref deposit) => deposit.verify(),
            // Whether it is in the right place is up to the accountant.
            Event::Price(_) | Event::Period(_) | Event::Rules(_) | Event::FirstStakes { .. } => true,
            Event::Here(ref vote) => vote.verify(),
            Event::Ready(ref ready) => ready.verify(),
            Event::Caught { ref stories, .. } => stories.verify(),
            Event::HiddenWithdrawal(ref withdrawal) => withdrawal.verify(),
            Event::RingPayment {
                ref payment,
                ref last_id,
            } => payment.verify(last_id),
            Event::AddressedPayment {
                ref payment,
                ref last_id,
            } => payment.verify(last_id),
        }
    }
}