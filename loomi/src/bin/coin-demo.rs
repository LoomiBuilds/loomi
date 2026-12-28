//! Somebody makes a coin with a name in one command and gives some to a friend. Then a faker makes one that looks
//! just the same, and gives him some of that. The friend's wallet tells the two apart, and it doesn't guess. Run it with
//! `cargo run --bin coin-demo`. It takes about a minute, and makes new keys each time.
//!
//! The network, the machines, the wallets and the explorer are the real programs, each a process of its own. They
//! are built into this one, so that it can start them with nothing else around. What people type is taken from
//! the page that the network wrote, and only what the page leaves open is put behind it. What the programs
//! answer is printed as it is, only that long addresses are cut short.

extern crate solana;

#[path = "explorer.rs"]
mod explorer_program;
#[path = "machine.rs"]
mod machine_program;
#[path = "testnet.rs"]
mod testnet_program;
#[path = "wallet.rs"]
mod wallet_program;

use solana::judge::{judge, Claim, Evidence};
use solana::key_file;
use solana::one_time_address::ReceiverKeys;
use solana::signature::KeyPairUtil;
use solana::spelled;
use solana::test_network::{TestNetwork, MACHINES};
use solana::threads;
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_to_string, remove_dir_all, File};
use std::io::{copy, sink, stdin, Write};
use std::net::{SocketAddr, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// In front of every line on the page that somebody has to type.
const TYPED: &str = "cargo run --release --bin ";

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// What mia calls her coin, and rex his.
const COIN: &str = "1000 BOAT Paper Boat";

fn main() {
    // Every process that this starts is this same program, with one of these words in front.
    let rest: Vec<OsString> = args_os().skip(2).collect();
    let words: Vec<String> = args().skip(2).collect();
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
        Some("wallet") => wallet_program::run(&words),
        Some("explorer") => explorer_program::run(&words),
        _ => {
            let folder = Folder(temp_dir().join(format!("loomi-coins-{}", id())));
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

    /// This has to be refused, for this reason.
    fn fails_aloud(&self, start: &str, more: &str, why: &str) {
        let line = self.line(start, more);
        self.show(&line);
        let (is_done, text, problem) = self.run(&line);
        if is_done || !problem.contains(why) {
            give_up(&format!("this should have been refused: {}\n{}{}", line, text, problem));
        }
        print(&problem);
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

    /// Only what the wallet says about coins.
    fn coins(&self, all: &[&str]) -> String {
        let text = self.sees("wallet show", "", all);
        let is_about_coins = |line: &&str| ["coin ", "of the coin ", "  "].iter().any(|start| line.starts_with(start));
        let lines = text.lines().skip_while(|line| !line.starts_with("coin ")).filter(is_about_coins);
        lines.map(|line| format!("{}\n", line)).collect()
    }

    /// The address that starts like this. The wallet knows it without any machine.
    fn address(&self, kind: &str) -> String {
        let key = good(key_file::open_locked(&self.folder.join("my-wallet"), &self.password()));
        match kind {
            "open" => spelled::open(&key.pubkey()),
            _ => spelled::hidden(&ReceiverKeys::from_keypair(&key).address()),
        }
    }

    /// Everything that the wallet says it has.
    fn claim(&self) -> Claim {
        let text = self.does("wallet show", "");
        let amount = |start: &str| {
            found(text.lines().filter_map(|line| line.strip_prefix(start)).next().and_then(threads::read))
        };
        let coins = text.lines().filter_map(|line| line.strip_prefix("of the coin ")).map(|line| {
            let mut parts = line.split(": ");
            let id = good(spelled::read_coin(found(parts.next())));
            (id, found(parts.next().and_then(|amount| amount.parse().ok())))
        });
        let key = good(key_file::open_locked(&self.folder.join("my-wallet"), &self.password()));
        Claim {
            who: self.name.to_string(),
            owner: key.pubkey(),
            keys: ReceiverKeys::from_keypair(&key),
            open: amount("in the open: "),
            secret: amount("in secret: "),
            coins: coins.collect(),
        }
    }
}

/// Four ports in a row that nobody uses. The same part of the ports as in `join-demo`, for the same reason.
fn free_address() -> SocketAddr {
    let first = 20_000 + ((id() + 2_500) % 10_000) as u16;
    let port = (first..32_000).find(|port| (0..MACHINES as u16).all(|i| is_free(port + i)));
    SocketAddr::from(([127, 0, 0, 1], found(port)))
}

fn is_free(port: u16) -> bool {
    UdpSocket::bind(("127.0.0.1", port)).is_ok()
}

fn show(folder: &Path) {
    let address = free_address();
    println!("a test network with four machines starts, and it writes a page for strangers. everybody in here types what is \
        on that page. the money in it is worth nothing.");
    let mut giver = Running::start(folder, &format!("testnet net {}", address), "nobody has seen this", folder.join("screen"));
    giver.wait_for("the network is on");
    let network = good(TestNetwork::open(&folder.join("net")));
    let page: Vec<String> = good(read_to_string(network.page())).lines()
        .filter_map(|line| line.trim().strip_prefix(TYPED).map(String::from))
        .collect();

    let (mia, ben) = (Person::new(folder, "mia", &page), Person::new(folder, "ben", &page));
    println!("mia and her friend ben join with a machine and a wallet each. mia asks for test money.");
    let mut machines = vec![mia.join(), ben.join()];
    mia.does("wallet ask", "");

    println!("\nmia folds paper boats, and she wants a coin for them. it takes one command:");
    mia.does_aloud("wallet make-coin", COIN);
    println!("\nshe gives ben 250 of them. the ticker is enough:");
    let (mias, bens) = (mia.address("open"), ben.address("open"));
    mia.does_aloud("wallet send-coin", &format!("BOAT {} 250", bens));
    println!("\nthis is in ben's wallet now:\n");
    print(&ben.coins(&["coin BOAT-1, Paper Boat", ": 250\n"]));
    // Sending costs a little.
    mia.does("wallet pay", &format!("{} 10 LOOM", ben.address("hidden")));
    println!("\nmia also pays him 10 LOOM in secret, so that he can send something too.");

    let rex = Person::new(folder, "rex", &page);
    println!("\nnow rex comes. he wants people to take his coin for mia's. first he tries it with a zero in the ticker:");
    machines.push(rex.join());
    rex.does("wallet ask", "");
    rex.fails_aloud("wallet make-coin", "1000 B0AT Paper Boat", "a ticker has 3 to 6 capital letters");
    println!("\nthen as the money of the network itself:");
    rex.fails_aloud("wallet make-coin", "1000 BOAT Real Threads", "the network's own money");
    rex.fails_aloud("wallet make-coin", "1000 LOOM Real Money", "the network's own money is called LOOM");
    println!("\nthen he tries to send some of mia's, although he has none:");
    rex.fails_aloud("wallet send-coin", &format!("BOAT-1 {} 250", bens), "doesn't have that much of this coin");
    println!("\nso he takes exactly the same words as mia. nobody stops him, because a name belongs to nobody:");
    rex.does_aloud("wallet make-coin", COIN);
    println!("\nhe sends ben as many as mia did, and says that they are from her.");
    rex.does("wallet send-coin", &format!("BOAT-2 {} 250", bens));

    println!("\nboth have the same name, the same ticker and the same amount. this is what ben sees:\n");
    let coins = ben.coins(&["coin BOAT-1, Paper Boat", "coin BOAT-2, Paper Boat", "of the coin"]);
    print(&coins);
    assert!(coins.contains(&mias) && coins.contains(&rex.address("open")) && coins.matches(": 250").count() == 2);
    println!("\nrex could copy the words, but not the number and not who made it. ben asks mia, and she says: mine is \
        BOAT-1. so the other one is the fake.");

    println!("\nben wants to give 50 back to mia, and forgets the number:");
    ben.fails_aloud("wallet send-coin", &format!("BOAT {} 50", mias), "2 coins have this ticker");
    println!("\nhis wallet didn't guess, and sent nothing. with the number it works:");
    ben.does_aloud("wallet send-coin", &format!("BOAT-1 {} 50", mias));

    println!("\nanyone can look this up. it takes no wallet and no password:");
    let both = mia.sees("explorer coin", "BOAT", &["coin BOAT-1", "coin BOAT-2"]);
    mia.show(&mia.line("explorer coin", "BOAT"));
    print(&both);
    // This one isn't on the page, because it is for whoever makes a website.
    let json = mia.line("explorer coin", "BOAT-1").replace("explorer coin ", "explorer coin-json ");
    println!("\nand this is for somebody who makes a website and wants to show mia's coin. it is the \
        only line in here that isn't on the page:");
    mia.show(&json);
    let (is_done, text, problem) = mia.run(&json);
    assert!(is_done, "{}", problem);
    // This has to stay whole, so nothing in it is cut short.
    print!("{}", text);

    let line = mia.line("explorer coin", "").replace("explorer coin ", "explorer history ");
    let history = mia.run(&line).1;
    println!("\ncoins that people make are not private. this is what the ledger tells everyone about mia's gift, and below \
        it about the 10 LOOM that she paid ben:\n");
    // The first secret payment after the gift is hers. Only somebody who watched her can know that. If one says
    // what it pays out in the open, it isn't just a payment.
    let mut lines = history.lines().map(str::trim).skip_while(|line| !line.contains("250 of the coin BOAT-1"));
    println!("  {}", found(lines.next()));
    println!("  {}", found(lines.find(|line| line.contains("one of the hidden coins") && !line.contains("in public"))));

    // Only when all three machines have the last payment, their wallets can say what is there at the end.
    mia.coins(&[": 800\n"]);
    let claims = vec![mia.claim(), ben.claim(), rex.claim()];
    drop(giver);
    drop(machines);
    // The machines of the network notice that it is gone, and let go of their files.
    let start = Instant::now();
    while !(0..MACHINES as u16).all(|i| is_free(address.port() + i)) {
        if start.elapsed() > PATIENCE {
            give_up("the network didn't stop");
        }
        sleep(Duration::from_millis(50));
    }
    check_all(&network, &[&mia, &ben, &rex], claims);
    println!("\nwhat this doesn't do: it can't know who is honest. that one coin is older doesn't make it the real one, so \
        somebody has to tell you the number, and you have to trust them. everyone can see who made a coin, who sends it to \
        whom and how many. and all of this ran on one computer.");
}

/// Let somebody who believes no machine read what all of them left behind.
fn check_all(network: &TestNetwork, people: &[&Person], claims: Vec<Claim>) {
    let mut ledgers: Vec<(String, PathBuf)> =
        (0..MACHINES).map(|i| (format!("machine {}", i + 1), network.machine(i).join("ledger"))).collect();
    let own = |one: &&Person| (format!("the machine of {}", one.name), one.folder.join("my-machine").join("ledger"));
    ledgers.extend(people.iter().map(own));
    println!("\neverything is switched off. a checker that believes no machine reads all {} ledgers, and counts the coins \
        again by itself:\n", ledgers.len());
    let network = good(solana::network_file::Network::read(&network.machine(0).join("invitation")));
    let (sightings, proven, awake) = (vec![], vec![], vec![]);
    let verdict = judge(&Evidence { network: &network, ledgers, sightings, proven, claims, awake, patience: 0 });
    // Nobody watched the network while it ran, so it can't say anything about what was there before.
    let is_about_now = |line: &&String| !line.contains("ever went away") && !line.contains("the network went on");
    verdict.explain().iter().filter(is_about_now).for_each(|line| println!("  {}", line));
    assert!(verdict.is_good(), "the checker found something");
}
