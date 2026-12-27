//! Seven people pay a baker in secret, each from a machine of their own. An eighth machine is a spy,
//! which notes who it hears each payment from first and guesses who paid. First payments travel the
//! old way, and then quietly, see `quiet`. Run it with `cargo run --bin spy-demo`. It takes a minute
//! or two, and makes new keys each time.
//!
//! The machines and the wallets are the real programs, each a process of its own. They are built
//! into this one, so that it can start them with nothing else around. The spy is a full member of
//! the network that votes and passes things on like everyone else. It only also takes notes. It
//! never looks into the ledger for its guesses, because that doesn't say who paid either.
//!
//! The demo has everybody's keys, so it knows who really paid, and counts how often the spy is right.

extern crate bincode;
extern crate solana;

#[path = "machine.rs"]
mod machine_program;
#[path = "wallet.rs"]
mod wallet_program;

use bincode::{deserialize, serialize};
use solana::coin_note::CoinNote;
use solana::event::Event;
use solana::hash::{hash, Hash};
use solana::hidden_deposit::HiddenDeposit;
use solana::home::Invitation;
use solana::key_file;
use solana::machine::{Machine, Message};
use solana::node::Clock;
use solana::one_time_address::ReceiverKeys;
use solana::signature::{KeyPair, KeyPairUtil};
use solana::spelled;
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use solana::wire::Wire;
use std::collections::{HashMap, HashSet};
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, remove_dir_all};
use std::io::{copy, sink, stdin, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{spawn, JoinHandle};
use std::time::Duration;

const NAMES: [&str; 7] = ["ann", "ben", "cat", "dan", "eve", "fay", "gus"];
const PEOPLE: usize = 7;
const PASSWORD: &str = "seven quiet otters";

/// How often each of them pays, each way.
const ROUNDS: usize = 6;
const PRICE: u64 = 3;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

fn main() {
    // Every process that this starts is this same program, with one of these words in front.
    match args().nth(1).as_ref().map(|word| &word[..]) {
        Some("machine") => {
            let rest: Vec<OsString> = args_os().skip(2).collect();
            if rest.first().map_or(false, |word| word == "start") {
                // This ends when the demo does, whatever the reason. So no machine is left behind.
                spawn(|| {
                    let _ = copy(&mut stdin(), &mut sink());
                    exit(0);
                });
            }
            machine_program::run(&rest);
        }
        Some("wallet") => wallet_program::run(&args().skip(2).collect::<Vec<_>>()),
        _ => {
            let folder = temp_dir().join(format!("loomi-spy-{}", id()));
            good(create_dir(&folder));
            show(&folder);
            good(remove_dir_all(&folder));
        }
    }
}

// The spy.

/// How the spy first heard of a payment.
#[derive(Clone, Copy)]
struct Heard {
    /// Whose machine said it.
    from: usize,
    is_quiet: bool,
}

/// By `Event::seal`.
type Notes = Arc<Mutex<HashMap<Vec<u8>, Heard>>>;

struct Spy {
    machine: Machine,
    wire: Wire,
    /// The machines of the others, in the same order as `NAMES`.
    others: Vec<SocketAddr>,
    clock: Clock,
    notes: Notes,
}

impl Spy {
    fn note(&self, message: &Message, from: usize) {
        let (events, is_quiet) = match *message {
            Message::Quiet(ref event) => (vec![event], true),
            Message::Event(ref event) => (vec![event], false),
            Message::Events(ref events) => (events.iter().collect(), false),
            _ => return,
        };
        let mut notes = self.notes.lock().unwrap();
        for event in events {
            notes.entry(event.seal()).or_insert(Heard { from, is_quiet });
        }
    }

    fn tell(&self, message: &Message, receivers: &[SocketAddr]) {
        let bytes = serialize(message).unwrap();
        for receiver in receivers {
            // The other one may be switched off.
            let _ = self.wire.send(&bytes, *receiver, None);
        }
    }

    /// Send what the machine has to say. `one` is who gets what is only for one.
    fn say(&self, messages: Vec<Message>, one: SocketAddr) {
        for message in Message::pack(messages) {
            match message {
                Message::Quiet(_) | Message::Ask(_) => self.tell(&message, &[one]),
                _ => self.tell(&message, &self.others),
            }
        }
    }

    /// Be a machine like any other, and take notes. It doesn't answer wallets.
    fn run(mut self, is_over: &AtomicBool) {
        let (mut buffer, mut last_turn) = (vec![0; 65_536], None);
        let next = self.others[random_below(PEOPLE)];
        while !is_over.load(Ordering::Relaxed) {
            let now = self.clock.turn().unwrap_or(0);
            if last_turn != Some(now) {
                last_turn = Some(now);
                let said = self.machine.take_turn(now);
                let someone = self.others[now as usize % PEOPLE];
                self.say(said, someone);
            }
            // It is one of the machines, so what they say to it is locked for it, and not against it.
            let (bytes, sender, _) = match self.wire.receive(&mut buffer) {
                Ok(received) => received,
                Err(_) => continue,
            };
            let from = self.others.iter().position(|other| *other == sender);
            let (from, message) = match (from, deserialize(&bytes)) {
                (Some(from), Ok(message)) => (from, message),
                _ => continue,
            };
            self.note(&message, from);
            let is_question = match message {
                Message::Ask(_) => true,
                _ => false,
            };
            let answers = self.machine.receive(message, now);
            if is_question {
                answers.iter().for_each(|answer| self.tell(answer, &[sender]));
            } else {
                self.say(answers, next);
            }
        }
    }
}

/// The best guess that the spy has, once it heard everything in a round.
///
/// Whoever hands it a payment quietly may be the one who paid, and nobody is more likely. But
/// whoever says it aloud is hardly ever the first when payments go quietly, so then it has to be
/// somebody else. And all of one person's payments go the same way for a while. So if it isn't one
/// that hands things to the spy, it is one of the others. Among those all are as likely.
fn guess(seal: &[u8], heard: Heard, hands_to_spy: &HashSet<usize>, is_quiet_way: bool) -> usize {
    if heard.is_quiet || !is_quiet_way {
        return heard.from;
    }
    let others = (0..PEOPLE).filter(|i| *i != heard.from && !hands_to_spy.contains(i));
    let mut others: Vec<usize> = others.collect();
    if others.is_empty() {
        others = (0..PEOPLE).filter(|i| *i != heard.from).collect();
    }
    others[hash(seal)[0] as usize % others.len()]
}

/// A new key is random, and it is used for nothing else.
fn random_hash() -> Hash {
    hash(&KeyPair::new().pubkey())
}

fn random_below(end: usize) -> usize {
    let bytes = random_hash();
    (bytes[0] as usize + 256 * bytes[1] as usize) % end
}

// The demo.

struct Demo {
    folder: PathBuf,
    invitation: Invitation,
    machines: Vec<Child>,
    people: Vec<ReceiverKeys>,
    /// Where they pay the baker.
    baker: String,
    notes: Notes,
    /// Payments from the rounds before.
    known: HashSet<Vec<u8>>,
}

/// This program, to be the `machine` or the `wallet` with these words. All names are of files in the
/// demo's folder.
fn program(folder: &Path, line: &str) -> Command {
    let mut command = Command::new(good(current_exe()));
    command.args(line.split(' ')).current_dir(folder);
    command
}

/// Start it, and hand it the password in case it asks.
fn start_with_password(folder: &Path, line: &str) -> Child {
    let mut command = program(folder, line);
    let mut child = good(command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
    // It may not have asked, and then nobody reads this.
    let _ = writeln!(child.stdin.take().expect("it was asked for"), "{}", PASSWORD);
    child
}

/// Wait for one that ends by itself, and return what it printed.
fn finish(child: Child, line: &str) -> String {
    let done = good(child.wait_with_output());
    if !done.status.success() {
        give_up(&format!("this didn't work: {}", line));
    }
    good(String::from_utf8(done.stdout))
}

fn run(folder: &Path, line: &str) -> String {
    finish(start_with_password(folder, line), line)
}

fn word<'a>(text: &'a str, start: &str) -> &'a str {
    let word = text.split_whitespace().find(|word| word.starts_with(start));
    word.unwrap_or_else(|| give_up("an address is missing"))
}

