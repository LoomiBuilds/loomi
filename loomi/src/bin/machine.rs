//! One machine of a network, with a folder of its own. To join a network that is running, all it
//! takes is the address of any machine in it, and the name of the network:
//!
//!     cargo run --bin machine join <folder> <address> <name>
//!
//! That makes the machine if there is none in this folder, and switches it on. The name has to come
//! from somebody you trust, and the machine at that address doesn't have to be one of those. A
//! machine that comes in like this has everything, and wallets can use it, but it has no stake, so
//! it can't write or vote until somebody puts up money for it. The others see its address.
//!
//! If it gets another address, this tells it. The others hear of it from the machine itself, when it
//! starts again:
//!
//!     cargo run --bin machine move <folder> <address>
//!
//! These are for the machines that a network starts with:
//!
//!     cargo run --bin machine new <folder> <address>        make a new one
//!     cargo run --bin machine join <folder> <invitation>    tell it which network it is in
//!     cargo run --bin machine start <folder>                switch it on
//!
//! Before anyone can join, one person has to open the network. They collect the cards of all
//! machines, and get the first money in a wallet:
//!
//!     cargo run --bin machine open <invitation> <wallet> <money> <card> <card> ...
//!
//! The money and every other amount can be a number of threads, or looms such as 1000loom, in one word. A market in this network
//! counts 5,000 LOOM from the start, so with much less money than that, no price in it ever moves.
//!
//! With the words `fee 2` after the money, everything that is written costs 2 in this network, or more if
//! it is big. Without that anyone can fill it up for free. See `fee`.
//!
//! With the words `stake 1000 reward 40` there too, each of these machines puts up 1000, and those that
//! are on share up to 40 new tokens in each period of ten minutes. A machine that comes later can get a
//! say then, with `wallet stake`, and one that lies loses what it put up. See `stake_book`. Without
//! those words, only the first machines ever have a say.
//!
//! With the words `gift 100` there, somebody can hand out test money in this network, 100 to each who asks:
//!
//!     cargo run --bin machine start <folder> tap <wallet>
//!
//! This machine gives away all the money in that wallet, until nothing is left. It hides it first, and gives
//! one gift every five turns at most, see `tap`. The key of the wallet is in the memory of this program for as
//! long as it runs. So it should be a wallet with nothing else in it. Use a machine that has a stake, because
//! all others know those.
//!
//! With the words `door 127.0.0.1:8080` after it, `start` also opens a small door for websites at that address, see `door`. A browser
//! can ask there what is in the ledger, and hand in what somebody signed. The machine never gets a key that way, and it
//! keeps no list of who asks. Nobody has a door who doesn't say so.
//!
//! The door also has a page with a wallet in it, for people who don't want to install anything: http://127.0.0.1:8080/wallet.
//! To put that page on a website, make a file of it. Say where browsers can reach the door, and how the file should be called:
//!
//!     cargo run --bin machine page <folder> https://wallet.example wallet.html
//!
//! With the word `aloud` after it, `start` makes a machine that tells everyone at once what its
//! wallets hand in, so that all of them know where it came from. That is only there to compare.
//!
//! A new network opens with the newest rules that this program knows. When it gets new ones later, every machine says so an hour or so before. One whose program doesn't know
//! them stops when they start, and says why. With the new program, `start` goes on from there. See
//! `versions`.
//!
//! An address is where the others can reach it, such as 127.0.0.1:4001. On a rented server, that is the address
//! that it has on the internet, also if the server itself has another one, see `road`. It runs until somebody
//! stops it. That can be done at any moment and in any way, and `start` goes on from there.

extern crate solana;

use solana::browser_page;
use solana::door::Door;
use solana::finding::explain;
use solana::hash::hash;
use solana::home::{Card, Home, Invitation};
use solana::key_file;
use solana::machine::Machine;
use solana::password;
use solana::spelled;
use solana::signature::KeyPair;
use solana::stake_book::stakes_in;
use solana::stamp::PERIOD;
use solana::tap::EVERY;
use solana::pool::FIRST_LOOMS;
use solana::threads::{self, test_threads, threads};
use solana::versions::{explain_change, explain_stop, VERSION};
use std::env::args_os;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Result, Write};
use std::net::SocketAddr;
use std::path::Path;
use std::process::exit;
use std::thread::sleep;
use std::time::Duration;

/// How often it looks whether there is something to tell.
const PAUSE: Duration = Duration::from_millis(200);

/// How long to wait for the machine that it wants to join at.
const PATIENCE: Duration = Duration::from_secs(10);

