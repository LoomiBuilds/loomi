//! The `second_books` crate counts all the money in a history a second time. The machines do that with the
//! `accountant`, the `price` and the `stake_book`. If one of those was wrong, all machines would be wrong
//! together, and nobody would notice. So this uses none of them. The rules are the same, and they are written
//! down again here from how those three describe them.
//!
//! It never refuses anything, because what it reads has happened already. It goes on counting and says what was
//! wrong. All money is always in one of these places: open, waiting for a signature or a date, in a program,
//! in a market, hidden, put up as stake, paid as a fee, or destroyed.
//!
//! What it doesn't do by itself: programs run in the same `program_book` as on the machines, and coins that people
//! made are counted by the same `user_coin`. What their markets pay is worked out twice, see `second_market`.

use bincode::serialized_size;
use chrono::prelude::*;
use coin_name::CoinName;
use coin_ring::Member;
use commitment::Commitment;
use entry::Entry;
use event::Event;
use explorer::{coin_names, short};
use hash::Hash;
use machine::MAX_TURN_BYTES;
use one_time_address::OneTimeAddress;
use packed;
use plan::{Plan, Witness};
use pool::{Order, Side};
use program_book::ProgramBook;
use ring_payment::RingPayment;
use ring_signature::KeyImage;
use second_market::{Paid, SecondMarket};
use signature::{PublicKey, Signature};
use stake_book::StakeAction;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use transaction::Transaction;
use two_stories::TwoStories;
use user_coin::{CoinAction, CoinBook};

/// How long stake stays locked, in periods.
const LOCKED: u64 = 20;

/// So many periods after the one in which enough confirmed it, new rules begin to count.
const NOTICE: u64 = 6;

/// From this version on, nobody may make a hidden coin without an address, or show which one they use.
const NO_BARE_COINS: u32 = 2;

/// From this version on, a coin that somebody makes can have a name.
const NAMES: u32 = 3;

/// From this version on, a coin can have a market.
const MARKETS: u32 = 4;

/// From this version on, a turn may not be longer than this many bytes. A wallet couldn't read it.
const SHORT_TURNS: u32 = 5;
const LONGEST: usize = 57_600;

/// From this version on, a market settles its orders in every turn.
const NO_ROUNDS: u32 = 6;

/// From this version on, no new coin may be called like a million threads. A network that opens with it also counts that way.
const LOOMS: u32 = 7;

/// Is this one of the words for the network's own money? A zero looks like an O.
fn is_loom(word: &str) -> bool {
    ["LOOM", "LOOMS"].contains(&&word.replace('0', "O").to_uppercase()[..])
}

/// What kind of thing went wrong.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Wrong {
    /// Something was used or made a second time.
    Twice,
    Money,
    /// The rules of that time don't allow it, or whoever said it has no say.
    Rules,
    /// This can't tell whether it is right.
    Unknown,
}

pub type Voters = BTreeMap<PublicKey, u64>;

/// Some stake that was put up at once.
struct Lump {
    owner: PublicKey,
    tokens: i128,
    /// The period in which it was put up. The first ones were there before.
    since: Option<u64>,
    asked_back: Option<u64>,
    comes_back: Option<u64>,
    /// What it was before its owner was caught.
    before_caught: Option<i128>,
}

struct Culprit {
    owner: PublicKey,
    period: u64,
    had: i128,
    all: i128,
}

/// A private payment whose rings somebody still has to check, with the coins in them.
pub struct Rings<'a> {
    pub turn: u64,
    pub payment: &'a RingPayment,
    pub message: &'a Hash,
    pub members: Vec<Vec<Member>>,
}

/// How busy the markets were.
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub struct Traded {
    pub markets: usize,
    /// How often orders were settled together, at one price.
    pub rounds: usize,
    pub orders: usize,
}

