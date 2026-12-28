//! Look into the ledger of a network. It takes no wallet and no password, because everyone can see all of this:
//!
//!     cargo run --bin explorer history <machine>            everything that ever happened, in plain words
//!     cargo run --bin explorer coins <machine>              all coins that people made, in the order they were made
//!     cargo run --bin explorer coin <machine> <coin>        who made it, and how many there are
//!     cargo run --bin explorer coin-json <machine> <coin>   the same for a website, with the picture in it
//!     cargo run --bin explorer market <machine> <coin>      what it costs, and how that changed
//!     cargo run --bin explorer candles <machine> <coin> <turns>        a drawing of the price, with so many turns in each stroke
//!     cargo run --bin explorer candles-json <machine> <coin> <turns>   the same for a website that draws it better
//!     cargo run --bin explorer since-json <machine> <coin> <turn>      every price from this turn on
//!     cargo run --bin explorer prices-json <machine>        every coin that has a market, for a website that lists them
//!     cargo run --bin explorer picture <machine> <coin>     its picture, here in the terminal
//!     cargo run --bin explorer picture <machine> <coin> <file>   the same as a new BMP file
//!
//! For <machine>, give the folder of your own machine, or the invitation if you have none. For <coin>, say its ticker,
//! such as BOAT. If there are more with that ticker, `coin` shows all of them. `coin-json` prints one coin or none, so it
//! wants the number too, such as BOAT-2, or the id. It prints nothing but the JSON, and if something is wrong, it
//! says so on the other output and ends with 1. See `coin_card` for what is in there.
//!
//! `prices-json` always lists all of them, so whoever asks for it doesn't say which one they care about. See `market_card`.
//!
//! `candles-json` and `since-json` are for a website that draws a price, see `chart`. Everything in there is settled. The
//! first one is for the whole picture, and the other one for what is new: it says from which turn to ask the next time.
//!
//! It reads the whole ledger each time and finds the coin by itself. So no machine hears which one you look for. That gets
//! slower as the ledger grows. A website shouldn't run it for every visitor, but now and then, and keep
//! what it printed.

extern crate solana;

use solana::chart::{Candles, Chart, Since};
use solana::coin_card::CoinCard;
use solana::coin_finder;
use solana::explorer::explain;
use solana::market_card::Prices;
use solana::preview::price;
use solana::reader::{read, Reading};
use solana::threads::threads;
use solana::user_coin::MadeCoin;
use std::env::args;
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Result, Write};
use std::path::Path;
use std::process::exit;
use std::time::Duration;

/// How long to wait for the machines.
const PATIENCE: Duration = Duration::from_secs(60);

/// How many prices fit on a page.
const PRICES: usize = 20;

/// How many candles fit next to each other.
const CANDLES: usize = 24;

#[allow(dead_code)]
fn main() {
    run(&args().skip(1).collect::<Vec<_>>());
}

/// Do what these words say.
pub fn run(args: &[String]) {
    let args: Vec<&str> = args.iter().map(|arg| &arg[..]).collect();
    let done = match args[..] {
        ["history", place] => history(place),
        ["coins", place] => coins(place),
        ["coin", place, coin] => coin_in_words(place, coin),
        ["coin-json", place, coin] => coin_in_json(place, coin),
        ["market", place, coin] => market(place, coin),
        ["candles", place, coin, turns] => candles_in_words(place, coin, turns),
        ["candles-json", place, coin, turns] => candles_in_json(place, coin, turns),
        ["since-json", place, coin, turn] => since_in_json(place, coin, turn),
        ["prices-json", place] => prices_in_json(place),
        ["picture", place, coin] => picture(place, coin, None),
        ["picture", place, coin, file] => picture(place, coin, Some(file)),
        _ => {
            eprintln!("say one of these: history <machine>, coins <machine>, coin <machine> <coin>, coin-json \
                <machine> <coin>, market <machine> <coin>, candles <machine> <coin> <turns in each>, candles-json <machine> <coin> \
                <turns in each>, since-json <machine> <coin> \
                <turn>, prices-json <machine>, or picture <machine> <coin>, with the \
                name of a new file after it if you want one. for <machine>, give the folder of your own machine, or the invitation if you have \
                none. for <coin>, say its ticker, such as BOAT, or BOAT-2 if there are more of them.");
            exit(2);
        }
    };
    if let Err(err) = done {
        eprintln!("this didn't work: {}", err);
        exit(1);
    }
}

fn wrong(problem: String) -> Error {
    Error::new(ErrorKind::InvalidInput, problem)
}

fn card(reading: &Reading, coin: &MadeCoin) -> Result<CoinCard> {
    let (book, name) = (&reading.books.coins, reading.invitation.name());
    CoinCard::new(coin, book, &reading.history, &name).ok_or_else(|| wrong("this coin isn't in the ledger".to_string()))
}

fn history(place: &str) -> Result<()> {
    let reading = read(Path::new(place), PATIENCE)?;
    explain(&reading.history, &reading.invitation.network.seed).iter().for_each(|line| println!("{}", line));
    Ok(())
}

