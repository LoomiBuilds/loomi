//! A network on hard days, with made-up people in it who have no script. Afterwards a checker that believes no
//! machine reads everything they left behind. Run it with a number and how many turns it goes on, a second each:
//!
//!     cargo run --release --bin long-run 7 300
//!
//! Without them it picks a number and takes 120 turns. The number is printed first, and what breaks and what
//! people try all comes from it, see `hard_day`. How long things take on this computer doesn't come from the
//! number. So a run that is played again has the same crashes and the same wishes, but not the same ledger.
//!
//! Every machine and every wallet is the real program, a process of its own with its own folder. Machines are killed
//! without warning, and so are some wallets while they pay. Every machine has a bad line, see `weather`.
//!
//! People pay in secret and openly, make coins of their own, and keep money in a jar, which is a program in the
//! ledger. In a run of 150 turns or more they also open markets for coins of their own and trade there, see `market`. Some orders
//! want too much, some come too late because of a crash, and some wallets are closed right after they ordered. What a
//! wallet has at a market belongs to another key for each coin, and the checker looks at all of those too.
//!
//! Whoever has a machine can put up money for it, and then it gets a say. If a run is long enough for that to
//! count, two more machines come while it goes on. They know one address and the name of the network, like any
//! stranger. There is also a fifth first machine then, and it belongs to somebody who lies: once, it signs its turn
//! twice, and pays Ann and Bob with the same money. See `liar`.
//!
//! A run of 840 turns or more opens with the version of the rules before the newest, and nobody has the new program yet. The
//! owners give it to their machines one after the other, and one of them forgets that. The network changes its rules
//! by itself when enough are ready. The forgotten machine stops then, says why, gets the new program and goes on. The
//! wallets here are new from the start.
//!
//! Keep what some runs printed, each in a file of its own, and this adds them up:
//!
//!     cargo run --release --bin long-run total first.txt second.txt
//!
//! If the checker finds something, or if a payment ran out before it was settled, the folder stays where it is, and this ends with an error.

extern crate bincode;
extern crate solana;

#[path = "testnet.rs"]
mod testnet_program;
#[path = "wallet.rs"]
mod wallet_program;

use bincode::serialize;
use solana::coin_finder;
use solana::dice::Dice;
use solana::event::Event;
use solana::hard_day::Plan;
use solana::home::{Home, Invitation, OLD_RULES};
use solana::jar;
use solana::judge::{coins_in, judge, who_counts, Claim, Evidence, Sighting};
use solana::key_file;
use solana::liar::{lie_once, Lie};
use solana::market::{OPENING, ROUND};
use solana::network_file::Network;
use solana::node::Clock;
use solana::one_time_address::ReceiverKeys;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::spelled;
use solana::tally::{self, Run};
use solana::threads::{self, threads, LOOM};
use solana::unsent::Unsent;
use solana::versions::{LOOMS, VERSION};
use solana::wallet::{market_key, order_ends};
use std::collections::{BTreeMap, BTreeSet};
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, remove_file, write, OpenOptions};
use std::io::{stdin, ErrorKind, Read, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::sync::Mutex;
use std::thread::{scope, sleep, spawn};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The first machines have a say. The others belong to people, and are guests until those put up money for them.
const VOTERS: usize = 4;
const GUESTS: usize = 2;

/// So many more come later, if the run takes at least this many periods. Before that no stake could count. There is one
/// more of the first machines then, and that one is the liar. More than two thirds are left without it.
const NEWCOMERS: usize = 2;
const LIARS: usize = 1;
const LONG: u64 = 4;

/// If the run takes at least this many periods, the rules change while it goes on. They count six periods after enough
/// have said that they are ready, and that takes a while too.
const RULES_CHANGE: u64 = 14;

/// No run has more machines than this.
const MOST_MACHINES: usize = 10;

/// The first of these have a machine of their own, in the order in which those come. The rest use the ones of the
/// network, and so does everyone whose machine isn't there yet.
const NAMES: [&str; 5] = ["ann", "bob", "cat", "dan", "eve"];

const TURN: Duration = Duration::from_secs(1);

/// These are looms. A run in which the rules change opens with older ones, and there they are single threads, see `LOOMS`.
const TOKENS: i64 = 1_000_000;

/// The first machines put up this much each. It isn't more than what people can get, so they can really be needed.
const STAKE: i64 = 1_000;
const PRICE: u64 = 2;
const GIFT: u64 = 500;
const REWARD: u64 = 100;

/// A price holds for so many turns, and a payment runs out after two times that.
const PERIOD: u64 = 60;

/// So many turns the network gets to settle something once enough machines are there.
const PATIENCE: u64 = 40;

/// How long everybody gets at the end to finish what they began.
const LAST: Duration = Duration::from_secs(300);

/// So many turns it stays quiet before people count their money.
const QUIET: u64 = 15;

/// This is no mistake if the wallet was closed for long. The machines lose no money by it, but somebody has to look
/// why it happened, so the folder stays.
const RAN_OUT: &str = "payments ran out before they were settled";

/// An order says itself until when it may be settled, and that is soon. If the network stood still for that long, nothing
/// happened, and whoever ordered still has what they wanted to bring. So this is no mistake.
const TOO_LATE: &str = "orders came too late for their round, and nothing happened";

/// Nobody makes more markets than this on purpose. If several people do it in the same moment, there are a few more.
const MARKETS: usize = 3;

/// A market needs this many turns, so that everything in it is settled before people count their money.
const OPEN_FOR: u64 = OPENING + 2 * ROUND;

const PASSWORD: &str = "seven otters";

/// The first word for a machine that isn't in the network yet, and how often and how long it asks to come in.
const LATE: &str = "late-machine";
const KNOCKS: usize = 30;
const KNOCK: Duration = Duration::from_secs(3);

/// The first word for the machine that still has to lie, and the file in its folder that says when it did.
const LIAR: &str = "lying-machine";
const LIED: &str = "lied";

/// This is in there too if somebody heard each of its two stories before it was killed.
const TOLD: &str = "told";

fn main() {
    match args().nth(1).as_ref().map(|word| &word[..]) {
        // Every process that this starts is this same program, with one of these words in front.
        Some(testnet_program::ONE) => testnet_program::run_with(&args_os().skip(1).collect::<Vec<OsString>>()),
        Some(LATE) => join_late(&args().skip(2).collect::<Vec<_>>()),
        Some(LIAR) => lie(&args().skip(2).collect::<Vec<_>>()),
        Some("wallet") => wallet_program::run(&args().skip(2).collect::<Vec<_>>()),
        Some("total") => {
            let runs: Vec<Run> = args().skip(2).map(|path| {
                let run = Run::read(&good(read_to_string(&path)));
                good(run.ok_or(format!("{} isn't what a run printed", path)))
            }).collect();
            tally::explain(&runs).iter().for_each(|line| println!("{}", line));
        }
        word => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let read = |text: &str| good(text.parse::<u64>().map_err(|_| "say a number and how many turns"));
            let number = word.map_or(now.as_nanos() as u64 % 1_000_000, read);
            let turns = args().nth(2).map_or(120, |text| read(&text));
            let folder = temp_dir().join(format!("loomi-long-run-{}-{}", number, id()));
            good(create_dir(&folder));
            if !run(&folder, number, turns) {
                println!("\neverything that they wrote down is still in {}", folder.display());
                exit(1);
            }
            good(remove_dir_all(&folder));
        }
    }
}

