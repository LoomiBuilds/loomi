//! A wallet for a network that somebody opened with `machine open`:
//!
//!     cargo run --bin wallet new <wallet>                                   make a new one
//!     cargo run --bin wallet show <wallet> <machine>                        what is in it
//!     cargo run --bin wallet pay <wallet> <machine> <address> <amount>      pay in secret
//!     cargo run --bin wallet ask <wallet> <machine>                         get some test money
//!     cargo run --bin wallet hide <wallet> <machine> <amount>
//!     cargo run --bin wallet unhide <wallet> <machine> <amount>
//!     cargo run --bin wallet pay-openly <wallet> <machine> <address> <amount>
//!     cargo run --bin wallet forget <wallet>
//!
//! Anyone can make a coin of their own, and use a program that lives in the ledger. All of this is paid with open
//! money, and everyone sees who does it. There are no hidden ones of these coins yet:
//!
//!     cargo run --bin wallet make-coin <wallet> <machine> <how many> <ticker> <name>
//!     cargo run --bin wallet find-coin <wallet> <machine> <coin>            who made it, and how many there are
//!     cargo run --bin wallet send-coin <wallet> <machine> <coin> <open address> <how many>
//!     cargo run --bin wallet publish <wallet> <machine> <file>              a program in plain words
//!     cargo run --bin wallet call <wallet> <machine> <program> <money> <what to say to it> ...
//!
//! A coin can also have a market, where anybody can buy and sell it. See `market` for how that is fair:
//!
//!     cargo run --bin wallet open-market <wallet> <machine> <how many> <ticker> <name> [about <file>]
//!     cargo run --bin wallet price <wallet> <machine> <coin> [buy or sell] [<amount>]     only look
//!     cargo run --bin wallet buy <wallet> <machine> <coin> <threads> [<the fewest you take>]
//!     cargo run --bin wallet buy <wallet> <machine> <coin> <threads> within <percent>
//!     cargo run --bin wallet sell <wallet> <machine> <coin> <how many or all> [<the fewest threads you take>]
//!     cargo run --bin wallet take-home <wallet> <machine>                   hide what came back from markets
//!
//! The price can move before an order has its turn. If you say nothing, you get at most 5 percent less than you were
//! shown, or everything back. For big orders it is less than 5, see `preview`. Say within and a number to choose that
//! yourself, for buy and for sell. With a small number a machine that cheats earns less, and with a big one your order still goes through when many others buy.
//!
//! What somebody buys is paid with secret money, by a key that this wallet only uses for that one coin. Everyone sees what
//! this key does, but not whose it is. What a sale brings goes back into hiding. The file for `about` has what
//! you say about the coin, then an empty line, and then a picture if you like, see `coin_look`.
//!
//! For <coin>, say its ticker, such as BOAT. Somebody else can make a coin with the same one. Then add its number,
//! such as BOAT-2, or give its id. Whoever has nothing in the open can still make a coin and send it: the fee comes
//! out of hiding first, and nothing more. See `coin_finder`.
//!
//! These are for somebody who has a machine too, in a network that has stakes. See `owner`:
//!
//!     cargo run --bin wallet stake <wallet> <machine> <amount>              put up money for it
//!     cargo run --bin wallet unstake <wallet> <machine> <amount or all>     ask to get it back
//!     cargo run --bin wallet collect <wallet> <machine>                     hide what it earned
//!
//! The money of the network is called threads, and a million of them are 1 LOOM. Every <amount>, <money> or <threads> is
//! something like 2.5 LOOM, or a number of threads. A coin that somebody made is never called either, so nobody can mistake
//! one for the other. Of those, there are only whole ones.
//!
//! For <machine>, give the folder of your own machine. The wallet then talks to that one and to
//! nobody else, and the machine hands payments on quietly, see `quiet`. If you have none, give the
//! invitation. Then the wallet reads the ledger from every machine, because one that isn't yours
//! could show an old one, and hands payments to one of them, picked by chance.
//!
//! Only secret money can pay in secret. If there isn't enough, this says so, and doesn't use open
//! money instead. It doesn't hide some on the way either: everyone sees when that is done and how
//! much it is, so right before a payment it would give the payment away.
//!
//! It remembers how far it has read the ledger, in a file next to the wallet, and takes nothing older from any
//! machine. See `seen`.
//!
//! If the network has rules that this program doesn't know, it says so and doesn't pay, see `versions`.
//!
//! It asks for the password each time. The machines are told no key and no address, because
//! everything in the wallet is found by reading the whole ledger. But without a machine of your
//! own, one of them sees which computer hands in a payment. And the others see that this computer
//! read the ledger right before, so they can guess. What goes to a machine and back is locked, see
//! `wire`. Whoever can watch the wires still sees that this computer talks to it, when, and about how much.

extern crate solana;

use solana::accountant::{Accountant, AccountingError};
use solana::coin_finder;
use solana::coin_look::CoinLook;
use solana::coin_name::CoinName;
use solana::event::Event;
use solana::home::{Card, Home, Invitation};
use solana::key_file;
use solana::one_time_address::ReceiverKeys;
use solana::owner::Owned;
use solana::password;
use solana::market::{Market, OPENING};
use solana::market_card::MarketCard;
use solana::plan::Plan;
use solana::pool::{Order, Side, SUPPLY};
use solana::preview::{self, Preview};
use solana::price::period_in;
use solana::program::{ProgramError, Value};
use solana::program_text;
use solana::purse::Purse;
use solana::ring_payment::RING_SIZE;
use solana::seen::Seen;
use solana::signature::{KeyPair, KeyPairUtil, PublicKey, Signature};
use solana::spelled;
use solana::stake_book::{stakes_in, LOCKED};
use solana::stamp::PERIOD;
use solana::threads::{self, test_threads, threads};
use solana::unsent::Unsent;
use solana::user_coin::{CoinAction, CoinId, MadeCoin};
use solana::versions::{explain_wallet_change, explain_wallet_stop, MARKETS, NAMED_COINS, VERSION};
use solana::visitor::WAIT;
use solana::wallet::{order_ends, Wallet};
use solana::wish::LEAST_WORK;
use std::cell::RefCell;
use std::env::args;
use std::fs::read_to_string;
use std::io::{Error, ErrorKind, Result};
use std::net::SocketAddr;
use std::path::Path;
use std::process::exit;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How long to wait for the machines.
const PATIENCE: Duration = Duration::from_secs(60);

/// How long to wait for test money, and how many numbers to try between two looks.
const WAIT_FOR_GIFT: Duration = Duration::from_secs(300);
const TRIES: u64 = 500_000;

/// If an order is settled in so many turns or fewer, wait for it.
const SOON: u64 = 30;

/// How long to look for one that is on.
const HELLO: Duration = Duration::from_secs(15);

#[allow(dead_code)]
fn main() {
    run(&args().skip(1).collect::<Vec<_>>());
}