fn coins(place: &str) -> Result<()> {
    let reading = read(Path::new(place), PATIENCE)?;
    let made = reading.books.coins.made();
    println!("people made {} coins in this network.", made.len());
    for coin in made {
        let price = reading.books.coins.markets().get(&coin.id).map_or(String::new(), |market| {
            match market.is_opening(reading.history.len() as u64 - 2) {
                true => " its market is opening.".to_string(),
                false => format!(" {}.", price(market.pool())),
            }
        });
        println!("coin {}. there are {} of it.{}", coin_finder::title(coin), coin.supply, price);
    }
    Ok(())
}

fn coin_in_words(place: &str, text: &str) -> Result<()> {
    let reading = read(Path::new(place), PATIENCE)?;
    let found = coin_finder::find(&reading.books.coins, text).map_err(wrong)?;
    if found.len() > 1 {
        println!("{} coins have this ticker. nobody knows which one you mean, and the first one isn't more real than \
            the others.", found.len());
    }
    for coin in found {
        card(&reading, coin)?.explain().iter().for_each(|line| println!("{}", line));
    }
    Ok(())
}

fn market(place: &str, text: &str) -> Result<()> {
    let reading = read(Path::new(place), PATIENCE)?;
    let coin = coin_finder::pick(&reading.books.coins, text).map_err(wrong)?;
    let market = card(&reading, coin)?.market.ok_or_else(|| wrong("this coin has no market".to_string()))?;
    println!("coin {}", coin_finder::title(coin));
    coin_finder::warn(&reading.books.coins, coin).into_iter().for_each(|line| println!("  {}.", line));
    market.explain().iter().chain(&market.explain_cap()).chain(&market.draw(PRICES)).for_each(|line| println!("{}", line));
    println!("  {} ever changed sides here", threads(market.threads_traded.parse::<u64>().unwrap_or(0)));
    Ok(())
}

/// The chart of this coin, and what somebody typed after it as a number.
fn chart<T, F: Fn(&MadeCoin, &Chart, u64, &Reading) -> Option<T>>(place: &str, text: &str, number: &str, show: F) -> Result<T> {
    let number = number.parse::<u64>().map_err(|_| wrong(format!("{} isn't a number of turns", number)))?;
    let reading = read(Path::new(place), PATIENCE)?;
    let coin = coin_finder::pick(&reading.books.coins, text).map_err(wrong)?;
    let chart = Chart::new(coin, &reading.books.coins, &reading.history);
    let chart = chart.ok_or_else(|| wrong("this coin has no market".to_string()))?;
    show(coin, &chart, number, &reading).ok_or_else(|| wrong("a candle has at least one turn".to_string()))
}

/// The price as a drawing, and what all of the coin would cost at the newest one.
fn candles_in_words(place: &str, text: &str, turns: &str) -> Result<()> {
    let lines = chart(place, text, turns, |coin, chart, turns, reading| {
        let candles = Candles::new(coin, chart, turns, &reading.invitation)?;
        let market = card(reading, coin).ok()?.market?;
        let mut lines = vec![format!("coin {}", coin_finder::title(coin))];
        lines.extend(coin_finder::warn(&reading.books.coins, coin).map(|line| format!("  {}.", line)));
        lines.extend(candles.draw(CANDLES));
        lines.extend(market.explain_cap());
        Some(lines)
    })?;
    lines.iter().for_each(|line| println!("{}", line));
    Ok(())
}

fn candles_in_json(place: &str, text: &str, turns: &str) -> Result<()> {
    let candles = chart(place, text, turns, |coin, chart, turns, reading| {
        Candles::new(coin, chart, turns, &reading.invitation)
    })?;
    println!("{}", candles.to_json());
    Ok(())
}

fn since_in_json(place: &str, text: &str, turn: &str) -> Result<()> {
    let since = chart(place, text, turn, |coin, chart, turn, reading| {
        Some(Since::new(coin, chart, turn, &reading.invitation))
    })?;
    println!("{}", since.to_json());
    Ok(())
}

fn prices_in_json(place: &str) -> Result<()> {
    let reading = read(Path::new(place), PATIENCE)?;
    println!("{}", Prices::new(&reading.books.coins, &reading.history, &reading.invitation.name()).to_json());
    Ok(())
}

/// Show it here, or write it to a file. That never writes over something else.
fn picture(place: &str, text: &str, file: Option<&str>) -> Result<()> {
    let reading = read(Path::new(place), PATIENCE)?;
    let coin = coin_finder::pick(&reading.books.coins, text).map_err(wrong)?;
    let picture = coin.look.as_ref().and_then(|look| look.picture());
    let picture = picture.ok_or_else(|| wrong("this coin has no picture".to_string()))?;
    match file {
        None => picture.to_terminal().iter().for_each(|line| println!("{}", line)),
        Some(file) => {
            OpenOptions::new().write(true).create_new(true).open(file)?.write_all(&picture.to_bmp())?;
            println!("the picture of {} is in {}", coin_finder::title(coin), file);
        }
    }
    Ok(())
}

fn coin_in_json(place: &str, text: &str) -> Result<()> {
    let reading = read(Path::new(place), PATIENCE)?;
    let coin = coin_finder::pick(&reading.books.coins, text).map_err(wrong)?;
    println!("{}", card(&reading, coin)?.to_json());
    Ok(())
}