/// If nothing is written, it still shows that it is alive after this many turns.
const QUIET_TURNS: usize = 30;

/// If the open money of the tap is still there after this many turns, hide it again.
const FILL_AGAIN: u64 = 30;

/// What this ends with when the program doesn't know the rules any more. Whatever started it can tell that
/// it is no use to try again.
pub const TOO_OLD: i32 = 3;

/// And this when something in it broke that it can't mend by itself.
const BROKEN: i32 = 4;

#[allow(dead_code)]
fn main() {
    run(&args_os().skip(1).collect::<Vec<_>>());
}

/// Do what these words say. `spy-demo` uses this too.
pub fn run(args: &[OsString]) {
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str().unwrap_or("")).collect();
    let done = match (words.first(), args.len()) {
        (Some(&"new"), 3) => new(Path::new(&args[1]), words[2]),
        (Some(&"join"), 3) => join(Path::new(&args[1]), Path::new(&args[2])),
        (Some(&"join"), 4) => join_at(Path::new(&args[1]), words[2], words[3]),
        (Some(&"move"), 3) => move_to(Path::new(&args[1]), words[2]),
        (Some(&"page"), 4) => page(Path::new(&args[1]), words[2], Path::new(&args[3])),
        (Some(&"start"), n) if n >= 2 && Extras::read(&args[2..]).is_some() => {
            Extras::read(&args[2..]).map_or(Ok(()), |extras| start_with(Path::new(&args[1]), &extras))
        }
        (Some(&"open"), n) if n > 4 => {
            let (rules, count) = Rules::read(&words[4..]);
            open(Path::new(&args[1]), Path::new(&args[2]), words[3], &rules, &args[4 + count..])
        }
        _ => {
            eprintln!("say one of these: join <folder> <address> <name>, new <folder> <address>, \
                join <folder> <invitation>, start <folder>, move <folder> <address>, or open \
                <invitation> <wallet> <money> <card> <card> ... to make everything cost a little there, \
                say fee <number> after the money. to let others get a say later, say stake <number> \
                reward <number> there. to let somebody hand out test money, say gift <number> there, and \
                then start <folder> tap <wallet>. to answer websites too, say start <folder> door <address>, such as \
                127.0.0.1:8080. to put a wallet on a website, say page <folder> <address of the door> <file>.");
            exit(2);
        }
    };
    if let Err(err) = done {
        eprintln!("this didn't work: {}", err);
        exit(1);
    }
}

/// What somebody says after `start` and the folder.
#[derive(Default)]
struct Extras<'a> {
    is_aloud: bool,
    tap: Option<&'a Path>,
    door: Option<&'a str>,
}

impl<'a> Extras<'a> {
    /// None if it makes no sense, or says something twice.
    fn read(words: &'a [OsString]) -> Option<Self> {
        let (mut extras, mut words) = (Extras::default(), words.iter());
        while let Some(word) = words.next() {
            match word.to_str()? {
                "aloud" if !extras.is_aloud => extras.is_aloud = true,
                "tap" if extras.tap.is_none() => extras.tap = Some(Path::new(words.next()?)),
                "door" if extras.door.is_none() => extras.door = Some(words.next()?.to_str()?),
                _ => return None,
            }
        }
        Some(extras)
    }
}

/// What somebody says about a new network after the money.
#[derive(Default)]
struct Rules<'a> {
    price: Option<&'a str>,
    stake: Option<&'a str>,
    reward: Option<&'a str>,
    gift: Option<&'a str>,
}