/// Do what these words say. `spy-demo` uses this too.
pub fn run(args: &[String]) {
    let args = match args.first() {
        // Behind how many of a coin there are comes its ticker, and that is never a unit.
        Some(what) if what == "make-coin" || what == "open-market" => args.to_vec(),
        _ => threads::join_words(args),
    };
    let args: Vec<&str> = args.iter().map(|arg| &arg[..]).collect();
    let done = match args[..] {
        ["new", wallet] => new(Path::new(wallet)),
        ["show", wallet, place] => Pocket::open(wallet, place).and_then(|pocket| pocket.show()),
        ["pay", wallet, place, to, amount] => pay(wallet, place, to, amount),
        ["ask", wallet, place] => ask(wallet, place),
        ["hide", wallet, place, amount] => hide(wallet, place, amount),
        ["unhide", wallet, place, amount] => unhide(wallet, place, amount),
        ["pay-openly", wallet, place, to, amount] => pay_openly(wallet, place, to, amount),
        ["make-coin", wallet, place, amount] => make_coin(wallet, place, amount, None),
        ["make-coin", wallet, place, amount, ticker, ref name @ ..] => {
            let name = CoinName::new(&name.join(" "), ticker).or_else(wrong);
            name.and_then(|name| make_coin(wallet, place, amount, Some(name)))
        }
        ["open-market", wallet, place, amount, ticker, ref words @ ..] => {
            open_market(wallet, place, amount, ticker, words)
        }
        ["price", wallet, place, coin] => show_price(wallet, place, coin, None),
        ["price", wallet, place, coin, "buy", amount] => show_price(wallet, place, coin, Some((Side::Buy, amount))),
        ["price", wallet, place, coin, "sell", amount] => show_price(wallet, place, coin, Some((Side::Sell, amount))),
        ["buy", wallet, place, coin, amount] => trade(wallet, place, coin, Side::Buy, amount, &[]),
        ["buy", wallet, place, coin, amount, ref limit @ ..] if limit.len() < 3 => {
            trade(wallet, place, coin, Side::Buy, amount, limit)
        }
        ["sell", wallet, place, coin, amount] => trade(wallet, place, coin, Side::Sell, amount, &[]),
        ["sell", wallet, place, coin, amount, ref limit @ ..] if limit.len() < 3 => {
            trade(wallet, place, coin, Side::Sell, amount, limit)
        }
        ["take-home", wallet, place] => take_home(wallet, place),
        ["find-coin", wallet, place, coin] => find_coin(wallet, place, coin),
        ["send-coin", wallet, place, coin, to, amount] => send_coin(wallet, place, coin, to, amount),
        ["publish", wallet, place, file] => publish(wallet, place, file),
        ["call", wallet, place, program, tokens, ref input @ ..] => call(wallet, place, program, tokens, input),
        ["stake", wallet, place, amount] => stake(wallet, place, amount),
        ["unstake", wallet, place, amount] => unstake(wallet, place, amount),
        ["collect", wallet, place] => collect(wallet, place),
        ["forget", wallet] => forget(Path::new(wallet)),
        _ => {
            eprintln!("say one of these: new <wallet>, show <wallet> <machine>, \
                pay <wallet> <machine> <address> <amount>, ask <wallet> <machine>, hide <wallet> <machine> <amount>, \
                unhide <wallet> <machine> <amount>, \
                pay-openly <wallet> <machine> <address> <amount>, make-coin <wallet> <machine> <how many> <ticker> <name>, \
                find-coin <wallet> <machine> <coin>, \
                open-market <wallet> <machine> <how many> <ticker> <name>, and about <file> behind it if you like, \
                price <wallet> <machine> <coin>, and buy <threads> or sell <how many> behind it if you like, \
                buy <wallet> <machine> <coin> <threads>, sell <wallet> <machine> <coin> <how many or all>, \
                and within <percent> behind those two if you like, take-home <wallet> <machine>, \
                send-coin <wallet> <machine> <coin> <address> <how many>, publish <wallet> <machine> <file>, \
                call <wallet> <machine> <program> <money> <what to say to it>, or forget <wallet>. with a \
                machine of your own: stake <wallet> <machine> <amount>, unstake <wallet> <machine> \
                <amount or all>, collect <wallet> <machine>. \
                for <machine>, give the folder of your own machine, or the invitation if you \
                have none.");
            exit(2);
        }
    };
    if let Err(err) = done {
        eprintln!("this didn't work: {}", err);
        exit(1);
    }
}

fn wrong<T, P: Into<String>>(problem: P) -> Result<T> {
    Err(Error::new(ErrorKind::InvalidInput, problem.into()))
}

fn read_amount(text: &str) -> Result<u64> {
    // The accountant counts open money with a sign, so more than this can't be in there.
    let most = i64::max_value() as u64;
    let amount = text.parse().ok().filter(|amount| *amount > 0 && *amount <= most);
    amount.map_or_else(|| wrong("an amount has to be a number above 0"), Ok)
}

/// The same for the network's own money. That can be 2.5 LOOM too.
fn read_money(text: &str) -> Result<u64> {
    let amount = threads::typed(text).filter(|amount| *amount > 0 && *amount <= i64::max_value() as u64);
    amount.map_or_else(|| wrong("an amount has to be a number above 0, such as 2.5 LOOM. it can have six places after \
        the point at most. without the word it is a whole number of threads"), Ok)
}

fn ask_password(wallet: &Path, is_new: bool) -> Result<String> {
    println!("{} for {}. it can be seen while you type:",
        if is_new { "choose a password" } else { "the password" }, wallet.display());
    password::ask()
}

fn open_key(wallet: &Path) -> Result<(KeyPair, String)> {
    if !wallet.exists() {
        return wrong(format!("there is no wallet called {}", wallet.display()));
    }
    let password = ask_password(wallet, false)?;
    Ok((key_file::open_locked(wallet, &password)?, password))
}

fn print_addresses(key: &KeyPair) {
    println!("to get paid in secret, give people this address:");
    println!("  {}", spelled::hidden(&ReceiverKeys::from_keypair(key).address()));
    println!("everyone can see what is paid to this one, and what it pays:");
    println!("  {}", spelled::open(&key.pubkey()));
}

fn new(wallet: &Path) -> Result<()> {
    if wallet.exists() {
        return wrong("there is a file with this name already");
    }
    let key = key_file::open_or_create_locked(wallet, &ask_password(wallet, true)?)?;
    println!("this wallet is in {} now. if that file or its password is lost, so is the money.",
        wallet.display());
    print_addresses(&key);
    Ok(())
}

fn forget(wallet: &Path) -> Result<()> {
    // Whoever doesn't know the password can't make the owner pay twice.
    open_key(wallet)?;
    Unsent::next_to(wallet).clear()?;
    println!("this wallet won't send its last payment again. it went out before, so it may still \
        happen. if you pay again, it could be paid twice, and two secret payments with the same \
        coin give away which coin it is.");
    Ok(())
}

