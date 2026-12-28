//! The `home` crate is the folder that one machine lives in. Everything it needs to start again is
//! in there, so whoever runs a machine only has to know one name.
//!
//! - `key` is its secret. Whoever has it can speak for this machine. Never start a copy of the
//!   folder somewhere else, because two machines with one key look like a liar.
//! - `card` has its public key and its address, to give to others.
//! - `invitation` says which network it belongs to, and where the others are.
//! - `door` is the address that it joined at, if it was told one. The machines in the invitation may
//!   have moved since.
//! - `ledger` and `ledger.votes` are what it wrote down, and `promises` is what it said.
//!
//! There can be one called `weather` too, to try how the machine does on a bad line. See `weather`.
//! And one called `old-rules` with a number in it makes it play a program that nobody updated yet, see `versions`.
//!
//! There is no log. The machine prints how many things were written, and never who handed one in
//! or from which address. The keys, stakes and addresses of machines are in the invitation, and
//! everybody has that. Machines have to find each other, so it can't be hidden.

use bincode::{deserialize, serialize};
use hash::hash;
use key_file::{self, replace};
use machine::{Machine, Message};
use network_file::Network;
use node::{Clock, Node, PAUSE};
use promises::sync_folder;
use road::{Rented, Road};
use serde_json;
use settled::with_end;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use spelled;
use stamp::PERIOD;
use tap::EVERY;
use std::fs::{create_dir, read, read_to_string, rename, File, OpenOptions};
use std::io::{Error, ErrorKind, Result, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use versions::VERSION;
use weather::Weather;
use wire::{Sender, Wire};

/// How it is in a network from `Invitation::open`.
const STAKE: i64 = 10;
const TURN_LENGTH: Duration = Duration::from_secs(1);

/// Where a new machine looks for a free port. Systems don't hand these out by themselves, so it
/// can use the same one again the next time.
const FIRST_PORT: u16 = 4_001;

/// If this file is there, the machine only knows the rules up to the version in it.
pub const OLD_RULES: &str = "old-rules";

/// How others know a machine.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Card {
    pub key: PublicKey,
    pub address: SocketAddr,
}

impl Card {
    pub fn read(path: &Path) -> Result<Self> {
        let problem = format!("{} isn't the card of a machine", path.display());
        serde_json::from_slice(&read(path)?).map_err(|_| wrong(&problem))
    }
}

/// What a machine has to be told to take part. All of them need the same one. The part about the
/// network is written like a network file, so `check-ledger` can read this too.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Invitation {
    #[serde(flatten)]
    pub network: Network,
    /// When the first turn started, in milliseconds since 1970.
    start: u64,
    /// Also in milliseconds.
    turn_length: u64,
    pub machines: Vec<Card>,
    /// How much test money somebody gets who asks for it, if anyone hands out some here. See `tap`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gift: Option<u64>,
}

impl Invitation {
    /// Open a new network for these machines, in which `owner` has all the money. They all get
    /// the same stake, so each has as many turns and as much to say as the next. The newest rules count
    /// from the first turn on, see `versions`.
    pub fn open(owner: &KeyPair, tokens: i64, machines: Vec<Card>) -> Result<Self> {
        Self::open_with_price(owner, tokens, machines, 0)
    }

    /// The same for a network where everything costs a little, see `fee`.
    pub fn open_with_price(
        owner: &KeyPair,
        tokens: i64,
        machines: Vec<Card>,
        price: u64,
    ) -> Result<Self> {
        Self::check_machines(&machines)?;
        if tokens <= 0 {
            return Err(wrong("a network needs some money"));
        }
        let stakes = machines.iter().map(|card| (card.key, STAKE)).collect();
        let network = Network::open_with_price(owner, tokens, &stakes, price);
        Ok(Self::new(network.with_rules(VERSION), TURN_LENGTH, machines))
    }

    /// The same, but each machine puts up `stake`, and that is money in the ledger. It comes on top of the
    /// `tokens`. Then others can put up some too and get a say, and all of them share up to `reward` new
    /// tokens in each period. See `stake_book`.
    pub fn open_with_stakes(
        owner: &KeyPair,
        tokens: i64,
        machines: Vec<Card>,
        price: u64,
        stake: i64,
        reward: u64,
    ) -> Result<Self> {
        Self::check_machines(&machines)?;
        let all = stake.checked_mul(machines.len() as i64);
        let is_countable = all.and_then(|all| all.checked_add(tokens)).is_some();
        if tokens <= 0 || stake <= 0 || !is_countable {
            return Err(wrong("the money and the stakes have to be above 0, and not too much to count"));
        }
        // A machine that is off loses as much as it would have earned.
        if reward > all.unwrap_or(0) as u64 {
            return Err(wrong("the reward for a period is more than all of them put up. then a machine \
                that is off would lose everything at once"));
        }
        let stakes = machines.iter().map(|card| (card.key, stake)).collect();
        let network = Network::open_with_stakes(owner, tokens, &stakes, price, PERIOD, reward);
        Ok(Self::new(network.with_rules(VERSION), TURN_LENGTH, machines))
    }

