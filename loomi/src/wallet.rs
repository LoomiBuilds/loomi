//! The `wallet` crate is how a person uses the network. It has their key and no copy of the
//! ledger, so it looks things up like any other `Visitor`.
//!
//! It hands a payment to every machine, since any of them may write next, and then asks one
//! after another for a `Proof`. That is fast, but then they all know which computer paid. After
//! `Wallet::hand_to_one` only one of them hears about it, and hands it on quietly. It has to be
//! told the machines and their stakes by somebody it trusts.

use accountant::Accountant;
use addressed_payment::AddressedPayment;
use bincode::serialize;
use coin_look::CoinLook;
use coin_name::CoinName;
use coin_note::CoinNote;
use entry::Entry;
use event::Event;
use hash::{hash, Hash};
use hidden_deposit::HiddenDeposit;
use hidden_payment::Coin;
use holding::Holding;
use home::Card;
use key_file;
use machine::Message;
use network_file::Network;
use one_time_address::{Address, ReceiverKeys};
use plan::Plan;
use pool::Order;
use price::period_in;
use program::{Op, SomeCoins, Value};
use program_book::ProgramId;
use proof::Proof;
use purse::{with_change, Purse};
use ring_payment::{Payout, RingPayment, RING_SIZE};
use road::Road;
use signature::{from_secret, KeyPair, KeyPairUtil, PublicKey};
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use stamp::{Stamps, PERIOD};
use transaction::Transaction;
use two_views::explain_to_owner;
use user_coin::{CoinAction, CoinId};
use versions::{rules_in, VERSION};
use visitor::Visitor;
use wish::{Wish, LEAST_WORK};

/// The key that whoever has this key uses at the market of one coin. See `Wallet::market_key`.
pub fn market_key(keypair: &KeyPair, coin: &CoinId) -> KeyPair {
    // Whoever has this signature has all of these keys, so never sign it for anyone.
    let secret = keypair.sign(b"loomi market keys, never sign this for anyone");
    let seed = hash(&serialize(&("loomi market key", secret.as_ref(), coin)).unwrap());
    let mut bytes = [0; 32];
    bytes.copy_from_slice(&seed);
    from_secret(&bytes)
}

/// The last turn of an order at a market, as its owner signed it. None if this is something else.
pub fn order_ends(event: &Event) -> Option<u64> {
    match *event {
        Event::Transaction(ref tr) => match tr.plan {
            Plan::Coin(CoinAction::MarketBuy { last, .. }) | Plan::Coin(CoinAction::MarketSell { last, .. }) => Some(last),
            _ => None,
        },
        _ => None,
    }
}

pub struct Wallet {
    keypair: KeyPair,
    /// For hidden coins. They come from the keypair.
    hidden_keys: ReceiverKeys,
    /// The id of the ledger.
    seed: Hash,
    /// These go into everything that is signed. See `new_id`.
    stamps: Stamps,
    stakes: HashMap<PublicKey, i64>,
    /// See `it_is`.
    turn: u64,
    visitor: Visitor,
    /// See `only_sign`.
    only_signs: bool,
    /// The only machine that hears about payments, if there is one. See `hand_to_one`.
    helper: Option<SocketAddr>,
    /// The newest rules that it knows.
    version: u32,
    /// The rules that the network opened with.
    first_version: u32,
}

impl Wallet {
    pub fn new(
        keypair: KeyPair,
        seed: Hash,
        stakes: HashMap<PublicKey, i64>,
        machines: &[SocketAddr],
    ) -> io::Result<Self> {
        Ok(Wallet {
            hidden_keys: ReceiverKeys::from_keypair(&keypair),
            keypair,
            seed,
            stamps: Stamps::new(&seed, &stakes),
            turn: 0,
            visitor: Visitor::new(stakes.clone(), machines)?,
            stakes,
            only_signs: false,
            helper: None,
            version: VERSION,
            first_version: 1,
        })
    }

    /// This is the `VERSION` of this program. With another one it can play a wallet that is older or newer.
    pub fn know_version(&mut self, version: u32) {
        self.version = version;
    }

    /// The first turn with rules that this wallet doesn't know, and their version, as far as it has read. That
    /// turn may be still to come.
    pub fn rules_to_come(&self) -> Option<(u64, u32)> {
        if self.first_version > self.version {
            return Some((0, self.first_version));
        }
        self.visitor.first_beyond(self.version)
    }

