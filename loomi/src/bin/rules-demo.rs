//! Four machines change their rules while they run. Before that, a stranger can follow a hidden coin from
//! hand to hand. From one turn on nobody can pay like that any more, and the trail ends. One machine was
//! never updated. It stops and says why, gets the new version and goes on. So does a wallet. Then a new
//! network opens, and there the old way never works at all. Run it with `cargo run --bin rules-demo`. It
//! takes about two minutes, and makes new keys every time.
//!
//! Each machine has its own threads, socket, ledger file and copy of the ledger. The rules are the ones of
//! every network with stakes, but a period has only 10 turns instead of 600, so the change comes soon. All
//! four run the same program here. The fourth is told to know only the first rules, and that plays a program
//! that nobody updated. The old wallets are played like that too. See `versions` and `stranger`.

extern crate solana;

use solana::accountant::{Accountant, AccountingError};
use solana::addressed_payment::AddressedPayment;
use solana::coin_note::CoinNote;
use solana::commitment::Commitment;
use solana::entry::{next_hash, Entry};
use solana::event::Event;
use solana::explorer::coin_names;
use solana::hidden_deposit::HiddenDeposit;
use solana::hidden_payment::Coin;
use solana::home::Card;
use solana::machine::Machine;
use solana::mint::Mint;
use solana::network_file::Network;
use solana::node::{Clock, Node};
use solana::one_time_address::ReceiverKeys;
use solana::purse::Purse;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::stamp::Stamps;
use solana::stranger::Stranger;
use solana::transaction::Transaction;
use solana::two_views::explain_to_stranger;
use solana::versions::{explain_change, explain_stop, explain_wallet_stop, HIDDEN_SENDERS};
use solana::wallet::Wallet;
use std::env::temp_dir;
use std::fmt::Debug;
use std::fs::{create_dir, remove_dir_all};
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::process::{exit, id};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

/// This is about the first change that there ever was. Newer rules came later, and every machine and network in
/// here is told to know only these.
const NEW: u32 = HIDDEN_SENDERS;

const MACHINES: usize = 4;
/// It counts from zero, but on the screen it is machine 4.
const OLD: usize = 3;
const STAKE: i64 = 1_000;
const PERIOD: u64 = 10;
const BANK: i64 = 10_000;

/// Hidden coins of other people, to hide among.
const CROWD: usize = 9;
/// What is in Ann's coins: an ordinary one, and one from before coins had addresses.
const COIN: u64 = 100;
const FIRST_KIND: u64 = 70;

/// Stop with an error when something takes longer than this.
const PATIENCE: Duration = Duration::from_secs(240);

/// A program that is built to find mistakes in is many times slower, so it gets more time.
fn turn_length() -> Duration {
    Duration::from_millis(if cfg!(debug_assertions) { 1_000 } else { 400 })
}

fn folder() -> PathBuf {
    temp_dir().join(format!("loomi-rules-{}", id()))
}

fn give_up(what: &str) -> ! {
    println!("\n{} went wrong or took too long. i stop here.", what);
    let _ = remove_dir_all(folder());
    exit(1);
}

fn good<T, E: Debug>(what: &str, result: Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&format!("{} ({:?})", what, err)))
}

fn found<T>(what: &str, option: Option<T>) -> T {
    option.unwrap_or_else(|| give_up(what))
}

/// Stop if this isn't so. Everything that is printed about the ledger was looked up in it.
fn check(what: &str, is_so: bool) {
    if !is_so {
        give_up(what);
    }
}

/// Wait until this returns something.
fn wait_for<T, F: FnMut() -> Option<T>>(what: &str, mut look: F) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        if start.elapsed() > PATIENCE {
            give_up(what);
        }
        sleep(Duration::from_millis(20));
    }
}

/// All that is certain on this machine.
fn certain(machine: &Machine) -> Option<&[Entry]> {
    let vote = machine.certain()?;
    let history = machine.history().get(..2 + vote.slot as usize)?;
    Some(history).filter(|history| history.last().map(|entry| entry.id) == Some(vote.id))
}

fn has(history: &[Entry], event: &Event) -> bool {
    history.iter().any(|entry| entry.events.contains(event))
}

struct Show {
    /// Its files start with this.
    name: &'static str,
    network: Network,
    stamps: Stamps,
    began: SystemTime,
    keys: Vec<Mint>,
    addrs: Vec<SocketAddr>,
    nodes: Vec<Option<Node>>,
}

