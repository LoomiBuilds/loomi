//! The `stake_book` crate keeps the money that machines put up. Whoever has a stake can lose it, so
//! others have a reason to believe them. It is money from the ledger, and everyone reads the same
//! ledger, so all come to the same stakes.
//!
//! Everything here goes by the periods of the `stamp`. Who counts only changes when those who count
//! now have confirmed it: more than two thirds of them have to vote in the period after somebody put
//! in or took out, and the votes have to be in the ledger. The change counts two periods after that one
//! began, so it is known long before. Without this, some machines that lost touch with
//! the rest could give themselves more stake until they were enough alone, and there would be two
//! networks. Ethereum also changes its voters only by what is final. If too few vote, nothing
//! changes, and the next period tries again.
//!
//! What somebody takes out stays locked for `LOCKED` periods after it stopped counting. A cheat would
//! leave before the proof arrives otherwise.
//!
//! Machines earn something for each period in which they were there. The proof of that is a vote:
//! each can have one written down in every period, for a turn of that same period. It has made these
//! votes anyway, so it signs nothing new, and one for a turn that isn't in this history doesn't count.
//! Ethereum pays for votes like this too. The opening says how many tokens are made for that in a
//! period, and they are shared by stake. The share of someone who wasn't there isn't made at all, so
//! nobody gains by keeping somebody else's vote out.
//!
//! Staying off costs a little of the stake too. For each period that a machine misses, it loses as much
//! as it would have earned, and that money is gone. This is Ethereum's idea as well. Here the first
//! period in a row that it misses is free, so that nobody loses anything by starting a machine
//! again. So who is there only every other period loses no stake, but earns half as much. Someone who
//! is gone for good counts for less and less.
//!
//! This only happens in periods that more than two thirds confirmed. If fewer can be heard, some are
//! probably cut off, and nobody can tell which side is at fault. Ethereum takes more and more from the
//! silent ones then, until the others are enough. Here the network waits for them, because
//! both sides could do that to each other, and there would be two networks.
//!
//! These tokens are new. So where machines earn something, there gets to be more money, and everyone
//! can see how much. They don't come from the fees, or a big machine could fill turns with its own
//! payments and get a part of that back.
//!
//! None of this can be private. Everyone sees which machine has how much at stake, when it was there
//! and what it earned.
//!
//! Who has a turn is drawn from these stakes too, always with the seed of the network. Somebody who
//! joins could try many keys until one gets the turns they want. This doesn't prevent that.
//!
//! Somebody who only knows the opening can follow the voters from there, see `StakeBook::read` and
//! `Visitor`. Each change comes with the signatures of those who counted before.
//!
//! Whoever signed two stories is out, see `two_stories`. Anyone can show the proof, and gets a small
//! reward. Half of the liar's stake is gone at once, also if it is on its way out already. The
//! rest stays locked, and what comes back in the end depends on how many others lied around the
//! same time: it loses three times the share of the stake that lied. So a small machine that broke its
//! word by accident gets nearly half back, and a group that tries something together
//! loses all of it. This is Ethereum's idea. Here a machine with a sixth of the stake loses all of it
//! alone, because it is a sixth of what could do harm.
//!
//! The liar can't put anything in again with the same key. Until the others confirmed that it is
//! gone, it may still have a turn, but it isn't needed any more to confirm that.
//!
//! What this doesn't solve: a proof is public, so whoever has the next turn can put its own name on
//! it and take the reward. The liar loses the same in any case.

use agreement::SignedVote;
use entry::Entry;
use event::Event;
use hash::Hash;
use plan::Plan;
use price::period_in;
use signature::PublicKey;
use std::collections::{HashMap, HashSet};
use std::mem::replace;
use versions::{rules_in, Ready, Versions};

/// For how many periods stake stays locked after it stopped counting.
pub const LOCKED: u64 = 20;

/// Showing that somebody lied earns one part in this many of what the liar had.
const REWARD_PART: u64 = 32;

/// Everyone who lied loses this many times the share of all the liars.
const TOGETHER: u128 = 3;

/// It is final who counts in this period and in the next one.
const AHEAD: u64 = 2;

const NEVER: u64 = 0xffff_ffff_ffff_ffff;

/// What somebody does with their own stake. The rest is in the `Transaction`.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub enum StakeAction {
    /// Put in the `tokens` of the transaction.
    Put,
    /// Ask to get this much back.
    Take(u64),
}

