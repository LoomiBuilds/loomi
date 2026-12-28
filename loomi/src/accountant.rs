//! The `accountant` is a client of the `historian`. It uses the historian's
//! event log to record transactions. Its users can deposit funds and
//! transfer funds to other users.

use addressed_payment::AddressedPayment;
use balance_tree::BalanceTree;
use balances::Balances;
use chrono::prelude::*;
use coin_record::{CoinError, CoinRecord};
use entry::Entry;
use event::Event;
use fee;
use hash::Hash;
use hidden_deposit::HiddenDeposit;
use hidden_payment::HiddenPayment;
use hidden_withdrawal::HiddenWithdrawal;
use historian::Historian;
use holding::Holdings;
use ledger::verify_slice;
use machine::LONGEST_ENTRY;
use market::TradeError;
use mint::Mint;
use packed;
use plan::{Plan, Witness};
use pool::{Order, Side};
use price::Prices;
use program::ProgramError;
use program_book::{ProgramAction, ProgramBook, Work};
use recorder::Signal;
use ring_payment::RingPayment;
use stake_book::{self, StakeAction, StakeBook};
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};
use std::collections::hash_map::Entry::Occupied;
use std::collections::{HashMap, HashSet};
use std::result;
use transaction::Transaction;
use user_coin::{CoinAction, CoinBook, CoinId};
use versions::{rules_in, EVERY_TURN, HIDDEN_SENDERS, LOOMS, MARKETS, NAMED_COINS, SHORT_TURNS};
use waiting::Backing;

#[derive(Debug, PartialEq, Eq)]
pub enum AccountingError {
    InsufficientFunds,
    InvalidTransfer,
    InvalidTransferSignature,
    /// No payment is waiting for a signature from this person.
    NothingToSign,
    /// This person doesn't get to say what time it is.
    UntrustedClock,
    /// The clock already shows this time or a later one.
    OldTime,
    /// The offer is gone, has another price, or isn't yours to take back.
    NoSuchOffer,
    HiddenCoin(CoinError),
    /// Hidden coins can't bring back more public money than was turned into them.
    MoreThanWasHidden,
    /// The program that was called failed, so the call didn't happen.
    Program(ProgramError),
    /// The hashes or signatures of the history are wrong, or it doesn't start the way it should.
    BadHistory,
    /// This turn is so long that no wallet could read it, see `versions::SHORT_TURNS`.
    TooLong,
    /// This isn't there to take out, or this network has no stakes.
    NoSuchStake,
    /// Whoever voted has no stake, was counted already, or voted for something else. Or this liar has
    /// no stake, or was punished before.
    NoNews,
    /// This has another fee than everything of its size, or no way to pay one.
    WrongFee,
    /// This shows which hidden coin it uses, or makes one that can't hide, and that isn't allowed any more.
    ShowsTheCoin,
    /// The rules that count now don't have this yet.
    TooEarly,
    /// The order at a `market` can't be carried out.
    Market(TradeError),
    SendError,
}

pub type Result<T> = result::Result<T, AccountingError>;

/// Commit funds to the 'to' party.
fn complete_transaction(balances: &mut Balances, plan: &Plan) {
    if let Plan::Pay(ref payment) = *plan {
        balances.give(payment.to, payment.tokens);
    }
}

pub struct Accountant {
    pub historian: Historian,
    pub balances: Balances,
    pub first_id: Hash,
    pub hidden_coins: CoinRecord,
    /// How much public money is in hidden coins now. Everyone can work this out.
    pub hidden_total: u64,
    /// The coins that people made themselves.
    pub coins: CoinBook,
    /// The programs that people published.
    pub programs: ProgramBook,
    holdings: Holdings,
    pending: HashMap<Signature, Plan>,
    time_sources: HashSet<PublicKey>,
    last_time: DateTime<Utc>,
    /// See `price` and `burned`.
    prices: Prices,
    burned: u64,
    /// The money that machines put up.
    pub(crate) stakes: StakeBook,
}

impl Accountant {
    pub fn new_from_entries<I>(entries: I, ms_per_tick: Option<u64>) -> Self
    where
        I: IntoIterator<Item = Entry>,
    {
        let entries: Vec<Entry> = entries.into_iter().collect();
        let mut acc = Self::open(&entries, ms_per_tick);
        acc.do_again(&entries[2..]);
        acc
    }

    /// Carry out entries that were checked before.
    fn do_again(&mut self, entries: &[Entry]) {
        for entry in entries {
            for event in &entry.events {
                self.process_verified_event(event, false).unwrap();
            }
            self.end_turn(entry);
        }
    }

    /// Work out the balances from a history that someone else wrote, and refuse it if it has
    /// anything in it that this accountant wouldn't have written down itself. Every validator
    /// on Solana replays what the leader sends in this way, and so does a Bitcoin node.
    ///
    /// The history has to come right after `start`. Its first two entries say who has all the
    /// money, and there is nothing to check that against, so the caller has to know them.
    pub fn replay(entries: &[Entry], start: &Hash, ms_per_tick: Option<u64>) -> Result<Self> {
        let good_start = entries.len() >= 2 && entries[0].events.is_empty()
            && match entries[1].events[..] {
                [Event::Transaction(ref tr), ref rules @ ..] => {
                    Self::is_deposit(true, &tr.from, &tr.plan) && Self::are_rules(rules)
                }
                _ => false,
            };
        if !good_start || !verify_slice(entries, start) {
            return Err(AccountingError::BadHistory);
        }

        let mut acc = Self::open(entries, ms_per_tick);
        entries[2..].iter().try_for_each(|entry| acc.accept_entry(entry))?;
        Ok(acc)
    }

