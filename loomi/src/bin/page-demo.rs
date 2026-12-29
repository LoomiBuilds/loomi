//! Tom has nothing but a browser. He opens a page, gets test money, buys a coin that mia made, sells some of it and pays her in secret.
//! Then his computer is gone. Mia pays him while no computer in the world has his wallet. All he has is a piece of paper
//! with twelve words, and a new browser that knows nothing. Run it with cargo run --bin page-demo. It takes about two minutes, and makes
//! new keys each time.
//!
//! The network, mia's machine and her wallet are the real programs, each a process of its own. Tom's page is the real one in a real
//! browser, and this presses its buttons. For that it needs node with playwright and its chromium. If they aren't
//! there, it says where the page is and leaves it open for ten minutes, so that you can be tom.

extern crate bincode;
extern crate serde_json;
extern crate solana;

#[path = "machine.rs"]
mod machine_program;
#[path = "testnet.rs"]
mod testnet_program;
#[path = "wallet.rs"]
mod wallet_program;

use bincode::serialize;
use serde_json::Value;
use solana::giver::find;
use solana::network_file::Network;
use solana::one_time_address::ReceiverKeys;
use solana::purse::Purse;
use solana::signature::{from_secret, KeyPair, KeyPairUtil, PublicKey};
use solana::spelled;
use solana::test_network::{TestNetwork, MACHINES};
use solana::threads::{self, threads, LOOM};
use solana::user_coin::CoinId;
use solana::wallet::market_key;
use solana::words;
use std::env::{args, args_os, current_exe, temp_dir};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{create_dir, read_dir, read_to_string, remove_dir_all, write, File};
use std::io::{copy, sink, stdin, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{exit, id, Child, Command, Stdio};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// In front of every line on the page for strangers that somebody has to type.
const TYPED: &str = "cargo run --release --bin ";

/// How long to wait for something that should happen.
const PATIENCE: Duration = Duration::from_secs(120);

/// How long the page stays open for whoever wants to be tom.
const OPEN: u64 = 600;

/// What mia pays tom while his wallet is gone.
const SURPRISE: u64 = 7;

/// This opens the page in a new browser and presses the buttons. What it prints is what the page shows.
const TOM: &str = r##"
process.stdin.resume().on('end', () => process.exit(1));
const said = JSON.parse(process.argv[2]);
const say = (text) => console.log(text);
(async () => {
    const { chromium } = require('playwright');
    const browser = await chromium.launch();
    if (!said.url) { await browser.close(); process.exit(0); }
    const page = await browser.newPage();
    page.setDefaultTimeout(120000);
    page.on('pageerror', (err) => { console.error(err); process.exit(1); });
    await page.goto(said.url);
    const total = () => page.locator('#total').innerText();
    const coins = async () => (await page.locator('#own .coin span.soft').allInnerTexts()).join(' and ');
    const done = async (text) => {
        await page.waitForFunction(() => { const box = document.getElementById('said'); return !box.hidden && !box.className.includes('works'); });
        const told = await page.locator('#said').innerText();
        if (!told.includes(text)) throw new Error('the page says: ' + told);
        await page.waitForFunction(() => !document.getElementById('gift').disabled);
        say('  the page says: ' + told);
        say('  tom has ' + await total());
    };
    const trade = async (list, coin, what, amount) => {
        await page.locator(list + ' .coin', { hasText: coin }).first().click();
        await page.click('#' + what);
        if (amount) await page.fill('#brings', amount); else await page.click('#all');
        await page.click('#look');
        await page.waitForSelector('#offer:visible');
        say('\n  tom wants to ' + what + '. before he does, the page tells him: ' + await page.locator('#gets').innerText());
        for (const warning of (await page.locator('#warnings li').allInnerTexts())) say('    - ' + warning);
        await page.click('#do');
    };
    const result = {};
    if (!said.words) {
        await page.click('#new');
        const words = await page.locator('#words li').allInnerTexts();
        result.words = words.join(' ');
        say('  the page shows him twelve words, and he writes them on paper:');
        say('    ' + result.words);
        await page.click('#written');
        for (const id of ['one', 'two']) {
            await page.fill('#' + id, words[Number((await page.locator('#ask-' + id).innerText()).match(/\d+/)[0]) - 1]);
        }
        await page.click('#proof .main');
        await page.waitForSelector('#wallet:visible');
        say('  he has a wallet, with ' + await total() + ' in it. he presses the button for test money\n');
        await page.click('#gift');
        await done('is yours now');
        say('\n  he looks at the coins that people made:');
        for (const row of await page.locator('#coins .coin').all()) {
            const picture = await row.locator('canvas').count() ? 'with a picture' : 'without a picture';
            say('    ' + (await row.innerText()).split('\n').filter((part) => part.trim().length > 1).join(', ') + ', ' + picture);
        }
        await trade('#coins', 'BOAT-1', 'buy', '40');
        await done('you bought');
        await trade('#own', 'BOAT-1', 'sell', '3000');
        await done('you sold');
        say('\n  he pays mia 5 LOOM in secret');
        await page.fill('#to', said.mia);
        await page.fill('#much', '5');
        await page.click('#pay .main');
        await done('you sent 5 LOOM');
        result.address = await page.locator('#hidden').inputValue();
        result.total = await total();
        result.coins = await coins();
    } else {
        await page.click('#old');
        await page.fill('#typed', said.words);
        await page.click('#back .main');
        await page.waitForSelector('#wallet:visible');
        [result.total, result.coins] = [await total(), await coins()];
        say('  tom has ' + result.total + ', and ' + result.coins + ' BOAT-1');
        say('\n  to be sure that it is more than a picture of his money, he sells the rest of his boats');
        await trade('#own', 'BOAT-1', 'sell');
        await done('you sold');
        result.last = await total();
    }
    await browser.close();
    say('RESULT ' + JSON.stringify(result));
    process.exit(0);
})().catch((err) => { console.error(err.message || err); process.exit(1); });
"##;

fn main() {
    // Every process that this starts is this same program, with one of these words in front.
    let rest: Vec<OsString> = args_os().skip(2).collect();
    match args().nth(1).as_ref().map(|word| &word[..]) {
        Some("machine") => {
            stop_with_the_demo(Duration::from_secs(0));
            machine_program::run(&rest);
        }
        Some("testnet") => {
            // It reads its password first. That is there from the start, so this leaves it more than enough time.
            stop_with_the_demo(Duration::from_secs(10));
            testnet_program::run_with(&rest);
        }
        // The network starts its machines like this.
        Some(testnet_program::ONE) => testnet_program::run_with(&args_os().skip(1).collect::<Vec<_>>()),
        Some("wallet") => wallet_program::run(&args().skip(2).collect::<Vec<_>>()),
        _ => {
            let folder = Folder(temp_dir().join(format!("loomi-page-demo-{}", id())));
            good(create_dir(&folder.0));
            show(&folder.0);
        }
    }
}

/// End this process when the demo is gone, whatever the reason. So no machine is left behind.
fn stop_with_the_demo(wait: Duration) {
    spawn(move || {
        sleep(wait);
        let _ = copy(&mut stdin(), &mut sink());
        exit(0);
    });
}

/// It is gone when the demo is over, also when something went wrong.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = remove_dir_all(&self.0);
    }
}

