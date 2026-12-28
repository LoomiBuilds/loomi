//! The `explorer` crate tells the history in plain words, one line for each thing that happened.
//! Every blockchain has some kind of explorer, and what one can show is what everyone can see.
//!
//! It checks that each entry follows from the one before. It doesn't keep track of balances,
//! so it can't tell whether anyone had the money. That is the accountant's job.
//!
//! The ledger says who called a program, but not what the program did. A program always does the
//! same with the same calls, so the explorer runs them again to find out.
//!
//! In the same way, the ledger has the orders at a `market`, but not what came out. So the explorer settles them again, see
//! `trades`. That also only works from the beginning of the ledger, and not after an entry that doesn't add up.
//!
//! A coin that has a name is shown as BOAT-2 with the start of its id behind it, see `coin_finder`. The number is only
//! there if the entries begin where the ledger does. Otherwise nobody can count the coins before.

use commitment::Commitment;
use entry::Entry;
use event::Event;
use fee::{self, steps_of_work};
use hash::Hash;
use hidden_payment::HiddenPayment;
use page::Chapter;
use person::Follower;
use plan::{Condition, Payment, Plan};
use price::price_in;
use program::{Op, ProgramError, Value};
use program_book::{Program, ProgramAction, ProgramBook, ProgramId, Work};
use program_text;
use retell::{introduce, retell, retell_spending, Told};
use signature::PublicKey;
use stake_book::StakeAction;
use std::collections::HashMap;
use threads::threads;
use trades::{self, Trades};
use transaction::Transaction;
use two_stories::TwoStories;
use user_coin::{CoinAction, CoinId};

/// What to call the coins that people made, as far as these entries show it.
struct CoinNames {
    labels: HashMap<CoinId, String>,
    /// How many were made so far. None if there may be some that these entries don't show.
    count: Option<u64>,
}

impl CoinNames {
    fn hear(&mut self, tr: &Transaction) {
        let name = match tr.plan {
            Plan::Coin(CoinAction::Create { .. }) => None,
            Plan::Coin(CoinAction::CreateNamed { ref name, .. })
            | Plan::Coin(CoinAction::CreateWithMarket { ref name, .. }) => Some(name),
            _ => return,
        };
        self.count = self.count.map(|count| count + 1);
        if let Some(name) = name {
            let number = self.count.map_or(String::new(), |count| format!("-{}", count));
            self.labels.insert(tr.sig, format!("{}{}", name.ticker(), number));
        }
    }

    /// A coin without a name only has the start of its id.
    fn show(&self, coin: &CoinId) -> String {
        match self.labels.get(coin) {
            Some(label) => format!("{} ({})", label, short(coin)),
            None => short(coin),
        }
    }
}

/// The ledger's clock, as far as these entries show it.
struct Clock {
    /// Whoever got all the money at the start. See `Accountant::new_from_entries`.
    source: Option<PublicKey>,
    time: i64,
}

impl Clock {
    fn new(entries: &[Entry]) -> Self {
        let source = entries.get(1).and_then(|entry| match entry.events.first() {
            Some(&Event::Transaction(ref tr)) if is_first_deposit(tr, 1) => Some(tr.from),
            _ => None,
        });
        Clock { source, time: 0 }
    }

    /// Like the accountant, listen to one person only, and never go back.
    fn hear(&mut self, from: &PublicKey, time: i64) {
        if self.source == Some(*from) && time > self.time {
            self.time = time;
        }
    }
}

fn is_first_deposit(tr: &Transaction, entry_index: usize) -> bool {
    match tr.plan {
        Plan::Pay(ref payment) => entry_index == 1 && payment.to == tr.from,
        _ => false,
    }
}

/// Describe `entries`, which come right after `start`. Anything that was changed, or doesn't
/// connect to the entry before it, is marked.
pub fn explain(entries: &[Entry], start: &Hash) -> Vec<String> {
    explain_from(entries, start, None)
}

/// Describe turns by their numbers. They come after the two entries that a history starts with.
pub fn explain_turns(chapter: &Chapter) -> Vec<String> {
    explain_from(&chapter.entries, &chapter.after, Some(chapter.first))
}