impl Demo {
    fn start_all(&mut self, how: &str) {
        for name in &NAMES {
            let mut command = program(&self.folder, &format!("machine start {}{}", name, how));
            command.stdin(Stdio::piped()).stdout(Stdio::null());
            self.machines.push(good(command.spawn()));
        }
        // They are ready when they can show a turn that is settled.
        for addr in self.invitation.addrs().into_iter().take(PEOPLE) {
            let visitor = good(Visitor::new(self.invitation.network.stakes(), &[addr]));
            found(visitor.pick_one(PATIENCE));
        }
    }

    fn kill_all(&mut self) {
        self.machines.iter_mut().for_each(|machine| good(machine.kill()));
        for mut machine in self.machines.drain(..) {
            good(machine.wait());
        }
    }

    /// The payments that came into the ledger since the last time, and who made each. Only somebody
    /// with everyone's keys can tell: the change went back to the one who paid.
    fn new_payments(&mut self) -> Vec<(usize, Vec<u8>)> {
        let network = &self.invitation.network;
        let addrs = &self.invitation.addrs()[..PEOPLE];
        let visitor = good(Visitor::new(network.stakes(), addrs));
        let history = visitor.whole_history(&network.opening, network.hashes_per_turn, PATIENCE);
        let mut found_now = vec![];
        for event in found(history).into_iter().flat_map(|entry| entry.events) {
            if let Event::RingPayment { ref payment, .. } = event {
                if self.known.insert(event.seal()) {
                    let is_payer = |keys: &ReceiverKeys| !payment.hidden.coins_for(keys).is_empty();
                    let payer = self.people.iter().position(is_payer);
                    found_now.push((found(payer), event.seal()));
                }
            }
        }
        found_now.sort();
        found_now
    }