pub struct SecondBooks<'a> {
    /// How much there was at the start, the first stakes too.
    pub opened: i128,
    /// New tokens that machines earned.
    pub earned: i128,
    pub open: HashMap<PublicKey, i128>,
    waiting: HashMap<Signature, (i128, Plan)>,
    pub in_programs: i128,
    /// In the pools, and what buyers brought that isn't settled yet.
    pub in_markets: i128,
    markets: BTreeMap<Signature, SecondMarket>,
    has_rounds: bool,
    pub traded: Traded,
    pub hidden: i128,
    pub fees: i128,
    pub destroyed: i128,
    lumps: Vec<Lump>,

    pub coins: CoinBook,
    pub programs: ProgramBook,
    made: HashMap<[u8; 32], Option<OneTimeAddress>>,
    pub marks: HashSet<KeyImage>,
    signed: HashSet<Signature>,
    pub rings: Vec<Rings<'a>>,

    /// Who gets the first money, and tells the time.
    source: Option<PublicKey>,
    clock: DateTime<Utc>,
    least: u128,
    /// The price in each period, as far as it is known.
    prices: Vec<u128>,
    bytes: u128,
    period: u64,
    reward: i128,
    has_stakes: bool,
    /// Who counts from which period on.
    voters: Vec<(u64, Voters)>,
    here: HashSet<PublicKey>,
    missed: HashSet<PublicKey>,
    culprits: Vec<Culprit>,
    /// Which rules count from which period on, and which ones each voter said last that it knows, and when.
    rules: Vec<(u64, u32)>,
    knows: BTreeMap<PublicKey, (u32, u64)>,
    /// The turn that is being read.
    turn: u64,
    has_leak: bool,
    pub problems: Vec<(Wrong, String)>,
}

impl<'a> SecondBooks<'a> {
    /// Count a whole history. The first two entries are its opening. `stakes` are the ones that count if the opening
    /// says nothing about them.
    pub fn count(history: &'a [Entry], stakes: &HashMap<PublicKey, i64>) -> Self {
        let mut books = Self::open(history, stakes);
        for (i, entry) in history.iter().enumerate().skip(2) {
            books.turn = i as u64 - 2;
            if books.has_rounds && books.rules_now() >= NO_ROUNDS {
                books.has_rounds = false;
                books.coins.settle_every_turn();
                books.markets.values_mut().for_each(SecondMarket::end_rounds);
            }
            for event in &entry.events {
                books.read(event, history);
            }
            books.end_turn(entry);
        }
        books
    }

    fn open(history: &[Entry], stakes: &HashMap<PublicKey, i64>) -> Self {
        let mut books = SecondBooks {
            opened: 0,
            earned: 0,
            open: HashMap::new(),
            waiting: HashMap::new(),
            in_programs: 0,
            in_markets: 0,
            markets: BTreeMap::new(),
            has_rounds: true,
            traded: Traded::default(),
            hidden: 0,
            fees: 0,
            destroyed: 0,
            lumps: vec![],
            coins: CoinBook::default(),
            programs: ProgramBook::default(),
            made: HashMap::new(),
            marks: HashSet::new(),
            signed: HashSet::new(),
            rings: vec![],
            source: None,
            clock: Utc.timestamp(0, 0),
            least: 0,
            prices: vec![],
            bytes: 0,
            period: 600,
            reward: 0,
            has_stakes: false,
            voters: vec![(0, stakes.iter().map(|(owner, stake)| (*owner, (*stake).max(0) as u64)).collect())],
            here: HashSet::new(),
            missed: HashSet::new(),
            culprits: vec![],
            rules: vec![(0, 1)],
            knows: BTreeMap::new(),
            turn: 0,
            has_leak: false,
            problems: vec![],
        };
        for event in history.iter().take(2).flat_map(|entry| &entry.events) {
            match *event {
                Event::Transaction(ref tr) if books.source.is_none() => {
                    books.opened += tr.tokens as i128;
                    books.source = Some(tr.from);
                    books.signed.insert(tr.sig);
                    books.give(tr.from, tr.tokens as i128);
                }
                Event::Price(price) => books.least = price as u128,
                Event::Period(turns) => books.period = turns.max(1),
                Event::FirstStakes { ref stakes, reward } => {
                    books.has_stakes = true;
                    books.reward = reward as i128;
                    books.voters = vec![(0, stakes.iter().map(|(owner, stake)| (*owner, *stake as u64)).collect())];
                    for &(owner, tokens) in stakes {
                        books.opened += tokens as i128;
                        books.lumps.push(Lump::new(owner, tokens as i128, None));
                    }
                }
                Event::Rules(version) => books.rules = vec![(0, version)],
                _ => books.wrong(Wrong::Unknown, "the opening has something in it that doesn't belong there"),
            }
        }
        books.prices = vec![books.least; 2];
        if books.counts_in_looms() {
            books.coins.count_in_looms();
        }
        books
    }

    fn wrong<T: Into<String>>(&mut self, what: Wrong, problem: T) {
        self.problems.push((what, format!("turn {}: {}", self.turn, problem.into())));
    }

    fn give(&mut self, to: PublicKey, tokens: i128) {
        *self.open.entry(to).or_insert(0) += tokens;
    }

