//! Five machines are killed all at once while people pay each other, and come back with everything.
//! Then one of their files is damaged, and that machine gets what is missing from the others. Run
//! it with `cargo run --bin memory-demo`. It takes less than a minute, and makes new keys each time.
//!
//! Each machine is a process of its own, which is this same program with other arguments. So when
//! one is killed it has no time to put anything away, and only its files are left. That isn't
//! the same as a power failure, where the disk can lose what it hadn't confirmed. This can't
//! show that, except for one turn that it leaves half written by hand.
//!
//! With the name of a new folder after it, the files stay there, to look at them with
//! `check-ledger`. Otherwise they are thrown away at the end.

extern crate bincode;
extern crate serde_json;
extern crate solana;

use bincode::serialize;
use solana::accountant::Accountant;
use solana::check_up::CheckUp;
use solana::entry::Entry;
use solana::event::Event;
use solana::hash::Hash;
use solana::key_file;
use solana::ledger_file::LedgerFile;
use solana::machine::Machine;
use solana::mint::Mint;
use solana::network_file::Network;
use solana::node::{Clock, Node};
use solana::purse::Purse;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use std::collections::HashMap;
use std::env::{args, current_exe, temp_dir};
use std::fmt::Display;
use std::fs::{create_dir, read, read_dir, remove_dir_all, write, OpenOptions};
use std::io::{copy, sink, stdin, BufRead, BufReader, Error, ErrorKind, Lines, Result, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, ChildStdout, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const NAMES: [&str; 5] = ["alice", "bob", "carol", "dave", "the bank"];
const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;
const TURN: Duration = Duration::from_secs(1);
const PASSWORD: &str = "seven quiet otters";

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// What a machine says to the demo, and not to the person who watches.
const IS_ON: &str = "(on)";
const IS_WHOLE: &str = "(whole)";

/// The file starts with 15 bytes that are always the same, and then the name of the ledger.
const NAME_AT: usize = 15;

fn main() {
    let args: Vec<String> = args().skip(1).collect();
    if args.first().map_or(false, |arg| arg == "machine") {
        if let Err(err) = be_a_machine(&args[1..]) {
            println!("i can't go on: {}", err);
            exit(1);
        }
        return;
    }
    let kept = args.first().map(PathBuf::from);
    let folder = kept.clone().unwrap_or_else(|| temp_dir().join(format!("loomi-memory-{}", id())));
    // This fails if there is something already, because that could be somebody's ledger.
    good(create_dir(&folder));
    show(&folder);
    match kept {
        Some(_) => println!("the files are still in {}", folder.display()),
        None => good(remove_dir_all(&folder)),
    }
}

// What each of the five processes does.

fn ledger_of(folder: &Path, i: usize) -> PathBuf {
    folder.join(format!("ledger-{}", i + 1))
}

fn key_of(folder: &Path, i: usize) -> PathBuf {
    folder.join(format!("machine-{}.key", i + 1))
}

/// Be one machine, with nothing but what is in the folder, until the demo ends or kills it.
fn be_a_machine(args: &[String]) -> Result<()> {
    let wrong = |_| Error::new(ErrorKind::InvalidInput, "these arguments make no sense");
    let folder = Path::new(&args[0]);
    let i: usize = args[1].parse().map_err(|_| wrong(()))?;
    let start: u64 = args[2].parse().map_err(|_| wrong(()))?;
    let addrs: Vec<SocketAddr> = args[3..].iter().filter_map(|addr| addr.parse().ok()).collect();

    let network = Network::read(&folder.join("network"))?;
    let new_machine = || -> Result<Machine> {
        let machine = network.machine(key_file::open(&key_of(folder, i))?);
        machine.map_err(|_| Error::new(ErrorKind::InvalidData, "the opening isn't valid"))
    };
    let ledger = ledger_of(folder, i);
    let mut machine = new_machine()?;
    let mut is_hurt = false;
    let reopened = match machine.keep_ledger(&ledger) {
        Err(ref err) if err.kind() == ErrorKind::InvalidData => {
            println!("{}", err);
            is_hurt = true;
            machine = new_machine()?;
            let mended = machine.mend_ledger(&ledger)?;
            let aside = mended.aside.as_ref().and_then(|path| path.file_name());
            println!(
                "i can use the {} turns before that. {} good ones come after it, and those have to \
                 wait for what is missing. the damaged file is now called {}",
                mended.reopened.turns, mended.loose, aside.unwrap_or_default().to_string_lossy()
            );
            mended.reopened
        }
        result => result?,
    };
    if reopened.unfinished > 0 {
        println!("the last {} bytes were a turn that never got finished. nobody ever counted on it, \
            so i cut it off", reopened.unfinished);
    }
    if let (Some(settled), false) = (reopened.settled, is_hurt) {
        println!("i found {} turns in my file and checked them all. my votes say that turn {} is \
            settled", reopened.turns, settled);
    }
    machine.keep_promises(&folder.join(format!("promises-{}", i + 1)))?;

    let clock = Clock::new(UNIX_EPOCH + Duration::from_millis(start), TURN);
    let node = Node::start(machine, UdpSocket::bind(addrs[i])?, &addrs, clock)?;
    println!("{}", IS_ON);
    if is_hurt {
        let start = Instant::now();
        let turn = loop {
            let turn = node.look(|machine| last_settled(machine, network.opening.len()));
            if let Some(turn) = turn.filter(|turn| Some(*turn) >= reopened.settled) {
                break turn;
            }
            if start.elapsed() > PATIENCE {
                return Err(Error::new(ErrorKind::TimedOut, "nobody sent what is missing"));
            }
            sleep(Duration::from_millis(50));
        };
        println!("i got what was missing from the others. my ledger is whole again, up to turn {}",
            turn);
        println!("{}", IS_WHOLE);
    }
    // This ends when the demo does, whatever the reason. So no machine is ever left behind.
    copy(&mut stdin(), &mut sink())?;
    Ok(())
}

/// The last turn that is settled, if this machine has everything up to there.
fn last_settled(machine: &Machine, opening: usize) -> Option<u64> {
    let vote = machine.certain()?;
    let last = machine.history().get(opening + vote.slot as usize - 1)?;
    Some(vote.slot - 1).filter(|_| last.id == vote.id)
}

// What the demo does. It has the wallets, and can only talk to the machines over the network.

struct Running {
    process: Child,
    says: Lines<BufReader<ChildStdout>>,
}

struct Demo {
    folder: PathBuf,
    network: Network,
    addrs: Vec<SocketAddr>,
    /// When the first turn starts, in milliseconds since 1970.
    start: u64,
    machines: Vec<Running>,
    /// In the same order as `NAMES`.
    people: Vec<PublicKey>,
}

impl Demo {
    fn launch(&self, i: usize) -> Running {
        let mut command = Command::new(good(current_exe()));
        command.arg("machine").arg(&self.folder).arg(i.to_string()).arg(self.start.to_string());
        command.args(self.addrs.iter().map(|addr| addr.to_string()));
        let mut process = good(command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
        let says = process.stdout.take().expect("it was asked for");
        Running { process, says: BufReader::new(says).lines() }
    }

    fn start_all(&mut self) {
        self.machines = (0..MACHINES).map(|i| self.launch(i)).collect();
        (0..MACHINES).for_each(|i| self.listen(i, IS_ON));
    }

    /// Print what a machine says about itself, up to this.
    fn listen(&mut self, i: usize, end: &str) {
        for line in &mut self.machines[i].says {
            let line = good(line);
            if line == end {
                return;
            }
            println!("  machine {}: {}", i + 1, line);
        }
        give_up("a machine stopped by itself");
    }

    /// On Linux this is the signal that a program can't catch or put off.
    fn kill_all(&mut self) {
        self.machines.iter_mut().for_each(|machine| good(machine.process.kill()));
        self.machines.iter_mut().for_each(|machine| {
            good(machine.process.wait());
        });
        self.machines.clear();
    }

    /// Someone who only talks to this machine.
    fn visitor(&self, i: usize) -> Visitor {
        good(Visitor::new(self.network.stakes(), &self.addrs[i..i + 1]))
    }

    /// The whole history that this one machine sends, with proof.
    fn history_of(&self, i: usize) -> Vec<Entry> {
        let visitor = self.visitor(i);
        found(visitor.whole_history(&self.network.opening, HASHES_PER_TURN, PATIENCE))
    }

    /// Wait until this one machine can prove it, and not just some of them.
    fn wait_for(&self, i: usize, event: &Event) {
        let (visitor, start) = (self.visitor(i), Instant::now());
        while visitor.find(&event.seal()).is_none() {
            if start.elapsed() > PATIENCE {
                give_up("this took too long");
            }
        }
    }

    /// Read a saved ledger the way `check-ledger` does. It needs no machine to be on.
    fn check(&self, i: usize) -> CheckUp {
        let reader = self.network.machine(KeyPair::new()).expect("the opening is valid");
        good(reader.check_ledger(&ledger_of(&self.folder, i)))
    }

    /// The part of a saved history that can't be undone.
    fn settled<'a>(&self, saved: &'a CheckUp) -> &'a [Entry] {
        match saved.settled {
            Some((turn, true)) => &saved.history[..saved.opening + turn as usize + 1],
            _ => &saved.history[..saved.opening],
        }
    }

    /// Everyone starts from the file of their wallet, with their password.
    fn wallets(&self) -> Vec<Wallet> {
        let open = |name: &&str| {
            let path = self.wallet_file(name);
            let (seed, stakes) = (self.network.seed, self.network.stakes());
            good(Wallet::open_locked(&path, PASSWORD, seed, stakes, &self.addrs))
        };
        NAMES[..4].iter().map(open).collect()
    }

    fn wallet_file(&self, name: &str) -> PathBuf {
        self.folder.join(format!("wallet-{}", name))
    }

    fn purse(&self, wallet: &Wallet) -> Purse {
        found(wallet.purse(&self.network.opening, HASHES_PER_TURN, PATIENCE))
    }

    /// Do every payment in this history again, and say who has what after that.
    fn money(&self, history: &[Entry]) -> (String, i64) {
        let acc = Accountant::replay(history, &self.network.seed, None);
        let acc = acc.expect("the ledger doesn't add up");
        let parts: Vec<_> = NAMES.iter().zip(&self.people)
            .map(|(name, key)| format!("{} {}", name, acc.get_balance(key).unwrap_or(0)))
            .collect();
        let all = acc.balances.values().sum::<i64>() + acc.hidden_total as i64;
        (format!("{}, and {} is hidden", parts.join(", "), acc.hidden_total), all)
    }
}