impl Show {
    /// Open a network with the rules of version `first`. There is a machine for each of the `versions`, and
    /// that is what it knows.
    fn new(name: &'static str, bank: &KeyPair, first: u32, versions: &[u32]) -> Self {
        let keys: Vec<Mint> = versions.iter().map(|_| Mint::new(1)).collect();
        let stakes = keys.iter().map(|key| (key.pubkey(), STAKE)).collect();
        // Everything is free here, because the first ways to pay in secret had no place for a fee.
        let network = Network::open_with_stakes(bank, BANK, &stakes, 0, PERIOD, 0).with_rules(first);
        let socket = |_| good("finding a free port", UdpSocket::bind("127.0.0.1:0"));
        let sockets: Vec<UdpSocket> = versions.iter().map(socket).collect();
        let mut show = Show {
            name,
            stamps: Stamps::with_period(&network.seed, &stakes, PERIOD),
            network,
            began: SystemTime::now(),
            addrs: sockets.iter().map(|socket| socket.local_addr().unwrap()).collect(),
            keys,
            nodes: versions.iter().map(|_| None).collect(),
        };
        for (i, (socket, version)) in sockets.into_iter().zip(versions).enumerate() {
            show.start(i, *version, socket);
        }
        show
    }

    /// Switch a machine on with a program that knows the rules up to `version`. All it has from before is
    /// what is in its files. Returns how many turns that were.
    fn start(&mut self, i: usize, version: u32, socket: UdpSocket) -> usize {
        let mut machine = good("the opening", self.network.machine(self.keys[i].keypair()));
        machine.know_version(version);
        let turns = good("reading a ledger", machine.keep_ledger(&self.ledger(i))).turns;
        let promises = folder().join(format!("{}-promises-{}", self.name, i + 1));
        good("reading the promises", machine.keep_promises(&promises));
        let clock = Clock::new(self.began, turn_length());
        let node = Node::start_locked(machine, socket, &self.addrs, clock);
        self.nodes[i] = Some(good("starting a machine", node));
        turns
    }

    fn ledger(&self, i: usize) -> PathBuf {
        folder().join(format!("{}-ledger-{}", self.name, i + 1))
    }

    fn now(&self) -> u64 {
        Clock::new(self.began, turn_length()).turn().unwrap_or(0)
    }

    fn say(&self, what: &str) {
        println!("  turn {}: {}", self.now(), what);
    }

    fn wait_until(&self, turn: u64) {
        wait_for("a turn", || Some(()).filter(|_| self.now() >= turn));
    }

    fn on(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().flatten()
    }

    /// Look at a machine that is on.
    fn look<T, F: FnOnce(&Machine) -> T>(&self, i: usize, question: F) -> T {
        self.nodes[i].as_ref().expect("it is on").look(question)
    }

    fn history(&self, i: usize) -> Vec<Entry> {
        self.look(i, |machine| machine.history().to_vec())
    }

    /// Hand these in, and wait until they are certain on every machine that is on.
    fn write(&self, events: &[Event]) {
        // Say it again in each turn, as a wallet does, because a message can get lost.
        let mut said = None;
        wait_for("writing something down", || {
            let now = Some(self.now());
            if said != now {
                self.on().for_each(|node| drop(node.submit_all(events.to_vec())));
                said = now;
            }
            let is_done = |machine: &Machine| certain(machine).map_or(false, |history| {
                events.iter().all(|event| has(history, event))
            });
            Some(()).filter(|_| self.on().all(|node| node.look(&is_done)))
        });
    }

    fn switch_off(&mut self) {
        self.nodes.iter_mut().for_each(|node| drop(node.take().map(|node| node.stop())));
    }

    fn turn_of(&self, event: &Event) -> usize {
        let place = self.history(0).iter().position(|entry| entry.events.contains(event));
        found("finding a payment", place) - 2
    }

    /// A wallet that talks to all machines, and that nobody in between can read.
    fn wallet(&self, key: KeyPair) -> Wallet {
        let stakes = self.network.stakes();
        let wallet = Wallet::new(key, self.network.seed, stakes, &self.addrs);
        let mut wallet = good("opening a wallet", wallet);
        let cards = self.keys.iter().zip(&self.addrs);
        let cards = cards.map(|(key, address)| Card { key: key.pubkey(), address: *address });
        wallet.lock(&self.network.opening[1].id, &cards.collect::<Vec<_>>());
        wallet.learn(&self.network);
        wallet.only_sign();
        wallet
    }