/// Which network is it, and which machines may this wallet talk to? With a machine of its own, only
/// to that one, and then this returns its key too.
fn find_machines(place: &Path) -> Result<(Invitation, Vec<Card>, Option<KeyPair>)> {
    if place.is_dir() {
        let home = Home::open(place)?;
        return Ok((home.invitation()?, vec![home.card().clone()], Some(home.key()?)));
    }
    let invitation = Invitation::read(place)?;
    let machines = invitation.machines.clone();
    Ok((invitation, machines, None))
}

/// An open wallet, and what the ledger says about it.
struct Pocket {
    wallet: Wallet,
    invitation: Invitation,
    unsent: Unsent,
    seen: RefCell<Seen>,
    password: String,
    secret: Purse,
    open: u64,
    /// Everything that is in the open.
    books: Accountant,
    /// The machine of whoever has this wallet, if there is one.
    own: Option<Owned>,
}

impl Pocket {
    /// The same for somebody who typed this amount of money.
    fn open_for(wallet: &str, place: &str, typed: &str) -> Result<Self> {
        let pocket = Self::open(wallet, place)?;
        // Whoever forgets the word hardly ever means so little that the fee is more.
        match typed.parse::<u64>() {
            Ok(amount) if amount > 0 && amount < pocket.invitation.network.price() => wrong(format!("a number alone is threads, \
                and {} would be less than the fee. say {} LOOM if you mean that, or {} threads. nothing was sent", threads(amount),
                amount, amount)),
            _ => Ok(pocket),
        }
    }

    fn open(wallet: &str, place: &str) -> Result<Self> {
        let path = Path::new(wallet);
        let (invitation, machines, own) = find_machines(Path::new(place))?;
        let (key, password) = open_key(path)?;
        let (seed, stakes) = (invitation.network.seed, invitation.network.stakes());
        let addrs: Vec<SocketAddr> = machines.iter().map(|card| card.address).collect();
        let mut wallet = Wallet::new(key, seed, stakes, &addrs)?;
        if own.is_some() {
            // The machine may be on a rented server, together with this wallet.
            Home::open(Path::new(place))?.way_in(WAIT)?.into_iter().for_each(|road| wallet.use_road(road));
        }
        if let Some(last) = invitation.network.opening.last() {
            wallet.lock(&last.id, &machines);
        }
        wallet.only_sign();
        wallet.learn(&invitation.network);
        wallet.it_is(invitation.clock().turn().unwrap_or(0));
        match wallet.hand_to_one(HELLO) {
            Some(_) if own.is_some() => {}
            Some(picked) => println!("you gave no machine of your own. so all of them see that \
                this computer reads the ledger, and if you pay, the one at {} sees that it comes \
                from here.", picked),
            // Going to somebody else's instead would tell them what this is meant to hide.
            None if own.is_some() => return wrong("your own machine doesn't answer. is it on? nothing \
                was sent to any other one"),
            None => return wrong("none of the machines answers"),
        }
        let mut seen = Seen::next_to(path, &password)?;
        wallet.has_seen(seen.turns(&seed));
        // If all that it gets is too old, waiting for longer is hardly ever of use.
        let length = invitation.network.hashes_per_turn;
        let is_shown = wallet.ask_for_rules(length, HELLO)
            || (!wallet.saw_older() && wallet.ask_for_rules(length, PATIENCE));
        if !is_shown && wallet.saw_older() {
            return Err(Error::new(ErrorKind::TimedOut, format!("the machines only show an older ledger than the one \
                that this wallet saw before. they may be cut off from the others. it saw {} turns that were settled, \
                and with less it could use a coin twice. nothing was sent. try again later", seen.turns(&seed))));
        }
        if !is_shown {
            return Err(Error::new(ErrorKind::TimedOut, "the machines didn't show their newest turns. if \
                the network has new rules, this program may be too old to read them"));
        }
        // This comes before anything is sent, also what is left from the last time.
        if let Some(stopped) = wallet.too_old() {
            return wrong(explain_wallet_stop(stopped, VERSION));
        }
        if let Some(change) = wallet.rules_to_come() {
            println!("{}", explain_wallet_change(change, VERSION));
        }
        let unsent = Unsent::next_to(path);
        // What is left from the last time comes first, or this would count money that is gone.
        let mut left = unsent.read(&seed, &password)?;
        let late = || Error::new(ErrorKind::TimedOut, "the machines didn't show their ledger");
        let is_over = |events: &Vec<Event>| wallet.are_over(events, &invitation.network, PATIENCE).ok_or_else(late);
        if left.as_ref().map_or(Ok(false), is_over)? {
            println!("the last time this wallet stopped before it had proof. what isn't in the \
                ledger by now ran out, so it can never happen any more.");
            seen.note(&seed, wallet.turns_seen())?;
            unsent.clear()?;
            left = None;
        }
        if let Some(events) = left {
            println!("the last time this wallet stopped before it had proof. it sends the same \
                payment again.");
            settle(&wallet, &unsent, &mut seen, &events, &invitation)?;
            println!("that is settled now.");
        }
        let network = &invitation.network;
        let found = wallet.with_books(&network.opening, network.hashes_per_turn, PATIENCE);
        let (secret, books) = found.ok_or_else(late)?;
        seen.note(&seed, wallet.turns_seen())?;
        let open = books.get_balance(&wallet.pubkey()).unwrap_or(0).max(0) as u64;
        let own = own.map(|key| Owned::new(key, &books));
        let seen = RefCell::new(seen);
        Ok(Pocket { wallet, invitation, unsent, seen, password, secret, open, books, own })
    }

    /// How many turns a period has, in which the machines confirm who has a say.
    fn period(&self) -> u64 {
        self.invitation.network.opening.get(1).map_or(PERIOD, period_in)
    }

    /// The machine that can put up money or get it back. That needs a network with stakes in its
    /// ledger, and a machine of your own.
    fn machine(&self) -> Result<&Owned> {
        let own = self.own.as_ref().map_or_else(|| wrong("give the folder of your own machine for \
            this"), Ok)?;
        if self.invitation.network.opening.get(1).and_then(stakes_in).is_none() {
            return wrong("in this network only the machines that opened it have a say, and that can't \
                change");
        }
        Ok(own)
    }

    /// Send something that the machine signed. If it doesn't have enough open money for that, give it
    /// the rest out of the hidden coins in here.
    fn send_for(&self, own: &Owned, event: Event) -> Result<()> {
        let missing = own.missing(&self.secret, &event);
        if missing == 0 {
            return self.send(&[event]);
        }
        self.check_secret(missing)?;
        match self.wallet.unhide(&self.secret, own.pubkey(), missing) {
            Some(gift) => self.send(&[gift, event]),
            None => wrong("this can't be done with the coins in here"),
        }
    }

