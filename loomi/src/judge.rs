//! The `judge` crate reads the ledgers of several machines after they ran, and says in plain words whether all went
//! well. It believes none of them. It asks seven questions, see `Question`.
//!
//! `check_up` can check a saved ledger too, but it does that with a `machine`. If the machines have a mistake in
//! them, that has the same one. So this shares as little with them as it can. It does the hashes, finds the
//! way through the ledger, counts the votes and counts the money by itself, see `second_books`. At the end it
//! compares what it counted with what the voters signed, so a mistake on either side shows.
//!
//! What both use: the format of the file, the signatures, the proofs in the private payments, the tree that
//! stands for all balances in a vote, and the programs. A mistake in one of those could go unnoticed here. It also
//! doesn't check whether it was really its writer's turn. More than two thirds of the stake signed that it was.
//!
//! It only looks at what is settled. What comes after that can still change, so nobody should count on it.
//! Whoever asks can add what they saw while the network ran: what was settled at some moment, which payments
//! somebody had proof of, what each wallet says, and when enough machines were on.

use agreement::SignedVote;
use balance_tree::BalanceTree;
use entry::Entry;
use event::Event;
use explorer::short;
use hash::Hash;
use holding;
use ledger_file::LedgerFile;
use network_file::Network;
use one_time_address::ReceiverKeys;
use plan::Plan;
use rayon::prelude::*;
use ring_signature::KeyImage;
use second_books::{SecondBooks, Wrong};
use settled::SettledFile;
use sha2::{Digest, Sha256};
use signature::PublicKey;
use stamp::Stamps;
use std::collections::{HashMap, HashSet};
use std::fs::{read, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use turn::Turn;

/// The first bytes of a ledger file, before the name of the ledger.
const MARK_BYTES: usize = 15;

/// After this many, it only says how many more there are.
const MOST_PROBLEMS: usize = 5;

#[derive(Debug, PartialEq, Eq, Clone, Copy, Hash)]
pub enum Question {
    /// Can every ledger be read, and is every hash, signature and proof in it right?
    Whole,
    SameHistory,
    /// Is everything still there that was settled once?
    NothingLost,
    NothingTwice,
    MoneyAddsUp,
    WalletsAgree,
    /// Did it settle new turns whenever enough machines were there?
    KeptGoing,
}

pub const QUESTIONS: [Question; 7] = [
    Question::Whole,
    Question::SameHistory,
    Question::NothingLost,
    Question::NothingTwice,
    Question::MoneyAddsUp,
    Question::WalletsAgree,
    Question::KeptGoing,
];

impl Question {
    /// What it says if there is no problem.
    fn good(&self) -> &'static str {
        match *self {
            Question::Whole => "every ledger can be read, and every hash, signature and proof in it is right",
            Question::SameHistory => "every machine has the same history",
            Question::NothingLost => "nothing that was settled ever went away again",
            Question::NothingTwice => "no payment and no hidden coin was used twice",
            Question::MoneyAddsUp => "all the money adds up, and the voters signed the same balances",
            Question::WalletsAgree => "every wallet has what the ledger says",
            Question::KeptGoing => "the network went on whenever enough machines were there",
        }
    }
}

/// Somebody looked at a machine while it ran.
#[derive(Clone)]
pub struct Sighting {
    pub who: String,
    /// The turn it was then, by the clock.
    pub at: u64,
    /// The last turn that was settled, and its id.
    pub turn: u64,
    pub id: Hash,
}

/// What a wallet says that it has.
pub struct Claim {
    pub who: String,
    pub owner: PublicKey,
    pub keys: ReceiverKeys,
    pub open: u64,
    pub secret: u64,
}

/// Somebody paid somebody who is among the claims, and nobody ever paid that one the same amount in another payment.
#[derive(Clone)]
pub struct Told {
    pub from: String,
    pub to: String,
    pub tokens: u64,
    /// Did the wallet say that it is paid? If not, it may still have happened, but not more than once.
    pub is_sure: bool,
}

/// All that there is to go by.
pub struct Evidence<'a> {
    pub network: &'a Network,
    /// The ledgers of the honest machines. The file with the votes has to be next to each.
    pub ledgers: Vec<(String, PathBuf)>,
    pub sightings: Vec<Sighting>,
    /// The seal of each event that somebody had proof of, and who that was.
    pub proven: Vec<(String, Vec<u8>)>,
    pub claims: Vec<Claim>,
    pub told: Vec<Told>,
    /// From which turn up to which one enough machines were on, and could hear each other.
    pub awake: Vec<(u64, u64)>,
    /// How many turns it may take until something is settled then.
    pub patience: u64,
}