impl StakeAction {
    pub fn verify(&self, tokens: i64) -> bool {
        match *self {
            StakeAction::Put => tokens > 0,
            StakeAction::Take(amount) => tokens == 0 && amount > 0,
        }
    }
}

/// Some money that was put in at once. If only some of it is taken out, it becomes two parts.
#[derive(Clone)]
struct Part {
    owner: PublicKey,
    tokens: u64,
    /// The period in which it was put in. The opening is before all of them.
    put: Option<u64>,
    /// The period in which the owner asked for it. Until then that is `NEVER`.
    taken: u64,
    /// In this period the owner gets it back.
    free: u64,
    /// How much it was before its owner lied. Zero if the owner didn't.
    was: u64,
}

/// Somebody who told two stories.
#[derive(Clone)]
struct Liar {
    owner: PublicKey,
    /// The period in which that was written down.
    period: u64,
    /// What it had in here, and what everyone had together.
    tokens: u64,
    all: u64,
}

#[derive(Clone)]
pub struct StakeBook {
    period: u64,
    /// How many tokens there are to earn in a period, for all of them together.
    reward: u64,
    /// None of this is allowed if the opening says nothing about stakes.
    is_open: bool,
    parts: Vec<Part>,
    /// Who counts from which period on, for all periods where that can't change any more.
    fixed: Vec<(u64, HashMap<PublicKey, i64>)>,
    turns: u64,
    /// The last entry of each turn in this period.
    ids: Vec<Hash>,
    /// Who was there in this period.
    here: HashSet<PublicKey>,
    /// Who missed the period before, and wasn't there since.
    away: HashSet<PublicKey>,
    earned: u64,
    liars: Vec<Liar>,
    /// What the liars lost, without the rewards, and what others lost by being off.
    destroyed: u64,
    /// Which rules count when. Those who have a stake decide about that too.
    versions: Versions,
}

/// The stakes in the opening, and what there is to earn.
pub fn stakes_in(opening: &Entry) -> Option<(&[(PublicKey, i64)], u64)> {
    let mut stakes = opening.events.iter().filter_map(|event| match *event {
        Event::FirstStakes { ref stakes, reward } => Some((&stakes[..], reward)),
        _ => None,
    });
    stakes.next()
}

/// Can a network open with these? Everyone is in there once, and somebody has to be.
pub(crate) fn are_good(stakes: &[(PublicKey, i64)]) -> bool {
    let owners: HashSet<_> = stakes.iter().map(|(owner, _)| owner).collect();
    let is_enough = stakes.iter().all(|(_, tokens)| *tokens > 0);
    !stakes.is_empty() && owners.len() == stakes.len() && is_enough
}

/// Can this change who counts?
pub(crate) fn is_about_stakes(event: &Event) -> bool {
    match *event {
        Event::Here(_) | Event::Ready(_) | Event::Caught { .. } => true,
        Event::Transaction(ref tr) => match tr.plan {
            Plan::Stake(_) => true,
            _ => false,
        },
        _ => false,
    }
}

impl StakeBook {
    pub fn new(opening: &Entry) -> Self {
        let found = stakes_in(opening);
        let (stakes, reward) = found.unwrap_or((&[], 0));
        let part = |&(owner, tokens): &(PublicKey, i64)| {
            Part { owner, tokens: tokens as u64, put: None, taken: NEVER, free: NEVER, was: 0 }
        };
        StakeBook {
            period: period_in(opening),
            reward,
            is_open: found.is_some(),
            parts: stakes.iter().map(part).collect(),
            fixed: vec![(0, stakes.iter().cloned().collect())],
            turns: 0,
            ids: vec![],
            here: HashSet::new(),
            away: HashSet::new(),
            earned: 0,
            liars: vec![],
            destroyed: 0,
            versions: Versions::new(rules_in(opening)),
        }
    }

    /// The period of the next turn.
    fn now(&self) -> u64 {
        self.turns / self.period
    }

    /// Do the stakes in the ledger decide who counts?
    pub(crate) fn is_open(&self) -> bool {
        self.is_open
    }

    /// Whose stake counts in this period, and how much it is. It is final up to the next period from
    /// now. After that, this is how it will be if nobody votes until then.
    pub fn voters(&self, period: u64) -> HashMap<PublicKey, i64> {
        self.voters_in(period).clone()
    }