    fn show(&self) -> Result<()> {
        println!("in secret: {}", threads(self.secret.total()));
        println!("in the open: {}", threads(self.open));
        let owner = self.wallet.pubkey();
        for coin in self.books.coins.made() {
            let amount = self.books.coins.balance(&coin.id, &owner);
            if amount > 0 {
                println!("coin {}. made by {}. there are {} of it, and you have:", coin_finder::title(coin),
                    self.maker(coin), coin.supply);
                println!("of the coin {}: {}", spelled::coin(&coin.id), amount);
                coin_finder::warn(&self.books.coins, coin).into_iter().for_each(|line| println!("  {}.", line));
            }
            if let Some(market) = self.books.coins.markets().get(&coin.id) {
                self.show_trades(coin, market);
            }
        }
        println!("there are {} secret coins in the ledger to hide among, and each payment uses {}. \
            that is a small crowd.", self.secret.crowd(), RING_SIZE);
        if self.secret.price() > 0 {
            println!("a payment costs {} now, for everyone the same. one that needs more than two of your \
                coins costs more. it goes up a little while the network is full. nobody gets the fee.", threads(self.secret.price()));
        }
        if let Ok(own) = self.machine() {
            println!("your machine has a stake of {}. what counts of it now: {}", threads(own.stake), threads(own.counts));
            if own.leaving > 0 {
                println!("on its way back: {}. a machine that lied or was off gets less.", threads(own.leaving));
            }
            println!("it has earned or got back {}. say collect to hide that in here.", threads(own.open));
            if !own.can_put {
                println!("it signed two different stories, so it can never have a say again.");
            }
        }
        println!("your hidden address: {}", spelled::hidden(&self.wallet.hidden_address()));
        println!("your open address: {}", spelled::open(&self.wallet.pubkey()));
        Ok(())
    }

    /// What the key has that is only for this coin.
    fn show_trades(&self, coin: &MadeCoin, market: &Market) {
        let key = self.wallet.market_key(&coin.id).pubkey();
        let amount = self.books.coins.balance(&coin.id, &key);
        if amount > 0 {
            println!("from the market of {}: {} of it. they belong to a key that is only for this coin. {}",
                coin_finder::title(coin), amount, preview::price(market.pool()));
        }
        for (_, order) in market.waiting().iter().filter(|(owner, _)| *owner == key) {
            let brings = match order.side {
                Side::Buy => threads(order.brings),
                Side::Sell => format!("{} of it", order.brings),
            };
            println!("an order of yours waits at the market of {}, with {}. it is settled after turn {}",
                coin_finder::title(coin), brings, market.settles_in(self.now()));
        }
        let back = self.open_of(&key);
        if back > 0 {
            println!("{} came back from the market of {}. say take-home to hide that.", threads(back),
                coin_finder::title(coin));
        }
    }

    fn open_of(&self, key: &PublicKey) -> u64 {
        self.books.get_balance(key).unwrap_or(0).max(0) as u64
    }

    fn now(&self) -> u64 {
        self.invitation.clock().turn().unwrap_or(0)
    }

    fn maker(&self, coin: &MadeCoin) -> String {
        if coin.maker == self.wallet.pubkey() {
            return "you".to_string();
        }
        spelled::open(&coin.maker)
    }

    /// Can secret money pay this?
    fn check_secret(&self, amount: u64) -> Result<()> {
        let total = self.secret.total();
        if amount > total {
            let more = if self.open > 0 {
                format!(". it has {} in the open, so hide some first, and not right before you \
                    pay, because everyone sees when and how much", threads(self.open))
            } else {
                String::new()
            };
            return wrong(format!("this wallet only has {} in secret{}", threads(total), more));
        }
        if self.secret.crowd() < RING_SIZE {
            return wrong(format!("there are only {} secret coins in the ledger, and it takes {} \
                to hide one among the others", self.secret.crowd(), RING_SIZE));
        }
        if self.secret.pick_with_fee(amount, 1).is_none() {
            return wrong(format!("this wallet has {} in secret, and that isn't enough for {} and \
                the fee", threads(total), threads(amount)));
        }
        Ok(())
    }

    /// Can open money pay this, and the fee for writing down so many things?
    fn check_open(&self, amount: u64, things: usize) -> Result<()> {
        if amount > self.open {
            return wrong(format!("this wallet only has {} in the open", threads(self.open)));
        }
        let fee = self.secret.price().saturating_mul(things as u64);
        if amount.saturating_add(fee) > self.open {
            return wrong(format!("this wallet has {} in the open, and that isn't enough for {} and \
                the fee of {}", threads(self.open), threads(amount), threads(fee)));
        }
        Ok(())
    }

    /// Send something that the network may refuse. It tries that out in its own books first: nobody writes down
    /// what isn't allowed, so this would wait for proof in vain. Only what others do in the same moment can still
    /// come in between. Returns the signature, which is the name of whatever this makes.
    fn try_and_send(&mut self, event: Event) -> Result<Signature> {
        let tr = match event {
            Event::Transaction(ref tr) => tr.clone(),
            _ => return wrong("this can't be tried out"),
        };
        let (sig, from, plan) = (tr.sig, tr.from, tr.plan.clone());
        let gift = match plan {
            Plan::Coin(_) if tr.from != self.wallet.pubkey() => self.bring_to(tr.from, &event, tr.tokens as u64)?,
            Plan::Coin(_) => self.bring_fee(&event),
            _ => None,
        };
        if let Some(Event::RingPayment { ref payment, last_id }) = gift {
            let taken = self.books.process_ring_payment(payment.clone(), last_id);
            taken.or_else(|err| wrong(format!("the fee for this can't come out of hiding ({:?})", err)))?;
            let tokens = threads(payment.payout.as_ref().map_or(0, |payout| payout.tokens));
            if tr.from == self.wallet.pubkey() {
                println!("there isn't enough in the open for the fee, so {} come out of hiding first. everyone can see \
                    that your open address gets that, but not from where.", tokens);
            } else {
                println!("{} come out of hiding for this, to a key that this wallet only uses for this coin. everyone can \
                    see that, but not whose key it is.", tokens);
            }
        }
        self.books.process_transaction(tr).or_else(|err| match (err, plan) {
            (AccountingError::Program(ProgramError::NoSuchProgram), _) => wrong("there is no program with this name"),
            (AccountingError::Program(ProgramError::TooExpensive), _) => {
                wrong(format!("this wallet has {} in the open, and that isn't enough for how long the program runs",
                    threads(self.open)))
            }
            (AccountingError::Program(err), _) => {
                wrong(format!("the program refuses this ({:?}). nothing was sent", err))
            }
            (AccountingError::InsufficientFunds, Plan::Coin(CoinAction::Send { coin, amount, .. }))
                if self.books.coins.balance(&coin, &from) < amount =>
            {
                wrong("this wallet doesn't have that much of this coin")
            }
            (AccountingError::InsufficientFunds, _) => {
                wrong(format!("this wallet has {} in the open, and that isn't enough for this and the fee",
                    threads(self.open)))
            }
            (AccountingError::TooEarly, Plan::Coin(CoinAction::CreateWithMarket { .. })) => {
                wrong(format!("this network doesn't have markets yet. they begin with version {} of the rules, and its \
                    machines have to agree on that first", MARKETS))
            }
            (AccountingError::TooEarly, _) => {
                wrong(format!("this network doesn't have names for coins yet. they begin with version {} of the rules, \
                    and its machines have to agree on that first. a coin without a name works now", NAMED_COINS))
            }
            (err, _) => wrong(format!("the network wouldn't take this ({:?})", err)),
        })?;
        let events: Vec<Event> = gift.into_iter().chain(Some(event)).collect();
        self.send(&events)?;
        Ok(sig)
    }