    /// Carry out what somebody else wrote in one turn, if all of it is allowed.
    pub(crate) fn accept_entry(&mut self, entry: &Entry) -> Result<()> {
        let has_limit = self.stakes.version_at(self.stakes.turns()) >= SHORT_TURNS;
        if has_limit && !entry.events.is_empty() && packed::size(entry) > LONGEST_ENTRY {
            return Err(AccountingError::TooLong);
        }
        entry.events.iter().try_for_each(|event| self.accept_event(event))?;
        self.end_turn(entry);
        Ok(())
    }

    /// This entry is over, and its events were carried out. How full it was can change the price,
    /// and at the end of a period the machines get what they earned. Orders at a market that are due
    /// now are settled, and nobody can come between them any more.
    pub(crate) fn end_turn(&mut self, entry: &Entry) {
        for closed in self.coins.end_turn(self.stakes.turns()) {
            let paid = closed.orders.iter().map(|settled| (settled.owner, settled.threads()));
            for (owner, threads) in paid.chain(Some((closed.maker, closed.maker_part))) {
                if threads > 0 {
                    self.balances.give(owner, threads as i64);
                }
            }
        }
        self.prices.end_turn(entry);
        for (owner, tokens) in self.stakes.end_turn(entry) {
            self.balances.give(owner, tokens as i64);
        }
        self.look_at_the_rules();
    }

    /// What has to be different from the next turn on?
    fn look_at_the_rules(&mut self) {
        if self.stakes.version_at(self.stakes.turns()) >= EVERY_TURN {
            self.coins.settle_every_turn();
        }
    }

    /// Can these come after the money in the opening? Each at most once, and in this order.
    fn are_rules(events: &[Event]) -> bool {
        let places = events.iter().map(|event| match *event {
            Event::Price(price) if price > 0 => Some(1),
            Event::Period(period) if period > 0 => Some(2),
            Event::FirstStakes { ref stakes, .. } if stake_book::are_good(stakes) => Some(3),
            // The first version goes without saying, so that there is only one way to write it.
            Event::Rules(version) if version > 1 => Some(4),
            _ => None,
        });
        let places: Option<Vec<i32>> = places.collect();
        places.map_or(false, |places| places.windows(2).all(|pair| pair[0] < pair[1]))
    }

    /// Work out everything again from a history that was checked before. What is remembered about
    /// signatures stays, so the private payments in it don't take long.
    pub(crate) fn start_again(&mut self, entries: &[Entry]) {
        let mut acc = Self::open(entries, None);
        acc.hidden_coins.learn_rings_from(&mut self.hidden_coins);
        acc.do_again(&entries[2..]);
        *self = acc;
    }

    /// The stakes at the end of a history whose turns were checked, but not whether everybody had the
    /// money. None if somebody didn't. This accountant stays as it is. It only lends out what it remembers about
    /// signatures, and gets that back with the new ones.
    pub(crate) fn stakes_after(&mut self, entries: &[Entry]) -> Option<StakeBook> {
        let mut acc = Self::open(entries, None);
        acc.hidden_coins.learn_rings_from(&mut self.hidden_coins);
        let result = entries[2..].iter().try_for_each(|entry| acc.accept_entry(entry));
        self.hidden_coins.learn_rings_from(&mut acc.hidden_coins);
        result.ok()?;
        Some(acc.stakes)
    }

    /// Look at who signed the private payments among these, many at once. That is the slow part
    /// of moving hidden coins, and it doesn't have to wait until they move.
    pub(crate) fn check_rings(&mut self, events: &[&Event]) {
        let payments: Vec<(&RingPayment, &Hash)> = events.iter()
            .filter_map(|event| match **event {
                Event::RingPayment { ref payment, ref last_id } => Some((payment, last_id)),
                _ => None,
            })
            .collect();
        self.hidden_coins.check_rings(&payments);
    }

    /// Set up the accounts from the first two entries. New entries will follow the last one.
    fn open(entries: &[Entry], ms_per_tick: Option<u64>) -> Self {
        let last_id = entries.last().unwrap().id;

        // The first item in the ledger is required to be an entry with zero num_hashes,
        // which implies its id can be used as the ledger's seed.
        let start_hash = entries[0].id;

        let hist = Historian::new(&last_id, ms_per_tick);
        let mut acc = Accountant {
            historian: hist,
            balances: Balances::default(),
            first_id: start_hash,
            hidden_coins: CoinRecord::new(&[]),
            hidden_total: 0,
            coins: CoinBook::default(),
            programs: ProgramBook::default(),
            holdings: Holdings::default(),
            pending: HashMap::new(),
            time_sources: HashSet::new(),
            last_time: Utc.timestamp(0, 0),
            prices: Prices::new(&entries[1]),
            burned: 0,
            stakes: StakeBook::new(&entries[1]),
        };

        // The second item in the ledger is a special transaction where the to and from
        // fields are the same. That entry should be treated as a deposit, not a
        // transfer to oneself.
        let entry1 = &entries[1];
        // That itself is free.
        acc.carry_out(&entry1.events[0], true, 0).unwrap();

        // Whoever signed that also gets to tell the time. Believing the first person to state
        // one would let anybody release the payments that wait for a date.
        if let Event::Transaction(ref tr) = entry1.events[0] {
            acc.time_sources.insert(tr.from);
        }
        if rules_in(entry1) >= LOOMS {
            acc.coins.count_in_looms();
        }
        acc.look_at_the_rules();
        acc
    }

