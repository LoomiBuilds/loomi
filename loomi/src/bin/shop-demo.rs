//! A shop opens on a network of five machines, and it belongs to its customers. Run it with
//! `cargo run --bin shop-demo`. It takes a minute or two, and makes new keys every time.
//!
//! The rules are two programs in the ledger, `shop` and `members`. The first one sets money aside until
//! the goods arrive. The other one owns what the shop earns, and people with shares vote in it.
//! No goods change hands here, of course. The ledger only knows what the buyers say about them.

extern crate chrono;
extern crate solana;

use chrono::Utc;
use solana::accountant::Accountant;
use solana::entry::Entry;
use solana::event::Event;
use solana::explorer::explain;
use solana::machine::Machine;
use solana::members;
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::program::Value;
use solana::program_book::ProgramId;
use solana::program_text::parse_long;
use solana::shop;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;

/// The mint writes two entries before the first turn.
const OPENING: usize = 2;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// How long to wait for something that shouldn't.
const DOUBT: Duration = Duration::from_secs(6);

/// What the shop sells. It only knows numbers.
const BREAD: i64 = 1;
const HONEY: i64 = 2;

/// After how many seconds an order is late. A real shop would take days.
const LATE: i64 = 20;

/// For how many seconds a vote stays open.
const VOTE: i64 = 600;

const SHARES: u64 = 100;

struct Demo {
    /// The machines that are switched on.
    nodes: Vec<Node>,
    /// A key or a signature, and what to call it.
    names: Vec<(Vec<u8>, &'static str)>,
}

impl Demo {
    /// Wait for proof, and until every machine that is on has it in its decided history.
    fn done(&self, wallet: &Wallet, event: &Event, what: &str) {
        found(wallet.prove(event, PATIENCE));
        wait_until(|| {
            self.nodes.iter().all(|node| node.look(|machine| has(decided(machine), event)))
        });
        println!("  {}. {} machines wrote it down.", what, self.nodes.len());
    }

    /// Somebody tries what the rules don't allow.
    fn refused(&self, wallet: &Wallet, event: &Event, what: &str) {
        if wallet.prove(event, DOUBT).is_some() {
            println!("  {}. it went through, and that should be impossible. i stop here.", what);
            exit(1);
        }
        println!("  {}. nobody could prove it, so it didn't happen.", what);
    }

    /// Publish a program in parts, and return its address.
    fn publish(&self, wallet: &Wallet, text: &str) -> ProgramId {
        let code = parse_long(text).expect("the text is a program");
        let last = found(wallet.publish_long(&code, PATIENCE));
        last.get_signature().expect("a transaction is signed")
    }

    /// Look up what the shop has. All of it comes with proof.
    fn print_till(&self, wallet: &Wallet, shop: &ProgramId) {
        let held = found(wallet.held_by(shop, PATIENCE)) as i64;
        let earned = number(wallet.read_slot(shop, shop::EARNED, PATIENCE));
        println!("  the shop holds {}. {} of it is earned, and {} is set aside for orders.",
            held, earned, held - earned);
    }

    /// The ledger has the first four bytes of a key where this puts the name.
    fn with_names(&self, line: &str) -> String {
        self.names.iter().fold(line.to_string(), |line, (key, name)| {
            let short: String = key[..4].iter().map(|byte| format!("{:02x}", byte)).collect();
            line.replace(&short, name)
        })
    }

    /// Print one line for each event. The explorer has more to say about programs, and starts
    /// with what it means. The rest would be every step of both programs here.
    fn print_story(&self, lines: &[String]) {
        let is_event = |line: &str| line.starts_with("  ") && !line.starts_with("    ");
        for (i, line) in lines.iter().enumerate() {
            let next = lines.get(i + 1).filter(|next| next.starts_with("    "));
            if is_event(line) && !line.contains(" steps of a longer program") {
                println!("  {}", self.with_names(next.unwrap_or(line).trim()));
            } else if line.starts_with("    the shop spends") {
                println!("  {}", self.with_names(line.trim()));
            }
            assert!(!line.contains("add up)"), "the ledger was changed");
        }
    }
}

/// The part of its history that a machine has seen more than two thirds of the stake vote for.
fn decided(machine: &Machine) -> &[Entry] {
    machine
        .decided()
        .and_then(|vote| {
            let entries = machine.history().get(..OPENING + vote.slot as usize)?;
            Some(entries).filter(|entries| entries[entries.len() - 1].id == vote.id)
        })
        .unwrap_or(&[])
}

fn has(entries: &[Entry], event: &Event) -> bool {
    entries.iter().any(|entry| entry.events.contains(event))
}

fn wait_until<F: Fn() -> bool>(is_done: F) {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() > PATIENCE {
            give_up();
        }
        sleep(Duration::from_millis(50));
    }
}