    /// Can these be a network together?
    pub fn check_machines(machines: &[Card]) -> Result<()> {
        if machines.is_empty() {
            return Err(wrong("a network needs a machine"));
        }
        for (i, card) in machines.iter().enumerate() {
            let before = &machines[..i];
            if before.iter().any(|other| other.key == card.key) {
                return Err(wrong("the same machine is in there twice"));
            }
            if before.iter().any(|other| other.address == card.address) {
                return Err(wrong("two machines have the same address"));
            }
        }
        Ok(())
    }

    /// How many machines have to be on, so that a payment can be settled? That takes more than two
    /// thirds of the stake. This counts them as if all had the same, as they do after `open`.
    pub fn needed(&self) -> usize {
        self.machines.len() * 2 / 3 + 1
    }

    /// The first turn starts now, whether anybody is on or not. A later one makes up for it.
    pub fn new(network: Network, turn_length: Duration, machines: Vec<Card>) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Invitation { network, start: millis(now), turn_length: millis(turn_length), machines, gift: None }
    }

    /// The same for a network in which somebody hands out test money, so much to each who asks. That is part
    /// of its name, so say it before anybody has that. Fails if a gift is worth no more than it costs to pay.
    pub fn with_gift(self, tokens: u64) -> Result<Self> {
        if tokens <= self.network.price() || tokens > i64::max_value() as u64 {
            return Err(wrong("a gift has to be more than what a payment costs"));
        }
        Ok(Invitation { gift: Some(tokens), ..self })
    }

    pub fn read(path: &Path) -> Result<Self> {
        // This checks that somebody can write turns in it.
        Network::read(path)?;
        let invitation: Self = serde_json::from_slice(&read(path)?)
            .map_err(|_| wrong("this file describes a network, but it isn't an invitation"))?;
        invitation.check_turns()?;
        Ok(invitation)
    }

    /// Write it to a new file. If there is one already, this leaves it alone and fails.
    pub fn write(&self, path: &Path) -> Result<()> {
        write_new(path, &serde_json::to_vec(self)?)
    }

    /// A short name that nobody else can give to another network. It is a hash of everything in the
    /// invitation. Whoever has it can ask any machine for the rest, and see if it was changed.
    ///
    /// It is half as long as other hashes, so that people can hand it on. That is still far too long
    /// to find another invitation with the same name.
    pub fn name(&self) -> [u8; 16] {
        let mut name = [0; 16];
        name.copy_from_slice(&hash(&serialize(&("loomi network", self.to_bytes())).unwrap())[..16]);
        name
    }

    /// How machines send it. It is shorter than the file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let all = (&self.network, self.start, self.turn_length, &self.machines);
        // Networks from before there were gifts keep the name that they have.
        self.gift.map_or_else(|| serialize(&all), |gift| serialize(&(all, gift))).unwrap()
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let ((network, start, turn_length, machines), gift) = deserialize(bytes)
            .map(|(all, gift)| (all, Some(gift)))
            .or_else(|_| deserialize(bytes).map(|all| (all, None)))
            .map_err(|_| wrong("what it sent isn't an invitation"))?;
        let invitation = Invitation { network, start, turn_length, machines, gift };
        invitation.check_turns()?;
        Ok(invitation)
    }

    fn check_turns(&self) -> Result<()> {
        self.network.check()?;
        if self.turn_length == 0 {
            return Err(wrong("in this network a turn takes no time"));
        }
        Ok(())
    }

    /// Ask the machine at this address what network it is in. Fails if it isn't the one with this
    /// name. So it has to come from somebody you trust, and the machine doesn't have to be.
    ///
    /// Nobody in between can read the answer. They could be the ones who give it, but the name shows
    /// if it is the right one.
    pub fn ask(address: SocketAddr, name: &[u8; 16], patience: Duration) -> Result<Self> {
        let socket = UdpSocket::bind(if address.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        let wire = Wire::asking(socket);
        let (start, mut buffer, mut token) = (Instant::now(), vec![0; 65_536], None);
        let mut asked: Option<Instant> = None;
        while start.elapsed() < patience {
            if asked.map_or(true, |asked| asked.elapsed() > Duration::from_millis(500)) {
                // It may be off for a moment, so an error is no reason to stop.
                let _ = wire.send(&serialize(&Message::Invite(token)).unwrap(), address, None);
                asked = Some(Instant::now());
            }
            let bytes = match wire.receive(&mut buffer) {
                Ok((bytes, from, Sender::Nameless)) if from == address => bytes,
                _ => continue,
            };
            match deserialize(&bytes) {
                Ok(Message::Token(new)) => {
                    token = Some(new);
                    asked = None;
                }
                Ok(Message::Paper(paper)) => {
                    let invitation = Self::from_bytes(&paper)?;
                    if invitation.name() == *name {
                        return Ok(invitation);
                    }
                    return Err(wrong(&format!("the machine at {} belongs to another network. that \
                        one is called {}", address, spelled::network(&invitation.name()))));
                }
                _ => {}
            }
        }
        Err(Error::new(ErrorKind::TimedOut, format!("nobody answers at {}", address)))
    }

    pub fn clock(&self) -> Clock {
        let start = UNIX_EPOCH + Duration::from_millis(self.start);
        Clock::new(start, Duration::from_millis(self.turn_length))
    }

    /// When the first turn started, in milliseconds since 1970.
    pub fn started_at(&self) -> u64 {
        self.start
    }

    /// How many milliseconds each turn takes.
    pub fn turn_length(&self) -> u64 {
        self.turn_length
    }

    pub fn addrs(&self) -> Vec<SocketAddr> {
        self.machines.iter().map(|card| card.address).collect()
    }

    /// Does this machine have a say in the network, or is it only a guest?
    pub fn has_stake(&self, card: &Card) -> bool {
        self.network.stakes().get(&card.key).map_or(false, |stake| *stake > 0)
    }

    /// Can the machine with this card take part from the start? One that isn't in here can only come as
    /// a guest, see `Home::join_at`. Once it is in, it can move.
    fn check(&self, card: &Card) -> Result<()> {
        match self.machines.iter().find(|other| other.key == card.key) {
            None => Err(wrong("this machine isn't in this invitation")),
            Some(known) if known.address != card.address => {
                Err(wrong("in this invitation this machine has another address"))
            }
            Some(_) => Ok(()),
        }
    }
}