    /// Everybody pays the baker at the same time. Returns how often the spy is right, and
    /// how often it would be if it always named the one it heard first.
    fn round(&mut self, is_quiet_way: bool, is_shown: bool) -> (usize, usize) {
        let lines: Vec<String> = NAMES.iter()
            .map(|name| format!("wallet pay {}-wallet {} {} {}", name, name, self.baker, PRICE))
            .collect();
        let wallets: Vec<Child> =
            lines.iter().map(|line| start_with_password(&self.folder, line)).collect();
        for (wallet, line) in wallets.into_iter().zip(&lines) {
            finish(wallet, line);
        }

        let payments = self.new_payments();
        let payers: Vec<usize> = payments.iter().map(|(payer, _)| *payer).collect();
        if payers != (0..PEOPLE).collect::<Vec<_>>() {
            give_up("not everybody's payment is in the ledger once");
        }
        let notes = self.notes.lock().unwrap();
        let heard: Vec<_> = payments.iter().map(|(_, seal)| notes.get(seal).cloned()).collect();
        let quiet = heard.iter().flat_map(|heard| heard).filter(|heard| heard.is_quiet);
        let hands_to_spy: HashSet<usize> = quiet.map(|heard| heard.from).collect();
        let (mut right, mut simple) = (0, 0);
        for ((payer, seal), heard) in payments.iter().zip(heard) {
            let guessed = heard.map(|heard| guess(seal, heard, &hands_to_spy, is_quiet_way));
            right += (guessed == Some(*payer)) as usize;
            simple += (heard.map(|heard| heard.from) == Some(*payer)) as usize;
            if is_shown {
                let what = match (heard, guessed) {
                    (Some(heard), Some(guessed)) => format!(
                        "the spy heard it first from {}{}. it says: {}. {}",
                        NAMES[heard.from],
                        if heard.is_quiet { ", quietly" } else { ", who told everyone" },
                        NAMES[guessed],
                        if guessed == *payer { "right" } else { "wrong" }
                    ),
                    _ => "the spy never heard it before it was in the ledger".to_string(),
                };
                println!("  {} paid. {}", NAMES[*payer], what);
            }
        }
        (right, simple)
    }
}

