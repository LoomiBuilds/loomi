//! Mia makes a coin and opens its market in one command. Ten robots rush to buy it, and a machine of the network cuts in line
//! in front of all of them. Ann comes last, shortly before the opening ends, and pays the same price. Run it with
//! `cargo run --bin market-demo`. It takes about three minutes, and makes new keys each time.
//!
//! The network, the machines, the wallets and the explorer are the real programs, each a process of its own. What mia and
//! ann type is taken from the page for strangers, and only what the page leaves open is put behind it. The robots
//! use no wallet program, because that would be slow. They sign their orders right here and send them to
//! all machines at once. The fourth machine belongs to mallory, and it cheats, see `cutter`.
//!
//! The same orders are also worked out the way that most places do it, one after another. That part is only a
//! calculation, see `Elsewhere`.

extern crate solana;

#[path = "explorer.rs"]
mod explorer_program;
#[path = "machine.rs"]
mod machine_program;
#[path = "wallet.rs"]
mod wallet_program;

use solana::cutter::{cut_once, Elsewhere};
use solana::event::Event;
use solana::home::{Home, Invitation};
use solana::judge::{judge, Claim, Evidence};
use solana::key_file;
use solana::market::{Market, OPENING};
use solana::pool::{Pool, FIRST_THREADS_BEFORE};
use solana::network_file::Network;
use solana::one_time_address::ReceiverKeys;
use solana::plan::Plan;
use solana::pool::{Order, Side};
use solana::reader::{read, Reading};
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::test_network::guide;
use solana::threads::{self, threads};
use solana::user_coin::{CoinAction, CoinId};
use solana::versions::SHORT_TURNS;
use solana::wallet::{market_key, Wallet};
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, write, File};
use std::io::{copy, sink, stdin, Write};
use std::net::{SocketAddr, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::thread::{scope, sleep, spawn};
use std::time::{Duration, Instant};

/// In front of every line on the page that somebody has to type.
const TYPED: &str = "cargo run --release --bin ";

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

const MACHINES: usize = 4;
const TURN: Duration = Duration::from_millis(700);

const ROBOTS: usize = 10;

/// This is a market as it was before `versions::EVERY_TURN`, with an opening and rounds.
const RULES: u32 = SHORT_TURNS;

/// Everybody has a little more than they bring to the market.
const GIFT: u64 = 500;
const BRINGS: u64 = 400;

/// So many turns before the end of the opening, ann starts to type.
const LATE: u64 = 45;

const PASSWORD: &str = "nobody has seen this";

/// The first word for the machine that cheats.
const CUTTER: &str = "cutter";

fn main() {
    // Every process that this starts is this same program, with one of these words in front.
    let rest: Vec<OsString> = args_os().skip(2).collect();
    let words: Vec<String> = args().skip(2).collect();
    match args().nth(1).as_ref().map(|word| &word[..]) {
        Some("machine") => {
            // The one that gives test money reads a password first. It is there from the start, so this is more than enough.
            stop_with_the_demo(Duration::from_secs(if words.len() > 2 { 10 } else { 0 }));
            machine_program::run(&rest);
        }
        Some(CUTTER) => {
            stop_with_the_demo(Duration::from_secs(0));
            cheat(Path::new(&words[0]), Path::new(&words[1]));
        }
        Some("wallet") => wallet_program::run(&words),
        Some("explorer") => explorer_program::run(&words),
        _ => {
            let folder = Folder(temp_dir().join(format!("loomi-market-demo-{}", id())));
            good(create_dir(&folder.0));
            show(&folder.0);
        }
    }
}

/// Be mallory's machine.
fn cheat(folder: &Path, wallet: &Path) {
    let key = good(key_file::open_or_create(wallet));
    let home = good(Home::open(folder));
    println!("it is on");
    let (_node, cut) = good(cut_once(&home, &key, BRINGS, |line| println!("{}", line)));
    println!("its order is the first one in turn {}, in front of {} others", cut.turn, cut.behind);
    loop {
        sleep(Duration::from_secs(60));
    }
}

/// End this process when the demo is gone, whatever the reason. So no machine is left behind.
fn stop_with_the_demo(wait: Duration) {
    spawn(move || {
        sleep(wait);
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

/// A program that runs until it is dropped. What it says goes to a file.
struct Running {
    process: Child,
    said: PathBuf,
}

impl Running {
    fn start(place: &Path, line: &str, password: &str, said: PathBuf) -> Self {
        let screen = good(File::create(&said));
        let errors = good(screen.try_clone());
        let mut command = program(place, line);
        let mut process = good(command.stdin(Stdio::piped()).stdout(screen).stderr(errors).spawn());
        // It keeps the other end open, and stops when that is gone.
        good(writeln!(found(process.stdin.as_mut()), "{}", password));
        Running { process, said }
    }

    fn wait_for(&mut self, what: &str) {
        let start = Instant::now();
        loop {
            let text = good(read_to_string(&self.said));
            if text.contains(what) {
                return;
            }
            if good(self.process.try_wait()).is_some() || start.elapsed() > PATIENCE {
                give_up(&format!("no {:?} in\n{}", what, text));
            }
            sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// This program, to be the one with these words.
fn program(place: &Path, line: &str) -> Command {
    let mut command = Command::new(good(current_exe()));
    command.args(line.split(' ')).current_dir(place);
    command
}

/// The same text with only the start of each long address in it.
fn in_short(text: &str) -> String {
    let is_long = |word: &str| ["open-", "hidden-", "coin-"].iter().any(|kind| word.starts_with(kind)) && word.len() > 40;
    let words = text.split(' ').map(|word| {
        // What comes behind the address, such as a comma, stays.
        let end = word.trim_end_matches(|c: char| !c.is_ascii_alphanumeric()).len();
        if is_long(word) { format!("{}...{}", &word[..14], &word[end..]) } else { word.to_string() }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// Print what a program answered.
fn print(text: &str) {
    text.lines().for_each(|line| println!("  {}", in_short(line)));
}

/// Somebody with a folder of their own, who does what the page says.
struct Person<'a> {
    name: &'static str,
    folder: PathBuf,
    /// The lines of the page that somebody has to type.
    page: &'a [String],
}

impl<'a> Person<'a> {
    fn new(all: &Path, name: &'static str, page: &'a [String]) -> Self {
        let folder = all.join(name);
        good(create_dir(&folder));
        Person { name, folder, page }
    }

    fn password(&self) -> String {
        format!("the {} otters", self.name)
    }

    /// The line on the page that starts like this, with more behind it.
    fn line(&self, start: &str, more: &str) -> String {
        let line = found(self.page.iter().find(|line| line.starts_with(start)));
        format!("{} {}", line, more).trim().to_string()
    }

    fn show(&self, line: &str) {
        println!("\n  {} types: {}{}\n", self.name, TYPED, in_short(line));
    }

    /// Switch on their machine and make a wallet. The machine is ready when it knows what is settled.
    fn join(&self) -> Running {
        let mut machine = Running::start(&self.folder, &self.line("machine join", ""), "", self.folder.join("screen"));
        machine.wait_for("settled up to turn");
        self.does("wallet new", "");
        machine
    }

    /// Run this and wait until it is done. Returns whether it worked, what it said, and what it complained about.
    fn run(&self, line: &str) -> (bool, String, String) {
        let mut command = program(&self.folder, line);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut process = good(command.spawn());
        // The explorer has no password and doesn't listen.
        let _ = writeln!(found(process.stdin.take()), "{}", self.password());
        let done = good(process.wait_with_output());
        let text = good(String::from_utf8(done.stdout));
        // Everybody knows by now that a wallet asks for its password.
        let text: String = text.lines().filter(|line| !line.contains("it can be seen while you type"))
            .map(|line| format!("{}\n", line))
            .collect();
        (done.status.success(), text, good(String::from_utf8(done.stderr)))
    }

    fn does(&self, start: &str, more: &str) -> String {
        let line = self.line(start, more);
        let (is_done, text, problem) = self.run(&line);
        if !is_done {
            give_up(&format!("this didn't work for {}: {}\n{}{}", self.name, line, text, problem));
        }
        text
    }

    /// The same, and everyone can watch.
    fn does_aloud(&self, start: &str, more: &str) {
        self.show(&self.line(start, more));
        print(&self.does(start, more));
    }

    /// Do this again until all of these are in the answer. What one machine knows can be new to the next one for a
    /// moment.
    fn sees(&self, start: &str, more: &str, all: &[&str]) -> String {
        let begin = Instant::now();
        loop {
            let text = self.does(start, more);
            if all.iter().all(|what| text.contains(what)) {
                return text;
            }
            if begin.elapsed() > PATIENCE {
                give_up(&format!("{} doesn't see {:?} in\n{}", self.name, all, text));
            }
            sleep(Duration::from_millis(500));
        }
    }

    /// The key of their wallet. It takes no machine to know it.
    fn key(&self) -> KeyPair {
        good(key_file::open_locked(&self.folder.join("my-wallet"), &self.password()))
    }

    /// Everything that the wallet says it has, and what it has with the key that it only uses for this coin.
    fn claims(&self, coin: &CoinId) -> Vec<Claim> {
        let text = self.does("wallet show", "");
        let line = |start: &str| text.lines().filter_map(|line| line.strip_prefix(start)).next().map(String::from);
        let secret = found(line("in secret: ").and_then(|rest| threads::read(&rest)));
        let bought = line("from the market of BOAT-1, Paper Boat: ").and_then(|rest| threads::read(&rest)).unwrap_or(0);
        let back = text.lines().find(|line| line.contains(" came back from the market of ")).and_then(threads::read);
        let key = self.key();
        let claim = |who: String, owner: PublicKey, open: u64, coins: Vec<(CoinId, u64)>| {
            Claim { who, owner, keys: ReceiverKeys::from_keypair(&key), open, secret, coins }
        };
        vec![
            claim(self.name.to_string(), key.pubkey(), found(line("in the open: ").and_then(|rest| threads::read(&rest))),
                vec![]),
            claim(format!("{} at the market", self.name), market_key(&key, coin).pubkey(), back.unwrap_or(0),
                vec![(*coin, bought)]),
        ]
    }
}

/// Four ports in a row that nobody uses. Two of these programs that start in the same moment have neighbouring numbers, so
/// each number has sixteen ports of its own. The machines of mia and ann need some too.
fn free_address() -> SocketAddr {
    let first = 20_000 + (id() % 600 * 16) as u16;
    let port = (first..32_000).find(|port| (0..MACHINES as u16).all(|i| is_free(port + i)));
    SocketAddr::from(([127, 0, 0, 1], found(port)))
}

fn is_free(port: u16) -> bool {
    UdpSocket::bind(("127.0.0.1", port)).is_ok()
}

/// The network, its four machines, and what somebody without a wallet can see.
struct Town {
    folder: PathBuf,
    invitation: Invitation,
}

impl Town {
    fn new(folder: &Path, bank: &KeyPair) -> Self {
        let address = free_address();
        let homes: Vec<Home> = (0..MACHINES).map(|i| {
            let mut address = address;
            address.set_port(address.port() + i as u16);
            good(Home::create(&folder.join(format!("machine-{}", i + 1)), address))
        }).collect();
        let cards: Vec<_> = homes.iter().map(|home| home.card().clone()).collect();
        let stakes = cards.iter().map(|card| (card.key, 1_000)).collect();
        let network = Network::open_with_stakes(bank, 1_000_000, &stakes, 2, 600, 0).with_rules(RULES);
        let invitation = good(Invitation::new(network, TURN, cards).with_gift(GIFT));
        good(invitation.write(&folder.join("invitation")));
        homes.iter().for_each(|home| good(home.join(&invitation)));
        Town { folder: folder.to_path_buf(), invitation }
    }

    fn ledger(&self, i: usize) -> PathBuf {
        self.folder.join(format!("machine-{}", i + 1)).join("ledger")
    }

    fn turn(&self) -> u64 {
        self.invitation.clock().turn().unwrap_or(0)
    }

    /// Everything that is settled.
    fn read(&self) -> Reading {
        good(read(&self.folder.join("invitation"), PATIENCE))
    }

    /// Read it again until it is like this.
    fn read_when<F: Fn(&Reading) -> bool>(&self, is_ready: F) -> Reading {
        let start = Instant::now();
        loop {
            let reading = self.read();
            if is_ready(&reading) {
                return reading;
            }
            if start.elapsed() > PATIENCE {
                give_up("this never came into the ledger");
            }
            sleep(Duration::from_millis(100));
        }
    }

    fn wait_for_turn(&self, turn: u64) {
        while self.turn() < turn {
            sleep(Duration::from_millis(20));
        }
    }

    /// A wallet that hands in what it signs to all machines at once, and doesn't hide where it comes from.
    fn wallet(&self, key: KeyPair) -> Wallet {
        let network = &self.invitation.network;
        let mut wallet = good(Wallet::new(key, network.seed, network.stakes(), &self.invitation.addrs()));
        wallet.lock(&found(network.opening.last()).id, &self.invitation.machines);
        wallet.only_sign();
        wallet.learn(network);
        wallet
    }
}

/// Somebody has ten robots. They watch the ledger, and buy as soon as there is a market. Returns the coin and all orders.
fn rush(town: &Town, wallet: &mut Wallet, robots: &[KeyPair]) -> (CoinId, Vec<Event>) {
    let open = |reading: &Reading| reading.books.coins.markets().iter().next().map(|(coin, _)| *coin);
    let coin = found(open(&town.read_when(|reading| open(reading).is_some())));
    // They shoot when mallory's machine has the next turn, so that it sees all of them before anybody writes them down. That is
    // the worst that can happen to them.
    let schedule = good(town.invitation.network.machine(KeyPair::new()).map_err(|err| format!("{:?}", err)));
    let mallorys = town.invitation.machines[MACHINES - 1].key;
    let turn = found((town.turn() + 2..).find(|turn| schedule.leader(*turn) == mallorys));
    town.wait_for_turn(turn - 1);
    // Whoever has the turn before writes it at its start. On a busy computer that can take a moment, and then a robot that
    // is quick gets into that one, and mallory never sees it waiting.
    sleep(TURN / 3);
    wallet.it_is(turn);
    let order = Order { side: Side::Buy, brings: BRINGS, least: 1 };
    let orders: Vec<Event> = robots.iter().map(|robot| wallet.trade(Some(robot), coin, order, turn + 2 * OPENING)).collect();
    orders.iter().for_each(|order| wallet.hand_in(order));
    prove(wallet, &orders);
    (coin, orders)
}

/// Wait until all of these are written down.
fn prove(wallet: &Wallet, events: &[Event]) {
    if !events.iter().all(|event| wallet.prove(event, PATIENCE).is_some()) {
        give_up("somebody's order wasn't written down");
    }
}

/// Who bought this coin, in the order in which it is written down, and in which turn.
fn buyers(reading: &Reading, coin: &CoinId) -> Vec<(u64, PublicKey, u64)> {
    let turns = reading.history.iter().skip(2).enumerate();
    turns.flat_map(|(turn, entry)| entry.events.iter().filter_map(move |event| match *event {
        Event::Transaction(ref tr) => match tr.plan {
            Plan::Coin(CoinAction::MarketBuy { coin: ref other, .. }) if other == coin => {
                Some((turn as u64, tr.from, tr.tokens as u64))
            }
            _ => None,
        },
        _ => None,
    })).collect()
}

fn market<'a>(reading: &'a Reading, coin: &CoinId) -> &'a Market {
    found(reading.books.coins.markets().get(coin))
}

fn show(folder: &Path) {
    let bank = good(key_file::open_or_create(&folder.join("bank")));
    let tap = good(key_file::open_or_create_locked(&folder.join("tap"), PASSWORD)).pubkey();
    let mallory = good(key_file::open_or_create(&folder.join("mallory"))).pubkey();
    let robots: Vec<KeyPair> = (0..ROBOTS).map(|_| KeyPair::new()).collect();
    let town = Town::new(folder, &bank);
    println!("a network with four machines starts. its money is worth nothing, and a turn takes 0.7 seconds in here. one of the \
        four machines belongs to mallory, and it cheats.");
    let mut running: Vec<Running> = (0..MACHINES).map(|i| {
        let line = match i {
            0 => "machine start machine-1 tap tap".to_string(),
            _ if i == MACHINES - 1 => format!("{} machine-{} mallory", CUTTER, i + 1),
            _ => format!("machine start machine-{}", i + 1),
        };
        Running::start(folder, &line, PASSWORD, folder.join(format!("screen-{}", i + 1)))
    }).collect();
    running.iter_mut().for_each(|machine| machine.wait_for("it is on"));
    let mut wallet = town.wallet(bank);
    wallet.it_is(town.turn());
    let gifts: Vec<Event> = robots.iter().map(|robot| robot.pubkey()).chain(Some(mallory))
        .map(|to| wallet.pay(to, GIFT as i64))
        .chain(Some(wallet.pay(tap, 100_000)))
        .collect();
    gifts.iter().for_each(|gift| wallet.hand_in(gift));
    prove(&wallet, &gifts);

    let page: Vec<String> = guide(&town.invitation.machines[1].address, &town.invitation).lines()
        .filter_map(|line| line.trim().strip_prefix(TYPED).map(String::from))
        .collect();
    let (mia, ann) = (Person::new(folder, "mia", &page), Person::new(folder, "ann", &page));
    println!("mia and ann join with a machine and a wallet each, and get {} test threads. they type what is on the page for \
        strangers. somebody else has ten robots, with {} threads each.", GIFT, GIFT);
    let mut own = vec![mia.join(), ann.join()];
    mia.does("wallet ask", "");
    ann.does("wallet ask", "");

    println!("\nmia makes a coin for her paper boats and opens its market. it takes one command:");
    good(write(mia.folder.join("about.txt"), "It's only paper, but it floats!\n"));
    let (coin, orders) = {
        let (town, robots, wallet) = (&town, &robots, &mut wallet);
        scope(|scope| {
            // They don't wait until she has read what her wallet says.
            let robots = scope.spawn(move || rush(town, wallet, robots));
            mia.does_aloud("wallet open-market", "1000000 BOAT Paper Boat about about.txt");
            robots.join().unwrap_or_else(|_| give_up("the robots broke down"))
        })
    };
    let ends = found(market(&town.read(), &coin).opening_ends());
    running[MACHINES - 1].wait_for("in front of");
    println!("\nthe robots were watching. all {} have ordered by now, for {} threads each, and they sent that to every \
        machine. mallory's machine had the next turn. it saw their orders waiting, and this is what it says:\n",
        orders.len(), BRINGS);
    print(found(good(read_to_string(folder.join(format!("screen-{}", MACHINES)))).lines()
        .find(|line| line.contains("in front of"))));

    println!("\nann only hears of it now. she looks who made the coin and what they say about it:");
    ann.sees("wallet price", "BOAT", &["its market is opening"]);
    ann.does_aloud("explorer coin", "BOAT");
    println!("\nshe makes herself a tea and thinks about it, while the opening goes on until turn {}.", ends);
    if town.turn() + LATE > ends + LATE / 3 {
        give_up("this computer is too busy, and the opening is nearly over");
    }
    town.wait_for_turn(ends - LATE);
    println!("in turn {} she is back, and looks what she would get:", town.turn());
    ann.does_aloud("wallet price", &format!("BOAT buy {}", BRINGS));
    println!("\nit's fine with her, so she buys, as the last one:");
    ann.does_aloud("wallet buy", &format!("BOAT {}", BRINGS));

    // Everybody waits for the end of the opening.
    town.wait_for_turn(ends + 1);
    let reading = town.read_when(|reading| market(reading, &coin).waiting().is_empty() && reading.history.len() as u64 > ends + 2);
    let ann_key = market_key(&ann.key(), &coin).pubkey();
    let name = |key: &PublicKey| -> String {
        let robot = robots.iter().position(|robot| robot.pubkey() == *key);
        match robot {
            Some(i) => format!("robot {}", i + 1),
            None if *key == mallory => "mallory's machine".to_string(),
            None if *key == ann_key => "ann".to_string(),
            None => give_up("somebody bought who isn't in this story"),
        }
    };
    let has = |reading: &Reading, key: &PublicKey| reading.books.coins.balance(&coin, key);
    println!("\nthe opening is over. this is everybody who bought, in the order in which it is written in the ledger. all of \
        them brought {} threads. behind it is what they would have got for that where each order has its own price, one \
        after another, as most places do it. that part is only worked out here:\n", BRINGS);
    println!("  {:<20}{:>10}{:>15}{:>25}", "", "in turn", "got here", "one after another");
    let mut elsewhere = Elsewhere::like(&found(Pool::counting(1_000_000, FIRST_THREADS_BEFORE)));
    let list: Vec<(String, u64, u64)> = buyers(&reading, &coin).iter().map(|(turn, key, brings)| {
        let there = elsewhere.trade(&Order { side: Side::Buy, brings: *brings, least: 1 });
        let (name, here) = (name(key), has(&reading, key));
        println!("  {:<20}{:>10}{:>15}{:>25}", name, turn, here, there);
        (name, here, there)
    }).collect();
    let (first, last) = (&list[0], &list[list.len() - 1]);
    assert_eq!((&first.0[..], &last.0[..], list.len()), ("mallory's machine", "ann", ROBOTS + 2));
    assert!(list.iter().all(|(_, here, _)| *here == last.1 && *here > 0), "somebody paid another price");
    println!("\nmallory's machine cut in front of everybody, and ann came last. both got {} for the same money. one after \
        another, the first one would have had {} times as much as ann.", last.1, first.2 / last.2);

    println!("\nanybody can sell again whenever they like. ann sells half of hers:");
    ann.does_aloud("wallet sell", &format!("BOAT {}", last.1 / 2));
    everybody_out(&town, &mut wallet, &robots, &mallory, &ann, &coin, folder);

    // Both wallets have to know the newest turns, and then their machines can go.
    let claims: Vec<Claim> = mia.claims(&coin).into_iter().chain(ann.claims(&coin)).collect();
    drop(own.drain(..));
    drop(running);
    check_all(&town, &[&mia, &ann], claims);
    println!("\nwhat this doesn't do: it doesn't make a coin worth anything, and whoever buys can lose most of it. it can't \
        tell who is a robot, so somebody with more money still gets more. everyone can see each order, when it came and how \
        much it was, though not that ann's is hers. after the opening, a machine that has the last turn of a round can earn a \
        little from an order that comes right then, so the wallet waits for the next round. and all of this ran on one \
        computer.");
}

/// Mallory and the robots sell all they have in the same round, and one robot wants to sell what it doesn't have. Ann sells the
/// rest of hers after them.
fn everybody_out(
    town: &Town,
    wallet: &mut Wallet,
    robots: &[KeyPair],
    mallory: &PublicKey,
    ann: &Person,
    coin: &CoinId,
    folder: &Path,
) {
    println!("\nnow mallory and all robots want to get out at the same time, and sell everything they have. one robot tries more: it \
        signs that it sells 1000000, all there ever were, and sends that to every machine.");
    let before = town.read();
    let had = |key: &PublicKey| before.books.coins.balance(coin, key);
    let start = market(&before, coin).best_turn(town.turn() + 1);
    town.wait_for_turn(start);
    wallet.it_is(start);
    let sell = |brings: u64| Order { side: Side::Sell, brings, least: 1 };
    let made_up = wallet.trade(Some(&robots[0]), *coin, sell(1_000_000), start + 100);
    wallet.hand_in(&made_up);
    let mallorys = good(key_file::open_or_create(&folder.join("mallory")));
    let orders: Vec<Event> = robots.iter().chain(Some(&mallorys))
        .map(|key| wallet.trade(Some(key), *coin, sell(had(&key.pubkey())), start + 100))
        .collect();
    orders.iter().for_each(|order| wallet.hand_in(order));
    prove(wallet, &orders);
    let sellers: Vec<PublicKey> = robots.iter().chain(Some(&mallorys)).map(|key| key.pubkey()).collect();
    let after = town.read_when(|reading| {
        market(reading, coin).waiting().is_empty()
            && sellers.iter().all(|key| reading.books.coins.balance(coin, key) == 0)
    });
    let is_there = after.history.iter().any(|entry| entry.events.contains(&made_up));
    assert!(!is_there, "somebody sold what they didn't have");
    let threads_of = |key: &PublicKey| after.books.get_balance(key).unwrap_or(0) - before.books.get_balance(key).unwrap_or(0);
    // Each of them paid a fee for this order.
    let (robots_got, mallory_got) = (threads_of(&robots[1].pubkey()) + 2, threads_of(mallory) + 2);
    assert!(robots_got > 0 && robots_got == mallory_got, "{} and {}", robots_got, mallory_got);
    println!("\nnobody wrote down the 1000000 that weren't there. all eleven got out, for one price again. every robot has {} back \
        for the {} that it brought, and mallory {}. that is much less than they paid, because all of them sold at once.",
        threads(robots_got), BRINGS, threads(mallory_got));
    println!("\nann sells the rest of hers after them. that works too, but the price is down now:");
    ann.does_aloud("wallet sell", "BOAT all");
    let end = town.read_when(|reading| market(reading, coin).pool().coins() == 1_000_000);
    let left = market(&end, coin).pool().threads();
    assert!(left > 0 && end.books.coins.iter().all(|(other, _, amount)| other != *coin || amount == 0));
    println!("\nall 1000000 boats are back in the market now, and {} are still in there. nobody can take those out, because it \
        takes boats to get threads, and nobody has any. whoever buys next finds them there. everyone can look at it:",
        threads(left));
    ann.does_aloud("explorer market", "BOAT");
}

/// Let somebody who believes no machine read what all of them left behind.
fn check_all(town: &Town, people: &[&Person], claims: Vec<Claim>) {
    let mut ledgers: Vec<(String, PathBuf)> =
        (0..MACHINES).map(|i| (format!("machine {}", i + 1), town.ledger(i))).collect();
    let own = |one: &&Person| (format!("the machine of {}", one.name), one.folder.join("my-machine").join("ledger"));
    ledgers.extend(people.iter().map(own));
    println!("\neverything is switched off. a checker that believes no machine reads all {} ledgers, and works out every \
        order again by itself:\n", ledgers.len());
    let (sightings, proven, awake) = (vec![], vec![], vec![]);
    let network = &town.invitation.network;
    let verdict = judge(&Evidence { network, ledgers, sightings, proven, claims, awake, patience: 0 });
    // Nobody watched the network while it ran, so it can't say anything about what was there before.
    let is_about_now = |line: &&String| !line.contains("ever went away") && !line.contains("the network went on");
    verdict.explain().iter().filter(is_about_now).for_each(|line| println!("  {}", line));
    assert!(verdict.is_good(), "the checker found something");
}
