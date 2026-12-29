//! A whole test network with one command. The first time, say at which address strangers can reach this
//! computer, and a port. It uses that one and the next three:
//!
//!     cargo run --release --bin testnet <folder> <address>
//!
//! On a rented server, that is the address that it has on the internet. Its firewall has to let UDP in at those
//! four ports. If strangers should only try it on this computer, say 127.0.0.1:4001.
//!
//! It makes four machines and a wallet full of test money in this folder, and switches them on. The first
//! machine gives the money away, see `tap`. It also writes a page for strangers, `how-to-join.txt`. Give that to
//! whoever should join. After it was stopped, this goes on from where it was:
//!
//!     cargo run --release --bin testnet <folder>
//!
//! With the words `door 127.0.0.1:8080` behind either of these, people who install nothing can take part too. The second machine opens a
//! door for websites there, and the wallet for them is at http://127.0.0.1:8080/wallet. How to put it on a website, so that others can
//! reach it, is in the guide of `machine page`:
//!
//!     cargo run --release --bin testnet <folder> <address> door 127.0.0.1:8080
//!
//! It asks for the password of that wallet each time, and keeps it in its memory to start the first machine again.
//!
//! Every machine is a program of its own. If one crashes, this starts it again. If this program is stopped or killed,
//! the machines stop too, so there are never two with the same key.
//!
//! All four are on one computer, and belong to one person. So if that computer is off, the network stands still until it is
//! back. `machine open` makes one where each machine is somewhere else.

extern crate solana;

#[path = "machine.rs"]
mod machine_program;

use solana::password;
use solana::test_network::{TestNetwork, DOOR, MACHINES};
use std::env::{args_os, current_exe};
use std::ffi::OsString;
use std::io::{stdin, BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::process::{exit, Child, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// How long to wait before a machine that stopped is started again.
const PAUSE: Duration = Duration::from_secs(3);

/// The first word when this starts itself as one of the machines.
pub const ONE: &str = "one-machine";

/// What one of the machines ends with when it needs a newer program.
#[allow(dead_code)]
pub const TOO_OLD: i32 = machine_program::TOO_OLD;

#[allow(dead_code)]
fn main() {
    run_with(&args_os().skip(1).collect::<Vec<_>>());
}

/// Do what these words say. `testnet-demo` uses this too.
pub fn run_with(args: &[OsString]) {
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str().unwrap_or("")).collect();
    let (rest, door) = match words[..] {
        [ref rest @ .., "door", address] => (rest, Some(address)),
        _ => (&words[..], None),
    };
    let done = match (rest.first(), rest.len()) {
        (Some(&ONE), 2) => read_door(door).and_then(|door| be_one(Path::new(&args[1]), None, door)),
        (Some(&ONE), 3) => be_one(Path::new(&args[1]), Some(Path::new(&args[2])), None),
        (Some(_), 1) => free_door(door).and_then(|door| go_on(Path::new(&args[0]), door)),
        (Some(_), 2) => free_door(door).and_then(|door| open(Path::new(&args[0]), rest[1], door)),
        _ => {
            eprintln!("say testnet <folder> <address> to open a new test network, such as testnet my-net \
                127.0.0.1:4001. the next time, say testnet <folder>. to let people in who only have a \
                browser, put door 127.0.0.1:8080 behind that.");
            exit(2);
        }
    };
    if let Err(err) = done {
        eprintln!("this didn't work: {}", err);
        exit(1);
    }
}

fn read_door(text: Option<&str>) -> Result<Option<SocketAddr>> {
    let problem = "a door is at an address such as 127.0.0.1:8080";
    text.map(|text| text.parse().map_err(|_| Error::new(ErrorKind::InvalidInput, problem))).transpose()
}

/// If something else is there already, say so now. Otherwise the second machine would try again and again.
fn free_door(text: Option<&str>) -> Result<Option<SocketAddr>> {
    let door = read_door(text)?;
    if let Some(address) = door {
        TcpListener::bind(address).map_err(|err| Error::new(err.kind(), format!("the door can't be at {}: {}", address, err)))?;
    }
    Ok(door)
}

fn open(folder: &Path, address: &str, door: Option<SocketAddr>) -> Result<()> {
    let problem = "an address looks like 127.0.0.1:4001";
    let address = address.parse().map_err(|_| Error::new(ErrorKind::InvalidInput, problem))?;
    if folder.exists() {
        let problem = format!("{} is there already. to go on with it, say testnet {}", folder.display(),
            folder.display());
        return Err(Error::new(ErrorKind::AlreadyExists, problem));
    }
    println!("choose a password for the wallet with the test money. it can be seen while you type:");
    let password = password::ask()?;
    let network = TestNetwork::create(folder, address, &password)?;
    println!("the network is in {} now. nothing in there is worth anything.", folder.display());
    run(&network, &password, door)
}

fn go_on(folder: &Path, door: Option<SocketAddr>) -> Result<()> {
    let network = TestNetwork::open(folder)?;
    println!("the password of the wallet with the test money. it can be seen while you type:");
    let password = password::ask()?;
    // Otherwise the first machine would try again and again.
    network.open_tap(&password)?;
    run(&network, &password, door)
}

/// What came out of a machine, and which one it was.
type Line = (usize, String);

fn start(network: &TestNetwork, i: usize, password: &str, door: Option<SocketAddr>, lines: &Sender<Line>) -> Result<Child> {
    let mut command = Command::new(current_exe()?);
    command.arg(ONE).arg(network.machine(i));
    if i == 0 {
        command.arg(network.tap());
    }
    if let Some(door) = door.filter(|_| i == DOOR) {
        command.arg("door").arg(door.to_string());
    }
    let mut machine =
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let (0, Some(way)) = (i, machine.stdin.as_mut()) {
        // If it stopped already, that shows soon.
        let _ = way.write_all(format!("{}\n", password).as_bytes());
    }
    listen(i, machine.stdout.take(), lines);
    listen(i, machine.stderr.take(), lines);
    Ok(machine)
}

fn listen<R: Read + Send + 'static>(i: usize, from: Option<R>, lines: &Sender<Line>) {
    let lines = lines.clone();
    spawn(move || {
        for line in from.into_iter().flat_map(|from| BufReader::new(from).lines()) {
            if line.map(|line| lines.send((i, line)).is_err()).unwrap_or(true) {
                break;
            }
        }
    });
}

