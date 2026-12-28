//! Mia makes a coin, and its price moves from the first turn on, about once in a second. You see it go up and down while ten
//! robots, ann and ben buy at different times. After that, a machine that cheats squeezes a big order. In the end somebody
//! who wasn't there draws all of it with the explorer. Run it with `cargo run --bin price-demo`. It takes about a minute, and
//! makes new keys each time.
//!
//! The four machines are the real program, each a process of its own, and the fourth one belongs to mallory, see
//! `cutter::squeeze_orders`. Everything that is shown about prices is worked out from the ledger, while it is written.
//! The orders are signed right here, with the limits that a wallet picks, see `preview`. A real wallet does more: it takes
//! the threads out of hiding first, and orders with a key that is only for this one coin, see `market-demo`.

extern crate serde_json;
extern crate solana;

#[path = "explorer.rs"]
mod explorer_program;
#[path = "machine.rs"]
mod machine_program;

use solana::accountant::Accountant;
use solana::coin_look::CoinLook;
use solana::coin_name::CoinName;
use solana::cutter::squeeze_orders;
use solana::entry::Entry;
use solana::event::Event;
use solana::home::{Home, Invitation};
use solana::judge::{judge, Claim, Evidence};
use solana::key_file;
use solana::market::Settled;
use solana::network_file::Network;
use solana::one_time_address::ReceiverKeys;
use solana::pool::{Order, Pool, Side};
use solana::preview::{Preview, ON_ITS_WAY};
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::threads::threads;
use solana::trades::{decimal, Trades};
use solana::user_coin::CoinId;
use solana::versions::EVERY_TURN;
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use std::cell::RefCell;
use std::env::{args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, File};
use std::io::{copy, sink, stdin};
use std::net::{SocketAddr, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Output, Stdio};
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

/// How long the bar is for the price that the coin opened with.
const BAR: f64 = 14.0;

/// How often to try again if mallory's machine was too slow.
const TRIES: usize = 4;

/// How many turns go into one stroke of the drawing.
const STROKE: u64 = 5;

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
        Some("explorer") => explorer_program::run(&rest.iter().map(|word| word.to_string_lossy().into_owned()).collect::<Vec<_>>()),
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

/// Everything that is settled, and what everybody has after that.
struct Reading {
    history: Vec<Entry>,
    books: Accountant,
}

/// The network, and everybody who is in this story.
struct Town {
    folder: PathBuf,
    invitation: Invitation,
    /// It has the first money, and signs what the others want to do.
    wallet: RefCell<Wallet>,
    /// Reads the ledger. It is always the same one, because a machine only answers so many new ones in a while.
    reader: Visitor,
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
        let network = Network::open_with_stakes(&bank, 1_000_000, &stakes, 1, 600, 0).with_rules(EVERY_TURN);
        let invitation = Invitation::new(network, TURN, cards);
        good(invitation.write(&folder.join("invitation")));
        homes.iter().for_each(|home| good(home.join(&invitation)));
        let wallet = RefCell::new(wallet_of(&invitation, bank));
        let mut reader = good(Visitor::new(invitation.network.stakes(), &invitation.addrs()));
        reader.lock(&found(invitation.network.opening.last()).id, &invitation.machines);
        let robots = (1..ROBOTS + 1).map(|i| Person::new(&format!("robot {}", i))).collect();
        let mallory = good(key_file::open_or_create(&folder.join("mallory"))).pubkey();
        let (ann, ben) = (Person::new("ann"), Person::new("ben"));
        Town { folder: folder.to_path_buf(), invitation, wallet, reader, robots, ann, ben, mallory }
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
        let network = &self.invitation.network;
        let history = found(self.reader.whole_history(&network.opening, network.hashes_per_turn, PATIENCE));
        let books = good(Accountant::replay(&history, &network.seed, None).map_err(|err| format!("{:?}", err)));
        Reading { history, books }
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

    /// Sign an order now. Nobody else has it yet.
    fn sign(&self, who: &Person, coin: &CoinId, order: Order) -> Event {
        let turn = self.turn();
        let mut wallet = self.wallet.borrow_mut();
        wallet.it_is(turn);
        wallet.trade(Some(&who.key), *coin, order, turn + ON_ITS_WAY)
    }

    /// The same, and hand it to every machine at once.
    fn order(&self, who: &Person, coin: &CoinId, order: Order) -> Event {
        let event = self.sign(who, coin, order);
        self.wallet.borrow().hand_in(&event);
        event
    }
}