impl<'a> Rules<'a> {
    /// Returns how many words that were, too.
    fn read(words: &[&'a str]) -> (Self, usize) {
        let mut rules = Rules::default();
        let mut count = 0;
        for pair in words.chunks(2).filter(|pair| pair.len() == 2) {
            match pair[0] {
                "fee" => rules.price = Some(pair[1]),
                "stake" => rules.stake = Some(pair[1]),
                "reward" => rules.reward = Some(pair[1]),
                "gift" => rules.gift = Some(pair[1]),
                _ => break,
            }
            count += 2;
        }
        (rules, count)
    }
}

/// None if nobody said it.
fn read_number(text: Option<&str>, problem: &str) -> Result<Option<u64>> {
    let read = |text: &str| {
        let number = threads::typed(text).filter(|number| *number <= i64::max_value() as u64);
        number.ok_or_else(|| Error::new(ErrorKind::InvalidInput, problem))
    };
    text.map(read).transpose()
}

fn read_address(text: &str) -> Result<SocketAddr> {
    let problem = "an address looks like 127.0.0.1:4001";
    text.parse().map_err(|_| Error::new(ErrorKind::InvalidInput, problem))
}

fn new(folder: &Path, address: &str) -> Result<()> {
    let address = read_address(address)?;
    let home = Home::create(folder, address)?;
    println!("this machine lives in {} now, and others can reach it at {}.",
        folder.display(), home.card().address);
    println!("give the file called card to whoever makes the invitation. the file called key is \
        its secret, so give that to nobody.");
    Ok(())
}

fn move_to(folder: &Path, address: &str) -> Result<()> {
    let mut home = Home::open(folder)?;
    let old = home.card().address;
    home.move_to(read_address(address)?)?;
    println!("this machine was at {}, and is at {} from the next start on. it tells the others by \
        itself then. as long as it still runs, it is at the old address.", old, home.card().address);
    Ok(())
}

fn open(
    paper: &Path,
    wallet: &Path,
    tokens: &str,
    rules: &Rules,
    cards: &[OsString],
) -> Result<()> {
    // Look at everything first, so that a mistake doesn't leave half of it behind.
    if paper.exists() {
        let problem = "there is a file with the name of the invitation already";
        return Err(Error::new(ErrorKind::AlreadyExists, problem));
    }
    let problem = "how much money there is has to be a number above 0";
    let tokens = read_number(Some(tokens), problem)?.filter(|tokens| *tokens > 0)
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, problem))? as i64;
    let price = read_number(rules.price, "the fee has to be a number, or 0 for none")?.unwrap_or(0);
    let stake = read_number(rules.stake, "what each machine puts up has to be a number")?;
    let reward = read_number(rules.reward, "the reward has to be a number, or 0 for none")?;
    let gift = read_number(rules.gift, "how much a gift is has to be a number")?;
    if gift.map_or(false, |gift| gift <= price) {
        let problem = "a gift has to be more than what a payment costs";
        return Err(Error::new(ErrorKind::InvalidInput, problem));
    }
    if stake.is_none() && reward.is_some() {
        let problem = "with nothing at stake there is no reward. say how much each machine puts up";
        return Err(Error::new(ErrorKind::InvalidInput, problem));
    }
    let reward = reward.unwrap_or(0);
    let cards: Result<Vec<Card>> = cards.iter().map(|card| Card::read(Path::new(card))).collect();
    let cards = cards?;
    Invitation::check_machines(&cards)?;

    let is_old = wallet.exists();
    println!("{} for {}. it can be seen while you type:",
        if is_old { "the password" } else { "choose a password" }, wallet.display());
    let owner = key_file::open_or_create_locked(wallet, &password::ask()?)?;
    let invitation = match stake {
        Some(stake) => {
            Invitation::open_with_stakes(&owner, tokens, cards, price, stake as i64, reward)?
        }
        None => Invitation::open_with_price(&owner, tokens, cards, price)?,
    };
    let invitation = match gift {
        Some(gift) => invitation.with_gift(gift)?,
        None => invitation,
    };
    invitation.write(paper)?;

    println!("this network has {} machines. it can go on as long as {} of them are on.",
        invitation.machines.len(), invitation.needed());
    if let Some(stake) = stake {
        println!("{} has {}. if that file or its password is lost, so is the money.",
            wallet.display(), threads(tokens));
        println!("each machine puts up {} besides that. one that lies loses it, and those that are on \
            share up to {} every {} turns, and those are new. others can put up money later, and get a say \
            too.", threads(stake), threads(reward), PERIOD);
    } else {
        println!("all the money there will ever be is {}, and it is in {}. if that file or its \
            password is lost, so is the money.", threads(tokens), wallet.display());
    }
    if price > 0 {
        println!("a payment costs {} here, open or in secret, and more if it is big or while the network \
            is full. nobody gets that money, it is gone. so nobody can fill this network up for free.", threads(price));
    }
    if let Some(gift) = gift {
        println!("somebody can hand out test money here, {} to each who asks. to give away what is in {}, say \
            start <folder> tap {}. the money is worth nothing.", test_threads(gift), wallet.display(), wallet.display());
    }
    println!("version {} of the rules counts here from the first turn on, so no payment in secret can show \
        which coin it uses, and people can give the coins that they make a name, and open a market for them.", VERSION);
    if (tokens as u64) < FIRST_LOOMS {
        println!("every market counts {} from the start, and that is more than there is in {}. so prices will hardly move here. \
            to open a network with more, say the money like 1000000loom.", threads(FIRST_LOOMS), wallet.display());
    }
    if is_old {
        println!("this wallet was there already. every payment says which network it is for, so \
            nothing that you pay in one could be used again in the other one.");
    }
    println!("somebody who comes later only needs the address of any machine that is on, and the \
        name of this network:");
    println!("  {}", spelled::network(&invitation.name()));
    println!("give {} to everyone who has one of these machines. everyone can see in it how much money there \
        is, the public key of whoever has it, and the addresses of the machines.",
        paper.display());
    Ok(())
}