    pub fn new(mint: &Mint, ms_per_tick: Option<u64>) -> Self {
        Self::new_from_entries(mint.create_entries(), ms_per_tick)
    }

    fn is_deposit(allow_deposits: bool, from: &PublicKey, plan: &Plan) -> bool {
        if let Plan::Pay(ref payment) = *plan {
            allow_deposits && *from == payment.to
        } else {
            false
        }
    }

    /// What one step costs in the next turn. See `fee` and `price`.
    pub fn price(&self) -> u64 {
        self.prices.at(self.prices.turns())
    }

    /// The version of the rules that count in the next turn. See `versions`.
    pub fn version(&self) -> u32 {
        self.stakes.version_at(self.stakes.turns())
    }

    /// How much was paid in fees so far. That money is gone. Together with everyone's open money, what
    /// is hidden, what programs hold, what is in markets and what is `staked`, it is always as much as there was at the
    /// start and what was `earned` since, without what was `destroyed`.
    pub fn burned(&self) -> u64 {
        self.burned
    }

    /// Whose stake counts in the next turn.
    pub fn voters(&self) -> HashMap<PublicKey, i64> {
        self.stakes.voters(self.prices.turns() / self.prices.period())
    }

    /// The tree of the coins and programs as they are now. See `holding`.
    pub(crate) fn holdings(&mut self) -> BalanceTree {
        self.holdings.tree(&mut self.coins, &mut self.programs)
    }

    /// The first turn with new rules, and their version, if there is a change to come. See `versions`.
    pub fn next_version(&self) -> Option<(u64, u32)> {
        self.stakes.next_version()
    }

    /// All the money that machines put up and didn't get back yet.
    pub fn staked(&self) -> u64 {
        self.stakes.total()
    }

    /// How much stake is gone: what the liars lost, without the rewards for catching them, and what
    /// machines lost by staying off.
    pub fn destroyed(&self) -> u64 {
        self.stakes.destroyed()
    }

    /// How many new tokens the machines got for their work so far.
    pub fn earned(&self) -> u64 {
        self.stakes.earned()
    }

    /// What this event has to pay. A private payment has it written down already, so that one is
    /// refused if it says anything else.
    fn fee(&self, event: &Event) -> Result<u64> {
        let fee = match (self.prices.of(event), fee::steps(event)) {
            (0, _) => 0,
            (price, Some(steps)) => price.saturating_mul(steps),
            _ => return Err(AccountingError::WrongFee),
        };
        match *event {
            Event::RingPayment { ref payment, .. } if payment.fee != fee => {
                Err(AccountingError::WrongFee)
            }
            _ => Ok(fee),
        }
    }

    pub fn process_transaction(self: &mut Self, tr: Transaction) -> Result<()> {
        if !tr.verify() {
            return Err(AccountingError::InvalidTransfer);
        }
        self.process_checked_transaction(tr)
    }

    /// Process a transaction whose `verify` already returned true. That check needs no
    /// balances, so many can be done at once before the money moves in order.
    pub(crate) fn process_checked_transaction(&mut self, tr: Transaction) -> Result<()> {
        self.accept_and_record(Event::Transaction(tr))
    }

    fn accept_and_record(&mut self, event: Event) -> Result<()> {
        self.accept_event(&event)?;
        self.historian
            .sender
            .send(Signal::Event(event))
            .map_err(|_| AccountingError::SendError)
    }

    /// Carry out an event if the balances and the clock allow it. Its `verify` has to have
    /// returned true. New events and the ones in somebody else's history both come through
    /// here, so a machine accepts from others exactly what it would write down itself.
    pub(crate) fn accept_event(&mut self, event: &Event) -> Result<()> {
        if self.shows_the_coin(event) {
            return Err(AccountingError::ShowsTheCoin);
        }
        if self.is_too_early(event) {
            return Err(AccountingError::TooEarly);
        }
        if self.is_called_loom(event) {
            return Err(AccountingError::InvalidTransfer);
        }
        match *event {
            Event::Transaction(ref tr) => {
                if self.get_balance(&tr.from).unwrap_or(0) < tr.tokens {
                    return Err(AccountingError::InsufficientFunds);
                }
            }
            Event::Signature { from, tx_sig, .. } => {
                if !self.is_asked_to_sign(from, &tx_sig) {
                    return Err(AccountingError::NothingToSign);
                }
            }
            Event::Timestamp { from, dt, .. } => {
                if !self.time_sources.contains(&from) {
                    return Err(AccountingError::UntrustedClock);
                }
                // This also stops anyone from sending an old reading a second time.
                if dt <= self.last_time {
                    return Err(AccountingError::OldTime);
                }
            }
            // Whether hidden coins are there and unspent is checked where they are recorded.
            Event::HiddenDeposit(_)
            | Event::HiddenPayment { .. }
            | Event::AddressedPayment { .. }
            | Event::HiddenWithdrawal(_)
            | Event::RingPayment { .. } => {}
            Event::Here(_) | Event::Ready(_) | Event::Caught { .. } => {}
            Event::Price(_) | Event::Period(_) | Event::Rules(_) | Event::FirstStakes { .. } => {
                return Err(AccountingError::BadHistory);
            }
        }
        self.process_verified_event(event, false)
    }

    /// Is this one of the old ways to use hidden money, and are they over in the next turn? See
    /// `HIDDEN_SENDERS`.
    fn shows_the_coin(&self, event: &Event) -> bool {
        if self.stakes.version_at(self.stakes.turns()) < HIDDEN_SENDERS {
            return false;
        }
        match *event {
            Event::HiddenDeposit(ref deposit) => deposit.note.is_none(),
            Event::HiddenPayment { .. } | Event::HiddenWithdrawal(_) => true,
            Event::AddressedPayment { ref payment, .. } => {
                self.hidden_coins.could_hide(&payment.payment.inputs)
            }
            _ => false,
        }
    }