fn explain_from(entries: &[Entry], start: &Hash, first_turn: Option<u64>) -> Vec<String> {
    let mut lines = vec![];
    let mut last_id = *start;
    let mut story = Story::new(if first_turn.is_none() { entries } else { &[] });
    for (i, entry) in entries.iter().enumerate() {
        let (i, mut heading) = match first_turn {
            Some(turn) => (i + 2, format!("turn {}:", turn + i as u64)),
            None => (i, format!("entry {}:", i)),
        };
        let is_good = entry.verify(&last_id);
        if !is_good {
            story.trades = None;
        }
        let mut told = vec![];
        for event in &entry.events {
            told.extend(story.tell(event, i).0);
        }
        told.extend(story.end_entry(i, entry, None));
        if told.is_empty() {
            heading += " nothing happened";
        }
        if !is_good {
            heading += " (this doesn't add up)";
        }
        lines.push(heading);
        lines.extend(told);
        last_id = entry.id;
    }
    lines
}

/// Describe what is about one person, in a whole history that starts at `start`. Entries that
/// were changed are marked here too, since something about them may be missing. See `Follower`
/// for what can't be found.
pub fn explain_person(entries: &[Entry], start: &Hash, person: &PublicKey) -> Vec<String> {
    let mut lines = vec![];
    let mut last_id = *start;
    let mut story = Story::new(entries);
    let mut follower = Follower::new(*person);
    for (i, entry) in entries.iter().enumerate() {
        let mut heading = match i.checked_sub(2) {
            Some(turn) => format!("turn {}:", turn),
            None => "at the start:".to_string(),
        };
        let is_good = entry.verify(&last_id);
        if !is_good {
            heading += " (this doesn't add up)";
            story.trades = None;
        }
        let mut found = vec![];
        for event in &entry.events {
            // Tell all of it, because a program remembers what others did.
            let (told, paid) = story.tell(event, i);
            if follower.is_about(event, &paid) {
                found.extend(told);
            }
        }
        found.extend(story.end_entry(i, entry, Some(person)));
        if !found.is_empty() || !is_good {
            lines.push(heading);
            lines.extend(found);
        }
        last_id = entry.id;
    }
    lines
}

/// What has to be remembered from one event to the next.
struct Story {
    programs: ProgramBook,
    clock: Clock,
    coins: CoinNames,
    /// Does anything cost a fee here?
    has_fees: bool,
    /// None if these entries don't show everything that ever came to a market.
    trades: Option<Trades>,
}

impl Story {
    fn new(entries: &[Entry]) -> Self {
        Story {
            trades: Clock::new(entries).source.map(|_| Trades::new(&entries[1])),
            programs: ProgramBook::default(),
            clock: Clock::new(entries),
            coins: CoinNames {
                labels: HashMap::new(),
                count: Clock::new(entries).source.map(|_| 0),
            },
            has_fees: entries.get(1).map_or(0, price_in) > 0,
        }
    }

    /// The lines about an event, and everyone whom a program paid because of it.
    fn tell(&mut self, event: &Event, entry_index: usize) -> (Vec<String>, Vec<PublicKey>) {
        if let Event::Transaction(ref tr) = *event {
            self.coins.hear(tr);
            if let (Some(trades), Some(turn)) = (self.trades.as_mut(), entry_index.checked_sub(2)) {
                trades.hear(tr, turn as u64);
            }
        }
        let mut lines = vec![format!("  {}", explain_event(event, entry_index, &self.coins))];
        let mut paid = vec![];
        match *event {
            Event::Transaction(ref tr) => {
                let (details, receivers) = explain_program(tr, &mut self.programs, &self.clock, &self.coins, self.has_fees);
                lines.extend(details.iter().map(|line| format!("    {}", line)));
                paid = receivers;
            }
            Event::Timestamp { ref from, dt, .. } => self.clock.hear(from, dt.timestamp()),
            _ => {}
        }
        (lines, paid)
    }

