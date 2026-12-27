extern crate bincode;
extern crate solana;
use solana::accountant::Accountant;
use solana::event::Event;
use solana::network_file::Network;
use solana::signature::{KeyPair, KeyPairUtil};
use std::env::args;
use std::fs;
use std::path::Path;

fn short(k: &[u8]) -> String { k[..3].iter().map(|b| format!("{:02x}", b)).collect() }

fn main() {
    let a: Vec<String> = args().collect();
    let network = Network::read(Path::new(&a[1]).join("invitation").as_path()).unwrap();
    let events: Vec<Event> = bincode::deserialize(&fs::read(Path::new(&a[1]).join(&a[2])).unwrap()).unwrap();
    let mut machine = network.machine(KeyPair::new()).unwrap();
    let copy = Path::new("/tmp/look-ledger");
    fs::copy(Path::new(&a[1]).join("machine-1/ledger"), copy).unwrap();
    fs::copy(Path::new(&a[1]).join("machine-1/ledger.votes"), "/tmp/look-ledger.votes").unwrap();
    println!("{:?}", machine.keep_ledger(copy).map(|r| r.turns));
    let history = machine.history().to_vec();
    let from = match events[0] { Event::Transaction(ref tr) => { println!("{} tokens {}", events.len(), tr.tokens); tr.from } _ => panic!() };
    let (s, e): (usize, usize) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    for turn in s..e {
        let mut acc = Accountant::replay(&history[..turn + 2], &network.seed, None).unwrap();
        let has = acc.get_balance(&from);
        let could = match events[0] { Event::Transaction(ref tr) => acc.process_transaction(tr.clone()), _ => panic!() };
        println!("before {}: has {:?} could {:?} hashes {} | {}", turn, has, could, history[turn + 2].num_hashes,
            history[turn + 2].events.iter().map(|ev| match ev { Event::Transaction(tr) => format!("tr {} {} {:?}", short(&tr.from), tr.tokens, tr.plan).chars().take(60).collect::<String>(),
                other => format!("{:?}", other).chars().take(14).collect() }).collect::<Vec<_>>().join(" ; "));
    }
}