    /// Is this something that only newer rules have? Machines that don't know them could not read it.
    fn is_too_early(&self, event: &Event) -> bool {
        let needs = match *event {
            Event::Transaction(ref tr) => match tr.plan {
                Plan::Coin(CoinAction::CreateNamed { .. }) => NAMED_COINS,
                Plan::Coin(CoinAction::CreateWithMarket { .. })
                | Plan::Coin(CoinAction::MarketBuy { .. })
                | Plan::Coin(CoinAction::MarketSell { .. }) => MARKETS,
                _ => return false,
            },
            _ => return false,
        };
        self.stakes.version_at(self.stakes.turns()) < needs
    }

    /// Does this make a coin that people would take for the network's own money? The rules allowed that at first.
    fn is_called_loom(&self, event: &Event) -> bool {
        let name = match *event {
            Event::Transaction(ref tr) => match tr.plan {
                Plan::Coin(CoinAction::CreateNamed { ref name, .. })
                | Plan::Coin(CoinAction::CreateWithMarket { ref name, .. }) => name,
                _ => return false,
            },
            _ => return false,
        };
        self.stakes.version_at(self.stakes.turns()) >= LOOMS && name.sounds_like_looms()
    }

    /// Is this an order that can't be settled in time any more? If it is, it will never be again.
    fn is_too_late(&self, event: &Event) -> bool {
        let (coin, last) = match *event {
            Event::Transaction(ref tr) => match tr.plan {
                Plan::Coin(CoinAction::MarketBuy { coin, last, .. })
                | Plan::Coin(CoinAction::MarketSell { coin, last, .. }) => (coin, last),
                _ => return false,
            },
            _ => return false,
        };
        let turn = self.stakes.turns();
        // The market itself may still be on its way.
        last < turn || self.coins.markets().check(&coin, last, turn) == Err(TradeError::TooLate)
    }

    /// Does a waiting payment change if this person signs it? Try it on a copy, so a signature
    /// that changes nothing can be refused.
    fn is_asked_to_sign(&self, from: PublicKey, tx_sig: &Signature) -> bool {
        self.pending.get(tx_sig).map_or(false, |plan| {
            let mut signed = plan.clone();
            signed.apply_witness(&Witness::Signature(from));
            signed != *plan
        })
    }

    /// What would pay for this event as things are now? None if it was carried out already, or
    /// its coins are gone. This is only a quick look, to tell what deserves a place in line.
    pub(crate) fn backing(&self, event: &Event) -> Option<Backing> {
        if self.shows_the_coin(event) || self.is_too_early(event) || self.is_called_loom(event) || self.is_too_late(event) {
            return None;
        }
        let fee = match self.fee(event) {
            Ok(fee) => fee.min(i64::max_value() as u64) as i64,
            // Whoever is behind doesn't know the price yet, and may think that this one is wrong.
            Err(_) if self.prices.is_open_for(event) => 0,
            Err(_) => return None,
        };
        let can_pay = |from: &PublicKey| self.get_balance(from).unwrap_or(0) >= fee;
        match *event {
            Event::Transaction(ref tr) => {
                if self.historian.signatures.contains(&tr.sig) {
                    return None;
                }
                let balance = self.get_balance(&tr.from).unwrap_or(0);
                Some(Backing::new("balance", &tr.from, balance, tr.tokens.saturating_add(fee)))
            }
            Event::HiddenDeposit(ref deposit) => {
                if self.hidden_coins.contains(&deposit.coin) {
                    return None;
                }
                let balance = self.get_balance(&deposit.from).unwrap_or(0);
                let tokens = deposit.tokens.min(i64::max_value() as u64) as i64;
                Some(Backing::new("balance", &deposit.from, balance, tokens.saturating_add(fee)))
            }
            Event::Signature { from, tx_sig, .. } => {
                let is_asked = self.is_asked_to_sign(from, &tx_sig) && can_pay(&from);
                Some(Backing::once("signature", &(from, tx_sig), is_asked))
            }
            Event::Timestamp { from, dt, .. } => {
                let is_next = self.time_sources.contains(&from) && dt > self.last_time;
                let is_next = is_next && can_pay(&from);
                Some(Backing::once("clock", &from, is_next))
            }
            Event::RingPayment { ref payment, ref last_id } => {
                self.hidden_coins.backing_of_ring(payment, last_id)
            }
            Event::HiddenPayment { ref payment, .. } => self.hidden_coins.backing(payment),
            Event::AddressedPayment { ref payment, .. } => {
                self.hidden_coins.backing(&payment.payment)
            }
            Event::HiddenWithdrawal(ref withdrawal) => {
                self.hidden_coins.backing(&withdrawal.payment.payment)
            }
            Event::Caught { ref stories, .. } => {
                let liar = stories.liar();
                Some(Backing::once("caught", &liar, self.stakes.can_punish(&liar)))
            }
            Event::Here(ref vote) => {
                Some(Backing::once("here", &vote.voter, self.stakes.is_news(vote)))
            }
            Event::Ready(ref ready) => {
                Some(Backing::once("ready", &ready.voter, self.stakes.can_say(ready)))
            }
            Event::Price(_) | Event::Period(_) | Event::Rules(_) | Event::FirstStakes { .. } => None,
        }
    }