    /// This happens in any case. If there isn't enough, it was money out of nothing.
    fn take(&mut self, from: PublicKey, tokens: i128) {
        self.give(from, -tokens);
        let left = self.open[&from];
        if tokens < 0 || left < 0 {
            self.wrong(Wrong::Money, format!("{} pays {}, and is {} short", short(&from), tokens, -left));
        }
    }

    pub fn waiting(&self) -> i128 {
        self.waiting.values().map(|(tokens, _)| tokens).sum()
    }

    pub fn staked(&self) -> i128 {
        self.lumps.iter().map(|lump| lump.tokens).sum()
    }

    /// Everyone who ever counted or has something at stake.
    pub fn owners(&self) -> BTreeSet<PublicKey> {
        let counted = self.voters.iter().flat_map(|(_, voters)| voters.keys().cloned());
        counted.chain(self.lumps.iter().map(|lump| lump.owner)).collect()
    }

    /// What this one put up and didn't get back yet, also if it asked for it.
    pub fn staked_by(&self, owner: &PublicKey) -> i128 {
        self.lumps.iter().filter(|lump| lump.owner == *owner).map(|lump| lump.tokens).sum()
    }

    /// Did a market pay out more than came in, and are there as many of each of their coins as were made? Coins can be
    /// with somebody, in the market, in an offer or in a program.
    pub fn look_into_markets(&self) -> Vec<String> {
        let mut problems = vec![];
        let mut there: HashMap<Signature, u128> = HashMap::new();
        for (coin, _, amount) in self.coins.iter() {
            *there.entry(coin).or_insert(0) += u128::from(amount);
        }
        for (coin, market) in &self.markets {
            if market.threads_here() < 0 {
                problems.push(format!("the market of the coin {} paid out {} more than anybody brought", short(coin),
                    -market.threads_here()));
            }
            let in_programs: u128 = self.programs.iter().map(|(_, program)| program.coins(coin) as u128).sum();
            let all = there.get(coin).cloned().unwrap_or(0) + market.coins_here() + in_programs
                + u128::from(self.coins.in_offers(coin));
            let made = self.coins.about(coin).map_or(0, |coin| u128::from(coin.supply));
            if all != made {
                problems.push(format!("there are {} of the coin {}, and {} were made", all, short(coin), made));
            }
        }
        let inside: i128 = self.markets.values().map(SecondMarket::threads_here).sum();
        if inside != self.in_markets {
            problems.push(format!("there should be {} in the markets, and {} are there", self.in_markets, inside));
        }
        problems
    }

    /// Everything that can be found, wherever it is.
    pub fn found(&self) -> i128 {
        self.open.values().sum::<i128>() + self.waiting() + self.in_programs + self.in_markets + self.hidden
            + self.staked() + self.fees + self.destroyed
    }

    /// Whose stake counts in this turn.
    pub fn voters_at(&self, turn: u64) -> &Voters {
        self.voters_in(turn / self.period)
    }

    /// Everyone who ever counted, and from which turn on.
    pub fn changes(&self) -> Vec<(u64, Voters)> {
        self.voters.iter().map(|(from, voters)| (from * self.period, voters.clone())).collect()
    }

    /// The turn from which on each version of the rules counts. The first one is there from the start.
    pub fn rules(&self) -> Vec<(u64, u32)> {
        self.rules.iter().map(|(from, version)| (from * self.period, *version)).collect()
    }

    fn rules_now(&self) -> u32 {
        let now = self.turn / self.period;
        self.rules.iter().filter(|(from, _)| *from <= now).map(|(_, version)| *version).max().unwrap_or(1)
    }

    fn voters_in(&self, period: u64) -> &Voters {
        &self.voters.iter().rev().find(|(from, _)| *from <= period).expect("the first count from the start").1
    }

    // What things cost.

    /// The price of the period in its stamp. What has none pays the one of now.
    fn price_of(&mut self, event: &Event) -> i128 {
        if self.least == 0 {
            return 0;
        }
        let period = match event.last_id() {
            Some(id) => {
                let mut number = [0; 4];
                number.copy_from_slice(&id[..4]);
                u32::from_be_bytes(number) as u64
            }
            None => self.turn / self.period,
        };
        match self.prices.get(period as usize).cloned() {
            Some(price) => price as i128,
            None => {
                self.wrong(Wrong::Money, "something pays the price of a time that hasn't come yet");
                self.least as i128
            }
        }
    }

    /// One step for every 4096 bytes that are begun.
    fn fee_by_size(&mut self, event: &Event) -> i128 {
        let bytes = serialized_size(event).unwrap() as i128;
        self.price_of(event) * ((bytes + 4_095) / 4_096)
    }

