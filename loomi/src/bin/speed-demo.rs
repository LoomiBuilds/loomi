//! A crowd pays through five machines that work the old way, and then the same payments go through
//! five that work the way they do now. First the ones that everyone can read, then private ones.
//! Run it with `cargo run --release --bin speed-demo`. Without `--release` it still works, with a
//! smaller crowd, because a program built to find mistakes in is many times slower.
//!
//! Every machine has its own threads, socket and copy of the ledger, and they only talk over the
//! computer's own network. They do share its processor, so five computers would do better, but
//! messages would take longer on the way.
//!
//! A payment counts when all five machines know that it was decided. The times are measured each
//! time, so they aren't the same twice.

extern crate rayon;
extern crate solana;

use rayon::prelude::*;
use solana::coin_note::CoinNote;
use solana::entry::Entry;
use solana::event::Event;
use solana::hash::{hash, Hash};
use solana::hidden_deposit::HiddenDeposit;
use solana::machine::Machine;
use solana::meter::{Work, ALL_WORK};
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::one_time_address::ReceiverKeys;
use solana::ring_payment::{RingPayment, RING_SIZE};
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::transaction::Transaction;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant, SystemTime};

const MACHINES: usize = 5;
const PEOPLE: usize = 20;
const HASHES_PER_TURN: u64 = 1_000;

/// What each person starts with, and what is in each hidden coin.
const GIFT: i64 = 100_000;
const HIDDEN: u64 = 30;

/// Stop with an error when something takes longer than this.
const PATIENCE: Duration = Duration::from_secs(200);

/// How big the crowd is, and how long a turn takes. Both ways get the same. With turns that are
/// much longer than this, both mostly wait. With much shorter ones, the old way loses its turns.
struct Size {
    open: usize,
    private: usize,
    turn: Duration,
}

fn size() -> Size {
    if cfg!(debug_assertions) {
        Size { open: 200, private: 8, turn: Duration::from_millis(1_000) }
    } else {
        Size { open: 5_000, private: 200, turn: Duration::from_millis(50) }
    }
}

/// Everything that both networks start with, and everything that will be handed to them.
struct Crowd {
    mint: Mint,
    keys: Vec<Mint>,
    people: Vec<KeyPair>,
    /// Gifts for everyone, and the hidden coins.
    first: Vec<Event>,
    open: Vec<Event>,
    private: Vec<Event>,
}

impl Crowd {
    fn new(size: &Size) -> Self {
        let mint = Mint::new(10_000_000);
        let (seed, bank) = (mint.seed(), mint.keypair());
        let people: Vec<KeyPair> = (0..PEOPLE).map(|_| KeyPair::new()).collect();
        let pay = |from: &KeyPair, to: &KeyPair, tokens| {
            Event::Transaction(Transaction::new(from, to.pubkey(), tokens, seed))
        };
        let mut first: Vec<Event> = people.iter().map(|person| pay(&bank, person, GIFT)).collect();

        // Everyone in the private crowd owns one hidden coin, and hides it among seven others.
        let owners: Vec<ReceiverKeys> = (0..size.private).map(|_| ReceiverKeys::new()).collect();
        let (mut coins, mut members) = (vec![], vec![]);
        for (i, owner) in owners.iter().enumerate() {
            let (coin, note) = CoinNote::new(&owner.address(), HIDDEN).expect("an address");
            let name = hash(format!("coin {}", i).as_bytes());
            let deposit = HiddenDeposit::with_note(&bank, &coin, Some(note), name);
            coins.push(note.open(owner, &deposit.coin).expect("it is theirs").0);
            members.push((note.to, deposit.coin));
            first.push(Event::HiddenDeposit(deposit));
        }
        let private = (0..size.private).into_par_iter().map(|i| {
            let start = i / RING_SIZE * RING_SIZE;
            let ring = members[start..start + RING_SIZE].to_vec();
            let friend = owners[(i + 1) % owners.len()].address();
            let to = [(friend, 20), (owners[i].address(), HIDDEN - 20)];
            let payment = RingPayment::new(&[(coins[i].clone(), ring)], &to, &seed);
            Event::RingPayment { payment: payment.expect("it adds up"), last_id: seed }
        });

        // The amounts differ, so that no two payments are the same.
        let open = (0..size.open).map(|i| {
            let (from, to) = (i % PEOPLE, (i * 7 + 3) % PEOPLE);
            pay(&people[from], &people[to], 1 + (i / PEOPLE) as i64)
        });
        let open = open.collect();
        let private = private.collect();
        let keys = (0..MACHINES).map(|_| Mint::new(10)).collect();
        Crowd { mint, keys, people, first, open, private }
    }
}