fn good<T, E: Display>(result: ::std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|err| {
        println!("this didn't work: {}", err);
        exit(1)
    })
}

/// Come in like a stranger, who only knows the name of the network and an address, and go on as a machine. If nobody
/// is there, try the next address.
fn join_late(words: &[String]) {
    let (folder, name) = (PathBuf::from(&words[0]), good(spelled::read_network(&words[1])));
    let doors: Vec<SocketAddr> = words[2..].iter().map(|word| good(word.parse::<SocketAddr>())).collect();
    let mut answers = doors.iter().cycle().take(KNOCKS)
        .filter_map(|door| Invitation::ask(*door, &name, KNOCK).ok().map(|invitation| (*door, invitation)));
    let (door, invitation) = good(answers.next().ok_or("nobody lets this machine in"));
    println!("the machine at {} lets it in.", door);
    good(good(Home::open(&folder)).join_at(&invitation, door));
    testnet_program::run_with(&[testnet_program::ONE.into(), folder.into()]);
}

/// Be a machine that lies once, see `liar`, and then go on as an ordinary one.
fn lie(words: &[String]) {
    let folder = PathBuf::from(&words[0]);
    let to = |word: &String| good(spelled::read_open(word));
    let from = good(words[1].parse::<u64>());
    spawn(|| {
        // Like the ordinary ones, it ends when the program that started it is gone.
        let _ = stdin().read_to_end(&mut vec![]);
        exit(0);
    });
    // If it is killed while it lies, it doesn't do that again.
    let note = |lie: &Lie| write(folder.join(LIED), format!("{} {}", lie.turn, lie.tokens));
    let home = good(Home::open(&folder));
    match lie_once(&home, from, [to(&words[2]), to(&words[3])], note, |line| println!("{}", line)) {
        Err(ref err) if err.kind() == ErrorKind::TimedOut => println!("{}", err),
        lie => {
            let lie = good(lie);
            println!("it wrote turn {} twice, and paid two people with the same {}.", lie.turn, lie.tokens);
            good(write(folder.join(LIED), format!("{} {} {}", lie.turn, lie.tokens, TOLD)));
        }
    }
    good(testnet_program::start_one(&folder));
}

/// Ports in a row that nobody uses. Runs that start at the same moment look in different places, or they would
/// find the same ones.
fn free_addresses(count: usize) -> Vec<SocketAddr> {
    let first = 20_000 + (id() % 1_000 * MOST_MACHINES as u32) as u16;
    let is_free = |port: u16| UdpSocket::bind(("127.0.0.1", port)).is_ok();
    let port = (first..32_000).find(|port| (0..count as u16).all(|i| is_free(port + i)));
    let port = good(port.ok_or("there are no free ports"));
    (0..count as u16).map(|i| SocketAddr::from(([127, 0, 0, 1], port + i))).collect()
}

/// All machines, each on or off, as the plan wants it.
struct Machines<'a> {
    folder: &'a Path,
    plan: &'a Plan,
    clock: Clock,
    /// What a machine that comes later is told: the name of the network, and the addresses of the first ones.
    way_in: Vec<String>,
    /// What the liar is told: from when on it may lie, and whom to pay.
    lie: Vec<String>,
    running: Vec<Option<Child>>,
    /// The last turn in which each stopped by itself.
    stopped: Vec<Option<u64>>,
    /// At first this one hands out test money.
    has_tap: bool,
    turn: u64,
    since: Instant,
    sightings: Vec<Sighting>,
    kills: usize,
    /// Which machines stopped because they didn't know the new rules, and since which turn those count, as they said.
    too_old: Vec<(usize, u64)>,
    has_lied: bool,
    problems: Vec<String>,
}

impl<'a> Machines<'a> {
    fn home(&self, i: usize) -> PathBuf {
        self.folder.join(format!("machine-{}", i + 1))
    }

    fn screen(&self, i: usize) -> PathBuf {
        self.folder.join(format!("screen-{}", i + 1))
    }