    /// The same if those rules count by now. Then nothing leaves this wallet any more, because it doesn't know
    /// what it would be doing. Only a new version of the program helps, see `versions`.
    pub fn too_old(&self) -> Option<(u64, u32)> {
        self.rules_to_come().filter(|(first, _)| *first <= self.now())
    }

    /// Find out which rules count now. Do this before you pay. Whatever reads the ledger does it too, but
    /// before that, a wallet knows nothing newer than the opening. It has to `learn` the network first. False
    /// if nobody could show it in time.
    pub fn ask_for_rules(&self, hashes_per_turn: u64, patience: Duration) -> bool {
        self.visitor.newest_turns(1, hashes_per_turn, patience).is_some()
    }

    /// From now on, everything goes over this road. Call it before `lock`.
    pub fn use_road(&mut self, road: Arc<dyn Road>) {
        self.visitor.use_road(road);
    }

    /// From now on, only these machines can read what this wallet says and asks, and nobody in between. It
    /// doesn't tell them who it is. See `Visitor::lock`.
    pub fn lock(&mut self, network: &Hash, machines: &[Card]) {
        self.visitor.lock(network, machines);
    }

    /// How many turns were settled, as far as this wallet has seen proof. Keep that for the next time, see `seen`.
    pub fn turns_seen(&self) -> u64 {
        self.visitor.turns()
    }

    /// It saw so many the last time, and takes nothing older from now on.
    pub fn has_seen(&self, turns: u64) {
        self.visitor.has_seen(turns);
    }

    /// Did a machine only show it something older than that?
    pub fn saw_older(&self) -> bool {
        self.visitor.saw_older()
    }

    /// Say which turn it is, by the clock of the network. Otherwise this goes by the newest turn that it
    /// saw proof of. That is too old if everyone was off for a while.
    pub fn it_is(&mut self, turn: u64) {
        self.turn = turn;
    }

    /// Learn the rules of this network, so that this wallet can follow them: how long its periods are, and
    /// who votes now, if the stakes are in the ledger.
    pub fn learn(&mut self, network: &Network) {
        self.read_opening(&network.opening);
        self.visitor.follow(&network.opening, network.hashes_per_turn);
    }

    /// Read how the history opens. That is only needed if the network has periods of its own, see
    /// `Event::Period`. Its stamps are other ones then.
    pub fn read_opening(&mut self, opening: &[Entry]) {
        let period = opening.get(1).map_or(PERIOD, period_in);
        self.stamps = Stamps::with_period(&self.seed, &self.stakes, period);
        self.first_version = opening.get(1).map_or(1, rules_in);
    }

    /// Can this never be written down any more, if it wasn't until now? Only right in a network that
    /// asks for stamps. It goes by what is settled, so there is no turn left where it could turn up.
    ///
    /// An order at a market has a last turn of its own, and that is mostly sooner. No machine writes it down later.
    pub fn is_too_late(&self, event: &Event) -> bool {
        let own = order_ends(event).unwrap_or(u64::max_value());
        event.last_id().map_or(false, |id| self.visitor.turns() > self.stamps.last_turn(id).min(own))
    }

    /// Which of these are in the history that is settled? None if nobody could show it in time.
    pub fn are_written(
        &self,
        events: &[Event],
        opening: &[Entry],
        hashes_per_turn: u64,
        patience: Duration,
    ) -> Option<Vec<bool>> {
        let history = self.visitor.whole_history(opening, hashes_per_turn, patience)?;
        let is_there = |event| history.iter().any(|entry| entry.events.contains(event));
        Some(events.iter().map(is_there).collect())
    }

    /// These are left from the last time. Are some of them not written down, and all of those too late for it? None
    /// if nobody could show the ledger in time.
    ///
    /// Reading all of that can take longer than they have left. So this hands them in again first, unless it is
    /// sure already that it's too late. If they were written, that changes nothing.
    pub fn are_over(&self, events: &[Event], network: &Network, patience: Duration) -> Option<bool> {
        events.iter().filter(|event| !self.is_too_late(event)).for_each(|event| self.hand_in(event));
        if !network.is_stamped {
            return Some(false);
        }
        let written = self.are_written(events, &network.opening, network.hashes_per_turn, patience)?;
        let missing = events.iter().zip(written).filter(|(_, is_there)| !is_there);
        let missing: Vec<&Event> = missing.map(|(event, _)| event).collect();
        Some(!missing.is_empty() && missing.into_iter().all(|event| self.is_too_late(event)))
    }