    /// The price moves by an eighth at most. A period in which half of the room is used changes nothing.
    fn next_price(&mut self) {
        let half = self.period as u128 * MAX_TURN_BYTES as u128 / 2;
        let old = self.prices[self.prices.len() - 1];
        let part = |far: u128| {
            let (whole, all) = (old * far, half * 8);
            whole / all + (whole % all != 0) as u128
        };
        let new = if self.bytes > half {
            (old + part(self.bytes - half)).min(u64::max_value() as u128)
        } else {
            old.saturating_sub(part(half - self.bytes))
        };
        self.prices.push(new.max(self.least));
        self.bytes = 0;
    }

    // What happened.

    fn read(&mut self, event: &'a Event, history: &[Entry]) {
        match *event {
            Event::Transaction(ref tr) => self.pay(event, tr),
            Event::Signature { from, tx_sig, .. } => {
                let fee = self.fee_by_size(event);
                self.take(from, fee);
                self.fees += fee;
                if !self.waiting.contains_key(&tx_sig) {
                    self.wrong(Wrong::Twice, format!("{} signs for a payment that doesn't wait", short(&from)));
                }
                self.witness(&Witness::Signature(from), Some(tx_sig));
            }
            Event::Timestamp { from, dt, .. } => {
                let fee = self.fee_by_size(event);
                self.take(from, fee);
                self.fees += fee;
                if Some(from) != self.source || dt <= self.clock {
                    self.wrong(Wrong::Money, format!("{} sets the clock, and may not", short(&from)));
                }
                self.clock = dt;
                self.witness(&Witness::Timestamp(dt), None);
            }
            Event::HiddenDeposit(ref deposit) => {
                let (fee, tokens) = (self.fee_by_size(event), deposit.tokens as i128);
                self.take(deposit.from, tokens + fee);
                self.fees += fee;
                self.hidden += tokens;
                if deposit.note.is_none() && self.rules_now() >= NO_BARE_COINS {
                    self.wrong(Wrong::Rules, "somebody makes a hidden coin that can't hide among others. the rules \
                        don't allow any more that this happens");
                }
                self.make(&deposit.coin, deposit.note.as_ref().map(|note| note.to));
            }
            Event::RingPayment { ref payment, ref last_id } => self.pay_in_secret(event, payment, last_id),
            Event::HiddenPayment { .. } | Event::AddressedPayment { .. } | Event::HiddenWithdrawal(_) => {
                self.wrong(Wrong::Unknown, "a payment from before there were rings. this can't check those");
            }
            Event::Here(ref vote) => {
                // It has to be for a turn of this period, and for this history.
                let start = self.turn / self.period * self.period;
                let place = vote.slot.checked_sub(1).filter(|turn| *turn >= start && *turn < self.turn);
                let is_ours = place.and_then(|turn| history.get(turn as usize + 2))
                    .map_or(false, |entry| entry.id == vote.id);
                let counts = self.voters_at(self.turn).contains_key(&vote.voter) && !self.is_culprit(&vote.voter);
                if !is_ours || !counts || !self.here.insert(vote.voter) {
                    self.wrong(Wrong::Money, format!("{} earns something for a vote that doesn't count",
                        short(&vote.voter)));
                }
            }
            Event::Ready(ref ready) => {
                let (now, who) = (self.turn / self.period, short(&ready.voter));
                if !self.voters_at(self.turn).contains_key(&ready.voter) || self.is_culprit(&ready.voter) {
                    self.wrong(Wrong::Rules, format!("{} says which rules it knows, and has no say", who));
                }
                let before = self.knows.insert(ready.voter, (ready.version, now));
                let known = before.map_or(self.rules[0].1, |(version, _)| version);
                if known == ready.version || before.map_or(false, |(_, when)| when == now) {
                    self.wrong(Wrong::Rules, format!("{} says again which rules it knows, and that is no news", who));
                }
            }
            Event::Caught { ref stories, by } => self.punish(stories, by),
            Event::Price(_) | Event::Period(_) | Event::Rules(_) | Event::FirstStakes { .. } => {
                self.wrong(Wrong::Money, "somebody changes what only the opening can say");
            }
        }
    }