    /// Read the whole ledger, and find what belongs to this wallet.
    fn read(&self, wallet: &mut Wallet) -> Purse {
        wallet.it_is(self.now());
        let (opening, length) = (&self.network.opening, self.network.hashes_per_turn);
        let mut purse = found("reading the ledger", wallet.purse(opening, length, PATIENCE));
        purse.it_is(self.now());
        purse
    }

    /// Would whoever follows this history take `event` in this turn?
    fn takes(&self, history: &[Entry], event: &Event, turn: u64) -> Result<(), AccountingError> {
        let mut history = history[..2 + turn as usize].to_vec();
        let last = history[history.len() - 1].id;
        let events = vec![event.clone()];
        history.push(Entry { num_hashes: 2, id: next_hash(&last, 2, &events), events });
        Accountant::replay(&history, &self.network.seed, None).map(|_| ())
    }
}

/// Somebody with hidden money.
struct Person {
    key: Mint,
    hidden: ReceiverKeys,
}

impl Person {
    fn new() -> Self {
        let key = Mint::new(1);
        Person { hidden: ReceiverKeys::from_keypair(&key.keypair()), key }
    }

    fn pubkey(&self) -> PublicKey {
        self.key.pubkey()
    }

    fn total(&self, history: &[Entry]) -> u64 {
        Purse::new(history, &self.pubkey(), &self.hidden).total()
    }
}

/// A coin for this person, paid for by the bank.
fn gift(bank: &KeyPair, to: &ReceiverKeys, stamps: &Stamps) -> (Commitment, Event) {
    let (coin, note) = found("a hidden address", CoinNote::new(&to.address(), COIN));
    let id = stamps.make(0);
    let deposit = HiddenDeposit::with_note(bank, &coin, Some(note), id);
    (coin.commitment(), Event::HiddenDeposit(deposit))
}

fn open_gift(gift: &Event, owner: &Person) -> Coin {
    let opened = match *gift {
        Event::HiddenDeposit(ref deposit) => {
            deposit.note.as_ref().and_then(|note| note.open(&owner.hidden, &deposit.coin))
        }
        _ => None,
    };
    found("opening a gift", opened).0
}

/// An old wallet tries to pay with what is in this purse. It has to refuse, and to know since which turn.
fn refuse_to_pay(wallet: &Wallet, purse: &Purse, to: &Person, tokens: u64, since: u64) {
    let paid = wallet.pay_hidden(purse, &to.hidden.address(), tokens);
    let stopped = found("stopping an old wallet", wallet.too_old());
    check("not paying with an old wallet", paid.is_none() && stopped == (since, NEW));
    println!("    {}", explain_wallet_stop(stopped, 1));
}

/// Pay in the old way. It hides how much it is and for whom, but names the coin that it uses. Returns the
/// payment, and the coin that `to` gets.
fn pay_the_old_way(show: &Show, coin: &Coin, from: &Person, to: &Person, tokens: u64) -> (Event, Coin) {
    let last_id = show.stamps.make(show.now());
    let to_whom = [(to.hidden.address(), tokens), (from.hidden.address(), coin.tokens - tokens)];
    let payment = AddressedPayment::new(&[coin.clone()], &to_whom, &last_id);
    let payment = found("a payment", payment);
    let got = found("reading a note", payment.coins_for(&to.hidden).into_iter().next()).0;
    (Event::AddressedPayment { payment, last_id }, got)
}

/// What a stranger can be sure of about where a coin went.
fn tell_trail(history: &[Entry], coin: &Commitment) -> usize {
    let steps = Stranger::new(history).trail(history, coin);
    for step in &steps {
        println!("    turn {}: somebody paid with {}, and that became {}", step.turn,
            coin_names(&step.used), coin_names(&step.made));
    }
    steps.len()
}