    /// All events of this entry were told. What was settled at the markets now? With `only`, just what that person got.
    fn end_entry(&mut self, entry_index: usize, entry: &Entry, only: Option<&PublicKey>) -> Vec<String> {
        let done = match (self.trades.as_mut(), entry_index.checked_sub(2)) {
            (Some(trades), Some(turn)) => trades.end_turn(turn as u64, entry),
            _ => return vec![],
        };
        done.iter().flat_map(|(closed, is_opening)| {
            trades::tell(closed, *is_opening, &self.coins.show(&closed.coin), only, short)
        }).collect()
    }
}

fn explain_event(event: &Event, entry_index: usize, coins: &CoinNames) -> String {
    match *event {
        Event::Transaction(ref tr) => explain_transaction(tr, entry_index, coins),
        Event::Signature { from, tx_sig, .. } => {
            format!("{} signs for {}", short(&from), short(&tx_sig))
        }
        Event::Timestamp { from, dt, .. } => format!("{} says it is {}", short(&from), dt),
        Event::HiddenDeposit(ref deposit) => format!(
            "{} turns {} into a hidden coin, {}",
            short(&deposit.from),
            threads(deposit.tokens),
            coin_names(&[deposit.coin])
        ),
        Event::HiddenWithdrawal(ref withdrawal) => {
            let payment = &withdrawal.payment.payment;
            let left: Vec<_> = payment.outputs.iter().map(|output| output.amount).collect();
            format!(
                "someone takes {} out of hidden coins {} for {}, and what is left in {} is hidden",
                threads(withdrawal.tokens),
                coin_names(&payment.inputs),
                short(&withdrawal.to),
                coin_names(&left)
            )
        }
        Event::RingPayment { ref payment, .. } => {
            let rings: Vec<_> = payment.rings.iter()
                .map(|ring| format!("one of the hidden coins {}", coin_names(ring)))
                .collect();
            let outputs = payment.hidden.payment.outputs.iter();
            let created: Vec<_> = outputs.map(|output| output.amount).collect();
            let payout = payment.payout.as_ref().map(|payout| {
                format!(", and gives {} {} in public", short(&payout.to), threads(payout.tokens))
            });
            let fee = match payment.fee {
                0 => String::new(),
                fee => format!(", for a fee of {}", threads(fee)),
            };
            format!(
                "someone uses {}, and makes {}{}{}. which one it was and the amounts are hidden",
                rings.join(", and "),
                coin_names(&created),
                payout.unwrap_or_default(),
                fee
            )
        }
        Event::Price(price) => format!(
            "everything that is written after this costs {}, or more if it is big or if the turns \
             are getting full. nobody gets that",
            threads(price)
        ),
        Event::Period(turns) => format!("what it costs can only change every {} turns", turns),
        Event::FirstStakes { ref stakes, reward } => {
            let stakes: Vec<_> = stakes
                .iter()
                .map(|(owner, tokens)| format!("{} puts up {}", short(owner), threads(*tokens)))
                .collect();
            format!(
                "so that others can believe them, {}. the ones that are there share up to {} \
                 in each period, and those are new",
                stakes.join(", "),
                threads(reward)
            )
        }
        Event::Rules(version) => {
            format!("version {} of the rules counts here from the first turn on", version)
        }
        Event::Here(ref vote) => format!("{} is there, and voted", short(&vote.voter)),
        Event::Ready(ref ready) => {
            format!("{} knows version {} of the rules now", short(&ready.voter), ready.version)
        }
        Event::Caught { ref stories, ref by } => {
            let what = match *stories {
                TwoStories::Turns { ref turns, .. } => format!("turn {}", turns[0].number),
                TwoStories::Votes(ref votes) | TwoStories::Pledges(ref votes) => {
                    format!("what the history was after turn {}", votes[0].slot.saturating_sub(1))
                }
            };
            format!(
                "{} shows that {} signed two different stories about {}. {} loses its stake and has to \
                 leave",
                short(by),
                short(&stories.liar()),
                what,
                short(&stories.liar())
            )
        }
        Event::HiddenPayment { ref payment, .. } => explain_hidden(payment),
        Event::AddressedPayment { ref payment, .. } => format!(
            "{}, with a note only each receiver can read",
            explain_hidden(&payment.payment)
        ),
    }
}