    fn pay(&mut self, event: &Event, tr: &Transaction) {
        if !self.signed.insert(tr.sig) {
            self.wrong(Wrong::Twice, format!("the same payment of {} from {} is there a second time", tr.tokens,
                short(&tr.from)));
        }
        let (fee, tokens) = (self.fee_by_size(event), tr.tokens as i128);
        self.fees += fee;
        self.take(tr.from, tokens + fee);
        match tr.plan {
            Plan::Coin(CoinAction::Buy { ref offer }) => {
                match self.coins.close_offer(offer, &tr.from, Some(tr.tokens)) {
                    Some(seller) => self.give(seller, tokens),
                    None => self.wrong(Wrong::Money, "somebody buys what nobody offers"),
                }
            }
            Plan::Coin(CoinAction::Withdraw { ref offer }) => {
                if self.coins.close_offer(offer, &tr.from, None).is_none() {
                    self.wrong(Wrong::Money, "somebody takes back an offer that isn't there");
                }
            }
            Plan::Coin(CoinAction::CreateWithMarket { supply, ref name, ref look }) => {
                self.market_rules();
                self.check_name(name);
                let market = SecondMarket::open(tr.from, supply, self.turn, self.has_rounds);
                let market = if self.counts_in_looms() { market.map(SecondMarket::in_looms) } else { market };
                let is_open = self.coins
                    .open_market(tr.sig, tr.from, supply, name.clone(), look.clone(), self.turn);
                match market {
                    Some(market) if is_open => {
                        self.markets.insert(tr.sig, market);
                        self.traded.markets += 1;
                    }
                    _ => self.wrong(Wrong::Money, "somebody makes a market that can't be"),
                }
            }
            Plan::Coin(CoinAction::MarketBuy { coin, least, last }) => {
                self.in_markets += tokens;
                self.trade(tr, coin, Order { side: Side::Buy, brings: tr.tokens.max(0) as u64, least }, last);
            }
            Plan::Coin(CoinAction::MarketSell { coin, amount, least, last }) => {
                self.trade(tr, coin, Order { side: Side::Sell, brings: amount, least }, last);
            }
            Plan::Coin(ref action) => {
                if let CoinAction::CreateNamed { ref name, .. } = *action {
                    self.check_name(name);
                    if self.rules_now() < NAMES {
                        self.wrong(Wrong::Rules, "somebody gives a coin a name before the rules have names");
                    }
                }
                if !self.coins.apply(&tr.from, &tr.sig, action) {
                    self.wrong(Wrong::Money, format!("{} sends coins that it doesn't have", short(&tr.from)));
                }
            }
            Plan::Program(ref action) => match action.as_call() {
                None => {
                    if self.programs.write_down(tr.sig, action).is_err() {
                        self.wrong(Wrong::Money, "somebody publishes a program that can't work");
                    }
                }
                Some((program, brought, input)) => {
                    let done = self.programs
                        .call_if(program, tr.from, tr.tokens, brought, self.clock.timestamp(), input, &|_| true);
                    let done = match done {
                        Ok(done) => done,
                        Err(_) => return self.wrong(Wrong::Money, "a call is there that its program refuses"),
                    };
                    self.in_programs += tokens;
                    let steps: usize = done.iter().map(|work| work.steps + 50 * work.notes).sum();
                    let more = self.price_of(event) * (steps / 250) as i128;
                    self.take(tr.from, more);
                    self.fees += more;
                    if let Some((coin, amount)) = brought {
                        if !self.coins.take(coin, &tr.from, amount as u64) {
                            self.wrong(Wrong::Money, format!("{} brings coins that it doesn't have", short(&tr.from)));
                        }
                    }
                    for work in done {
                        for payment in work.payments {
                            self.in_programs -= payment.tokens as i128;
                            self.give(payment.to, payment.tokens as i128);
                        }
                        for payment in work.coin_payments {
                            self.coins.give(payment.coin, payment.to, payment.amount as u64);
                        }
                    }
                    if self.in_programs < 0 {
                        self.wrong(Wrong::Money, "programs paid out more than they were given");
                    }
                }
            },
            Plan::Stake(StakeAction::Put) => {
                if !self.has_stakes || self.is_culprit(&tr.from) {
                    self.wrong(Wrong::Money, format!("{} puts up a stake, and may not", short(&tr.from)));
                }
                let period = self.turn / self.period;
                self.lumps.push(Lump::new(tr.from, tokens, Some(period)));
            }
            Plan::Stake(StakeAction::Take(amount)) => self.ask_back(tr.from, amount as i128),
            ref plan => {
                self.waiting.insert(tr.sig, (tokens, plan.clone()));
                let now = Witness::Timestamp(self.clock);
                self.witness(&now, Some(tr.sig));
            }
        }
    }