/// How one flood went.
struct Race {
    count: usize,
    time: Duration,
    /// How many were decided on all five machines, and when that was seen.
    steps: Vec<(Duration, usize)>,
    /// How long the machines were busy with each kind of work, all five together.
    work: Vec<(Work, Duration)>,
}

impl Race {
    fn per_second(&self) -> f64 {
        self.count as f64 / self.time.as_secs_f64()
    }

    fn slowest(&self) -> (Work, Duration) {
        *self.work.iter().max_by_key(|work| work.1).expect("there is work")
    }

    fn done_at(&self, time: Duration) -> usize {
        let before = self.steps.iter().take_while(|step| step.0 <= time);
        before.last().map_or(0, |step| step.1)
    }
}

/// How a network ended.
#[derive(PartialEq)]
struct End {
    history: Vec<Entry>,
    /// Everyone's balance, the bank's last.
    balances: Vec<i64>,
    /// What the machines voted for: the hash of all balances.
    voted: Option<Hash>,
}

struct Network {
    nodes: Vec<Node>,
    old_way: bool,
    /// How many events were handed in so far, with the one that made the money.
    handed_in: usize,
}

impl Network {
    fn start(crowd: &Crowd, turn: Duration, old_way: bool) -> Self {
        let stakes: HashMap<PublicKey, i64> =
            crowd.keys.iter().map(|key| (key.pubkey(), 10)).collect();
        let bind = |_| UdpSocket::bind("127.0.0.1:0").expect("a free port");
        let sockets: Vec<UdpSocket> = (0..MACHINES).map(bind).collect();
        let addrs: Vec<_> = sockets.iter().map(|s| s.local_addr().expect("an address")).collect();
        let (seed, opening) = (crowd.mint.seed(), crowd.mint.create_entries());
        let clock = Clock::new(SystemTime::now(), turn);
        let nodes = crowd.keys.iter().zip(sockets).map(|(key, socket)| {
            let machine = Machine::new(key.keypair(), &opening, &seed, &stakes, HASHES_PER_TURN);
            let mut machine = machine.expect("a good opening");
            if old_way {
                machine.work_the_old_way();
            }
            Node::start(machine, socket, &addrs, clock).expect("a machine that starts")
        });
        Network { nodes: nodes.collect(), old_way, handed_in: 1 }
    }

    /// How many events are decided, as far as every one of the machines knows.
    fn decided(&self) -> usize {
        let counts = self.nodes.iter().map(|node| node.look(|machine| {
            let history = machine.history();
            let end = machine.decided().and_then(|vote| {
                history.iter().rposition(|entry| entry.id == vote.id)
            });
            let entries = &history[..end.map_or(0, |end| end + 1)];
            entries.iter().map(|entry| entry.events.len()).sum()
        }));
        counts.min().expect("there are machines")
    }

    fn work(&self) -> Vec<(Work, Duration)> {
        ALL_WORK.iter().map(|&work| {
            let times = self.nodes.iter().map(|node| node.look(|m| m.meter().time(work)));
            (work, times.sum())
        }).collect()
    }

    /// Hand a fifth of these to each machine, all at the same time, and wait until every machine
    /// knows that all of them are decided.
    fn flood(&mut self, events: &[Event]) -> Race {
        let (count, before, old_way) = (events.len(), self.work(), self.old_way);
        let start = Instant::now();
        let nodes: Vec<Node> = self.nodes.drain(..).collect();
        let share = (count + MACHINES - 1) / MACHINES;
        let mut parts = events.chunks(share).map(|part| part.to_vec());
        let helpers: Vec<_> = nodes.into_iter().map(|node| {
            let part = parts.next().unwrap_or_default();
            spawn(move || {
                let expected = part.len();
                // The old way was one at a time, each in a packet of its own.
                let good = if old_way {
                    part.into_iter().filter(|event| node.submit(event.clone())).count()
                } else {
                    node.submit_all(part)
                };
                assert_eq!(good, expected, "a machine refused a good payment");
                node
            })
        }).collect();
        self.nodes = helpers.into_iter().map(|helper| helper.join().expect("no crash")).collect();

        let mut steps = vec![];
        loop {
            let done = self.decided().saturating_sub(self.handed_in);
            steps.push((start.elapsed(), done));
            if done >= count {
                break;
            }
            assert!(start.elapsed() < PATIENCE, "only {} of {} got through", done, count);
            sleep(Duration::from_millis(10));
        }
        let time = start.elapsed();
        self.handed_in += count;
        let work = self.work().into_iter().zip(before);
        let work = work.map(|((work, after), (_, before))| (work, after - before)).collect();
        Race { count, time, steps, work }
    }