/// Nothing old is in this one, so the newest rules count from its first turn on.
fn open_a_new_network() {
    let bank = KeyPair::new();
    let mut show = Show::new("new", &bank, NEW, &[NEW; 3]);
    println!("\nsomebody opens a new network with three machines. it starts with version {} of the rules.",
        NEW);
    let (dave, eve) = (Person::new(), Person::new());
    let mut gifts = vec![gift(&bank, &dave.hidden, &show.stamps).1];
    gifts.extend((0..CROWD).map(|_| gift(&bank, &ReceiverKeys::new(), &show.stamps).1));
    show.write(&gifts);
    show.say(&format!("dave and {} others have a hidden coin with {} in it.", CROWD, COIN));

    // Nobody can make a coin that could never hide, and nobody can name the one that pays.
    let id = show.stamps.make(show.now());
    let bare = HiddenDeposit::new(&bank, &dave.hidden.deposit_coin(FIRST_KIND, &id), id);
    let bare = Event::HiddenDeposit(bare);
    let daves = open_gift(&gifts[0], &dave);
    let (named, _) = pay_the_old_way(&show, &daves, &dave, &eve, 60);
    let refused = [bare, named];
    show.on().for_each(|node| drop(node.submit_all(refused.to_vec())));
    let start = show.now();
    show.say("the bank tries to make a coin of the first kind, and dave tries to pay eve 60 in the old way. \
        every machine hears of both.");
    show.wait_until(start + 5);
    for i in 0..show.nodes.len() {
        let history = show.history(i);
        check("refusing the old ways", !refused.iter().any(|event| has(&history, event)));
        let turns = history.len() as u64 - 2;
        let gone = Err(AccountingError::ShowsTheCoin);
        check("refusing the old kind of coin from the start", show.takes(&history, &refused[0], 0) == gone);
        check("refusing the old way to pay", show.takes(&history, &refused[1], turns) == gone);
    }
    show.say("nobody has written them down. a coin of the first kind would have been refused in turn 0 too.");

    let mut wallet = show.wallet(dave.key.keypair());
    let purse = show.read(&mut wallet);
    let paid = found("dave's payment", wallet.pay_hidden(&purse, &eve.hidden.address(), 60));
    show.write(&[paid]);
    let history = show.history(0);
    check("dave's payment", (dave.total(&history), eve.total(&history)) == (COIN - 60, 60));
    show.say("dave pays eve 60 in the way that hides the coin. that is written down, and eve finds her 60.");

    println!("  eve tries to pay dave 5 with an old wallet:");
    let mut old_wallet = show.wallet(eve.key.keypair());
    old_wallet.know_version(1);
    let purse = show.read(&mut old_wallet);
    refuse_to_pay(&old_wallet, &purse, &dave, 5, 0);
    show.switch_off();
}

