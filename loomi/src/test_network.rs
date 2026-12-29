//! The `test_network` crate makes everything that a test network needs, in one folder: four machines, the
//! invitation, a wallet full of test money for the `tap`, and a page for whoever wants to join. The program
//! `testnet` runs it.
//!
//! The money is worth nothing, and anybody gets some for asking. But with money at stake a machine gets a
//! say. So somebody could ask for so long that their machines outvote all others. To keep that from
//! happening, each of the four machines puts up as much as there is to give away in all. With every gift
//! there ever is, somebody would have one part in five of the stake. It takes a third to stop the network, and more than
//! two thirds to decide anything alone.
//!
//! What that means: whoever opens the test network decides what gets written. That is fine for trying things
//! out, and it isn't what a network of strangers should be in the end.

use home::{Home, Invitation};
use key_file;
use signature::KeyPair;
use threads::{test_threads, threads, LOOM};
use spelled;
use std::fs::{create_dir, rename, write};
use std::io::{Error, ErrorKind, Result};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use settled::with_end;

/// One of them can be off, and the others go on.
pub const MACHINES: usize = 4;

/// So much there is to give away, and each machine puts up as much.
const TOKENS: i64 = 1_000_000_000 * LOOM as i64;
const GIFT: u64 = 100 * LOOM;

/// Half a loom. A gift pays for less than 200 payments then, and there is one gift every few turns at most. So nobody can fill the
/// network with free money, and somebody who only tries things out hardly notices.
const PRICE: u64 = LOOM / 2;

/// New money in each period for the machines that are on.
const REWARD: u64 = 1_000 * LOOM;

/// The machine that strangers join at. It isn't the first one, because that has the tap.
pub const DOOR: usize = 1;

pub struct TestNetwork {
    folder: PathBuf,
}

impl TestNetwork {
    /// Make all of it. The first machine is at this address, and the others have the next three ports. The
    /// folder can't be there yet. Either all of it is there afterwards, or nothing under that name.
    pub fn create(folder: &Path, first: SocketAddr, password: &str) -> Result<Self> {
        if folder.exists() {
            let problem = format!("there is something called {} already", folder.display());
            return Err(Error::new(ErrorKind::AlreadyExists, problem));
        }
        let last = first.port().checked_add(MACHINES as u16 - 1);
        if first.port() == 0 || last.is_none() {
            return Err(Error::new(ErrorKind::InvalidInput, "it needs four ports, one after the other"));
        }
        let new = with_end(folder, ".new");
        create_dir(&new).map_err(|err| {
            Error::new(err.kind(), format!("can't make the folder {}: {}", new.display(), err))
        })?;
        let network = TestNetwork { folder: new.clone() };
        let homes: Result<Vec<Home>> = (0..MACHINES).map(|i| {
            let mut address = first;
            address.set_port(first.port() + i as u16);
            Home::create(&network.machine(i), address)
        }).collect();
        let homes = homes?;
        let owner = key_file::open_or_create_locked(&network.tap(), password)?;
        let cards = homes.iter().map(|home| home.card().clone()).collect();
        let invitation = Invitation::open_with_stakes(&owner, TOKENS, cards, PRICE, TOKENS, REWARD)?;
        let invitation = invitation.with_gift(GIFT)?;
        invitation.write(&new.join("invitation"))?;
        homes.iter().map(|home| home.join(&invitation)).collect::<Result<()>>()?;
        write(network.page(), guide(&homes[DOOR].card().address, &invitation))?;
        rename(&new, folder)?;
        Self::open(folder)
    }

    pub fn open(folder: &Path) -> Result<Self> {
        let network = TestNetwork { folder: folder.to_path_buf() };
        if !network.page().exists() || !network.tap().exists() {
            let problem = format!("there is no test network in {}", folder.display());
            return Err(Error::new(ErrorKind::NotFound, problem));
        }
        Ok(network)
    }

    /// The folder of one machine. The first has the number zero.
    pub fn machine(&self, i: usize) -> PathBuf {
        self.folder.join(format!("machine-{}", i + 1))
    }

    /// The wallet with the money to give away.
    pub fn tap(&self) -> PathBuf {
        self.folder.join("tap")
    }

    pub fn open_tap(&self, password: &str) -> Result<KeyPair> {
        key_file::open_locked(&self.tap(), password)
    }

    /// What to give to strangers.
    pub fn page(&self) -> PathBuf {
        self.folder.join("how-to-join.txt")
    }
}

