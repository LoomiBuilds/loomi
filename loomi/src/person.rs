//! The `person` crate finds the events in the history that are about one person.
//!
//! Being named in an event is the easy part. When somebody buys what this person offered, or
//! signs for money that was set aside for them, the event only names the earlier transaction.
//! So this remembers which of those were about them.
//!
//! It can't find everything. The clock can let a waiting payment through without naming anybody,
//! and only the payment itself is found then. Hidden payments don't say who they are for, and
//! that is the point of them.

use event::Event;
use plan::{Condition, Payment, Plan};
use program::{Op, Value};
use signature::{PublicKey, Signature};
use std::collections::HashSet;
use user_coin::CoinAction;

pub struct Follower {
    person: PublicKey,
    /// The transactions that were about this person.
    known: HashSet<Signature>,
}

impl Follower {
    pub fn new(person: PublicKey) -> Self {
        Follower {
            person,
            known: HashSet::new(),
        }
    }

    /// Show it every event, in order. `paid` is everyone whom a program paid because of it.
    pub fn is_about(&mut self, event: &Event, paid: &[PublicKey]) -> bool {
        let is_about = self.names(event) || paid.contains(&self.person)
            || earlier(event).map_or(false, |sig| self.known.contains(&sig));
        if let (true, &Event::Transaction(ref tr)) = (is_about, event) {
            self.known.insert(tr.sig);
        }
        is_about
    }

    fn names(&self, event: &Event) -> bool {
        match *event {
            Event::Transaction(ref tr) => tr.from == self.person || self.is_in(&tr.plan),
            Event::Signature { from, .. } | Event::Timestamp { from, .. } => from == self.person,
            Event::HiddenDeposit(ref deposit) => deposit.from == self.person,
            Event::HiddenWithdrawal(ref withdrawal) => withdrawal.to == self.person,
            Event::HiddenPayment { .. } | Event::AddressedPayment { .. } => false,
            Event::Price(_) | Event::Period(_) | Event::Rules(_) => false,
            Event::FirstStakes { ref stakes, .. } => {
                stakes.iter().any(|(owner, _)| *owner == self.person)
            }
            Event::Here(ref vote) => vote.voter == self.person,
            Event::Ready(ref ready) => ready.voter == self.person,
            Event::Caught { ref stories, by } => {
                stories.liar() == self.person || by == self.person
            }
            Event::RingPayment { ref payment, .. } => {
                payment.payout.as_ref().map_or(false, |payout| payout.to == self.person)
            }
        }
    }

    fn is_in(&self, plan: &Plan) -> bool {
        match *plan {
            Plan::Pay(ref payment) => self.gets(payment),
            Plan::After(ref condition, ref payment) => self.is_in_way(condition, payment),
            Plan::Race(ref a, ref b) => self.is_in_way(&a.0, &a.1) || self.is_in_way(&b.0, &b.1),
            Plan::Both {
                ref signers,
                ref payment,
                ref otherwise,
            } => {
                signers.0 == self.person || signers.1 == self.person || self.gets(payment)
                    || self.is_in_way(&otherwise.0, &otherwise.1)
            }
            Plan::Coin(CoinAction::Send { to, .. }) => to == self.person,
            Plan::Coin(_) | Plan::Stake(_) => false,
            Plan::Program(ref action) => {
                let input = action.as_call().map_or(&[][..], |(_, _, input)| input);
                let code = action.code().unwrap_or(&[]);
                input.contains(&Value::Person(self.person))
                    || code.contains(&Op::Push(Value::Person(self.person)))
            }
        }
    }

    fn is_in_way(&self, condition: &Condition, payment: &Payment) -> bool {
        self.gets(payment) || *condition == Condition::Signature(self.person)
    }

    fn gets(&self, payment: &Payment) -> bool {
        payment.to == self.person
    }
}

/// The transaction that this event goes on with, if it is about one.
fn earlier(event: &Event) -> Option<Signature> {
    match *event {
        Event::Signature { tx_sig, .. } => Some(tx_sig),
        Event::Transaction(ref tr) => match tr.plan {
            Plan::Coin(CoinAction::Buy { offer }) | Plan::Coin(CoinAction::Withdraw { offer }) => {
                Some(offer)
            }
            _ => None,
        },
        _ => None,
    }
}