    /// What is missing for the fee, out of hiding. This is only for coins that people made, and those are in the open
    /// anyway. Everyone sees that this address got so much, and not from where. None if nothing is missing, or if
    /// there is no way to bring it.
    fn bring_fee(&self, event: &Event) -> Option<Event> {
        let missing = self.secret.fee_of(event).saturating_sub(self.open);
        if missing == 0 || self.check_secret(missing).is_err() {
            return None;
        }
        self.wallet.unhide(&self.secret, self.wallet.pubkey(), missing)
    }

    /// What a key needs that is only for one coin, out of hiding: so many tokens and the fee. None if it has that already.
    fn bring_to(&self, key: PublicKey, event: &Event, tokens: u64) -> Result<Option<Event>> {
        let missing = tokens.saturating_add(self.secret.fee_of(event)).saturating_sub(self.open_of(&key));
        if missing == 0 {
            return Ok(None);
        }
        self.check_secret(missing)?;
        let gift = self.wallet.unhide(&self.secret, key, missing);
        gift.map_or_else(|| wrong("this can't be paid with the coins in here"), |gift| Ok(Some(gift)))
    }

    /// Hide what this key has in the open. Returns how much that is, or None if it isn't more than the fee.
    fn hide_from(&self, key: KeyPair, books: &Accountant) -> Result<Option<u64>> {
        match Owned::new(key, books).collect(&self.wallet, &self.secret) {
            Some((event, tokens)) => self.send(&[event]).map(|_| Some(tokens)),
            None => Ok(None),
        }
    }

    /// Which key has so many of this coin? The one from its market comes first. None is the ordinary one.
    fn key_with(&self, coin: &CoinId, amount: u64) -> Option<KeyPair> {
        let key = self.wallet.market_key(coin);
        let has = |owner: &PublicKey| self.books.coins.balance(coin, owner);
        if has(&key.pubkey()) >= amount || has(&self.wallet.pubkey()) < amount { Some(key) } else { None }
    }

    fn market(&self, coin: &MadeCoin) -> Result<&Market> {
        self.market_in(&self.books, coin)
    }

    fn market_in<'a>(&self, books: &'a Accountant, coin: &MadeCoin) -> Result<&'a Market> {
        let problem = format!("{} has no market. only a coin that was made with open-market has one", coin_finder::title(coin));
        books.coins.markets().get(&coin.id).map_or_else(|| wrong(problem), Ok)
    }

    /// The books again, with what was sent just now in them.
    fn read_again(&self) -> Result<Accountant> {
        let network = &self.invitation.network;
        let found = self.wallet.with_books(&network.opening, network.hashes_per_turn, PATIENCE);
        let late = "it is written down, but the machines didn't show their ledger again. say find-coin to see its number";
        found.map(|(_, books)| books).ok_or_else(|| Error::new(ErrorKind::TimedOut, late))
    }

    /// Say what these cost, if they did.
    fn tell_fee(&self, events: &[Event]) {
        let fee: u64 = events.iter().map(|event| self.secret.fee_of(event)).sum();
        if fee > 0 {
            println!("the fee was {}. nobody gets it, and everyone pays the same for this.", threads(fee));
        }
    }

    /// Write it down, send it, and wait for proof.
    fn send(&self, events: &[Event]) -> Result<()> {
        self.unsent.write(&self.invitation.network.seed, events, &self.password)?;
        settle(&self.wallet, &self.unsent, &mut self.seen.borrow_mut(), events, &self.invitation)?;
        self.tell_fee(events);
        Ok(())
    }
}

fn settle(
    wallet: &Wallet,
    unsent: &Unsent,
    seen: &mut Seen,
    events: &[Event],
    invitation: &Invitation,
) -> Result<()> {
    events.iter().for_each(|event| wallet.hand_in(event));
    if events.iter().any(|event| wallet.prove(event, PATIENCE).is_none()) {
        let now = invitation.clock().turn().unwrap_or(0);
        if let Some(last) = events.iter().filter_map(order_ends).find(|last| *last < now) {
            return Err(Error::new(ErrorKind::TimedOut, format!("there is no proof that your order was written down, and it \
                was only good until turn {}. so it either happened by then or never will. the next time you use this wallet, \
                it finds out and tells you", last)));
        }
        let problem = "there is no proof yet that this was written down. don't pay again: the next \
            time you use this wallet, it sends the same payment once more. to stop that, say forget";
        let end = format!(". after {} turns it can't happen any more, and this wallet will tell you",
            2 * PERIOD);
        let problem = problem.to_string() + if invitation.network.is_stamped { &end } else { "" };
        return Err(Error::new(ErrorKind::TimedOut, problem));
    }
    // From here on it only takes a ledger that has this in it. That comes first, see `seen`.
    seen.note(&invitation.network.seed, wallet.turns_seen())?;
    unsent.clear()
}

fn pay(wallet: &str, place: &str, to: &str, amount: &str) -> Result<()> {
    let (typed, to, amount) = (amount, spelled::read_hidden(to).or_else(wrong)?, read_money(amount)?);
    let pocket = Pocket::open_for(wallet, place, typed)?;
    pocket.check_secret(amount)?;
    match pocket.wallet.pay_hidden(&pocket.secret, &to, amount) {
        Some(event) => pocket.send(&[event])?,
        None => return wrong("this payment can't be made with the coins in here"),
    }
    println!("you paid {} in secret. the ledger shows that somebody paid somebody, but not who, to \
        whom or how much. it can be any of {} coins, so when few people have hidden money, \
        a stranger can still make a good guess at who paid.", threads(amount), RING_SIZE);
    Ok(())
}