/// The steps of a program that is published, or what a program does when it is called, and the
/// payments it makes. `programs` has to have seen every earlier transaction. Empty if this
/// isn't about a program.
fn explain_program(
    tr: &Transaction,
    programs: &mut ProgramBook,
    clock: &Clock,
    coins: &CoinNames,
    has_fees: bool,
) -> (Vec<String>, Vec<PublicKey>) {
    match tr.plan {
        Plan::Program(ref action) => {
            let (program, brought, input) = match action.as_call() {
                Some(call) => call,
                None => return (explain_steps(&tr.sig, action, programs), vec![]),
            };
            let has_clock = |program: &Program| program.code.contains(&Op::Now);
            // It may call another one that needs the clock. Which one can depend on the call.
            let needs_clock = programs.get(program).map(|program| {
                let calls = program.code.iter().any(|op| match *op {
                    Op::Call(_) => true,
                    _ => false,
                });
                has_clock(program) || (calls && programs.iter().any(|(_, other)| has_clock(other)))
            });
            let missing = match needs_clock {
                None => Some("the program isn't in these entries, so its work isn't shown"),
                Some(true) if clock.source.is_none() => {
                    Some("the program looks at a clock that isn't in these entries")
                }
                _ => None,
            };
            if let Some(line) = missing {
                return (vec![line.to_string()], vec![]);
            }
            // Afterwards an order may be closed, so work out what this means before.
            let meaning = programs.get(program).and_then(|program| {
                retell(program, &Told { caller: &tr.from, tokens: tr.tokens, brought, input })
            });
            let time = clock.time;
            let result = programs.call_with(program, tr.from, tr.tokens, brought, time, input);
            let done = match result {
                Ok(done) => done,
                Err(ProgramError::NoSuchProgram) => {
                    let line = "it calls a program that isn't in these entries, so its work isn't shown";
                    return (vec![line.to_string()], vec![]);
                }
                Err(error) => {
                    let line = format!("(the program refuses this: {:?})", error);
                    return (vec![line], vec![]);
                }
            };
            // Coins only come with the first call.
            let brought = brought.iter().map(|coins| coins.0).collect();
            let mut lines: Vec<String> = meaning.into_iter().collect();
            lines.extend(explain_work(&done[0], "it", brought, programs, coins));
            // The programs did their work in the order in which they were called.
            let calls = done.iter().flat_map(|work| &work.calls);
            for (work, call) in done[1..].iter().zip(calls) {
                let name = format!("the program {}", short(&work.program));
                let called = programs.get(&work.program);
                lines.extend(called.and_then(|program| retell_spending(program, &call.input)));
                lines.extend(explain_work(work, &name, vec![], programs, coins));
            }
            if has_fees && steps_of_work(&done) > 0 {
                lines.push(explain_cost(tr, &done));
            }
            let receivers = done.iter().flat_map(|work| {
                let payments = work.payments.iter().map(|payment| payment.to);
                payments.chain(work.coin_payments.iter().map(|payment| payment.to))
            });
            (lines, receivers.collect())
        }
        _ => (vec![], vec![]),
    }
}

/// The steps of a program that was published. A part isn't shown, since its jumps may go to steps
/// that come later. All of them are shown once it is whole.
fn explain_steps(id: &ProgramId, action: &ProgramAction, programs: &mut ProgramBook) -> Vec<String> {
    match programs.write_down(*id, action) {
        Ok(()) => programs.get(id).map_or(vec![], |program| {
            let steps = program_text::write(&program.code);
            introduce(program).into_iter().chain(steps.lines().map(String::from)).collect()
        }),
        Err(ProgramError::NoSuchProgram) => {
            vec!["the parts before it aren't in these entries".to_string()]
        }
        Err(error) => vec![format!("(these steps can't work: {:?})", error)],
    }
}