    /// The turn that the liar wrote twice, how much it paid in both, and if it is done with that.
    fn read_lie(&self) -> Option<(u64, u64, bool)> {
        let text = read_to_string(self.home(self.plan.liar?.0).join(LIED)).ok()?;
        let mut words = text.split(' ');
        Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?, words.next() == Some(TOLD)))
    }

    fn start(&mut self, i: usize) {
        let screen = good(OpenOptions::new().create(true).append(true).open(self.screen(i)));
        let mut command = Command::new(good(current_exe()));
        let is_liar = self.plan.liar.map_or(false, |(liar, _)| liar == i);
        if is_liar && self.read_lie().is_none() {
            command.arg(LIAR).arg(self.home(i)).args(&self.lie);
        } else if self.home(i).join("invitation").exists() {
            command.arg(testnet_program::ONE).arg(self.home(i));
        } else {
            command.arg(LATE).arg(self.home(i)).args(&self.way_in);
        }
        if i == 0 && self.has_tap {
            command.arg(self.folder.join("tap"));
        }
        command.stdin(Stdio::piped()).stdout(good(screen.try_clone())).stderr(screen);
        let mut machine = good(command.spawn());
        if let Some(way) = machine.stdin.as_mut() {
            // If it stopped already, that shows soon.
            let _ = writeln!(way, "{}", PASSWORD);
        }
        self.running[i] = Some(machine);
    }

    fn kill(&mut self, i: usize) {
        if let Some(mut machine) = self.running[i].take() {
            let _ = machine.kill();
            let _ = machine.wait();
        }
    }

    /// Give this machine the new program. False if it has that already.
    fn update(&mut self, i: usize) -> bool {
        let old = self.home(i).join(OLD_RULES);
        let is_old = old.exists();
        if is_old {
            self.kill(i);
            good(remove_file(&old));
        }
        is_old
    }

    /// Do what the plan says for now, and look at everyone once in each turn.
    fn step(&mut self) {
        let turn = self.clock.turn().unwrap_or(0);
        let is_new = turn != self.turn;
        if is_new {
            self.turn = turn;
            self.since = Instant::now();
            if let (false, Some((lie, tokens, _))) = (self.has_lied, self.read_lie()) {
                self.has_lied = true;
                println!("turn {}: the liar has turn {}, and signs it twice. it tells some that ann got {}, and the \
                    others that bob did", turn, lie, tokens);
            }
            for split in &self.plan.splits {
                if split.from == turn {
                    let side: Vec<String> = split.side.iter().map(|i| (i + 1).to_string()).collect();
                    println!("turn {}: the network is cut in two. {} on one side, the rest on the other", turn,
                        side.join(" and "));
                } else if split.to == turn {
                    println!("turn {}: the network is whole again", turn);
                }
            }
        }
        let after = (self.since.elapsed().as_millis() * 1_000 / TURN.as_millis()).min(999) as u64;
        for i in 0..self.running.len() {
            if self.plan.updates[i].map_or(false, |update| update <= turn) && self.update(i) {
                println!("turn {}: machine {} gets the new program", turn, i + 1);
            }
            let is_on = self.plan.is_on(i, turn, after);
            if !is_on && self.running[i].is_some() {
                self.kill(i);
                self.kills += 1;
                println!("turn {}: machine {} is killed", turn, i + 1);
            } else if is_on && self.running[i].is_none() && self.stopped[i] != Some(turn) {
                let is_new = !self.home(i).join("invitation").exists();
                self.start(i);
                println!("turn {}: machine {} {}", turn, i + 1,
                    if is_new { "is new, and asks the first ones to let it in" } else { "is started" });
            }
            let ended = self.running[i].as_mut().and_then(|machine| good(machine.try_wait()));
            let screen = ended.map(|_| read_to_string(self.screen(i)).unwrap_or_default()).unwrap_or_default();
            if ended.map_or(false, |status| status.code() == Some(testnet_program::TOO_OLD)) && self.update(i) {
                let since = screen.lines().last().and_then(|line| {
                    line.split(" of the rules counts since turn ").nth(1)?.split(',').next()?.parse::<u64>().ok()
                });
                println!("turn {}: machine {} stops, because nobody gave it the new program. it says that the new \
                    rules count since turn {}. now it gets that program", turn, i + 1, since.unwrap_or(0));
                self.too_old.push((i, since.unwrap_or(0)));
                self.running[i] = None;
            } else if ended.is_some() {
                let lines: Vec<&str> = screen.lines().rev().take(3).collect();
                let problem = format!("turn {}: machine {} stopped by itself. {}", turn, i + 1, lines.join(" / "));
                println!("{}", problem);
                self.problems.push(problem);
                self.running[i] = None;
                self.stopped[i] = Some(turn);
            }
            if is_new && self.running[i].is_some() {
                let who = format!("machine {}", i + 1);
                self.sightings.extend(Sighting::read(&who, &self.home(i).join("ledger"), turn));
            }
        }
    }

    fn step_until<F: Fn(&Self) -> bool>(&mut self, is_done: F) {
        while !is_done(self) {
            self.step();
            sleep(Duration::from_millis(20));
        }
    }
}

impl<'a> Drop for Machines<'a> {
    fn drop(&mut self) {
        (0..self.running.len()).for_each(|i| self.kill(i));
    }
}

/// Everything that people know of each other, and what the clock says.
struct Town<'a> {
    network: &'a Network,
    clock: Clock,
    turns: u64,
    folder: &'a Path,
    /// How many machines are there first, and how many belong to people. Some of those may come later.
    voters: usize,
    owners: usize,
    /// The name of each, their hidden address and their open one.
    people: Vec<(&'static str, String, String)>,
    /// The last program that somebody published, by its name.
    jar: Mutex<Option<String>>,
    /// The coins that have a market, such as BOAT-1, and a file with what to say about a new one.
    markets: Mutex<Vec<String>>,
    look: String,
    counts: Mutex<BTreeMap<String, usize>>,
    /// How many threads one is, whenever somebody pays one.
    unit: u64,
}

