//! People use their wallets on a network of five machines, and one of those lies to them. Then an
//! explorer looks up what happened. Run it with `cargo run --bin wallet-demo`. It takes less than
//! a minute, and makes new keys every time.
//!
//! Wallets and the explorer have no copy of the ledger. They only talk to the machines over
//! UDP, on this computer's own local connection. The keys are in files in a temporary folder,
//! which is removed at the end.

extern crate bincode;
extern crate solana;

use bincode::{deserialize, serialize};
use solana::accountant::Accountant;
use solana::event::Event;
use solana::explorer::{explain_person, explain_turns};
use solana::holding::Holding;
use solana::machine::{Machine, Message};
use solana::mint::Mint;
use solana::node::{Clock, Node};
use solana::plan::Plan;
use solana::program_text;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey};
use solana::visitor::Visitor;
use solana::wallet::Wallet;
use std::collections::HashMap;
use std::env::temp_dir;
use std::fs;
use std::net::{SocketAddr, UdpSocket};
use std::process::{exit, id};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::spawn;
use std::time::{Duration, SystemTime};

const MACHINES: usize = 5;
const HASHES_PER_TURN: u64 = 1_000;

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(60);

/// What the liar adds to every amount.
const EXTRA: i64 = 900;

/// Everything that machine 1 told somebody since this was last looked at.
type Told = Arc<Mutex<Vec<String>>>;

/// The explorer shows the first four bytes of a key or a signature.
fn short(bytes: &[u8]) -> String {
    whole(&bytes[..4])
}

fn whole(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{:02x}", byte)).collect()
}

/// Run a machine that writes and votes like the others. Only what it tells people is changed.
/// The rest is what `Node` does too.
fn run_liar(
    mut machine: Machine,
    socket: &UdpSocket,
    others: &[SocketAddr],
    clock: Clock,
    told: &Told,
    stop: &AtomicBool,
) {
    let send = |message: &Message, to: &SocketAddr| {
        let _ = socket.send_to(&serialize(message).unwrap(), to);
    };
    let (mut buffer, mut last_turn) = (vec![0; 65_536], None);
    while !stop.load(Ordering::Relaxed) {
        let turn = clock.turn();
        if turn != last_turn {
            last_turn = turn;
            for message in machine.take_turn(turn.unwrap_or(0)) {
                others.iter().for_each(|other| send(&message, other));
            }
        }
        let (len, from) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            Err(_) => continue,
        };
        let question = match deserialize::<Message>(&buffer[..len]) {
            Ok(message) => message,
            Err(_) => continue,
        };
        let answers = machine.receive(question.clone(), turn.unwrap_or(0));
        if !others.contains(&from) {
            for mut answer in answers {
                if let Some(lie) = change(&question, &mut answer) {
                    told.lock().unwrap().push(lie);
                }
                send(&answer, &from);
            }
            continue;
        }
        let is_question = match question {
            Message::Ask(_) | Message::Answered(_) => true,
            _ => false,
        };
        for answer in answers {
            if is_question {
                send(&answer, &from);
            } else {
                others.iter().for_each(|other| send(&answer, other));
            }
        }
    }
}

/// Turn a true answer into a lie, and say what the lie is. The votes in it stay real.
fn change(question: &Message, answer: &mut Message) -> Option<String> {
    match *answer {
        Message::Found(ref mut proof) => {
            if let Event::Transaction(ref mut tr) = proof.receipt.event {
                if let Plan::Pay(ref mut payment) = tr.plan {
                    tr.tokens += EXTRA;
                    payment.tokens += EXTRA;
                    return Some(format!("{} paid {}", short(&tr.from), payment.tokens));
                }
            }
            None
        }
        Message::Statement(ref mut statement) => {
            let (key, about) = match *question {
                Message::Balance(owner) => (owner, format!("{} has {{}}", short(&owner))),
                Message::Holding(ref holding) => {
                    let about = match *holding {
                        Holding::Coin { ref coin, ref owner } => {
                            format!("{} has {{}} {}", short(owner), short(coin))
                        }
                        Holding::ProgramCoin { ref program, ref coin } => {
                            format!("the {} holds {{}} {}", short(program), short(coin))
                        }
                        Holding::Program(ref program) => format!("the {} holds {{}}", short(program)),
                        Holding::Slot { ref program, .. } | Holding::Note { ref program, .. } => {
                            format!("the {} remembers {{}}", short(program))
                        }
                        Holding::Market { ref coin, .. } => format!("the market of {} has {{}}", short(coin)),
                    };
                    (holding.key(), about)
                }
                _ => return None,
            };
            if statement.account.owner != key {
                return None;
            }
            statement.account.tokens += EXTRA;
            Some(about.replace("{}", &statement.account.tokens.to_string()))
        }
        Message::Page(ref mut page) => {
            let entry = page.entries.iter_mut().find(|entry| !entry.events.is_empty())?;
            entry.events.remove(0);
            Some("these are all the turns, and left something out".to_string())
        }
        _ => None,
    }
}