/// Ask for test money, and wait until it is there.
fn ask(wallet: &str, place: &str) -> Result<()> {
    let pocket = Pocket::open(wallet, place)?;
    let (wallet, network) = (&pocket.wallet, &pocket.invitation.network);
    let gift = match pocket.invitation.gift {
        Some(gift) => gift,
        None => return wrong("nobody hands out test money in this network"),
    };
    println!("your computer has to work for it a little, so that nobody can take all of it at once.");
    let mut wish = wallet.wish(gift, LEAST_WORK);
    println!("it asks for {} now. the wish says which new coin to pay into, but not whose it is.", test_threads(gift));
    let start = Instant::now();
    while start.elapsed() < WAIT_FOR_GIFT {
        // The machine passes the same one on only once.
        wallet.ask(&wish);
        // Others may ask too, and whoever worked most comes first. Every new wish has to travel through the
        // network again, and whoever listens there could learn from it. So only a much better one is sent.
        let mut better = wish.clone();
        better.dig(TRIES);
        if better.work() >= wish.work() + 2 {
            wish = better;
        }
        sleep(Duration::from_secs(1));
        let purse = wallet.purse(&network.opening, network.hashes_per_turn, PATIENCE);
        if let Some(purse) = purse.filter(|purse| wallet.is_granted(&wish, purse)) {
            println!("{} came in, and this wallet has {} in secret now. whoever gave it doesn't know who you \
                are. they do know which coin in the ledger it is.", test_threads(gift), threads(purse.total()));
            return Ok(());
        }
        // A wish holds for two periods at most. Whoever hands out the money can be off for longer than that.
        if wallet.is_wish_over(&wish) {
            println!("that wish ran out before anybody granted it. so this wallet makes a new one.");
            wish = wallet.wish(gift, LEAST_WORK);
        }
    }
    let problem = "nothing came yet. maybe many people ask, or there is nothing left to give. it can still \
        come later, and then this wallet finds it. you can ask again too";
    Err(Error::new(ErrorKind::TimedOut, problem))
}

fn hide(wallet: &str, place: &str, typed: &str) -> Result<()> {
    let amount = read_money(typed)?;
    let pocket = Pocket::open_for(wallet, place, typed)?;
    let events = pocket.wallet.hide_in_parts(&pocket.secret, amount);
    // Nothing was sent yet.
    pocket.check_open(amount, events.len())?;
    pocket.send(&events)?;
    println!("you hid {}, in {} coins. everyone can see that you did this and how much it \
        was, but not what happens to it from here on.", threads(amount), events.len());
    Ok(())
}

fn unhide(wallet: &str, place: &str, typed: &str) -> Result<()> {
    let amount = read_money(typed)?;
    let pocket = Pocket::open_for(wallet, place, typed)?;
    pocket.check_secret(amount)?;
    match pocket.wallet.unhide(&pocket.secret, pocket.wallet.pubkey(), amount) {
        Some(event) => pocket.send(&[event])?,
        None => return wrong("this can't be done with the coins in here"),
    }
    println!("you took {} into the open. everyone can see that you got it, but not what is left.",
        threads(amount));
    Ok(())
}

fn stake(wallet: &str, place: &str, typed: &str) -> Result<()> {
    let amount = read_money(typed)?;
    let pocket = Pocket::open_for(wallet, place, typed)?;
    let own = pocket.machine()?;
    if !own.can_put {
        return wrong("this machine signed two different stories, so it can never have a say again");
    }
    pocket.send_for(own, own.put(&pocket.wallet, amount))?;
    println!("you put up {} for your machine. the others confirm that first, so it counts in two or three \
        periods of {} turns. the machine says so then.", threads(amount), pocket.period());
    println!("leave it on from then on. it earns a little for being there, and loses a little when it is off \
        for long. never start a second one with the same key, because that looks like a lie, and costs \
        a big part of the stake or all of it.");
    println!("everyone can see what your machine puts up. the ledger doesn't say whose machine it is, but \
        when few people have hidden money, a stranger can still make a good guess.");
    Ok(())
}

fn unstake(wallet: &str, place: &str, typed: &str) -> Result<()> {
    let asked = if typed == "all" { None } else { Some(read_money(typed)?) };
    let pocket = Pocket::open_for(wallet, place, typed)?;
    let own = pocket.machine()?;
    let amount = asked.unwrap_or(own.stake);
    if amount == 0 || amount > own.stake {
        return wrong(format!("your machine only has {} at stake that it didn't ask back yet", threads(own.stake)));
    }
    if amount == own.stake && !own.can_leave {
        return wrong("nobody else has a stake, so the network would stop. leave some of it there");
    }
    pocket.send_for(own, own.take(&pocket.wallet, amount))?;
    println!("your machine asked for {} back. it still counts for two or three periods of {} turns, so leave \
        your machine on until then. after that the money stays locked for {} more periods, in case \
        somebody can show that your machine lied. then say collect.", threads(amount), pocket.period(), LOCKED);
    Ok(())
}

fn collect(wallet: &str, place: &str) -> Result<()> {
    let pocket = Pocket::open(wallet, place)?;
    let own = pocket.machine()?;
    match own.collect(&pocket.wallet, &pocket.secret) {
        Some((event, tokens)) => {
            pocket.send(&[event])?;
            println!("your machine's {} went to your wallet. that is in your wallet now, and it is hidden there. everyone \
                can see that your machine sent it into hiding, but not to whom. if you pay somebody the same \
                amount right after, they can guess.", threads(tokens));
            Ok(())
        }
        None => wrong(format!("your machine has {}, and that isn't more than the fee", threads(own.open))),
    }
}

fn make_coin(wallet: &str, place: &str, amount: &str, name: Option<CoinName>) -> Result<()> {
    let amount = read_amount(amount)?;
    let mut pocket = Pocket::open(wallet, place)?;
    if let Some(name) = name {
        let event = pocket.wallet.make_named_coin(amount, name);
        let id = pocket.try_and_send(event)?;
        // Somebody else may have made one at the same moment, so only the ledger knows the number.
        let books = pocket.read_again()?;
        let coin = books.coins.about(&id).map_or_else(|| wrong("the coin isn't in the ledger"), Ok)?;
        println!("you made {}. there are {} of it, and there will never be more. nobody can change its name.",
            coin_finder::title(coin), coin.supply);
        println!("everyone can see who made it, and who has how much. anyone can make another one with the same \
            words, so tell people the number too: {}", coin_finder::label(coin));
        coin_finder::warn(&books.coins, coin).into_iter().for_each(|line| println!("{}.", line));
        println!("nobody can copy its id. it is called {}", spelled::coin(&id));
        return Ok(());
    }
    let event = pocket.wallet.make_coin(amount);
    let coin = pocket.try_and_send(event)?;
    println!("you made a coin. there are {} of it, and there will never be more. it is worth what others give for \
        it. everyone can see who made it, and who has how much. it is called {}", amount, spelled::coin(&coin));
    Ok(())
}

fn send_coin(wallet: &str, place: &str, coin: &str, to: &str, amount: &str) -> Result<()> {
    let (to, amount) = (spelled::read_open(to).or_else(wrong)?, read_amount(amount)?);
    let mut pocket = Pocket::open(wallet, place)?;
    // From here on it is the id that counts. Nobody can slip in another coin with the same ticker.
    let coin = coin_finder::pick(&pocket.books.coins, coin).or_else(wrong)?.clone();
    // Coins that were bought at a market belong to another key. The two never go together, because that would show that
    // both are the same person.
    let has = |key: &PublicKey| pocket.books.coins.balance(&coin.id, key) >= amount;
    let key = pocket.wallet.market_key(&coin.id);
    let event = if !has(&pocket.wallet.pubkey()) && has(&key.pubkey()) {
        pocket.wallet.send_coin_from(&key, coin.id, to, amount)
    } else {
        pocket.wallet.send_coin(coin.id, to, amount)
    };
    pocket.try_and_send(event)?;
    println!("you sent {} of {}, to {}", amount, coin_finder::title(&coin), spelled::open(&to));
    println!("everyone can see who sent them, who got them and how many. the id of the coin is {}",
        spelled::coin(&coin.id));
    Ok(())
}