impl<'a> Town<'a> {
    /// How to say so much money to a wallet, in one word.
    fn money(&self, amount: u64) -> String {
        if self.unit == 1 { amount.to_string() } else { format!("{}loom", amount) }
    }

    fn turn(&self) -> u64 {
        self.clock.turn().unwrap_or(0)
    }

    /// This coin has a market.
    fn hear_of(&self, label: &str) {
        let mut markets = self.markets.lock().unwrap();
        if !markets.iter().any(|other| other == label) {
            markets.push(label.to_string());
        }
    }

    fn count(&self, what: String) {
        *self.counts.lock().unwrap().entry(what).or_insert(0) += 1;
    }
}

/// How it went with a wallet.
enum Ending {
    Done(String),
    /// Its owner closed it before it was done. This is the last thing that it said.
    Closed(String),
    Refused(String),
}

struct Person<'a> {
    i: usize,
    town: &'a Town<'a>,
    dice: Dice,
    has_asked: bool,
    /// What the wallet signed and has no proof of yet, and what it has proof of.
    pending: Vec<Vec<Event>>,
    proven: Vec<Vec<u8>>,
    /// What it says it has at the end, open and hidden.
    says: Option<(u64, u64)>,
    /// How much of which coin it had when it last said so.
    coins: Vec<(String, u64)>,
    /// How much its owner's machine had at stake then, also what is on its way back.
    stake: u64,
    /// What it had at each market then: the coin, how much of it, and threads that came back.
    traded: Vec<(String, u64, u64)>,
    /// The last turn in which one of its orders is settled.
    waits_until: u64,
    /// What it bought at least once.
    bought: Vec<String>,
    trader: Dice,
}

impl<'a> Person<'a> {
    fn new(i: usize, town: &'a Town<'a>, number: u64) -> Self {
        Person {
            i,
            town,
            dice: Dice::new(number, NAMES[i]),
            has_asked: false,
            pending: vec![],
            proven: vec![],
            says: None,
            coins: vec![],
            stake: 0,
            traded: vec![],
            waits_until: 0,
            bought: vec![],
            trader: Dice::new(number, &format!("{} at the market", NAMES[i])),
        }
    }

    /// The folder of their own machine, once that is in the network.
    fn machine(&self) -> Option<PathBuf> {
        let folder = self.town.folder.join(format!("machine-{}", self.town.voters + self.i + 1));
        Some(folder).filter(|folder| self.i < self.town.owners && folder.join("invitation").exists())
    }

    fn wallet(&self) -> PathBuf {
        self.town.folder.join(NAMES[self.i])
    }

    /// The payments that this wallet has to send again if it stops now.
    fn unsent(&self) -> Option<Vec<Event>> {
        Unsent::next_to(&self.wallet()).read(&self.town.network.seed, PASSWORD).ok()?
    }

    /// Use the wallet program, and close it after this time if it isn't done.
    fn wallet_does(&mut self, what: &str, more: &[&str], patience: Duration) -> Ending {
        let file = self.town.folder.join(format!("{}.unsent", NAMES[self.i]));
        let mut had = file.exists();
        let mut gone = 0;
        let start = Instant::now();
        let mut command = Command::new(good(current_exe()));
        let place = self.machine().unwrap_or_else(|| self.town.folder.join("invitation"));
        command.args(&["wallet", what]).arg(self.wallet()).arg(place).args(more);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut wallet = good(command.spawn());
        if let Some(mut way) = wallet.stdin.take() {
            let _ = writeln!(way, "{}", PASSWORD);
        }
        let mut is_closed = false;
        loop {
            let is_over = good(wallet.try_wait()).is_some();
            let has = file.exists();
            if has && !had {
                self.pending.extend(self.unsent());
            } else if had && !has {
                gone += 1;
            }
            had = has;
            if is_over {
                break;
            }
            if start.elapsed() > patience {
                let _ = wallet.kill();
                is_closed = true;
            }
            sleep(Duration::from_millis(5));
        }
        let done = good(wallet.wait_with_output());
        let text = String::from_utf8_lossy(&done.stdout).to_string();
        for i in 0..gone.min(self.pending.len()) {
            let events = self.pending.remove(0);
            // Only the ones from the last time can run out.
            if i == 0 && text.contains("can never happen any more") && events.iter().any(|event| order_ends(event).is_some()) {
                self.town.count(TOO_LATE.to_string());
            } else if i == 0 && text.contains("can never happen any more") {
                self.town.count(RAN_OUT.to_string());
                // Whoever wants to know why finds it here.
                let name = format!("{}.ran-out-{}", NAMES[self.i], self.town.turn());
                good(write(self.town.folder.join(name), good(serialize(&events))));
            } else {
                self.proven.extend(events.iter().map(|event| event.seal()));
            }
        }
        if done.status.success() {
            Ending::Done(text)
        } else if is_closed {
            // It says that before the password is there, so it means nothing.
            let last = text.lines().filter(|line| !line.contains("it can be seen while you type")).last();
            Ending::Closed(last.unwrap_or("nothing").to_string())
        } else {
            let problem = String::from_utf8_lossy(&done.stderr).to_string();
            Ending::Refused(problem.lines().last().unwrap_or("it stopped without a word").to_string())
        }
    }