fn join(folder: &Path, invitation: &Path) -> Result<()> {
    let invitation = Invitation::read(invitation)?;
    Home::open(folder)?.join(&invitation)?;
    println!("this machine is in a network of {} now. it can be started.",
        invitation.machines.len());
    Ok(())
}

fn join_at(folder: &Path, door: &str, name: &str) -> Result<()> {
    let wrong = |problem| Error::new(ErrorKind::InvalidInput, problem);
    let (door, name) = (read_address(door)?, spelled::read_network(name).map_err(wrong)?);
    // If there is a machine already, it has to be a good one. If not, wait until it can join.
    let old = if folder.exists() { Some(Home::open(folder)?) } else { None };
    let invitation = Invitation::ask(door, &name, PATIENCE)?;
    println!("the machine at {} is in the network with this name.", door);
    let is_new = old.is_none();
    let mut home = match old {
        Some(home) => home,
        None => {
            let home = Home::create_near(folder, door)?;
            println!("your machine lives in {} now, and others can reach it at {}. the next time, \
                say start {}.", folder.display(), home.card().address, folder.display());
            home
        }
    };
    home.join_at(&invitation, door)?;
    loop {
        match start(folder, false, None, None) {
            // Nobody has heard of a new machine yet, so it can still go somewhere else. An old one stays where
            // its owner put it.
            Err(ref err) if is_new && err.kind() == ErrorKind::AddrInUse => {
                home.move_near(door)?;
                println!("another program was quicker and took that address. so others can reach your machine at {}.",
                    home.card().address);
            }
            done => return done,
        }
    }
}

/// Make a file with a wallet in it, for a website.
fn page(folder: &Path, door: &str, file: &Path) -> Result<()> {
    if !browser_page::is_door(door) {
        let problem = "say where browsers reach the door, such as https://wallet.example, with nothing behind it";
        return Err(Error::new(ErrorKind::InvalidInput, problem));
    }
    let name = spelled::network(&Home::open(folder)?.invitation()?.name());
    let text = browser_page::page(&name, Some(door));
    // It never writes over something.
    OpenOptions::new().write(true).create_new(true).open(file)?.write_all(text.as_bytes())?;
    let print: String = hash(text.as_bytes()).iter().map(|byte| format!("{:02x}", byte)).collect();
    println!("{} is a wallet for {}, and it talks to {}.\nits fingerprint (sha-256) is {}\n\n{}", file.display(), name, door, print,
        browser_page::GUIDE);
    Ok(())
}

fn start_with(folder: &Path, extras: &Extras) -> Result<()> {
    let door = extras.door.map(read_address).transpose()?;
    let tap = extras.tap.map(open_tap).transpose()?;
    start(folder, extras.is_aloud, tap, door)
}

fn open_tap(wallet: &Path) -> Result<KeyPair> {
    if !wallet.exists() {
        let problem = format!("there is no wallet called {}", wallet.display());
        return Err(Error::new(ErrorKind::NotFound, problem));
    }
    println!("the password for {}. it can be seen while you type:", wallet.display());
    key_file::open_locked(wallet, &password::ask()?)
}