/// Say everything that the ledger knows about a coin, and about all the others that go by the same ticker.
fn find_coin(wallet: &str, place: &str, text: &str) -> Result<()> {
    let pocket = Pocket::open(wallet, place)?;
    let coins = &pocket.books.coins;
    let found = coin_finder::find(coins, text).or_else(wrong)?;
    if found.len() > 1 {
        println!("{} coins have this ticker. the network can't tell which one you mean, and the first one isn't more \
            real than the others.", found.len());
    }
    for coin in found {
        println!("coin {}", coin_finder::title(coin));
        println!("  made by {}", pocket.maker(coin));
        println!("  there are {} of it, and there will never be more. you have {}", coin.supply,
            coins.balance(&coin.id, &pocket.wallet.pubkey()));
        coin_finder::warn(coins, coin).into_iter().for_each(|line| println!("  {}.", line));
        if let Some(ref look) = coin.look {
            if !look.text().is_empty() {
                println!("  its maker says: {}", look.text());
            }
            if look.picture().is_some() {
                println!("  it has a picture");
            }
        }
        if let Some(market) = coins.markets().get(&coin.id) {
            show_market(market, coin.supply, pocket.now());
        }
        println!("  its id is {}", spelled::coin(&coin.id));
    }
    Ok(())
}

fn show_market(market: &Market, supply: u64, now: u64) {
    MarketCard::new(market, supply, now, &[]).explain().iter().for_each(|line| println!("{}", line));
}

fn open_market(wallet: &str, place: &str, amount: &str, ticker: &str, words: &[&str]) -> Result<()> {
    let (words, look) = match *words {
        [ref words @ .., "about", file] => (words, CoinLook::read(&read_to_string(file)?).or_else(wrong)?),
        _ => (words, CoinLook::default()),
    };
    let (amount, name) = (read_amount(amount)?, CoinName::new(&words.join(" "), ticker).or_else(wrong)?);
    if amount < SUPPLY.0 || amount > SUPPLY.1 {
        return wrong(format!("a coin with a market needs at least {} and at most {} of it", SUPPLY.0, SUPPLY.1));
    }
    let mut pocket = Pocket::open(wallet, place)?;
    let event = pocket.wallet.open_market(amount, name, look);
    let id = pocket.try_and_send(event)?;
    let books = pocket.read_again()?;
    let coin = books.coins.about(&id).map_or_else(|| wrong("the coin isn't in the ledger"), Ok)?;
    let market = pocket.market_in(&books, coin)?;
    println!("you made {}, and its market is open. all {} of it are in there, and you have none. there will never be \
        more.", coin_finder::title(coin), coin.supply);
    match market.opening_ends() {
        Some(ends) => println!("everybody who buys in the first {} turns pays the same price, whoever is first. that is \
            until the end of turn {}, and it is turn {} now. if you want some, buy like everybody else.", OPENING, ends,
            pocket.now()),
        None => println!("anybody can buy it now, and every turn can move the price. whoever buys before others pays less \
            than they do. if you want some, buy like everybody else. what you buy with the key that made it is counted until \
            turn {}, and everybody can see that.", market.counted_until()),
    }
    println!("you get one of every 200 threads that people trade there, in the open. nobody can change the coin, its \
        name or what you said about it, and nobody can close the market.");
    println!("anyone can make another one with the same words, so tell people the number too: {}",
        coin_finder::label(coin));
    coin_finder::warn(&books.coins, coin).into_iter().for_each(|line| println!("{}.", line));
    println!("nobody can copy its id. it is called {}", spelled::coin(&id));
    Ok(())
}

fn too_little<T>() -> Result<T> {
    wrong("that is too little to get anything for it")
}

/// Buyers bring money, and sellers bring whole coins.
fn read_brings(side: Side, text: &str) -> Result<u64> {
    match side {
        Side::Buy => read_money(text),
        Side::Sell => read_amount(text),
    }
}

/// Only look. Nothing is sent.
fn show_price(wallet: &str, place: &str, coin: &str, order: Option<(Side, &str)>) -> Result<()> {
    let typed = order.filter(|(side, _)| *side == Side::Buy).map_or("", |(_, amount)| amount);
    let order = match order {
        Some((side, amount)) => Some((side, read_brings(side, amount)?)),
        None => None,
    };
    let pocket = Pocket::open_for(wallet, place, typed)?;
    let coin = coin_finder::pick(&pocket.books.coins, coin).or_else(wrong)?;
    let market = pocket.market(coin)?;
    println!("coin {}", coin_finder::title(coin));
    show_market(market, coin.supply, pocket.now());
    if let Some((side, amount)) = order {
        let preview = Preview::new(market, side, amount, pocket.now()).map_or_else(too_little, Ok)?;
        let label = coin_finder::label(coin);
        let lines = preview.explain(&label).into_iter().chain(preview.explain_limit(&label, preview.least()));
        lines.for_each(|line| println!("{}.", line));
        println!("if you order it, that limit is {} percent below what it says now. put within and another number behind your \
            order to choose it yourself.", preview.usual());
    }
    println!("this only looked, and sent nothing.");
    Ok(())
}

/// How much worse may it get until an order has its turn?
enum Limit {
    Usual,
    Fewest(u64),
    Percent(u64),
}

impl Limit {
    fn read(side: Side, words: &[&str]) -> Result<Self> {
        match *words {
            [] => Ok(Limit::Usual),
            [least] => match side {
                Side::Buy => read_amount(least).map(Limit::Fewest),
                Side::Sell => read_money(least).map(Limit::Fewest),
            },
            ["within", percent] => match percent.parse() {
                Ok(percent) if percent < 100 => Ok(Limit::Percent(percent)),
                _ => wrong("behind within there has to be a whole number of percent, from 0 to 99"),
            },
            _ => wrong("behind the amount there can be the fewest you take, or within and a number of percent"),
        }
    }
}

