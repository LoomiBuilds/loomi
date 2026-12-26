//! An auction from start to finish, run by a program that lives in the ledger. Run it with
//! `cargo run --bin auction-demo`. It makes new keys every time and needs no network.

extern crate chrono;
extern crate solana;

use chrono::prelude::*;
use solana::accountant::{Accountant, AccountingError};
use solana::auction;
use solana::event::Event;
use solana::explorer::explain;
use solana::ledger::verify_slice;
use solana::mint::Mint;
use solana::program::{Op, ProgramError, Value};
use solana::program_book::ProgramId;
use solana::program_text;
use solana::recorder::Signal;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::transaction::Transaction;

const NAMES: [&str; 4] = ["alice", "bob", "carol", "dave"];

/// Hand a transaction to the accountant and print what it says.
fn attempt(acc: &mut Accountant, what: &str, tr: Transaction) {
    let answer = match acc.process_transaction(tr) {
        Ok(()) => "accepted".to_string(),
        Err(error) => format!("refused, {}", reason(&error)),
    };
    println!("  {}: {}", what, answer);
}

fn reason(error: &AccountingError) -> String {
    let reason = match *error {
        AccountingError::InvalidTransfer => "that isn't a valid transaction",
        AccountingError::Program(ProgramError::Refused) => "the program said no",
        AccountingError::Program(ProgramError::TooManySteps) => "it didn't stop by itself",
        AccountingError::Program(ProgramError::NotEnoughMoney) => {
            "it tried to pay more than it holds"
        }
        ref other => return format!("{:?}", other),
    };
    reason.to_string()
}

fn print_money(acc: &Accountant, people: &[PublicKey], auction: &ProgramId) {
    let money: Vec<_> = NAMES
        .iter()
        .zip(people)
        .map(|(name, key)| format!("{} {}", name, acc.get_balance(key).unwrap_or(0)))
        .collect();
    let held = acc.programs.get(auction).map_or(0, |program| program.held);
    println!("  {}, and the auction holds {}", money.join(", "), held);
}

/// Only the mint's key may set the ledger's clock.
fn set_clock(acc: &mut Accountant, mint: &Mint, time: DateTime<Utc>) {
    if let Event::Timestamp { from, dt, sig } = Event::new_timestamp(&mint.keypair(), time) {
        acc.process_timestamp(from, dt, sig).unwrap();
        println!("  the clock says {}", dt);
    }
}

/// The explorer shows the first four bytes of a key. Put a name where we know one.
fn with_names(line: &str, known: &[(String, &str)]) -> String {
    let words: Vec<_> = line.split(' ')
        .map(|word| {
            let name = known.iter().find(|known| known.0 == word.trim_matches(','));
            name.map_or(word.to_string(), |known| word.replace(&known.0, known.1))
        })
        .collect();
    words.join(" ")
}