/// `testnet` uses this too. It only comes back if something went wrong.
pub fn start(folder: &Path, is_aloud: bool, tap: Option<KeyPair>, door: Option<SocketAddr>) -> Result<()> {
    let home = Home::open(folder)?;
    if is_aloud {
        println!("this machine tells everyone at once what a wallet hands in. so all of them can \
            tell that it came from here. use this only to compare.");
    }
    let node = home.start_with(is_aloud, tap.as_ref(), |line| println!("{}", line))?;
    let invitation = home.invitation()?;
    let clock = invitation.clock();
    let opening = invitation.network.opening.len();
    println!("it is on, at {}.", node.addr());
    // Where stakes are in the ledger, this can change.
    let is_open = invitation.network.opening.get(1).and_then(stakes_in).is_some();
    let key = home.card().key;
    let look = || node.look(|machine| match machine.staked().contains(&key) {
        true => machine.stake(&key),
        false => 0,
    });
    let mut say = if is_open { look() } else { 0 };
    if say > 0 {
        println!("it has a say, with a stake of {}.", threads(say));
    } else if is_open || !invitation.has_stake(home.card()) {
        println!("it has no stake, so it can't write or vote. it checks everything, and your wallet \
            can use it.");
    }
    if is_open && say == 0 {
        println!("to give it a say, put up some money: wallet stake <wallet> {} <amount>",
            folder.display());
    }
    if tap.is_some() {
        println!("it hands out test money, {} at a time, and one gift every {} turns at most. it isn't told \
            who gets one, and keeps no list.", test_threads(invitation.gift.unwrap_or(0)), EVERY);
    }
    let mut door = match door {
        Some(address) => Some(Door::open(address, node.guest(), invitation.clone(), key).map_err(|err| {
            Error::new(err.kind(), format!("the door for websites can't be at {}: {}", address, err))
        })?),
        None => None,
    };
    if let Some(ref door) = door {
        println!("it has a door for websites, at http://{}. it keeps no list of who asks, and never asks for a key.", door.address());
        println!("there is a wallet for people in it: open http://{}/wallet in a browser.", door.address());
        if !door.address().ip().is_loopback() {
            println!("what goes through that door isn't locked. so put a server in front of it that speaks https, and see to it \
                that this one keeps no list of addresses either.");
        }
    }
    println!("anyone who should join can say: join <folder> {} {}",
        node.addr(), spelled::network(&invitation.name()));
    // What is settled stays like that, so it never has to be counted again.
    let (mut turns, mut count, mut told) = (0, 0, None);
    let mut told_change = None;
    let (mut filled, mut told_left) = (None, None);
    loop {
        if let (Some(key), Some(now)) = (tap.as_ref(), clock.turn()) {
            if filled.map_or(true, |turn| now >= turn + FILL_AGAIN) {
                let coins = node.look(|machine| machine.fill_tap(key, now));
                if !coins.is_empty() {
                    println!("it hides its open money in {} coins, to give from.", coins.len());
                    node.submit_all(coins);
                    filled = Some(now);
                }
            }
            let left = node.look(|machine| machine.tap().map(|tap| tap.total()));
            // While it is hiding its money, nothing is there yet. That isn't the end of it.
            if left != told_left && (left > Some(0) || told_left.is_some()) {
                println!("it has {} left to give.", test_threads(left.unwrap_or(0)));
                told_left = left;
            }
        }
        if !node.is_running() {
            eprintln!("something in this machine broke, so it stops here. what it saved is still in {}. start it \
                again, and please tell whoever makes this program.", folder.display());
            exit(BROKEN);
        }
        if door.as_ref().map_or(false, |door| !door.is_open()) {
            eprintln!("the door for websites is closed, because something in it broke. the machine goes on. to open the door again, \
                start the machine again.");
            door = None;
        }
        let (known, change, stopped) = node.look(|machine| {
            (machine.knows_version(), machine.settled_change(), machine.too_old())
        });
        if let Some(stopped) = stopped {
            eprintln!("{}", explain_stop(stopped, known));
            drop(door);
            node.stop();
            exit(TOO_OLD);
        }
        if change.is_some() && change != told_change {
            change.into_iter().for_each(|change| println!("{}", explain_change(change, known)));
            told_change = change;
        }
        for news in node.take_news() {
            println!("{}", news.explain());
        }
        for (from, finding) in node.take_findings() {
            println!("{}", explain(&from, &finding));
        }
        let new_say = if is_open { look() } else { say };
        if new_say != say {
            match new_say {
                0 => println!("it has no say any more, so you can switch it off."),
                stake if stake < say => println!("its stake went down to {}. a machine that is off \
                    for long loses a little, and so does one that asks for some of it.", threads(stake)),
                stake => println!("it has a say, with a stake of {}. leave it on, because it loses a \
                    little when it is off for long.", threads(stake)),
            }
            say = new_say;
        }
        if let Some((now, more)) = node.look(|machine| settled_since(machine, opening, turns)) {
            turns = now;
            count += more;
            if more > 0 || told.map_or(true, |before| now >= before + QUIET_TURNS) {
                println!("settled up to turn {}. things written in it: {}", now - 1, count);
                told = Some(now);
            }
        }
        sleep(PAUSE);
    }
}

/// How many turns can't be undone any more, and how many things were written down in the ones
/// after `turns`. None if there are no new ones, or if this machine doesn't have them all.
fn settled_since(machine: &Machine, opening: usize, turns: usize) -> Option<(usize, usize)> {
    let vote = machine.certain()?;
    let now = vote.slot as usize;
    let entries = machine.history().get(opening + turns..opening + now)?;
    entries.last().filter(|last| last.id == vote.id)?;
    Some((now, entries.iter().map(|entry| entry.events.len()).sum()))
}
