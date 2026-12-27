//! The `fee` crate says what it costs to write something down. The lowest price of a network is
//! in its opening, right after the money, so everyone who reads the history knows it, and nobody can
//! change it. A network without one is free, as all of them were at first.
//!
//! An ordinary payment is one step, whether it is open or private. So nobody has to pay for being
//! private. What makes more work for the machines has more steps. This follows Zcash (ZIP-317), where the
//! fee goes with the coins in a payment too. Before that rule, one payment with more than a
//! thousand new coins cost as much as one with two.
//!
//! Everyone pays exactly this. More would be refused like less would, because in many ledgers an
//! unusual fee shows which payments are from the same wallet. The fee of a private payment comes out of
//! the hidden money, and everybody sees how much it is. But it can be worked out from the
//! rest of the payment, so it says nothing new.
//!
//! The fee goes to nobody. It is gone, and `Accountant::burned` counts it. If the leader got it,
//! filling a turn with its own payments would be free for it. Ethereum does that with its base
//! fee for the same reason (EIP-1559).
//!
//! What a step costs goes up while the turns are full, see `price`.
//!
//! A call to a program also costs more the longer it runs, and for the notes that it writes. Ethereum
//! does this too, and calls it gas. There, people say how much they will pay at most. Here nobody
//! does, so somebody else's call right before yours can make yours cost more. The limits on what one
//! call may do keep that from getting far.
//!
//! What is still free: a call that fails. It isn't written down, so there is nothing to take a fee
//! for, but the machine that had the turn did the work.

use bincode::serialized_size;
use event::Event;
use program_book::Work;
use signature::PublicKey;

/// So many bytes, or so many coins that are used up or made, are one step.
const BYTES: u64 = 4_096;
const COINS: u64 = 2;

/// So many steps of a program are one more step here. A note counts as some of those, because every
/// machine has to keep it. These numbers are a guess, and not measured.
const RUN: u64 = 250;
const NOTE: u64 = 50;

/// How many steps to pay for what programs did, besides the ones for the call. The first `RUN` are
/// part of the call, so short ones cost no more than a payment.
pub fn steps_of_work(done: &[Work]) -> u64 {
    done.iter().map(|work| work.steps as u64 + work.notes as u64 * NOTE).sum::<u64>() / RUN
}

fn round_up(count: u64, size: u64) -> u64 {
    count / size + (count % size > 0) as u64
}

/// The steps of a private payment that uses and makes so many coins.
pub(crate) fn steps_of_coins(used: usize, made: usize) -> u64 {
    round_up(used.max(made) as u64, COINS).max(1)
}

/// How many steps is this? None if there is no way to pay for it. The first kinds of hidden payments
/// have no place for a fee, so they only work where everything is free. The same goes for a
/// price that isn't in the opening. What programs do comes on top, see `steps_of_work`.
pub fn steps(event: &Event) -> Option<u64> {
    match *event {
        Event::RingPayment { ref payment, .. } => {
            let hidden = &payment.hidden.payment;
            Some(steps_of_coins(hidden.inputs.len(), hidden.outputs.len()))
        }
        // There can be only one of each from every machine in a period, and one about each liar.
        Event::Here(_) | Event::Ready(_) | Event::Caught { .. } => Some(0),
        _ => payer(event).map(|_| round_up(serialized_size(event).unwrap(), BYTES)),
    }
}

/// Whose open money pays for this? None if that isn't how it is paid.
pub(crate) fn payer(event: &Event) -> Option<PublicKey> {
    match *event {
        Event::Transaction(ref tr) => Some(tr.from),
        Event::HiddenDeposit(ref deposit) => Some(deposit.from),
        Event::Signature { from, .. } | Event::Timestamp { from, .. } => Some(from),
        _ => None,
    }
}