    fn process_verified_transaction(
        self: &mut Self,
        tr: &Transaction,
        allow_deposits: bool,
        fee: u64,
    ) -> Result<()> {
        if !self.historian.reserve_signature(&tr.sig) {
            return Err(AccountingError::InvalidTransferSignature);
        }

        // Someone's own coin has its own balances, a program has its own money, and neither has
        // anything to wait for.
        let result = match tr.plan {
            Plan::Coin(ref action) => Some(self.process_coin_action(tr, action)),
            Plan::Program(ref action) => Some(self.process_program_action(tr, action, fee)),
            Plan::Stake(ref action) => Some(self.process_stake_action(tr, action)),
            _ => None,
        };
        if let Some(result) = result {
            if result.is_err() {
                // Nothing happened, so the same transaction may be tried again.
                self.historian.signatures.remove(&tr.sig);
            }
            return result;
        }

        if !Self::is_deposit(allow_deposits, &tr.from, &tr.plan) {
            self.balances.take(tr.from, tr.tokens);
        }

        let mut plan = tr.plan.clone();
        plan.apply_witness(&Witness::Timestamp(self.last_time));

        if plan.is_complete() {
            complete_transaction(&mut self.balances, &plan);
        } else {
            self.pending.insert(tr.sig, plan);
        }

        Ok(())
    }

    /// That whoever puts something up has it was checked before.
    fn process_stake_action(&mut self, tr: &Transaction, action: &StakeAction) -> Result<()> {
        let is_done = match *action {
            StakeAction::Put => self.stakes.put(tr.from, tr.tokens as u64),
            StakeAction::Take(tokens) => self.stakes.take(&tr.from, tokens),
        };
        if !is_done {
            return Err(AccountingError::NoSuchStake);
        }
        self.balances.take(tr.from, tr.tokens);
        Ok(())
    }

    fn process_coin_action(&mut self, tr: &Transaction, action: &CoinAction) -> Result<()> {
        match *action {
            CoinAction::Buy { ref offer } => {
                let seller = self.coins.close_offer(offer, &tr.from, Some(tr.tokens));
                let seller = seller.ok_or(AccountingError::NoSuchOffer)?;
                // The buyer has the coins now, so the money has to move too. That the buyer
                // has enough was checked before.
                self.balances.take(tr.from, tr.tokens);
                self.balances.give(seller, tr.tokens);
                Ok(())
            }
            CoinAction::Withdraw { ref offer } => self.coins
                .close_offer(offer, &tr.from, None)
                .map(|_| ())
                .ok_or(AccountingError::NoSuchOffer),
            CoinAction::CreateWithMarket { supply, ref name, ref look } => {
                let turn = self.stakes.turns();
                if self.coins.open_market(tr.sig, tr.from, supply, name.clone(), look.clone(), turn) {
                    Ok(())
                } else {
                    Err(AccountingError::InvalidTransfer)
                }
            }
            CoinAction::MarketBuy { coin, least, last } => {
                // That the buyer has so much was checked before.
                let order = Order { side: Side::Buy, brings: tr.tokens as u64, least };
                self.trade(&tr.from, coin, order, last)?;
                self.balances.take(tr.from, tr.tokens);
                Ok(())
            }
            CoinAction::MarketSell { coin, amount, least, last } => {
                self.trade(&tr.from, coin, Order { side: Side::Sell, brings: amount, least }, last)
            }
            _ => if self.coins.apply(&tr.from, &tr.sig, action) {
                Ok(())
            } else {
                Err(AccountingError::InsufficientFunds)
            },
        }
    }

    fn trade(&mut self, from: &PublicKey, coin: CoinId, order: Order, last: u64) -> Result<()> {
        let turn = self.stakes.turns();
        self.coins.trade(from, coin, order, last, turn).map_err(AccountingError::Market)
    }

    /// That whoever signed has enough was checked before, also for the `fee`. How long a program runs
    /// comes out now, so that is checked and taken here.
    fn process_program_action(
        &mut self,
        tr: &Transaction,
        action: &ProgramAction,
        fee: u64,
    ) -> Result<()> {
        let (program, brought, input) = match action.as_call() {
            Some(call) => call,
            None => {
                // The signature was never used before, so no other program has this address.
                let written = self.programs.write_down(tr.sig, action);
                return written.map_err(AccountingError::Program);
            }
        };
        if let Some((coin, amount)) = brought {
            if self.coins.balance(&coin, &tr.from) < amount as u64 {
                return Err(AccountingError::InsufficientFunds);
            }
        }
        let time = self.last_time.timestamp();
        let price = self.prices.with_stamp(&tr.last_id);
        let cost = |done: &[Work]| price.saturating_mul(fee::steps_of_work(done));
        // What the program pays back doesn't count, because it may be somebody else's to give.
        let left = self.get_balance(&tr.from).unwrap_or(0).saturating_sub(tr.tokens);
        let left = (left.max(0) as u64).saturating_sub(fee);
        let can_pay = |done: &[Work]| cost(done) <= left;
        let done = self.programs
            .call_if(program, tr.from, tr.tokens, brought, time, input, &can_pay)
            .map_err(AccountingError::Program)?;
        // The program can't fail any more, so now the money and the coins move.
        self.balances.take(tr.from, tr.tokens);
        self.balances.take(tr.from, cost(&done) as i64);
        self.burned += cost(&done);
        if let Some((coin, amount)) = brought {
            self.coins.take(coin, &tr.from, amount as u64);
        }
        for work in done {
            for payment in work.payments {
                complete_transaction(&mut self.balances, &Plan::Pay(payment));
            }
            for payment in work.coin_payments {
                self.coins.give(payment.coin, payment.to, payment.amount as u64);
            }
        }
        Ok(())
    }