/// Where all the money is.
#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Money {
    pub opened: i128,
    pub earned: i128,
    pub open: i128,
    pub waiting: i128,
    pub in_programs: i128,
    pub hidden: i128,
    pub staked: i128,
    pub fees: i128,
    pub destroyed: i128,
}

pub struct Verdict {
    pub problems: Vec<(Question, String)>,
    pub money: Money,
    /// The last turn that is settled in the longest ledger.
    pub settled: Option<u64>,
    /// How many things are written in it, and how many of those are private payments.
    pub written: usize,
    pub private: usize,
}

impl Verdict {
    pub fn is_good(&self) -> bool {
        self.problems.is_empty()
    }

    /// What is wrong with this.
    pub fn about(&self, question: Question) -> Vec<&str> {
        self.problems.iter().filter(|(about, _)| *about == question).map(|(_, problem)| &problem[..]).collect()
    }

    pub fn explain(&self) -> Vec<String> {
        let mut lines = vec![];
        for question in &QUESTIONS {
            let problems = self.about(*question);
            if problems.is_empty() {
                lines.push(format!("yes: {}", question.good()));
            } else {
                lines.push(format!("no, this isn't true: {}", question.good()));
                lines.extend(problems.iter().take(MOST_PROBLEMS).map(|problem| format!("  {}", problem)));
                if problems.len() > MOST_PROBLEMS {
                    lines.push(format!("  and {} more like that", problems.len() - MOST_PROBLEMS));
                }
            }
        }
        let money = &self.money;
        lines.push(format!("the network opened with {}, and machines earned {}. of that, {} is open, {} hidden, {} put \
            up as stake, {} in programs and {} waiting. {} was paid in fees and {} destroyed, and nobody has that any \
            more", money.opened, money.earned, money.open, money.hidden, money.staked, money.in_programs,
            money.waiting, money.fees, money.destroyed));
        lines
    }
}

/// The settled part of one machine's ledger.
struct Copy {
    who: String,
    /// The opening too.
    history: Vec<Entry>,
    vote: SignedVote,
}

/// Look at all of it and answer the questions.
pub fn judge(evidence: &Evidence) -> Verdict {
    let mut problems = vec![];
    let mut copies: Vec<Copy> = vec![];
    for (who, path) in &evidence.ledgers {
        let (copy, found) = read_copy(evidence.network, who, path);
        problems.extend(found.into_iter().map(|problem| (Question::Whole, format!("{}: {}", who, problem))));
        copies.extend(copy);
    }
    // The one that got furthest stands for all, and the others have to be the start of it.
    copies.sort_by_key(|copy| copy.history.len());
    let best = match copies.pop() {
        Some(best) => best,
        None => {
            problems.push((Question::Whole, "there is no ledger to go by".to_string()));
            return Verdict { problems, money: Money::default(), settled: None, written: 0, private: 0 };
        }
    };
    for copy in &copies {
        let same = copy.history.iter().zip(&best.history).take_while(|(one, other)| one == other).count();
        if same < copy.history.len() {
            problems.push((Question::SameHistory, format!("{} and {} settled different things in turn {}", copy.who,
                best.who, same.saturating_sub(2))));
        }
    }

    problems.extend(check_entries(evidence.network, &best.history).into_iter().map(|line| (Question::Whole, line)));
    let books = SecondBooks::count(&best.history, &evidence.network.stakes());
    for (what, problem) in &books.problems {
        let question = match *what {
            Wrong::Twice => Question::NothingTwice,
            Wrong::Money => Question::MoneyAddsUp,
            Wrong::Unknown => Question::Whole,
        };
        problems.push((question, problem.clone()));
    }
    let bad_rings: Vec<u64> = books.rings.par_iter()
        .filter(|rings| !rings.payment.verify_rings(&rings.members, rings.message))
        .map(|rings| rings.turn)
        .collect();
    problems.extend(bad_rings.into_iter().map(|turn| {
        (Question::Whole, format!("turn {}: nobody who owns one of the coins signed this private payment", turn))
    }));
    problems.extend(compare_with_vote(&books, &best.vote).into_iter().map(|line| (Question::MoneyAddsUp, line)));
    problems.extend(look_for_lost(evidence, &best.history).into_iter().map(|line| (Question::NothingLost, line)));
    for claim in &evidence.claims {
        problems.extend(check_claim(claim, &books, &best.history).map(|line| (Question::WalletsAgree, line)));
    }
    problems.extend(check_told(evidence, &best.history));
    problems.extend(check_pace(evidence).into_iter().map(|line| (Question::KeptGoing, line)));

    let events = || best.history[2..].iter().flat_map(|entry| &entry.events);
    let is_private = |event: &&Event| match **event {
        Event::RingPayment { .. } => true,
        _ => false,
    };
    Verdict {
        problems,
        money: Money {
            opened: books.opened,
            earned: books.earned,
            open: books.open.values().sum(),
            waiting: books.waiting(),
            in_programs: books.in_programs,
            hidden: books.hidden,
            staked: books.staked(),
            fees: books.fees,
            destroyed: books.destroyed,
        },
        settled: (best.history.len() as u64).checked_sub(3),
        written: events().count(),
        private: events().filter(is_private).count(),
    }
}