/// A wallet that hands in to all machines at once, and only when it is told to.
fn wallet_of(invitation: &Invitation, key: KeyPair) -> Wallet {
    let network = &invitation.network;
    let mut wallet = good(Wallet::new(key, network.seed, network.stakes(), &invitation.addrs()));
    wallet.lock(&found(network.opening.last()).id, &invitation.machines);
    wallet.only_sign();
    wallet.learn(network);
    wallet
}

/// An order that takes whatever price there is.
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
    /// Say nothing about turns in which nobody ordered.
    is_brief: bool,
}

impl Chart {
    fn new(reading: &Reading, coin: CoinId) -> Self {
        Chart { trades: Trades::new(&reading.history[1]), coin, turns: 0, ticks: vec![], is_brief: false }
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
        if self.is_brief && tick.orders.is_empty() {
            return;
        }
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
        println!("{}", format!("  turn {:<4} {:>6.2}  {:<42} {}", tick.turn, price, bar, told.join(". ")).trim_end());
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
fn look_at(town: &Town, reading: &Reading, coin: &CoinId, brings: u64) -> Preview {
    let market = found(reading.books.coins.markets().get(coin));
    found(Preview::new(market, Side::Buy, brings, town.turn()))
}

fn show(folder: &Path) {
    let town = Town::new(folder);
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
    {
        let mut wallet = town.wallet.borrow_mut();
        wallet.it_is(town.turn());
        let gifts: Vec<Event> = town.people().iter().map(|person| (person.pubkey(), GIFT))
            .chain(vec![(town.mallory, MALLORYS), (mia.pubkey(), 100)])
            .map(|(to, tokens)| wallet.pay(to, tokens))
            .collect();
        gifts.iter().for_each(|gift| wallet.hand_in(gift));
        if !gifts.iter().all(|gift| wallet.prove(gift, PATIENCE).is_some()) {
            give_up("somebody has no money");
        }
    }

    let (coin, mut chart) = first_minute(&town, mia);
    who_got_what(&town, &chart);
    let cheat = &running[MACHINES - 1];
    println!("\nmallory's machine was looking for something to earn all that time. {} orders came by when it had the next turn, and \
        it cheated on {} of them. on an order for {} threads, cheating brings less than the fees for it.",
        cheat.lines_with("would earn nothing").len() + cheat.lines_with("it bought for").len(),
        cheat.lines_with("it bought for").len(), SMALL);
    big_orders(&town, &mut chart, cheat);
    look_back(&town, &chart);

    let reading = town.read();
    let claims = town.people().into_iter().map(|person| {
        let owner = person.pubkey();
        let open = reading.books.get_balance(&owner).unwrap_or(0) as u64;
        let coins = vec![(coin, reading.books.coins.balance(&coin, &owner))];
        Claim { who: person.name.clone(), owner, keys: ReceiverKeys::from_keypair(&person.key), open, secret: 0, coins }
    }).collect();
    // The machines can go now, and somebody else counts.
    drop(running);
    check_all(&town, claims);
    println!("\nwhat this doesn't do: it doesn't make a coin worth anything, and whoever buys can lose most of it. whoever is there \
        first pays less, and nobody stops a program from being first. everybody can see each order and the key it belongs to. \
        nobody can prove that a machine left an order out, so there is no punishment for it, only the limit. a machine that has \
        two turns in a row can earn a bit more than this one did. and all of this ran on one computer.");
}

/// What happens in one of the first turns.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// This robot buys, and later sells all it has.
    Buys(usize),
    Sells(usize),
    /// This one takes no turn.
    AnnLooks,
    AnnOrders,
    AnnTriesAgain,
    Ben,
}
use Step::*;

/// One of these in each turn, after the first robot.
const STEPS: [Step; 16] = [Buys(1), Buys(2), AnnLooks, Buys(3), Buys(4), Buys(5), AnnOrders, Buys(6), AnnTriesAgain, Buys(7), Buys(8),
    Buys(9), Sells(0), Sells(1), Sells(2), Ben];

/// Mia makes the coin, and people buy at different times. Returns the coin, and everything that happened to its price.
fn first_minute(town: &Town, mia: KeyPair) -> (CoinId, Chart) {
    let mut wallet = wallet_of(&town.invitation, mia);
    let look = good(CoinLook::new("It's only paper, but it floats!", None));
    let reading = town.read();
    let mut turn = town.turn() + 1;
    town.wait_for_turn(turn);
    wallet.it_is(turn);
    // Whoever has this turn writes it at its start. This is for the next one.
    sleep(TURN / 3);
    let made = wallet.open_market(SUPPLY, good(CoinName::new("Paper Boat", "BOAT")), look);
    let coin = found(match made {
        Event::Transaction(ref tr) => Some(tr.sig),
        _ => None,
    });
    // What was there before the coin has no price, so this says nothing about it.
    let mut chart = Chart::new(&reading, coin);
    chart.follow(town, &reading);
    // The other wallet knows the way to every machine already. This one would have to say hello first.
    town.wallet.borrow().hand_in(&made);
    let mut orders = vec![town.order(&town.robots[0], &coin, any(Side::Buy, SMALL))];
    println!("\nmia makes a coin for her paper boats. all {} of them are in its market from the start. the first robot hears of it \
        on the way, before it is written down, and orders in the same turn. each robot brings {} threads.", SUPPLY, SMALL);
    println!("this is the price of {} boats in threads, after every turn, as it comes out of the ledger:\n", SHOWN);

    let mut hers: Option<Preview> = None;
    let mut steps = STEPS.iter().peekable();
    let start = Instant::now();
    loop {
        let reading = town.read();
        chart.follow(town, &reading);
        let settled = chart.ticks.iter().map(|tick| tick.orders.len()).sum::<usize>();
        if steps.peek().is_none() && settled == orders.len() {
            break;
        }
        if start.elapsed() > PATIENCE {
            give_up("this never came into the ledger");
        }
        if town.turn() == turn {
            sleep(Duration::from_millis(50));
            continue;
        }
        turn = town.turn();
        // A message can get lost, and then it has to be sent again.
        if turn % 5 == 0 {
            let is_there = |event: &&Event| reading.history.iter().any(|entry| entry.events.contains(event));
            Some(&made).into_iter().chain(&orders).filter(|event| !is_there(event)).for_each(|event| town.wallet.borrow().hand_in(event));
        }
        // Some wait until everybody before them is done.
        let waits = match steps.peek() {
            Some(AnnLooks) => chart.ticks.is_empty(),
            Some(AnnTriesAgain) => chart.of(town.ann.pubkey()).next().is_none(),
            Some(Ben) | Some(Sells(0)) => settled < orders.len(),
            _ => false,
        };
        if waits {
            continue;
        }
        if let Some(AnnLooks) = steps.peek() {
            let preview = look_at(town, &reading, &coin, SMALL);
            aside(&format!("ann looks. for {} she would get {}. she thinks about it for a moment", threads(SMALL), preview.gets));
            hers = Some(preview);
            steps.next();
        }
        match steps.next() {
            Some(Buys(i)) => orders.push(town.order(&town.robots[*i], &coin, any(Side::Buy, SMALL))),
            Some(Sells(i)) => {
                let robot = &town.robots[*i];
                let has = reading.books.coins.balance(&coin, &robot.pubkey());
                orders.push(town.order(robot, &coin, any(Side::Sell, has)));
            }
            Some(AnnOrders) => {
                let preview = found(hers.take());
                aside(&format!("ann orders for {}, and wants at least {}, as her wallet says. that is {} percent less than she saw",
                    threads(SMALL), preview.least(), preview.usual()));
                let order = Order { side: Side::Buy, brings: SMALL, least: preview.least() };
                orders.push(town.order(&town.ann, &coin, order));
            }
            Some(AnnTriesAgain) => {
                let preview = look_at(town, &reading, &coin, SMALL);
                let least = preview.within(20);
                aside(&format!("the price ran away from ann, and she only paid the fee. in such a crowd she needs more room. she \
                    sees {} now, and takes 20 percent less if it has to be", preview.gets));
                orders.push(town.order(&town.ann, &coin, Order { side: Side::Buy, brings: SMALL, least }));
            }
            Some(Ben) => {
                let preview = look_at(town, &reading, &coin, SMALL);
                aside(&format!("the crowd is gone. ben sees {} for {}, and orders with the limit of his wallet", preview.gets,
                    threads(SMALL)));
                orders.push(town.order(&town.ben, &coin, Order { side: Side::Buy, brings: SMALL, least: preview.least() }));
            }
            Some(AnnLooks) | None => {}
        }
    }
    (coin, chart)
}

/// Something between the lines of the chart.
fn aside(text: &str) {
    println!("      {}.", text);
}

/// What everybody got in the end, what they have left, and what that would bring now.
fn who_got_what(town: &Town, chart: &Chart) {
    let reading = town.read();
    let pool = pool_of(&reading, &chart.coin);
    println!("\nthis is what each of them got for {} threads, and what they have now. the last number is what they would get back if \
        they sold the rest, and nobody else did:\n", SMALL);
    println!("  {:<12}{:>10}{:>12}{:>16}{:>12}{:>14}", "", "in turn", "boats", "sold again for", "has left", "worth now");
    let mut rows: Vec<(u64, String, u64, u64, u64, u64)> = town.people().into_iter().map(|person| {
        let all: Vec<_> = chart.of(person.pubkey()).filter(|(_, settled)| settled.gets.is_some()).collect();
        let gets = |side: Side| all.iter().filter(move |(_, settled)| settled.order.side == side).filter_map(|(_, settled)| settled.gets);
        let (turn, got, sold) = (found(all.first()).0, gets(Side::Buy).sum(), gets(Side::Sell).sum());
        let left = reading.books.coins.balance(&chart.coin, &person.pubkey());
        let worth = pool.clone().settle(&[any(Side::Sell, left)]).gets[0].unwrap_or(0);
        (turn, person.name.clone(), got, sold, left, worth)
    }).collect();
    rows.sort_by_key(|row| row.0);
    for (turn, name, got, sold, left, worth) in &rows {
        let sold = if *sold > 0 { sold.to_string() } else { "-".to_string() };
        println!("  {:<12}{:>10}{:>12}{:>16}{:>12}{:>14}", name, turn, got, sold, left, worth);
    }
    let sellers: Vec<_> = rows.iter().filter(|row| row.3 > 0).collect();
    let (first, last) = (&rows[0], &rows[rows.len() - 1]);
    println!("\n{} was first and got {} boats. {} came last and got {} for the same money. those who came early and sold again have {} for \
        their {} threads. if somebody makes money here, it comes from those who bought after them.",
        first.1, first.2, last.1, last.2, sellers.iter().map(|row| row.3.to_string()).collect::<Vec<_>>().join(", "), SMALL);
}

/// How a big order went.
struct Outcome {
    /// What the wallet showed.
    preview: Preview,
    least: u64,
    got: u64,
    /// What the cheat has more than before, and what it said about it. None if it left the order alone.
    cheated: Option<(i64, String)>,
}

/// Ben and ann order for the same big amount, at the worst time. Ben takes any price, and ann has the limit of her wallet.
fn big_orders(town: &Town, chart: &mut Chart, cheat: &Running) {
    chart.is_brief = true;
    println!("\nbig orders are another matter. ben wants to have more, for {} at once. he says that any price is fine. he orders at the worst \
        time, when mallory's machine has the next turn:\n", threads(BIG));
    let bens = worst_time(town, chart, cheat, &town.ben, |_| 1);
    println!("\nhis wallet showed him {} boats, and he got {}. that is {:.1} percent less.", bens.preview.gets, bens.got, bens.less());
    let earned = match bens.cheated {
        Some((earned, ref said)) => {
            println!("mallory's machine says: {}.", said);
            earned
        }
        None => give_up("mallory's machine didn't want to cheat"),
    };

    println!("\nben goes out again with all he has. now ann wants the same, for the same {} threads, at the same bad time. but she has the limit \
        that her wallet picks:\n", BIG);
    go_out(town, chart, &town.ben);
    let anns = worst_time(town, chart, cheat, &town.ann, Preview::least);
    println!("\nher wallet said: {}.", anns.preview.explain_limit("BOAT-1", anns.least).join(". "));
    println!("it showed her {} boats, and she got {}. that is {:.1} percent less.", anns.preview.gets, anns.got, anns.less());
    let hers = match anns.cheated {
        Some((earned, ref said)) => {
            println!("mallory's machine says: {}.", said);
            earned
        }
        None => {
            println!("mallory's machine saw that order too, and left it alone. there was nothing to earn.");
            0
        }
    };
    println!("\nso the same machine made {} from ben, and {} from ann. for an order like hers without a limit, it could have been about {}. \
        it didn't break a rule that anybody could prove. what kept it small was one number that ann signed.",
        threads(earned), threads(hers), anns.preview.squeezed(1));
}

impl Outcome {
    /// How many percent less it was than the wallet showed.
    fn less(&self) -> f64 {
        100.0 - self.got as f64 * 100.0 / self.preview.gets as f64
    }
}

/// Somebody sells everything they have. Wait until that is settled.
fn go_out(town: &Town, chart: &mut Chart, who: &Person) {
    let has = town.read().books.coins.balance(&chart.coin, &who.pubkey());
    let count = chart.of(who.pubkey()).count();
    town.order(who, &chart.coin, any(Side::Sell, has));
    chart.follow_until(town, |chart| chart.of(who.pubkey()).count() > count);
}

/// Somebody orders shortly before a turn of mallory's machine. So it has a moment to think, and nobody writes the order down
/// before that. If it was too slow to do anything, they go out again and it gets another chance.
fn worst_time<F: Fn(&Preview) -> u64>(town: &Town, chart: &mut Chart, cheat: &Running, who: &Person, limit: F) -> Outcome {
    let network = &town.invitation.network;
    let schedule = good(network.machine(KeyPair::new()).map_err(|err| format!("{:?}", err)));
    let is_mallorys = |turn: u64| schedule.leader(turn) == town.invitation.machines[MACHINES - 1].key;
    for _ in 0..TRIES {
        let turn = found((town.turn() + 3..).find(|turn| is_mallorys(*turn) && !is_mallorys(turn - 1) && !is_mallorys(turn + 1)));
        town.wait_for_turn(turn - 2);
        let before = town.read();
        chart.follow(town, &before);
        let had = before.books.coins.balance(&chart.coin, &who.pubkey());
        let preview = look_at(town, &before, &chart.coin, BIG);
        let least = limit(&preview);
        let event = town.sign(who, &chart.coin, Order { side: Side::Buy, brings: BIG, least });
        let (count, sales) = (chart.of(who.pubkey()).count(), chart.of(town.mallory).count());
        let (cheated, alone) = (cheat.lines_with("it bought for").len(), cheat.lines_with("would earn nothing").len());
        // Whoever has the turn before writes it at its start. After that moment, only mallory's machine can write this down.
        town.wait_for_turn(turn - 1);
        sleep(TURN / 5);
        town.wallet.borrow().hand_in(&event);
        let reading = chart.follow_until(town, |chart| chart.of(who.pubkey()).count() > count);
        let got = reading.books.coins.balance(&chart.coin, &who.pubkey()) - had;
        if chart.of(town.mallory).count() > sales {
            // It says what came out when it has sold everything.
            let start = Instant::now();
            let said = loop {
                match cheat.lines_with("it bought for").into_iter().nth(cheated) {
                    Some(said) => break said,
                    None if start.elapsed() > PATIENCE => give_up("mallory's machine doesn't get out again"),
                    None => sleep(Duration::from_millis(100)),
                }
            };
            let coin = chart.coin;
            let has = |reading: &Reading, key: &PublicKey| reading.books.coins.balance(&coin, key);
            while has(&town.read(), &town.mallory) > 0 {
                sleep(Duration::from_millis(100));
            }
            let end = town.read();
            chart.follow(town, &end);
            // Everybody can see that in the ledger. Nobody else pays this key anything.
            let money = |reading: &Reading| reading.books.get_balance(&town.mallory).unwrap_or(0);
            let earned = money(&end) - money(&before);
            return Outcome { preview, least, got, cheated: Some((earned, said)) };
        }
        if cheat.lines_with("would earn nothing").len() > alone {
            return Outcome { preview, least, got, cheated: None };
        }
        aside("mallory's machine was too slow this time. everything goes back, and it gets another chance");
        go_out(town, chart, who);
    }
    give_up("mallory's machine is always too slow");
}

/// What the explorer prints for these words. It is a process of its own, and knows nothing about this one.
fn explorer(town: &Town, words: &[&str]) -> String {
    let mut command = Command::new(good(current_exe()));
    let Output { status, stdout, stderr } = good(command.arg("explorer").args(words).current_dir(&town.folder).output());
    if !status.success() {
        give_up(&String::from_utf8_lossy(&stderr));
    }
    good(String::from_utf8(stdout))
}

fn json(town: &Town, words: &[&str]) -> serde_json::Value {
    good(serde_json::from_str(&explorer(town, words)))
}

/// The number that a website finds under this name. The big ones are text.
fn number(value: &serde_json::Value) -> f64 {
    found(value.as_f64().or_else(|| value.as_str()?.parse().ok()))
}

/// Somebody who wasn't there draws the price. Then compare what a website would get with what was shown here before.
fn look_back(town: &Town, chart: &Chart) {
    // The price of every turn in which something changed sides, as this program saw it, and how many bought and sold.
    let seen: Vec<(u64, String, u64, u64)> = chart.ticks.iter().filter_map(|tick| {
        let count = |side: Side| {
            tick.orders.iter().filter(|settled| settled.order.side == side && settled.gets.is_some()).count() as u64
        };
        let (buys, sells) = (count(Side::Buy), count(Side::Sell));
        let (threads, coins) = tick.price;
        if buys + sells > 0 { Some((tick.turn, decimal((threads.into(), coins.into())), buys, sells)) } else { None }
    }).collect();
    // One machine can be a moment behind the others.
    let start = Instant::now();
    let since = loop {
        let since = json(town, &["since-json", "machine-1", "BOAT", "0"]);
        if number(&since["up_to_turn"]) as usize + 1 >= chart.turns {
            break since;
        }
        if start.elapsed() > PATIENCE {
            give_up("the first machine doesn't have all of it");
        }
        sleep(TURN);
    };

    println!("\ndan wasn't there. he has no wallet, and nobody wrote down a price anywhere. he only has the orders in the ledger of \
        machine 1, and works it out from those:\n");
    let stroke = STROKE.to_string();
    println!("dan types: cargo run --release --bin explorer candles machine-1 BOAT {}\n", stroke);
    println!("{}", explorer(town, &["candles", "machine-1", "BOAT", &stroke]).trim_end());

    let list = |value: &serde_json::Value| found(value.as_array()).clone();
    let told: Vec<(u64, String, u64, u64)> = list(&since["prices"]).iter().map(|moved| {
        let price = found(moved["price_in_threads"].as_str()).to_string();
        (number(&moved["turn"]) as u64, price, number(&moved["buys"]) as u64, number(&moved["sells"]) as u64)
    }).collect();
    if told != seen {
        give_up("the explorer tells other prices than the ones that were shown here");
    }
    let candles = list(&json(town, &["candles-json", "machine-1", "BOAT", &stroke])["candles"]);
    let sum = |name: &str| candles.iter().map(|candle| number(&candle[name]) as u64).sum::<u64>();
    let (buys, sells) = (seen.iter().map(|tick| tick.2).sum::<u64>(), seen.iter().map(|tick| tick.3).sum::<u64>());
    // Each one has to have the highest and the lowest of the prices in it, and those can be where it opened.
    let is_right = |candle: &serde_json::Value| {
        let (first, last) = (number(&candle["first_turn"]) as u64, number(&candle["last_turn"]) as u64);
        let inside = seen.iter().filter(|tick| tick.0 >= first && tick.0 <= last);
        let prices: Vec<f64> = inside.map(|tick| good(tick.1.parse())).collect();
        let (open, close) = (number(&candle["open"]), number(&candle["close"]));
        prices.last() == Some(&close) && prices.iter().cloned().fold(open, f64::max) == number(&candle["high"])
            && prices.iter().cloned().fold(open, f64::min) == number(&candle["low"])
    };
    let is_joined = candles.windows(2).all(|pair| pair[0]["close"] == pair[1]["open"]);
    if (sum("buys"), sum("sells")) != (buys, sells) || !is_joined || !candles.iter().all(is_right) {
        give_up("the candles don't fit the prices that were shown here");
    }
    println!("\na website gets the same as numbers. its {} prices are the ones that you saw above, turn by turn. none is missing, and \
        none was added. the {} strokes have all {} buys and {} sales in them. nothing in there says who bought or sold.", told.len(),
        candles.len(), buys, sells);
}

/// Let somebody who believes no machine read what all of them left behind.
fn check_all(town: &Town, claims: Vec<Claim>) {
    let ledgers: Vec<(String, PathBuf)> = (0..MACHINES).map(|i| {
        (format!("machine {}", i + 1), town.folder.join(format!("machine-{}", i + 1)).join("ledger"))
    }).collect();
    println!("\neverything is switched off. a checker that believes no machine reads all {} ledgers, and works out every order again \
        by itself:\n", ledgers.len());
    let (sightings, proven, awake) = (vec![], vec![], vec![]);
    let network = &town.invitation.network;
    let verdict = judge(&Evidence { network, ledgers, sightings, proven, claims, awake, patience: 0 });
    // Nobody watched the network while it ran, so it can't say anything about what was there before.
    let is_about_now = |line: &&String| !line.contains("ever went away") && !line.contains("the network went on");
    verdict.explain().iter().filter(is_about_now).for_each(|line| println!("  {}", line));
    assert!(verdict.is_good(), "the checker found something");
}
