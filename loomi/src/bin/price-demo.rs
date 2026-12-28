//! Mia makes a coin, and its price moves from the first turn on, about once in a second. You see it go up and down while ten
//! robots, ann and ben buy at different times. After that, a machine that cheats squeezes a big order. Run it with
//! `cargo run --bin price-demo`. It takes about two minutes, and makes new keys each time.
//!
//! The four machines are the real program, each a process of its own, and the fourth one belongs to mallory, see
//! `cutter::squeeze_orders`. Everything that is shown about prices is worked out from the ledger, while it is written.
//! The orders are signed right here, with the limits that a wallet picks, see `preview`. A real wallet does more: it takes
//! the threads out of hiding first, and orders with a key that is only for this one coin, see `market-demo`.

extern crate solana;

#[path = "machine.rs"]
mod machine_program;

use solana::coin_look::CoinLook;
use solana::coin_name::CoinName;
use solana::cutter::squeeze_orders;
use solana::event::Event;
use solana::home::{Home, Invitation};
use solana::judge::{judge, Claim, Evidence};
use solana::key_file;
use solana::market::Settled;
use solana::network_file::Network;
use solana::one_time_address::ReceiverKeys;
use solana::pool::{Order, Pool, Side};
use solana::preview::{Preview, ON_ITS_WAY};
use solana::reader::{read, Reading};
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::threads::threads;
use solana::trades::Trades;
use solana::user_coin::CoinId;
use solana::versions::VERSION;
use solana::wallet::Wallet;
use std::env::{args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, File};
use std::io::{copy, sink, stdin};
use std::net::{SocketAddr, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

const MACHINES: usize = 4;
const TURN: Duration = Duration::from_secs(1);
const ROBOTS: usize = 10;

/// There are a million of the coin.
const SUPPLY: u64 = 1_000_000;

/// The price is shown for so many of them, because one alone costs next to nothing.
const SHOWN: f64 = 1_000.0;

/// What everybody brings in the first part, and what ann and ben bring when it is about the cheat.
const SMALL: u64 = 100;
const BIG: u64 = 2_000;

/// Ann and ben have some more than that, and so do the robots.
const GIFT: i64 = 5_000;
const MALLORYS: i64 = 20_000;

/// The price grows by so many percent before ann's first order gets there, or it isn't what this wants to show.
const LOOKS_BACK: usize = 3;

/// How long the bar is for the price that the coin opened with.
const BAR: f64 = 14.0;

/// How often to let ben try again, if mallory's machine was too slow for him.
const TRIES: usize = 4;

/// The first word for the machine that cheats.
const CHEAT: &str = "cheat";

fn main() {
    // Every process that this starts is this same program, with one of these words in front.
    let rest: Vec<OsString> = args_os().skip(2).collect();
    match args_os().nth(1).as_ref().and_then(|word| word.to_str()) {
        Some("machine") => {
            stop_with_the_demo();
            machine_program::run(&rest);
        }
        Some(CHEAT) => {
            stop_with_the_demo();
            let key = good(key_file::open_or_create(Path::new(&rest[1])));
            let home = good(Home::open(Path::new(&rest[0])));
            println!("it is on");
            good(squeeze_orders(&home, &key, |line| println!("{}", line)));
        }
        _ => {
            let folder = Folder(temp_dir().join(format!("loomi-price-demo-{}", id())));
            good(create_dir(&folder.0));
            show(&folder.0);
        }
    }
}

/// End this process when the demo is gone, whatever the reason. So no machine is left behind.
fn stop_with_the_demo() {
    spawn(|| {
        let _ = copy(&mut stdin(), &mut sink());
        exit(0);
    });
}

/// It is gone when the demo is over, also when something went wrong.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = remove_dir_all(&self.0);
    }
}

fn good<T, E: Display>(result: ::std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up("this took too long, or something is missing"))
}

/// This stops everything that is still running, because each `Running` is dropped on the way.
fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    resume_unwind(Box::new(()))
}

/// A machine that runs until it is dropped. What it says goes to a file.
struct Running {
    process: Child,
    said: PathBuf,
}

impl Running {
    fn start(folder: &Path, words: &[&str], said: PathBuf) -> Self {
        let screen = good(File::create(&said));
        let errors = good(screen.try_clone());
        let mut command = Command::new(good(current_exe()));
        command.args(words).current_dir(folder).stdin(Stdio::piped()).stdout(screen).stderr(errors);
        Running { process: good(command.spawn()), said }
    }

    fn text(&self) -> String {
        good(read_to_string(&self.said))
    }