    fn voters_in(&self, period: u64) -> &HashMap<PublicKey, i64> {
        let found = self.fixed.iter().rev().find(|(from, _)| *from <= period);
        &found.expect("the first ones count from the start").1
    }

    /// The same by the number of a turn.
    pub(crate) fn voters_at(&self, turn: u64) -> &HashMap<PublicKey, i64> {
        self.voters_in(turn / self.period)
    }

    /// Is it final who counts in this turn?
    pub(crate) fn is_fixed(&self, turn: u64) -> bool {
        turn / self.period < self.now() + AHEAD
    }

    /// This many turns decide who counts in this one. What is written after them comes too late.
    pub(crate) fn turns_before(&self, turn: u64) -> u64 {
        (turn / self.period + 1).saturating_sub(AHEAD) * self.period
    }

    /// The period `last` is over. If enough of its voters were there, they confirmed everything that was
    /// written before it, and that decides who counts from the next period but one. False if they
    /// weren't enough.
    fn confirm(&mut self, last: u64) -> bool {
        let voters = self.voters_in(last);
        // Without the liars. Otherwise a third of the stake could lie and then stay silent, and nobody
        // could ever go on without it.
        let honest = voters.iter().filter(|(voter, _)| !self.is_liar(voter));
        let all: u128 = honest.map(|(_, tokens)| *tokens as u128).sum();
        let here: u128 = self.here.iter().map(|voter| voters[voter] as u128).sum();
        if here * 3 <= all * 2 {
            return false;
        }
        let from = last + AHEAD;
        let mut next = HashMap::new();
        for part in self.parts.iter_mut().filter(|part| part.put.map_or(true, |put| put < last)) {
            if part.taken >= last {
                // If somebody was caught in this period, that isn't confirmed yet.
                *next.entry(part.owner).or_insert(0) += part.tokens.max(part.was) as i64;
            } else if part.free == NEVER {
                part.free = from + LOCKED;
            }
        }
        // If the only one who counts is a liar, there is nobody else to go on.
        if !next.is_empty() && *self.voters_in(from) != next {
            self.fixed.push((from, next));
        }
        let honest = self.voters_in(from).iter().filter(|(voter, _)| !self.is_liar(voter));
        let honest: HashMap<_, _> = honest.map(|(voter, stake)| (*voter, *stake)).collect();
        self.versions.confirm(last, &honest);
        true
    }

    /// A confirmed period is over, and these voters weren't there. Whoever missed the one before too
    /// loses what they would have earned. Liars have lost more than that already.
    fn miss(&mut self, absent: Vec<(PublicKey, u64)>) {
        let now_away = absent.iter().map(|(voter, _)| *voter).collect();
        let away = replace(&mut self.away, now_away);
        for (voter, share) in absent {
            if !away.contains(&voter) || self.is_liar(&voter) {
                continue;
            }
            let mut left = share;
            // Also from what is on its way out.
            for part in self.parts.iter_mut().filter(|part| part.owner == voter) {
                let lost = left.min(part.tokens);
                part.tokens -= lost;
                left -= lost;
            }
            self.destroyed += share - left;
        }
        self.parts.retain(|part| part.tokens > 0);
    }

    /// How many turns it has seen.
    pub(crate) fn turns(&self) -> u64 {
        self.turns
    }

    /// Read the next turn without knowing who has how much money. That is enough to follow the
    /// voters: a stake that nobody could pay for is never confirmed, because honest machines don't
    /// vote for a history that has it. False if this can't be in an honest history. The signatures of
    /// everything that `is_about_stakes` have to be checked before.
    pub(crate) fn read(&mut self, entry: &Entry) -> bool {
        let is_good = entry.events.iter().all(|event| match *event {
            Event::Here(ref vote) => self.count(vote),
            Event::Ready(ref ready) => self.say(ready),
            Event::Caught { ref stories, .. } => self.punish(&stories.liar()).is_some(),
            Event::Transaction(ref tr) => match tr.plan {
                Plan::Stake(StakeAction::Put) => self.put(tr.from, tr.tokens as u64),
                Plan::Stake(StakeAction::Take(tokens)) => self.take(&tr.from, tokens),
                _ => true,
            },
            _ => true,
        });
        self.end_turn(entry);
        is_good
    }

    /// All that is in here, also what doesn't count yet or any more.
    pub fn total(&self) -> u64 {
        self.parts.iter().map(|part| part.tokens).sum()
    }

    /// How many new tokens were made for the machines so far.
    pub fn earned(&self) -> u64 {
        self.earned
    }

