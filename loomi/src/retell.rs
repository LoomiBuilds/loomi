//! The `retell` crate says in plain words what somebody told a `shop` or its `members`. The
//! ledger only has numbers for it.
//!
//! Anyone can publish a program that takes the same numbers and does something else with them.
//! So this only speaks about programs that have exactly the same steps, apart from the names
//! and numbers that differ from shop to shop. Explorers for Ethereum compare a contract with its
//! source code for the same reason, before they show what its calls mean.

use explorer::short;
use members;
use program::{SomeCoins, Value};
use program_book::Program;
use shop;
use signature::PublicKey;
use threads::threads;

/// A call that a person made, before it is carried out.
pub struct Told<'a> {
    pub caller: &'a PublicKey,
    pub tokens: i64,
    pub brought: Option<SomeCoins>,
    pub input: &'a [Value],
}

/// What kind of program this is. None if it isn't one of the two.
pub fn introduce(program: &Program) -> Option<String> {
    if let Some(rules) = shop::rules_of(&program.code) {
        return Some(format!(
            "this is a shop that {} looks after. late orders can be paid back after {} seconds",
            short(&rules.keeper),
            rules.wait
        ));
    }
    members::rules_of(&program.code).map(|rules| {
        format!(
            "this is the members' vote of the shop {}. it takes more than half of {} shares",
            short(&rules.shop),
            rules.supply
        )
    })
}

/// What a call means. `program` has to be as it was before the call. This doesn't check whether
/// the call is allowed, so only repeat it if it was. None if the program or the words are unknown.
pub fn retell(program: &Program, told: &Told) -> Option<String> {
    if let Some(rules) = members::rules_of(&program.code) {
        return retell_to_members(program, told, &rules);
    }
    shop::rules_of(&program.code)?;
    let recall = |(first, second)| program.recall(first, second);
    let order = number(told.input.get(1));
    let paid = order.and_then(|order| number(Some(&recall(shop::paid_for(order)))));
    let buyer = order.map(|order| recall(shop::buyer_of(order)));
    let is_buyer = buyer == Some(Value::Person(*told.caller));
    Some(match number(told.input.get(0))? {
        shop::STOCK => {
            let (item, price) = (order?, number(told.input.get(2))?);
            let more = number(told.input.get(3))?;
            let left = number(Some(&recall(shop::left_of(item))))?.checked_add(more)?;
            format!(
                "the shop sells item {} for {} now, and has {} more. that makes {}",
                item, threads(price), more, left
            )
        }
        shop::ORDER => format!(
            "{} orders item {}. it is order {}, with {} set aside until it arrives",
            short(told.caller),
            order?,
            number(program.memory.get(shop::ORDERS as usize))?.checked_add(1)?,
            threads(told.tokens)
        ),
        shop::ARRIVED if is_buyer => format!(
            "the buyer says that order {} arrived, so the shop has earned {}",
            order?, threads(paid?)
        ),
        shop::ARRIVED => format!(
            "nobody asked for order {} any more, so the shop has earned {}",
            order?, threads(paid?)
        ),
        shop::MONEY_BACK if is_buyer => format!(
            "the buyer says that order {} didn't arrive, so {} gets the {} back",
            order?,
            short(told.caller),
            threads(paid?)
        ),
        shop::MONEY_BACK => format!(
            "the shop gives {} the {} for order {} back",
            name(buyer.as_ref())?,
            threads(paid?),
            order?
        ),
        shop::BELONG => {
            format!("the shop belongs to the program {} now", name(told.input.get(1))?)
        }
        _ => return retell_spending(program, told.input),
    })
}

/// The same for what a program says to a shop, when somebody called that program. By then the
/// shop may have changed, so this only tells what the words alone show.
pub fn retell_spending(program: &Program, input: &[Value]) -> Option<String> {
    shop::rules_of(&program.code)?;
    if number(input.get(0))? != shop::SPEND {
        return None;
    }
    let (to, tokens) = (name(input.get(1))?, number(input.get(2))?);
    Some(format!("the shop spends {} of its earnings on {}", threads(tokens), to))
}

fn retell_to_members(program: &Program, told: &Told, rules: &members::Rules) -> Option<String> {
    let who = short(told.caller);
    let recall = |(first, second)| number(Some(&program.recall(first, second)));
    let shares = recall(members::shares_of(*told.caller))?;
    if let Some((_, amount)) = told.brought {
        let sum = shares.checked_add(amount)?;
        return Some(format!("{} puts in {} shares, and has {} in there now", who, amount, sum));
    }
    Some(match number(told.input.get(0))? {
        members::PROPOSE => format!(
            "{} makes proposal {}: the shop should pay {} {}",
            who,
            number(program.memory.get(0))?.checked_add(1)?,
            name(told.input.get(1))?,
            threads(number(told.input.get(2))?)
        ),
        members::YES => {
            let proposal = number(told.input.get(1))?;
            let counted = recall(members::counted_for(proposal, *told.caller))?;
            let new = shares.checked_sub(counted)?;
            let yes = recall(members::yes_for(proposal))?.checked_add(new)?;
            // The program would have refused if this didn't fit in a number.
            let end = if yes.checked_mul(2)? > rules.supply { ", so it is decided" } else { "" };
            format!(
                "{} says yes to proposal {}. that makes {} of {} shares{}",
                who, proposal, yes, rules.supply, end
            )
        }
        members::LEAVE => format!("{} takes {} shares out", who, shares),
        _ => return None,
    })
}

fn number(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(&Value::Number(number)) => Some(number),
        _ => None,
    }
}

fn name(value: Option<&Value>) -> Option<String> {
    match value {
        Some(&Value::Person(ref person)) => Some(short(person)),
        Some(&Value::Coin(ref program)) => Some(short(program)),
        _ => None,
    }
}
