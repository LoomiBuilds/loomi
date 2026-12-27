//! The whole network at once, for as long as you like, and nobody knows what comes next:
//!
//!     cargo run --release --bin long-run                    with a number by chance
//!     cargo run --release --bin long-run <number>           what happened with this number
//!     cargo run --release --bin long-run <number> <turns>   for longer. a turn is half a second
//!
//! Five machines open a network, and made-up people use it. They ask for test money, pay in secret and in
//! the open, start machines of their own, put up a stake and take it back. Somebody makes a coin and a
//! program. Meanwhile machines and wallets are killed, messages get lost, the network is cut in two, the rules
//! change, and one machine tells two stories. All machines and wallets are the real programs, each a process of
//! its own with a folder of its own. At the end the `judge` reads what they left behind.
//!
//! Every choice comes from the number that is printed first, so the same number plans the same day again. What
//! can't be repeated is time: which message is lost, and how far a wallet got when it was killed. So a mistake
//! may need more than one try to show again. FoundationDB and TigerBeetle look for mistakes like this too, and
//! there even the time is made up, as far as I know.
//!
//! Killing a program isn't the same as losing power: what it gave to the system still gets to the disk. And all
//! of this is one computer, with bad lines that are made up.

extern crate bincode;
extern crate solana;

#[path = "machine.rs"]
mod machine_program;
#[path = "wallet.rs"]
mod wallet_program;

use bincode::serialize;
use solana::dice::Dice;
use solana::entry::{next_hash, Entry};
use solana::event::Event;
use solana::home::{Card, Home, Invitation};
use solana::judge::{judge, look_at, Claim, Evidence, Sighting, Told};
use solana::key_file;
use solana::machine::Message;
use solana::network_file::Network;
use solana::noise::Me;
use solana::one_time_address::ReceiverKeys;
use solana::program::Value;
use solana::program_book::ProgramId;
use solana::program_text::parse;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::spelled;
use solana::stamp::Stamps;
use solana::transaction::Transaction;
use solana::turn::Turn;
use solana::unsent::Unsent;
use solana::user_coin::CoinId;
use solana::wallet::Wallet;
use solana::weather::{Outside, Weather};
use solana::wire::Wire;
use solana::wish::LEAST_WORK;
use std::collections::{BTreeMap, HashSet};
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, File, OpenOptions};
use std::io::{copy, sink, stdin, Write};
use std::net::{SocketAddr, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, Instant};

const FOUNDERS: usize = 5;
/// The last of them lies one day.
const LIAR: usize = FOUNDERS - 1;
/// The first ones here get a machine of their own.
const PEOPLE: [&str; 6] = ["ann", "ben", "cat", "dan", "eve", "fay"];
const OWNERS: usize = 3;
const PASSWORD: &str = "seven quiet otters";

const TURN: Duration = Duration::from_millis(500);
const PERIOD: u64 = 30;
const MONEY: i64 = 1_000_000;
const STAKE: u64 = 20_000;
const PRICE: u64 = 2;
const REWARD: u64 = 100;
const GIFT: u64 = 5_000;
/// What one person puts up for a machine at most. It is little, so that the first machines are enough by themselves.
const MOST_STAKE: u64 = 3_000;

/// The rules change after about eight periods, and something should happen after that too.
const LEAST_TURNS: u64 = 400;

/// So long it may take until something is settled again, in turns, when enough machines are back.
const PATIENCE: u64 = 60;

/// A wallet that is still busy after this will never be done.
const TOO_LONG: Duration = Duration::from_secs(420);
const TICK: Duration = Duration::from_millis(100);

/// What a wallet may say when it can't do something. Everything else is a mistake.
const EXCUSES: [&str; 10] = [
    "doesn't answer",
    "none of the machines answers",
    "didn't show their",
    "no proof yet",
    "nothing came yet",
    "only has",
    "isn't enough for",
    "with the coins in here",
    "isn't more than the fee",
    "there are only",
];

fn main() {
    let words: Vec<OsString> = args_os().skip(1).collect();
    let first = words.first().and_then(|word| word.to_str()).unwrap_or("");
    match first {
        // Every process that this starts is this same program, with one of these words in front.
        "storm" if words.len() > 2 => {
            // It ends with the program that started it, whatever the reason. The one with the test money reads
            // its password first, and that is there from the start, so this leaves it more than enough time.
            let has_password = words.iter().any(|word| word == "tap");
            spawn(move || {
                sleep(Duration::from_secs(if has_password { 10 } else { 0 }));
                let _ = copy(&mut stdin(), &mut sink());
                exit(0);
            });
            let sky = good(Outside::new(Path::new(&words[1])));
            machine_program::run_under(&words[2..], Some(Arc::new(sky)));
        }
        "wallet" => wallet_program::run(&args().skip(2).collect::<Vec<_>>()),
        _ => {
            let numbers: Vec<Option<u64>> = args().skip(1).map(|word| word.parse().ok()).collect();
            if numbers.len() > 2 || numbers.iter().any(|number| number.is_none()) {
                println!("say long-run <number> <turns>, or leave both out");
                exit(2);
            }
            let random = KeyPair::new().pubkey();
            let by_chance = u64::from(random[0]) << 8 | u64::from(random[1]);
            let number = numbers.first().cloned().flatten().unwrap_or(by_chance);
            let turns = numbers.get(1).cloned().flatten().unwrap_or(LEAST_TURNS);
            exit(!Run::start(number, turns.max(LEAST_TURNS)).go() as i32);
        }
    }
}