    /// From now on, whatever makes a payment only signs it. Then it can be written down before it
    /// goes out with `hand_in` or `prove`. See `unsent` for why.
    pub fn only_sign(&mut self) {
        self.only_signs = true;
    }

    /// From now on, hand payments to one machine only, and ask nobody else for proof of them. It
    /// is picked by chance among those that are on, and it passes them on quietly, see `quiet`.
    /// That one can tell that they come from this computer. So it is best if it is your own, and
    /// if `new` was told about no other. Then nobody else ever hears from this wallet.
    ///
    /// None if no machine answers in time. Then nothing changes.
    pub fn hand_to_one(&mut self, patience: Duration) -> Option<SocketAddr> {
        let picked = self.visitor.pick_one(patience)?;
        self.helper = Some(picked);
        Some(picked)
    }

    /// Open the wallet whose key is in this file. The first time, make the key and the file.
    /// See `key_file` for how well it is kept.
    pub fn open(
        path: &Path,
        seed: Hash,
        stakes: HashMap<PublicKey, i64>,
        machines: &[SocketAddr],
    ) -> io::Result<Self> {
        Self::new(key_file::open_or_create(path)?, seed, stakes, machines)
    }

    /// The same for a file with a password. Checking that takes a moment on purpose.
    pub fn open_locked(
        path: &Path,
        password: &str,
        seed: Hash,
        stakes: HashMap<PublicKey, i64>,
        machines: &[SocketAddr],
    ) -> io::Result<Self> {
        Self::new(key_file::open_or_create_locked(path, password)?, seed, stakes, machines)
    }

    pub fn pubkey(&self) -> PublicKey {
        self.keypair.pubkey()
    }

    /// Sign a payment and hand it in. Nothing has happened until `prove` says so. Doing this
    /// twice makes two payments, so use `hand_in` to send the same one again.
    pub fn pay(&self, to: PublicKey, tokens: i64) -> Event {
        self.submit(Transaction::new(&self.keypair, to, tokens, self.new_id()))
    }

    /// Make a coin of your own. The signature of this event is its name.
    pub fn make_coin(&self, supply: u64) -> Event {
        self.submit(Transaction::new_coin(&self.keypair, supply, self.new_id()))
    }

    /// The same, with a name for people. See `coin_name`.
    pub fn make_named_coin(&self, supply: u64, name: CoinName) -> Event {
        self.submit(Transaction::new_named_coin(&self.keypair, supply, name, self.new_id()))
    }

    pub fn send_coin(&self, coin: CoinId, to: PublicKey, amount: u64) -> Event {
        let id = self.new_id();
        self.submit(Transaction::new_coin_payment(&self.keypair, coin, to, amount, id))
    }

    /// Make a coin that is all in its own market. See `market`.
    pub fn open_market(&self, supply: u64, name: CoinName, look: CoinLook) -> Event {
        self.submit(Transaction::new_coin_with_look(&self.keypair, supply, name, look, self.new_id()))
    }

    /// A key that this wallet only uses at the market of one coin. Orders are in the open, and with the ordinary key,
    /// everyone could see what somebody buys next to everything else that they do. Nobody else can tell that
    /// this one belongs to the same person. It always comes out the same, so there is nothing more to keep.
    pub fn market_key(&self, coin: &CoinId) -> KeyPair {
        market_key(&self.keypair, coin)
    }

    /// Buy or sell at the market of a coin, with one of the keys of this wallet. None is the ordinary one.
    pub fn trade(&self, key: Option<&KeyPair>, coin: CoinId, order: Order, last: u64) -> Event {
        let key = key.unwrap_or(&self.keypair);
        self.submit(Transaction::new_trade(key, coin, order, last, self.new_id()))
    }

    /// The same as `send_coin`, for coins that belong to another key of this wallet.
    pub fn send_coin_from(&self, key: &KeyPair, coin: CoinId, to: PublicKey, amount: u64) -> Event {
        self.submit(Transaction::new_coin_payment(key, coin, to, amount, self.new_id()))
    }

    /// Put a program in the ledger. The signature of this event is its address.
    pub fn publish(&self, code: Vec<Op>) -> Event {
        self.submit(Transaction::new_program(&self.keypair, code, self.new_id()))
    }

