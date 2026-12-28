//! A stranger joins a network that is already running, with one line. The machine at the address that
//! she was given is a liar, and hands her a made-up history in which it has nearly all the money.
//! Run it with `cargo run --bin join-demo`. It takes less than a minute, and makes new keys each time.
//!
//! The machines and the wallets are the real programs, each a process of its own. They are built
//! into this one, so that it can start them with nothing else around. Only the liar is a part of
//! the demo itself, because the real program has no way to lie. What the stranger's machine says is
//! printed as it comes.

extern crate bincode;
extern crate solana;

#[path = "machine.rs"]
mod machine_program;
#[path = "wallet.rs"]
mod wallet_program;

use bincode::{deserialize, serialize};
use solana::agreement::SignedVote;
use solana::entry::{next_hash, Entry};
use solana::event::Event;
use solana::hash::hash;
use solana::home::{Home, Invitation};
use solana::key_file;
use solana::machine::Message;
use solana::noise::Me;
use solana::one_time_address::ReceiverKeys;
use solana::signature::{KeyPair, KeyPairUtil};
use solana::spelled;
use solana::stamp::Stamps;
use solana::threads;
use solana::transaction::Transaction;
use solana::turn::Turn;
use solana::two_views::explain_to_stranger;
use solana::visitor::Visitor;
use solana::vote_tower::Tower;
use solana::wire::Wire;
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, remove_dir_all};
use std::io::{copy, sink, stdin, BufRead, BufReader, Lines, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, Instant};

const FOUNDERS: [&str; 4] = ["ann", "ben", "cat", "dan"];
const PASSWORD: &str = "seven quiet otters";

/// How many turns the liar makes up, and how much it takes in each.
const LIES: u64 = 8;
const STOLEN: i64 = 110;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