    /// Remember what a wallet said about coins and programs.
    fn learn(&mut self, what: &str, text: &str) {
        let name = text.lines().filter_map(|line| line.split(" is called ").nth(1)).next().map(|name| name.to_string());
        match (what, name) {
            ("show", _) => {
                let lines = text.lines().filter_map(|line| line.strip_prefix("of the coin "));
                self.coins = lines.filter_map(|line| {
                    let (coin, amount) = line.split_once(": ")?;
                    Some((coin.to_string(), amount.parse().ok()?))
                }).collect();
                let after = |start: &str| -> Option<u64> {
                    let rest = text.lines().filter_map(|line| line.strip_prefix(start)).next()?;
                    threads::read(rest)
                };
                self.traded = read_traded(text);
                let waits = text.lines().filter(|line| line.starts_with("an order of yours waits at the market of "));
                let turns = waits.filter_map(|line| line.split(" it is settled after turn ").nth(1)?.parse().ok());
                self.waits_until = turns.max().unwrap_or(0);
                self.stake = after("your machine has a stake of ").unwrap_or(0) + after("on its way back: ").unwrap_or(0);
            }
            // How many there are doesn't matter here. The next look at the wallet says it.
            ("make-coin", Some(coin)) => self.coins.push((coin, 1)),
            ("open-market", _) => {
                let label = text.lines().filter_map(|line| line.split("tell people the number too: ").nth(1)).next();
                label.into_iter().for_each(|label| self.town.hear_of(label));
            }
            ("find-coin", _) => {
                let mut label = "";
                for line in text.lines() {
                    if let Some(title) = line.strip_prefix("coin ") {
                        label = title.split(',').next().unwrap_or(title);
                    } else if line.starts_with("  its market is opening") || line.starts_with("  it has a market") {
                        self.town.hear_of(label);
                    }
                }
            }
            ("publish", Some(program)) => *self.town.jar.lock().unwrap() = Some(program),
            _ => {}
        }
    }

    /// What somebody wants at a market now, if they want anything there: what to say to the wallet, and the same in plain
    /// words. It always takes as many dice.
    fn trade(&mut self, friend: &str, open: &str) -> Option<(&'static str, Vec<String>, String)> {
        let (wants, what) = (self.trader.below(100), self.trader.below(100));
        let (pick, amount) = (self.trader.below(1_000) as usize, self.trader.between(5, 120));
        let (money, amount) = (self.town.money(amount), amount.to_string());
        let markets = self.town.markets.lock().unwrap().clone();
        if wants >= 45 || !self.has_asked {
            return None;
        }
        let words = |all: &[&str]| all.iter().map(|word| word.to_string()).collect::<Vec<String>>();
        let has_time = self.town.turn() + OPEN_FOR <= self.town.turns;
        if markets.is_empty() || (markets.len() < MARKETS && what < 12) {
            let more = ["1000000", "BOAT", "Paper", "Boat", "about", &self.town.look];
            if has_time && what < 50 {
                return Some(("open-market", words(&more), "opens a market for a new coin".to_string()));
            }
            // Whoever opened one may have closed the wallet before it said the number.
            return Some(("find-coin", words(&["BOAT"]), "looks for a market".to_string()));
        }
        let coin = &markets[pick % markets.len()][..];
        let has_some = self.bought.iter().any(|bought| bought == coin);
        Some(match what {
            // Out of the opening, and in it too: then it is a bet on how many others buy.
            45..=59 if has_some => ("sell", words(&[coin, "all"]), format!("sells all of {}", coin)),
            60..=74 if has_some => {
                let some = (amount.parse::<u64>().unwrap_or(1) * 200).to_string();
                ("sell", words(&[coin, &some]), format!("sells {} of {}", some, coin))
            }
            75..=79 if has_some => {
                ("send-coin", words(&[coin, open, &amount]), format!("sends {} {} of {}", friend, amount, coin))
            }
            80..=87 => {
                ("buy", words(&[coin, &money, "900000"]), format!("wants nearly all of {} for {}", coin, money))
            }
            88..=91 => ("price", words(&[coin, "buy", &money]), format!("asks what {} costs", coin)),
            92..=99 => ("take-home", vec![], "takes home what came back from markets".to_string()),
            _ => ("buy", words(&[coin, &money]), format!("buys {} for {}", coin, money)),
        })
    }