/// What one program did. `moved` are the coins that came with the call.
fn explain_work(
    work: &Work,
    name: &str,
    mut moved: Vec<CoinId>,
    programs: &ProgramBook,
    coins: &CoinNames,
) -> Vec<String> {
    let mut lines = vec![];
    for payment in &work.payments {
        lines.push(format!("{} pays {} {}", name, short(&payment.to), threads(payment.tokens)));
    }
    for payment in &work.coin_payments {
        let (to, coin) = (short(&payment.to), coins.show(&payment.coin));
        lines.push(format!("{} pays {} {} of the coin {}", name, to, payment.amount, coin));
        // Name each coin that came or went only once at the end.
        if !moved.contains(&payment.coin) {
            moved.push(payment.coin);
        }
    }
    for call in &work.calls {
        let (program, said) = (short(&call.program), explain_input(&call.input, coins));
        lines.push(format!("{} calls the program {} with {}{}", name, program, threads(call.tokens), said));
    }
    lines.push(format!("{} holds {} now", name, threads(work.held)));
    let program = programs.get(&work.program).expect("it was just called");
    for coin in &moved {
        let (held, coin) = (program.coins(coin), coins.show(coin));
        lines.push(format!("{} holds {} of the coin {} now", name, held, coin));
    }
    lines
}

/// Why this call cost more than a payment.
fn explain_cost(tr: &Transaction, done: &[Work]) -> String {
    let steps: usize = done.iter().map(|work| work.steps).sum();
    let notes = match done.iter().map(|work| work.notes).sum::<usize>() {
        0 => String::new(),
        1 => " and a note".to_string(),
        count => format!(" and {} notes", count),
    };
    let call = fee::steps(&Event::Transaction(tr.clone())).unwrap_or(0);
    let payments = call + steps_of_work(done);
    format!("this took {} steps{}, so it costs as much as {} payments", steps, notes, payments)
}

fn explain_input(input: &[Value], coins: &CoinNames) -> String {
    let said: Vec<_> = input.iter().map(|value| explain_value(value, coins)).collect();
    if said.is_empty() {
        String::new()
    } else {
        format!(" and says {}", said.join(", "))
    }
}

fn explain_value(value: &Value, coins: &CoinNames) -> String {
    match *value {
        Value::Number(n) => n.to_string(),
        Value::Person(ref person) => short(person),
        // This can be a coin or a program, and only the program it is said to knows which.
        Value::Coin(ref coin) => coins.show(coin),
    }
}

