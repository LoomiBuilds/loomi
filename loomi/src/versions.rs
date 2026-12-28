//! The `versions` crate is how a network changes its rules without splitting. If some machines followed a
//! new rule today and others tomorrow, there would be two histories, and money could be spent in both.
//!
//! So every version of the rules has a number, and each machine that votes says in the ledger which one it
//! knows. When three quarters of the stake know the next one, and more than two thirds confirmed that they
//! saw it, the new rules start a while later, see `NOTICE`. Everyone reads the same ledger, so all come to the
//! same turn. Until then, whoever runs a machine has time to get the new version. After that point nobody
//! can call it off.
//!
//! Bitcoin's miners say in their blocks that they are ready (BIP 9), and Zcash gives each set of rules a
//! number (ZIP 200). There, people pick the block in which a new one starts, and write it into the program.
//! Here nobody has to pick.
//!
//! It takes more than two thirds to settle a turn, so with less than three quarters the first machine that
//! is off could stop everything after the change. With three quarters or a little more it is still
//! close. The machines that aren't ready are as good as gone then.
//!
//! A machine that doesn't know the new rules can't tell whether a turn follows them. If it went on, it would
//! have to believe everything or refuse everything, and either way it could end up with a history that
//! nobody else has. So it stops before the first such turn, tells its owner why, and is silent as if it
//! was off. Its folder stays as it is, and the new version goes on from there. Zcash's programs do
//! something like this too, as far as I know, but they stop at a date that is built into them.
//!
//! A network that is more than one version behind goes through all of them, one after the other. A machine that
//! knows the newest one says so only once.
//!
//! A new network has nothing old to look after, so it can open with the newest rules, see `rules_in`. Then
//! they count from its first turn on.
//!
//! A wallet does the same. What it would sign could be against the new rules, or give away more than it
//! should. So it goes by what the voters confirmed, stops paying in the same turn, and says why. If the new
//! rules come with a kind of message that an old program can't read, it can't read that far. Then all it
//! notices is that nobody gives it an answer it understands.
//!
//! What this can't do: a machine can say that it is ready although it isn't. And it only works in a network
//! that has its stakes in the ledger, because the others have no periods in which something is confirmed.
//! Those keep the rules that they opened with.
//! Everyone sees which machine runs which version. Somebody who knows of a mistake in an old one can
//! see who still has it.

use bincode::serialize;
use entry::Entry;
use event::Event;
use hash::Hash;
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};
use std::collections::{HashMap, HashSet};

/// The newest rules that this program knows.
pub const VERSION: u32 = 7;

/// From this version on, no payment may show which coin it uses, if that coin could hide in a ring. The
/// first ways to pay with hidden money did that, and anyone could follow a coin from one payment to
/// the next. Each one of those also makes the crowd smaller for everybody else, because then a coin is
/// known to be gone. Monero made its rings a must for the same reason, some years after it began.
///
/// A coin without an address can't be in a ring. The first ones were like that, and their owners would lose
/// them if there was no way out. So an `AddressedPayment` may still use those up, and it makes coins that
/// have an address. Whoever does this shows which old coin it was, one last time. No new ones can be made.
pub const HIDDEN_SENDERS: u32 = 2;

/// From this version on, a coin that somebody makes can have a name. A program that only knows the rules before
/// that can't even read such a message, so nobody may write one down earlier. Coins that
/// were made before have none, and go on as they are.
pub const NAMED_COINS: u32 = 3;

/// From this version on, a coin can be made together with a `market`, and everybody can trade there. Coins that were
/// made before go on as they are, and never get one. In these rules a market has one price for its first 120 turns,
/// and then one for every 10 turns. That is over since `EVERY_TURN`.
pub const MARKETS: u32 = 4;

/// From this version on, a turn may not be longer than a machine makes it by itself. Before, everybody took any length
/// from whoever had the turn. The machines had no trouble with it, because turns travel in pieces. But a wallet reads
/// the ledger in pages, and one has to fit in a packet. So one long turn, and no wallet could read past it any more.
pub const SHORT_TURNS: u32 = 5;

/// From this version on, a market settles its orders in every turn, from the first one on, so whoever comes early can get
/// a better price than whoever comes later. A new pool counts `pool::FIRST_THREADS`. A market
/// from before keeps the number that it opened with. If orders wait in it, they are settled when they were
/// told, and it goes over after that. If nobody waits, it goes over at once.
pub const EVERY_TURN: u32 = 6;

/// A network that opens with this version counts its money in looms, see `threads`. So a new market there counts
/// `pool::FIRST_LOOMS`. A network that opened before keeps its small numbers for good, also when it comes to this version
/// while it runs. Nobody can make everybody's money a million times more there, because nobody knows how much is
/// in a hidden coin, and a market that counts in looms would never move for people who only have some threads.
///
/// In both, nobody can call a coin LOOM from here on, see `coin_name`. One that had that name before keeps it.
pub const LOOMS: u32 = 7;

/// The new rules start this many periods after the one in which enough confirmed that they are ready. With
/// ordinary periods, everyone knows of it for fifty minutes before.
pub const NOTICE: u64 = 6;

/// The rules that a network opens with. If its opening doesn't say, those are the first ones, because all
/// networks were like that before there were others.
pub fn rules_in(opening: &Entry) -> u32 {
    let mut found = opening.events.iter().filter_map(|event| match *event {
        Event::Rules(version) => Some(version),
        _ => None,
    });
    found.next().unwrap_or(1)
}