/// Is this for whoever runs the network? All machines settle the same turns, so one of them is enough, and
/// how to join is on the page.
fn is_news(i: usize, line: &str) -> bool {
    !line.starts_with("anyone who should join") && (i == 0 || !line.starts_with("settled up to turn"))
}

fn run(network: &TestNetwork, password: &str, door: Option<SocketAddr>) -> Result<()> {
    let (lines, heard) = channel();
    let mut machines: Vec<(Option<Child>, Instant)> = vec![];
    for i in 0..MACHINES {
        machines.push((Some(start(network, i, password, door, &lines)?), Instant::now()));
    }
    let mut is_told = false;
    loop {
        while let Ok((i, line)) = heard.try_recv() {
            if is_news(i, &line) {
                println!("machine {}: {}", i + 1, line);
            }
            if !is_told && line.starts_with("settled up to turn") {
                is_told = true;
                println!("\nthe network is on. give {} to whoever should join. it says:\n",
                    network.page().display());
                println!("{}", ::std::fs::read_to_string(network.page())?);
            }
        }
        for (i, (machine, since)) in machines.iter_mut().enumerate() {
            let ended = match machine {
                Some(machine) => machine.try_wait()?,
                None if since.elapsed() >= PAUSE => {
                    *machine = Some(start(network, i, password, door, &lines)?);
                    None
                }
                None => None,
            };
            if let Some(status) = ended {
                if status.code() == Some(machine_program::TOO_OLD) {
                    // Let it say why first.
                    sleep(Duration::from_millis(200));
                    heard.try_iter().for_each(|(i, line)| println!("machine {}: {}", i + 1, line));
                    let problem = "this program is too old for its own network. the others stop too";
                    return Err(Error::new(ErrorKind::Other, problem));
                }
                println!("machine {} stopped. it is started again.", i + 1);
                *machine = None;
                *since = Instant::now();
            }
        }
        sleep(Duration::from_millis(50));
    }
}

/// Be one machine, until whoever started this is gone.
fn be_one(folder: &Path, tap: Option<&Path>, door: Option<SocketAddr>) -> Result<()> {
    let key = match tap {
        Some(wallet) => Some(solana::key_file::open_locked(wallet, &password::ask()?)?),
        None => None,
    };
    spawn(|| {
        // Nothing else is said here. It ends when the other side is gone, however that happened.
        let mut rest = vec![];
        let _ = stdin().read_to_end(&mut rest);
        exit(0);
    });
    machine_program::start(folder, false, key, door)
}

/// The same for a program that looks after that by itself.
#[allow(dead_code)]
pub fn start_one(folder: &Path) -> Result<()> {
    machine_program::start(folder, false, None, None)
}
