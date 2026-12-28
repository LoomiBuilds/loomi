//! A whole test network, and three strangers who join it with the lines from its page. Mia gets test money and
//! pays her friend ben in secret. Rex tries to take everything. At the end whoever handed out the money opens
//! all that they wrote down, and looks for who got any. Run it with `cargo run --bin testnet-demo`. It takes about
//! two minutes, and makes new keys each time.
//!
//! The network, the machines and the wallets are the real programs, each a process of its own. They are built into
//! this one, so that it can start them with nothing else around. What people type is taken from the page
//! that the network wrote. Only rex uses a program of his own, because the real wallet makes one wish at a time.

extern crate bincode;
extern crate solana;

#[path = "machine.rs"]
mod machine_program;
#[path = "testnet.rs"]
mod testnet_program;
#[path = "wallet.rs"]
mod wallet_program;

use bincode::serialize;
use solana::entry::Entry;
use solana::event::Event;
use solana::explorer::coin_names;
use solana::giver::{find, Giver};
use solana::home::{Home, Invitation};
use solana::judge::{judge, Claim, Evidence};
use solana::key_file;
use solana::network_file::Network;
use solana::one_time_address::ReceiverKeys;
use solana::ring_payment::RING_SIZE;
use solana::signature::{KeyPair, KeyPairUtil};
use solana::tap::EVERY;
use solana::test_network::{TestNetwork, MACHINES};
use solana::threads::{self, threads, LOOM};
use solana::two_views::explain_to_stranger;
use solana::wallet::Wallet;
use solana::wish::{Wish, LEAST_WORK};
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_dir, read_to_string, remove_dir_all, File};
use std::io::{copy, sink, stdin, Write};
use std::net::{SocketAddr, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// In front of every line on the page that somebody has to type.
const TYPED: &str = "cargo run --release --bin ";

/// So many wishes rex hands in at once, and for so many turns he waits.
const GREED: usize = 40;
const RUSH: u64 = 45;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

fn main() {
    // Every process that this starts is this same program, with one of these words in front.
    let rest: Vec<OsString> = args_os().skip(2).collect();
    match args().nth(1).as_ref().map(|word| &word[..]) {
        Some("machine") => {
            stop_with_the_demo(Duration::from_secs(0));
            machine_program::run(&rest);
        }
        Some("testnet") => {
            // It reads its password first. That is there from the start, so this leaves it more than enough time.
            stop_with_the_demo(Duration::from_secs(10));
            testnet_program::run_with(&rest);
        }
        // The network starts its machines like this.
        Some(testnet_program::ONE) => testnet_program::run_with(&args_os().skip(1).collect::<Vec<_>>()),
        Some("wallet") => wallet_program::run(&args().skip(2).collect::<Vec<_>>()),
        _ => {
            let folder = Folder(temp_dir().join(format!("loomi-test-network-{}", id())));
            good(create_dir(&folder.0));
            show(&folder.0);
        }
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

    fn text(&self) -> String {
        good(read_to_string(&self.said))
    }

    /// The last line with this in it, as soon as there is one.
    fn wait_for(&mut self, what: &str) -> String {
        let start = Instant::now();
        loop {
            let text = self.text();
            // The last one may not be whole yet.
            let mut lines = text.rsplit('\n').skip(1);
            if let Some(line) = lines.find(|line| line.contains(what)) {
                return line.to_string();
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

/// The lines of the page that somebody has to type, in their order.
struct Page(Vec<String>);

impl Page {
    fn read(path: &Path) -> Self {
        let text = good(read_to_string(path));
        let lines = text.lines().filter_map(|line| line.trim().strip_prefix(TYPED));
        Page(lines.map(String::from).collect())
    }

    /// The first line that starts like this.
    fn line(&self, start: &str) -> &str {
        found(self.0.iter().map(|line| &line[..]).find(|line| line.starts_with(start)))
    }
}

/// Somebody with a folder of their own, who does what the page says.
struct Person<'a> {
    name: &'static str,
    folder: PathBuf,
    page: &'a Page,
}

impl<'a> Person<'a> {
    fn new(all: &Path, name: &'static str, page: &'a Page) -> Self {
        let folder = all.join(name);
        good(create_dir(&folder));
        Person { name, folder, page }
    }

    fn password(&self) -> String {
        format!("the {} otters", self.name)
    }

    /// Show what they type. A hidden address is long, so this leaves out most of it.
    fn show(&self, line: &str) {
        let words = line.split(' ').map(|word| match word.starts_with("hidden-") {
            true => format!("{}...", &word[..15]),
            false => word.to_string(),
        });
        println!("  {} types: {}{}", self.name, TYPED, words.collect::<Vec<_>>().join(" "));
    }

    /// Switch on their machine, and wait until it knows what is settled.
    fn switch_on(&self, start: &str, said: &str) -> Running {
        let line = self.page.line(start);
        self.show(line);
        let mut machine = Running::start(&self.folder, line, "", self.folder.join(said));
        machine.wait_for("settled up to turn");
        machine
    }

    /// Use the wallet, and return what it says.
    fn wallet(&self, start: &str, more: &str, is_shown: bool) -> String {
        let line = format!("{}{}", self.page.line(start), more);
        if is_shown {
            self.show(&line);
        }
        let mut wallet = program(&self.folder, &line);
        let mut wallet = good(wallet.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
        good(writeln!(found(wallet.stdin.take()), "{}", self.password()));
        let done = good(wallet.wait_with_output());
        if !done.status.success() {
            give_up(&format!("this didn't work for {}: {}", self.name, line));
        }
        good(String::from_utf8(done.stdout))
    }

    /// Ask for test money, and return how long it took.
    fn ask(&self) -> u64 {
        let start = Instant::now();
        let text = self.wallet("wallet ask", "", true);
        println!("  {}", found(text.lines().last()));
        start.elapsed().as_secs()
    }

    fn secret(&self) -> u64 {
        let text = self.wallet("wallet show", "", false);
        found(text.lines().filter_map(|line| line.strip_prefix("in secret: ")).next().and_then(threads::read))
    }

    fn keypair(&self) -> KeyPair {
        good(key_file::open_locked(&self.folder.join("my-wallet"), &self.password()))
    }

    fn home(&self) -> Home {
        good(Home::open(&self.folder.join("my-machine")))
    }
}

/// Somebody who wants all of it. He has a real machine, and his own program makes many wishes.
struct Greedy {
    wallet: Wallet,
    invitation: Invitation,
    wishes: Vec<Wish>,
}

impl Greedy {
    fn new(home: &Home, key: KeyPair) -> Self {
        let invitation = good(home.invitation());
        let network = &invitation.network;
        let card = home.card().clone();
        let mut wallet = good(Wallet::new(key, network.seed, network.stakes(), &[card.address]));
        wallet.lock(&found(network.opening.last()).id, &[card]);
        wallet.only_sign();
        wallet.learn(network);
        wallet.it_is(found(invitation.clock().turn()));
        found(wallet.hand_to_one(PATIENCE));
        let gift = found(invitation.gift);
        let new = |_| found(Wish::new(&wallet.hidden_address(), gift, wallet.new_id()));
        let mut wishes: Vec<Wish> = (0..GREED).map(new).collect();
        // Three at a time.
        let threads: Vec<_> = wishes.chunks(GREED / 3 + 1).map(|part| {
            let mut part = part.to_vec();
            spawn(move || {
                part.iter_mut().for_each(|wish| wish.dig_until(LEAST_WORK));
                part
            })
        }).collect();
        let done = threads.into_iter().map(|thread| thread.join().unwrap_or_default());
        wishes = done.flat_map(|part| part).collect();
        assert_eq!(wishes.len(), GREED);
        Greedy { wallet, invitation, wishes }
    }

    fn turn(&self) -> u64 {
        found(self.invitation.clock().turn())
    }

    fn ask_for_all(&self) {
        self.wishes.iter().for_each(|wish| assert!(self.wallet.ask(wish)));
    }

    /// How many of his wishes came true.
    fn granted(&self) -> usize {
        let network = &self.invitation.network;
        let purse = found(self.wallet.purse(&network.opening, network.hashes_per_turn, PATIENCE));
        self.wishes.iter().filter(|wish| self.wallet.is_granted(wish, &purse)).count()
    }
}

fn in_seconds(count: u64) -> String {
    format!("{} second{}", count, if count == 1 { "" } else { "s" })
}

/// Four ports in a row that nobody uses. The same part of the ports as in `join-demo`, for the same reason.
fn free_address() -> SocketAddr {
    let first = 20_000 + ((id() + 5_000) % 10_000) as u16;
    let port = (first..32_000).find(|port| (0..MACHINES as u16).all(|i| is_free(port + i)));
    SocketAddr::from(([127, 0, 0, 1], found(port)))
}

fn is_free(port: u16) -> bool {
    UdpSocket::bind(("127.0.0.1", port)).is_ok()
}

fn show(folder: &Path) {
    let address = free_address();
    println!("somebody wants to give people a network to try things out in. this is all that they type:\n");
    let line = format!("testnet net {}", address);
    println!("  {}{}\n", TYPED, line);
    let screen = folder.join("screen-of-the-giver");
    let password = "nobody has seen this";
    let mut giver = Running::start(folder, &line, password, screen.clone());
    giver.wait_for("the network is on");
    println!("four machines are on, each a program of its own. the first one gives away test money that is worth \
        nothing: {}", giver.wait_for("left to give").trim_start_matches("machine 1: "));
    let network = good(TestNetwork::open(&folder.join("net")));
    let page = Page::read(&network.page());
    println!("it also wrote a page for strangers. from here on, everybody types what is on that page.");

    let (mia, ben) = (Person::new(folder, "mia", &page), Person::new(folder, "ben", &page));
    println!("\nmia has never heard of any of them. she joins:\n");
    let start = Instant::now();
    let mut mias = mia.switch_on("machine join", "screen");
    println!("  {}", mias.wait_for("settled up to turn"));
    println!("\nafter {} she has the whole history, and her machine checked it. she makes a wallet, and \
        asks for money:\n", in_seconds(start.elapsed().as_secs()));
    mia.wallet("wallet new", "", true);
    let seconds = mia.ask();
    println!("\nthat took {}. her friend ben does the same, and gives her his hidden address. she \
        pays him:\n", in_seconds(seconds));
    let bens = ben.switch_on("machine join", "screen");
    let text = ben.wallet("wallet new", "", true);
    let to_ben = found(text.split_whitespace().find(|word| word.starts_with("hidden-")));
    mia.wallet("wallet pay", &format!(" {} 35 LOOM", to_ben), true);
    let (hers, his) = (mia.secret(), ben.secret());
    println!("\nmia has {} now, and ben has {}. a payment costs 0.5 LOOM. this is what the ledger tells everyone else \
        about it:", threads(hers), threads(his));
    assert_eq!((hers, his), (64_500_000, 35 * LOOM));
    let history = checked_history(&mia.folder.join("my-machine"));
    let seed = good(mia.home().invitation()).network.seed;
    let lines = explain_to_stranger(&history, &seed);
    println!("  {}", found(lines.iter().rev().find(|line| line.contains("secret"))).trim());

    println!("\nmia's machine is killed, without any warning. she starts it again:\n");
    drop(mias);
    let mut mias = mia.switch_on("machine start", "second-screen");
    println!("  {}", mias.wait_for("turns in its ledger"));
    println!("  mia still has {}.", threads(mia.secret()));
    assert_eq!(mia.secret(), 64_500_000);

    let rex = Person::new(folder, "rex", &page);
    println!("\nnow rex comes. he wants everything. he joins like the others, and then his own program makes \
        {} wishes and hands them all in at once.\n", GREED);
    let rexes = rex.switch_on("machine join", "screen");
    let rex_key = KeyPair::new();
    let rex_keys = ReceiverKeys::from_keypair(&rex_key);
    let rex_home = rex.home();
    let greedy = Greedy::new(&rex_home, rex_key);
    let first = greedy.turn();
    greedy.ask_for_all();
    let start = Instant::now();
    while greedy.granted() < 2 {
        if start.elapsed() > PATIENCE {
            give_up("rex got nothing");
        }
        sleep(Duration::from_secs(1));
    }
    println!("\nit works, he gets one after the other. ben has never asked before. he does it right now, while \
        all of those wishes wait:\n");
    let seconds = ben.ask();
    println!("\nthat took ben {}. his wallet works a little longer for its one wish, and the one with \
        the most work in it comes first.", in_seconds(seconds));
    let now = greedy.turn();
    sleep(Duration::from_secs((first + RUSH).saturating_sub(now)));
    let (got, turns) = (greedy.granted(), greedy.turn() - first);
    println!("\nafter {} turns rex has {} gifts, and not {}. there is one every {} turns at most, however many \
        wishes there are and whoever makes them.", turns, got, GREED, EVERY);
    assert!(got as u64 <= turns / EVERY + 1 && got < GREED, "rex got more than there should be");
    let line = giver.wait_for("left to give");
    let left = found(line.split("it has ").nth(1).and_then(threads::read));
    let invitation = &greedy.invitation;
    let gifts = left / (found(invitation.gift) + invitation.network.price());
    println!("there is still {} left. for all of it he has to beat everyone else {} times in a row. that takes \
        {} days at least.", threads(left), gifts, gifts * EVERY / 86_400);

    // Everybody stops. The machines of the network notice that it is gone, and let go of their files.
    let spies = [&mia, &ben, &rex].iter().map(|one| one.home().card().address).collect::<Vec<_>>();
    drop(giver);
    drop((mias, bens, rexes));
    let start = Instant::now();
    while !(0..MACHINES as u16).all(|i| is_free(address.port() + i)) {
        if start.elapsed() > PATIENCE {
            give_up("the network didn't stop");
        }
        sleep(Duration::from_millis(50));
    }
    let people = [
        ("mia", ReceiverKeys::from_keypair(&mia.keypair()), mia.keypair().pubkey().to_vec()),
        ("ben", ReceiverKeys::from_keypair(&ben.keypair()), ben.keypair().pubkey().to_vec()),
        ("rex", rex_keys, greedy.wallet.pubkey().to_vec()),
    ];
    let mut ledgers: Vec<(String, PathBuf)> =
        (0..MACHINES).map(|i| (format!("machine {}", i + 1), network.machine(i).join("ledger"))).collect();
    ledgers.extend([&mia, &ben, &rex].iter().map(|one| {
        (format!("the machine of {}", one.name), one.folder.join("my-machine").join("ledger"))
    }));
    let claims = [(&mia, 64_500_000), (&ben, 135 * LOOM)].iter().map(|(one, secret)| {
        let key = one.keypair();
        let (owner, keys) = (key.pubkey(), ReceiverKeys::from_keypair(&key));
        Claim { who: one.name.to_string(), owner, keys, open: 0, secret: *secret, coins: vec![] }
    }).collect();
    check_all(&invitation.network, ledgers, claims);
    let key = good(network.open_tap(password));
    open_everything(&network, &screen, &key, &people, &spies);
}

/// The history in the ledger of a machine, after everything in it was checked again. It can be on.
fn checked_history(machine: &Path) -> Vec<Entry> {
    let network = good(Network::read(&machine.join("invitation")));
    let checker = network.machine(KeyPair::new());
    let checker = checker.unwrap_or_else(|_| give_up("the opening isn't valid"));
    let check_up = good(checker.check_ledger(&machine.join("ledger")));
    if !check_up.is_whole() {
        give_up(&check_up.explain().join("\n"));
    }
    check_up.history
}

/// Let somebody who believes no machine read what all of them left behind.
fn check_all(network: &Network, ledgers: Vec<(String, PathBuf)>, claims: Vec<Claim>) {
    println!("\neverything is switched off. first a checker reads the ledgers of all {} machines. it does the hashes \
        and counts the money again by itself:\n", ledgers.len());
    let (sightings, proven, awake) = (vec![], vec![], vec![]);
    let verdict = judge(&Evidence { network, ledgers, sightings, proven, claims, awake, patience: 0 });
    // Nobody watched the network while it ran, so it can't say anything about what was there before.
    let is_about_now = |line: &&String| !line.contains("ever went away") && !line.contains("the network went on");
    verdict.explain().iter().filter(is_about_now).for_each(|line| println!("  {}", line));
    assert!(verdict.is_good(), "the checker found something");
}

/// Whoever handed out the money looks for who got it.
fn open_everything(
    network: &TestNetwork,
    screen: &Path,
    key: &KeyPair,
    people: &[(&str, ReceiverKeys, Vec<u8>)],
    machines: &[SocketAddr],
) {
    println!("\nnow the one who gave the money wants to know who has it. they \
        ran all four machines, so they open all that those wrote down:\n");
    let mut files = vec![screen.to_path_buf(), network.tap(), network.page()];
    for i in 0..MACHINES {
        let folder = network.machine(i);
        let names = good(read_dir(&folder)).map(|file| good(file).path());
        let mut names: Vec<PathBuf> = names.collect();
        names.sort();
        let short = |path: &PathBuf| path.file_name().map(|name| name.to_string_lossy().into_owned());
        println!("  machine {}: {}", i + 1, names.iter().filter_map(short).collect::<Vec<_>>().join(", "));
        files.extend(names);
    }
    println!("  the locked wallet that the gifts came from, opened with its password");
    println!("  everything that the machines said on the screen");

    let history = checked_history(&network.machine(0));
    let giver = Giver::new(&history, key);
    println!("\nwith that key they find all {} gifts. on the right is what each of the three finds with their own \
        wallet in the same ledger, and the giver doesn't have that:\n", giver.gifts.len());
    let whose = |coin: &solana::commitment::Commitment| {
        let opens = |keys: &ReceiverKeys| history.iter().flat_map(|entry| &entry.events).any(|event| match *event {
            Event::RingPayment { ref payment, .. } => {
                payment.hidden.coins_for(keys).iter().any(|(mine, _)| mine.commitment() == *coin)
            }
            _ => false,
        });
        people.iter().find(|(_, keys, _)| opens(keys)).map(|(name, _, _)| *name)
    };
    println!("  what the giver knows                          who it was");
    for gift in &giver.gifts {
        let known = format!("turn {}: {} into the coin {}", gift.turn, gift.tokens, coin_names(&[gift.coin]));
        println!("  {:<45} {}", known, found(whose(&gift.coin)));
    }
    println!("\nthey also see that other people paid later. they know that it wasn't with their own coins, so they can \
        say more about that than a stranger. but it is about coins again, and not about people:\n");
    for seen in &giver.others {
        println!("  turn {}: {}", seen.turn, giver.explain(seen));
    }

    println!("\nand they search all {} files for the three. everybody's hidden address and open address, whole \
        or only the start of it, in every way in which this code writes one:\n", files.len());
    let coin = found(giver.gifts.first()).coin;
    let coin_files = good(find(&files, &serialize(&coin).unwrap())).len();
    println!("  the coin of the first gift is in {} files, so the search works", coin_files);
    assert!(coin_files >= MACHINES, "a ledger doesn't have a gift in it");
    for (i, (name, keys, open)) in people.iter().enumerate() {
        let address = serialize(&keys.address()).unwrap();
        let parts = address.chunks(32).chain(Some(&open[..]));
        let count: usize = parts.map(|part| good(find(&files, part)).len()).sum();
        // The address of a machine has a number for the kind in front.
        let binary = serialize(&machines[i]).unwrap();
        let places = [&binary[binary.len() - 6..], machines[i].to_string().as_bytes()].iter()
            .map(|form| good(find(&files, form)).len())
            .sum::<usize>();
        println!("  {} is in {} files, and the address of the machine of {} in {}", name, count, name, places);
        assert_eq!(count, 0, "the giver knows somebody");
    }
    println!("\nso they can say which coins they gave away, when, and how much. who got one is nowhere in there.");

    println!("\nwhat this doesn't do: while it runs, the giver's machines do see the addresses of the machines that \
        talk to them, and say so on the screen when one is gone for long. they don't write down who hands in a \
        wish. somebody who changes their program so that it does could guess from that. they also know more than a \
        stranger about later payments, because their own coins can't be among the {} that somebody used. in a \
        small network that leaves few or only one. rex got nearly every gift while he was there, and with more \
        computers he could make others wait. one person runs the first four machines and decides what is \
        written. and all of this ran on one computer.", RING_SIZE);
}