    /// Put a program in the ledger that may be too long for one message. A part only counts once
    /// the one before it is there, so this waits for proof of each. The signature of the last
    /// event is the address. None if it took too long, or if the program can't work.
    pub fn publish_long(&self, code: &[Op], patience: Duration) -> Option<Event> {
        let start = Instant::now();
        let mut last = None;
        for tr in Transaction::new_long_program(&self.keypair, code, self.new_id()) {
            let event = self.submit(tr);
            self.prove(&event, patience.checked_sub(start.elapsed())?)?;
            last = Some(event);
        }
        last
    }

    /// Run a program, and give it `tokens`. If it refuses, nobody writes the call down.
    pub fn call(&self, program: ProgramId, tokens: i64, input: Vec<Value>) -> Event {
        let id = self.new_id();
        self.submit(Transaction::new_program_call(&self.keypair, program, tokens, input, id))
    }

    /// Run a program, and give it some of a coin that people made besides the `tokens`.
    pub fn call_with_coins(
        &self,
        program: ProgramId,
        tokens: i64,
        coins: SomeCoins,
        input: Vec<Value>,
    ) -> Event {
        let (key, id) = (&self.keypair, self.new_id());
        let tr = Transaction::new_program_call_with_coins(key, program, tokens, coins, input, id);
        self.submit(tr)
    }

    /// A different `last_id` for everything that is signed. The same words always lead to the
    /// same signature, and the accountant takes each signature only once. So without this, a
    /// second payment of the same amount to the same person would be lost.
    ///
    /// Ethereum numbers each account's transactions for this, and Solana puts in a recent hash.
    /// This is a `stamp`, which also says for which network it is and until when.
    pub fn new_id(&self) -> Hash {
        self.stamps.make(self.now())
    }

    fn now(&self) -> u64 {
        // So many turns are settled, and the first one has the number zero. The next one may not have
        // started yet, and a stamp for it is refused if it is in another period.
        self.turn.max(self.visitor.turns().saturating_sub(1))
    }

    fn read_purse(&self, history: &[Entry]) -> Purse {
        let mut purse = Purse::new(history, &self.pubkey(), &self.hidden_keys);
        purse.it_is(self.now());
        purse
    }

    /// Turn public money into a hidden coin of your own. Everyone sees this, and how much it is.
    pub fn hide(&self, tokens: u64) -> Event {
        let made = CoinNote::new(&self.hidden_address(), tokens);
        let (coin, note) = made.expect("a wallet's own address is valid");
        let id = self.new_id();
        let deposit = HiddenDeposit::with_note(&self.keypair, &coin, Some(note), id);
        self.submit_event(Event::HiddenDeposit(deposit))
    }

    /// Hide money when there may be too few coins to hide among. It makes as many as are missing,
    /// or only one if there are enough. That makes paying in private possible, but not good yet:
    /// everyone can see who made all these coins. It gets better when others hide money as well.
    pub fn hide_in_parts(&self, purse: &Purse, tokens: u64) -> Vec<Event> {
        let count = (RING_SIZE.saturating_sub(purse.crowd()) as u64).max(1).min(tokens);
        // The first ones get what is left over.
        let sizes = (0..count).map(|i| tokens / count + (i < tokens % count) as u64);
        sizes.map(|size| self.hide(size)).collect()
    }

    /// Where others can send hidden money. It never appears in the ledger, so it can be handed
    /// out many times.
    pub fn hidden_address(&self) -> Address {
        self.hidden_keys.address()
    }

    /// Read the whole history to find your hidden coins. For `opening` and `hashes_per_turn` see
    /// `Visitor::whole_history`. The machines don't learn which coins are yours, because
    /// everyone who asks gets everything.
    pub fn purse(
        &self,
        opening: &[Entry],
        hashes_per_turn: u64,
        patience: Duration,
    ) -> Option<Purse> {
        let history = self.visitor.whole_history(opening, hashes_per_turn, patience)?;
        Some(self.read_purse(&history))
    }

    /// The same, and how much open money you have. That is worked out from the history too. Asking
    /// for a balance would be faster, but it tells every machine which key is yours.
    pub fn everything(
        &self,
        opening: &[Entry],
        hashes_per_turn: u64,
        patience: Duration,
    ) -> Option<(Purse, i64)> {
        let (purse, books) = self.with_books(opening, hashes_per_turn, patience)?;
        Some((purse, books.get_balance(&self.pubkey()).unwrap_or(0)))
    }

