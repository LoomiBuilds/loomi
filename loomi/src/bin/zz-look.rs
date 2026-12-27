extern crate solana;
use solana::event::Event;
use solana::home::Home;
use solana::judge::who_counts;
use solana::network_file::Network;
use solana::signature::{KeyPair, KeyPairUtil};
use std::env::args;
use std::fs;
use std::path::Path;

fn main() {
    let a: Vec<String> = args().collect();
    let root = Path::new(&a[1]);
    let homes: Vec<_> = (1..10).map(|i| Home::open(&root.join(format!("machine-{}", i))).unwrap()).collect();
    let name = |key: &_| homes.iter().position(|h| h.card().key == *key).map_or(0, |i| i + 1);
    let network = Network::read(&root.join("invitation")).unwrap();
    let (s, e): (usize, usize) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    for (from, voters) in who_counts(&network, &[("x".to_string(), root.join("machine-1/ledger"))]) {
        let mut v: Vec<_> = voters.iter().map(|(k, s)| (name(k), *s)).collect();
        v.sort();
        println!("from {}: {:?}", from, v);
    }
    let mut machine = network.machine(KeyPair::new()).unwrap();
    fs::copy(root.join("machine-1/ledger"), "/tmp/look-ledger").unwrap();
    fs::copy(root.join("machine-1/ledger.votes"), "/tmp/look-ledger.votes").unwrap();
    machine.keep_ledger(Path::new("/tmp/look-ledger")).unwrap();
    for (turn, entry) in machine.history().iter().skip(2).enumerate().filter(|(t, _)| *t >= s && *t < e) {
        let words: Vec<String> = entry.events.iter().map(|ev| match *ev {
            Event::Here(ref v) => format!("here m{} slot {}", name(&v.voter), v.slot),
            Event::Caught { ref by, .. } => format!("caught by m{}", name(by)),
            Event::Ready(ref r) => format!("ready m{}", name(&r.voter)),
            ref other => format!("{:?}", other).chars().take(12).collect(),
        }).collect();
        println!("turn {} by m{} hashes {}: {}", turn, name(&machine.leader(turn as u64)), entry.num_hashes, words.join(", "));
    }
}