    /// Take money out of a public balance and record the hidden coin it paid for.
    pub fn process_hidden_deposit(&mut self, deposit: HiddenDeposit) -> Result<()> {
        if !deposit.verify() {
            return Err(AccountingError::InvalidTransfer);
        }

        self.accept_and_record(Event::HiddenDeposit(deposit))
    }

    fn process_verified_hidden_deposit(&mut self, deposit: &HiddenDeposit) -> Result<()> {
        // Compare as u64. A huge amount would turn negative as an i64 and look affordable.
        let balance = self.get_balance(&deposit.from).unwrap_or(0);
        if deposit.tokens > balance.max(0) as u64 {
            return Err(AccountingError::InsufficientFunds);
        }

        // A coin can only be added once, so the same deposit can't be taken twice.
        self.hidden_coins
            .add_for(&deposit.coin, deposit.note.map(|note| note.to))
            .map_err(AccountingError::HiddenCoin)?;
        self.balances.take(deposit.from, deposit.tokens as i64);
        self.hidden_total += deposit.tokens;
        Ok(())
    }

    /// Use up hidden coins and add what they pay for to a public balance.
    pub fn process_hidden_withdrawal(&mut self, withdrawal: HiddenWithdrawal) -> Result<()> {
        self.accept_and_record(Event::HiddenWithdrawal(withdrawal))
    }

    /// The coin record checks the proofs. If they are ever broken, someone could make up hidden
    /// money and nobody would see it. So whatever they say, no more comes out than went in.
    /// Zcash has such a limit too, and calls it a turnstile.
    fn record_hidden_withdrawal(&mut self, withdrawal: &HiddenWithdrawal) -> Result<()> {
        if withdrawal.tokens > self.hidden_total {
            return Err(AccountingError::MoreThanWasHidden);
        }
        self.hidden_coins
            .process_withdrawal(withdrawal)
            .map_err(AccountingError::HiddenCoin)?;
        self.pay_out(&withdrawal.to, withdrawal.tokens);
        Ok(())
    }

    fn pay_out(&mut self, to: &PublicKey, tokens: u64) {
        self.hidden_total -= tokens;
        self.balances.give(*to, tokens as i64);
    }

    /// Move hidden coins that have no address. Nobody signs this: knowing the secrets of the
    /// old coins is what allows it, and the balance proof shows that. No public balance changes.
    pub fn process_hidden_payment(&mut self, payment: HiddenPayment, last_id: Hash) -> Result<()> {
        self.accept_and_record(Event::HiddenPayment { payment, last_id })
    }

    /// The coin record checks the proofs itself, so this is safe to call with any payment.
    fn record_hidden_payment(&mut self, payment: &HiddenPayment, last_id: &Hash) -> Result<()> {
        self.hidden_coins
            .process_payment(payment, last_id)
            .map_err(AccountingError::HiddenCoin)
    }

    /// Move hidden coins and write down the notes that tell the receivers which are theirs.
    /// Coins that were received with a note need a signature from their address.
    pub fn process_addressed_payment(
        &mut self,
        payment: AddressedPayment,
        last_id: Hash,
    ) -> Result<()> {
        self.accept_and_record(Event::AddressedPayment { payment, last_id })
    }

    fn record_addressed_payment(
        &mut self,
        payment: &AddressedPayment,
        last_id: &Hash,
    ) -> Result<()> {
        self.hidden_coins
            .process_addressed_payment(payment, last_id)
            .map_err(AccountingError::HiddenCoin)
    }

    /// Move hidden coins without knowing which ones.
    pub fn process_ring_payment(&mut self, payment: RingPayment, last_id: Hash) -> Result<()> {
        if !payment.verify(&last_id) {
            return Err(AccountingError::HiddenCoin(CoinError::InvalidPayment));
        }
        self.accept_and_record(Event::RingPayment { payment, last_id })
    }

    /// The payment's `verify` has to have returned true. That takes long, so it isn't done again.
    fn record_ring_payment(&mut self, payment: &RingPayment, last_id: &Hash) -> Result<()> {
        // The same limit as for a withdrawal that names its coins. The fee comes out of hiding too.
        if payment.public() > self.hidden_total {
            return Err(AccountingError::MoreThanWasHidden);
        }
        self.hidden_coins
            .process_ring_payment(payment, last_id)
            .map_err(AccountingError::HiddenCoin)?;
        if let Some(ref payout) = payment.payout {
            self.pay_out(&payout.to, payout.tokens);
        }
        self.hidden_total -= payment.fee;
        Ok(())
    }

    /// Take a signature that a waiting payment asked for, and write it down.
    /// `tx_sig` is the signature of the transaction that is waiting.
    pub fn process_signature(
        &mut self,
        from: PublicKey,
        tx_sig: Signature,
        sig: Signature,
    ) -> Result<()> {
        let event = Event::Signature { from, tx_sig, sig };
        if !event.verify() {
            return Err(AccountingError::InvalidTransferSignature);
        }
        self.accept_and_record(event)
    }

    /// Sign a waiting payment, to let it through or to call it off. The plan says which.
    pub fn sign_pending(&mut self, keypair: &KeyPair, tx_sig: Signature) -> Result<()> {
        let sig = Signature::clone_from_slice(keypair.sign(&tx_sig).as_ref());
        self.process_signature(keypair.pubkey(), tx_sig, sig)
    }

    fn process_verified_sig(&mut self, from: PublicKey, tx_sig: Signature) -> Result<()> {
        if let Occupied(mut e) = self.pending.entry(tx_sig) {
            e.get_mut().apply_witness(&Witness::Signature(from));
            if e.get().is_complete() {
                complete_transaction(&mut self.balances, e.get());
                e.remove_entry();
            }
        };

        Ok(())
    }