fn good<T, E: Display>(result: ::std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up("this took too long, or something is missing"))
}

fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    exit(1);
}

/// The same part of the ports as in `memory-demo`, for the same reason.
fn free_addrs() -> Vec<SocketAddr> {
    let first = 20_000 + ((id() + 7_000) % 10_000) as u16;
    let addrs = (first..32_768).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(PEOPLE + 1).collect()
}

/// The bank gives everyone two hidden coins of 50. This is the only part that isn't a command,
/// because a wallet can only hide money for itself.
fn give_coins(demo: &Demo) {
    let network = &demo.invitation.network;
    let addrs = &demo.invitation.addrs()[..PEOPLE];
    let bank = || good(key_file::open_locked(&demo.folder.join("bank"), PASSWORD));
    let (key, wallet) = (bank(), good(Wallet::new(bank(), network.seed, network.stakes(), addrs)));
    let gifts = demo.people.iter().chain(&demo.people).map(|person| {
        let (coin, note) = found(CoinNote::new(&person.address(), 50));
        Event::HiddenDeposit(HiddenDeposit::with_note(&key, &coin, Some(note), wallet.new_id()))
    });
    let gifts: Vec<Event> = gifts.collect();
    gifts.iter().for_each(|gift| wallet.hand_in(gift));
    gifts.iter().for_each(|gift| {
        found(wallet.prove(gift, PATIENCE));
    });
}

fn start_spy(folder: &Path, invitation: &Invitation, notes: &Notes)
    -> (Arc<AtomicBool>, JoinHandle<()>)
{
    let addrs = invitation.addrs();
    let key = good(key_file::open(&folder.join("spy").join("key")));
    let machine = invitation.network.machine(key);
    let machine = machine.unwrap_or_else(|_| give_up("the opening isn't valid"));
    let socket = good(UdpSocket::bind(addrs[PEOPLE]));
    good(socket.set_read_timeout(Some(Duration::from_millis(10))));
    let spy = Spy {
        wire: Wire::locked(socket, machine.me()),
        machine,
        others: addrs[..PEOPLE].to_vec(),
        clock: invitation.clock(),
        notes: notes.clone(),
    };
    good(spy.socket.set_read_timeout(Some(Duration::from_millis(10))));
    let is_over = Arc::new(AtomicBool::new(false));
    let own_is_over = is_over.clone();
    (is_over, spawn(move || spy.run(&own_is_over)))
}

