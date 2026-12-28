//! The `two_views` crate tells what happened to hidden money, once the way a stranger reads it
//! and once the way somebody in it does. Both read the same ledger, and the only difference is
//! the keys. Zcash calls a key that can only read a viewing key.
//!
//! What the stranger is told isn't just what the ledger says, but everything the `stranger`
//! crate can work out from it.

use commitment::Commitment;
use entry::Entry;
use event::Event;
use explorer::{coin_names, short};
use hash::Hash;
use hidden_payment::HiddenPayment;
use one_time_address::ReceiverKeys;
use purse::Purse;
use ring_payment::RingPayment;
use signature::PublicKey;
use stranger::Stranger;
use threads::threads;

/// What anyone can find out about the hidden money in a whole history that starts at `start`.
pub fn explain_to_stranger(entries: &[Entry], start: &Hash) -> Vec<String> {
    let stranger = Stranger::new(entries);
    explain_with(entries, start, |event| tell_stranger(event, &stranger))
}

/// What the owner of these keys can read in the same history. It leaves out what isn't about
/// them, because they know no more about that than a stranger.
pub fn explain_to_owner(
    entries: &[Entry],
    start: &Hash,
    owner: &PublicKey,
    keys: &ReceiverKeys,
) -> Vec<String> {
    let mut purse = Purse::empty();
    let mut before = vec![];
    explain_with(entries, start, |event| {
        purse.read(event, owner, keys);
        let after = purse.amounts();
        let missing_in = |coins: &[(Commitment, u64)], others: &[(Commitment, u64)]| {
            let missing = coins.iter().filter(|coin| !others.contains(coin));
            missing.map(|(_, tokens)| tokens).sum::<u64>()
        };
        let (used, got) = (missing_in(&before, &after), missing_in(&after, &before));
        before = after;
        tell_owner(event, owner, used, got)
    })
}

/// One line for each event that `tell` has something to say about. Like the explorer, this marks
/// an entry that doesn't follow from the one before.
fn explain_with<F>(entries: &[Entry], start: &Hash, mut tell: F) -> Vec<String>
where
    F: FnMut(&Event) -> Option<String>,
{
    let mut lines = vec![];
    let mut last_id = *start;
    for (i, entry) in entries.iter().enumerate() {
        let mut heading = match i.checked_sub(2) {
            Some(turn) => format!("turn {}:", turn),
            None => "at the start:".to_string(),
        };
        let is_good = entry.verify(&last_id);
        if !is_good {
            heading += " (this doesn't add up)";
        }
        let told: Vec<String> = entry.events.iter().filter_map(&mut tell).collect();
        if !told.is_empty() || !is_good {
            lines.push(heading);
            lines.extend(told.iter().map(|line| format!("  {}", line)));
        }
        last_id = entry.id;
    }
    lines
}

fn tell_stranger(event: &Event, stranger: &Stranger) -> Option<String> {
    let named = |payment: &HiddenPayment| {
        let from = coin_names(&payment.inputs);
        format!("it comes from {}, and {}", from, limit(payment, stranger))
    };
    Some(match *event {
        Event::HiddenDeposit(ref deposit) => {
            format!("{} hides {}", short(&deposit.from), threads(deposit.tokens))
        }
        Event::RingPayment { ref payment, .. } => {
            let what = match payment.payout {
                None => "someone pays someone in secret".to_string(),
                Some(ref payout) => {
                    let who = short(&payout.to);
                    let others = payment.hidden.payment.outputs.len() > 1;
                    let more = if others { ", and someone may get more in secret" } else { "" };
                    format!("{} gets {} out of hiding{}", who, threads(payout.tokens), more)
                }
            };
            let from = where_from(payment, stranger);
            format!("{}. it {}, and {}", what, from, limit(&payment.hidden.payment, stranger))
        }
        Event::HiddenWithdrawal(ref taken) => {
            let (who, from) = (short(&taken.to), named(&taken.payment.payment));
            format!("{} gets {} out of hiding. {}", who, threads(taken.tokens), from)
        }
        Event::AddressedPayment { ref payment, .. } => {
            format!("someone pays someone in secret. {}", named(&payment.payment))
        }
        Event::HiddenPayment { ref payment, .. } => {
            format!("someone pays someone in secret. {}", named(payment))
        }
        Event::Transaction(_) | Event::Signature { .. } | Event::Timestamp { .. } => return None,
        Event::Price(_) | Event::Period(_) | Event::Rules(_) | Event::Ready(_) => return None,
        Event::FirstStakes { .. } | Event::Here(_) | Event::Caught { .. } => return None,
    })
}