    /// How much was lost by lying and by being off. That money is gone.
    pub fn destroyed(&self) -> u64 {
        self.destroyed
    }

    fn is_liar(&self, owner: &PublicKey) -> bool {
        self.liars.iter().any(|liar| liar.owner == *owner)
    }

    /// Does this one have something to lose, and hasn't been punished yet?
    pub(crate) fn can_punish(&self, liar: &PublicKey) -> bool {
        !self.is_liar(liar) && self.parts.iter().any(|part| part.owner == *liar)
    }

    /// Take half of all that the liar has in here, and send it away. Whether it really lied is checked
    /// elsewhere. Returns the reward for whoever showed it, or None if this isn't possible.
    pub(crate) fn punish(&mut self, liar: &PublicKey) -> Option<u64> {
        if !self.can_punish(liar) {
            return None;
        }
        let (period, all) = (self.now(), self.total());
        let (mut tokens, mut lost) = (0, 0);
        for part in self.parts.iter_mut().filter(|part| part.owner == *liar) {
            tokens += part.tokens;
            lost += part.tokens - part.tokens / 2;
            part.was = part.tokens;
            part.tokens /= 2;
            part.taken = part.taken.min(period);
            // If it was locked for a while already, that starts again.
            if part.free != NEVER {
                part.free = part.free.max(period + LOCKED);
            }
        }
        self.liars.push(Liar { owner: *liar, period, tokens, all });
        self.here.remove(liar);
        let reward = (tokens / REWARD_PART).max(1);
        self.destroyed += lost - reward;
        Some(reward)
    }

    /// How much of this part comes back in the end. Everyone who lied up to `LOCKED` periods before or
    /// after this one counts. It isn't given back before that is over.
    fn left_of(&self, part: &Part) -> u64 {
        let liar = match self.liars.iter().find(|liar| liar.owner == part.owner) {
            Some(liar) => liar,
            None => return part.tokens,
        };
        let near = |other: &&Liar| {
            other.period <= liar.period + LOCKED && liar.period <= other.period + LOCKED
        };
        let together: u128 = self.liars.iter().filter(near).map(|liar| liar.tokens as u128).sum();
        let more = part.was as u128 * together * TOGETHER / (liar.all as u128).max(1);
        part.tokens - more.min(part.tokens as u128) as u64
    }

    /// The caller takes the tokens from the owner. False if this network has no stakes, or if the
    /// owner lied before.
    ///
    /// Also if there would be more in here than anybody can count. No ledger with real money in it gets there. But
    /// `read` is for turns that nobody checked yet, and a liar can write any number into those. The sums in here
    /// ran over then, and that stopped the wallet that read them.
    pub(crate) fn put(&mut self, owner: PublicKey, tokens: u64) -> bool {
        let is_countable = self.total().checked_add(tokens).map_or(false, |all| all <= i64::max_value() as u64);
        let may_put = is_countable && self.can_put(&owner);
        if may_put {
            let put = Some(self.now());
            self.parts.push(Part { owner, tokens, put, taken: NEVER, free: NEVER, was: 0 });
        }
        may_put
    }

    /// Can this one put something in?
    pub(crate) fn can_put(&self, owner: &PublicKey) -> bool {
        self.is_open && !self.is_liar(owner)
    }

    /// What this one has in here: how much of it stays, and how much is on its way out.
    pub(crate) fn stake_of(&self, owner: &PublicKey) -> (u64, u64) {
        let (mut stays, mut leaves) = (0, 0);
        for part in self.parts.iter().filter(|part| part.owner == *owner) {
            if part.taken == NEVER {
                stays += part.tokens;
            } else {
                leaves += part.tokens;
            }
        }
        (stays, leaves)
    }

    /// Not if the owner doesn't have so much in here that isn't on its way out already, or if nobody
    /// would be left. Without anyone who counts, there would never be another turn.
    pub(crate) fn can_take(&self, owner: &PublicKey, tokens: u64) -> bool {
        let staying = self.parts.iter().filter(|part| part.taken == NEVER);
        let all: u64 = staying.map(|part| part.tokens).sum();
        tokens <= self.stake_of(owner).0 && tokens < all
    }