fn good<T, E: Display>(result: ::std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>, what: &str) -> T {
    answer.unwrap_or_else(|| give_up(what))
}

/// This stops everything that is still running, because each child is dropped on the way.
fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    resume_unwind(Box::new(()))
}

/// A process that doesn't outlive this one.
struct Running(Child);

impl Running {
    /// This same program, with these words, and all that it says at the end of the file `screen`.
    fn start(folder: &Path, line: &str, screen: &Path) -> Self {
        let screen = good(OpenOptions::new().create(true).append(true).open(screen));
        let errors = good(screen.try_clone());
        let mut command = Command::new(good(current_exe()));
        command.args(line.split(' ')).current_dir(folder).stdin(Stdio::piped()).stdout(screen).stderr(errors);
        let mut child = good(command.spawn());
        // If it didn't ask, nobody reads this.
        let _ = child.stdin.as_mut().map(|input| writeln!(input, "{}", PASSWORD));
        Running(child)
    }

    /// None as long as it runs. Then, whether it did what it should.
    fn is_done(&mut self) -> Option<bool> {
        good(self.0.try_wait()).map(|status| status.success())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A machine, on or off.
struct Unit {
    name: String,
    /// Its folder, inside the one of the run.
    folder: String,
    /// Which machine it asks first when it is new.
    doors: usize,
    address: Option<SocketAddr>,
    process: Option<Running>,
    /// When to switch it on again.
    back_at: Option<u64>,
    /// Has it ever settled something?
    is_in: bool,
}

impl Unit {
    fn is_on(&self) -> bool {
        self.process.is_some()
    }
}

/// A wallet at work.
struct Job {
    process: Running,
    screen: PathBuf,
    started: Instant,
    /// Close the wallet then, however far it got.
    close_after: Option<Duration>,
    /// Its place in the list of what was paid.
    paid: Option<usize>,
    what: &'static str,
    /// What was left over from the last time when it started.
    left: Vec<Vec<u8>>,
}

struct Person {
    name: &'static str,
    dice: Dice,
    keys: ReceiverKeys,
    open: PublicKey,
    /// The folder of their machine, or the invitation.
    place: String,
    /// Their machine, if it is there already.
    unit: Option<usize>,
    joins_at: Option<u64>,
    next_at: u64,
    jobs: u64,
    paid: u64,
    has_money: bool,
    has_open: bool,
    staked: u64,
    job: Option<Job>,
}

/// Everything that was counted on the way.
#[derive(Default)]
struct Counts {
    done: BTreeMap<&'static str, usize>,
    excused: BTreeMap<&'static str, usize>,
    closed: usize,
    crashes: usize,
    storms: usize,
    cuts: usize,
}

struct Run {
    number: u64,
    turns: u64,
    began: Instant,
    folder: PathBuf,
    invitation: Invitation,
    units: Vec<Unit>,
    people: Vec<Person>,
    fate: Dice,
    next_fate: u64,
    weather: Weather,
    calm_at: Option<u64>,
    whole_at: Option<u64>,
    counts: Counts,
    told: Vec<Told>,
    proven: Vec<(String, Vec<u8>)>,
    sightings: Vec<Sighting>,
    looked: u64,
    /// The turns in which there were enough.
    awake: Vec<(u64, u64)>,
    lies_at: u64,
    liar: Option<JoinHandle<Option<u64>>>,
    /// The turn in which it lied.
    lied: Option<u64>,
    /// What this program itself saw go wrong.
    problems: Vec<String>,
}

fn is_free(port: u16) -> bool {
    UdpSocket::bind(("127.0.0.1", port)).is_ok()
}

impl Run {
    fn start(number: u64, turns: u64) -> Self {
        println!("this is run number {}, for {} turns. say long-run {} {} to plan the same day again.\n",
            number, turns, number, turns);
        let folder = temp_dir().join(format!("loomi-long-run-{}-{}", number, id()));
        good(create_dir(&folder));
        let first = 20_000 + ((id() * 8 + 7_000) % 10_000) as u16;
        let ports = (first..32_000).filter(|port| is_free(*port)).take(FOUNDERS);
        let homes: Vec<Home> = ports.enumerate().map(|(i, port)| {
            let address = SocketAddr::from(([127, 0, 0, 1], port));
            good(Home::create(&folder.join(format!("machine-{}", i + 1)), address))
        }).collect();
        let cards: Vec<Card> = homes.iter().map(|home| home.card().clone()).collect();
        let stakes = cards.iter().map(|card| (card.key, STAKE as i64)).collect();
        let bank = good(key_file::open_or_create_locked(&folder.join("bank-wallet"), PASSWORD));
        // It opens with the first version of the rules, and all of these programs know the second one.
        let network = Network::open_with_stakes(&bank, MONEY, &stakes, PRICE, PERIOD, REWARD);
        let invitation = good(Invitation::new(network, TURN, cards).with_gift(GIFT));
        good(invitation.write(&folder.join("invitation")));
        let units = homes.iter().enumerate().map(|(i, home)| {
            good(home.join(&invitation));
            let name = format!("machine-{}", i + 1);
            let tap = if i == 0 { " tap bank-wallet" } else { "" };
            Unit {
                line: format!("start {}{}", name, tap),
                name: format!("machine {}", i + 1),
                folder: name,
                address: Some(home.card().address),
                process: None,
                back_at: None,
                is_in: false,
            }
        }).collect();
        let people = PEOPLE.iter().enumerate().map(|(i, name)| {
            let mut dice = Dice::new(number, name);
            let path = folder.join(format!("{}-wallet", name));
            let key = good(key_file::open_or_create_locked(&path, PASSWORD));
            let is_owner = i < OWNERS;
            let joins_at = Some(dice.throw(15, turns / 3)).filter(|_| is_owner);
            Person {
                name,
                keys: ReceiverKeys::from_keypair(&key),
                open: key.pubkey(),
                place: if is_owner { format!("{}-machine", name) } else { "invitation".to_string() },
                unit: None,
                joins_at,
                next_at: dice.throw(4, 20),
                jobs: 0,
                paid: 0,
                has_money: false,
                has_open: false,
                staked: 0,
                job: None,
                dice,
            }
        }).collect();
        let mut fate = Dice::new(number, "fate");
        let lies_at = turns * fate.throw(35, 50) / 100;
        let weather = Weather { machines: invitation.addrs(), ..Weather::default() };
        let run = Run {
            number,
            turns,
            began: Instant::now(),
            next_fate: fate.throw(20, 40),
            folder,
            invitation,
            units,
            people,
            fate,
            weather,
            calm_at: None,
            whole_at: None,
            counts: Counts::default(),
            told: vec![],
            proven: vec![],
            sightings: vec![],
            looked: 0,
            awake: vec![],
            lies_at,
            liar: None,
            lied: None,
            problems: vec![],
        };
        run.blow();
        run
    }

    fn now(&self) -> u64 {
        self.invitation.clock().turn().unwrap_or(0)
    }

    fn say(&self, what: &str) {
        println!("turn {:>5}: {}", self.now(), what);
    }

    fn note_problem(&mut self, what: String) {
        self.say(&format!("this is wrong: {}", what));
        self.problems.push(what);
    }

    /// Let everyone know how the weather is.
    fn blow(&self) {
        good(self.weather.write(&self.folder.join("weather")));
    }

    fn screen(&self, unit: usize) -> PathBuf {
        self.folder.join(format!("{}.screen", self.units[unit].folder))
    }

    fn switch_on(&mut self, i: usize) {
        let unit = &self.units[i];
        // Once a machine is in a network, it finds its own way back.
        let line = if self.folder.join(&unit.folder).join("invitation").exists() {
            format!("start {}{}", unit.folder, if i == 0 { " tap bank-wallet" } else { "" })
        } else {
            let door = self.invitation.machines[unit.doors % LIAR].address;
            format!("join {} {} {}", unit.folder, door, spelled::network(&self.invitation.name()))
        };
        let line = format!("storm weather {}", line);
        let process = Running::start(&self.folder, &line, &self.screen(i));
        self.units[i].process = Some(process);
        self.units[i].back_at = None;
    }

    /// While this machine was off, something else took its port. Give it another one.
    fn move_away(&mut self, i: usize) {
        let to = found((14_000..19_000).find(|port| is_free(*port)), "there is no free port");
        let to = SocketAddr::from(([127, 0, 0, 1], to));
        let line = format!("storm weather move {} {}", self.units[i].folder, to);
        let mut mover = Running::start(&self.folder, &line, &self.screen(i));
        while mover.is_done().is_none() {
            sleep(TICK);
        }
        let old = self.units[i].address.take();
        self.weather.machines.retain(|address| Some(*address) != old);
        self.say(&format!("somebody else has the port of {}, so it moves to {}", self.units[i].name, to));
    }

    /// All of it, from the first turn to the verdict. Returns whether nothing went wrong.
    fn go(mut self) -> bool {
        (0..FOUNDERS).for_each(|i| self.switch_on(i));
        let maker = Maker::start(&self);
        while self.now() < self.turns {
            self.look_around();
            self.decide_fate();
            self.live(true);
            sleep(TICK);
        }
        self.come_to_rest();
        let (claim, proven) = maker.stop();
        self.proven.extend(proven);
        let mut claims = self.ask_everyone();
        claims.extend(claim);
        self.close(claims)
    }

    /// Look at what the machines are doing, and how much is settled.
    fn look_around(&mut self) {
        let now = self.now();
        for i in 0..self.units.len() {
            let ended = self.units[i].process.as_mut().and_then(|process| process.is_done());
            if ended.is_some() {
                self.units[i].process = None;
                let text = good(read_to_string(self.screen(i)));
                let last = text.lines().last().unwrap_or("").to_string();
                let name = self.units[i].name.clone();
                if last.contains("something else uses it") && i >= FOUNDERS {
                    self.move_away(i);
                } else if self.units[i].is_in || !last.contains("this didn't work: nobody answers") {
                    self.note_problem(format!("{} stopped by itself. the last thing it said: {}", name, last));
                }
                // Somebody who couldn't get in tries again a little later, at another machine.
                self.units[i].back_at = Some(now + 10);
                self.units[i].doors += 1;
            }
            if self.units[i].back_at.map_or(false, |turn| turn <= now) {
                self.switch_on(i);
            }
            // A new machine picks its own address.
            if self.units[i].address.is_none() {
                if let Ok(home) = Home::open(&self.folder.join(&self.units[i].folder)) {
                    let address = home.card().address;
                    self.units[i].address = Some(address);
                    self.weather.machines.push(address);
                    self.blow();
                }
            }
        }
        if now == self.looked {
            return;
        }
        self.looked = now;
        let is_honest = self.lied.is_none() && self.liar.is_none();
        for i in (0..self.units.len()).filter(|i| *i != LIAR || is_honest) {
            let ledger = self.folder.join(&self.units[i].folder).join("ledger");
            if let Some(seen) = look_at(&self.units[i].name, now, &ledger) {
                self.units[i].is_in = true;
                self.sightings.push(seen);
            }
        }
        if self.is_enough() {
            match self.awake.last_mut() {
                Some(last) if last.1 + 3 >= now => last.1 = now,
                _ => self.awake.push((now, now)),
            }
        }
        if now % 100 == 0 {
            let settled = self.sightings.iter().map(|seen| seen.turn).max().unwrap_or(0);
            let done: usize = self.counts.done.values().sum();
            self.say(&format!("settled up to turn {}. {} of {} machines are on, and wallets did {} things so far",
                settled, self.units.iter().filter(|unit| unit.is_on()).count(), self.units.len(), done));
        }
    }

    /// Are enough honest machines on that hear each other? Machines that came later don't count here, though
    /// their stake does, so there can be enough when this says no.
    fn is_enough(&self) -> bool {
        if self.weather.lost > 100 {
            return false;
        }
        let on = |is_cut: bool| {
            (0..FOUNDERS).filter(|i| {
                let unit = &self.units[*i];
                let is_there = unit.address.map_or(false, |address| self.weather.cut_off.contains(&address)) == is_cut;
                is_there && unit.is_on()
            }).count() as u64 * STAKE
        };
        let new: u64 = self.people.iter().map(|person| person.staked).sum();
        // The liar counts until the others wrote down that it lied, and settled that.
        let settled = self.sightings.iter().map(|seen| seen.turn).max().unwrap_or(0);
        let is_out = self.liar.is_none() && self.lied.map_or(false, |turn| settled > turn + 6 * PERIOD);
        let all = (FOUNDERS as u64 - is_out as u64) * STAKE + new;
        // Those who were off for long lost a little of it.
        on(true).max(on(false)) * 100 > all * 70
    }

    /// Something may go wrong now.
    fn decide_fate(&mut self) {
        let now = self.now();
        let is_calm = self.calm_at.map_or(false, |turn| turn <= now);
        if is_calm {
            self.calm_at = None;
            self.weather = Weather { delay: 0, shuffle: 0, lost: 0, ..self.weather.clone() };
        }
        let is_whole = self.whole_at.map_or(false, |turn| turn <= now);
        if is_whole {
            self.whole_at = None;
            self.weather.cut_off.clear();
            self.say("the two parts of the network can hear each other again");
        }
        if is_calm || is_whole {
            self.blow();
        }
        if self.lied.is_none() && self.liar.is_none() && now >= self.lies_at {
            self.units[LIAR].process = None;
            self.units[LIAR].back_at = None;
            self.say("machine 5 has a new owner, who wants to spend the same money twice");
            let home = good(Home::open(&self.folder.join(&self.units[LIAR].folder)));
            let sky = self.folder.join("weather");
            self.liar = Some(spawn(move || tell_two_stories(&home, &sky)));
        }
        if self.liar.as_ref().map_or(false, |thread| thread.is_finished()) {
            self.hear_the_liar();
        }
        if now < self.next_fate {
            return;
        }
        // The choices come first and the state of things later, so the same number always makes the same choices.
        let (kind, wait) = (self.fate.throw(1, 100), self.fate.throw(8, 35));
        self.next_fate += wait;
        match kind {
            1..=45 => {
                let one = self.fate.pick(FOUNDERS + OWNERS);
                let back = self.fate.throw(3, 40);
                self.crash(&[one], back);
            }
            46..=55 => {
                let count = self.fate.throw(2, 4);
                let some: Vec<usize> = (0..count).map(|_| self.fate.pick(FOUNDERS + OWNERS)).collect();
                let back = self.fate.throw(3, 40);
                self.crash(&some, back);
            }
            56..=60 => {
                let back = self.fate.throw(2, 10);
                self.crash(&(0..FOUNDERS + OWNERS).collect::<Vec<_>>(), back);
            }
            61..=80 => {
                self.weather.lost = self.fate.throw(10, 150);
                self.weather.delay = self.fate.throw(5, 60);
                self.weather.shuffle = self.fate.throw(0, 80);
                self.calm_at = Some(now + self.fate.throw(20, 60));
                self.counts.storms += 1;
                self.blow();
                self.say(&format!("the lines get bad. {} of 1,000 messages are lost, and the rest come late",
                    self.weather.lost));
            }
            81..=95 => {
                let count = self.fate.throw(1, 4);
                let some: HashSet<usize> = (0..count).map(|_| self.fate.pick(FOUNDERS + OWNERS)).collect();
                let last = self.fate.throw(10, 50);
                let some: Vec<usize> = some.into_iter().filter(|i| *i < self.units.len()).collect();
                if !some.is_empty() {
                    self.weather.cut_off = some.iter().filter_map(|i| self.units[*i].address).collect();
                    self.whole_at = Some(now + last);
                    self.counts.cuts += 1;
                    self.blow();
                    self.say(&format!("the network is cut in two. {} can't hear the others", self.names(&some)));
                }
            }
            _ => {}
        }
    }

    fn names(&self, some: &[usize]) -> String {
        some.iter().map(|i| &self.units[*i].name[..]).collect::<Vec<_>>().join(", ")
    }

    /// Kill these, without any warning.
    fn crash(&mut self, some: &[usize], back: u64) {
        let mut some: Vec<usize> = some.iter().cloned().filter(|i| *i < self.units.len()).collect();
        some.sort();
        some.dedup();
        some.retain(|i| self.units[*i].is_on());
        if some.is_empty() {
            return;
        }
        let back_at = self.now() + back;
        for i in &some {
            self.units[*i].process = None;
            self.units[*i].back_at = Some(back_at);
        }
        self.counts.crashes += some.len();
        self.say(&format!("killed: {}. back in {} turns", self.names(&some), back));
    }

    fn hear_the_liar(&mut self) {
        let answer = self.liar.take().and_then(|thread| thread.join().ok());
        match answer {
            Some(Some(turn)) => {
                self.lied = Some(turn);
                self.say(&format!("machine 5 wrote turn {} twice, and the proof of that is in the ledger. it \
                    stays off", turn));
            }
            Some(None) => {
                self.lied = Some(self.now());
                self.note_problem("machine 5 lied, and nobody showed the proof".to_string());
            }
            None => {
                self.lied = Some(self.now());
                self.note_problem("the liar's own program broke".to_string());
            }
        }
    }

    /// Everybody goes on with what they are doing.
    fn live(&mut self, is_open: bool) {
        let now = self.now();
        for i in 0..self.people.len() {
            if self.people[i].joins_at.map_or(false, |turn| turn <= now) {
                self.join(i);
            }
            if self.people[i].job.is_some() {
                self.look_after(i);
            } else if is_open && self.people[i].next_at <= now
                && (i >= OWNERS || self.people[i].unit.map_or(false, |unit| self.units[unit].is_in))
            {
                self.act(i);
            }
        }
    }

    /// This one starts a machine of their own, and knows only one address.
    fn join(&mut self, i: usize) {
        let person = &mut self.people[i];
        person.joins_at = None;
        let door = self.invitation.machines[person.dice.pick(FOUNDERS - 1)].address;
        let folder = person.place.clone();
        let line = format!("join {} {} {}", folder, door, spelled::network(&self.invitation.name()));
        person.unit = Some(self.units.len());
        let name = format!("{}'s machine", person.name);
        self.units.push(Unit {
            name: name.clone(), folder, line, address: None, process: None, back_at: None, is_in: false,
        });
        self.switch_on(self.units.len() - 1);
        self.say(&format!("{} joins, and knows only the address {}", name, door));
    }

    fn act(&mut self, i: usize) {
        let count = self.people.len();
        let person = &mut self.people[i];
        let wallet = format!("{}-wallet {}", person.name, person.place);
        let (kind, other) = (person.dice.throw(1, 100), person.dice.pick(count - 1));
        let to = if other >= i { other + 1 } else { other };
        let (amount, closes) = (person.dice.throw(20, 600), person.dice.happens(20));
        let close_after = Some(Duration::from_millis(person.dice.throw(200, 6_000))).filter(|_| closes);
        // Everyone's payments have amounts that nobody else uses, so each one can be found again.
        let paid = 101 + i as u64 + 10 * person.paid;
        let has_machine = person.unit.is_some();
        let mut pays = false;
        let (what, line) = match kind {
            _ if !person.has_money => ("ask", format!("ask {}", wallet)),
            41..=50 if person.has_open => {
                pays = true;
                ("pay in the open", format!("pay-openly {} {} {}", wallet, "OPEN", paid))
            }
            51..=62 => ("unhide", format!("unhide {} {}", wallet, amount + 300)),
            63..=72 if person.has_open => ("hide", format!("hide {} {}", wallet, amount / 2)),
            73..=78 => ("look", format!("show {}", wallet)),
            79..=83 => ("ask", format!("ask {}", wallet)),
            84..=91 if has_machine && person.staked + 1_000 <= MOST_STAKE => {
                person.staked += 1_000;
                ("put up a stake", format!("stake {} 1000", wallet))
            }
            92..=95 if has_machine && person.staked > 0 => ("take stake back", format!("unstake {} 400", wallet)),
            96..=100 if has_machine => ("collect", format!("collect {}", wallet)),
            _ => {
                pays = true;
                ("pay in secret", format!("pay {} {} {}", wallet, "HIDDEN", paid))
            }
        };
        if pays {
            person.paid += 1;
        }
        let line = line.replace("OPEN", &spelled::open(&self.people[to].open))
            .replace("HIDDEN", &spelled::hidden(&self.people[to].keys.address()));
        let paid = Some(self.told.len()).filter(|_| pays);
        if pays {
            let (from, to) = (self.people[i].name.to_string(), self.people[to].name.to_string());
            self.told.push(Told { from, to, tokens: 101 + i as u64 + 10 * (self.people[i].paid - 1), is_sure: false });
        }
        self.use_wallet(i, what, &line, close_after, paid);
    }

    fn use_wallet(&mut self, i: usize, what: &'static str, line: &str, close: Option<Duration>, paid: Option<usize>) {
        let name = self.people[i].name;
        let wallet = self.folder.join(format!("{}-wallet", name));
        let left = good(Unsent::next_to(&wallet).read(&self.invitation.network.seed, PASSWORD));
        let left = left.unwrap_or_default().iter().map(|event| event.seal()).collect();
        self.people[i].jobs += 1;
        let screen = self.folder.join(format!("{}-{}.screen", name, self.people[i].jobs));
        good(File::create(&screen).and_then(|mut file| writeln!(file, "turn {}: {}", self.now(), line)));
        let process = Running::start(&self.folder, &format!("wallet {}", line), &screen);
        self.people[i].job =
            Some(Job { process, screen, started: Instant::now(), close_after: close, paid, what, left });
    }

    /// Is this one's wallet done?
    fn look_after(&mut self, i: usize) {
        let mut job = match self.people[i].job.take() {
            Some(job) => job,
            None => return,
        };
        let name = self.people[i].name;
        let done = job.process.is_done();
        let time = job.started.elapsed();
        if done.is_none() && job.close_after.map_or(true, |limit| time < limit) {
            if time < TOO_LONG {
                self.people[i].job = Some(job);
                return;
            }
            self.note_problem(format!("the wallet of {} never came back from: {}", name, job.what));
        }
        let text = good(read_to_string(&job.screen));
        if text.contains("that is settled now.") {
            self.proven.extend(job.left.iter().map(|seal| (name.to_string(), seal.clone())));
        }
        let wait = self.people[i].dice.throw(1, 9);
        self.people[i].next_at = self.now() + wait;
        match done {
            None => self.counts.closed += 1,
            Some(true) => {
                *self.counts.done.entry(job.what).or_insert(0) += 1;
                if let Some(paid) = job.paid {
                    self.told[paid].is_sure = true;
                }
                let person = &mut self.people[i];
                person.has_money |= job.what == "ask";
                person.has_open |= job.what == "unhide";
            }
            Some(false) => match EXCUSES.iter().find(|excuse| text.contains(**excuse)) {
                Some(excuse) => {
                    *self.counts.excused.entry(excuse).or_insert(0) += 1;
                    if ["only has", "isn't enough for"].contains(excuse) {
                        let is_open = text.contains("in the open, and") || text.contains("in the open\n");
                        let person = &mut self.people[i];
                        if is_open { person.has_open = false } else { person.has_money = false }
                    }
                }
                None => {
                    let last = text.lines().last().unwrap_or("").to_string();
                    self.note_problem(format!("the wallet of {} can't {}: {}", name, job.what, last));
                }
            },
        }
    }

    /// No more trouble, and nobody starts anything new. Wait until everything is settled or can't happen any more.
    fn come_to_rest(&mut self) {
        self.say("the lines are good from now on, and every machine is switched on again");
        self.weather = Weather { machines: self.weather.machines.clone(), ..Weather::default() };
        self.blow();
        let now = self.now();
        for i in 0..self.units.len() {
            if !self.units[i].is_on() && (i != LIAR || self.liar.is_none() && self.lied.is_none()) {
                self.units[i].back_at = Some(now);
            }
        }
        let start = Instant::now();
        // A wish or a payment can be written down for two periods at most.
        let mut last = now;
        while self.now() < last + 2 * PERIOD + 10 {
            if self.liar.as_ref().map_or(false, |thread| thread.is_finished()) {
                self.hear_the_liar();
            }
            self.look_around();
            self.live(false);
            if self.liar.is_some() || self.people.iter().any(|person| person.job.is_some()) {
                last = self.now();
            }
            if start.elapsed() > TOO_LONG * 2 {
                self.note_problem("it didn't come to rest".to_string());
                return;
            }
            sleep(TICK);
        }
    }

    /// Ask every wallet what it has. This also sends again what was left over.
    fn ask_everyone(&mut self) -> Vec<Claim> {
        let mut claims = vec![];
        for i in 0..self.people.len() {
            let name = self.people[i].name;
            let line = format!("show {}-wallet {}", name, self.people[i].place);
            let answer = (0..5).find_map(|_| {
                self.use_wallet(i, "look", &line, None, None);
                let screen = self.people[i].job.as_ref().map(|job| job.screen.clone())?;
                while self.people[i].job.is_some() {
                    self.look_around();
                    self.look_after(i);
                    sleep(TICK);
                }
                let text = good(read_to_string(&screen));
                let read = |start: &str| {
                    text.lines().filter_map(|line| line.strip_prefix(start)?.trim().parse::<u64>().ok()).next()
                };
                Some((read("in the open: ")?, read("in secret: ")?))
            });
            let key = good(key_file::open_locked(&self.folder.join(format!("{}-wallet", name)), PASSWORD));
            let (owner, keys) = (key.pubkey(), ReceiverKeys::from_keypair(&key));
            match answer {
                Some((open, secret)) => claims.push(Claim { who: name.to_string(), owner, keys, open, secret }),
                None => self.note_problem(format!("the wallet of {} doesn't say what is in it", name)),
            }
        }
        claims
    }

    /// Switch everything off, and let the checker have it.
    fn close(mut self, claims: Vec<Claim>) -> bool {
        let now = self.now();
        for i in (0..self.units.len()).filter(|i| *i != LIAR) {
            let name = self.units[i].name.clone();
            let turn = self.sightings.iter().rev().find(|seen| seen.who == name).map_or(0, |seen| seen.turn);
            if turn + PATIENCE < now {
                self.note_problem(format!("it is turn {}, and {} only got to turn {}", now, name, turn));
            }
        }
        self.units.iter_mut().for_each(|unit| unit.process = None);
        let mut notes = vec![];
        for i in 0..self.units.len() {
            let text = good(read_to_string(self.screen(i)));
            let broke = text.lines().find(|line| line.contains("panicked"));
            notes.extend(broke.map(|line| format!("{} broke: {}", self.units[i].name, line)));
        }
        notes.into_iter().for_each(|note| self.note_problem(note));

        let honest = || (0..self.units.len()).filter(|i| *i != LIAR);
        println!("\neverything is off. the checker reads the ledgers of {} machines, and doesn't believe any of \
            them:\n", honest().count());
        let ledgers: Vec<(String, PathBuf)> = honest().map(|i| {
            (self.units[i].name.clone(), self.folder.join(&self.units[i].folder).join("ledger"))
        }).collect();
        let evidence = Evidence {
            network: &self.invitation.network,
            ledgers,
            sightings: self.sightings.clone(),
            proven: self.proven.clone(),
            claims,
            told: self.told.clone(),
            awake: self.awake.clone(),
            patience: PATIENCE,
        };
        let verdict = judge(&evidence);
        verdict.explain().iter().for_each(|line| println!("  {}", line));

        let text = good(read_to_string(self.screen(0)));
        let change = text.lines().find(|line| line.starts_with("version 2 of the rules starts"));
        match change {
            Some(line) => println!("\nthe rules changed once: {}", line),
            None => self.note_problem("the new rules never started".to_string()),
        }
        let counts = &self.counts;
        let list = |counts: &BTreeMap<&str, usize>| {
            counts.iter().map(|(what, count)| format!("{} {}", what, count)).collect::<Vec<_>>().join(", ")
        };
        let sure = self.told.iter().filter(|told| told.is_sure).count();
        println!("what wallets did: {}.", list(&counts.done));
        println!("what they couldn't do, and why: {}.", list(&counts.excused));
        println!("payments between people: {}, and {} more where the wallet was closed or got no proof.", sure,
            self.told.len() - sure);
        println!("there were enough machines in {} turns.",
            self.awake.iter().map(|(from, to)| to - from + 1).sum::<u64>());
        let problems = self.problems.len() + verdict.problems.len();
        println!("\nrun {}: {} turns, {} seconds, {} things written, {} private payments, {} crashes, {} wallets closed \
            halfway, {} storms, {} splits, {} problems", self.number, now, self.began.elapsed().as_secs(),
            verdict.written, verdict.private, counts.crashes, counts.closed, counts.storms, counts.cuts, problems);
        if problems > 0 {
            self.problems.iter().for_each(|problem| println!("  {}", problem));
            println!("everything they left behind is in {}", self.folder.display());
        } else {
            let _ = remove_dir_all(&self.folder);
        }
        problems == 0
    }
}

/// Somebody who makes a coin and a program, and uses both. The `wallet` program can't do that, so this uses
/// the same wallet from inside.
struct Maker {
    is_over: Arc<AtomicBool>,
    thread: JoinHandle<(Option<Claim>, Vec<(String, Vec<u8>)>)>,
}

/// Anyone can put money into this box, and only its owner gets it out.
const BOX: &str = "
    input 0  1  equal  jump-if out
    0  paid  less  require
    jump done
    out:
    caller  OWNER  equal  require
    caller  input 1  pay
    done:
";

impl Maker {
    fn start(run: &Run) -> Self {
        let is_over = Arc::new(AtomicBool::new(false));
        let (own, invitation) = (is_over.clone(), run.invitation.clone());
        let friends = run.people.iter().map(|person| person.open).collect();
        let dice = Dice::new(run.number, "maker");
        Maker { is_over, thread: spawn(move || make(&invitation, friends, dice, &own)) }
    }

    /// What the maker has at the end, and what there was proof of.
    fn stop(self) -> (Option<Claim>, Vec<(String, Vec<u8>)>) {
        self.is_over.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_else(|_| give_up("the maker's program broke"))
    }
}

fn make(
    invitation: &Invitation,
    friends: Vec<PublicKey>,
    mut dice: Dice,
    is_over: &AtomicBool,
) -> (Option<Claim>, Vec<(String, Vec<u8>)>) {
    let who = "the maker".to_string();
    let (key, network, card) = (KeyPair::new(), &invitation.network, invitation.machines[1].clone());
    let (owner, keys) = (key.pubkey(), ReceiverKeys::from_keypair(&key));
    let mut wallet = good(Wallet::new(key, network.seed, network.stakes(), &[card.address]));
    wallet.lock(&found(network.opening.last(), "there is no opening").id, &[card]);
    wallet.only_sign();
    wallet.learn(network);
    let patience = Duration::from_secs(20);
    while wallet.hand_to_one(patience).is_none() && !is_over.load(Ordering::Relaxed) {}
    let (mut proven, mut coin, mut program): (Vec<_>, Option<CoinId>, Option<ProgramId>) = (vec![], None, None);
    let mut in_box = 0;
    let look = |wallet: &Wallet| wallet.everything(&network.opening, network.hashes_per_turn, patience);
    while !is_over.load(Ordering::Relaxed) {
        sleep(Duration::from_millis(dice.throw(500, 5_000)));
        wallet.it_is(invitation.clock().turn().unwrap_or(0));
        let (secret, open) = match look(&wallet) {
            Some(answer) => answer,
            // Machine 2 is off just now.
            None => continue,
        };
        let (friend, amount, kind) = (friends[dice.pick(friends.len())], dice.throw(1, 50), dice.throw(1, 3));
        let mut takes = 0;
        let event = if open < 200 && secret.total() < 1_100 {
            wallet.ask(&wallet.wish(GIFT, LEAST_WORK));
            sleep(Duration::from_secs(5));
            continue;
        } else if open < 200 {
            wallet.unhide(&secret, owner, 1_000)
        } else if coin.is_none() {
            Some(wallet.make_coin(1_000_000))
        } else if program.is_none() {
            let name: String = owner.iter().map(|byte| format!("{:02x}", byte)).collect();
            let code = parse(&BOX.replace("OWNER", &name));
            Some(wallet.publish(code.unwrap_or_else(|_| give_up("the maker can't write programs"))))
        } else {
            match (kind, coin, program) {
                (1, Some(coin), _) => Some(wallet.send_coin(coin, friend, amount)),
                (2, _, Some(program)) if in_box >= amount as i64 => {
                    takes = amount as i64;
                    Some(wallet.call(program, 0, vec![Value::Number(1), Value::Number(takes)]))
                }
                (_, _, Some(program)) => {
                    takes = -(amount as i64);
                    Some(wallet.call(program, amount as i64, vec![Value::Number(0)]))
                }
                _ => None,
            }
        };
        let event = match event {
            Some(event) => event,
            None => continue,
        };
        wallet.hand_in(&event);
        if wallet.prove(&event, patience).is_none() {
            continue;
        }
        proven.push((who.clone(), event.seal()));
        if let Event::Transaction(ref tr) = event {
            if coin.is_none() {
                coin = Some(tr.sig);
            } else if program.is_none() {
                program = Some(tr.sig);
            }
        }
        in_box -= takes;
    }
    let last = (0..5).find_map(|_| look(&wallet));
    let claim = last.map(|(purse, open)| Claim { who, owner, keys, open: open.max(0) as u64, secret: purse.total() });
    (claim, proven)
}

/// Machine 5 is a good machine until just before its turn. Then it writes that turn twice, with the same money
/// for two people, and tells each half of the others something else. Returns the turn, when the proof of it is
/// in the ledger. None if that never happened.
fn tell_two_stories(home: &Home, weather: &Path) -> Option<u64> {
    let (key, invitation) = (good(home.key()), good(home.invitation()));
    let (network, clock) = (&invitation.network, invitation.clock());
    let stamps = Stamps::with_period(&network.seed, &network.stakes(), PERIOD);
    let mut told = None;
    for _ in 0..8 {
        let sky = good(Outside::new(weather));
        let node = good(home.start_under(false, None, Some(Arc::new(sky)), |_| {}));
        let start = Instant::now();
        let mut theft = None;
        while theft.is_none() && start.elapsed() < Duration::from_secs(120) {
            sleep(TURN);
            let now = clock.turn().unwrap_or(0);
            let is_known = node.look(|machine| {
                machine.history().iter().flat_map(|entry| &entry.events).any(|event| match *event {
                    Event::Caught { ref stories, .. } => stories.liar() == key.pubkey(),
                    _ => false,
                })
            });
            if is_known {
                node.stop();
                return told;
            }
            // It needs to know the newest turns, and it gives the others time to show the proof.
            if start.elapsed() > Duration::from_secs(15) {
                theft = node.look(|machine| {
                    let is_there = machine.history().len() as u64 + 3 > now;
                    (now + 3..now + 60).find(|turn| is_there && machine.leader(*turn) == key.pubkey())
                });
            }
        }
        let theft = match theft {
            Some(theft) => theft,
            None => {
                node.stop();
                continue;
            }
        };
        while clock.turn().unwrap_or(0) < theft - 1 {
            sleep(Duration::from_millis(5));
        }
        sleep(TURN / 2);
        let machine = node.stop();
        let stories: Vec<Turn> = (0..2).map(|_| {
            let to = KeyPair::new().pubkey();
            let loot = vec![Event::Transaction(Transaction::new(&key, to, 3, stamps.make(theft)))];
            write_turn(machine.history(), &key, theft, network.hashes_per_turn, loot)
        }).collect();
        drop(machine);
        while clock.turn().unwrap_or(0) < theft {
            sleep(Duration::from_millis(2));
        }
        let socket = good(UdpSocket::bind(home.card().address));
        good(socket.set_read_timeout(Some(Duration::from_millis(5))));
        let wire = Wire::locked(socket, Me::new(&key, &network.opening[1].id));
        let others: Vec<&Card> = invitation.machines.iter().filter(|card| card.key != key.pubkey()).collect();
        for (turn, half) in stories.iter().zip(others.chunks(2)) {
            for piece in turn.cut(&key).unwrap_or_default() {
                let bytes = serialize(&Message::Piece(piece)).unwrap();
                half.iter().for_each(|card| drop(wire.send(&bytes, card.address, Some(card.key))));
            }
        }
        // The line has to be there before the letters go out, and that takes an answer.
        let (start, mut buffer) = (Instant::now(), vec![0; 65_536]);
        while start.elapsed() < Duration::from_millis(1_500) {
            let _ = wire.receive(&mut buffer);
        }
        told = Some(theft);
    }
    None
}

/// A turn that follows this history, with empty ones in between for those that are missing.
fn write_turn(history: &[Entry], key: &KeyPair, number: u64, num_hashes: u64, events: Vec<Event>) -> Turn {
    let after = history[history.len() - 1].id;
    let (mut last, mut entries) = (after, vec![]);
    let missing = (number + 2).saturating_sub(history.len() as u64);
    for i in 0..missing + 1 {
        let events = if i == missing { events.clone() } else { vec![] };
        last = next_hash(&last, num_hashes, &events);
        entries.push(Entry { num_hashes, id: last, events });
    }
    Turn::new(key, number, after, entries)
}