    /// Did the network open with rules that have looms? Later ones change nothing about that.
    fn counts_in_looms(&self) -> bool {
        self.rules[0].1 >= LOOMS
    }

    fn check_name(&mut self, name: &CoinName) {
        let is_theirs = name.name().split(' ').any(is_loom) || is_loom(&name.name().split(' ').collect::<String>());
        if self.rules_now() >= LOOMS && (is_theirs || is_loom(name.ticker())) {
            self.wrong(Wrong::Rules, "somebody calls a coin LOOM, and only the network's own money is called that");
        }
    }

    fn market_rules(&mut self) {
        if self.rules_now() < MARKETS {
            self.wrong(Wrong::Rules, "somebody uses a market before the rules have markets");
        }
    }

    fn trade(&mut self, tr: &Transaction, coin: Signature, order: Order, last: u64) {
        self.market_rules();
        let is_kept = self.coins.trade(&tr.from, coin, order, last, self.turn).is_ok();
        let turn = self.turn;
        match self.markets.get_mut(&coin) {
            Some(ref mut market) if is_kept && market.is_in_time(turn, last) => {
                market.add(tr.from, order.side == Side::Buy, order.brings, order.least);
            }
            _ => self.wrong(Wrong::Money, format!("{} brings something to a market that can't take it", short(&tr.from))),
        }
    }

    /// Work out what the markets pay at the end of this turn, and look whether the machines' own way comes to the same.
    fn settle_markets(&mut self) {
        let mut theirs: BTreeMap<Signature, Vec<Paid>> = BTreeMap::new();
        for closed in self.coins.end_turn(self.turn) {
            let paid = closed.orders.iter().map(|settled| (settled.owner, settled.threads(), settled.coins()));
            theirs.insert(closed.coin, paid.chain(Some((closed.maker, closed.maker_part, 0))).collect());
        }
        let turn = self.turn;
        let mine: BTreeMap<Signature, Vec<Paid>> = self.markets.iter_mut()
            .filter(|(_, market)| market.is_over(turn))
            .map(|(coin, market)| (*coin, market.settle()))
            .filter(|(_, paid)| !paid.is_empty())
            .collect();
        self.traded.rounds += mine.len();
        // The last one of each is the maker.
        self.traded.orders += mine.values().map(|paid| paid.len() - 1).sum::<usize>();
        for &(owner, threads, _) in mine.values().flat_map(|paid| paid) {
            self.in_markets -= threads as i128;
            self.give(owner, threads as i128);
        }
        if mine != theirs {
            self.wrong(Wrong::Money, "a market comes to other amounts when they are worked out a second time");
        }
    }

    /// Somebody signed, or the clock moved on. Pay what waited for that, of one payment or of all of them.
    fn witness(&mut self, witness: &Witness, only: Option<Signature>) {
        let mut done = vec![];
        for (sig, (_, plan)) in &mut self.waiting {
            if only.map_or(true, |only| only == *sig) {
                plan.apply_witness(witness);
                if let Plan::Pay(ref payment) = *plan {
                    done.push((*sig, payment.clone()));
                }
            }
        }
        for (sig, payment) in done {
            self.waiting.remove(&sig);
            self.give(payment.to, payment.tokens as i128);
        }
    }

    /// There is a new hidden coin.
    fn make(&mut self, coin: &Commitment, to: Option<OneTimeAddress>) {
        if self.made.insert(coin.0, to).is_some() {
            self.wrong(Wrong::Twice, format!("the hidden coin {} is made a second time", coin_names(&[*coin])));
        }
    }

    fn pay_in_secret(&mut self, event: &Event, payment: &'a RingPayment, message: &'a Hash) {
        for image in payment.images() {
            if !self.marks.insert(image) {
                self.wrong(Wrong::Twice, "a hidden coin is spent a second time. it left the same mark before");
            }
        }
        let hidden = &payment.hidden.payment;
        let coins = hidden.inputs.len().max(hidden.outputs.len()) as i128;
        let fee = self.price_of(event) * ((coins + 1) / 2).max(1);
        if payment.fee as i128 != fee {
            self.wrong(Wrong::Money, format!("a private payment has a fee of {}, and it should be {}", payment.fee, fee));
        }
        let out = payment.payout.as_ref().map_or(0, |payout| payout.tokens as i128);
        self.hidden -= out + payment.fee as i128;
        self.fees += payment.fee as i128;
        if let Some(ref payout) = payment.payout {
            self.give(payout.to, out);
        }
        if self.hidden < 0 {
            self.wrong(Wrong::Money, "more came out of hiding than ever went in");
        }
        let member = |coin: &Commitment| Some((self.made.get(&coin.0).cloned()??, *coin));
        let members: Option<Vec<Vec<Member>>> =
            payment.rings.iter().map(|ring| ring.iter().map(member).collect()).collect();
        match members {
            Some(members) => self.rings.push(Rings { turn: self.turn, payment, message, members }),
            None => self.wrong(Wrong::Money, "a private payment uses a hidden coin that nobody made"),
        }
        for (output, note) in hidden.outputs.iter().zip(&payment.hidden.notes) {
            self.make(&output.amount, Some(note.to));
        }
    }