/// Find the history that enough voters pledged themselves to, by going back from there. Nothing in the file is
/// believed because of its place.
fn read_copy(network: &Network, who: &str, path: &PathBuf) -> (Option<Copy>, Vec<String>) {
    let mut problems = vec![];
    let name = match read(path) {
        Ok(ref bytes) if bytes.len() >= MARK_BYTES + 32 => {
            Hash::clone_from_slice(&bytes[MARK_BYTES..MARK_BYTES + 32])
        }
        Ok(_) => return (None, vec!["this file is too short to be a ledger".to_string()]),
        Err(err) => return (None, vec![format!("its ledger can't be read: {}", err)]),
    };
    let (contents, damage) = match LedgerFile::look(path, &name) {
        Ok(found) => found,
        Err(err) => return (None, vec![err.to_string()]),
    };
    problems.extend(damage.iter().map(|damage| {
        format!("{} bytes are damaged from byte {} on, after {} good turns", damage.bytes, damage.place,
            damage.good_before)
    }));
    let votes = SettledFile::new(path).look(&name).ok().and_then(|(_, settled)| settled);
    let votes = match votes {
        Some(settled) => settled.proving,
        None => {
            problems.push("the votes next to it are missing or can't be read".to_string());
            return (None, problems);
        }
    };

    let turns: HashMap<Hash, &Turn> = contents.turns.iter()
        .filter_map(|(_, saved)| Some((saved.turn.entries.last()?.id, &saved.turn)))
        .collect();
    let mut choices: Vec<&SignedVote> = vec![];
    for vote in &votes {
        if !choices.iter().any(|other| other.choice() == vote.choice()) {
            choices.push(vote);
        }
    }
    choices.sort_by_key(|vote| vote.slot);
    for vote in choices.into_iter().rev() {
        let history = match follow_back(network, &turns, &vote.id) {
            Ok(history) => history,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        // Who counts may have changed on the way, and only the history says how.
        let turn = (history.len() as u64).saturating_sub(3);
        let books = SecondBooks::count(&history, &network.stakes());
        let voters = books.voters_at(turn);
        let mut signers = HashSet::new();
        let mut agree = 0;
        for one in votes.iter().filter(|one| one.choice() == vote.choice() && one.is_pledge()) {
            if signers.insert(one.voter) {
                agree += voters.get(&one.voter).map_or(0, |stake| *stake as u128);
            }
        }
        let all: u128 = voters.values().map(|stake| *stake as u128).sum();
        if agree * 3 > all * 2 {
            let copy = Copy { who: who.to_string(), vote: vote.clone(), history };
            return (Some(copy), problems);
        }
        problems.push(format!("the votes for turn {} have {} of {} behind them, and that isn't enough", turn, agree, all));
    }
    problems.push("nothing in it is settled".to_string());
    (None, problems)
}

/// All entries from the opening up to this one.
fn follow_back(network: &Network, turns: &HashMap<Hash, &Turn>, end: &Hash) -> Result<Vec<Entry>, String> {
    let start = network.opening.last().map(|entry| entry.id).unwrap_or_default();
    let (mut way, mut place) = (vec![], *end);
    while place != start {
        let turn = turns.get(&place).ok_or_else(|| match way.last() {
            Some(&last) => {
                let last: &Turn = last;
                format!("the turn before turn {} is missing", last.number)
            }
            None => format!("the voters settled a turn with the id {}, and it isn't in there", short(&place)),
        })?;
        if way.len() > turns.len() || turn.after == place {
            return Err("its turns go around in a circle".to_string());
        }
        way.push(*turn);
        place = turn.after;
    }
    let turns = way.into_iter().rev().flat_map(|turn| turn.entries.iter().cloned());
    Ok(network.opening.iter().cloned().chain(turns).collect())
}

fn sha(parts: &[&[u8]]) -> Hash {
    let mut hasher = Sha256::default();
    parts.iter().for_each(|part| hasher.input(part));
    hasher.result()
}

/// Does this entry follow from the one before? Empty turns are only hashes. What is in a turn goes into the last one.
fn follows(entry: &Entry, before: &Hash) -> bool {
    if entry.num_hashes == 0 && entry.events.is_empty() && entry.id != *before {
        return entry.id == sha(&[before, b"loomi nobody was there"]);
    }
    let seals: Vec<u8> = entry.events.iter().flat_map(|event| event.seal()).collect();
    let mut id = *before;
    for _ in (!seals.is_empty()) as u64..entry.num_hashes {
        id = sha(&[&id]);
    }
    entry.id == if seals.is_empty() { id } else { sha(&[&id, &seals]) }
}

/// The hashes, the length of the turns, and everything that somebody signed or proved.
fn check_entries(network: &Network, history: &[Entry]) -> Vec<String> {
    let mut problems = vec![];
    let good_hashes: Vec<bool> = (0..history.len()).into_par_iter().map(|i| {
        let before = if i == 0 { network.seed } else { history[i - 1].id };
        let has_length = i < 2 || history[i].num_hashes == network.hashes_per_turn
            || (history[i].num_hashes == 0 && history[i].events.is_empty());
        has_length && follows(&history[i], &before)
    }).collect();
    if let Some(i) = good_hashes.iter().position(|is_good| !is_good) {
        problems.push(format!("turn {}: its hashes don't follow from the turn before", i as i64 - 2));
    }
    let period = history.get(1).map_or(1, ::price::period_in);
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), period);
    let events: Vec<(u64, &Event)> = history.iter().enumerate().skip(2)
        .flat_map(|(i, entry)| entry.events.iter().map(move |event| (i as u64 - 2, event)))
        .collect();
    let bad: Vec<String> = events.par_iter().filter_map(|&(turn, event)| {
        if !event.verify() {
            return Some(format!("turn {}: a signature or a proof in it is wrong", turn));
        }
        if network.is_stamped && !stamps.allows(event, turn) {
            return Some(format!("turn {}: something in it is for another network or another time", turn));
        }
        None
    }).collect();
    problems.extend(bad);
    problems
}