/// What the program needs to print things with names instead of keys.
struct Demo {
    /// A key or a signature, written out in full, and what to call it.
    names: Vec<(String, String)>,
    told: Told,
}

impl Demo {
    fn with_names(&self, line: &str) -> String {
        let names = self.names.iter();
        names.fold(line.to_string(), |line, (whole, name)| {
            line.replace(whole, name).replace(&whole[..8], name)
        })
    }

    fn print(&self, lines: &[String]) {
        for line in lines {
            println!("  {}", self.with_names(line));
        }
    }

    /// Wait for proof that this was written down, and stop everything if there is none.
    fn prove(&self, wallet: &Wallet, event: &Event, what: &str) {
        if wallet.prove(event, PATIENCE).is_none() {
            give_up();
        }
        println!("  {}. there is proof that it was written down.", what);
        // It lies about payments too, but the balances are easier to follow.
        self.told.lock().unwrap().clear();
    }

    /// Print what machine 1 said about an amount, and then what could be proven.
    fn amount<T: ToString>(&self, amount: Option<T>, what: &str) {
        let amount = amount.unwrap_or_else(|| give_up());
        let mut told = self.told.lock().unwrap();
        told.dedup();
        for lie in told.drain(..) {
            println!("  machine 1 said that {}. the proof doesn't fit.", self.with_names(&lie));
        }
        println!("  {}", what.replace("{}", &amount.to_string()));
    }
}

fn give_up() -> ! {
    println!("\nthis took too long, so something went wrong. i stop here.");
    exit(1);
}

