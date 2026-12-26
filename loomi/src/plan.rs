//! A domain-specific language for payment plans. Users create Plan objects that
//! are given to an interpreter. The interpreter listens for `Witness` events,
//! which it uses to reduce the payment plan. When the plan is reduced to a
//! `Payment`, the payment is executed.

use chrono::prelude::*;
use program_book::ProgramAction;
use signature::PublicKey;
use std::mem;
use user_coin::CoinAction;

pub enum Witness {
    Timestamp(DateTime<Utc>),
    Signature(PublicKey),
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum Condition {
    Timestamp(DateTime<Utc>),
    Signature(PublicKey),
}

impl Condition {
    pub fn is_satisfied(&self, witness: &Witness) -> bool {
        match (self, witness) {
            (&Condition::Signature(ref pubkey), &Witness::Signature(ref from)) => pubkey == from,
            (&Condition::Timestamp(ref dt), &Witness::Timestamp(ref last_time)) => dt <= last_time,
            _ => false,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Payment {
    pub tokens: i64,
    pub to: PublicKey,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum Plan {
    Pay(Payment),
    After(Condition, Payment),
    Race((Condition, Payment), (Condition, Payment)),
    /// Make, send or trade a coin of someone's own. Ordinary tokens only move in a trade.
    Coin(CoinAction),
    /// Pay once both people have signed. If `otherwise` happens first, do that instead.
    Both {
        signers: (PublicKey, PublicKey),
        payment: Payment,
        otherwise: (Condition, Payment),
    },
    /// Do something with a program that lives in the ledger.
    Program(ProgramAction),
}

impl Plan {
    pub fn new_payment(tokens: i64, to: PublicKey) -> Self {
        Plan::Pay(Payment { tokens, to })
    }

    pub fn new_authorized_payment(from: PublicKey, tokens: i64, to: PublicKey) -> Self {
        Plan::After(Condition::Signature(from), Payment { tokens, to })
    }

    pub fn new_future_payment(dt: DateTime<Utc>, tokens: i64, to: PublicKey) -> Self {
        Plan::After(Condition::Timestamp(dt), Payment { tokens, to })
    }

    pub fn new_cancelable_future_payment(
        dt: DateTime<Utc>,
        from: PublicKey,
        tokens: i64,
        to: PublicKey,
    ) -> Self {
        Plan::Race(
            (Condition::Timestamp(dt), Payment { tokens, to }),
            (Condition::Signature(from), Payment { tokens, to: from }),
        )
    }

    /// Hold the tokens until one side lets go: `from` signs to pay `to`, or `to` signs to give
    /// them back. Neither can take them alone. This is a two-party escrow without a referee,
    /// so if both refuse to sign, the tokens stay where they are.
    pub fn new_purchase(from: PublicKey, tokens: i64, to: PublicKey) -> Self {
        Plan::Race(
            (Condition::Signature(from), Payment { tokens, to }),
            (Condition::Signature(to), Payment { tokens, to: from }),
        )
    }

    /// Hold the tokens until both `signers` agree to pay `to`. If they haven't by `dt`, the
    /// tokens go back to `from`. Needing several signatures is the idea behind multisig
    /// wallets, and Solana's early payment plans could wait for two conditions as well. The
    /// way back is there so that one missing person can't lock the tokens up for good.
    pub fn new_joint_payment(
        signers: (PublicKey, PublicKey),
        dt: DateTime<Utc>,
        from: PublicKey,
        tokens: i64,
        to: PublicKey,
    ) -> Self {
        Plan::Both {
            signers,
            payment: Payment { tokens, to },
            otherwise: (Condition::Timestamp(dt), Payment { tokens, to: from }),
        }
    }

    pub fn is_complete(&self) -> bool {
        match *self {
            Plan::Pay(_) | Plan::Coin(_) | Plan::Program(_) => true,
            _ => false,
        }
    }

    /// The tokens that wait in this plan. Whichever way it goes, all of them are paid out.
    pub fn held(&self) -> i64 {
        match *self {
            Plan::Pay(ref payment) | Plan::After(_, ref payment) => payment.tokens,
            Plan::Race((_, ref payment), _) | Plan::Both { ref payment, .. } => payment.tokens,
            Plan::Coin(_) | Plan::Program(_) => 0,
        }
    }

    pub fn verify(&self, spendable_tokens: i64) -> bool {
        match *self {
            Plan::Pay(ref payment) | Plan::After(_, ref payment) => {
                payment.tokens == spendable_tokens
            }
            Plan::Race(ref a, ref b) => {
                a.1.tokens == spendable_tokens && b.1.tokens == spendable_tokens
            }
            // Only buying an offer costs ordinary tokens.
            Plan::Coin(CoinAction::Buy { .. }) => spendable_tokens > 0,
            Plan::Coin(ref action) => spendable_tokens == 0 && action.verify(),
            Plan::Program(ref action) => action.verify(spendable_tokens),
            // One person signing twice is not two people agreeing.
            Plan::Both {
                ref signers,
                ref payment,
                ref otherwise,
            } => {
                signers.0 != signers.1 && payment.tokens == spendable_tokens
                    && otherwise.1.tokens == spendable_tokens
            }
        }
    }

    /// Apply a witness to the spending plan to see if the plan can be reduced.
    /// If so, modify the plan in-place.
    pub fn apply_witness(&mut self, witness: &Witness) {
        // The first of two signatures leaves a race between the other one and the way back.
        if let Some(plan) = self.after_first_signature(witness) {
            *self = plan;
            return;
        }

        let new_payment = match *self {
            Plan::After(ref cond, ref payment) if cond.is_satisfied(witness) => Some(payment),
            Plan::Race((ref cond, ref payment), _) if cond.is_satisfied(witness) => Some(payment),
            Plan::Race(_, (ref cond, ref payment)) if cond.is_satisfied(witness) => Some(payment),
            Plan::Both {
                otherwise: (ref cond, ref payment),
                ..
            } if cond.is_satisfied(witness) =>
            {
                Some(payment)
            }
            _ => None,
        }.cloned();

        if let Some(payment) = new_payment {
            mem::replace(self, Plan::Pay(payment));
        }
    }

    /// What is left of a `Both` once one of the two has signed. None if this isn't that.
    fn after_first_signature(&self, witness: &Witness) -> Option<Plan> {
        if let (
            &Plan::Both {
                ref signers,
                ref payment,
                ref otherwise,
            },
            &Witness::Signature(ref from),
        ) = (self, witness)
        {
            let missing = if *from == signers.0 {
                signers.1
            } else if *from == signers.1 {
                signers.0
            } else {
                return None;
            };
            let agree = (Condition::Signature(missing), payment.clone());
            return Some(Plan::Race(agree, otherwise.clone()));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_signature_satisfied() {
        let sig = PublicKey::default();
        assert!(Condition::Signature(sig).is_satisfied(&Witness::Signature(sig)));
    }

    #[test]
    fn test_timestamp_satisfied() {
        let dt1 = Utc.ymd(2014, 11, 14).and_hms(8, 9, 10);
        let dt2 = Utc.ymd(2014, 11, 14).and_hms(10, 9, 8);
        assert!(Condition::Timestamp(dt1).is_satisfied(&Witness::Timestamp(dt1)));
        assert!(Condition::Timestamp(dt1).is_satisfied(&Witness::Timestamp(dt2)));
        assert!(!Condition::Timestamp(dt2).is_satisfied(&Witness::Timestamp(dt1)));
    }

    #[test]
    fn test_verify_plan() {
        let dt = Utc.ymd(2014, 11, 14).and_hms(8, 9, 10);
        let from = PublicKey::default();
        let to = PublicKey::default();
        assert!(Plan::new_payment(42, to).verify(42));
        assert!(Plan::new_authorized_payment(from, 42, to).verify(42));
        assert!(Plan::new_future_payment(dt, 42, to).verify(42));
        assert!(Plan::new_cancelable_future_payment(dt, from, 42, to).verify(42));
    }

    #[test]
    fn test_authorized_payment() {
        let from = PublicKey::default();
        let to = PublicKey::default();

        let mut plan = Plan::new_authorized_payment(from, 42, to);
        plan.apply_witness(&Witness::Signature(from));
        assert_eq!(plan, Plan::new_payment(42, to));
    }

    #[test]
    fn test_future_payment() {
        let dt = Utc.ymd(2014, 11, 14).and_hms(8, 9, 10);
        let to = PublicKey::default();

        let mut plan = Plan::new_future_payment(dt, 42, to);
        plan.apply_witness(&Witness::Timestamp(dt));
        assert_eq!(plan, Plan::new_payment(42, to));
    }

    #[test]
    fn test_cancelable_future_payment() {
        let dt = Utc.ymd(2014, 11, 14).and_hms(8, 9, 10);
        let from = PublicKey::default();
        let to = PublicKey::default();

        let mut plan = Plan::new_cancelable_future_payment(dt, from, 42, to);
        plan.apply_witness(&Witness::Timestamp(dt));
        assert_eq!(plan, Plan::new_payment(42, to));

        let mut plan = Plan::new_cancelable_future_payment(dt, from, 42, to);
        plan.apply_witness(&Witness::Signature(from));
        assert_eq!(plan, Plan::new_payment(42, from));
    }
}