/// The voters signed what everyone had at the end. If they counted something else than this did, one of us is wrong.
fn compare_with_vote(books: &SecondBooks, vote: &SignedVote) -> Vec<String> {
    let mut problems = vec![];
    let open: HashMap<PublicKey, i64> = books.open.iter().map(|(owner, tokens)| (*owner, *tokens as i64)).collect();
    if vote.balances != Some(BalanceTree::new(&open).root()) {
        problems.push("the voters signed other balances than the ones that come out here".to_string());
    }
    if vote.holdings != Some(holding::tree(&books.coins, &books.programs).root()) {
        problems.push("the voters signed other coins or programs than the ones that come out here".to_string());
    }
    problems
}

fn look_for_lost(evidence: &Evidence, history: &[Entry]) -> Vec<String> {
    let mut problems = vec![];
    for seen in &evidence.sightings {
        let entry = history.get(seen.turn as usize + 2);
        if entry.map_or(true, |entry| entry.id != seen.id) {
            problems.push(format!("{} had settled turn {} when it was turn {}, and now the history has something else \
                there", seen.who, seen.turn, seen.at));
        }
    }
    let seals: HashSet<Vec<u8>> = history.iter().flat_map(|entry| &entry.events).map(|event| event.seal()).collect();
    for (who, seal) in &evidence.proven {
        if !seals.contains(seal) {
            problems.push(format!("{} had proof of a payment that isn't there any more", who));
        }
    }
    problems
}

/// A hidden coin that somebody got.
struct Found {
    tokens: u64,
    mark: KeyImage,
    /// Is it their own money? That is the change from a payment of theirs, or what somebody hid.
    is_change: bool,
}