fn where_from(payment: &RingPayment, stranger: &Stranger) -> String {
    let rings = payment.images().map(|image| stranger.candidates(&image).unwrap_or(&[]));
    let (known, open): (Vec<_>, Vec<_>) = rings.partition(|coins| coins.len() == 1);
    let mut parts: Vec<_> = known.iter()
        .map(|coins| format!("can only come from the coin {}", coin_names(coins)))
        .collect();
    parts.extend(open.iter().map(|coins| format!("comes from one of {} coins", coins.len())));
    parts.join(" and ")
}

fn limit(payment: &HiddenPayment, stranger: &Stranger) -> String {
    // They all have the same limit, since any of them may have got everything.
    let most = payment.outputs.first().and_then(|output| stranger.most(&output.amount));
    match (payment.outputs.len(), most) {
        (1, Some(most)) => format!("the new coin holds {} at most", threads(most)),
        (_, Some(most)) => format!("the new coins hold {} at most together", threads(most)),
        (_, None) => "there is no new coin".to_string(),
    }
}

/// `used` is what was in the owner's coins that are gone now, and `got` is what is in their
/// new ones. None if this has nothing to do with them.
fn tell_owner(event: &Event, owner: &PublicKey, used: u64, got: u64) -> Option<String> {
    let public = match *event {
        Event::HiddenDeposit(ref deposit) => {
            return match (deposit.from == *owner, got) {
                (true, 0) => Some(format!("you hide {} for someone", threads(deposit.tokens))),
                (true, _) => Some(format!("you hide {}. everyone can see that", threads(got))),
                (false, 0) => None,
                (false, _) => {
                    let from = short(&deposit.from);
                    Some(format!("{} hides {} for you. everyone sees the amount", from, threads(got)))
                }
            };
        }
        Event::RingPayment { ref payment, .. } => {
            payment.payout.as_ref().map(|payout| (payout.to, payout.tokens))
        }
        Event::HiddenWithdrawal(ref taken) => Some((taken.to, taken.tokens)),
        _ => None,
    };
    let to_owner = public.filter(|(to, _)| to == owner).map(|(_, tokens)| tokens);
    if used == 0 {
        let mut parts: Vec<_> = to_owner.map(|n| format!("someone gives you {} in public", threads(n)))
            .into_iter()
            .collect();
        if got > 0 {
            parts.push(format!(
                "someone sends you {} in secret. nobody else can see how much, or that it is you",
                threads(got)
            ));
        }
        return Some(parts.join(", and ")).filter(|line| !line.is_empty());
    }

    let fee = match *event {
        Event::RingPayment { ref payment, .. } => payment.fee,
        _ => 0,
    };
    let taken_out = public.map_or(0, |(_, tokens)| tokens);
    let given = used.saturating_sub(taken_out).saturating_sub(fee).saturating_sub(got);
    let mut parts = vec![];
    if let Some((to, tokens)) = public {
        let who = if to == *owner { "you get".to_string() } else { format!("{} gets", short(&to)) };
        parts.push(format!("{} {} of it in public", who, threads(tokens)));
    }
    if given > 0 {
        parts.push(format!("someone gets {} in secret", threads(given)));
    }
    if fee > 0 {
        parts.push(format!("the fee is {}, the same as for anyone", threads(fee)));
    }
    let and = if parts.is_empty() { "" } else { "and " };
    parts.push(format!("{}you get {} back", and, threads(got)));
    Some(format!("you use {}. {}", threads(used), parts.join(", ")))
}