    // Who put up what, and what happens to it.

    fn is_culprit(&self, owner: &PublicKey) -> bool {
        self.culprits.iter().any(|culprit| culprit.owner == *owner)
    }

    /// Of the stake that nobody asked for yet, the newest goes first. Somebody has to stay.
    fn ask_back(&mut self, owner: PublicKey, tokens: i128) {
        let period = self.turn / self.period;
        let staying = |lumps: &[Lump], one: Option<&PublicKey>| -> i128 {
            let lumps = lumps.iter().filter(|lump| lump.asked_back.is_none());
            lumps.filter(|lump| one.map_or(true, |one| *one == lump.owner)).map(|lump| lump.tokens).sum()
        };
        if tokens > staying(&self.lumps, Some(&owner)) || tokens >= staying(&self.lumps, None) {
            return self.wrong(Wrong::Money, format!("{} asks for stake that it can't have", short(&owner)));
        }
        let (mut left, mut leaving) = (tokens, vec![]);
        for lump in self.lumps.iter_mut().rev() {
            if lump.owner != owner || lump.asked_back.is_some() || left == 0 {
                continue;
            }
            let part = left.min(lump.tokens);
            left -= part;
            lump.tokens -= part;
            leaving.push(Lump { asked_back: Some(period), ..Lump::new(owner, part, lump.since) });
        }
        self.lumps.extend(leaving);
        self.lumps.retain(|lump| lump.tokens > 0);
    }

    /// Half of what a liar has is gone at once, and one part in 32 goes to whoever showed it.
    fn punish(&mut self, stories: &TwoStories, by: PublicKey) {
        let (owner, period, all) = (stories.liar(), self.turn / self.period, self.staked());
        let had: i128 = self.lumps.iter().filter(|lump| lump.owner == owner).map(|lump| lump.tokens).sum();
        if had == 0 || self.is_culprit(&owner) {
            return self.wrong(Wrong::Money, format!("{} is punished, and has nothing to lose any more", short(&owner)));
        }
        let mut gone = 0;
        for lump in self.lumps.iter_mut().filter(|lump| lump.owner == owner) {
            let half = lump.tokens / 2;
            gone += lump.tokens - half;
            lump.before_caught = Some(lump.tokens);
            lump.tokens = half;
            lump.asked_back = Some(lump.asked_back.map_or(period, |asked| asked.min(period)));
            lump.comes_back = lump.comes_back.map(|free| free.max(period + LOCKED));
        }
        self.here.remove(&owner);
        self.culprits.push(Culprit { owner, period, had, all });
        let reward = (had / 32).max(1);
        self.destroyed += gone - reward;
        self.give(by, reward);
    }

    fn end_turn(&mut self, entry: &Entry) {
        if self.rules_now() >= SHORT_TURNS && packed::size(entry) > LONGEST {
            self.wrong(Wrong::Rules, "this turn is too long for a wallet to read");
        }
        self.settle_markets();
        if self.least > 0 && !entry.events.is_empty() {
            self.bytes += packed::size(entry).min(MAX_TURN_BYTES) as u128;
        }
        if (self.turn + 1) % self.period == 0 {
            self.next_price();
            if self.has_stakes {
                self.end_period(self.turn / self.period);
            }
        }
        // Say it once, at the first turn where it happened.
        let (found, should) = (self.found(), self.opened + self.earned);
        if found != should && !self.has_leak {
            self.has_leak = true;
            self.wrong(Wrong::Money, format!("there is {} in all, and it should be {}", found, should));
        }
    }