fn number(value: Option<Value>) -> i64 {
    match found(value) {
        Value::Number(number) => number,
        other => panic!("{:?} isn't a number", other),
    }
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up())
}

fn give_up() -> ! {
    println!("\nthis took too long, so something went wrong. i stop here.");
    exit(1);
}

fn main() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());

    println!("five machines start, and take turns writing one ledger. all of them check it.");
    let keys: Vec<KeyPair> = (0..MACHINES).map(|_| KeyPair::new()).collect();
    let stakes: HashMap<PublicKey, i64> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..MACHINES).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let mut nodes = vec![];
    for (key, socket) in keys.into_iter().zip(sockets) {
        let machine = Machine::new(key, &opening, &seed, &stakes, HASHES_PER_TURN).unwrap();
        nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
    }
    let open = |key| Wallet::new(key, seed, stakes.clone(), &addrs).unwrap();
    let new_wallet = || open(KeyPair::new());
    let (ann, ben, cat) = (new_wallet(), new_wallet(), new_wallet());
    let (keeper, baker, bank) = (new_wallet(), new_wallet(), open(mint.keypair()));
    let people = [
        ("ann", ann.pubkey()),
        ("ben", ben.pubkey()),
        ("cat", cat.pubkey()),
        ("the keeper", keeper.pubkey()),
        ("the baker", baker.pubkey()),
        ("the bank", bank.pubkey()),
    ];
    let names = people.iter().map(|(name, key)| (key.to_vec(), *name)).collect();
    let mut demo = Demo { nodes, names };
    let customers = [("ann", &ann, 40), ("ben", &ben, 35), ("cat", &cat, 25)];
    for (name, wallet, _) in &customers {
        demo.done(&bank, &bank.pay(wallet.pubkey(), 100), &format!("the bank pays {} 100", name));
    }

    println!("\na shop opens. it is called harvest, and it is a program in the ledger.");
    let harvest = demo.publish(&keeper, &shop::text(&keeper.pubkey(), LATE));
    demo.names.push((harvest.to_vec(), "harvest"));
    let bread = keeper.call(harvest, 0, shop::stock(BREAD, 10, 5));
    demo.done(&keeper, &bread, "the keeper has 5 loaves of bread, for 10 each");
    let honey = keeper.call(harvest, 0, shop::stock(HONEY, 15, 3));
    demo.done(&keeper, &honey, "the keeper has 3 jars of honey, for 15 each");

    println!("\nthe shop is given to its customers. there are {} shares, and who has them decides \
        what happens to the earnings. that is a program too.", SHARES);
    let made = keeper.make_coin(SHARES);
    let share = made.get_signature().unwrap();
    demo.names.push((share.to_vec(), "shares"));
    demo.done(&keeper, &made, &format!("the keeper makes {} shares", SHARES));
    for (name, wallet, amount) in &customers {
        let sent = keeper.send_coin(share, wallet.pubkey(), *amount as u64);
        demo.done(&keeper, &sent, &format!("{} gets {} shares", name, amount));
    }
    let votes = demo.publish(&keeper, &members::text(&harvest, &share, SHARES as i64, VOTE));
    demo.names.push((votes.to_vec(), "harvest-vote"));
    let given = keeper.call(harvest, 0, shop::belong_to(votes));
    demo.done(&keeper, &given, "the earnings belong to the vote now. this can't be changed again");

    println!("\npeople buy things. the ledger's clock only moves when the bank says what time it is.");
    let opened = Utc::now();
    let time = Event::new_timestamp(&mint.keypair(), opened);
    demo.done(&bank, &time, "the bank tells the time");
    let buy = |demo: &Demo, name: &str, wallet: &Wallet, item, what: &str| {
        let price = number(wallet.recall(&harvest, shop::price_of(item), PATIENCE));
        let ordered = wallet.call(harvest, price, shop::order(item));
        demo.done(wallet, &ordered, &format!("{} orders {} and pays {}", name, what, price));
        number(wallet.recall(&harvest, shop::newest_order_of(wallet.pubkey()), PATIENCE))
    };
    let anns = buy(&demo, "ann", &ann, BREAD, "bread");
    let bens = buy(&demo, "ben", &ben, HONEY, "honey");
    let cats = buy(&demo, "cat", &cat, HONEY, "honey");
    demo.print_till(&cat, &harvest);
    demo.done(&ann, &ann.call(harvest, 0, shop::arrived(anns)), "ann says that the bread came");
    demo.done(&ben, &ben.call(harvest, 0, shop::arrived(bens)), "ben says that his honey came");
    demo.print_till(&cat, &harvest);

    println!("\nmachine 5 is switched off. the shop stays open.");
    let off = demo.nodes.pop().unwrap().stop();
    let before = off.history().len();

    println!("\ncat's honey doesn't come. an order is late after {} seconds.", LATE);
    let money_back = cat.call(harvest, 0, shop::money_back(cats));
    demo.refused(&cat, &money_back, "cat wants her money back too early");
    while Utc::now().timestamp() < opened.timestamp() + LATE {
        sleep(Duration::from_millis(100));
    }
    let time = Event::new_timestamp(&mint.keypair(), Utc::now());
    demo.done(&bank, &time, "the bank tells the time again, and now the order is late");
    demo.done(&cat, &money_back, "cat hands in the same message as before, and gets her money back");
    println!("  cat has {}, as much as before she ordered.",
        found(cat.balance_of(&cat.pubkey(), PATIENCE)));
    demo.print_till(&cat, &harvest);

    println!("\nthe keeper looks after the shop, but can't take what it earned.");
    let grab = keeper.call(harvest, 0, shop::spend(keeper.pubkey(), 25));
    demo.refused(&keeper, &grab, "the keeper tells the shop to pay the keeper 25");

    println!("\nthe members vote. it takes more than half of all shares.");
    for (name, wallet, amount) in &customers[..2] {
        let joined = wallet.call_with_coins(votes, 0, (share, *amount), vec![]);
        demo.done(wallet, &joined, &format!("{} puts {} shares into the vote", name, amount));
    }
    let proposed = ben.call(votes, 0, members::propose(baker.pubkey(), 20));
    demo.done(&ben, &proposed, "ben proposes that the shop pays the baker 20");
    let newest = members::newest_proposal_of(ben.pubkey());
    let proposal = number(ben.recall(&votes, newest, PATIENCE));
    demo.done(&ben, &ben.call(votes, 0, members::yes(proposal)), "ben says yes");
    println!("  that is {} of {} shares. the baker has {}.",
        number(ben.recall(&votes, members::yes_for(proposal), PATIENCE)),
        SHARES, found(baker.balance_of(&baker.pubkey(), PATIENCE)));
    let last = ann.call(votes, 0, members::yes(proposal));
    demo.done(&ann, &last, "ann says yes, and her vote decides it");
    println!("  the shop paid in the same moment. the baker has {}.",
        found(baker.balance_of(&baker.pubkey(), PATIENCE)));
    demo.print_till(&ann, &harvest);

    println!("\nmachine 5 is switched on again. it missed the refund and the vote.");
    let socket = UdpSocket::bind(addrs[MACHINES - 1]).unwrap();
    demo.nodes.push(Node::start(off, socket, &addrs, clock).unwrap());
    wait_until(|| demo.nodes[MACHINES - 1].look(|machine| has(decided(machine), &last)));
    let now = demo.nodes[MACHINES - 1].look(|machine| machine.history().len());
    println!("  it had {} turns and now it has {}. it asked the others for them and checked them.",
        before - OPENING, now - OPENING);

    println!("\nan explorer without any key reads the whole ledger. item {} is bread and item {} is \
        honey.", BREAD, HONEY);
    let visitor = Visitor::new(stakes.clone(), &addrs).unwrap();
    // With proof of the last vote, it won't take an older ledger than this.
    wait_until(|| visitor.find(&last.seal()).is_some());
    let history = found(visitor.whole_history(&opening, HASHES_PER_TURN, PATIENCE));
    demo.print_story(&explain(&history, &seed));

    println!("\nall five are switched off, and their ledgers are laid side by side.");
    let machines: Vec<Machine> = demo.nodes.into_iter().map(|node| node.stop()).collect();
    // One may have heard the last votes a moment before another.
    let shared = machines.iter().map(|machine| decided(machine).len()).min().unwrap();
    let history = &decided(&machines[0])[..shared];
    assert!(has(history, &last) && !has(history, &grab));
    for (i, machine) in machines.iter().enumerate() {
        let copy = &decided(machine)[..shared];
        assert!(copy == history, "machine {} has a different history", i + 1);
        // Work everything out again, from nothing but this machine's own copy.
        let acc = Accountant::replay(copy, &seed, None).expect("the ledger doesn't add up");
        let money: Vec<_> = people.iter()
            .map(|(name, key)| format!("{} {}", name, acc.get_balance(key).unwrap_or(0)))
            .collect();
        let held = acc.programs.get(&harvest).expect("the shop is in the ledger").held;
        println!("  machine {} says: {}, the shop {}", i + 1, money.join(", "), held);
        let total = acc.balances.values().sum::<i64>() + held;
        assert_eq!(total, mint.tokens, "money appeared or was lost");
    }
    println!("all five have the same {} turns. people and the shop together have {}, the same as at \
        the start.", shared - OPENING, mint.tokens);
    println!("\nwhat this can't do: the ledger never sees a parcel. if cat had her honey and said \
        that it didn't come, she would get the money back all the same. and everyone has to trust \
        the bank to tell the time.");
}