/// Find the coins of this wallet with its keys, spent or not.
fn coins_of(claim: &Claim, history: &[Entry]) -> Vec<Found> {
    let (mut found, mut marks) = (vec![], HashSet::new());
    for event in history.iter().flat_map(|entry| &entry.events) {
        let (coins, is_change): (Vec<_>, bool) = match *event {
            Event::HiddenDeposit(ref deposit) => {
                (deposit.note.iter().map(|note| (*note, deposit.coin)).collect(), deposit.from == claim.owner)
            }
            Event::RingPayment { ref payment, .. } => {
                let outputs = payment.hidden.payment.outputs.iter().map(|output| output.amount);
                let coins = payment.hidden.notes.iter().cloned().zip(outputs).collect();
                (coins, payment.images().any(|image| marks.contains(&image)))
            }
            _ => continue,
        };
        for (note, coin) in coins {
            if let Some((coin, key)) = note.open(&claim.keys, &coin) {
                let mark = KeyImage::new(&key);
                if marks.insert(mark) {
                    found.push(Found { tokens: coin.tokens, mark, is_change });
                }
            }
        }
    }
    found
}

/// Did every payment get there, and only once?
fn check_told(evidence: &Evidence, history: &[Entry]) -> Vec<(Question, String)> {
    let mut problems = vec![];
    for claim in &evidence.claims {
        let secret = coins_of(claim, history).into_iter().filter(|coin| !coin.is_change).map(|coin| coin.tokens);
        let open = history.iter().skip(2).flat_map(|entry| &entry.events).filter_map(|event| match *event {
            Event::Transaction(ref tr) => match tr.plan {
                Plan::Pay(ref payment) if payment.to == claim.owner => Some(payment.tokens as u64),
                _ => None,
            },
            _ => None,
        });
        let came_in: Vec<u64> = secret.chain(open).collect();
        for told in evidence.told.iter().filter(|told| told.to == claim.who) {
            match came_in.iter().filter(|tokens| **tokens == told.tokens).count() {
                0 if told.is_sure => problems.push((Question::NothingLost,
                    format!("{} was told that {} is paid to {}, and it never came in", told.from, told.tokens,
                        told.to))),
                0 | 1 => {}
                count => problems.push((Question::NothingTwice,
                    format!("{} paid {} to {} once, and it came in {} times", told.from, told.tokens, told.to,
                        count))),
            }
        }
    }
    problems
}

/// What a machine settled last, by the file next to its ledger. It can be on. None if there is nothing yet.
pub fn look_at(who: &str, at: u64, ledger: &Path) -> Option<Sighting> {
    let mut start = [0; MARK_BYTES + 32];
    File::open(ledger).and_then(|mut file| file.read_exact(&mut start)).ok()?;
    let name = Hash::clone_from_slice(&start[MARK_BYTES..]);
    let settled = SettledFile::new(ledger).look(&name).ok()?.1?;
    let vote = settled.proving.iter().max_by_key(|vote| vote.slot)?;
    Some(Sighting { who: who.to_string(), at, turn: vote.slot.checked_sub(1)?, id: vote.id })
}

/// Leave out the coins that left their mark, and count the rest.
fn check_claim(claim: &Claim, books: &SecondBooks, history: &[Entry]) -> Option<String> {
    let coins = coins_of(claim, history);
    let secret = coins.iter().filter(|coin| !books.marks.contains(&coin.mark)).map(|coin| coin.tokens).sum::<u64>();
    let open = books.open.get(&claim.owner).cloned().unwrap_or(0);
    if (open, secret) == (claim.open as i128, claim.secret) {
        return None;
    }
    Some(format!("{} says {} open and {} in secret, and in the ledger it is {} and {}", claim.who, claim.open,
        claim.secret, open, secret))
}

/// While enough machines were on, was there always something new that was settled?
fn check_pace(evidence: &Evidence) -> Vec<String> {
    let mut problems = vec![];
    for &(from, to) in &evidence.awake {
        // It gets some time in the beginning.
        let start = from + evidence.patience;
        let during: Vec<&Sighting> =
            evidence.sightings.iter().filter(|seen| seen.at >= start && seen.at <= to).collect();
        if during.is_empty() && to >= start {
            problems.push(format!("nobody saw anything settled from turn {} to turn {}", from, to));
        }
        // One machine alone can be behind. The network stands still if all of them are.
        let mut times: Vec<u64> = during.iter().map(|seen| seen.at).collect();
        times.sort();
        times.dedup();
        let late = times.into_iter().find(|at| {
            let newest = during.iter().filter(|seen| seen.at == *at).map(|seen| seen.turn).max();
            newest.map_or(false, |turn| turn + evidence.patience < *at)
        });
        if let Some(at) = late {
            let turn = during.iter().filter(|seen| seen.at == at).map(|seen| seen.turn).max().unwrap_or(0);
            problems.push(format!("in turn {} enough machines were on, and only turn {} was settled", at, turn));
        }
    }
    problems
}