fn trade(wallet: &str, place: &str, coin: &str, side: Side, amount: &str, limit: &[&str]) -> Result<()> {
    let asked = if side == Side::Sell && amount == "all" { None } else { Some(read_brings(side, amount)?) };
    let limit = Limit::read(side, limit)?;
    let mut pocket = Pocket::open_for(wallet, place, if side == Side::Buy { amount } else { "" })?;
    // From here on it is the id that counts, as in `send_coin`.
    let coin = coin_finder::pick(&pocket.books.coins, coin).or_else(wrong)?.clone();
    let (own, label) = (pocket.wallet.market_key(&coin.id), coin_finder::label(&coin));
    let has = |books: &Accountant, key: &PublicKey| books.coins.balance(&coin.id, key);
    let (key, amount) = match (side, asked) {
        (Side::Buy, _) => (Some(own), asked.unwrap_or(0)),
        (Side::Sell, Some(amount)) => (pocket.key_with(&coin.id, amount), amount),
        // All that one key has. The other one comes the next time.
        (Side::Sell, None) => match has(&pocket.books, &own.pubkey()) {
            0 => (None, has(&pocket.books, &pocket.wallet.pubkey())),
            all => (Some(own), all),
        },
    };
    let owner = key.as_ref().map_or(pocket.wallet.pubkey(), |key| key.pubkey());
    if side == Side::Sell && (amount == 0 || has(&pocket.books, &owner) < amount) {
        return wrong(format!("this wallet doesn't have that much of {}", label));
    }
    let preview = Preview::new(pocket.market(&coin)?, side, amount, pocket.now()).map_or_else(too_little, Ok)?;
    preview.explain(&label).into_iter().for_each(|line| println!("{}.", line));
    let least = match limit {
        Limit::Usual => preview.least(),
        Limit::Fewest(least) => least,
        Limit::Percent(percent) => preview.within(percent),
    };
    preview.explain_limit(&label, least).into_iter().for_each(|line| println!("{}.", line));

    // Nobody hears of this order before that, see `Market::best_turn`.
    if preview.start > pocket.now() {
        println!("this round is nearly over, so this wallet waits for the next one. then no single machine can leave the \
            order out and buy first.");
        while pocket.now() < preview.start {
            sleep(Duration::from_millis(50));
        }
    }
    let now = pocket.now();
    pocket.wallet.it_is(now);
    let event = pocket.wallet.trade(key.as_ref(), coin.id, Order { side, brings: amount, least }, preview.last());
    let had = has(&pocket.books, &owner);
    pocket.try_and_send(event)?;
    println!("your order is written down. it can't be taken back.");
    if preview.end > pocket.now() + SOON {
        println!("it is settled after turn {}, and it is turn {} now. say show after that, and take-home if you got \
            something back.", preview.end, pocket.now());
        return Ok(());
    }

    let start = Instant::now();
    let books = loop {
        // It is settled when everybody confirmed that, so there is no need to look before.
        while pocket.now() <= preview.end + 1 {
            sleep(Duration::from_millis(50));
        }
        let books = pocket.read_again()?;
        let waits = |market: &Market| market.waiting().iter().any(|(other, _)| *other == owner);
        if !books.coins.markets().get(&coin.id).map_or(false, waits) {
            break books;
        }
        if start.elapsed() > PATIENCE {
            return Err(Error::new(ErrorKind::TimedOut, "it isn't settled yet. say show to see it later"));
        }
        sleep(Duration::from_millis(200));
    };
    let left = has(&books, &owner);
    match side {
        Side::Buy if left > had => println!("you bought {} of {} for {}.", left - had, label, threads(amount)),
        Side::Sell if left < had => println!("you sold {} of {}.", had - left, label),
        _ => println!("the price was worse than what you wanted, so nothing happened. you only paid the fee. if the \
            price moves fast, put within and a bigger number behind your order."),
    }
    if let Some(key) = key {
        if let Some(tokens) = pocket.hide_from(key, &books)? {
            println!("{} went back into hiding. everyone can see that somebody hid that much, but not who.", threads(tokens));
        }
        println!("everyone can see what this key bought and sold, when and how much. they can't see that it is yours. if you \
            send these coins to your own open address, they can.");
    } else {
        println!("these coins were on your open address, so everyone can see that you sold them, and what you got is there too.");
    }
    Ok(())
}

/// Hide what came back from markets while nobody waited for it.
fn take_home(wallet: &str, place: &str) -> Result<()> {
    let pocket = Pocket::open(wallet, place)?;
    let coins = pocket.books.coins.made().iter().filter(|coin| pocket.market(coin).is_ok());
    let mut all = 0;
    for coin in coins {
        let key = pocket.wallet.market_key(&coin.id);
        if pocket.open_of(&key.pubkey()) == 0 {
            continue;
        }
        if let Some(tokens) = pocket.hide_from(key, &pocket.books)? {
            println!("{} from the market of {} went into hiding.", threads(tokens), coin_finder::title(coin));
            all += tokens;
        }
    }
    if all == 0 {
        return wrong("there is nothing to take home that is more than the fee");
    }
    Ok(())
}

fn publish(wallet: &str, place: &str, file: &str) -> Result<()> {
    // This only takes what fits in one message.
    let code = program_text::parse(&read_to_string(file)?);
    let code = code.or_else(|mistake| wrong(format!("{}, {}", file, mistake)))?;
    let mut pocket = Pocket::open(wallet, place)?;
    let event = pocket.wallet.publish(code);
    let program = pocket.try_and_send(event)?;
    println!("the program is in the ledger, and nobody can change it or take it away. everyone can read it, see who \
        published it, and use it. it is called {}", spelled::program(&program));
    Ok(())
}

fn call(wallet: &str, place: &str, program: &str, tokens: &str, input: &[&str]) -> Result<()> {
    let program = spelled::read_program(program).or_else(wrong)?;
    let (typed, tokens) = (tokens, if tokens == "0" { 0 } else { read_money(tokens)? });
    let input = input.iter().map(|word| read_value(word)).collect::<Result<Vec<Value>>>()?;
    let mut pocket = Pocket::open_for(wallet, place, typed)?;
    let event = pocket.wallet.call(program, tokens as i64, input);
    pocket.try_and_send(event)?;
    println!("the program did it, with {} from you. everyone can see who called it and what they said to it.",
        threads(tokens));
    Ok(())
}

/// Something to say to a program: a number, somebody's open address, a coin or another program.
fn read_value(text: &str) -> Result<Value> {
    if text.starts_with("open-") {
        return spelled::read_open(text).map(Value::Person).or_else(wrong);
    }
    if text.starts_with("coin-") {
        return spelled::read_coin(text).map(Value::Coin).or_else(wrong);
    }
    if text.starts_with("program-") {
        return spelled::read_program(text).map(Value::Coin).or_else(wrong);
    }
    text.parse().map(Value::Number).or_else(|_| {
        wrong(format!("{} isn't a number, an open address, or the name of a coin or a program", text))
    })
}

fn pay_openly(wallet: &str, place: &str, to: &str, amount: &str) -> Result<()> {
    let (typed, to, amount) = (amount, spelled::read_open(to).or_else(wrong)?, read_money(amount)?);
    let pocket = Pocket::open_for(wallet, place, typed)?;
    pocket.check_open(amount, 1)?;
    pocket.send(&[pocket.wallet.pay(to, amount as i64)])?;
    println!("you paid {}. everyone can see who paid, who got it and how much it was.", threads(amount));
    Ok(())
}