fn short(bytes: &[u8]) -> String {
    bytes[..4].iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn main() {
    let mint = Mint::new(1_000);
    let seed = mint.seed();
    let keys: Vec<KeyPair> = NAMES.iter().map(|_| KeyPair::new()).collect();
    let people: Vec<PublicKey> = keys.iter().map(|key| key.pubkey()).collect();
    let (alice, bob, carol, dave) = (&keys[0], &keys[1], &keys[2], &keys[3]);
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);

    let mut ledger = mint.create_entries();
    let mut acc = Accountant::new_from_entries(ledger.clone(), None);
    for person in &people[1..] {
        acc.transfer(100, &mint.keypair(), *person, seed).unwrap();
    }

    println!("alice sells a painting. this is her auction, written in plain words:");
    let text = auction::text(&alice.pubkey(), noon);
    println!("{}", text.trim_end());
    let code = program_text::parse(&text).unwrap();
    let publish = Transaction::new_program(alice, code, seed);
    let auction = publish.sig;
    println!("\nshe signs it and puts it in the ledger.");
    attempt(&mut acc, "alice publishes the auction", publish);
    print_money(&acc, &people, &auction);

    let call = |who: &KeyPair, program: ProgramId, tokens| {
        Transaction::new_program_call(who, program, tokens, vec![], seed)
    };
    println!("\nthe bidding starts. each bid is a signed payment to the program.");
    set_clock(&mut acc, &mint, noon - chrono::Duration::hours(1));
    attempt(&mut acc, "bob bids 30", call(bob, auction, 30));
    print_money(&acc, &people, &auction);
    attempt(&mut acc, "carol bids 45", call(carol, auction, 45));
    print_money(&acc, &people, &auction);
    attempt(&mut acc, "dave bids 40", call(dave, auction, 40));
    attempt(&mut acc, "bob bids 60", call(bob, auction, 60));
    print_money(&acc, &people, &auction);
    attempt(&mut acc, "alice tries to close it early", call(alice, auction, 0));

    println!("\nmeanwhile dave writes programs that don't work.");
    let typo = "caller 5 pya";
    if let Err(mistake) = program_text::parse(typo) {
        println!("  he writes {:?}. {}", typo, mistake);
    }
    let nowhere = Transaction::new_program(dave, vec![Op::Jump(99)], seed);
    attempt(&mut acc, "dave publishes a jump to nowhere", nowhere);

    let mut broken = vec![];
    for &(what, text) in &[
        ("a program that goes round forever", "again: jump again"),
        ("a program that pays out 60 it doesn't have", "caller 60 pay"),
    ] {
        let publish = Transaction::new_program(dave, program_text::parse(text).unwrap(), seed);
        let address = publish.sig;
        attempt(&mut acc, &format!("dave publishes {}", what), publish);
        attempt(&mut acc, "dave calls it with 10", call(dave, address, 10));
        broken.push(address);
    }
    println!("  nobody lost anything:");
    print_money(&acc, &people, &auction);

    println!("\nthe time is up.");
    set_clock(&mut acc, &mint, noon);
    attempt(&mut acc, "dave bids 90", call(dave, auction, 90));
    attempt(&mut acc, "carol closes it", call(carol, auction, 0));
    print_money(&acc, &people, &auction);
    if let Value::Person(winner) = acc.programs.get(&auction).unwrap().memory[1] {
        let name = people.iter().position(|key| *key == winner).map(|i| NAMES[i]);
        println!("  the program remembers who won: {}", name.unwrap_or("a stranger"));
    }

    // Close the history and collect what was written down.
    acc.historian.sender.send(Signal::Tick).unwrap();
    drop(acc.historian.sender);
    ledger.extend(acc.historian.receiver.iter());

    println!("\nthis is what anyone can read in the ledger. refused things aren't in it.");
    let mut known = vec![
        (short(&mint.pubkey()), "the mint"),
        (short(&auction), "auction"),
        (short(&broken[0]), "round-forever"),
        (short(&broken[1]), "pays-too-much"),
    ];
    known.extend(people.iter().map(|key| short(key)).zip(NAMES.iter().cloned()));
    let mut in_steps = false;
    for line in explain(&ledger, &seed) {
        // The steps of each program are there too. The auction's are at the top already.
        in_steps = line.contains(" publishes a program ") || in_steps && line.starts_with("    ");
        if !in_steps || line.contains(" publishes a program ") {
            println!("  {}", with_names(&line, &known));
        }
    }

    println!("\nsomeone who only has the ledger checks it and works it all out again.");
    assert!(verify_slice(&ledger, &seed), "the ledger doesn't add up");
    let copy = Accountant::new_from_entries(ledger, None);
    print_money(&copy, &people, &auction);
    let programs = broken.iter().chain(Some(&auction));
    let held: i64 = programs.map(|id| copy.programs.get(id).unwrap().held).sum();
    let total = copy.balances.values().sum::<i64>() + held;
    let rest = copy.get_balance(&mint.pubkey()).unwrap_or(0);
    println!("  the mint still has {}. that is {} in all, the same as at the start.", rest, total);
    assert_eq!(total, mint.tokens);
}
