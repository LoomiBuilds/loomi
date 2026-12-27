//! One machine of a network, with a folder of its own:
//!
//!     cargo run --bin machine new <folder> <address>        make a new one
//!     cargo run --bin machine join <folder> <invitation>    tell it which network it is in
//!     cargo run --bin machine start <folder>                switch it on
//!
//! An address is where the others can reach it, such as 127.0.0.1:4001. It runs until somebody
//! stops it. That can be done at any moment and in any way, and `start` goes on from there.

extern crate solana;

use solana::home::{Home, Invitation};
use solana::machine::Machine;
use std::env::args_os;
use std::ffi::OsString;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::process::exit;
use std::thread::sleep;
use std::time::Duration;

/// How often it looks whether there is something to tell.
const PAUSE: Duration = Duration::from_millis(200);

/// If nothing is written, it still shows that it is alive after this many turns.
const QUIET_TURNS: u64 = 30;

fn main() {
    let args: Vec<OsString> = args_os().skip(1).collect();
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str().unwrap_or("")).collect();
    let done = match (words.first(), args.len()) {
        (Some(&"new"), 3) => new(Path::new(&args[1]), words[2]),
        (Some(&"join"), 3) => join(Path::new(&args[1]), Path::new(&args[2])),
        (Some(&"start"), 2) => start(Path::new(&args[1])),
        _ => {
            eprintln!("say one of these: new <folder> <address>, join <folder> <invitation>, or \
                start <folder>");
            exit(2);
        }
    };
    if let Err(err) = done {
        eprintln!("this didn't work: {}", err);
        exit(1);
    }
}

fn new(folder: &Path, address: &str) -> Result<()> {
    let address = address.parse().map_err(|_| {
        Error::new(ErrorKind::InvalidInput, "an address looks like 127.0.0.1:4001")
    })?;
    let home = Home::create(folder, address)?;
    println!("this machine lives in {} now, and others can reach it at {}.",
        folder.display(), home.card().address);
    println!("give the file called card to whoever makes the invitation. the file called key is \
        its secret, so give that to nobody.");
    Ok(())
}

fn join(folder: &Path, invitation: &Path) -> Result<()> {
    let invitation = Invitation::read(invitation)?;
    Home::open(folder)?.join(&invitation)?;
    println!("this machine is in a network of {} now. it can be started.",
        invitation.machines.len());
    Ok(())
}

fn start(folder: &Path) -> Result<()> {
    let home = Home::open(folder)?;
    let node = home.start(|line| println!("{}", line))?;
    let opening = home.invitation()?.network.opening.len();
    println!("it is on, at {}.", node.addr());
    let mut told = None;
    loop {
        if let Some((turn, count)) = node.look(|machine| settled(machine, opening)) {
            let is_news = told.map_or(true, |(before, old_count)| {
                count != old_count || turn >= before + QUIET_TURNS
            });
            if is_news {
                println!("settled up to turn {}. things written in it: {}", turn, count);
                told = Some((turn, count));
            }
        }
        sleep(PAUSE);
    }
}

/// The last turn that can't be undone, and how many things were written down until then. None if
/// this machine doesn't have everything up to there.
fn settled(machine: &Machine, opening: usize) -> Option<(u64, usize)> {
    let vote = machine.certain()?;
    let entries = machine.history().get(opening..opening + vote.slot as usize)?;
    let last = entries.last().filter(|last| last.id == vote.id)?;
    let count = entries.iter().map(|entry| entry.events.len()).sum();
    Some((vote.slot - 1, count)).filter(|_| last.id == vote.id)
}
