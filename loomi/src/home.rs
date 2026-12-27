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
//! There is no log. The machine prints how many things were written, and never who handed one in
//! or from which address. The keys, stakes and addresses of machines are in the invitation, and
//! everybody has that. Machines have to find each other, so it can't be hidden.

use key_file;
use machine::Machine;
use network_file::Network;
use node::{Clock, Node};
use promises::sync_folder;
use serde_json;
use settled::with_end;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use std::fs::{create_dir, read, rename, File, OpenOptions};
use std::io::{Error, ErrorKind, Result, Write};
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How it is in a network from `Invitation::open`.
const STAKE: i64 = 10;
const TURN_LENGTH: Duration = Duration::from_secs(1);

/// Where a new machine looks for a free port. Systems don't hand these out by themselves, so it
/// can use the same one again the next time.
const FIRST_PORT: u16 = 4_001;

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
}

impl Invitation {
    /// Open a new network for these machines, in which `owner` has all the money. They all get
    /// the same stake, so each has as many turns and as much to say as the next.
    pub fn open(owner: &KeyPair, tokens: i64, machines: Vec<Card>) -> Result<Self> {
        Self::check_machines(&machines)?;
        if tokens <= 0 {
            return Err(wrong("a network needs some money"));
        }
        let stakes = machines.iter().map(|card| (card.key, STAKE)).collect();
        Ok(Self::new(Network::open(owner, tokens, &stakes), TURN_LENGTH, machines))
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
        Invitation { network, start: millis(now), turn_length: millis(turn_length), machines }
    }

    pub fn read(path: &Path) -> Result<Self> {
        // This checks that somebody can write turns in it.
        Network::read(path)?;
        let invitation: Self = serde_json::from_slice(&read(path)?)
            .map_err(|_| wrong("this file describes a network, but it isn't an invitation"))?;
        if invitation.turn_length == 0 {
            return Err(wrong("in this network a turn takes no time"));
        }
        Ok(invitation)
    }

    /// Write it to a new file. If there is one already, this leaves it alone and fails.
    pub fn write(&self, path: &Path) -> Result<()> {
        write_new(path, &serde_json::to_vec(self)?)
    }

    pub fn clock(&self) -> Clock {
        let start = UNIX_EPOCH + Duration::from_millis(self.start);
        Clock::new(start, Duration::from_millis(self.turn_length))
    }

    pub fn addrs(&self) -> Vec<SocketAddr> {
        self.machines.iter().map(|card| card.address).collect()
    }

    /// Can the machine with this card take part?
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
        if address.port() == 0 || address.ip().is_unspecified() {
            let problem = "others can't reach a machine at this address";
            return Err(Error::new(ErrorKind::InvalidInput, problem));
        }
        create_dir(folder)?;
        let key = key_file::create(&folder.join("key"))?.pubkey();
        let card = Card { key, address };
        write_new(&folder.join("card"), &serde_json::to_vec(&card)?)?;
        sync_folder(&folder.join("card"))?;
        sync_folder(folder)?;
        Ok(Home { folder: folder.to_path_buf(), card })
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

    /// Take part in this network from now on. A machine only ever belongs to one, because its
    /// ledger and its promises are for that one.
    pub fn join(&self, invitation: &Invitation) -> Result<()> {
        invitation.check(&self.card)?;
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
        let invitation = Invitation::read(&path)?;
        invitation.check(&self.card)?;
        Ok(invitation)
    }

    /// Switch the machine on, with everything it had when it stopped. If its ledger is damaged,
    /// it keeps the good turns and asks the others for the rest. `tell` hears what it finds. For
    /// `is_aloud` see `Machine::say_aloud`.
    pub fn start<F: FnMut(String)>(&self, is_aloud: bool, mut tell: F) -> Result<Node> {
        let invitation = self.invitation()?;
        let ledger = self.folder.join("ledger");
        let mut machine = self.new_machine(&invitation)?;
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
                if reopened.turns > 0 {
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

        let address = self.card.address;
        let socket = UdpSocket::bind(address).map_err(|err| {
            Error::new(err.kind(), format!("{} can't be used on this computer: {}", address, err))
        })?;
        Node::start(machine, socket, &invitation.addrs(), invitation.clock())
    }

    fn new_machine(&self, invitation: &Invitation) -> Result<Machine> {
        let machine = invitation.network.machine(key_file::open(&self.folder.join("key"))?);
        machine.map_err(|_| wrong("the opening of this network isn't valid"))
    }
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