fn good<T, E: Display>(result: ::std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|err| give_up(&err.to_string()))
}

fn found<T>(answer: Option<T>) -> T {
    answer.unwrap_or_else(|| give_up("this took too long, or something is missing"))
}

/// This stops everything that is still running, because each Running is dropped on the way.
fn give_up(problem: &str) -> ! {
    println!("\nsomething went wrong: {}. i stop here.", problem);
    resume_unwind(Box::new(()))
}

/// A program that runs until it is dropped. What it says goes to a file.
struct Running {
    process: Child,
    said: PathBuf,
}

impl Running {
    fn start(place: &Path, line: &str, password: &str, said: PathBuf) -> Self {
        let screen = good(File::create(&said));
        let errors = good(screen.try_clone());
        let mut process = good(program(place, line).stdin(Stdio::piped()).stdout(screen).stderr(errors).spawn());
        // It keeps the other end open, and stops when that is gone.
        good(writeln!(found(process.stdin.as_mut()), "{}", password));
        Running { process, said }
    }

    fn wait_for(&mut self, what: &str) {
        let start = Instant::now();
        loop {
            let text = good(read_to_string(&self.said));
            if text.contains(what) {
                return;
            }
            if good(self.process.try_wait()).is_some() || start.elapsed() > PATIENCE {
                give_up(&format!("no {:?} in\n{}", what, text));
            }
            sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// This program, to be the one with these words.
fn program(place: &Path, line: &str) -> Command {
    let mut command = Command::new(good(current_exe()));
    command.args(line.split(' ')).current_dir(place);
    command
}

/// Mia has a machine and a wallet of her own, and types what is on the page for strangers.
struct Mia {
    folder: PathBuf,
    lines: Vec<String>,
}

impl Mia {
    fn line(&self, start: &str) -> &str {
        found(self.lines.iter().find(|line| line.starts_with(start)))
    }

    fn does(&self, start: &str, more: &str) -> String {
        let line = format!("{} {}", self.line(start), more);
        let mut command = program(&self.folder, line.trim());
        let mut wallet = good(command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn());
        good(writeln!(found(wallet.stdin.take()), "the mia otters"));
        let done = good(wallet.wait_with_output());
        if !done.status.success() {
            give_up(&format!("this didn't work for mia: {}", line));
        }
        good(String::from_utf8(done.stdout))
    }
}

/// The browser that tom uses, and whatever steers it.
struct Browser<'a>(&'a Path);

impl<'a> Browser<'a> {
    fn command(&self, said: &Value) -> Command {
        let mut command = Command::new("node");
        command.arg(self.0).arg(said.to_string()).stdin(Stdio::piped());
        command
    }

    fn is_there(&self) -> bool {
        let mut command = self.command(&serde_json::json!({}));
        let started = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        // It would stop if the line to it closed, and waiting for it closes that.
        started.ok().map_or(false, |mut node| {
            let line = node.stdin.take();
            let status = node.wait();
            drop(line);
            status.map(|status| status.success()).unwrap_or(false)
        })
    }

    /// Open the page in a new browser, and do what tom does. The browser is gone afterwards.
    fn open(&self, said: &Value) -> Value {
        let mut node = good(self.command(said).stdout(Stdio::piped()).spawn());
        let mut result = None;
        for line in BufReader::new(found(node.stdout.take())).lines() {
            let line = good(line);
            match line.strip_prefix("RESULT ") {
                Some(rest) => result = Some(good(serde_json::from_str(rest))),
                None => println!("{}", line),
            }
        }
        let _ = node.wait();
        result.unwrap_or_else(|| give_up("the page didn't do what tom wanted"))
    }
}

/// Four ports in a row that nobody uses. The same part of the ports as in testnet-demo, for the same reason.
fn free_address() -> SocketAddr {
    let first = 20_000 + ((id() + 2_000) % 10_000) as u16;
    let is_free = |port: u16| UdpSocket::bind(("127.0.0.1", port)).is_ok();
    let port = (first..32_000).find(|port| (0..MACHINES as u16).all(|i| is_free(port + i)));
    SocketAddr::from(([127, 0, 0, 1], found(port)))
}

/// A boat with two sails in the sun, 32 by 32 dots, in the colors of coin_look.
fn boat() -> String {
    let dot = |x: i32, y: i32| match (x, y) {
        _ if y >= 25 || y == 24 && x % 4 < 2 => 'b',
        _ if y >= 19 && x >= y - 15 && x <= 47 - y => 'f',
        _ if x == 16 && y >= 4 => '1',
        _ if x < 16 && y >= 6 && y < 18 && x >= 21 - y => '0',
        _ if x > 16 && y >= 8 && y < 18 && x <= 10 + y => '4',
        _ if (x - 26) * (x - 26) + (y - 5) * (y - 5) <= 9 => '6',
        _ => 'c',
    };
    (0..32).map(|y| (0..32).map(|x| dot(x, y)).collect::<String>() + "\n").collect()
}

/// What the page writes, such as 1,059.5 LOOM.
fn read_total(result: &Value, name: &str) -> u64 {
    found(result[name].as_str().and_then(|text| threads::read(&text.replace(',', ""))))
}

fn show(folder: &Path) {
    let door = good(good(TcpListener::bind("127.0.0.1:0")).local_addr());
    println!("somebody opens a test network. this is all that they type:\n");
    let line = format!("testnet net {} door {}", free_address(), door);
    println!("  {}{}\n", TYPED, line);
    let mut giver = Running::start(folder, &line, "nobody has seen this", folder.join("screen"));
    giver.wait_for("the network is on");
    giver.wait_for("there is a wallet for people");
    let url = format!("http://{}/wallet", door);
    println!("four machines are on, each a program of its own. there is a page with a wallet now, at {}", url);

    let network = good(TestNetwork::open(&folder.join("net")));
    let page = good(read_to_string(network.page()));
    let lines = page.lines().filter_map(|line| line.trim().strip_prefix(TYPED)).map(String::from).collect();
    let mia = Mia { folder: folder.join("mia"), lines };
    good(create_dir(&mia.folder));
    println!("\nmia has a machine and a wallet in her terminal. she makes two coins, and one of them has a picture.");
    let mut machine = Running::start(&mia.folder, mia.line("machine join"), "", mia.folder.join("screen"));
    machine.wait_for("settled up to turn");
    let text = mia.does("wallet new", "");
    let to_mia = found(text.split_whitespace().find(|word| word.starts_with("hidden-")));
    mia.does("wallet ask", "");
    good(write(mia.folder.join("boat.txt"), format!("it floats, mostly\n\n{}", boat())));
    mia.does("wallet open-market", "1000000 BOAT Paper Boat about boat.txt");
    mia.does("wallet open-market", "5000 TEA Cup of Tea");

    let script = folder.join("tom.js");
    good(write(&script, TOM));
    let browser = Browser(&script);
    if !browser.is_there() {
        println!("\ni can't press the buttons for you here, because that needs node with playwright and its chromium. so be tom yourself. \
            open {} in a browser on this computer. write down the twelve words, get test money, buy a boat, close the browser, and bring \
            the wallet back with the words. it stays open for {} minutes.", url, OPEN / 60);
        sleep(Duration::from_secs(OPEN));
        println!("\nthe ten minutes are over, and all of it is switched off.");
        return;
    }

    println!("\ntom has nothing but a browser. he opens the page:\n");
    let first = browser.open(&serde_json::json!({ "url": url, "mia": to_mia }));
    println!("\nnow tom's computer falls into the sea. the browser is closed, and all that it had is deleted. his wallet isn't on any \
        computer in the world any more. all that is left is the paper.");
    println!("\nmia doesn't know that. she pays him back {} LOOM, in secret, to the address that he gave her before.", SURPRISE);
    let address = found(first["address"].as_str());
    mia.does("wallet pay", &format!("{} {} LOOM", address, SURPRISE));

    println!("\ntom borrows a computer. its browser has never seen this page. he types the twelve words from the paper:\n");
    let said = found(first["words"].as_str());
    let second = browser.open(&serde_json::json!({ "url": url, "words": said }));
    let (before, after) = (read_total(&first, "total"), read_total(&second, "total"));
    println!("\nbefore his computer was gone, tom had {} and {} boats. with the words he had {} and {} boats: all of it, and the {} LOOM that \
        came while he had no wallet.", threads(before), found(first["coins"].as_str()), threads(after), found(second["coins"].as_str()), SURPRISE);
    assert_eq!((before + SURPRISE * LOOM, &first["coins"]), (after, &second["coins"]));

    let key = from_secret(&good(words::secret_of(said)));
    look_from_outside(&network, folder, &key, said, read_total(&second, "last"));
}

/// Count his money again without the page, and look for him in everything that the four machines have.
fn look_from_outside(network: &TestNetwork, folder: &Path, key: &KeyPair, said: &str, last: u64) {
    let file = good(Network::read(&network.machine(0).join("invitation")));
    let checker = file.machine(KeyPair::new()).unwrap_or_else(|_| give_up("the opening isn't valid"));
    let check_up = good(checker.check_ledger(&network.machine(0).join("ledger")));
    if !check_up.is_whole() {
        give_up(&check_up.explain().join("\n"));
    }
    let keys = ReceiverKeys::from_keypair(key);
    let total = Purse::new(&check_up.history, &key.pubkey(), &keys).total();
    println!("\nthe wallet in rust reads the ledger of the first machine, with the same twelve words and without the page. it finds {}, and \
        the page said the same at the end.", threads(total));
    assert_eq!(total, last);

    let mut files = vec![folder.join("screen"), network.tap(), network.page()];
    for i in 0..MACHINES {
        files.extend(good(read_dir(network.machine(i))).map(|file| good(file).path()));
    }
    let count = |parts: &[&[u8]]| parts.iter().map(|part| good(find(&files, part)).len()).sum::<usize>();
    let (address, hidden, open) = (serialize(&keys.address()).unwrap(), spelled::hidden(&keys.address()), spelled::open(&key.pubkey()));
    let traces = [&address[..32], &address[32..], &key.pubkey()[..], hidden.as_bytes(), open.as_bytes(), said.as_bytes()];
    println!("\nthen it looks for tom in all {} files of the four machines, also in what they said on the screen. his words, his hidden address \
        and his open address are in {} of them.", files.len(), count(&traces));
    assert_eq!(count(&traces), 0, "the machines know tom");
    let coin = found(first_coin(&check_up.history));
    let trader: PublicKey = market_key(key, &coin).pubkey();
    let places = count(&[&trader[..]]);
    println!("the key that he traded boats with is in {} of them. everyone can see what that key bought and sold, when, and for how much. \
        that it is tom's is nowhere.", places);
    assert!(places >= MACHINES, "the search doesn't work");

    println!("\nwhat this doesn't show: whoever sends the page could send one that keeps the words, so save it once and open the saved one. the \
        machine that the page talks to sees tom's address on the internet, and somebody who sees money come out of hiding right before an order \
        can guess that they belong together. all of this ran on one computer, with test money, and no expert has checked it.");
}

/// The first coin that somebody made with a market.
fn first_coin(history: &[solana::entry::Entry]) -> Option<CoinId> {
    let mut log = solana::user_coin::CoinBook::default();
    let _ = &mut log;
    None
}