    fn stop(self, crowd: &Crowd) -> Vec<End> {
        let machines: Vec<Machine> = self.nodes.into_iter().map(Node::stop).collect();
        machines.iter().map(|machine| {
            let vote = machine.decided().expect("it was decided");
            let history = machine.history();
            let end = history.iter().rposition(|entry| entry.id == vote.id).expect("it is here");
            // Some may have written or heard of one more empty turn before they were stopped.
            assert!(history[end + 1..].iter().all(|entry| entry.events.is_empty()));
            let last = history.iter().rposition(|entry| !entry.events.is_empty()).unwrap();
            let people = crowd.people.iter().map(|person| person.pubkey());
            End {
                history: history[..last + 1].to_vec(),
                balances: people.chain(Some(crowd.mint.pubkey()))
                    .map(|owner| machine.balance(&owner))
                    .collect(),
                voted: vote.balances,
            }
        }).collect()
    }
}

/// Run both floods, and return how they went and how the five machines ended.
fn run(crowd: &Crowd, size: &Size, old_way: bool) -> (Race, Race, Vec<End>) {
    let mut network = Network::start(crowd, size.turn, old_way);
    network.flood(&crowd.first);
    let open = network.flood(&crowd.open);
    println!("  {} open payments took {:.2} seconds", open.count, open.time.as_secs_f64());
    let private = network.flood(&crowd.private);
    println!("  {} private payments took {:.2} seconds", private.count,
             private.time.as_secs_f64());
    (open, private, network.stop(crowd))
}

fn name(work: Work) -> &'static str {
    match work {
        Work::Checking => "checking signatures and proofs",
        Work::Hashing => "hashing the history",
        Work::Moving => "moving the money",
        Work::Balances => "working out all balances",
        Work::Pieces => "cutting up turns and putting them together",
        Work::Voting => "counting votes",
        Work::Saving => "writing to the disk",
    }
}

fn bar(done: usize, count: usize) -> String {
    let full = done * 20 / count;
    format!("{}{}", "#".repeat(full), ".".repeat(20 - full))
}

/// Show both ways next to each other, as if they had started at the same moment.
fn compare(what: &str, old: &Race, new: &Race) {
    println!();
    println!("{} {} payments, side by side:", old.count, what);
    println!("{:>12}  {:<27} {}", "", "the old way", "now");
    let end = old.time.max(new.time);
    for step in 1..9 {
        let time = end * step / 8;
        let (a, b) = (old.done_at(time), new.done_at(time));
        println!("  {:>7.2} s  {} {:<5}  {} {}", time.as_secs_f64(), bar(a, old.count), a,
                 bar(b, new.count), b);
    }
    for (way, race) in vec![("the old way", old), ("now", new)] {
        let (slowest, time) = race.slowest();
        let total: Duration = race.work.iter().map(|work| work.1).sum();
        let digits = if race.per_second() < 10.0 { 1 } else { 0 };
        println!("  {}: {:.*} a second. what took longest was {}, {:.0}% of all the work",
                 way, digits, race.per_second(), name(slowest),
                 100.0 * time.as_secs_f64() / total.as_secs_f64());
    }
    println!("  {:.1} times as many a second", new.per_second() / old.per_second());
}

fn main() {
    let size = size();
    println!("making {} open payments between {} people, and {} private ones",
             size.open, PEOPLE, size.private);
    if cfg!(debug_assertions) {
        println!("this build is made for finding mistakes, so it is slow. add --release for speed");
    }
    let crowd = Crowd::new(&size);
    let turn = size.turn.as_millis();

    println!();
    println!("five machines that work the old way, with a turn every {} ms", turn);
    let (old_open, old_private, old_ends) = run(&crowd, &size, true);
    println!("five machines that work the way they do now, with the same turns and payments");
    let (new_open, new_private, new_ends) = run(&crowd, &size, false);

    compare("open", &old_open, &new_open);
    compare("private", &old_private, &new_private);

    println!();
    let hidden = crowd.private.len() as i64 * HIDDEN as i64;
    for (way, ends) in vec![("the old way", &old_ends), ("now", &new_ends)] {
        assert!(ends.iter().all(|end| *end == ends[0]), "the machines don't agree");
        for (i, end) in ends.iter().enumerate() {
            let (bank, people) = end.balances.split_last().expect("the bank is there");
            let people: i64 = people.iter().sum();
            assert_eq!(people + bank + hidden, crowd.mint.tokens, "money appeared or was lost");
            println!("  {}, machine {}: the people have {}, the bank {}, and {} is hidden",
                     way, i + 1, people, bank, hidden);
        }
    }
    assert!(old_ends[0].balances == new_ends[0].balances, "the two ways don't agree");
    println!("all ten have the same balance for each of the {} people", PEOPLE);

    println!();
    println!("good to know: some of the old slowness is gone for good, so the real old machines were");
    println!("slower than these. and all of this ran on one computer that five machines share");
}