fn has(entries: &[Entry], event: &Event) -> bool {
    entries.iter().any(|entry| entry.events.contains(event))
}

fn good<T, E: Display>(result: ::std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up("this took too long"))
}

fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    exit(1);
}

/// Ports for the machines, which they can use again after a restart. Systems give the ones above
/// 32768 to whoever asks for any port, so one of those could be taken in the meantime.
fn free_addrs() -> Vec<SocketAddr> {
    let first = 20_000 + (id() % 10_000) as u16;
    let addrs = (first..32_768).map(|port| SocketAddr::from(([127, 0, 0, 1], port)));
    addrs.filter(|addr| UdpSocket::bind(addr).is_ok()).take(MACHINES).collect()
}

fn show(folder: &Path) {
    let mint = Mint::new(1_000);
    let keys = (0..MACHINES).map(|i| good(key_file::create(&key_of(folder, i))).pubkey());
    let stakes: HashMap<PublicKey, i64> = keys.map(|key| (key, 10)).collect();
    let network = Network::new(mint.seed(), mint.create_entries(), &stakes, HASHES_PER_TURN);
    good(network.write(&folder.join("network")));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("it is after 1970");
    let mut demo = Demo {
        folder: folder.to_path_buf(),
        network,
        addrs: free_addrs(),
        start: now.as_secs() * 1_000 + now.subsec_millis() as u64,
        machines: vec![],
        people: vec![],
    };

    println!("five machines start, each as a program of its own, with its own files.");
    demo.start_all();
    let wallets = demo.wallets();
    demo.people = wallets.iter().map(|wallet| wallet.pubkey()).collect();
    demo.people.push(mint.pubkey());
    let bank = {
        let (seed, stakes) = (demo.network.seed, demo.network.stakes());
        good(Wallet::new(mint.keypair(), seed, stakes, &demo.addrs))
    };

    println!("\nthe bank pays alice, bob and carol 100 each. they hide 160 of it, in eight coins.");
    let gifts: Vec<Event> = wallets[..3].iter().map(|to| bank.pay(to.pubkey(), 100)).collect();
    gifts.iter().for_each(|gift| {
        found(bank.prove(gift, PATIENCE));
    });
    let hide = [(0, 40), (0, 20), (0, 10), (1, 30), (1, 10), (1, 5), (2, 30), (2, 15)];
    let hidden: Vec<Event> = hide.iter().map(|(who, tokens)| wallets[*who].hide(*tokens)).collect();
    hidden.iter().for_each(|event| {
        found(bank.prove(event, PATIENCE));
    });
    let (alice, dave) = (&wallets[0], &wallets[3]);
    let secret = found(alice.pay_hidden(&demo.purse(alice), &dave.hidden_address(), 35));
    found(alice.prove(&secret, PATIENCE));
    println!("  alice pays dave 35 in secret, and has proof that it is settled.");
    let daves = demo.purse(dave);
    println!("  dave's wallet finds {}.", daves.total());

    println!("\nnow they all pay at once.");
    let pay = |i: usize| {
        let (from, to) = (i % 3, (i + 1) % 3);
        wallets[from].pay(wallets[to].pubkey(), 1 + from as i64)
    };
    let proven: Vec<Event> = (0..6).map(&pay).collect();
    proven.iter().for_each(|event| {
        found(bank.prove(event, PATIENCE));
    });
    let mut open = vec![];
    for i in 6..18 {
        open.push(pay(i));
        if i == 11 {
            let bob = wallets[1].hidden_address();
            open.push(found(dave.pay_hidden(&daves, &bob, 12)));
        }
        // All of them together take longer than a turn, so some may be written down in time.
        sleep(TURN / 10);
    }
    println!("  {} payments are on their way. {} have proof. the other {} were only just handed in, \
        and one of those is dave paying bob 12 in secret.",
        proven.len() + open.len(), proven.len(), open.len());

    demo.kill_all();
    println!("\nall five are killed, in the middle of that. no machine is on any more, and what \
        they had in their heads is gone. this is what is on their disks:");
    drop(wallets);
    let saved: Vec<CheckUp> = (0..MACHINES).map(|i| demo.check(i)).collect();
    for (i, saved) in saved.iter().enumerate() {
        let settled = demo.settled(saved);
        println!("  machine {}: settled up to turn {}. {}",
            i + 1, settled.len() as i64 - saved.opening as i64 - 1, demo.money(settled).0);
    }
    // A proof takes the word of more than two thirds of them, so four of these five.
    let with_all = saved.iter()
        .filter(|saved| proven.iter().chain(Some(&secret)).all(|event| has(&saved.history, event)))
        .count();
    assert!(with_all * 3 > MACHINES * 2, "a payment with proof is gone");
    let on_disk = open.iter().filter(|event| saved.iter().any(|saved| has(&saved.history, event)));
    println!("  all {} payments with proof are on every disk that counts: {} of 5 have them, and it \
        takes 4. of the other {}, {} got to a disk in time.",
        proven.len(), with_all, open.len(), on_disk.count());

    println!("\nsomebody could walk off with all of these disks now.");
    let files: Vec<Vec<u8>> = good(read_dir(folder)).map(|file| good(read(good(file).path()))).collect();
    let address = serialize(&demo.wallets()[3].hidden_address()).unwrap();
    let keys = address.chunks(32).chain(Some(&demo.people[3][..]));
    for key in keys {
        // Some of the files have a key as numbers in a text.
        let text = serde_json::to_string(key).unwrap();
        let text = text.trim_matches(|c| c == '[' || c == ']').as_bytes();
        let is_in = |file: &Vec<u8>, key: &[u8]| file.windows(key.len()).any(|part| part == key);
        assert!(!files.iter().any(|file| is_in(file, key) || is_in(file, text)), "dave is in there");
    }
    println!("  dave isn't in any of the {} files, although he got paid. who paid openly, and who \
        hid how much, is in there for anyone to read.", files.len());
    match key_file::open_locked(&demo.wallet_file("dave"), "password") {
        Err(err) => println!("  they try to open dave's wallet with a wrong password: {}.", err),
        Ok(_) => give_up("a wrong password opened a wallet"),
    }

    if saved[1].unfinished == 0 {
        println!("\nlosing power can also leave a turn half written. that didn't happen just now, so \
            i put the first 200 bytes of a turn at the end of machine 2's file by hand.");
        let path = ledger_of(folder, 1);
        let bytes = good(read(&path));
        let first = NAME_AT + 32;
        let mut file = good(OpenOptions::new().append(true).open(&path));
        good(file.write_all(&bytes[first..first + 200]));
    }

    println!("\nall five are started again. all they have is their files.");
    let restart = Instant::now();
    demo.start_all();
    let wallets = demo.wallets();
    let why = match demo.purse(&wallets[3]).total() {
        35 => "all 35, because what he paid bob isn't settled yet",
        23 => "23 of the 35, because the 12 for bob were settled in time",
        _ => give_up("dave has the wrong amount"),
    };
    println!("  the wallets are opened again too. dave's wallet finds his hidden money again: {}.",
        why);
    println!("  what had no proof is handed in once more. if it was written down after all, it still \
        counts only once.");
    open.iter().for_each(|event| bank.hand_in(event));
    open.iter().for_each(|event| {
        found(bank.prove(event, PATIENCE));
    });
    println!("  now all {} have proof, {} seconds after the start.",
        proven.len() + open.len(), restart.elapsed().as_secs());
    for (i, saved) in saved.iter().enumerate() {
        open.iter().for_each(|event| demo.wait_for(i, event));
        let (now, before) = (demo.history_of(i), demo.settled(saved));
        assert!(now.starts_with(before), "machine {} has another history now", i + 1);
        println!("  machine {} still has every turn it had settled, and now {}",
            i + 1, demo.money(&now).0);
    }

    println!("\nmachine 3 is killed alone, and somebody changes one byte in its ledger. it is in the \
        turn where alice paid dave.");
    good(demo.machines[2].process.kill());
    good(demo.machines[2].process.wait());
    let path = ledger_of(folder, 2);
    let mut bytes = good(read(&path));
    let name = Hash::clone_from_slice(&bytes[NAME_AT..NAME_AT + 32]);
    let (file, contents) = good(LedgerFile::open(&path, &name));
    drop(file);
    let turn = contents.turns.iter().find(|(_, saved)| has(&saved.turn.entries, &secret));
    let place = found(turn).0 as usize + 500;
    let before = bytes[place];
    bytes[place] ^= 1;
    good(write(&path, &bytes));
    println!("  byte {} of {} was {}, and now it is {}.", place, bytes.len(), before, bytes[place]);

    let (bob, carol) = (&wallets[1], &wallets[2]);
    let last = found(bob.pay_hidden(&demo.purse(bob), &carol.hidden_address(), 20));
    found(bob.prove(&last, PATIENCE));
    println!("  meanwhile bob pays carol 20 in secret, and the other four settle it.");
    println!("machine 3 is started again.");
    demo.machines[2] = demo.launch(2);
    demo.listen(2, IS_ON);
    demo.listen(2, IS_WHOLE);
    (0..MACHINES).for_each(|i| demo.wait_for(i, &last));
    let purses: Vec<u64> = wallets.iter().map(|wallet| demo.purse(wallet).total()).collect();
    let amounts: Vec<_> = NAMES.iter().zip(&purses)
        .map(|(name, total)| format!("{} {}", name, total))
        .collect();
    println!("  what each wallet finds in its own hidden purse: {}.", amounts.join(", "));

    demo.kill_all();
    println!("\nall five are killed once more, and every file is checked from the first byte to the \
        last. this is what the check says about machine 3:");
    let saved: Vec<CheckUp> = (0..MACHINES).map(|i| demo.check(i)).collect();
    saved[2].explain().iter().for_each(|line| println!("  - {}", line));
    // One may have heard the last votes a moment before another.
    let shared = saved.iter().map(|saved| demo.settled(saved).len()).min().unwrap();
    let history = &saved[0].history[..shared];
    for (i, saved) in saved.iter().enumerate() {
        assert!(saved.is_whole(), "the ledger of machine {} isn't whole", i + 1);
        assert!(saved.history[..shared] == *history, "machine {} has another history", i + 1);
        let mut payments = proven.iter().chain(&open).chain(Some(&secret)).chain(Some(&last));
        assert!(payments.all(|event| has(&saved.history, event)), "a payment is gone");
    }
    let (money, all) = demo.money(history);
    println!("all five files are whole and tell the same {} turns: {}.",
        shared - demo.network.opening.len(), money);
    assert_eq!(all, mint.tokens, "money appeared or was lost");
    assert_eq!(purses.iter().sum::<u64>(), saved[0].hidden_total, "the purses don't add up");
    println!("money at the start: {}. money now: {}.", mint.tokens, all);
    println!("\nall of this ran on one computer with one disk. five real ones, and a real power \
        failure, still have to show the same.");
}