    fn wait_for(&mut self, what: &str) {
        let start = Instant::now();
        while !self.text().contains(what) {
            if good(self.process.try_wait()).is_some() || start.elapsed() > PATIENCE {
                give_up(&format!("no {:?} in\n{}", what, self.text()));
            }
            sleep(Duration::from_millis(50));
        }
    }

    /// The lines that have this in them.
    fn lines_with(&self, what: &str) -> Vec<String> {
        // Only what ends is a whole line. The last one may still be on its way into the file.
        self.text().split('\n').rev().skip(1).filter(|line| line.contains(what)).map(String::from).collect::<Vec<_>>()
            .into_iter().rev().collect()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Four ports in a row that nobody uses. Two of these programs that start in the same moment have neighbouring numbers, so
/// each number has some of its own.
fn free_address() -> SocketAddr {
    let first = 20_000 + (id() % 600 * 16) as u16;
    let is_free = |port: u16| UdpSocket::bind(("127.0.0.1", port)).is_ok();
    let port = (first..32_000).find(|port| (0..MACHINES as u16).all(|i| is_free(port + i)));
    SocketAddr::from(([127, 0, 0, 1], found(port)))
}

/// Somebody who trades here.
struct Person {
    name: String,
    key: KeyPair,
}

impl Person {
    fn new(name: &str) -> Self {
        Person { name: name.to_string(), key: KeyPair::new() }
    }

    fn pubkey(&self) -> PublicKey {
        self.key.pubkey()
    }
}

/// The network, and everybody who is in this story.
struct Town {
    folder: PathBuf,
    invitation: Invitation,
    wallet: Wallet,
    robots: Vec<Person>,
    ann: Person,
    ben: Person,
    mallory: PublicKey,
}

impl Town {
    fn new(folder: &Path) -> Self {
        let bank = KeyPair::new();
        let first = free_address();
        let homes: Vec<Home> = (0..MACHINES).map(|i| {
            let mut address = first;
            address.set_port(first.port() + i as u16);
            good(Home::create(&folder.join(format!("machine-{}", i + 1)), address))
        }).collect();
        let cards: Vec<_> = homes.iter().map(|home| home.card().clone()).collect();
        let stakes = cards.iter().map(|card| (card.key, 1_000)).collect();
        let network = Network::open_with_stakes(&bank, 1_000_000, &stakes, 1, 600, 0).with_rules(VERSION);
        let invitation = Invitation::new(network, TURN, cards);
        good(invitation.write(&folder.join("invitation")));
        homes.iter().for_each(|home| good(home.join(&invitation)));
        let wallet = wallet_of(&invitation, bank);
        let robots = (1..ROBOTS + 1).map(|i| Person::new(&format!("robot {}", i))).collect();
        let mallory = good(key_file::open_or_create(&folder.join("mallory"))).pubkey();
        let (ann, ben) = (Person::new("ann"), Person::new("ben"));
        Town { folder: folder.to_path_buf(), invitation, wallet, robots, ann, ben, mallory }
    }

    fn turn(&self) -> u64 {
        self.invitation.clock().turn().unwrap_or(0)
    }

    fn wait_for_turn(&self, turn: u64) {
        while self.turn() < turn {
            sleep(Duration::from_millis(10));
        }
    }

    /// Everything that is settled, read from the machines and checked.
    fn read(&self) -> Reading {
        good(read(&self.folder.join("invitation"), PATIENCE))
    }

    /// Everybody who trades, but not mallory.
    fn people(&self) -> Vec<&Person> {
        self.robots.iter().chain(vec![&self.ann, &self.ben]).collect()
    }

    fn name(&self, key: &PublicKey) -> String {
        match self.people().into_iter().find(|person| person.pubkey() == *key) {
            Some(person) => person.name.clone(),
            None if *key == self.mallory => "mallory".to_string(),
            None => give_up("somebody ordered who isn't in this story"),
        }
    }

    /// Sign an order now and hand it to every machine.
    fn order(&mut self, key: &KeyPair, coin: CoinId, order: Order) -> Event {
        let event = self.sign(key, coin, order);
        self.wallet.hand_in(&event);
        event
    }

    fn sign(&mut self, key: &KeyPair, coin: CoinId, order: Order) -> Event {
        let turn = self.turn();
        self.wallet.it_is(turn);
        self.wallet.trade(Some(key), coin, order, turn + ON_ITS_WAY)
    }
}

/// A wallet that says when something goes out, and hands it to all machines at once.
fn wallet_of(invitation: &Invitation, key: KeyPair) -> Wallet {
    let network = &invitation.network;
    let mut wallet = good(Wallet::new(key, network.seed, network.stakes(), &invitation.addrs()));
    wallet.lock(&found(network.opening.last()).id, &invitation.machines);
    wallet.only_sign();
    wallet.learn(network);
    wallet
}

/// Wait until all of these are written down.
fn prove(wallet: &Wallet, events: &[Event]) {
    if !events.iter().all(|event| wallet.prove(event, PATIENCE).is_some()) {
        give_up("something wasn't written down");
    }
}

/// What everybody wants to buy or sell for, whatever it costs.
fn any(side: Side, brings: u64) -> Order {
    Order { side, brings, least: 1 }
}

/// One turn at the market.
struct Tick {
    turn: u64,
    /// What the coin costs after it.
    price: (u64, u64),
    orders: Vec<Settled>,
}

fn per_shown((threads, coins): (u64, u64)) -> f64 {
    threads as f64 / coins as f64 * SHOWN
}

/// The market of one coin, turn by turn. It only goes by the ledger, and reads every turn once.
struct Chart {
    trades: Trades,
    coin: CoinId,
    /// How many turns it has read.
    turns: usize,
    ticks: Vec<Tick>,
}

impl Chart {
    fn new(reading: &Reading, coin: CoinId) -> Self {
        Chart { trades: Trades::new(&reading.history[1]), coin, turns: 0, ticks: vec![] }
    }

    /// Read what is new, and say each turn aloud from the one on in which the coin was made.
    fn follow(&mut self, town: &Town, reading: &Reading) {
        for entry in &reading.history[2 + self.turns..] {
            let turn = self.turns as u64;
            for event in &entry.events {
                if let Event::Transaction(ref tr) = *event {
                    self.trades.hear(tr, turn);
                }
            }
            let closed = self.trades.end_turn(turn, entry);
            let orders = closed.into_iter().filter(|closed| closed.coin == self.coin).flat_map(|closed| closed.orders).collect();
            if let Some(price) = self.trades.price(&self.coin) {
                self.ticks.push(Tick { turn, price, orders });
                self.draw(town);
            }
            self.turns += 1;
        }
    }

    /// The newest turn on one line.
    fn draw(&self, town: &Town) {
        let tick = &self.ticks[self.ticks.len() - 1];
        let price = per_shown(tick.price);
        let bar = "#".repeat((price / per_shown((5_000, SUPPLY)) * BAR).round().min(60.0) as usize);
        let told: Vec<String> = tick.orders.iter().map(|settled| {
            let (name, brings) = (town.name(&settled.owner), settled.order.brings);
            match (settled.order.side, settled.gets) {
                (Side::Buy, Some(gets)) => format!("{} buys {} for {}", name, gets, threads(brings)),
                (Side::Sell, Some(gets)) => format!("{} sells {} for {}", name, brings, threads(gets)),
                (_, None) => format!("{} wanted more for that, and has it back", name),
            }
        }).collect();
        println!("  turn {:<4} {:>6.2}  {:<30} {}", tick.turn, price, bar, told.join(". "));
    }

    /// All orders of somebody, with their turn.
    fn of<'a>(&'a self, key: PublicKey) -> impl Iterator<Item = (u64, &'a Settled)> + 'a {
        self.ticks.iter().flat_map(|tick| tick.orders.iter().map(move |settled| (tick.turn, settled)))
            .filter(move |(_, settled)| settled.owner == key)
    }

    /// Follow the ledger until this is so.
    fn follow_until<F: Fn(&Chart) -> bool>(&mut self, town: &Town, is_ready: F) -> Reading {
        let start = Instant::now();
        loop {
            let reading = town.read();
            self.follow(town, &reading);
            if is_ready(self) {
                return reading;
            }
            if start.elapsed() > PATIENCE {
                give_up("this never came into the ledger");
            }
            sleep(Duration::from_millis(100));
        }
    }
}

fn pool_of(reading: &Reading, coin: &CoinId) -> Pool {
    *found(reading.books.coins.markets().get(coin)).pool()
}

/// What a wallet would say about buying for so many threads, at the newest price that is settled.
fn look(town: &Town, reading: &Reading, coin: &CoinId, brings: u64) -> Preview {
    let market = found(reading.books.coins.markets().get(coin));
    found(Preview::new(market, Side::Buy, brings, town.turn()))
}

fn show(folder: &Path) {
    let mut town = Town::new(folder);
    println!("a network with four machines starts. a turn takes one second. its money is called threads and is worth nothing. one of \
        the four machines belongs to mallory, and it cheats whenever that brings more than it costs.");
    let mut running: Vec<Running> = (0..MACHINES).map(|i| {
        let (home, screen) = (format!("machine-{}", i + 1), folder.join(format!("screen-{}", i + 1)));
        match i == MACHINES - 1 {
            true => Running::start(folder, &[CHEAT, &home, "mallory"], screen),
            false => Running::start(folder, &["machine", "start", &home], screen),
        }
    }).collect();
    running.iter_mut().for_each(|machine| machine.wait_for("it is on"));
    let mia = KeyPair::new();
    let turn = town.turn();
    town.wallet.it_is(turn);
    let gifts: Vec<Event> = town.people().iter().map(|person| (person.pubkey(), GIFT))
        .chain(vec![(town.mallory, MALLORYS), (mia.pubkey(), 100)])
        .map(|(to, tokens)| town.wallet.pay(to, tokens))
        .collect();
    gifts.iter().for_each(|gift| town.wallet.hand_in(gift));
    prove(&town.wallet, &gifts);

    let coin = first_minute(&mut town, mia);
    let mut chart = coin.1;
    let coin = coin.0;
    who_got_what(&town, &mut chart, &coin);
    let cheat = &running[MACHINES - 1];
    let alone = cheat.lines_with("would earn nothing").len();
    let cheated = cheat.lines_with("it bought for").len();
    println!("\nall that time, mallory's machine looked at every order that came by when it had the next turn. {} of them were \
        for {} threads, and it left those alone: cheating on them would have cost more than it brings. it cheated {} times so far.",
        alone, SMALL, cheated);
    squeezed(&mut town, &mut chart, &coin, cheat);

    // The machines can go now, and somebody else counts.
    let reading = town.read();
    let claims = town.people().into_iter().map(|person| {
        let owner = person.pubkey();
        let open = reading.books.get_balance(&owner).unwrap_or(0) as u64;
        let coins = vec![(coin, reading.books.coins.balance(&coin, &owner))];
        Claim { who: person.name.clone(), owner, keys: ReceiverKeys::from_keypair(&person.key), open, secret: 0, coins }
    }).collect();
    drop(running);
    check_all(&town, claims);
    println!("\nwhat this doesn't do: it doesn't make a coin worth anything, and whoever buys can lose most of it. whoever is there \
        first gets more, and nobody stops a program from being first. everybody can see each order and the key it belongs to. \
        nobody can prove that a machine left an order out on purpose, so only the limit keeps that small. and all of this ran on one \
        computer.");
}

/// What happens in one of the first turns.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Robot(usize),
    /// Robots that sell all they have.
    GoesOut(usize),
    AnnLooks,
    AnnOrders,
    AnnTriesAgain,
    Ben,
    Rest,
}

/// Mia makes the coin, and people buy at different times. Returns the coin and everything that happened to its price.
fn first_minute(town: &mut Town, mia: KeyPair) -> (CoinId, Chart) {
    use Step::*;
    let steps = [Robot(1), Robot(2), Robot(3), AnnLooks, Robot(4), Robot(5), Robot(6), AnnOrders, Robot(7), Rest, AnnTriesAgain,
        Robot(8), Rest, Robot(9), Rest, Robot(10), Rest, GoesOut(0), GoesOut(1), GoesOut(2), Rest, Rest, Rest, Rest, Rest, Ben, Rest];
    let mut wallet = wallet_of(&town.invitation, mia);
    let mut turn = town.turn() + 1;
    town.wait_for_turn(turn);
    wallet.it_is(turn);
    let look = good(CoinLook::read("It's only paper, but it floats!\n"));
    let made = wallet.open_market(SUPPLY, good(CoinName::new("Paper Boat", "BOAT")), look);
    let coin = found(match made {
        Event::Transaction(ref tr) => Some(tr.sig),
        _ => None,
    });
    println!("\nmia makes a coin for her paper boats. all {} of them are in its market from the start. the first robot hears of it \
        on the way, before it is written down, and orders in the same turn.", SUPPLY);
    let reading = town.read();
    let mut chart = Chart::new(&reading, coin);
    // What was there before the coin has no price, so nothing is said about it.
    chart.follow(town, &reading);
    let first = town.robots[0].key.pubkey();
    wallet.hand_in(&made);
    let order = town.sign(&KeyPair::from_other(&town.robots[0].key), coin, any(Side::Buy, SMALL));
    town.wallet.hand_in(&order);
    println!("this is what {} boats cost after each turn, in threads, as it comes out of the ledger. every robot brings {}:\n", SHOWN, SMALL);
    let mut orders = vec![order];
    let mut hers: Option<(Preview, Event)> = None;
    let _ = (first, &mut orders, &mut hers, &steps, &mut turn);
    unimplemented!()
}
