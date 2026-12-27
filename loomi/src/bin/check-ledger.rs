//! Check the ledger of a machine without being that machine, and without changing it:
//!
//!     cargo run --bin check-ledger <network file> <ledger file>
//!
//! It is fine if the machine is on. This stops with 0 if the ledger is whole, with 1 if it isn't,
//! and with 2 if it couldn't be checked, or not to its end. That happens if the network has new rules that
//! this program doesn't know. See `versions`.

extern crate solana;

use solana::check_up::CheckUp;
use solana::network_file::Network;
use solana::signature::{KeyPair, KeyPairUtil};
use std::env::args_os;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::process::exit;

fn main() {
    let args: Vec<_> = args_os().skip(1).collect();
    if args.len() != 2 {
        eprintln!("this needs two files: the one that describes the network, and the ledger");
        exit(2);
    }
    match check(Path::new(&args[0]), Path::new(&args[1])) {
        Ok(check_up) => {
            check_up.explain().iter().for_each(|line| println!("{}", line));
            exit(match (check_up.is_whole(), check_up.unknown) {
                (false, _) => 1,
                (true, Some(_)) => 2,
                (true, None) => 0,
            });
        }
        Err(err) => {
            eprintln!("this can't be checked: {}", err);
            exit(2);
        }
    }
}

fn check(network: &Path, ledger: &Path) -> Result<CheckUp> {
    let network = Network::read(network)?;
    // It gets a new key that has no stake, so it can't speak for anyone.
    let machine = network.machine(KeyPair::new());
    let machine = machine.map_err(|_| {
        Error::new(ErrorKind::InvalidData, "the opening of this network isn't valid")
    })?;
    machine.check_ledger(ledger)
}
