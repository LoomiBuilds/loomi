extern crate solana;
use solana::home::Home;
use solana::machine::{Machine, Message};
use solana::network_file::Network;
use std::env::args;
use std::path::Path;

fn live(machines: &mut Vec<Machine>, on: &[usize], turn: u64) {
    let mut said: Vec<(usize, Message)> = vec![];
    for &i in on { said.extend(machines[i].take_turn(turn).into_iter().map(|m| (i, m))); }
    let mut n = 0;
    while !said.is_empty() && n < 3000 {
        n += 1;
        let (from, message) = said.remove(0);
        for &i in on.iter().filter(|i| **i != from) {
            let answers = machines[i].receive(message.clone(), turn);
            said.extend(answers.into_iter().map(|m| (i, m)));
        }
    }
}

fn main() {
    let a: Vec<String> = args().collect();
    let root = Path::new(&a[1]);
    let network = Network::read(&root.join("invitation")).unwrap();
    let mut machines = vec![];
    for i in 1..10 {
        let home = root.join(format!("machine-{}", i));
        let mut m = network.machine(Home::open(&home).unwrap().key().unwrap()).unwrap();
        let start = std::time::Instant::now();
        let r = m.keep_ledger(&home.join("ledger")).map(|r| r.turns);
        let p = m.keep_promises(&home.join("promises"));
        println!("m{} {:?} {:?} {:?} rings {} checks {} moving {:?} checking {:?} hashing {:?}", i, r, p, start.elapsed(), m.ring_checks(), m.checks(), m.meter().time(solana::meter::Work::Moving), m.meter().time(solana::meter::Work::Checking), m.meter().time(solana::meter::Work::Hashing));
        machines.push(m);
    }
    let show = |machines: &Vec<Machine>, t: u64| {
        println!("turn {}", t);
        for (i, m) in machines.iter().enumerate() {
            println!("  m{} next {} last {} certain {:?} decided {:?} old {:?}", i + 1, m.history().len() - 2, m.history().last().unwrap().id[0],
                m.certain().map(|v| (v.slot, v.id[0], m.history().iter().any(|e| e.id == v.id))), m.decided().map(|v| (v.slot, v.id[0], m.history().iter().any(|e| e.id == v.id))), m.too_old());
        }
    };
    let (s, n): (u64, u64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    show(&machines, s);
    for t in s..s + n { live(&mut machines, &(0..9).collect::<Vec<_>>(), t); }
    show(&machines, s + n);
}
