extern crate solana;
use solana::hash::Hash;
use solana::home::Home;
use solana::ledger_file::LedgerFile;
use std::env::args;
use std::fs;
use std::path::Path;

fn short(k: &[u8]) -> String { k[..2].iter().map(|b| format!("{:02x}", b)).collect() }

fn main() {
    let a: Vec<String> = args().collect();
    let homes: Vec<_> = (1..10).filter_map(|i| Home::open(&Path::new(&a[1]).join(format!("machine-{}", i))).ok()).collect();
    let (s, e): (u64, u64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let mut all = std::collections::BTreeMap::new();
    for i in 1..10 {
        let path = Path::new(&a[1]).join(format!("machine-{}/ledger", i));
        let bytes = fs::read(&path).unwrap();
        let name = Hash::clone_from_slice(&bytes[15..47]);
        let (contents, _) = LedgerFile::look(&path, &name).unwrap();
        for (_, saved) in &contents.turns {
            let t = &saved.turn;
            if t.number >= s && t.number < e {
                let who = saved.turn.entries.last().unwrap().id;
                let missed = t.entries.len() - 1;
                all.entry((t.number, short(&who), short(&t.after), missed)).or_insert_with(Vec::new).push(i);
            }
        }
    }
    for ((n, id, after, missed), who) in all { println!("turn {} {} after {} (+{} missed) on {:?}", n, id, after, missed, who); }
    println!("{}", homes.len());
}