    /// Take a clock reading, write it down, and finish the payments that waited for it.
    /// Bitcoin and Ethereum let whoever writes a block state the time. Here one person's word is
    /// enough, so a wrong time from them can't be undone: the clock only moves forward.
    pub fn process_timestamp(
        &mut self,
        from: PublicKey,
        dt: DateTime<Utc>,
        sig: Signature,
    ) -> Result<()> {
        let event = Event::Timestamp { from, dt, sig };
        if !event.verify() {
            return Err(AccountingError::InvalidTransferSignature);
        }
        self.accept_and_record(event)
    }

    fn process_verified_timestamp(&mut self, from: PublicKey, dt: DateTime<Utc>) -> Result<()> {
        if self.time_sources.contains(&from) {
            if dt > self.last_time {
                self.last_time = dt;
            }
        } else {
            return Ok(());
        }

        // Check to see if any timelocked transactions can be completed.
        let mut completed = vec![];
        for (key, plan) in &mut self.pending {
            plan.apply_witness(&Witness::Timestamp(self.last_time));
            if plan.is_complete() {
                complete_transaction(&mut self.balances, plan);
                completed.push(key.clone());
            }
        }

        for key in completed {
            self.pending.remove(&key);
        }

        Ok(())
    }

    /// Carry it out, and take the fee for it. What fails isn't written down, so it costs nothing.
    fn process_verified_event(self: &mut Self, event: &Event, allow_deposits: bool) -> Result<()> {
        let fee = self.fee(event)?;
        let payer = fee::payer(event).filter(|_| fee > 0);
        if let Some(from) = payer {
            let tokens = match *event {
                Event::Transaction(ref tr) => tr.tokens.max(0) as u64,
                Event::HiddenDeposit(ref deposit) => deposit.tokens,
                _ => 0,
            };
            let balance = self.get_balance(&from).unwrap_or(0).max(0) as u64;
            if tokens.saturating_add(fee) > balance {
                return Err(AccountingError::InsufficientFunds);
            }
        }
        self.carry_out(event, allow_deposits, fee)?;
        if let Some(from) = payer {
            self.balances.take(from, fee as i64);
        }
        self.burned += fee;
        Ok(())
    }

    /// `fee` is what will be taken afterwards.
    fn carry_out(&mut self, event: &Event, allow_deposits: bool, fee: u64) -> Result<()> {
        match *event {
            Event::Transaction(ref tr) => {
                self.process_verified_transaction(tr, allow_deposits, fee)
            }
            Event::Signature { from, tx_sig, .. } => self.process_verified_sig(from, tx_sig),
            Event::Timestamp { from, dt, .. } => self.process_verified_timestamp(from, dt),
            Event::HiddenDeposit(ref deposit) => self.process_verified_hidden_deposit(deposit),
            Event::HiddenWithdrawal(ref withdrawal) => self.record_hidden_withdrawal(withdrawal),
            Event::RingPayment {
                ref payment,
                ref last_id,
            } => self.record_ring_payment(payment, last_id),
            Event::HiddenPayment {
                ref payment,
                ref last_id,
            } => self.record_hidden_payment(payment, last_id),
            Event::AddressedPayment {
                ref payment,
                ref last_id,
            } => self.record_addressed_payment(payment, last_id),
            Event::Caught { ref stories, by } => {
                let reward = self.stakes.punish(&stories.liar()).ok_or(AccountingError::NoNews)?;
                self.balances.give(by, reward as i64);
                Ok(())
            }
            Event::Here(ref vote) => if self.stakes.count(vote) {
                Ok(())
            } else {
                Err(AccountingError::NoNews)
            },
            Event::Ready(ref ready) => if self.stakes.say(ready) {
                Ok(())
            } else {
                Err(AccountingError::NoNews)
            },
            Event::Price(_) | Event::Period(_) | Event::Rules(_) | Event::FirstStakes { .. } => {
                Err(AccountingError::BadHistory)
            }
        }
    }

    pub fn transfer(
        self: &mut Self,
        n: i64,
        keypair: &KeyPair,
        to: PublicKey,
        last_id: Hash,
    ) -> Result<Signature> {
        let tr = Transaction::new(keypair, to, n, last_id);
        let sig = tr.sig;
        self.process_transaction(tr).map(|_| sig)
    }

    pub fn transfer_on_date(
        self: &mut Self,
        n: i64,
        keypair: &KeyPair,
        to: PublicKey,
        dt: DateTime<Utc>,
        last_id: Hash,
    ) -> Result<Signature> {
        let tr = Transaction::new_on_date(keypair, to, dt, n, last_id);
        let sig = tr.sig;
        self.process_transaction(tr).map(|_| sig)
    }