    /// One thing after the other, until the hard days are over.
    fn live(&mut self) {
        let jar_text = self.town.folder.join("jar.txt").display().to_string();
        while self.town.turn() < self.town.turns {
            // Every choice is made before it shows what comes of it. So the next one always finds the same dice.
            let wait = self.dice.between(1, 8_000);
            let (choice, other) = (self.dice.below(100), self.dice.below(NAMES.len() as u64 - 1) as usize);
            let amount = self.dice.between(1, 60);
            // Out of hiding comes more at once, or nobody would have open money for a coin or a jar.
            let (stake, more_open) = (self.town.money(100 + amount * 4), self.town.money(amount * 3));
            // A program only knows threads, and of a coin there are only whole ones.
            let (is_even, in_threads) = (amount % 2 == 0, (amount * self.town.unit).to_string());
            let (money, amount) = (self.town.money(amount), amount.to_string());
            let (is_hasty, haste) = (self.dice.below(4) == 0, self.dice.between(100, 8_000));
            sleep(Duration::from_millis(wait));
            let (friend, hidden, open) = &self.town.people[(self.i + 1 + other) % NAMES.len()];
            let coin = self.coins.get(other % self.coins.len().max(1)).map(|(coin, _)| coin.clone());
            let coin_words = format!("sends {} {} of a coin", friend, amount);
            let jar = self.town.jar.lock().unwrap().clone();
            let (what, more, words) = match choice {
                _ if !self.has_asked => ("ask", vec![], "asks for test money".to_string()),
                0..=34 => ("pay", vec![&hidden[..], &money[..]], format!("pays {} {} in secret", friend, money)),
                35..=46 => ("pay-openly", vec![&open[..], &money[..]], format!("pays {} {} openly", friend, money)),
                47..=57 => ("unhide", vec![&more_open[..]], format!("takes {} out of hiding", more_open)),
                58..=64 => ("hide", vec![&money[..]], format!("hides {}", money)),
                65..=74 => match coin {
                    Some(ref coin) => ("send-coin", vec![&coin[..], &open[..], &amount[..]], coin_words),
                    // They all want the same ticker, so their wallets have to tell the coins apart.
                    None if is_even => {
                        ("make-coin", vec!["1000", "BOAT", "Paper Boat"], "makes a coin with a name".to_string())
                    }
                    None => ("make-coin", vec!["1000"], "makes a coin".to_string()),
                },
                75..=84 => match jar {
                    None => ("publish", vec![&jar_text[..]], "publishes a jar".to_string()),
                    Some(ref jar) if is_even => {
                        ("call", vec![&jar[..], &money[..], "0"], format!("puts {} into a jar", money))
                    }
                    Some(ref jar) => ("call", vec![&jar[..], "0", &in_threads[..]], format!("takes {} out of a jar", money)),
                },
                85..=88 => ("ask", vec![], "asks for test money".to_string()),
                // A few of these are as much as one of the first machines has.
                89..=95 if self.machine().is_some() => {
                    ("stake", vec![&stake[..]], format!("puts up {} for the machine", stake))
                }
                96 if self.machine().is_some() => {
                    ("unstake", vec![&money[..]], format!("asks for {} of the stake back", money))
                }
                97 if self.machine().is_some() => ("collect", vec![], "hides what the machine earned".to_string()),
                _ => ("show", vec![], "looks at the wallet".to_string()),
            };
            let (friend, open) = (friend.to_string(), open.to_string());
            let trade = self.trade(&friend, &open);
            let (what, more, words) = match trade {
                Some((what, ref more, ref words)) => (what, more.iter().map(|word| &word[..]).collect(), words.clone()),
                None => (what, more, words),
            };
            let left = Duration::from_secs(self.town.turns.saturating_sub(self.town.turn()) + 20);
            let patience = if is_hasty { Duration::from_millis(haste) } else { left };
            let from = self.town.turn();
            let ending = self.wallet_does(what, &more, patience.min(left));
            let result = match ending {
                Ending::Done(text) => {
                    self.learn(what, &text);
                    self.has_asked |= what == "ask";
                    if what == "buy" {
                        self.bought.push(more[0].to_string());
                    }
                    self.town.count(format!("{} worked", what));
                    "that worked".to_string()
                }
                Ending::Closed(last) => {
                    self.town.count(format!("{} was closed halfway", what));
                    let last: String = last.chars().take(60).collect();
                    format!("the wallet is closed halfway. it said last: {}", last)
                }
                Ending::Refused(problem) => {
                    let short: String = problem.chars().take(110).collect();
                    self.town.count(format!("{} didn't work", what));
                    short
                }
            };
            println!("turn {} to {}: {} {}. {}", from, self.town.turn(), NAMES[self.i], words, result);
        }
    }

    /// Finish what was begun, and say how much there is.
    fn count_money(&mut self) {
        let start = Instant::now();
        let mut problem = String::new();
        while start.elapsed() < LAST {
            match self.wallet_does("show", &[], LAST) {
                Ending::Done(text) => {
                    let after = |what: &str| {
                        threads::read(text.lines().filter_map(|line| line.strip_prefix(what)).next()?)
                    };
                    self.says = after("in the open: ").and_then(|open| Some((open, after("in secret: ")?)));
                    self.learn("show", &text);
                    if self.says.is_some() && self.unsent().is_none() {
                        return;
                    }
                }
                Ending::Refused(why) => problem = why,
                Ending::Closed(last) => problem = last,
            }
        }
        println!("{} can't get at the wallet. {}", NAMES[self.i], problem);
        self.says = None;
    }

    fn key(&self) -> KeyPair {
        good(key_file::open_locked(&self.wallet(), PASSWORD))
    }
}

/// What a wallet says that it has at markets: which coin, how much of it, and how many threads.
fn read_traded(text: &str) -> Vec<(String, u64, u64)> {
    let mut all: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let label = |title: &str| title.split(',').next().unwrap_or(title).to_string();
    for line in text.lines() {
        if let Some((title, amount)) = line.strip_prefix("from the market of ").and_then(|rest| rest.split_once(": ")) {
            all.entry(label(title)).or_insert((0, 0)).0 = threads::read(amount).unwrap_or(0);
        } else if let Some((tokens, title)) = line.split_once(" came back from the market of ") {
            all.entry(label(title)).or_insert((0, 0)).1 = threads::read(tokens).unwrap_or(0);
        }
    }
    all.into_iter().map(|(label, (coins, tokens))| (label, coins, tokens)).collect()
}

/// Let all of them do this at once, while the machines go on.
fn all_at_once<F: Fn(&mut Person) + Sync>(people: &mut Vec<Person>, machines: &mut Machines, what: F) {
    scope(|scope| {
        let what = &what;
        let threads: Vec<_> = people.iter_mut().map(|person| scope.spawn(move || what(person))).collect();
        machines.step_until(|_| threads.iter().all(|thread| thread.is_finished()));
    });
}