    /// The same with everything that is in the open, also about others. See `owner`.
    pub fn with_books(
        &self,
        opening: &[Entry],
        hashes_per_turn: u64,
        patience: Duration,
    ) -> Option<(Purse, Accountant)> {
        let history = self.visitor.whole_history(opening, hashes_per_turn, patience)?;
        let books = Accountant::replay(&history, &self.seed, None).ok()?;
        Some((self.read_purse(&history), books))
    }

    /// Read the whole history and tell what happened to your hidden money, in plain words. Compare
    /// it with `explain_to_stranger`, which is what everyone else gets out of the same history.
    pub fn hidden_story(
        &self,
        opening: &[Entry],
        hashes_per_turn: u64,
        patience: Duration,
    ) -> Option<Vec<String>> {
        let history = self.visitor.whole_history(opening, hashes_per_turn, patience)?;
        Some(explain_to_owner(&history, &self.seed, &self.pubkey(), &self.hidden_keys))
    }

    /// Pay without showing how much, to whom, or with which coins. If this costs something, the fee
    /// comes out of the hidden money too. None if there isn't enough in `purse`, if there are too few coins in
    /// the ledger to hide among, see `Purse::crowd`, or if this wallet is `too_old`.
    /// Get a new purse after each payment, because the coins in the old one may be spent. To
    /// send the same payment again, use `hand_in`, since a second one would give the coin away.
    pub fn pay_hidden(&self, purse: &Purse, to: &Address, tokens: u64) -> Option<Event> {
        // One new coin for them, and one for the change.
        if self.too_old().is_some() {
            return None;
        }
        let last_id = self.new_id();
        let (spent, fee) = purse.pick_for(&last_id, tokens, 2)?;
        let sum: u64 = spent.iter().map(|(coin, _)| coin.tokens).sum();
        let to = with_change((*to, tokens), (self.hidden_address(), sum - tokens - fee));
        let payment = RingPayment::with_fee(&spent, &to, None, fee, &last_id)?;
        Some(self.submit_event(Event::RingPayment { payment, last_id }))
    }

    /// Move your coins from before there were addresses to ones that have one, so that they can hide too.
    /// Everyone sees which coins those were. Do it before you pay with them, and not in the same moment.
    /// They don't go together, because that would show that they belong to one person. This only works where
    /// payments are free, because there is no place for a fee in it.
    pub fn bring_in(&self, purse: &Purse) -> Vec<Event> {
        let move_one = |coin: Coin| {
            let last_id = self.new_id();
            // Two new coins, as in every other payment.
            let to = with_change((self.hidden_address(), coin.tokens), (self.hidden_address(), 0));
            let payment = AddressedPayment::new(&[coin], &to, &last_id)?;
            Some(self.submit_event(Event::AddressedPayment { payment, last_id }))
        };
        purse.without_address().into_iter().filter_map(move_one).collect()
    }

    /// Take money out of hiding and give it to `to`, which may be yourself. Everyone sees who gets
    /// it and how much, but not from whom or what is left. None for the same reasons as in
    /// `pay_hidden`, or if `tokens` is zero.
    pub fn unhide(&self, purse: &Purse, to: PublicKey, tokens: u64) -> Option<Event> {
        if self.too_old().is_some() {
            return None;
        }
        let last_id = self.new_id();
        let (spent, fee) = purse.pick_for(&last_id, tokens, 1)?;
        let sum: u64 = spent.iter().map(|(coin, _)| coin.tokens).sum();
        let change = [(self.hidden_address(), sum - tokens - fee)];
        let payout = Some(Payout { to, tokens });
        let payment = RingPayment::with_fee(&spent, &change, payout, fee, &last_id)?;
        Some(self.submit_event(Event::RingPayment { payment, last_id }))
    }

    fn submit(&self, tr: Transaction) -> Event {
        self.submit_event(Event::Transaction(tr))
    }

    fn submit_event(&self, event: Event) -> Event {
        if !self.only_signs {
            self.hand_in(&event);
        }
        event
    }

    /// Give this to every machine, or quietly to one after `hand_to_one`. Doing it twice is
    /// harmless, because the accountant takes the same signature only once. Everything that a wallet
    /// signs goes out here, so if it is `too_old`, this does nothing.
    pub fn hand_in(&self, event: &Event) {
        if self.too_old().is_some() {
            return;
        }
        match self.helper {
            Some(ref machine) => self.visitor.send(&Message::Quiet(event.clone()), machine),
            None => self.visitor.send_to_all(&Message::Event(event.clone())),
        }
    }