fn show(folder: &Path) {
    println!("seven people make a machine each, and so does a spy. these are the commands:\n");
    let addrs = free_addrs();
    for (name, addr) in NAMES.iter().chain(&["spy"]).zip(&addrs) {
        let line = format!("machine new {} {}", name, addr);
        println!("  {}", line);
        run(folder, &line);
    }
    let cards: Vec<String> =
        NAMES.iter().chain(&["spy"]).map(|name| format!("{}/card", name)).collect();
    let open = format!("machine open invitation bank 1000 {}", cards.join(" "));
    println!("  {}", open);
    run(folder, &open);
    for name in NAMES.iter().chain(&["spy"]) {
        run(folder, &format!("machine join {} invitation", name));
    }
    println!("  machine join ann invitation, and the same for the others");

    let open_wallet = |name: &str| run(folder, &format!("wallet new {}-wallet", name));
    let people = NAMES.iter().map(|name| {
        let text = open_wallet(name);
        let address = spelled::read_hidden(word(&text, "hidden-"));
        let key = good(key_file::open_locked(&folder.join(format!("{}-wallet", name)), PASSWORD));
        let keys = ReceiverKeys::from_keypair(&key);
        assert!(good(address) == keys.address(), "this is somebody else's wallet");
        keys
    });
    let people: Vec<ReceiverKeys> = people.collect();
    let baker = word(&open_wallet("baker"), "hidden-").to_string();
    println!("  wallet new ann-wallet, and the same for the others and for a baker");
    println!("  machine start ann aloud, and the same for the others");

    let invitation = good(Invitation::read(&folder.join("invitation")));
    let notes = Notes::default();
    let (is_over, spy) = start_spy(folder, &invitation, &notes);
    let mut demo = Demo {
        folder: folder.to_path_buf(),
        invitation,
        machines: vec![],
        people,
        baker,
        notes,
        known: HashSet::new(),
    };
    demo.start_all(" aloud");
    give_coins(&demo);
    println!("\nthey are a network now, and everyone has some hidden money. each of them pays the \
        baker {} in secret, all at the same time. for ann that is:\n", PRICE);
    println!("  wallet pay ann-wallet ann {}... {}", &demo.baker[..15], PRICE);
    println!("\nthe ledger doesn't say who paid. but a payment has to start somewhere, and the spy \
        notes who it hears it from first.");

    println!("\nthe old way: a machine that gets a payment tells everyone at once.");
    let aloud: usize = (0..ROUNDS).map(|round| demo.round(false, round == 0).0).sum();
    println!("they do that {} times. the spy is right {} times of {}.",
        ROUNDS, aloud, ROUNDS * PEOPLE);

    println!("\neveryone stops their machine, and starts it again without that word:\n");
    println!("  machine start ann");
    println!("\nthe quiet way: a machine hands a payment to only one other, and that one hands it on \
        or tells everyone, by chance. the spy knows that. so when somebody tells everyone, it says \
        that it was one of the others.");
    let (mut quiet, mut simple) = (0, 0);
    for round in 0..ROUNDS {
        // For a hundred turns all payments of a machine go the same way. After a new start it picks
        // another, so nobody has to sit here and wait for that.
        demo.kill_all();
        demo.start_all("");
        let (right, first) = demo.round(true, round == 0);
        quiet += right;
        simple += first;
    }
    println!("they do that {} times too, and start their machines again in between, so that each \
        picks a new way. the spy is right {} times of {}. if it always named the one it heard first, \
        that would be {}.", ROUNDS, quiet, ROUNDS * PEOPLE, simple);

    let all = ROUNDS * PEOPLE;
    println!("\nthe spy was right this often:\n");
    let bar = |right: usize| "#".repeat(right);
    println!("  the old way:       {:42} {} of {}", bar(aloud), aloud, all);
    println!("  handed on quietly: {:42} {} of {}", bar(quiet), quiet, all);
    println!("  a blind guess:     {:42} {} of {}", bar(all / PEOPLE), all / PEOPLE, all);

    let text = run(folder, "wallet show baker-wallet ann");
    let line = text.lines().find(|line| line.starts_with("in secret: "));
    println!("\nthe baker's wallet has {} now, so every one of these {} payments was real.",
        &found(line)["in secret: ".len()..], 2 * all);
    demo.kill_all();
    is_over.store(true, Ordering::Relaxed);
    if spy.join().is_err() {
        give_up("the spy crashed");
    }

    println!("\nwhat a spy can still do: if your machine happens to hand its payments to the spy, it \
        is right about you until that changes. it can't be sure of it, but it is a good guess. \
        with only seven people that happens often. several spies together see more, and so \
        does somebody who can watch all the wires, because the messages aren't encrypted. your own \
        machine always knows. and all of this ran on one computer.");
}