pub struct Home {
    folder: PathBuf,
    card: Card,
}

impl Home {
    /// Make a new folder, with a new key in it. It never uses a folder that is there already.
    pub fn create(folder: &Path, address: SocketAddr) -> Result<Self> {
        check_address(&address)?;
        create_dir(folder)?;
        let key = key_file::create(&folder.join("key"))?.pubkey();
        let card = Card { key, address };
        write_new(&folder.join("card"), &serde_json::to_vec(&card)?)?;
        sync_folder(&folder.join("card"))?;
        sync_folder(folder)?;
        Ok(Home { folder: folder.to_path_buf(), card })
    }

    /// The same at an address that it picks by itself: the one of this computer on the way to
    /// `door`, and a port that is free.
    pub fn create_near(folder: &Path, door: SocketAddr) -> Result<Self> {
        Self::create(folder, free_near(door)?)
    }

    /// Pick again. Something else can take the port before the machine is on, such as another new machine.
    pub fn move_near(&mut self, door: SocketAddr) -> Result<()> {
        self.move_to(free_near(door)?)
    }

    pub fn open(folder: &Path) -> Result<Self> {
        let card = Card::read(&folder.join("card"))?;
        if key_file::open(&folder.join("key"))?.pubkey() != card.key {
            return Err(wrong("the card and the key in this folder are from two machines"));
        }
        Ok(Home { folder: folder.to_path_buf(), card })
    }

    pub fn card(&self) -> &Card {
        &self.card
    }

    /// How a wallet on the same computer gets to this machine, if that isn't simply at its address. Whoever
    /// uses it waits for so long.
    pub fn way_in(&self, wait: Duration) -> Result<Option<Arc<dyn Road>>> {
        let outside = self.card.address.ip();
        if !Rented::is_needed(&outside) {
            return Ok(None);
        }
        let socket = Rented::bind(SocketAddr::new(outside, 0))?;
        socket.set_read_timeout(Some(wait))?;
        Ok(Some(Arc::new(Rented::new(socket, outside))))
    }