    /// A wish for so much test money, to be paid into this wallet. It doesn't say whose it is, see `wish`. This
    /// takes a moment, because it has to have some work in it. With more `work` it is granted earlier.
    pub fn wish(&self, tokens: u64, work: u32) -> Wish {
        let wish = Wish::new(&self.hidden_address(), tokens, self.new_id());
        let mut wish = wish.expect("a wallet's own address is valid");
        wish.dig_until(work.max(LEAST_WORK));
        wish
    }

    /// Ask for test money, quietly, at the machine from `hand_to_one`. False if there is none: everyone would
    /// see where this comes from. Asking twice with the same wish is harmless. The money comes with a later
    /// `purse`.
    pub fn ask(&self, wish: &Wish) -> bool {
        match self.helper.filter(|_| self.too_old().is_none()) {
            Some(ref machine) => {
                self.visitor.send(&Message::QuietWish(wish.clone()), machine);
                true
            }
            None => false,
        }
    }

    /// Did this wish run out? Then nobody grants it any more, and only a new one helps. It goes by what is settled. A
    /// gift that was given in the last moment can still come, and then somebody who asks again gets two.
    pub fn is_wish_over(&self, wish: &Wish) -> bool {
        self.visitor.turns() > self.stamps.last_turn(&wish.last_id)
    }

    /// Is the coin from this wish in the ledger that `purse` was made from?
    pub fn is_granted(&self, wish: &Wish, purse: &Purse) -> bool {
        wish.commitment().map_or(false, |coin| purse.has_seen(&coin))
    }

    /// Ask one machine after another until there is proof that `event` was written down. It
    /// may have been lost, so hand it in again each time that all of them were asked. After
    /// `hand_to_one` this only asks that one.
    ///
    /// None doesn't mean that it won't happen. Somebody may still write it down later.
    pub fn prove(&self, event: &Event, patience: Duration) -> Option<Proof> {
        let start = Instant::now();
        while start.elapsed() <= patience {
            let proof = match self.helper {
                Some(machine) => self.visitor.find_at(&[machine], &event.seal()),
                None => self.visitor.find(&event.seal()),
            };
            if let Some(proof) = proof.filter(|proof| proof.receipt.event == *event) {
                return Some(proof);
            }
            self.hand_in(event);
        }
        None
    }

    /// How often this machine tried to fool this wallet. See `Visitor::lies`.
    pub fn lies(&self, machine: &SocketAddr) -> usize {
        self.visitor.lies(machine)
    }

    /// What does this person have? Anything older than what this wallet has seen doesn't count.
    /// So after `prove`, the payment is in the balance too.
    pub fn balance_of(&self, owner: &PublicKey, patience: Duration) -> Option<i64> {
        self.visitor.balance_of(owner, patience)
    }

    /// How much of a coin does this person have? Coins they set aside in an offer don't count.
    pub fn coin_balance(
        &self,
        coin: &CoinId,
        owner: &PublicKey,
        patience: Duration,
    ) -> Option<u64> {
        let (coin, owner) = (*coin, *owner);
        self.visitor.amount_of(&Holding::Coin { coin, owner }, patience)
    }

    /// How much money does this program hold?
    pub fn held_by(&self, program: &ProgramId, patience: Duration) -> Option<u64> {
        self.visitor.amount_of(&Holding::Program(*program), patience)
    }

    /// How much of a coin that people made does this program hold?
    pub fn coins_held_by(
        &self,
        program: &ProgramId,
        coin: &CoinId,
        patience: Duration,
    ) -> Option<u64> {
        let (program, coin) = (*program, *coin);
        self.visitor.amount_of(&Holding::ProgramCoin { program, coin }, patience)
    }

    /// What does this program keep in a memory slot? An empty one is zero.
    pub fn read_slot(&self, program: &ProgramId, slot: u8, patience: Duration) -> Option<Value> {
        let program = *program;
        self.visitor.value_of(&Holding::Slot { program, slot }, patience)
    }

    /// Read the note that this program filed under two values. Without a note it is zero.
    pub fn recall(
        &self,
        program: &ProgramId,
        (first, second): (Value, Value),
        patience: Duration,
    ) -> Option<Value> {
        let program = *program;
        self.visitor.value_of(&Holding::Note { program, first, second }, patience)
    }
}