fn main() {
    // Every process that this starts is this same program, with one of these words in front.
    match args().nth(1).as_ref().map(|word| &word[..]) {
        Some("machine") => {
            let rest: Vec<OsString> = args_os().skip(2).collect();
            // A `join` with an address and a name goes on running. One with a file doesn't.
            let is_join = rest.len() == 4 && rest[0] == "join";
            if is_join || rest.first().map_or(false, |word| word == "start") {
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
            let folder = temp_dir().join(format!("loomi-stranger-{}", id()));
            good(create_dir(&folder));
            show(&folder);
            good(remove_dir_all(&folder));
        }
    }
}

// The liar.

/// Turns in which the liar takes the bank's money, and votes for them in the name of every founder.
/// It has none of their keys, so it has to sign all of it itself.
fn make_up(invitation: &Invitation, key: &KeyPair) -> Vec<Message> {
    let network = &invitation.network;
    let bank = match network.opening[1].events[0] {
        Event::Transaction(ref gift) => gift.from,
        _ => give_up("the opening has no gift in it"),
    };
    let stamps = Stamps::new(&network.seed, &network.stakes());
    let (mut lies, mut last) = (vec![], network.opening[1].id);
    for number in 0..LIES {
        let mut theft = Transaction::new(key, key.pubkey(), STOLEN, stamps.make(number));
        theft.from = bank;
        let events = vec![Event::Transaction(theft)];
        let num_hashes = network.hashes_per_turn;
        let id = next_hash(&last, num_hashes, &events);
        let turn = Turn::new(key, number, last, vec![Entry { num_hashes, id, events }]);
        lies.extend(found(turn.cut(key)).into_iter().map(Message::Piece));
        last = id;
    }
    for card in &invitation.machines {
        let mut tower = Tower::new(network.seed, network.hashes_per_turn);
        let vote = SignedVote::new(&mut tower, key, &network.opening);
        let mut vote = vote.unwrap_or_else(|_| give_up("the liar can't make a vote"));
        vote.voter = card.key;
        vote.slot = LIES;
        vote.id = last;
        lies.push(Message::Vote(vote));
    }
    lies
}

/// Answer like a machine should. Whoever comes in gets the lies. The votes are always for the turn it is
/// now, because nobody looks at one for a turn that was settled long ago.
fn lie(wire: Wire, invitation: &Invitation, mut lies: Vec<Message>, is_over: &AtomicBool) {
    let (paper, clock) = (invitation.to_bytes(), invitation.clock());
    let (mut buffer, token) = (vec![0; 65_536], hash(b"come in"));
    while !is_over.load(Ordering::Relaxed) {
        let (bytes, from, _) = match wire.receive(&mut buffer) {
            Ok(received) => received,
            Err(_) => continue,
        };
        for message in &mut lies {
            if let Message::Vote(ref mut vote) = *message {
                vote.slot = clock.turn().unwrap_or(0).max(LIES) + 1;
            }
        }
        let say = |message: &Message| {
            let _ = wire.answer(&serialize(message).unwrap(), from);
        };
        match deserialize(&bytes) {
            Ok(Message::Invite(None)) | Ok(Message::Knock(_, None)) => say(&Message::Token(token)),
            // The name wouldn't fit any other one, so this has to be the real one.
            Ok(Message::Invite(_)) => say(&Message::Paper(paper.clone())),
            Ok(Message::Knock(..)) => {
                say(&Message::Welcome(vec![]));
                lies.iter().for_each(&say);
            }
            Ok(Message::Ask(_)) => lies.iter().for_each(&say),
            _ => {}
        }
    }
}

struct Liar {
    key: KeyPair,
    is_over: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Liar {
    fn start(invitation: &Invitation, address: SocketAddr) -> Self {
        let key = KeyPair::new();
        let socket = good(UdpSocket::bind(address));
        good(socket.set_read_timeout(Some(Duration::from_millis(20))));
        // It can say its own name truthfully. A lock is no help against somebody who lies.
        let wire = Wire::locked(socket, Me::new(&key, &invitation.network.opening[1].id));
        let (invitation, lies) = (invitation.clone(), make_up(invitation, &key));
        let is_over = Arc::new(AtomicBool::new(false));
        let own_is_over = is_over.clone();
        let thread = spawn(move || lie(wire, &invitation, lies, &own_is_over));
        Liar { key, is_over, thread }
    }
}

// The demo.

/// This program, to be the `machine` or the `wallet` with these words. All names are of files in the
/// demo's folder.
fn program(folder: &Path, line: &str) -> Command {
    let mut command = Command::new(good(current_exe()));
    command.args(line.split(' ')).current_dir(folder);
    command
}

/// Run one that ends by itself, with the password in case it asks. Returns what it printed.
fn run(folder: &Path, line: &str) -> String {
    let mut command = program(folder, line);
    let mut child = good(command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
    // It may not have asked, and then nobody reads this.
    let _ = writeln!(child.stdin.take().expect("it was asked for"), "{}", PASSWORD);
    let done = good(child.wait_with_output());
    if !done.status.success() {
        give_up(&format!("this didn't work: {}", line));
    }
    good(String::from_utf8(done.stdout))
}

fn word<'a>(text: &'a str, start: &str) -> &'a str {
    found(text.split_whitespace().find(|word| word.starts_with(start)))
}

/// A machine that runs until the demo ends.
struct Running {
    process: Child,
    says: Lines<BufReader<ChildStdout>>,
}

impl Running {
    fn start(folder: &Path, line: &str) -> Self {
        let mut command = program(folder, line);
        let mut process = good(command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
        let says = process.stdout.take().expect("it was asked for");
        Running { process, says: BufReader::new(says).lines() }
    }

    /// Everything it says, until all of these were in it.
    fn listen(&mut self, wanted: &[String], is_shown: bool) {
        let mut wanted = wanted.to_vec();
        for line in &mut self.says {
            let line = good(line);
            if is_shown {
                println!("  {}", line);
            }
            wanted.retain(|what| !line.contains(&what[..]));
            if wanted.is_empty() {
                return;
            }
        }
        give_up("a machine stopped by itself");
    }

    fn kill(mut self) {
        good(self.process.kill());
        good(self.process.wait());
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
    let first = 20_000 + ((id() + 2_500) % 10_000) as u16;
    let addrs = (first..32_768).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(FOUNDERS.len() + 1).collect()
}

struct Demo {
    folder: PathBuf,
    invitation: Invitation,
}

impl Demo {
    fn run(&self, line: &str) -> String {
        run(&self.folder, line)
    }

    /// Show the command, and return what it printed.
    fn show_run(&self, line: &str) -> String {
        println!("  {}", line);
        self.run(line)
    }

    /// Someone who only talks to this machine.
    fn visitor(&self, address: SocketAddr) -> Visitor {
        good(Visitor::new(self.invitation.network.stakes(), &[address]))
    }

    /// The whole history as one machine shows it, with proof.
    fn history_of(&self, address: SocketAddr) -> Vec<Entry> {
        let network = &self.invitation.network;
        let visitor = self.visitor(address);
        found(visitor.whole_history(&network.opening, network.hashes_per_turn, PATIENCE))
    }

    fn secret_in(&self, name: &str, place: &str) -> u64 {
        let text = self.run(&format!("wallet show {}-wallet {}", name, place));
        let line = found(text.lines().find(|line| line.starts_with("in secret: ")));
        found(threads::read(&line["in secret: ".len()..]))
    }
}

fn show(folder: &Path) {
    // The network is there before the stranger comes, so this isn't shown.
    let addrs = free_addrs();
    for (name, addr) in FOUNDERS.iter().zip(&addrs) {
        run(folder, &format!("machine new {} {}", name, addr));
    }
    let cards: Vec<String> = FOUNDERS.iter().map(|name| format!("{}/card", name)).collect();
    let opened = run(folder, &format!("machine open invitation bank-wallet 1000 {}", cards.join(" ")));
    let mut machines: Vec<Running> = FOUNDERS.iter().map(|name| {
        run(folder, &format!("machine join {} invitation", name));
        Running::start(folder, &format!("machine start {}", name))
    }).collect();
    machines.iter_mut().for_each(|machine| machine.listen(&["settled up to".to_string()], false));
    let name = word(&opened, "network-").to_string();
    let demo = Demo {
        folder: folder.to_path_buf(),
        invitation: good(Invitation::read(&folder.join("invitation"))),
    };
    println!("ann, ben, cat and dan have a network, and it is running. a bank there has hidden 800 of \
        its money. eve has no machine. she only has a wallet, and the bank sent her 50 in secret.");
    demo.run("wallet hide bank-wallet ann 800");
    let to_eve = word(&demo.run("wallet new eve-wallet"), "hidden-").to_string();
    let to_baker = word(&demo.run("wallet new baker-wallet"), "hidden-").to_string();
    demo.run(&format!("wallet pay bank-wallet ann {} 50", to_eve));

    let door = addrs[FOUNDERS.len()];
    let liar = Liar::start(&demo.invitation, door);
    println!("\neve wants a machine of her own, so that nobody else hears what she pays. a friend gave \
        her the name of the network. somebody else gave her an address. it belongs to a liar, and she \
        doesn't know that. this is the one line that she types:\n");
    let line = format!("machine join eve {} {}", door, name);
    println!("  {}\n", line);
    println!("the liar sends her machine {} turns in which the bank pays it {} each time, and votes of \
        all four for that. this is what her machine says:\n", LIES, STOLEN);
    let mut eve = Running::start(folder, &line);
    // Eight coins that the bank hid, and the payment to eve.
    let wanted = ["never signed it", "a vote in the name of", "things written in it: 9"];
    let wanted: Vec<String> = wanted.iter().map(|what| what.to_string()).collect();
    eve.listen(&wanted, true);

    let own = good(Home::open(&folder.join("eve"))).card().address;
    let (hers, theirs) = (demo.history_of(own), demo.history_of(addrs[0]));
    let same = hers.iter().zip(&theirs).take_while(|(one, other)| one == other).count();
    if same < hers.len().min(theirs.len()) {
        give_up("eve has another history than ann");
    }
    let taken = found(demo.visitor(own).balance_of(&liar.key.pubkey(), PATIENCE));
    println!("\nher machine checked everything from the first turn on. it has the same {} turns as \
        ann's, and in those the liar has {}.", same - demo.invitation.network.opening.len(), taken);
    assert_eq!(taken, 0, "the liar got money");

    println!("\nnow eve pays a baker 12, from her wallet and through her own machine:\n");
    println!("  wallet show eve-wallet eve");
    println!("  in secret: {}", demo.secret_in("eve", "eve"));
    let said = demo.show_run(&format!("wallet pay eve-wallet eve {} 12", to_baker));
    println!("  {}", found(said.lines().last()));
    println!("\neve has {} left. the baker looks through ann's machine, and finds {}.",
        demo.secret_in("eve", "eve"), demo.secret_in("baker", "ann"));

    println!("\nthis is all that anybody else can read about it:");
    let history = demo.history_of(addrs[0]);
    let lines = explain_to_stranger(&history, &demo.invitation.network.seed);
    println!("  {}", found(lines.iter().rev().find(|line| line.contains("secret"))));
    let bytes = serialize(&history).unwrap();
    for name in &["eve", "baker"] {
        let path = folder.join(format!("{}-wallet", name));
        let key = good(key_file::open_locked(&path, PASSWORD));
        let address = serialize(&ReceiverKeys::from_keypair(&key).address()).unwrap();
        let open = key.pubkey();
        let mut keys = address.chunks(32).chain(Some(&open[..]));
        assert!(!keys.any(|key| bytes.windows(key.len()).any(|part| part == key)), "it names {}", name);
    }
    println!("  neither eve nor the baker is anywhere in the ledger.");

    replay(&demo, &liar, &addrs[..FOUNDERS.len()], own);

    eve.kill();
    machines.into_iter().for_each(Running::kill);
    liar.is_over.store(true, Ordering::Relaxed);
    if liar.thread.join().is_err() {
        give_up("the liar crashed");
    }
    println!("\nwhat this doesn't do: the name of the network has to come from somebody you trust. \
        eve's machine has no stake, so it can't write or vote. all the others see its address, and \
        when it hands on a payment, the next one can guess that it is hers. it read every turn since \
        the network was opened, so joining gets slower the longer a network runs. and all of this ran \
        on one computer.");
}

/// The liar tries one more thing: a payment that the bank really signed, but in another network.
fn replay(demo: &Demo, liar: &Liar, founders: &[SocketAddr], eve: SocketAddr) {
    println!("\nthe liar has one more idea. the bank also has money in a test network, with the same \
        four machines, and paid the liar 100 there. it hands that payment in here.");
    let cards: Vec<String> = FOUNDERS.iter().map(|name| format!("{}/card", name)).collect();
    demo.run(&format!("machine open test-invitation bank-wallet 1000 {}", cards.join(" ")));
    let test = good(Invitation::read(&demo.folder.join("test-invitation"))).network;
    let bank = good(key_file::open_locked(&demo.folder.join("bank-wallet"), PASSWORD));
    let pay = |network: &solana::network_file::Network| {
        let stamp = Stamps::new(&network.seed, &network.stakes()).make(0);
        Event::Transaction(Transaction::new(&bank, liar.key.pubkey(), 100, stamp))
    };
    let payment = pay(&test);
    let accepts = |network: &solana::network_file::Network| {
        let machine = network.machine(KeyPair::new());
        let mut machine = machine.unwrap_or_else(|_| give_up("the opening isn't valid"));
        machine.submit(payment.clone()).is_some()
    };
    let says = |is_good| if is_good { "good" } else { "worth nothing" };
    let (there, here) = (accepts(&test), accepts(&demo.invitation.network));
    println!("  a machine of the test network says that it is {}. one of this network says that it is \
        {}.", says(there), says(here));
    assert!(there && !here, "the payment isn't only for the test network");

    let socket = good(UdpSocket::bind("127.0.0.1:0"));
    let everyone: Vec<SocketAddr> = founders.iter().cloned().chain(Some(eve)).collect();
    let bytes = serialize(&Message::Event(payment.clone())).unwrap();
    everyone.iter().for_each(|address| {
        good(socket.send_to(&bytes, address));
    });
    // Each of the four has a few turns in this time, on average.
    let (before, start) = (demo.history_of(founders[0]).len(), Instant::now());
    let history = loop {
        let history = demo.history_of(founders[0]);
        if history.len() >= before + 8 {
            break history;
        }
        if start.elapsed() > PATIENCE {
            give_up("the network stopped");
        }
        sleep(Duration::from_millis(500));
    };
    let is_there = history.iter().any(|entry| entry.events.contains(&payment));
    let has = found(demo.visitor(founders[0]).balance_of(&liar.key.pubkey(), PATIENCE));
    assert!(!is_there && has == 0, "the payment was used again");
    println!("  all five machines got it, and {} turns later nobody has written it down. the liar still \
        has {}.", history.len() - before, has);
}