    pub fn get_balance(self: &Self, pubkey: &PublicKey) -> Option<i64> {
        self.balances.get(pubkey).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recorder::ExitReason;

    #[test]
    fn test_accountant() {
        let alice = Mint::new(10_000);
        let bob_pubkey = KeyPair::new().pubkey();
        let mut acc = Accountant::new(&alice, Some(2));
        acc.transfer(1_000, &alice.keypair(), bob_pubkey, alice.seed())
            .unwrap();
        assert_eq!(acc.get_balance(&bob_pubkey).unwrap(), 1_000);

        acc.transfer(500, &alice.keypair(), bob_pubkey, alice.seed())
            .unwrap();
        assert_eq!(acc.get_balance(&bob_pubkey).unwrap(), 1_500);

        drop(acc.historian.sender);
        assert_eq!(
            acc.historian.thread_hdl.join().unwrap(),
            ExitReason::RecvDisconnected
        );
    }

    #[test]
    fn test_invalid_transfer() {
        let alice = Mint::new(11_000);
        let mut acc = Accountant::new(&alice, Some(2));
        let bob_pubkey = KeyPair::new().pubkey();
        acc.transfer(1_000, &alice.keypair(), bob_pubkey, alice.seed())
            .unwrap();
        assert_eq!(
            acc.transfer(10_001, &alice.keypair(), bob_pubkey, alice.seed()),
            Err(AccountingError::InsufficientFunds)
        );

        let alice_pubkey = alice.keypair().pubkey();
        assert_eq!(acc.get_balance(&alice_pubkey).unwrap(), 10_000);
        assert_eq!(acc.get_balance(&bob_pubkey).unwrap(), 1_000);

        drop(acc.historian.sender);
        assert_eq!(
            acc.historian.thread_hdl.join().unwrap(),
            ExitReason::RecvDisconnected
        );
    }

    #[test]
    fn test_overspend_attack() {
        let alice = Mint::new(1);
        let mut acc = Accountant::new(&alice, None);
        let bob_pubkey = KeyPair::new().pubkey();
        let mut tr = Transaction::new(&alice.keypair(), bob_pubkey, 1, alice.seed());
        if let Plan::Pay(ref mut payment) = tr.plan {
            payment.tokens = 2; // <-- attack!
        }
        assert_eq!(
            acc.process_transaction(tr.clone()),
            Err(AccountingError::InvalidTransfer)
        );

        // Also, ensure all branchs of the plan spend all tokens
        if let Plan::Pay(ref mut payment) = tr.plan {
            payment.tokens = 0; // <-- whoops!
        }
        assert_eq!(
            acc.process_transaction(tr.clone()),
            Err(AccountingError::InvalidTransfer)
        );
    }

    #[test]
    fn test_transfer_to_newb() {
        let alice = Mint::new(10_000);
        let mut acc = Accountant::new(&alice, Some(2));
        let alice_keypair = alice.keypair();
        let bob_pubkey = KeyPair::new().pubkey();
        acc.transfer(500, &alice_keypair, bob_pubkey, alice.seed())
            .unwrap();
        assert_eq!(acc.get_balance(&bob_pubkey).unwrap(), 500);

        drop(acc.historian.sender);
        assert_eq!(
            acc.historian.thread_hdl.join().unwrap(),
            ExitReason::RecvDisconnected
        );
    }

    #[test]
    fn test_transfer_on_date() {
        let alice = Mint::new(1);
        let mut acc = Accountant::new(&alice, Some(2));
        let alice_keypair = alice.keypair();
        let bob_pubkey = KeyPair::new().pubkey();
        let dt = Utc::now();
        acc.transfer_on_date(1, &alice_keypair, bob_pubkey, dt, alice.seed())
            .unwrap();

        // Alice's balance will be zero because all funds are locked up.
        assert_eq!(acc.get_balance(&alice.pubkey()), Some(0));

        // Bob's balance will be None because the funds have not been
        // sent.
        assert_eq!(acc.get_balance(&bob_pubkey), None);

        // Now, acknowledge the time in the condition occurred and
        // that bob's funds are now available.
        acc.process_verified_timestamp(alice.pubkey(), dt).unwrap();
        assert_eq!(acc.get_balance(&bob_pubkey), Some(1));

        acc.process_verified_timestamp(alice.pubkey(), dt).unwrap(); // <-- Attack! Attempt to process completed transaction.
        assert_ne!(acc.get_balance(&bob_pubkey), Some(2));
    }

    #[test]
    fn test_transfer_after_date() {
        let alice = Mint::new(1);
        let mut acc = Accountant::new(&alice, Some(2));
        let alice_keypair = alice.keypair();
        let bob_pubkey = KeyPair::new().pubkey();
        let dt = Utc::now();
        acc.process_verified_timestamp(alice.pubkey(), dt).unwrap();

        // It's now past now, so this transfer should be processed immediately.
        acc.transfer_on_date(1, &alice_keypair, bob_pubkey, dt, alice.seed())
            .unwrap();

        assert_eq!(acc.get_balance(&alice.pubkey()), Some(0));
        assert_eq!(acc.get_balance(&bob_pubkey), Some(1));
    }

    #[test]
    fn test_cancel_transfer() {
        let alice = Mint::new(1);
        let mut acc = Accountant::new(&alice, Some(2));
        let alice_keypair = alice.keypair();
        let bob_pubkey = KeyPair::new().pubkey();
        let dt = Utc::now();
        let sig = acc.transfer_on_date(1, &alice_keypair, bob_pubkey, dt, alice.seed())
            .unwrap();

        // Alice's balance will be zero because all funds are locked up.
        assert_eq!(acc.get_balance(&alice.pubkey()), Some(0));

        // Bob's balance will be None because the funds have not been
        // sent.
        assert_eq!(acc.get_balance(&bob_pubkey), None);

        // Now, cancel the trancaction. Alice gets her funds back, Bob never sees them.
        acc.process_verified_sig(alice.pubkey(), sig).unwrap();
        assert_eq!(acc.get_balance(&alice.pubkey()), Some(1));
        assert_eq!(acc.get_balance(&bob_pubkey), None);

        acc.process_verified_sig(alice.pubkey(), sig).unwrap(); // <-- Attack! Attempt to cancel completed transaction.
        assert_ne!(acc.get_balance(&alice.pubkey()), Some(2));
    }
}