fn main() {
    let mint = Mint::new(1_000);
    let (seed, opening) = (mint.seed(), mint.create_entries());

    println!("five machines start, and take turns writing one ledger. machine 1 lies to people.");
    let keys: Vec<KeyPair> = (0..MACHINES).map(|_| KeyPair::new()).collect();
    let stakes: HashMap<PublicKey, i64> = keys.iter().map(|key| (key.pubkey(), 10)).collect();
    let sockets: Vec<UdpSocket> =
        (0..MACHINES).map(|_| UdpSocket::bind("127.0.0.1:0").unwrap()).collect();
    let addrs: Vec<_> = sockets.iter().map(|socket| socket.local_addr().unwrap()).collect();
    let clock = Clock::new(SystemTime::now(), Duration::from_secs(1));
    let told: Told = Arc::new(Mutex::new(vec![]));
    let stop = Arc::new(AtomicBool::new(false));
    let (mut nodes, mut liar) = (vec![], None);
    for (key, socket) in keys.into_iter().zip(sockets) {
        let machine = Machine::new(key, &opening, &seed, &stakes, HASHES_PER_TURN).unwrap();
        if liar.is_some() {
            nodes.push(Node::start(machine, socket, &addrs, clock).unwrap());
            continue;
        }
        socket.set_read_timeout(Some(Duration::from_millis(10))).unwrap();
        let (others, told, stop) = (addrs[1..].to_vec(), told.clone(), stop.clone());
        liar = Some(spawn(move || run_liar(machine, &socket, &others, clock, &told, &stop)));
    }

    println!("\nalice, bob and carol open a wallet. each key is kept in a file.");
    let folder = temp_dir().join(format!("loomi-wallet-demo-{}", id()));
    fs::create_dir_all(&folder).unwrap();
    let open = |name: &str| {
        let path = folder.join(format!("{}.json", name));
        Wallet::open(&path, seed, stakes.clone(), &addrs).expect("the wallet can't be opened")
    };
    let (alice, bob, carol) = (open("alice"), open("bob"), open("carol"));
    let bank = Wallet::new(mint.keypair(), seed, stakes.clone(), &addrs).unwrap();
    let (a, b, c) = (alice.pubkey(), bob.pubkey(), carol.pubkey());
    let people = vec![("alice", a), ("bob", b), ("carol", c), ("the bank", mint.pubkey())];
    let names = people.iter().map(|(name, key)| (whole(key), name.to_string())).collect();
    let mut demo = Demo { names, told };
    for &(name, ref key) in &people[..3] {
        println!("  {} is {}", name, short(key));
    }
    for &(name, key) in &people[..3] {
        demo.prove(&bank, &bank.pay(key, 100), &format!("the bank pays {} 100", name));
    }

    println!("\nalice pays bob twice, and looks at what she has left.");
    let payment = alice.pay(b, 10);
    demo.prove(&alice, &payment, "alice pays bob 10");
    demo.prove(&alice, &alice.pay(b, 10), "alice pays bob 10");
    demo.amount(alice.balance_of(&a, PATIENCE), "alice has {}, and that is proven.");

    println!("\ncarol tries to pay more than she has.");
    let too_much = carol.pay(b, 500);
    if carol.prove(&too_much, Duration::from_secs(4)).is_some() {
        println!("  it went through, and that should be impossible. i stop here.");
        exit(1);
    }
    println!("  carol pays bob 500. nobody could prove it, so it didn't happen.");

    println!("\nbob closes his wallet, and opens it again from the file.");
    drop(bob);
    let bob = open("bob");
    assert_eq!(bob.pubkey(), b, "this is somebody else");
    demo.amount(bob.balance_of(&b, PATIENCE), "it is the same bob, and he has {}.");

    println!("\nalice makes a coin of her own, for tickets.");
    let made = alice.make_coin(1_000);
    let tickets = made.get_signature().unwrap();
    demo.names.push((whole(&tickets), "tickets".to_string()));
    demo.prove(&alice, &made, "alice makes 1000 tickets");
    demo.prove(&alice, &alice.send_coin(tickets, b, 2), "alice sends bob 2 tickets");
    demo.amount(bob.coin_balance(&tickets, &b, PATIENCE), "bob has {} tickets.");

    println!("\nbob publishes a fund for carol. it keeps the money until there is 50 of it, and \
        then she gets it all. these are the steps:");
    let text = "\
        load 0  paid  add  store 0      # count what comes in\n\
        load 0  50  less  jump-if done  # that isn't enough yet\n\
        {carol}  load 0  pay            # she gets all of it\n\
        0  store 0                      # start again\n\
        done:";
    text.lines().for_each(|line| println!("    {}", line));
    let code = program_text::parse(&text.replace("{carol}", &whole(&c))).unwrap();
    let publish = bob.publish(code);
    let fund = publish.get_signature().unwrap();
    demo.names.push((whole(&fund), "fund".to_string()));
    demo.prove(&bob, &publish, "bob publishes the fund");
    demo.prove(&alice, &alice.call(fund, 20, vec![]), "alice puts in 20");
    demo.amount(alice.held_by(&fund, PATIENCE), "the fund holds {}.");
    demo.prove(&bob, &bob.call(fund, 35, vec![]), "bob puts in 35");
    demo.amount(bob.held_by(&fund, PATIENCE), "the fund holds {}.");
    demo.amount(carol.balance_of(&c, PATIENCE), "carol has {}.");

    println!("\nhow often each wallet caught a machine in a lie:");
    for (name, wallet) in vec![("alice", &alice), ("bob", &bob), ("carol", &carol)] {
        let lies: Vec<_> = (1..).zip(&addrs)
            .map(|(number, addr)| format!("machine {}: {}", number, wallet.lies(addr)))
            .collect();
        println!("  {}'s wallet: {}", name, lies.join(", "));
    }

    println!("\nthe explorer has no key and no copy. it looks up one payment by its signature.");
    let explorer = Visitor::new(stakes, &addrs).unwrap();
    let proof = explorer.find(&payment.seal()).unwrap_or_else(|| give_up());
    if let Event::Transaction(ref tr) = proof.receipt.event {
        if let Plan::Pay(ref paid) = tr.plan {
            let line = format!("{} pays {} {}", short(&tr.from), short(&paid.to), paid.tokens);
            println!("  {}: {}", short(&tr.sig), demo.with_names(&line));
        }
    }
    println!("\nthe newest turns:");
    let newest = explorer.newest_turns(4, HASHES_PER_TURN, PATIENCE);
    demo.print(&explain_turns(&newest.unwrap_or_else(|| give_up())));

    // Reading everything means that no machine can leave anything out.
    let history = explorer.whole_history(&opening, HASHES_PER_TURN, PATIENCE);
    let history = history.unwrap_or_else(|| give_up());
    for &(name, ref key) in &[people[0], people[2]] {
        println!("\nwhat happened to {}:", name);
        demo.print(&explain_person(&history, &seed, key));
    }

    println!("\nthe explorer works out all the money again from the {} turns it read.",
        history.len() - opening.len());
    let acc = Accountant::replay(&history, &seed, None).expect("the ledger doesn't add up");
    let money: Vec<_> = people.iter()
        .map(|(name, key)| format!("{} {}", name, acc.get_balance(key).unwrap_or(0)))
        .collect();
    println!("  {}", money.join(", "));
    let total = acc.balances.values().sum::<i64>();
    assert_eq!(total, mint.tokens, "money appeared or was lost");
    println!("that is {} in all, the same as at the start. it caught machine 1 in {} lies.",
        total, explorer.lies(&addrs[0]));

    stop.store(true, Ordering::Relaxed);
    liar.unwrap().join().unwrap();
    nodes.into_iter().for_each(|node| drop(node.stop()));
    fs::remove_dir_all(&folder).unwrap();
}