fn main() {
    // This fails if there is something already, because that could be somebody's ledger.
    if let Err(err) = create_dir(folder()) {
        println!("i can't make the folder {}: {}", folder().display(), err);
        exit(1);
    }
    let bank = KeyPair::new();
    let mut versions = [NEW; MACHINES];
    versions[OLD] = 1;
    let mut show = Show::new("first", &bank, 1, &versions);
    println!("four machines start one network. machines 1, 2 and 3 have a new version of the program. nobody \
        updated machine 4.");

    // Money for everyone. Ann hides some of hers like people did at first.
    let (ann, bob, carol) = (Person::new(), Person::new(), Person::new());
    let (coin, event) = gift(&bank, &ann.hidden, &show.stamps);
    let mut gifts = vec![event];
    gifts.extend((0..CROWD).map(|_| gift(&bank, &ReceiverKeys::new(), &show.stamps).1));
    let pocket = Transaction::new(&bank, ann.pubkey(), FIRST_KIND as i64, show.stamps.make(0));
    gifts.push(Event::Transaction(pocket));
    show.write(&gifts);
    let id = show.stamps.make(show.now());
    let first_kind = ann.hidden.deposit_coin(FIRST_KIND, &id);
    show.write(&[Event::HiddenDeposit(HiddenDeposit::new(&ann.key.keypair(), &first_kind, id))]);
    show.say(&format!("{} people have a hidden coin with {} in it. ann has one, {}, and one of the very \
        first kind with {}.", CROWD + 1, COIN, coin_names(&[coin]), FIRST_KIND));

    println!("\nthe old way to pay in secret hides how much it is, and for whom. but it says which coin it \
        uses.");
    let anns = open_gift(&gifts[0], &ann);
    let (first_paid, bobs) = pay_the_old_way(&show, &anns, &ann, &bob, 60);
    show.write(&[first_paid.clone()]);
    show.say("ann pays bob 60 like that.");
    let (second_paid, _) = pay_the_old_way(&show, &bobs, &bob, &carol, 25);
    show.write(&[second_paid.clone()]);
    show.say("bob pays carol 25 like that.");
    println!("  a stranger knows that ann's coin is {}, maybe because he gave it to her. he reads the \
        ledger, and follows it:", coin_names(&[coin]));
    let steps = tell_trail(&show.history(0), &coin);
    check("following the coin", steps == 2);

    println!("\nmachines 1, 2 and 3 wrote into the ledger that they know version {} of the rules. that is \
        three quarters, and enough.", NEW);
    let changes: Vec<(u64, u32)> = show.on().map(|node| {
        wait_for("the decision", || node.look(|machine| machine.settled_change()))
    }).collect();
    check("agreeing on a turn", changes.iter().all(|change| *change == changes[0]));
    let first = changes[0].0;
    show.say(&format!("all four read the same turn in it: {}. nobody can call it off now.", first));
    println!("  machine 1 tells its owner: {}", explain_change(changes[0], NEW));
    println!("  machine 4 tells its owner: {}", explain_change(changes[0], 1));
    println!("  the owner of machine 4 doesn't look. i wait until turn {}.", first);

    // What bob has left from before. He tries to pay with it when the change is over.
    show.wait_until(first + 2);
    println!("\nturn {} is over.", first);
    let payments = |event: &Event| match *event {
        Event::AddressedPayment { ref payment, .. } => payment.coins_for(&bob.hidden),
        _ => vec![],
    };
    let left = found("bob's change", payments(&second_paid).into_iter().next()).0;
    let (refused, _) = pay_the_old_way(&show, &left, &bob, &carol, 10);
    show.on().for_each(|node| drop(node.submit(refused.clone())));
    let now = show.now();
    show.say("bob tries to pay carol 10 in the old way, and hands it to every machine.");
    let histories: Vec<Vec<Entry>> = (0..OLD).map(|i| {
        wait_for("the first turns with the new rules", || {
            Some(show.history(i)).filter(|history| history.len() as u64 > 2 + first)
        })
    }).collect();
    for (i, history) in histories.iter().enumerate() {
        let (before, after) = (show.takes(history, &refused, first - 1), show.takes(history, &refused, first));
        check("switching in the same turn",
            before.is_ok() && after == Err(AccountingError::ShowsTheCoin));
        println!("    machine {}: in turn {} this would have been fine. from turn {} on it isn't, because \
            it shows the coin.", i + 1, first - 1, first);
    }
    show.wait_until(now + 5);
    check("refusing the old way", (0..OLD).all(|i| !has(&show.history(i), &refused)));
    let left = bob.total(&show.history(0));
    check("keeping bob's money", left == 35);
    show.say(&format!("five turns later nobody has written it down. bob still has his {}.", left));

    let (stopped, turns) = wait_for("machine 4 to stop", || show.look(OLD, |machine| {
        machine.too_old().map(|stopped| (stopped, machine.history().len() - 2))
    }));
    check("stopping in time", stopped == (first, NEW) && turns as u64 <= first);
    println!("\nmachine 4 went as far as turn {}, and says:", turns - 1);
    println!("    {}", explain_stop(stopped, 1));
    drop(found("switching off machine 4", show.nodes[OLD].take()).stop());

    println!("\nthe other three go on. ann wants to pay bob with all that she has from before the change.");
    let mut wallet = show.wallet(ann.key.keypair());
    let purse = show.read(&mut wallet);
    let moved = wallet.bring_in(&purse);
    check("the coin of the first kind", moved.len() == 1 && purse.total() == 40 + FIRST_KIND);
    show.write(&moved);
    show.say(&format!("a coin of the first kind has no address, so it can't hide among others. her wallet \
        moves the {} into one that can. that shows the old coin one last time.", FIRST_KIND));
    let purse = show.read(&mut wallet);
    let all = purse.total();
    let paid = found("the private payment", wallet.pay_hidden(&purse, &bob.hidden.address(), all));
    show.write(&[paid.clone()]);
    show.say(&format!("she pays bob {} in secret. everything is spent.", all));
    let history = show.history(0);
    check("ann's payment", ann.total(&history) == 0 && bob.total(&history) == 35 + all);

    println!("  the same stranger looks again. this is all that he finds out about it:");
    let lines = explain_to_stranger(&history, &show.network.seed);
    let heading = format!("turn {}:", show.turn_of(&paid));
    let line = lines.iter().skip_while(|line| **line != heading).nth(1);
    println!("    {}", found("the stranger's line", line).trim());
    println!("  and this is how far he can follow ann's coin {} now:", coin_names(&[coin]));
    let steps = tell_trail(&history, &coin);
    check("the end of the trail", steps == 2);
    println!("    there it ends. ann spent what was left of it, and he can't tell.");
    println!("  bob's wallet reads the same ledger, and finds {}.", bob.total(&history));

    println!("\nbob has a wallet that nobody updated either. he tries to pay carol 10 in secret with it, and it \
        says:");
    let mut old_wallet = show.wallet(bob.key.keypair());
    old_wallet.know_version(1);
    let purse = show.read(&mut old_wallet);
    check("reading with an old wallet", purse.total() == 35 + all);
    refuse_to_pay(&old_wallet, &purse, &carol, 10, first);
    drop(old_wallet);
    let mut wallet = show.wallet(bob.key.keypair());
    let purse = show.read(&mut wallet);
    let bobs = wallet.pay_hidden(&purse, &carol.hidden.address(), 10);
    show.write(&[found("bob's payment", bobs)]);
    let history = show.history(0);
    let (bobs, carols) = (bob.total(&history), carol.total(&history));
    check("bob's payment", (bobs, carols) == (35 + all - 10, 25 + 10));
    show.say(&format!("with the new version it works, with the same key. bob has {} now, and carol {}.",
        bobs, carols));

    println!("\nsomebody gives machine 4 the new version, and starts it again.");
    let socket = good("its old address", UdpSocket::bind(show.addrs[OLD]));
    let had = show.start(OLD, NEW, socket);
    let target = show.history(0).len();
    wait_for("machine 4 to catch up", || show.look(OLD, |machine| {
        certain(machine).filter(|history| history.len() >= target).map(|_| ())
    }));
    check("missing nothing", has(&show.history(OLD), &paid));
    show.say(&format!("it had {} turns in its own folder, got the rest from the others, and checked all of \
        it with the new rules.", had));
    let old = show.keys[OLD].pubkey();
    wait_for("machine 4 to say that it is ready", || show.look(0, |machine| {
        certain(machine)?.iter().flat_map(|entry| &entry.events).find_map(|event| match *event {
            Event::Ready(ref ready) if ready.voter == old && ready.version == NEW => Some(()),
            _ => None,
        })
    }));
    show.say("now it says in the ledger that it knows the new rules too.");

    // Look at the same point of all four.
    let ends: Vec<Vec<Entry>> = (0..MACHINES).map(|i| {
        wait_for("the end", || show.look(i, |machine| certain(machine).map(|history| history.to_vec())))
    }).collect();
    let length = ends.iter().map(|history| history.len()).min().unwrap_or(0);
    check("keeping one history", ends.iter().all(|end| end[..length] == ends[0][..length]));
    let books = good("adding up the ledger", Accountant::replay(&ends[0][..length], &show.network.seed, None));
    let open = books.balances.values().sum::<i64>() as u64;
    let (hidden, staked) = (books.hidden_total, books.staked());
    println!("\nall four have the same {} turns. {} in the open, {} in secret and {} at stake is {}, as \
        much as at the start.", length - 2, open, hidden, staked, open + hidden + staked);
    let begin = BANK as u64 + STAKE as u64 * MACHINES as u64;
    check("keeping the money", open + hidden + staked == begin);

    // The nodes let go of their files first.
    show.switch_off();
    println!("\nall are off now. i check the file of machine 4 with both programs:");
    for version in 1..NEW + 1 {
        let mut reader = good("the opening", show.network.machine(KeyPair::new()));
        reader.know_version(version);
        let check_up = good("checking the ledger", reader.check_ledger(&show.ledger(OLD)));
        check("the ledger of machine 4", check_up.is_whole());
        let which = if version < NEW { "old" } else { "new" };
        println!("  the {} one: {}", which, found("the last line", check_up.explain().pop()));
    }

    open_a_new_network();

    println!("\nwhat this doesn't show: all of it ran on one computer, with short periods. the old machine \
        and the old wallets were the same program, told to know only the first rules. a machine can also say that it is ready when it \
        isn't. a payment hides among 8 coins, which is a small crowd, and everyone sees how many coins it \
        used. ann paid right after she moved a coin, and a stranger could guess that one from the time. what was paid in the \
        old way before the change stays in the ledger, and can be followed for ever.");
    let _ = remove_dir_all(folder());
}