    fn end_period(&mut self, period: u64) {
        let voters = self.voters_in(period).clone();
        let all: i128 = voters.values().map(|stake| *stake as i128).sum();
        let share = |stake: u64| self.reward * stake as i128 / all.max(1);
        let paid: Vec<(PublicKey, i128)> = voters.iter()
            .filter(|(voter, _)| self.here.contains(*voter))
            .map(|(voter, stake)| (*voter, share(*stake)))
            .collect();
        let absent: Vec<(PublicKey, i128)> = voters.iter()
            .filter(|(voter, _)| !self.here.contains(*voter))
            .map(|(voter, stake)| (*voter, share(*stake)))
            .collect();
        for (voter, tokens) in paid {
            self.earned += tokens;
            self.give(voter, tokens);
            self.missed.remove(&voter);
        }
        // More than two thirds of those who didn't lie have to be there. Then what was asked before this period
        // counts from the next but one.
        let stake_of = |only_here: bool| -> i128 {
            let counted = voters.iter().filter(|(voter, _)| !self.is_culprit(voter));
            counted.filter(|(voter, _)| !only_here || self.here.contains(*voter)).map(|(_, stake)| *stake as i128).sum()
        };
        if 3 * stake_of(true) > 2 * stake_of(false) {
            self.change_voters(period);
            self.change_rules(period);
            self.fine(absent);
        }
        self.here.clear();
        self.pay_back(period + 1);
    }

    fn change_voters(&mut self, period: u64) {
        let from = period + 2;
        let mut next = Voters::new();
        for lump in self.lumps.iter_mut().filter(|lump| lump.since.map_or(true, |since| since < period)) {
            if lump.asked_back.map_or(true, |asked| asked >= period) {
                *next.entry(lump.owner).or_insert(0) += lump.before_caught.unwrap_or(lump.tokens) as u64;
            } else if lump.comes_back.is_none() {
                lump.comes_back = Some(from + LOCKED);
            }
        }
        if !next.is_empty() && *self.voters_in(from) != next {
            self.voters.push((from, next));
        }
    }

    /// Three quarters of those who count next have to know the next version. They must have said so before this period,
    /// because only that is confirmed now. One change at a time.
    fn change_rules(&mut self, period: u64) {
        let next: Vec<(PublicKey, u64)> = self.voters_in(period + 2).iter()
            .filter(|(voter, _)| !self.is_culprit(voter))
            .map(|(voter, stake)| (*voter, *stake))
            .collect();
        self.knows.retain(|voter, _| next.iter().any(|(other, _)| other == voter));
        let (from, version) = self.rules[self.rules.len() - 1];
        if from > period {
            return;
        }
        let is_ready = |voter: &PublicKey| {
            self.knows.get(voter).map_or(false, |(known, when)| *known > version && *when < period)
        };
        let all: u128 = next.iter().map(|(_, stake)| *stake as u128).sum();
        let ready: u128 = next.iter().filter(|(voter, _)| is_ready(voter)).map(|(_, stake)| *stake as u128).sum();
        if all > 0 && ready * 4 >= all * 3 {
            self.rules.push((period + NOTICE, version + 1));
        }
    }

    /// Whoever wasn't there in two periods that were confirmed loses what they would have earned.
    fn fine(&mut self, absent: Vec<(PublicKey, i128)>) {
        let before = ::std::mem::replace(&mut self.missed, absent.iter().map(|(voter, _)| *voter).collect());
        for (voter, mut fine) in absent {
            if !before.contains(&voter) || self.is_culprit(&voter) {
                continue;
            }
            for lump in self.lumps.iter_mut().filter(|lump| lump.owner == voter) {
                let part = fine.min(lump.tokens);
                lump.tokens -= part;
                fine -= part;
                self.destroyed += part;
            }
        }
        self.lumps.retain(|lump| lump.tokens > 0);
    }

    /// What isn't locked any more goes back. A liar loses three times the share of all who lied around then.
    fn pay_back(&mut self, period: u64) {
        let lumps = ::std::mem::replace(&mut self.lumps, vec![]);
        for lump in lumps {
            if lump.comes_back.map_or(true, |free| free > period) {
                self.lumps.push(lump);
                continue;
            }
            let more = self.culprits.iter().find(|one| one.owner == lump.owner).map_or(0, |one| {
                let near = self.culprits.iter().filter(|other| {
                    other.period.max(one.period) - other.period.min(one.period) <= LOCKED
                });
                let together: i128 = near.map(|other| other.had).sum();
                lump.before_caught.unwrap_or(0) * together * 3 / one.all.max(1)
            });
            let lost = more.min(lump.tokens);
            self.destroyed += lost;
            self.give(lump.owner, lump.tokens - lost);
        }
    }
}

impl Lump {
    fn new(owner: PublicKey, tokens: i128, since: Option<u64>) -> Self {
        Lump { owner, tokens, since, asked_back: None, comes_back: None, before_caught: None }
    }
}