fn explain_transaction(tr: &Transaction, entry_index: usize, coins: &CoinNames) -> String {
    let from = short(&tr.from);
    let ways = match tr.plan {
        // The second entry is where the money comes from. See `Accountant::new_from_entries`.
        Plan::Pay(ref payment) if is_first_deposit(tr, entry_index) => {
            return format!("{} starts with all the money, {}", from, threads(payment.tokens));
        }
        Plan::Pay(ref payment) => {
            return format!("{} pays {} {}", from, short(&payment.to), threads(payment.tokens));
        }
        Plan::Coin(CoinAction::Create { supply }) => {
            let coin = short(&tr.sig);
            return format!("{} makes a new coin, {}, and has all {} of it", from, coin, supply);
        }
        Plan::Coin(CoinAction::CreateNamed { supply, ref name }) => {
            let coin = coins.show(&tr.sig);
            return format!("{} makes a new coin, {}, {}, and has all {} of it", from, name.name(), coin, supply);
        }
        Plan::Coin(CoinAction::CreateWithMarket { supply, ref name, ref look }) => {
            let coin = coins.show(&tr.sig);
            let picture = look.picture().map_or("", |_| ". it has a picture");
            let said = match look.text() {
                "" => String::new(),
                text => format!(". its maker says: {}", text),
            };
            return format!("{} makes a new coin, {}, {}, and all {} of it are in its market{}{}", from, name.name(),
                coin, supply, picture, said);
        }
        Plan::Coin(CoinAction::MarketBuy { coin, least, .. }) => {
            return format!("{} brings {} to the market, and wants at least {} of the coin {}", from,
                threads(tr.tokens), least, coins.show(&coin));
        }
        Plan::Coin(CoinAction::MarketSell { coin, amount, least, .. }) => {
            return format!("{} brings {} of the coin {} to the market, and wants at least {}", from, amount,
                coins.show(&coin), threads(least));
        }
        Plan::Coin(CoinAction::Send { coin, amount, to }) => {
            let (to, coin) = (short(&to), coins.show(&coin));
            return format!("{} sends {} {} of the coin {}", from, to, amount, coin);
        }
        Plan::Coin(CoinAction::Offer {
            coin,
            amount,
            price,
        }) => {
            let (coin, offer) = (coins.show(&coin), short(&tr.sig));
            return format!(
                "{} offers {} of the coin {} for {}, as {}",
                from, amount, coin, threads(price), offer
            );
        }
        Plan::Coin(CoinAction::Buy { offer }) => {
            return format!("{} pays {} for the offer {}", from, threads(tr.tokens), short(&offer));
        }
        Plan::Coin(CoinAction::Withdraw { offer }) => {
            return format!("{} takes back the offer {}", from, short(&offer));
        }
        Plan::Stake(StakeAction::Put) => {
            return format!("{} puts up {} as its stake", from, threads(tr.tokens));
        }
        Plan::Stake(StakeAction::Take(tokens)) => {
            return format!("{} asks to get {} of its stake back", from, threads(tokens));
        }
        Plan::Program(ProgramAction::Publish { ref code }) => {
            let id = short(&tr.sig);
            return format!("{} publishes a program with {} steps, {}", from, code.len(), id);
        }
        Plan::Program(ProgramAction::Part { ref code, .. }) => {
            let id = short(&tr.sig);
            return format!("{} writes {} steps of a longer program, {}", from, code.len(), id);
        }
        Plan::Program(ProgramAction::Finish { ref code, .. }) => {
            let id = short(&tr.sig);
            return format!(
                "{} publishes {} more steps, the last part of a program, {}",
                from, code.len(), id
            );
        }
        Plan::Program(ref action) => {
            let (program, brought, input) = action.as_call().expect("the rest are calls");
            let brought = brought.map_or(String::new(), |(coin, amount)| {
                format!(" and {} of the coin {}", amount, coins.show(&coin))
            });
            let said = explain_input(input, coins);
            let program = short(program);
            return format!(
                "{} calls the program {} with {}{}{}",
                from, program, threads(tr.tokens), brought, said
            );
        }
        Plan::After(ref condition, ref payment) => explain_way(condition, payment),
        Plan::Race(ref a, ref b) => {
            format!("{}, or {}", explain_way(&a.0, &a.1), explain_way(&b.0, &b.1))
        }
        Plan::Both {
            ref signers,
            ref payment,
            ref otherwise,
        } => format!(
            "{} gets {} once {} and {} sign, or {}",
            short(&payment.to),
            threads(payment.tokens),
            short(&signers.0),
            short(&signers.1),
            explain_way(&otherwise.0, &otherwise.1)
        ),
    };
    format!("{} sets {} aside as {}: {}", from, threads(tr.tokens), short(&tr.sig), ways)
}

/// One way for a waiting payment to end.
fn explain_way(condition: &Condition, payment: &Payment) -> String {
    let when = match *condition {
        Condition::Signature(ref from) => format!("once {} signs", short(from)),
        Condition::Timestamp(ref dt) => format!("from {}", dt),
    };
    format!("{} gets {} {}", short(&payment.to), threads(payment.tokens), when)
}

fn explain_hidden(payment: &HiddenPayment) -> String {
    let created: Vec<_> = payment.outputs.iter().map(|output| output.amount).collect();
    format!(
        "someone turns hidden coins {} into {}, and the amounts are hidden",
        coin_names(&payment.inputs),
        coin_names(&created)
    )
}

pub fn coin_names(coins: &[Commitment]) -> String {
    let names: Vec<_> = coins.iter().map(|coin| short(coin.0.as_ref())).collect();
    names.join(", ")
}

/// The first four bytes are enough to follow someone by eye. They are not enough to be sure:
/// anyone can keep making keys until one starts the same way.
pub(crate) fn short(bytes: &[u8]) -> String {
    bytes[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}