/// Make everything new, live through it, and check it. Returns if all went well.
fn run(folder: &Path, number: u64, turns: u64) -> bool {
    println!("the number of this run is {}. to play it again: long-run {} {}", number, number, turns);
    let is_long = turns >= LONG * PERIOD;
    let (newcomers, liars) = if is_long { (NEWCOMERS, LIARS) } else { (0, 0) };
    let voters = VOTERS + liars;
    let count = voters + GUESTS + newcomers;
    let plan = Plan::new(number, turns, voters, count).with_newcomers(newcomers);
    let plan = if is_long { plan.with_liar() } else { plan };
    let rules_change = turns >= RULES_CHANGE * PERIOD;
    let plan = if rules_change { plan.with_new_rules() } else { plan };
    let first_rules = if rules_change { VERSION - 1 } else { VERSION };
    let addrs = free_addresses(count);
    let homes: Vec<Home> = addrs.iter().enumerate()
        .map(|(i, addr)| good(Home::create(&folder.join(format!("machine-{}", i + 1)), *addr)))
        .collect();
    let bank = good(key_file::open_or_create_locked(&folder.join("tap"), PASSWORD));
    let people: Vec<(&'static str, String, String)> = NAMES.iter().map(|name| {
        let key = good(key_file::open_or_create_locked(&folder.join(name), PASSWORD));
        let hidden = spelled::hidden(&ReceiverKeys::from_keypair(&key).address());
        (*name, hidden, spelled::open(&key.pubkey()))
    }).collect();
    let cards: Vec<_> = homes[..voters].iter().map(|home| home.card().clone()).collect();
    let unit = if first_rules >= LOOMS { LOOM } else { 1 };
    let stakes = cards.iter().map(|card| (card.key, STAKE * unit as i64)).collect();
    let network = Network::open_with_stakes(&bank, TOKENS * unit as i64, &stakes, PRICE * unit, PERIOD, REWARD * unit)
        .with_rules(first_rules);
    let invitation = good(Invitation::new(network, TURN, cards).with_gift(GIFT * unit));
    good(invitation.write(&folder.join("invitation")));
    for (i, home) in homes.iter().enumerate() {
        if i < voters {
            good(home.join(&invitation));
        } else if i < voters + GUESTS {
            good(home.join_at(&invitation, addrs[i % VOTERS]));
        }
        let weather = plan.weather(i, &addrs);
        println!("machine {}: everything takes {} to {} thousandths of a second, and {} of 1000 parts get lost", i + 1,
            weather.delay, weather.delay + weather.shuffle, weather.lost);
        good(write(folder.join(format!("machine-{}", i + 1)).join("weather"), weather.to_bytes()));
        if rules_change {
            good(write(folder.join(format!("machine-{}", i + 1)).join(OLD_RULES), first_rules.to_string()));
        }
    }
    if rules_change {
        println!("it opens with version {} of the rules, and all machines have a program that only knows those",
            first_rules);
    }

    good(write(folder.join("jar.txt"), jar::text()));
    let look = folder.join("look.txt");
    let rows: Vec<String> = (0..32).map(|i| format!("{:x}", i / 2).repeat(32)).collect();
    good(write(&look, format!("It's only paper, but it floats.\n\n{}\n", rows.join("\n"))));

    let clock = invitation.clock();
    let mut machines = Machines {
        folder,
        plan: &plan,
        clock,
        way_in: Some(spelled::network(&invitation.name())).into_iter()
            .chain(addrs[..VOTERS].iter().map(|addr| addr.to_string()))
            .collect(),
        lie: plan.liar.iter().map(|(_, from)| from.to_string())
            .chain(people[..2].iter().map(|(_, _, open)| open.clone()))
            .collect(),
        running: (0..count).map(|_| None).collect(),
        stopped: vec![None; count],
        has_tap: true,
        turn: u64::max_value(),
        since: Instant::now(),
        sightings: vec![],
        kills: 0,
        too_old: vec![],
        has_lied: false,
        problems: vec![],
    };
    let town = Town {
        network: &invitation.network,
        clock,
        turns,
        folder,
        voters,
        owners: GUESTS + newcomers,
        people,
        jar: Mutex::default(),
        markets: Mutex::default(),
        look: look.display().to_string(),
        counts: Mutex::default(),
        unit,
    };
    let mut people: Vec<Person> = (0..NAMES.len()).map(|i| Person::new(i, &town, number)).collect();
    all_at_once(&mut people, &mut machines, |person| person.live());
    println!("turn {}: nothing breaks any more. everybody finishes what they began", town.turn());
    all_at_once(&mut people, &mut machines, |person| person.count_money());
    // A gift could still come in while somebody counts, so the first machine goes on without giving any.
    machines.has_tap = false;
    machines.kill(0);
    let settled = people.iter().map(|person| person.waits_until).max().unwrap_or(0);
    let quiet = town.turn().max(settled) + QUIET;
    // At the end of a period machines earn something, or lose a little. Nobody should count just then.
    let is_calm = |turn: u64| !is_long || (turn % PERIOD >= 5 && turn % PERIOD <= PERIOD / 2);
    machines.step_until(|machines| {
        machines.turn != u64::max_value() && machines.turn >= quiet && is_calm(machines.turn)
    });
    all_at_once(&mut people, &mut machines, |person| person.count_money());
    let end = town.turn();
    (0..count).for_each(|i| machines.kill(i));
    println!("turn {}: everything is switched off\n", end);

    let ledgers: Vec<_> =
        (0..count).map(|i| (format!("machine {}", i + 1), machines.home(i).join("ledger"))).collect();
    let mut problems = machines.problems.clone();
    let made = coins_in(&invitation.network, &ledgers);
    let mut claims = people.iter().filter_map(|person| {
        let key = person.key();
        let (owner, keys) = (key.pubkey(), ReceiverKeys::from_keypair(&key));
        let (open, secret) = person.says?;
        let coins = person.coins.iter().map(|(coin, amount)| (good(spelled::read_coin(coin)), *amount)).collect();
        Some(Claim { who: NAMES[person.i].to_string(), owner, keys, open, secret, coins })
    }).collect::<Vec<_>>();
    if claims.len() < people.len() {
        problems.push(format!("{} people couldn't get at their wallet at the end", people.len() - claims.len()));
    }
    // The keys that they only use at a market. One that the wallet says nothing about has to be empty.
    let with_market: Vec<_> = made.iter().filter(|coin| coin.look.is_some()).collect();
    for person in &people {
        let (key, secret) = (person.key(), person.says.map(|(_, secret)| secret));
        claims.extend(with_market.iter().filter_map(|coin| {
            let label = coin_finder::label(coin);
            let (_, amount, open) = person.traded.iter().find(|(other, _, _)| *other == label).cloned().unwrap_or_default();
            Some(Claim {
                who: format!("{} at the market of {}", NAMES[person.i], label),
                owner: market_key(&key, &coin.id).pubkey(),
                keys: ReceiverKeys::from_keypair(&key),
                open,
                secret: secret?,
                coins: vec![(coin.id, amount)],
            })
        }));
    }
    let proven = people.iter()
        .flat_map(|person| person.proven.iter().map(move |seal| (NAMES[person.i].to_string(), seal.clone())))
        .collect::<Vec<_>>();
    let network = &invitation.network;
    let counts = who_counts(network, &ledgers);
    let stakes_at = |turn: u64| -> Vec<u64> {
        let now = counts.iter().rev().find(|(from, _)| *from <= turn).map(|(_, voters)| voters);
        let of = |home: &Home| now.and_then(|voters| voters.get(&home.card().key)).cloned().unwrap_or(0);
        homes.iter().map(of).collect()
    };
    let sightings = machines.sightings.clone();
    let awake = plan.awake_with(end, stakes_at);
    let enough: u64 = awake.iter().map(|(from, to)| to + 1 - from).sum();
    let (looks, proofs) = (sightings.len(), proven.len());
    let coins: BTreeSet<&String> = people.iter().flat_map(|person| &person.coins).map(|(coin, _)| coin).collect();
    println!("people have {} kinds of coins that they made themselves\n", coins.len());
    let verdict = judge(&Evidence { network, ledgers, sightings, proven, claims, awake, patience: PATIENCE });
    for person in people.iter().filter(|person| person.i < town.owners && person.says.is_some()) {
        let there = verdict.stakes.get(&homes[voters + person.i].card().key).cloned().unwrap_or(0);
        if there != i128::from(person.stake) {
            problems.push(format!("the machine of {} has {} at stake in the ledger, and the wallet says {}",
                NAMES[person.i], there, person.stake));
        }
    }
    for (from, _) in counts.iter().filter(|(from, _)| *from <= end) {
        let stakes = stakes_at(*from);
        let say: Vec<String> = stakes.iter().enumerate().filter(|(_, stake)| **stake > 0)
            .map(|(i, stake)| format!("machine {} with {}", i + 1, threads(*stake))).collect();
        println!("from turn {} on, these have a say: {}", from, say.join(", "));
    }
    println!();
    let number_of = |key: &PublicKey| homes.iter().position(|home| home.card().key == *key).map_or(0, |i| i + 1);
    let lie = machines.read_lie();
    let liar = plan.liar.filter(|_| lie.is_some()).map(|(liar, _)| homes[liar].card().key);
    for one in &verdict.caught {
        println!("machine {} was caught. machine {} had the proof written down in turn {}. of the {} that it put up, \
            {} are still locked in the end", number_of(&one.liar), number_of(&one.by), one.turn,
            threads(STAKE as u64 * unit), threads(verdict.stakes.get(&one.liar).cloned().unwrap_or(0)));
        if Some(one.liar) != liar {
            problems.push(format!("machine {} was punished, and it told no lie", number_of(&one.liar)));
        }
    }
    match (plan.liar, lie) {
        (Some(_), None) => println!("the liar never got a chance to lie"),
        // Somebody has to be there to write it down.
        (Some(_), Some((turn, _, true))) if verdict.caught.is_empty() && turn + PATIENCE < end => {
            problems.push(format!("machine {} wrote turn {} twice, and got away with it", voters, turn));
        }
        _ => {}
    }
    for (from, version) in verdict.rules.iter().skip(1) {
        println!("the rules changed once while all of this went on: version {} counts from turn {} on", version, from);
    }
    let change = verdict.rules.get(1).map(|(from, _)| *from);
    for (i, since) in machines.too_old.iter().filter(|(_, since)| Some(*since) != change) {
        problems.push(format!("machine {} stopped for rules that count since turn {}, and the ledger says something \
            else", i + 1, since));
    }
    if rules_change && change.is_none() {
        println!("the rules never changed");
        // If the one that was forgotten has more than a quarter of the stake, that is right.
        let is_much = |stakes: Vec<u64>| {
            let forgotten = stakes.iter().zip(&plan.updates).filter(|(_, update)| update.is_none());
            forgotten.map(|(stake, _)| *stake).sum::<u64>() * 4 > stakes.iter().sum()
        };
        if !counts.iter().any(|(from, _)| is_much(stakes_at(*from))) {
            problems.push("the new rules never came, and enough machines knew them".to_string());
        }
    }

    println!("this is what people did:");
    for (what, count) in town.counts.lock().unwrap().iter() {
        println!("  {}: {}", what, count);
    }
    println!("machines were killed {} times, and the network was cut in two {} times. enough machines were there \
        in {} of {} turns", machines.kills, plan.splits.len(), enough, end + 1);
    println!("\nthe checker reads all {} ledgers. it also knows {} things that somebody had proof of, and what was \
        settled at {} moments:\n", count, proofs, looks);
    verdict.explain().iter().for_each(|line| println!("  {}", line));
    println!("\n{} things are written down up to turn {}, and {} of them are payments in secret", verdict.written,
        verdict.settled.unwrap_or(0), verdict.private);
    problems.iter().for_each(|problem| println!("this went wrong too: {}", problem));
    let ran_out = town.counts.lock().unwrap().get(RAN_OUT).cloned().unwrap_or(0);
    let is_good = verdict.is_good() && problems.is_empty() && ran_out == 0;
    println!("{}", match (is_good, ran_out) {
        (true, _) => "nothing went wrong in this run".to_string(),
        (false, 0) => "something went wrong in this run".to_string(),
        (false, count) => format!("something went wrong in this run, and {} {}", count, RAN_OUT),
    });
    is_good
}