/// Everything that somebody has to do who wants to join, in the order in which they do it.
pub fn guide(door: &SocketAddr, invitation: &Invitation) -> String {
    let name = spelled::network(&invitation.name());
    let gift = test_threads(invitation.gift.unwrap_or(0));
    let price = match invitation.network.price() {
        0 => "it costs nothing here".to_string(),
        price => format!("it costs {}", threads(price)),
    };
    format!("\
how to join this test network

the money in here is called threads, and it is worth nothing. a million threads are 1 LOOM. this is a prototype that no expert has checked, so don't use it for
anything that matters. what you need is rust and the folder with this code. say all of this in that folder.

1. switch on a machine of your own. it gets the whole history from the others and checks it:

  cargo run --release --bin machine join my-machine {door} {name}

leave it on. it is ready when it says settled. the long word is the name of this network. nobody can
fool you with another one, as long as you got this page from somebody you trust.

2. open a second window, and make a wallet. it asks for a password. if you lose that or the file, the
money is gone:

  cargo run --release --bin wallet new my-wallet

3. get {gift}. that takes a few seconds, or longer if many people ask:

  cargo run --release --bin wallet ask my-wallet my-machine

4. look at what you have, and at your own address. the one that starts with hidden- is for getting paid. the
one that starts with open- is for coins that people make, and everyone sees what it gets:

  cargo run --release --bin wallet show my-wallet my-machine

5. pay somebody. {price}, and more while the network is full. put their hidden address and an amount at the end, such as
hidden-... 2.5 LOOM. you can go down to a single thread: 0.000001 LOOM:

  cargo run --release --bin wallet pay my-wallet my-machine

to stop your machine, press ctrl and c, whenever you like. to go on later from where it was:

  cargo run --release --bin machine start my-machine

if you like, make a coin of your own and give some to a friend. coins that people make are not private: everyone can
see who made one, who sends it to whom and how many. all of that is tied to your open address, and that stays the same.

6. make a coin. put how many there should be, a ticker and a name at the end, such as 1000 BOAT Paper Boat:

  cargo run --release --bin wallet make-coin my-wallet my-machine

it gets a number that nobody can choose. anyone can make another coin with the same words, so tell people the number
too, such as BOAT-1.

7. look up a coin, to see who made it and how many there are. put its ticker at the end:

  cargo run --release --bin explorer coin my-machine

8. send some of a coin. put its ticker and number, the open address of your friend and how many at the end, such as
BOAT-1 open-... 25:

  cargo run --release --bin wallet send-coin my-wallet my-machine

a coin can also have a market, where anybody can buy and sell it. what your wallet does there belongs to another key for each
coin. everyone sees what that key buys and sells, when and how much, but not that it is yours. these coins are for
playing. nobody promises that somebody else wants them later.

9. make a coin with a market. put how many there should be, a ticker and a name at the end, such as
1000000 BOAT Paper Boat. to say something about it, write that in a file, and put the word about and the name of the
file behind it:

  cargo run --release --bin wallet open-market my-wallet my-machine

all of it is in the market then, and you have none. every turn can move the price, from the first one on, and a turn takes
a second. so whoever buys before others pays less than they do. all orders in one turn get the same price.

10. see what you would get at the newest price. it can change until your order has its turn. this only looks. put the coin at
the end, then buy or sell, and how much, such as BOAT-1 buy 4 LOOM, or BOAT-1 sell 200:

  cargo run --release --bin wallet price my-wallet my-machine

11. buy some. put the coin and how much money you bring at the end, such as BOAT-1 4 LOOM:

  cargo run --release --bin wallet buy my-wallet my-machine

if the price gets worse than your limit before your order has its turn, you get back what you brought. your wallet says what
the limit is. when many people buy at once, you can put more room behind the order, such as BOAT-1 4 LOOM within 20. then you
may also get up to 20 percent less.

12. sell some, whenever you like. put the coin and how many at the end, such as BOAT-1 all:

  cargo run --release --bin wallet sell my-wallet my-machine

if many people sell in the same moment, or if you have a lot of it, you get much less than you paid.

13. see how the price of a coin came about. put its ticker and number at the end:

  cargo run --release --bin explorer market my-machine

14. see that as a drawing, and what all of the coin would cost together. put the coin at the end and how many turns go into each
stroke, such as BOAT-1 60 for a minute:

  cargo run --release --bin explorer candles my-machine

what all of it would cost is a big number that takes little money. look at how much is really in the market.

15. if you have a website, these two print the prices for a program. the first one is the whole picture, and it ends like the
one before. the other one is what is new since a turn, such as BOAT-1 0 for everything, and it says which turn to ask for next time:

  cargo run --release --bin explorer candles-json my-machine
  cargo run --release --bin explorer since-json my-machine

what others can see: that your machine is there, and its address on the internet. the machines that it talks to
can guess that a payment or a wish came from it, and one person runs the first four. of a payment in secret, the ledger shows
that somebody paid, but not who, to whom or how much. each one hides its coin among 8, and that is a small crowd.
whoever gives the test money knows which coins they gave away. while few people are here, they can often tell when
one of those is spent. they can't tell who had it.
")
}