    /// The secret of this machine. Its owner needs it to put up money for it, see `owner`.
    pub fn key(&self) -> Result<KeyPair> {
        key_file::open(&self.folder.join("key"))
    }

    /// From the next start on, this machine is at another address. Its key stays the same, so the others
    /// see that it is still the same machine. It tells them by itself.
    ///
    /// Of two cards, they believe the one from a later turn. So this waits until the turn is over, in
    /// case the machine was switched on in it. Otherwise they would never believe the new one.
    pub fn move_to(&mut self, address: SocketAddr) -> Result<()> {
        check_address(&address)?;
        if let Ok(invitation) = self.invitation() {
            let clock = invitation.clock();
            let turn = clock.turn();
            while turn.is_some() && clock.turn() == turn {
                sleep(Duration::from_millis(10));
            }
        }
        let card = Card { key: self.card.key, address };
        replace(&self.folder.join("card"), &serde_json::to_vec(&card)?)?;
        self.card = card;
        Ok(())
    }

    /// Take part in this network from now on. A machine only ever belongs to one, because its
    /// ledger and its promises are for that one.
    pub fn join(&self, invitation: &Invitation) -> Result<()> {
        invitation.check(&self.card)?;
        self.keep(invitation)
    }

    /// The same for a machine that came in at the address `door`. It doesn't have to be in the
    /// invitation. Then it has no stake, so it can't write or vote, but it has all the rest.
    pub fn join_at(&self, invitation: &Invitation, door: SocketAddr) -> Result<()> {
        self.keep(invitation)?;
        replace(&self.folder.join("door"), &serde_json::to_vec(&door)?)
    }

    fn keep(&self, invitation: &Invitation) -> Result<()> {
        let path = self.folder.join("invitation");
        if path.exists() {
            if Invitation::read(&path)? == *invitation {
                return Ok(());
            }
            let problem = "this machine belongs to another network already";
            return Err(Error::new(ErrorKind::AlreadyExists, problem));
        }
        // If this stops halfway, there is no invitation yet, and never half of one.
        let new = with_end(&path, ".new");
        let mut file = File::create(&new)?;
        file.write_all(&serde_json::to_vec(invitation)?)?;
        file.sync_all()?;
        rename(&new, &path)?;
        sync_folder(&path)
    }

    pub fn invitation(&self) -> Result<Invitation> {
        let path = self.folder.join("invitation");
        if !path.exists() {
            let problem = "this machine has no invitation yet. it has to join a network first";
            return Err(Error::new(ErrorKind::NotFound, problem));
        }
        Invitation::read(&path)
    }