    /// False if it `can_take` nothing like that.
    pub(crate) fn take(&mut self, owner: &PublicKey, tokens: u64) -> bool {
        if !self.can_take(owner, tokens) {
            return false;
        }
        let is_theirs = |part: &&mut Part| part.owner == *owner && part.taken == NEVER;
        let taken = self.now();
        let mut left = tokens;
        let mut leaving = vec![];
        // The newest goes first.
        for part in self.parts.iter_mut().rev().filter(is_theirs) {
            let tokens = left.min(part.tokens);
            left -= tokens;
            part.tokens -= tokens;
            leaving.push(Part { owner: *owner, tokens, taken, ..part.clone() });
        }
        self.parts.extend(leaving);
        self.parts.retain(|part| part.tokens > 0);
        true
    }

    /// Does this vote show that somebody with a stake is there, and is it the first one in this
    /// period? Whether its signature is good is checked elsewhere.
    pub(crate) fn is_news(&self, vote: &SignedVote) -> bool {
        // The slot of a vote is one more than the number of its turn.
        let first = self.now() * self.period + 1;
        let place = vote.slot.checked_sub(first);
        let id = place.and_then(|place| self.ids.get(place as usize));
        id == Some(&vote.id) && !self.here.contains(&vote.voter) && !self.is_liar(&vote.voter)
            && self.voters_in(self.now()).contains_key(&vote.voter)
    }

    /// Write down that somebody was there. False if this isn't news.
    pub(crate) fn count(&mut self, vote: &SignedVote) -> bool {
        self.is_news(vote) && self.here.insert(vote.voter)
    }

    /// May this one say which rules it knows, and is it news? Whether the signature is good is checked
    /// elsewhere.
    pub(crate) fn can_say(&self, ready: &Ready) -> bool {
        self.is_open
            && !self.is_liar(&ready.voter)
            && self.voters_in(self.now()).contains_key(&ready.voter)
            && self.versions.is_news(ready, self.now())
    }

    /// Write down which rules somebody knows. False if it can't be said.
    pub(crate) fn say(&mut self, ready: &Ready) -> bool {
        let can_say = self.can_say(ready);
        if can_say {
            self.versions.note(ready, self.now());
        }
        can_say
    }

    /// What this one said last about the rules that it knows.
    pub(crate) fn version_of(&self, voter: &PublicKey) -> u32 {
        self.versions.of(voter)
    }

    /// The version of the rules that count in this turn. It is final for the next few periods.
    pub fn version_at(&self, turn: u64) -> u32 {
        self.versions.at(turn / self.period)
    }

    /// The first turn with new rules, and their version, if there is a change to come.
    pub fn next_version(&self) -> Option<(u64, u32)> {
        let coming = self.versions.coming(self.now());
        coming.map(|(period, version)| (period * self.period, version))
    }

    /// The first turn with rules that somebody who knows them up to `version` doesn't know. None if no
    /// change like that is written down.
    pub(crate) fn first_beyond(&self, version: u32) -> Option<(u64, u32)> {
        let found = self.versions.first_beyond(version);
        found.map(|(period, version)| (period * self.period, version))
    }

    /// Count a turn after its events. Returns who gets how much. That is something only at the end
    /// of a period: what they earned in it, and the stake that isn't locked any more.
    pub(crate) fn end_turn(&mut self, entry: &Entry) -> Vec<(PublicKey, u64)> {
        if !self.is_open {
            return vec![];
        }
        let period = self.now();
        self.ids.push(entry.id);
        self.turns += 1;
        if self.now() == period {
            return vec![];
        }
        let voters = self.voters(period);
        let all: u128 = voters.values().map(|tokens| *tokens as u128).sum();
        let share = |tokens: i64| (self.reward as u128 * tokens as u128 / all.max(1)) as u64;
        let shares = voters.into_iter().map(|(voter, tokens)| (voter, share(tokens)));
        let (mut paid, absent): (Vec<_>, Vec<_>) =
            shares.partition(|(voter, _)| self.here.contains(voter));
        self.earned += paid.iter().map(|(_, tokens)| tokens).sum::<u64>();
        for voter in &self.here {
            self.away.remove(voter);
        }
        // The next period has to confirm what they lose now, so this comes after.
        if self.confirm(period) {
            self.miss(absent);
        }
        self.ids.clear();
        self.here.clear();
        let now = self.now();
        let (free, locked): (Vec<Part>, Vec<Part>) =
            self.parts.drain(..).partition(|part| part.free <= now);
        self.parts = locked;
        for part in free {
            let left = self.left_of(&part);
            self.destroyed += part.tokens - left;
            paid.push((part.owner, left));
        }
        paid
    }
}