/// For whoever wants to use a network that opened with rules that this program doesn't know.
pub fn explain_too_new(version: u32, known: u32) -> String {
    format!("this network opened with version {} of the rules, and this program only knows them up to \
        version {}. get the new version of the program", version, known)
}

/// For the owner of a machine that knows the rules up to `known`: there is a change to come. It has the first
/// turn with the new rules, and their version.
pub fn explain_change((turn, version): (u64, u32), known: u32) -> String {
    let start = format!("version {} of the rules starts in turn {}.", version, turn);
    if version <= known {
        return format!("{} this program knows them, so there is nothing to do.", start);
    }
    format!("{} this program only knows them up to version {}. get the new version before that, or this \
        machine stops then.", start, known)
}

/// The same for one that stopped, because it doesn't know the new rules.
pub fn explain_stop((turn, version): (u64, u32), known: u32) -> String {
    format!("version {} of the rules counts since turn {}, and this program only knows them up to version \
        {}. so it stopped, and follows nothing from after that. everything it had is still in its folder. \
        get the new version of the program, and start it again.", version, turn, known)
}

/// For the owner of a wallet that knows the rules up to `known`, while the old ones still count.
pub fn explain_wallet_change((turn, version): (u64, u32), known: u32) -> String {
    format!("version {} of the rules starts in turn {}, and this wallet only knows them up to version {}. \
        get the new version of the program before that. this wallet stops paying then.", version, turn, known)
}

/// The same when the new ones count.
pub fn explain_wallet_stop((turn, version): (u64, u32), known: u32) -> String {
    format!("version {} of the rules counts in this network since turn {}, and this wallet only knows them \
        up to version {}. so it doesn't pay, and it sent nothing just now. the money still belongs to the \
        same key. get the new version of the program, and open the same wallet with it.", version, turn, known)
}

/// "My machine knows the rules up to this version."
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Ready {
    pub voter: PublicKey,
    pub version: u32,
    /// A `stamp`. So nobody can say this again for somebody, in another network or much later.
    pub last_id: Hash,
    pub sig: Signature,
}

impl Ready {
    pub fn new(keypair: &KeyPair, version: u32, last_id: Hash) -> Self {
        let voter = keypair.pubkey();
        let mut ready = Ready { voter, version, last_id, sig: Signature::default() };
        ready.sig = Signature::clone_from_slice(keypair.sign(&ready.sign_data()).as_ref());
        ready
    }

    fn sign_data(&self) -> Vec<u8> {
        serialize(&("loomi ready", self.voter, self.version, self.last_id)).unwrap()
    }

    pub fn verify(&self) -> bool {
        self.version > 0 && self.sig.verify(&self.voter, &self.sign_data())
    }
}

/// Who is ready for what, and from which period on each version counts.
#[derive(Clone)]
pub struct Versions {
    /// What each said last, and in which period.
    said: HashMap<PublicKey, (u32, u64)>,
    /// The oldest first. Only the last one can be in the future.
    starts: Vec<(u64, u32)>,
}

impl Versions {
    /// The network opens with the rules of this version.
    pub fn new(first: u32) -> Self {
        Versions { said: HashMap::new(), starts: vec![(0, first)] }
    }

    /// The version whose rules count in this period.
    pub fn at(&self, period: u64) -> u32 {
        let found = self.starts.iter().rev().find(|(from, _)| *from <= period);
        found.expect("the first one counts from the start").1
    }

    /// The change that is certain, but hasn't started in this period yet.
    pub fn coming(&self, period: u64) -> Option<(u64, u32)> {
        self.starts.last().cloned().filter(|(from, _)| *from > period)
    }

    /// The first period with rules that somebody who knows them up to `version` doesn't know.
    pub fn first_beyond(&self, version: u32) -> Option<(u64, u32)> {
        self.starts.iter().find(|(_, new)| *new > version).cloned()
    }

    /// What this machine said last. Whoever said nothing knows the ones that the network opened with.
    pub fn of(&self, voter: &PublicKey) -> u32 {
        self.said.get(voter).map_or(self.starts[0].1, |(version, _)| *version)
    }

    /// Is this something new? Each can say one thing in a period. Whether it has a stake is checked by the
    /// `stake_book`.
    pub fn is_news(&self, ready: &Ready, period: u64) -> bool {
        let is_first = self.said.get(&ready.voter).map_or(true, |(_, said)| *said != period);
        is_first && ready.version != self.of(&ready.voter)
    }

    pub fn note(&mut self, ready: &Ready, period: u64) {
        self.said.insert(ready.voter, (ready.version, period));
    }

    /// The period `last` is over, and enough of the voters confirmed all that was written before it. `next`
    /// are those who count from now on, without the liars. Are enough of them ready?
    pub fn confirm(&mut self, last: u64, next: &HashMap<PublicKey, i64>) {
        self.said.retain(|voter, _| next.contains_key(voter));
        if self.coming(last).is_some() {
            return;
        }
        let version = self.at(last) + 1;
        let knows: HashSet<&PublicKey> = self.said.iter()
            .filter(|(_, (known, said))| *known >= version && *said < last)
            .map(|(voter, _)| voter)
            .collect();
        let sum = |all: bool| -> u128 {
            next.iter().filter(|(voter, _)| all || knows.contains(voter)).map(|(_, stake)| *stake as u128).sum()
        };
        if sum(false) * 4 >= sum(true) * 3 && sum(true) > 0 {
            self.starts.push((last + NOTICE, version));
        }
    }
}