    /// The address it joined at. None if it was given the invitation.
    fn door(&self) -> Result<Option<SocketAddr>> {
        match read(&self.folder.join("door")) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => Ok(None),
            text => serde_json::from_slice(&text?).map(Some)
                .map_err(|_| wrong("the file called door in this folder can't be read")),
        }
    }

    /// Switch the machine on, with everything it had when it stopped. If its ledger is damaged,
    /// it keeps the good turns and asks the others for the rest. `tell` hears what it finds. For
    /// `is_aloud` see `Machine::say_aloud`.
    pub fn start<F: FnMut(String)>(&self, is_aloud: bool, tell: F) -> Result<Node> {
        self.start_with(is_aloud, None, tell)
    }

    /// The same, and it hands out the money that belongs to the key `tap`.
    pub fn start_with<F: FnMut(String)>(
        &self,
        is_aloud: bool,
        tap: Option<&KeyPair>,
        mut tell: F,
    ) -> Result<Node> {
        let invitation = self.invitation()?;
        let ledger = self.folder.join("ledger");
        let mut machine = self.new_machine(&invitation)?;
        if let Some(version) = self.plays()? {
            tell(format!("there is a file called {} in this folder. so this machine plays a program that knows the \
                rules up to version {}.", OLD_RULES, version));
        }
        let reopened = match machine.keep_ledger(&ledger) {
            Err(ref err) if err.kind() == ErrorKind::InvalidData => {
                tell(err.to_string());
                // The first one may have half of the ledger in it.
                machine = self.new_machine(&invitation)?;
                let mended = machine.mend_ledger(&ledger)?;
                tell(format!("it can use {} turns, and {} more when it has what is missing",
                    mended.reopened.turns, mended.loose));
                if let Some(aside) = mended.aside {
                    tell(format!("the damaged file is still there, as {}", aside.display()));
                }
                mended.reopened
            }
            result => {
                let reopened = result?;
                if reopened.turns > 0 && machine.too_old().is_some() {
                    tell(format!("it has {} turns in its ledger, but it doesn't know the rules of the \
                        last ones", reopened.turns));
                } else if reopened.turns > 0 {
                    tell(format!("it has {} turns in its ledger, and all of them are right",
                        reopened.turns));
                }
                reopened
            }
        };
        if reopened.unfinished > 0 {
            tell(format!("{} bytes at the end were a turn that it never finished. nobody counted \
                on that, so they are gone", reopened.unfinished));
        }
        machine.keep_promises(&self.folder.join("promises"))?;
        if is_aloud {
            machine.say_aloud();
        }
        if let Some(key) = tap {
            let problem = "nobody can hand out test money here. whoever opens a network has to say how much a \
                gift is";
            let is_open = invitation.gift.map_or(false, |gift| machine.open_tap(key, gift, EVERY));
            if !is_open {
                return Err(Error::new(ErrorKind::InvalidInput, problem));
            }
        }

        let address = self.card.address;
        let is_rented = Rented::is_needed(&address.ip());
        let socket = if is_rented { Rented::bind(address) } else { UdpSocket::bind(address) };
        let socket = socket.map_err(|err| {
            Error::new(err.kind(), format!("{} can't be used on this computer: {}", address, err))
        })?;
        socket.set_read_timeout(Some(PAUSE))?;
        let road: Arc<dyn Road> = if is_rented {
            tell(format!("{} isn't an address of this computer, so it listens at port {} on all that it has. \
                others only get here if whatever has that address passes on what comes in at this port, as \
                UDP. a rented server usually does, if its firewall allows it. a home router has to be told.",
                address.ip(), address.port()));
            Arc::new(Rented::new(socket, address.ip()))
        } else {
            Arc::new(socket)
        };
        let weather = Weather::read(&self.folder.join("weather"))?;
        let road = weather.map_or(road.clone(), |weather| {
            tell("there is a file called weather in this folder. so this machine imitates a bad line.".to_string());
            weather.over(road, invitation.clock())
        });
        // If it moved, somebody else may be at the address that it had in the invitation.
        let others = invitation.machines.iter().filter(|card| card.key != self.card.key);
        let others: Vec<Card> = others.cloned().collect();
        let mut known: Vec<SocketAddr> = others.iter().map(|card| card.address).collect();
        if let Some(door) = self.door()?.filter(|door| !known.contains(door)) {
            known.push(door);
        }
        let node = Node::start_among(machine, road, &known, &others, invitation.clock())?;
        node.show(invitation.to_bytes());
        Ok(node)
    }

    fn new_machine(&self, invitation: &Invitation) -> Result<Machine> {
        let machine = invitation.network.machine(self.key()?);
        let mut machine = machine.map_err(|_| wrong("the opening of this network isn't valid"))?;
        self.plays()?.into_iter().for_each(|version| machine.know_version(version));
        Ok(machine)
    }

    /// The version in the file `OLD_RULES`. None if there is no such file, as nearly always.
    fn plays(&self) -> Result<Option<u32>> {
        match read_to_string(self.folder.join(OLD_RULES)) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => Ok(None),
            text => text?.trim().parse().map(Some)
                .map_err(|_| wrong("the file called old-rules in this folder has no number in it")),
        }
    }
}

/// The address of this computer on the way to `door`, with a port that nobody uses right now.
fn free_near(door: SocketAddr) -> Result<SocketAddr> {
    let way = UdpSocket::bind(if door.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
    // This sends nothing. It only makes the system pick the way.
    way.connect(door)?;
    let mut address = way.local_addr()?;
    for port in FIRST_PORT..32_768 {
        address.set_port(port);
        if UdpSocket::bind(address).is_ok() {
            return Ok(address);
        }
    }
    Err(Error::new(ErrorKind::AddrInUse, "there is no free port on this computer"))
}

fn check_address(address: &SocketAddr) -> Result<()> {
    if address.port() == 0 || address.ip().is_unspecified() {
        let problem = "others can't reach a machine at this address";
        return Err(Error::new(ErrorKind::InvalidInput, problem));
    }
    Ok(())
}

fn wrong(problem: &str) -> Error {
    Error::new(ErrorKind::InvalidData, problem)
}

fn millis(time: Duration) -> u64 {
    time.as_secs() * 1_000 + time.subsec_millis() as u64
}

fn write_new(path: &Path, text: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(text)?;
    file.sync_all()
}
