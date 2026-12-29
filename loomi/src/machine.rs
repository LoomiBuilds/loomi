//! The `machine` crate is one member of the network, with its own copy of the ledger. It writes
//! when it has the turn, checks what the others write, and votes for what it accepts.
//!
//! A machine doesn't open connections or look at a clock. Hand it each message that comes in
//! and tell it which turn it is, and it returns the messages that should go to all the others.
//! So the same machine can run on a real network, or in a test that loses messages on purpose.
//!
//! When there is more than one history, a machine follows the one with the most votes behind it.
//! Its `Tower` makes it wait before it may vote for a different one than before.
//!
//! When more than two thirds voted for a turn, a machine pledges to stay with it, and tells the
//! others. Only what more than two thirds pledged is shown to people as proof. `agreement` says
//! why the votes alone aren't enough for that.
//!
//! A machine that was away, or lost a turn, sees votes for a history it doesn't have. Then it
//! says which turns it knows, and whoever it asks sends what comes after those. Solana calls
//! this repair. The way to describe what you know, a few turns that lie further and further
//! back, is how Bitcoin's block locator does it.
//!
//! A leader can also tell half of the machines one turn and the rest another. So each machine
//! passes on one piece of every new turn it hears of, and then somebody sees both.
//!
//! A thief can tell each machine a different vote, and so keep each on another side. So whoever
//! has the turn passes on the newest votes it heard, and two that can't both be true are proof,
//! see `two_stories`. From then on nobody asks the thief which history to follow. Ethereum leaves
//! such voters out in the same way, as far as I know. A thief that names another slot each time
//! isn't caught by this, but the votes that are passed on still bring everyone to the same one.
//! The proof counts against the key, so an honest machine that broke its word by accident is left
//! out as well. If that happens to a third of the stake, nothing gets decided any more.
//!
//! Solana calls this a validator. What is missing here: answers have a limit, so when all turns
//! are full, catching up takes long. A machine that starts again without the file from
//! `keep_promises` shouldn't use the same key, because nothing keeps it from voting against what
//! it voted for before. And it keeps every turn it ever checked, also from branches that nobody
//! follows any more.
//!
//! If the opening says so, the stakes come from the ledger and change with it, see `stake_book`. Then who
//! has a turn, and whose votes count, depends on what was written some periods before. A machine that
//! is on another branch than somebody else may see that differently, so for each turn it looks at the
//! history that the turn follows.
//!
//! `keep_ledger` makes it write all of those to a file as well, before it votes for them. So what
//! more than two thirds voted for is also on that many disks, and a network that was switched off
//! as a whole can go on where it was. See `ledger_file` for what is in there.

use accountant::{Accountant, Result};
use agreement::{agreed_at, is_enough_alone, SignedVote};
use balance_tree::BalanceTree;
use bincode::{serialize, serialized_size};
use branches::Branches;
use check_up::{CheckUp, Untrue};
use checked::{Checked, Signatures};
use coin_ring::Member;
use crowd::random_below;
use entry::Entry;
use event::Event;
use finding::Finding;
use hash::{hash, Hash};
use holding::{self, Holding};
use leader_schedule::LeaderSchedule;
use ledger_file::{Damage, LedgerFile, SavedTurn};
use meter::{Meter, Work};
use packed::{self, Packed, MAX_SILENT};
use neighbours::{Neighbours, SignedCard};
use noise::Me;
use page::Page;
use price::period_in;
use promises::{PromiseFile, Promises, WAITS};
use proof::{Proof, Statement, Sure};
use quiet::{Next, Quiet};
use receipt::{history_root, Receipt, RunningRoot};
use ring_payment::RingPayment;
use settled::{with_end, Settled, SettledFile};
use signature::{KeyPair, KeyPairUtil, PublicKey};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::remove_file;
use std::io;
use std::mem;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use turn::{SignedTurn, Turn, TurnError, TurnPiece, TurnRules};
use user_coin::CoinBook;
use stamp::Stamps;
use tap::Tap;
use two_stories::TwoStories;
use versions::{Ready, NOTICE, VERSION};
use vote_tower::Tower;
use waiting::Waiting;
use wish::{Wish, LEAST_WORK};

/// How many bytes of `Packed` events go into one turn. The rest wait for the next one. A `Page` has to
/// fit into one packet of 65,507 bytes, so this leaves room for about thirty votes.
pub(crate) const MAX_TURN_BYTES: usize = 56 * 1024;

/// How long an entry can get with that, as `packed::size` counts. It has a few numbers besides its events. From
/// `versions::SHORT_TURNS` on, nobody accepts a longer one.
pub(crate) const LONGEST_ENTRY: usize = MAX_TURN_BYTES + 256;

/// Does this fit into a turn? If one event alone was longer, there could be no page with it that anybody can send. A
/// private payment with eighty new coins is like that. In a turn an event has a number in front of it.
fn fits_in_a_turn(event: &Event) -> bool {
    serialized_size(event).map_or(false, |size| size + 4 <= MAX_TURN_BYTES as u64)
}

/// No more turns go on a page after this many bytes. One turn alone may be bigger.
const MAX_PAGE_BYTES: usize = 16 * 1024;

/// No more events go in one packet after this many bytes. One event alone may be bigger. On an
/// ordinary network a packet like this is cut up on the way, and if one part gets lost, all the
/// payments in it are. So this isn't as big as it could be.
const MAX_GROUP_BYTES: usize = 8 * 1024;

/// How many events may wait to be written.
const MAX_WAITING: usize = 10_000;

/// How many wishes to remember, so that none of them goes around again.
const MAX_WISHES: usize = 10_000;

/// Once in so many turns, say the wishes again that nobody granted yet, and how many of them. Those with the most
/// work come first. The tap takes them in the same order, so everyone gets there.
const WISH_AGAIN: u64 = 10;
const MAX_WISHES_AGAIN: usize = 8;

/// When there are more, only this many stay. Looking through the whole line takes a while, so
/// it shouldn't happen for every single one that comes in.
const ROOM_TO_WAIT: usize = 9_000;

/// How many of those may be ones that nobody could pay for right now.
const MAX_UNSURE: usize = 1_000;

/// A turn with this many bytes left had room for nearly any event.
const ROOM: usize = 4 * 1024;

/// How many events to say again at the start of one turn. All at once would get lost again.
const MAX_SAID_AGAIN: usize = 800;

/// How often to say the same event again. If nobody wrote it by then, it may not be possible.
const MAX_REPEATS: usize = 5;

/// If a payment that somebody else told everyone about waits for so many turns, say it again, or up to two times as
/// many. After that it takes twice as long each time.
const LONG_WAIT: u64 = 8;

/// So many turns of a saved ledger are looked at together when the machine starts. More would make the sums only a
/// little shorter, and `checked` has to remember all that is in them.
const TURNS_AT_ONCE: usize = 100;

/// How many votes to remember from one voter while nothing is decided.
const MAX_VOTES_EACH: usize = 32;

/// How many versions of the same turn to look at. An honest leader only writes one. See
/// `has_room_for` for what happens when there are more.
const MAX_VERSIONS: usize = 4;

/// Someone who hears nobody else shouldn't stack up votes, since the wait doubles each time.
/// A vote may only get more votes on top than this if most of the stake went the same way.
/// Solana has such a rule too. I believe it looks eight votes deep. With three, nobody has to
/// wait longer than eight turns for a choice that they made alone.
const MAX_VOTES_ALONE: usize = 3;

/// An answer stops after the turn that brings it to this many pieces. Too many at once would
/// get lost again.
const MAX_ANSWER_PIECES: usize = 64;

/// How often a machine may ask for more in one turn.
const MAX_ASKS: usize = 16;

/// How many ends of branches to name when it asks, the newest first.
const MAX_ENDS: usize = 8;

/// A vote from this many turns ago no longer keeps a machine from writing.
const RECENT_TURNS: u64 = 8;

/// How far ahead of this machine's time a vote may be. A turn's own vote is one ahead, and the
/// clock of whoever sent it may be one turn early. If there were no limit, a thief could give
/// everyone a different vote about some far away time, and nothing newer would ever replace it.
const VOTES_AHEAD: u64 = 2;

/// How many turns to wait before asking again to have a vote written down.
const SAY_HERE_AGAIN: u64 = 4;

/// How often to go through the saved votes when it starts. The second time is nearly always enough.
const MAX_LOOKS: usize = 5;

/// How many sets of balances to keep while nothing is decided.
const MAX_TREES: usize = 32;

/// How many findings to keep for somebody who never takes them.
const MAX_FINDINGS: usize = 100;

/// For how many ends of other branches to remember who counts there. The oldest one makes room.
const MAX_ELSEWHERE: usize = 64;

/// How often in one turn the pieces from one signer may make this machine go through a whole history.
/// Honest ones hardly ever need it, and what is refused is asked for again.
const MAX_LOOKS_EACH: usize = 4;

/// It can happen to anyone that it follows one turn that the others then don't vote for.
const MANY_LEFT: usize = 2;

/// What machines send each other, and what a wallet asks them.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum Message {
    /// Something that somebody wants written down.
    Event(Event),
    Piece(TurnPiece),
    Vote(SignedVote),
    /// What comes after these? They are the last entries of some turns that the sender has.
    /// One machine is enough to ask, and the answer is only for the one who asked.
    Ask(Vec<Hash>),
    /// The end of an answer, with the last turn that was in it. There may be more to ask for.
    Answered(Hash),
    /// Was the event with this `Event::seal` written down? Anyone may ask. No answer means that
    /// it isn't in what was decided, as far as this machine knows.
    Find(Vec<u8>),
    Found(Proof),
    /// What does this person have? Anyone may ask this too.
    Balance(PublicKey),
    Statement(Statement),
    /// Which turns come before this entry, and what is in it? None asks for the newest ones
    /// that were decided. This is for anyone too.
    Read(Option<Hash>),
    Page(Page),
    /// What is known about this? Anyone may ask, and a `Statement` comes back.
    Holding(Holding),
    /// Several things that somebody wants written down. Being in one group means nothing: each
    /// is accepted or refused by itself.
    Events(#[serde(with = "packed::events")] Vec<Event>),
    /// Proof that some machine told two stories. Whoever sees it first tells everyone.
    Caught(TwoStories),
    /// The sender saw enough votes for this, and won't go back on it.
    Pledge(SignedVote),
    /// Something to write down that not everyone should hear yet. It goes to one machine only,
    /// see `quiet`. A wallet can hand it to a machine like this too.
    Quiet(Event),
    /// "I am here", and the token if it has one. See `neighbours` for this and the next two.
    Knock(SignedCard, Option<Hash>),
    Token(Hash),
    /// Where the machines with a stake are.
    Welcome(Vec<SignedCard>),
    /// What network is this? With the token, because the answer is longer than the question.
    Invite(Option<Hash>),
    /// An `Invitation`, see `home`.
    Paper(Vec<u8>),
    /// "Your knock came from here, and your card doesn't fit." A machine behind a router can't know
    /// where others see it.
    Seen(SocketAddr),
    /// Somebody would like some test money. This one is for everyone, and whoever has a `tap` may grant it.
    Wish(Wish),
    /// The same for one machine only, as with `Quiet`. This is how a wallet asks.
    QuietWish(Wish),
}

impl Message {
    /// The same messages in fewer packets, with the events put together in groups. The others
    /// come first, because votes and turns shouldn't have to wait.
    pub fn pack(messages: Vec<Message>) -> Vec<Message> {
        let (mut packed, mut groups) = (vec![], vec![]);
        let (mut group, mut bytes) = (Packed::default(), 0);
        for message in messages {
            let event = match message {
                Message::Event(event) => event,
                other => {
                    packed.push(other);
                    continue;
                }
            };
            let mut size = group.push(&event);
            if groups.is_empty() || bytes + size > MAX_GROUP_BYTES {
                groups.push(vec![]);
                group = Packed::default();
                size = group.push(&event);
                bytes = 0;
            }
            bytes += size;
            groups.last_mut().expect("there is one now").push(event);
        }
        packed.extend(groups.into_iter().map(|mut group| match group.len() {
            1 => Message::Event(group.remove(0)),
            _ => Message::Events(group),
        }));
        packed
    }
}

/// Pieces that share all of these belong to the same turn: its number, the entry it comes
/// after, the id it ends with, and the root of everything that was cut together. A thief can
/// sign broken pieces of a good turn, but not under the same root, so they don't get mixed up.
type TurnKey = (u64, Hash, Hash, Hash);

/// The pieces of one turn that came in so far.
struct Heap {
    pieces: Vec<TurnPiece>,
    /// When the last one came in, counted in pieces.
    touched: u64,
}

/// An event that somebody handed to this machine, so it has to make sure that others get it.
struct Handed {
    event: Event,
    /// The turn in which it was last said.
    said: u64,
    repeats: usize,
}

/// How many turns to wait before saying again what somebody else said, if that was done so many times already.
fn long_wait(repeats: usize) -> u64 {
    let least = LONG_WAIT << repeats;
    least + random_below(least + 1)
}

type Stakes = HashMap<PublicKey, i64>;

/// All amounts at the end of the history whose last entry is `id`.
struct Trees {
    id: Hash,
    balances: BalanceTree,
    holdings: BalanceTree,
}

/// What a machine found in its ledger when it started again.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Reopened {
    /// How many turns were in there, on all branches.
    pub turns: usize,
    /// How many bytes there were of a turn that it was still writing when it stopped.
    pub unfinished: u64,
    /// The last turn that is settled, going by the votes that it kept. None if it has none. If
    /// this turn isn't in the history, some are missing from the end of the ledger.
    pub settled: Option<u64>,
}

/// What a machine could still use of a damaged ledger.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Mended {
    pub reopened: Reopened,
    /// Where something was wrong. If this is empty, nothing had to be mended.
    pub damage: Vec<Damage>,
    /// How many good turns are only of use when it has the ones that are missing before them.
    pub loose: usize,
    /// Where the damaged file is now.
    pub aside: Option<PathBuf>,
}

fn has_stake(stakes: &Stakes, owner: &PublicKey) -> bool {
    stakes.get(owner).map_or(false, |stake| *stake > 0)
}

fn total(stakes: &Stakes) -> u128 {
    stakes.values().map(|stake| (*stake).max(0) as u128).sum()
}

pub struct Machine {
    keypair: KeyPair,
    rules: TurnRules,
    /// The ones that the network opened with. See `voters_at`.
    stakes: Stakes,
    /// Who counts in a period on another branch, by the last entry that decides it. None if that
    /// branch isn't possible. The oldest comes first.
    elsewhere: VecDeque<((Hash, u64), Option<Stakes>)>,
    /// How often it went through a whole history for that.
    sides_worked_out: usize,
    /// How often it did in the turn `looked_in`, by who signed the piece that it was for.
    looks: HashMap<PublicKey, usize>,
    looked_in: u64,
    /// Somebody voted for this slot, and it is too far ahead to know who counts there.
    heard_ahead: Option<u64>,
    /// Every turn that passed the check, also the ones that aren't in `history`.
    branches: Branches,
    /// The branch this machine follows.
    history: Vec<Entry>,
    /// Stands for all events in `history`.
    root: RunningRoot,
    /// The balances at the end of `history`.
    accountant: Accountant,
    tower: Tower,
    waiting: Waiting,
    /// What it heard of, but not everyone. It never writes these.
    quiet: Quiet<Event>,
    /// The same for wishes.
    quiet_wishes: Quiet<Wish>,
    /// The wishes that everyone knows, by their `Wish::seal`: when each one runs out, and its work.
    wishes: HashMap<Vec<u8>, (u64, u32, Wish)>,
    /// If it hands out test money.
    tap: Option<Tap>,
    /// The ones of those that nobody else may know of, the longest ago first.
    handed: VecDeque<Handed>,
    /// The ones that somebody else told everyone about, and that machine may be gone by now. Here `said` is the
    /// turn from which on to say it again.
    overheard: VecDeque<Handed>,
    /// The newest turn of somebody else that could have had more in it.
    had_room: Option<u64>,
    /// The turn it was when it last heard something.
    now: u64,
    /// The events it has checked, so that it doesn't do that every time they come by.
    checked: Checked,
    /// The signatures on pieces that it has checked. All pieces of a turn have the same two.
    signatures: Signatures,
    pieces: HashMap<TurnKey, Heap>,
    /// How many pieces it kept so far.
    kept_pieces: u64,
    /// The turns that were put together and checked, good or bad.
    finished: HashSet<TurnKey>,
    /// The pieces of every turn in `branches`, by the id of its last entry. Only its leader
    /// could sign them, so they have to be kept to pass them on to someone who missed them.
    kept: HashMap<Hash, Vec<TurnPiece>>,
    /// How often it asked for something in this turn.
    asks: usize,
    /// Where the branches ended when it last asked.
    asked_from: Vec<Hash>,
    /// The last turn of the last answer, if it is here. An answer can be full of turns that are here already.
    /// Without this it would ask for the same ones for ever.
    reached: Option<Hash>,
    /// The last turn that this machine wrote. It never writes one twice.
    last_written: Option<u64>,
    /// Where it writes down its votes and turns before it sends them, if anywhere.
    promises: Option<PromiseFile>,
    /// See `disk_waits`.
    disk_waits: usize,
    /// Where it writes down the turns that it has checked, if anywhere.
    ledger: Option<LedgerFile>,
    /// Good turns from a damaged ledger, by the entry that they come after, which is missing. The
    /// others only have to send what is missing, and then these fit again.
    loose: HashMap<Hash, Vec<SavedTurn>>,
    /// Where it keeps the votes that settled its history. It goes with the ledger.
    settled: Option<SettledFile>,
    /// The newest vote of each voter.
    newest_votes: HashMap<PublicKey, SignedVote>,
    /// Votes for something later than what was decided.
    votes: Vec<SignedVote>,
    decided: Option<SignedVote>,
    /// The last turn that was decided and that this machine has. Its history goes on from there while it
    /// waits for the turns up to a newer one.
    firm: Option<Hash>,
    /// Two roads that start after this turn each look better from the other one, see `go_to_best`.
    torn_after: Option<Hash>,
    /// The votes that `decided` comes from, to show to a machine that didn't hear them.
    deciding_votes: Vec<SignedVote>,
    /// This machine's newest pledge.
    pledge: Option<SignedVote>,
    /// The slot of its last vote on a history that it went away from. It can't pledge anything
    /// from before that, because it voted for something else since.
    left: u64,
    /// Pledges for something later than what is certain.
    pledges: Vec<SignedVote>,
    certain: Option<SignedVote>,
    /// The pledges for the last turn before `certain` that was in the ledger when a later one was settled. They are
    /// kept in case that later one isn't here yet.
    proven_here: Vec<SignedVote>,
    /// The pledges that `certain` comes from, to show to someone who has no copy of the ledger.
    proving: Vec<SignedVote>,
    /// One for each history it had. The oldest is the one that is certain, if this machine had
    /// exactly that.
    trees: Vec<Trees>,
    /// The first version of each turn that it saw.
    first_versions: HashMap<u64, SignedTurn>,
    /// One piece of each new turn that somebody else wrote, to pass on.
    heard: Vec<TurnPiece>,
    /// Who told two stories, the proof, and how many turns this machine has known it.
    caught: HashMap<PublicKey, (TwoStories, usize)>,
    /// Where its time goes. Nothing it does depends on this.
    meter: Meter,
    /// When it last asked to have its vote written down.
    said_here: Option<u64>,
    /// The newest rules that it knows, and when it last said so.
    version: u32,
    said_ready: Option<u64>,
    /// If there was a turn with rules that it doesn't know, the first one, and their version.
    stopped: Option<(u64, u32)>,
    /// The same for proof that somebody lied.
    said_caught: Option<u64>,
    /// See `work_the_old_way`.
    old_way: bool,
    /// See `say_aloud`.
    is_aloud: bool,
    /// What was wrong with things that came in, see `take_findings`.
    findings: Vec<Finding>,
}

fn is_ring_payment(event: &Event) -> bool {
    match *event {
        Event::RingPayment { .. } => true,
        _ => false,
    }
}

impl Machine {
    /// Everything but the keypair has to be the same on every machine. `opening` is a history
    /// that starts at `seed`, usually just the two entries that a mint makes, and `stakes` says
    /// how often each machine gets a turn and how much its vote counts.
    pub fn new(
        keypair: KeyPair,
        opening: &[Entry],
        seed: &Hash,
        stakes: &HashMap<PublicKey, i64>,
        hashes_per_turn: u64,
    ) -> Result<Self> {
        let accountant = Accountant::replay(opening, seed, None)?;
        let schedule = LeaderSchedule::new(stakes, *seed).expect("somebody needs a stake");
        Ok(Machine {
            keypair,
            rules: TurnRules::new(schedule, hashes_per_turn),
            stakes: stakes.clone(),
            elsewhere: VecDeque::new(),
            sides_worked_out: 0,
            looks: HashMap::new(),
            looked_in: 0,
            heard_ahead: None,
            branches: Branches::new(opening.to_vec()),
            history: opening.to_vec(),
            root: RunningRoot::new(opening),
            accountant,
            tower: Tower::new(*seed, hashes_per_turn),
            waiting: Waiting::default(),
            quiet: Quiet::default(),
            quiet_wishes: Quiet::default(),
            wishes: HashMap::new(),
            tap: None,
            handed: VecDeque::new(),
            overheard: VecDeque::new(),
            had_room: None,
            now: 0,
            checked: Checked::default(),
            signatures: Signatures::default(),
            pieces: HashMap::new(),
            kept_pieces: 0,
            finished: HashSet::new(),
            kept: HashMap::new(),
            asks: 0,
            asked_from: vec![],
            reached: None,
            last_written: None,
            promises: None,
            disk_waits: 0,
            ledger: None,
            loose: HashMap::new(),
            settled: None,
            newest_votes: HashMap::new(),
            votes: vec![],
            decided: None,
            firm: None,
            torn_after: None,
            deciding_votes: vec![],
            pledge: None,
            left: 0,
            pledges: vec![],
            proven_here: vec![],
            certain: None,
            proving: vec![],
            trees: vec![],
            first_versions: HashMap::new(),
            heard: vec![],
            caught: HashMap::new(),
            meter: Meter::default(),
            said_here: None,
            version: VERSION,
            said_ready: None,
            stopped: None,
            said_caught: None,
            old_way: false,
            is_aloud: false,
            findings: vec![],
        })
    }

    /// What waits to be written. Only a `cutter` changes this from outside.
    pub(crate) fn line(&mut self) -> &mut Waiting {
        &mut self.waiting
    }

    /// This is usually the `VERSION` of this program. With another one it can play a machine that is older or
    /// newer than that. It says so in the ledger by itself when it has a stake. If it has a ledger of its own,
    /// say this first.
    pub fn know_version(&mut self, version: u32) {
        self.version = version;
    }

    /// The newest rules that it knows.
    pub fn knows_version(&self) -> u32 {
        self.version
    }

    /// The first turn with rules that this machine doesn't know, and their version, if that turn is here. It
    /// follows nothing from then on and says nothing. Only a new version of the program helps, so its owner
    /// should switch it off. See `versions`.
    pub fn too_old(&self) -> Option<(u64, u32)> {
        self.stopped.or_else(|| self.unknown_at(self.now))
    }

    /// The same for some turn, by the history that it follows.
    fn unknown_at(&self, turn: u64) -> Option<(u64, u32)> {
        self.accountant.stakes.first_beyond(self.version).filter(|(first, _)| *first <= turn)
    }

    /// The first turn with new rules, and their version, if there is a change to come and nothing can undo that
    /// any more.
    pub fn settled_change(&self) -> Option<(u64, u32)> {
        let (first, version) = self.next_version()?;
        let certain = self.certain.as_ref()?;
        // It was decided when the period was over that comes so long before. A vote's slot is one more than
        // the number of its turn.
        let decided = first - (NOTICE - 1) * period_in(&self.branches.opening()[1]);
        let is_settled = certain.slot >= decided && self.is_in_history(&certain.id);
        Some((first, version)).filter(|_| is_settled)
    }

    /// The version of the rules that count in this turn. See `versions`.
    pub fn version_at(&self, turn: u64) -> u32 {
        self.accountant.stakes.version_at(turn)
    }

    /// The first turn with new rules, and their version, if there is a change to come. This follows what the
    /// machine has in its history now, so look at what is `certain` before you tell anyone.
    pub fn next_version(&self) -> Option<(u64, u32)> {
        self.accountant.stakes.next_version()
    }

    /// From now on, only take payments that are for this network and haven't run out, see `stamp`. All
    /// machines have to do the same, so say this before anything else.
    pub fn ask_for_stamps(&mut self) {
        let period = period_in(&self.branches.opening()[1]);
        let seed = self.tower.start_hash();
        self.rules.stamps = Some(Stamps::with_period(seed, &self.stakes, period));
    }

    /// From now on, write down every vote and every turn in this file before anyone hears of it.
    /// If there is something in it already, keep to that. So a machine that stopped can start
    /// again with the same key. It can ask the others for the ledger, as long as one of them is
    /// on, or have its own from `keep_ledger`. This is for a machine that hasn't said anything yet. If it
    /// has a ledger, open that one first. The votes and turns in there can show that this file is
    /// missing.
    pub fn keep_promises(&mut self, path: &Path) -> io::Result<()> {
        let wrong = |problem| Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
        let me = self.keypair.pubkey();
        if self.promises.is_some() || self.last_written.is_some() || !self.tower.votes().is_empty() {
            return wrong("this machine has made promises already");
        }
        let file = PromiseFile::new(path);
        match file.read()? {
            Some(old) => {
                if old.owner != me || !old.tower.is_like(&self.tower) {
                    return wrong("these promises are from another machine or for another ledger");
                }
                self.tower = old.tower;
                // It may have stopped after a turn went into the ledger, and before this file knew.
                let own = self.last_own_turn();
                let is_behind = own > old.last_written;
                self.last_written = own.max(old.last_written);
                self.left = old.left;
                self.pledge = old.pledge.clone();
                old.pledge.into_iter().for_each(|pledge| self.add_pledge(pledge));
                // It may have stopped before anyone got this one.
                old.last_vote.into_iter().for_each(|vote| self.count_vote(vote));
                // If it has a ledger, there can be more than one history in it. This picks one.
                self.go_to_best();
                self.keep_balances();
                if is_behind {
                    file.write(&self.promised())?;
                }
            }
            // Going on as if it was new could break a promise that somebody else has seen.
            None if self.has_spoken() => {
                let problem = "this machine has voted or written before, but its promises are gone";
                return Err(io::Error::new(io::ErrorKind::NotFound, problem));
            }
            // See now whether it can be written, and not only when it's time to vote.
            None => file.write(&self.promised())?,
        }
        self.promises = Some(file);
        Ok(())
    }

    /// From now on, write down every turn in this file, and vote for nothing that isn't in there.
    /// If there are turns in it already, check all of them again and go on from there. This is
    /// for a machine that has no turns yet, and it goes together with `keep_promises`.
    ///
    /// If this fails, don't use the machine. The file is still as it was. If it is damaged, a new
    /// machine can try `mend_ledger`.
    pub fn keep_ledger(&mut self, path: &Path) -> io::Result<Reopened> {
        self.check_no_ledger()?;
        let name = self.ledger_name();
        let (file, contents) = LedgerFile::open(path, &name)?;
        let turns = contents.turns.len();
        for (i, (place, saved)) in contents.turns.iter().enumerate() {
            if i % TURNS_AT_ONCE == 0 {
                self.check_ahead(&contents.turns[i..turns.min(i + TURNS_AT_ONCE)]);
            }
            let (place, saved, number) = (*place, saved.clone(), saved.turn.number);
            if !self.load(saved) {
                let problem = format!(
                    "turn {}, at byte {} of the ledger, isn't signed by its leader or doesn't \
                     follow from what is before it", number, place
                );
                return Err(io::Error::new(io::ErrorKind::InvalidData, problem));
            }
        }
        self.ledger = Some(file);
        let settled = self.read_settled(path)?;
        Ok(Reopened { turns, unfinished: contents.unfinished, settled })
    }

    /// Look at everything in these turns at once, because the proofs of many private payments can be checked in one
    /// sum. The good ones are remembered, so `load` is quick with them. It finds the bad ones again by itself.
    fn check_ahead(&mut self, turns: &[(u64, SavedTurn)]) {
        if self.old_way {
            return;
        }
        let entries = turns.iter().flat_map(|(_, saved)| &saved.turn.entries);
        let events: Vec<&Event> = entries.flat_map(|entry| &entry.events).collect();
        let before = self.meter.switch(Some(Work::Checking));
        self.checked.verify_all(&events);
        self.meter.switch(before);
    }

    /// The same for a ledger that may be damaged. The machine keeps every good turn, and goes on
    /// up to the first one that is missing. When it is on, it asks the others from there, and then
    /// the good turns that come later fit again. Until then it doesn't write.
    ///
    /// The good turns go into a new file, and the damaged one gets another name. Turns that are
    /// loose are only in the damaged one until they fit. If nothing is wrong with the file, this
    /// is `keep_ledger`. A turn that isn't damaged but isn't true either didn't get in there by
    /// accident. `keep_ledger` stops at it, and here it is left out if there is damage as well.
    pub fn mend_ledger(&mut self, path: &Path) -> io::Result<Mended> {
        self.check_no_ledger()?;
        let name = self.ledger_name();
        // A file that was never finished has nothing in it to mend.
        let found = match LedgerFile::salvage(path, &name) {
            Err(ref err) if err.kind() == io::ErrorKind::InvalidInput => None,
            result => Some(result?),
        };
        let mut damage = found.as_ref().map_or(vec![], |found| found.damage.clone());
        if damage.is_empty() {
            // Somebody may also have cut out whole turns, and that leaves no broken bytes.
            let mut known: HashSet<Hash> = Some(self.branches.root()).into_iter().collect();
            let turns = found.iter().flat_map(|found| &found.contents.turns);
            for (i, &(place, ref saved)) in turns.enumerate() {
                if !known.contains(&saved.turn.after) {
                    damage.push(Damage { place, bytes: 0, good_before: i });
                    break;
                }
                known.extend(saved.turn.entries.last().map(|entry| entry.id));
            }
        }
        let found = match found {
            Some(ref found) if !damage.is_empty() => found,
            _ => {
                drop(found);
                let reopened = self.keep_ledger(path)?;
                return Ok(Mended { reopened, damage, loose: 0, aside: None });
            }
        };

        // This may be there if it stopped the last time while it was mending. It is only a copy.
        let new = with_end(path, ".mending");
        match remove_file(&new) {
            Err(ref err) if err.kind() == io::ErrorKind::NotFound => {}
            result => result?,
        }
        self.ledger = Some(LedgerFile::open(&new, &name)?.0);
        for (_, saved) in &found.contents.turns {
            self.loose.entry(saved.turn.after).or_insert_with(Vec::new).push(saved.clone());
        }
        let root = self.branches.root();
        self.load_after(root);
        let file = self.ledger.as_mut().expect("it was just opened");
        let aside = Some(file.replace(&new, path)?);
        let settled = self.read_settled(path)?;
        let unfinished = found.contents.unfinished;
        let reopened = Reopened { turns: self.kept.len(), unfinished, settled };
        let loose = self.loose.values().map(Vec::len).sum();
        Ok(Mended { reopened, damage, loose, aside })
    }

    fn check_no_ledger(&self) -> io::Result<()> {
        if self.ledger.is_some() || !self.kept.is_empty() {
            let problem = "this machine has a ledger already";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
        }
        Ok(())
    }

    /// Load the loose turns that come after this entry, and the ones after those.
    fn load_after(&mut self, id: Hash) {
        let mut known = vec![id];
        while let Some(id) = known.pop() {
            for saved in self.loose.remove(&id).unwrap_or_default() {
                let id = saved.turn.entries.last().map(|entry| entry.id);
                if self.load(saved) {
                    known.extend(id);
                }
            }
        }
    }

    /// Read the votes that go with the ledger in `path`, and go to the history that they are for.
    /// Returns the last turn that is settled.
    fn read_settled(&mut self, path: &Path) -> io::Result<Option<u64>> {
        let settled = SettledFile::new(path);
        let old = settled.read(&self.ledger_name())?;
        self.follow_settled(old);
        self.settled = Some(settled);
        // A turn's own vote has a slot that is one higher.
        Ok(self.certain.as_ref().map(|vote| vote.slot - 1))
    }

    /// These go the same way as votes that come in, so whoever changed the file gains nothing.
    fn follow_settled(&mut self, old: Option<Settled>) {
        // The ones from somebody who has no say are left out. But who has one is written in the history, so look at all of
        // them again when it got further.
        for _ in 0..MAX_LOOKS {
            let before = self.last_id();
            if let Some(ref old) = old {
                old.caught.iter().cloned().for_each(|stories| self.catch(stories));
                old.deciding.iter().cloned().for_each(|vote| self.count_vote(vote));
                old.proving.iter().cloned().for_each(|pledge| self.add_pledge(pledge));
            }
            self.decide();
            self.make_certain();
            self.go_to_best();
            if self.last_id() == before {
                break;
            }
        }
        self.keep_balances();
        // That is about turns from before, and says nothing about what gets lost now.
        self.had_room = None;
    }

    /// Say how a saved ledger is doing, and change nothing. See `check_up`. This is for a machine
    /// that was only made for it, and that is used up by this, so it can't go on to vote.
    pub fn check_ledger(mut self, path: &Path) -> io::Result<CheckUp> {
        self.check_no_ledger()?;
        let name = self.ledger_name();
        // The machine may be on, and settle more turns while this looks. So its votes come first. The other way around they
        // could be for turns that weren't in the ledger yet when it was read, and then a good one looks as if some were missing.
        let (votes, old) = SettledFile::new(path).look(&name)?;
        let (contents, mut damage) = LedgerFile::look(path, &name)?;
        let numbers: Vec<u64> = contents.turns.iter().map(|(_, saved)| saved.turn.number).collect();
        let (mut untrue, mut loose) = (vec![], 0);
        for (i, (place, saved)) in contents.turns.into_iter().enumerate() {
            if self.stopped.is_some() {
                break;
            }
            if !self.branches.contains(&saved.turn.after) {
                if damage.is_empty() && untrue.is_empty() {
                    damage.push(Damage { place, bytes: 0, good_before: i });
                }
                loose += 1;
            } else if !self.load(saved) {
                untrue.push(Untrue { place, number: numbers[i] });
            }
        }
        self.follow_settled(old);

        let path = self.branches.path(&self.last_id()).expect("its own history is known");
        // One of the turns that it can't check may be among those that it kept.
        let first = self.stopped.map(|(first, _)| first);
        let is_known = |number: &u64| first.map_or(true, |first| *number < first);
        let kept = self.kept.values().flat_map(|pieces| pieces.first()).map(|piece| piece.number);
        let turns = kept.filter(is_known).count();
        let newer = numbers.iter().filter(|number| !is_known(number)).count();
        let left_out = turns - path.len();
        let around = damage.iter().map(|damage| {
            let before = damage.good_before.checked_sub(1).map(|i| numbers[i]);
            (before, numbers.get(damage.good_before).cloned())
        });
        Ok(CheckUp {
            around: around.collect(),
            opening: self.branches.opening().len(),
            turns,
            unknown: self.stopped.map(|(first, version)| (first, version, newer)),
            left_out,
            loose,
            damage,
            untrue,
            unfinished: contents.unfinished,
            votes,
            settled: self.certain.as_ref().map(|vote| (vote.slot - 1, self.is_in_history(&vote.id))),
            hidden_total: self.accountant.hidden_total,
            history: self.history,
        })
    }

    /// Is there anything from this machine in the ledger or in the votes that it kept?
    fn has_spoken(&self) -> bool {
        let me = self.keypair.pubkey();
        self.newest_votes.contains_key(&me) || self.last_own_turn().is_some()
    }

    /// The last turn of this machine that is in the ledger, on any branch.
    fn last_own_turn(&self) -> Option<u64> {
        let me = self.keypair.pubkey();
        let numbers = self.kept.values().flat_map(|pieces| pieces.first()).map(|piece| piece.number);
        numbers.filter(|number| self.leader(*number) == me).max()
    }

    /// Write down what settled the history, and who was caught. If that goes wrong, no promise is
    /// broken. It only has to ask again after a restart.
    fn save_settled(&mut self) {
        if self.settled.is_none() {
            return;
        }
        let before = self.meter.switch(Some(Work::Saving));
        // The proof for a turn that isn't here yet says nothing about the ones that are.
        let is_here = self.certain.as_ref().map_or(true, |certain| self.branches.contains(&certain.id));
        let before_it = if is_here { &[] } else { &self.proven_here[..] };
        let settled = Settled {
            ledger: self.ledger_name(),
            deciding: self.deciding_votes.clone(),
            proving: before_it.iter().chain(&self.proving).cloned().collect(),
            caught: self.caught.values().map(|(stories, _)| stories.clone()).collect(),
        };
        if let Some(Err(err)) = self.settled.as_ref().map(|file| file.write(&settled)) {
            warn!("could not write down the votes that settled the history: {}", err);
        }
        self.meter.switch(before);
    }

    /// Stands for everything that has to be the same on all machines.
    fn ledger_name(&self) -> Hash {
        let mut stakes: Vec<_> = self.stakes.iter().collect();
        stakes.sort();
        let rules = (self.branches.root(), self.rules.hashes_per_turn, stakes);
        // The ledgers from before there were stamps keep their name.
        let label = if self.rules.stamps.is_some() { "loomi stamped ledger" } else { "loomi ledger" };
        hash(&serialize(&(label, rules)).unwrap())
    }

    /// Take a turn from the file. Whoever can write to the disk could have changed it, so it is
    /// checked like one from another machine.
    fn load(&mut self, saved: SavedTurn) -> bool {
        if self.stopped.is_some() {
            // A newer program wrote this, and this one can't tell whether it is right.
            self.loose.entry(saved.turn.after).or_insert_with(Vec::new).push(saved);
            return true;
        }
        let SavedTurn { turn, needed, cut_sig } = saved;
        let id = turn.entries.last().map(|entry| entry.id);
        if id.map_or(false, |id| self.branches.contains(&id)) {
            return true;
        }
        let next = match self.branches.next_turn(&turn.after) {
            Some(next) => next,
            None => return false,
        };
        let pieces = turn.cut_again(needed, cut_sig).unwrap_or_default();
        // The road that it is on may be one that was left soon, because that one came first in the file. Then go
        // over to this one. Otherwise it would have to work out the stakes from the opening again and again.
        if self.is_decided_here(&turn.after, turn.number) == Some(false) {
            self.go_to(&turn.after);
        }
        let leader = match self.leader_after(&turn.after, turn.number) {
            Some(leader) => leader,
            None => return false,
        };
        let signatures = &mut self.signatures;
        let is_signed = pieces.first().map_or(false, |piece| piece.verify_with(&leader, signatures));
        // It was on time when it was written down, so there is no need for a clock.
        if !is_signed || self.check_turn(&leader, next, &turn, turn.number).is_err() {
            return false;
        }
        let first = &pieces[0];
        self.finished.insert((first.number, first.after, first.id, first.piece.root()));
        let after = turn.after;
        self.keep_turn(turn, pieces);
        // Who has the turns after this one may depend on what is in it, so it can't wait to the end.
        if self.accountant.stakes.is_open() && after == self.last_id() {
            id.into_iter().for_each(|id| drop(self.go_to(&id)));
        }
        true
    }

    /// False if the turns that it has checked may not be on the disk. Then it mustn't vote.
    fn is_saved(&mut self) -> bool {
        let before = self.meter.switch(Some(Work::Saving));
        let result = self.ledger.as_mut().map(|ledger| ledger.sync());
        self.meter.switch(before);
        if let Some(Ok(true)) = result {
            self.disk_waits += 1;
        }
        match result {
            Some(Err(err)) => {
                warn!("could not write down the ledger, so this machine doesn't vote: {}", err);
                false
            }
            _ => true,
        }
    }

    fn promised(&self) -> Promises {
        let me = self.keypair.pubkey();
        Promises {
            owner: me,
            tower: self.tower.clone(),
            last_vote: self.newest_votes.get(&me).cloned(),
            last_written: self.last_written,
            pledge: self.pledge.clone(),
            left: self.left,
        }
    }

    /// False if this couldn't be written down. Then it must not be said either.
    fn promise(&mut self, promises: &Promises) -> bool {
        let before = self.meter.switch(Some(Work::Saving));
        let result = self.promises.as_ref().map(|file| file.write(promises));
        self.meter.switch(before);
        self.disk_waits += self.promises.as_ref().map_or(0, |_| WAITS);
        match result {
            Some(Err(err)) => {
                warn!("could not write down a promise, so it isn't made: {}", err);
                false
            }
            _ => true,
        }
    }

    /// From now on, do things the way they were done before I made them faster, to see what the
    /// difference is. It comes to the same answers, so machines of both kinds can work together.
    ///
    /// It checks events one by one, looks at both signatures on every piece of a turn, only looks
    /// at who signed a private payment when the money moves, and for every vote it hashes the
    /// whole history and all balances again. Its turns have room for what fits without `packed`.
    /// Some of the old ways are gone, like walking past everything that waits, or copying the
    /// whole history. So the real old machine was slower than this.
    pub fn work_the_old_way(&mut self) {
        self.old_way = true;
    }

    /// From now on, tell everyone at once what a wallet hands in. This is only here to show what
    /// that gives away: whoever hears it knows that it came in at this machine.
    pub fn say_aloud(&mut self) {
        self.is_aloud = true;
    }

    /// What it found wrong since the last time. If one of these `blames_sender`, it is about what came
    /// in just before.
    pub fn take_findings(&mut self) -> Vec<Finding> {
        mem::replace(&mut self.findings, vec![])
    }

    fn found(&mut self, finding: Finding) {
        if self.findings.len() < MAX_FINDINGS {
            self.findings.push(finding);
        }
    }

    fn are_good(old_way: bool, checked: &mut Checked, events: &[&Event]) -> Vec<bool> {
        if old_way {
            events.iter().map(|event| checked.verify(event)).collect()
        } else {
            checked.verify_all(events)
        }
    }

    /// The list of others for this machine when it can be reached at `address`. It starts with the
    /// ones that are `given`. `now` goes into its card.
    pub fn neighbours(&self, address: SocketAddr, given: &[SocketAddr], now: u64) -> Neighbours {
        let staked = self.stakes.iter().filter(|(_, stake)| **stake > 0).map(|(key, _)| *key);
        Neighbours::new(self.branches.root(), self.card(address, now), staked.collect(), given)
    }

    /// Says that this machine is at `address`.
    pub fn card(&self, address: SocketAddr, now: u64) -> SignedCard {
        SignedCard::new(&self.keypair, &self.branches.root(), address, now)
    }

    /// What the others hear about who this is, see `wire`.
    pub fn me(&self) -> Me {
        Me::new(&self.keypair, &self.branches.root())
    }

    pub fn history(&self) -> &[Entry] {
        &self.history
    }

    pub fn balance(&self, owner: &PublicKey) -> i64 {
        self.accountant.get_balance(owner).unwrap_or(0)
    }

    /// The coins that people made, and their markets, after the newest turn that is here.
    pub(crate) fn coins(&self) -> &CoinBook {
        &self.accountant.coins
    }

    /// How much public money went into hiding and hasn't come out. Nobody can see who has it.
    pub fn hidden_total(&self) -> u64 {
        self.accountant.hidden_total
    }

    /// What somebody has at stake now, by its own copy of the ledger. Where the
    /// opening has stakes in it, this is what turns and votes go by.
    pub fn stake(&self, owner: &PublicKey) -> i64 {
        self.accountant.voters().get(owner).cloned().unwrap_or(0)
    }

    /// How many events it had to check in full, good or bad. Seeing one again doesn't count.
    pub fn checks(&self) -> usize {
        self.checked.count()
    }

    /// How many times it looked at who signed a private payment.
    pub fn ring_checks(&self) -> usize {
        self.accountant.hidden_coins.ring_checks()
    }

    /// How many signatures on pieces of turns it had to check in full, good or bad.
    pub fn piece_checks(&self) -> usize {
        self.signatures.count()
    }

    /// How many times it waited until something was really on the disk. How long one takes depends
    /// on the disk, and can be a hundred times longer on one than on another, so this says more
    /// than the time does.
    ///
    /// It takes five in a turn: one for the turn itself, two for the promise to vote for it, and
    /// two for the pledge. The vote has to be on the disk before others count it, and the pledge
    /// comes after their votes, so those can't share. Whoever writes the turn promises that
    /// together with its vote.
    pub fn disk_waits(&self) -> usize {
        self.disk_waits
    }

    /// For how many ends of other branches it remembers who counts there, and how often it had to go through a
    /// whole history to find that out.
    pub fn sides(&self) -> (usize, usize) {
        (self.elsewhere.len(), self.sides_worked_out)
    }

    /// How long it was busy with each kind of work since it was made.
    pub fn meter(&self) -> &Meter {
        &self.meter
    }

    /// Who has this turn, going by the history that this machine follows.
    pub fn leader(&self, turn: u64) -> PublicKey {
        if !self.accountant.stakes.is_open() {
            return self.rules.schedule.leader(turn);
        }
        self.draw(&self.voters_at(turn), turn)
    }

    fn draw(&self, voters: &Stakes, turn: u64) -> PublicKey {
        let schedule = LeaderSchedule::new(voters, *self.tower.start_hash());
        schedule.expect("somebody always has a stake").leader(turn)
    }

    /// Whose stake counts in this turn. If it is too far ahead to know that, this is how it will be if
    /// nobody writes anything until then.
    fn voters_at(&self, turn: u64) -> Cow<Stakes> {
        if self.accountant.stakes.is_open() {
            Cow::Borrowed(self.accountant.stakes.voters_at(turn))
        } else {
            Cow::Borrowed(&self.stakes)
        }
    }

    /// The same for a vote. Its slot is one more than the number of its turn.
    fn voters_for(&self, slot: u64) -> Cow<Stakes> {
        self.voters_at(slot.saturating_sub(1))
    }

    fn is_too_far(&self, slot: u64) -> bool {
        self.is_turn_too_far(slot.saturating_sub(1))
    }

    /// Anyone can name any turn, also the largest number there is. So nothing is added to it here.
    fn is_turn_too_far(&self, turn: u64) -> bool {
        let stakes = &self.accountant.stakes;
        stakes.is_open() && !stakes.is_fixed(turn)
    }

    /// Everyone whose vote counts now.
    pub fn staked(&self) -> HashSet<PublicKey> {
        let voters = self.voters_at(self.next_turn().max(self.now));
        voters.iter().filter(|(_, stake)| **stake > 0).map(|(key, _)| *key).collect()
    }

    /// Is it written in this machine's own history who has this turn, if it follows the entry `after`? None if
    /// that entry isn't known.
    fn is_decided_here(&self, after: &Hash, turn: u64) -> Option<bool> {
        if !self.accountant.stakes.is_open() || *after == self.last_id() {
            return Some(true);
        }
        Some(self.shared_with(after)? >= self.accountant.stakes.turns_before(turn))
    }

    /// For how many turns its history goes together with the one that ends with `after`.
    fn shared_with(&self, after: &Hash) -> Option<u64> {
        let mut id = *after;
        loop {
            let next = self.branches.next_turn(&id)?;
            // Every turn is one entry, and there are two before the first.
            if self.history.get(next as usize + 1).map_or(false, |entry| entry.id == id) {
                return Some(next);
            }
            id = self.branches.turn(&id)?.after;
        }
    }

    /// Does the history that ends with `after` leave this one before the last turn that is certain? Then
    /// nothing that follows it can ever count.
    fn leaves_what_is_certain(&self, after: &Hash) -> bool {
        let shared = self.shared_with(after).unwrap_or(0);
        self.certain.as_ref().map_or(false, |certain| {
            let is_here = self.history.get(certain.slot.saturating_add(1) as usize)
                .map_or(false, |entry| entry.id == certain.id);
            is_here && shared < certain.slot
        })
    }

    /// Is this piece worth finding out whose turn it was? For most the answer is there at once. For some
    /// it takes a pass through the whole ledger, and those have to be signed by somebody who ever put
    /// up a stake. That is much quicker to see. None of them gets this work done more than a few times in a turn.
    fn is_worth_a_look(&mut self, piece: &TurnPiece, now: u64) -> bool {
        match self.is_decided_here(&piece.after, piece.number) {
            Some(false) => {}
            Some(true) => return true,
            None => return false,
        }
        if self.leaves_what_is_certain(&piece.after) {
            return false;
        }
        let signer = {
            let signatures = &mut self.signatures;
            let mut possible = self.stakes.keys().chain(self.branches.stakers());
            possible.find(|key| piece.verify_with(key, signatures)).cloned()
        };
        let signer = match signer {
            Some(signer) => signer,
            None => {
                self.found(Finding::NotSigned { turn: piece.number });
                return false;
            }
        };
        let needed = self.accountant.stakes.turns_before(piece.number);
        let last = match self.branches.last_before(&piece.after, needed) {
            Some(last) => last,
            None => return false,
        };
        if self.elsewhere.iter().any(|(key, _)| *key == (last, needed)) {
            return true;
        }
        if self.looked_in != now {
            self.looked_in = now;
            self.looks.clear();
        }
        let looks = self.looks.entry(signer).or_insert(0);
        *looks += 1;
        *looks <= MAX_LOOKS_EACH
    }

    /// Who has this turn if it follows the entry `after`? None if that isn't known, or if somebody on
    /// that branch spent money that they don't have.
    fn leader_after(&mut self, after: &Hash, turn: u64) -> Option<PublicKey> {
        if self.is_decided_here(after, turn)? {
            return Some(self.leader(turn));
        }
        // It isn't, so work it out from that branch. This takes long, but it happens rarely.
        let needed = self.accountant.stakes.turns_before(turn);
        let key = (self.branches.last_before(after, needed)?, needed);
        if let Some((_, voters)) = self.elsewhere.iter().find(|(known, _)| *known == key) {
            return voters.as_ref().map(|voters| self.draw(voters, turn));
        }
        let mut history = self.branches.history(after)?;
        history.truncate(needed as usize + 2);
        self.sides_worked_out += 1;
        let stakes = self.accountant.stakes_after(&history);
        let voters = stakes.map(|stakes| stakes.voters_at(turn).clone());
        let leader = voters.as_ref().map(|voters| self.draw(voters, turn));
        if self.elsewhere.len() >= MAX_ELSEWHERE {
            self.elsewhere.pop_front();
        }
        self.elsewhere.push_back((key, voters));
        leader
    }

    /// The furthest history that more than two thirds of the stake voted for, as far as this
    /// machine has heard. Until it is `certain`, it can still be undone.
    pub fn decided(&self) -> Option<&SignedVote> {
        self.decided.as_ref()
    }

    /// The furthest history that more than two thirds of the stake pledged. This stays, as long as
    /// less than a third lies.
    pub fn certain(&self) -> Option<&SignedVote> {
        self.certain.as_ref()
    }

    /// Proof against each machine that told two stories, as far as this one knows.
    pub fn caught(&self) -> Vec<&TwoStories> {
        self.caught.values().map(|(stories, _)| stories).collect()
    }

    /// Remember who told two stories. It has to be proven, and about a machine that counts here.
    /// One proof for each is enough.
    fn catch(&mut self, stories: TwoStories) {
        let liar = stories.liar();
        let is_leader = match stories {
            // If it isn't known yet who had that turn, somebody will say this again.
            TwoStories::Turns { ref turns, .. } => {
                !self.is_turn_too_far(turns[0].number) && self.leader(turns[0].number) == liar
            }
            TwoStories::Votes(ref votes) | TwoStories::Pledges(ref votes) => has_stake(
                &self.voters_for(votes[0].slot),
                &liar,
            ),
        };
        if is_leader && !self.caught.contains_key(&liar) && stories.verify() {
            self.caught.insert(liar, (stories, 0));
            self.save_settled();
        }
    }

    /// Have it written down who told two stories, so that they lose their stake. Whoever shows it first
    /// gets the reward. If the turn that has it gets lost, it is still to do, so try again.
    fn say_caught(&mut self, now: u64) -> Vec<Message> {
        if self.said_caught.map_or(false, |turn| now < turn + SAY_HERE_AGAIN) {
            return vec![];
        }
        let by = self.keypair.pubkey();
        let stakes = &self.accountant.stakes;
        let known = self.caught.iter().filter(|(liar, _)| **liar != by && stakes.can_punish(*liar));
        let events: Vec<Event> = known
            .map(|(_, (stories, _))| Event::Caught { stories: stories.clone(), by })
            .collect();
        if events.is_empty() {
            return vec![];
        }
        self.said_caught = Some(now);
        self.submit_all(events)
    }

    /// Pass on what was caught. A message can get lost, so do it a few times. Somebody may be off
    /// all that time, so do it again later, and each time wait twice as long.
    fn tell_on(&mut self) -> Vec<Message> {
        let mut messages = vec![];
        for (stories, turns) in self.caught.values_mut() {
            if *turns < MAX_REPEATS || turns.is_power_of_two() {
                messages.push(Message::Caught(stories.clone()));
            }
            *turns += 1;
        }
        messages
    }

    /// What the others voted for last, as far as this machine heard, and what decided and proved
    /// things. Only the one that has the turn says so, because it is the same news from everyone.
    fn pass_on_votes(&self, now: u64) -> Vec<Message> {
        let me = self.keypair.pubkey();
        if self.leader(now) != me {
            return vec![];
        }
        // Somebody may have voted and gone off, and only a few heard it. As long as nothing later is settled,
        // that vote still counts. If the others never hear it, they count differently, and each side can be
        // sure forever that it has more votes than the other.
        let decided = self.decided.as_ref().map_or(0, |decided| decided.slot);
        let votes = self.newest_votes.values();
        let votes = votes.filter(|vote| vote.slot + RECENT_TURNS >= now || vote.slot > decided);
        // Many of these are the newest ones too.
        let deciding = self.deciding_votes.iter();
        let deciding = deciding.filter(|vote| self.newest_votes.get(&vote.voter) != Some(*vote));
        let votes = votes.chain(deciding).filter(|vote| vote.voter != me);
        // The vote of someone who is enough alone can be among these, and that isn't a pledge.
        let pledges = self.proving.iter().chain(&self.pledges).filter(|pledge| {
            pledge.voter != me && !is_enough_alone(&pledge.voter, &self.voters_for(pledge.slot))
        });
        votes.cloned().map(Message::Vote).chain(pledges.cloned().map(Message::Pledge)).collect()
    }

    /// Hand in a payment or anything else to be written down. The others need it too, since
    /// any of them may have the next turn. None if it isn't valid or there is no room.
    pub fn submit(&mut self, event: Event) -> Option<Message> {
        self.submit_all(vec![event]).pop()
    }

    /// The same for many at once, which is faster. Returns the ones that were valid, to send to
    /// the others. If there isn't room for all of them, some are left out. See `Waiting`.
    pub fn submit_all(&mut self, events: Vec<Event>) -> Vec<Message> {
        if self.too_old().is_some() {
            return vec![];
        }
        let mut events = self.keep_good(events);
        for event in &events {
            // If it is in line already, it came from somebody else, who looks after it.
            if self.wait(event.clone()) {
                self.handed.push_back(Handed { event: event.clone(), said: self.now, repeats: 0 });
            }
        }
        if self.make_room() {
            events.retain(|event| self.waiting.contains(event));
        }
        let messages = events.into_iter().map(Message::Event).collect();
        if self.handed.len() > MAX_WAITING {
            let waiting = &self.waiting;
            self.handed.retain(|handed| waiting.contains(&handed.event));
        }
        messages
    }

    /// Why it would do nothing with this event now, in plain words. This looks at no signatures and no proofs, so it costs
    /// next to nothing. None if it could be written down, as far as that can be seen here.
    pub fn refusal(&self, event: &Event, now: u64) -> Option<&'static str> {
        if self.too_old().is_some() {
            return Some("this machine doesn't know the newest rules, so it takes nothing in");
        }
        if !self.rules.allows(event, now) {
            return Some("this was signed for another network, or too long ago. sign it again");
        }
        if !fits_in_a_turn(event) {
            return Some("this is too big to be written down");
        }
        match self.accountant.backing(event) {
            None => Some("this was written down already, or it can't be as things are now"),
            // Nobody looked at its proofs yet, so it always seems to be missing something. See `ring_members`.
            Some(_) if is_ring_payment(event) => None,
            Some(ref backing) if !backing.is_enough() => Some("whoever signed this doesn't have enough for it and the fee"),
            Some(_) => None,
        }
    }

    /// The coins that this payment hides among, for whoever wants to check that one of them was really used. None if one of them
    /// isn't in the ledger.
    pub(crate) fn ring_members(&self, payment: &RingPayment) -> Option<Vec<Vec<Member>>> {
        self.accountant.hidden_coins.ring_members(payment)
    }

    /// Why it would do nothing with this wish. `gift` is how much everybody gets here.
    pub fn refusal_of_wish(&self, wish: &Wish, gift: u64, now: u64) -> Option<&'static str> {
        if self.too_old().is_some() {
            return Some("this machine doesn't know the newest rules, so it takes nothing in");
        }
        if wish.tokens != gift {
            return Some("everybody gets the same here, and this asks for something else. /turn says how much it is");
        }
        if wish.work() < LEAST_WORK {
            return Some("there isn't enough work in this wish. go on trying numbers");
        }
        let is_good = self.rules.stamps.as_ref().map_or(false, |stamps| wish.is_good(stamps, now));
        if is_good { None } else { Some("this wish is for another network, or too old, or not for a real coin. make a new one") }
    }

    /// The turns after the first `known` ones that nothing can undo any more, the oldest first and up to so many of them. None
    /// if this machine doesn't have the newest ones itself.
    pub fn settled_after(&self, known: u64, most: usize) -> Option<&[Entry]> {
        let later = self.certain_history()?.get(2 + known as usize..)?;
        Some(&later[..later.len().min(most)])
    }

    /// Hand in something without everybody hearing where it came from. `is_first` is for what a
    /// wallet hands in, and not another machine. A `Message::Quiet` that this returns is for one
    /// other machine, and that should be the same one for a while. Everything else is for all.
    pub fn hand_on(&mut self, event: Event, is_first: bool, now: u64) -> Vec<Message> {
        self.now = now;
        // If everyone has it, or it can't happen any more, there is nothing to do.
        if self.too_old().is_some() || self.waiting.contains(&event) || self.accountant.backing(&event).is_none() {
            return vec![];
        }
        let event = match self.keep_good(vec![event]).pop() {
            Some(event) => event,
            None => return vec![],
        };
        if self.is_aloud && is_first {
            return self.do_next(event, Next::TellEveryone);
        }
        let next = self.quiet.hear(&event, is_first, now);
        self.do_next(event, next)
    }

    fn do_next(&mut self, event: Event, next: Next) -> Vec<Message> {
        match next {
            Next::PassOn => vec![Message::Quiet(event)],
            Next::TellEveryone => self.submit(event).into_iter().collect(),
            Next::Nothing => vec![],
        }
    }

    /// Hand out the hidden money of this key from now on: `tokens` to one person, and then to nobody else for
    /// `every` turns. See `tap`. The machine should have a stake. Otherwise not everyone knows it, and it
    /// may not hear every wish. False if this network has no stamps, because then a wish never runs out.
    pub fn open_tap(&mut self, keypair: &KeyPair, tokens: u64, every: u64) -> bool {
        let stamps = self.rules.stamps.clone();
        let opening = &self.history[..2];
        self.tap = stamps.and_then(|stamps| Tap::new(keypair, opening, stamps, tokens, every));
        self.tap.is_some()
    }

    /// What hides the open money of the tap, see `Tap::fill`. Nothing if there is none, or if this machine
    /// doesn't have the newest turns. It has to be handed in, and it can get lost, so ask again after a while.
    pub fn fill_tap(&self, keypair: &KeyPair, now: u64) -> Vec<Event> {
        let open = self.balance(&keypair.pubkey()).max(0) as u64;
        let tap = self.tap.as_ref().filter(|_| !self.is_behind(now));
        tap.map_or(vec![], |tap| tap.fill(keypair, open, now))
    }

    pub fn tap(&self) -> Option<&Tap> {
        self.tap.as_ref()
    }

    /// The same as `hand_on` for a wish. Only one with work in it gets anywhere.
    pub fn pass_wish(&mut self, wish: Wish, is_first: bool, now: u64) -> Vec<Message> {
        self.now = now;
        if self.too_old().is_some() || self.wishes.contains_key(&wish.seal()) || !self.is_good_wish(&wish) {
            return vec![];
        }
        let next = if self.is_aloud && is_first {
            Next::TellEveryone
        } else {
            self.quiet_wishes.hear(&wish, is_first, now)
        };
        self.do_next_wish(wish, next)
    }

    fn do_next_wish(&mut self, wish: Wish, next: Next) -> Vec<Message> {
        match next {
            Next::PassOn => vec![Message::QuietWish(wish)],
            Next::TellEveryone => {
                self.hear_wish(wish.clone());
                vec![Message::Wish(wish)]
            }
            Next::Nothing => vec![],
        }
    }

    fn is_good_wish(&self, wish: &Wish) -> bool {
        self.rules.stamps.as_ref().map_or(false, |stamps| wish.is_good(stamps, self.now))
    }

    /// Everyone knows this wish now.
    fn hear_wish(&mut self, wish: Wish) {
        let seal = wish.seal();
        self.quiet_wishes.forget(&seal);
        if self.wishes.contains_key(&seal) || !self.is_good_wish(&wish) {
            return;
        }
        let last = self.rules.stamps.as_ref().map_or(0, |stamps| stamps.last_turn(&wish.last_id));
        self.wishes.insert(seal, (last, wish.work(), wish.clone()));
        if self.wishes.len() > MAX_WISHES {
            // Whoever sends many hasn't worked much for each.
            let least = self.wishes.iter().min_by_key(|(_, (_, work, _))| *work);
            let least = least.map(|(seal, _)| seal.clone());
            least.map(|seal| self.wishes.remove(&seal));
        }
        let now = self.now;
        self.tap.as_mut().map(|tap| tap.hear(wish, now));
    }

    /// Say the wishes again that aren't granted. Whoever hands out the money may have been off when everyone
    /// heard them, or cut off, and has forgotten all of them after a restart. Every machine that heard a wish
    /// does this in the same way, so it says nothing about where one came from.
    fn wish_again(&self, now: u64) -> Vec<Message> {
        // Each has another turn for it.
        let own = self.keypair.pubkey()[0] as u64;
        if (now + own) % WISH_AGAIN != 0 {
            return vec![];
        }
        let mut coins = HashSet::new();
        let mut wishes: Vec<_> = self.wishes.values().collect();
        wishes.sort_by_key(|(_, work, _)| Reverse(*work));
        wishes.into_iter()
            .filter(|(_, _, wish)| wish.commitment().map_or(false, |coin| {
                !self.accountant.hidden_coins.contains(&coin) && coins.insert(coin.0)
            }))
            .take(MAX_WISHES_AGAIN)
            .map(|(_, _, wish)| Message::Wish(wish.clone()))
            .collect()
    }

    /// The part of its history that nothing can undo any more.
    fn certain_history(&self) -> Option<&[Entry]> {
        let certain = self.certain.as_ref()?;
        // A vote's slot is one more than the number of its turn, and there are two entries before the first.
        let history = self.history.get(..2 + certain.slot as usize)?;
        Some(history).filter(|history| history.last().map(|entry| entry.id) == Some(certain.id))
    }

    /// Hand out test money, if it is time for that. A gift travels quietly like any payment. If everyone heard
    /// it from here first, they would know that it is one.
    fn give(&mut self, now: u64) -> Vec<Message> {
        let mut tap = match self.tap.take() {
            Some(tap) => tap,
            None => return vec![],
        };
        if let Some(history) = self.certain_history() {
            tap.read(history);
        }
        // Without the newest turns it doesn't know which of its coins are gone.
        if !self.is_behind(now) {
            tap.give(now);
        }
        // This does nothing for the ones that are on their way.
        let gifts = tap.under_way().to_vec();
        self.tap = Some(tap);
        gifts.into_iter().flat_map(|gift| self.hand_on(gift, true, now)).collect()
    }

    /// Put an event in line. False if it was there already.
    fn wait(&mut self, event: Event) -> bool {
        self.quiet.forget(&event.seal());
        let before = self.waiting.len();
        self.waiting.push(event);
        self.waiting.len() > before
    }

    /// If the line is too long, send some away. False if it isn't.
    fn make_room(&mut self) -> bool {
        if self.waiting.len() <= MAX_WAITING {
            return false;
        }
        let accountant = &self.accountant;
        self.waiting.make_room(ROOM_TO_WAIT, MAX_UNSURE, |event| accountant.backing(event));
        true
    }

    /// The events that are valid. Only those get in line, or anyone could sign for somebody else
    /// and use up their room. So a full line is no reason to skip the check.
    fn keep_good(&mut self, mut events: Vec<Event>) -> Vec<Event> {
        // Nobody could write these down now, and this costs nothing to see.
        events.retain(|event| self.rules.allows(event, self.now) && fits_in_a_turn(event));
        let before = self.meter.switch(Some(Work::Checking));
        let all: Vec<&Event> = events.iter().collect();
        let answers = Self::are_good(self.old_way, &mut self.checked, &all);
        self.meter.switch(before);
        let good = events.into_iter().zip(answers).filter(|(_, is_good)| *is_good);
        let events: Vec<Event> = good.map(|(event, _)| event).collect();
        // Whoever signed for coins that aren't here can't be checked yet. That is no reason to
        // refuse a payment, because they may be on their way.
        self.check_rings(&events.iter().collect::<Vec<_>>());
        events
    }

    /// Say it again if an event got lost on its way to the others. A machine can tell: somebody
    /// else had room to spare in a turn, and still left it out. Without this, it waits until this
    /// machine has a turn. Solana hands payments to whoever leads next for the same reason, and
    /// also tries again, as far as I know.
    fn say_again(&mut self, now: u64) -> Vec<Message> {
        let had_room = match self.had_room.take() {
            Some(turn) => turn,
            None => return vec![],
        };
        let waiting = &self.waiting;
        self.handed.retain(|handed| {
            handed.repeats < MAX_REPEATS && waiting.contains(&handed.event)
        });
        // Something said in the turn just before may still have been on its way.
        let lost = self.handed.iter_mut().filter(|handed| handed.said + 1 < had_room);
        let lost = lost.take(MAX_SAID_AGAIN).map(|handed| {
            handed.said = now;
            handed.repeats += 1;
            Message::Event(handed.event.clone())
        });
        let mut lost: Vec<Message> = lost.collect();
        lost.extend(self.say_overheard(had_room, now));
        lost
    }

    /// Whoever told everyone about a payment looks after it. But that machine can be killed right then. If the
    /// network was cut in two, maybe only those have the payment who never get a turn. So everyone who has it says it
    /// again after a while. When that is comes from chance, and in the same way for all of them, so it says
    /// nothing about whose wallet it came from. What nobody could pay now stays where it is.
    fn say_overheard(&mut self, had_room: u64, now: u64) -> Vec<Message> {
        let (waiting, rules, accountant) = (&self.waiting, &self.rules, &self.accountant);
        self.overheard.retain(|other| {
            other.repeats < MAX_REPEATS && rules.allows(&other.event, now) && waiting.contains(&other.event)
        });
        let due = self.overheard.iter_mut().filter(|other| other.said < had_room);
        let due = due.filter(|other| accountant.backing(&other.event).map_or(false, |backing| backing.is_enough()));
        due.take(MAX_SAID_AGAIN).map(|other| {
            other.repeats += 1;
            other.said = now + long_wait(other.repeats);
            Message::Event(other.event.clone())
        }).collect()
    }

    /// Have its last vote written down, if nobody did that in this period yet. It earns something for
    /// that, see `stake_book`. The vote may be for a turn that the others don't follow, or get lost, so
    /// try again after a while.
    fn say_here(&mut self, now: u64) -> Option<Message> {
        if self.said_here.map_or(false, |turn| now < turn + SAY_HERE_AGAIN) {
            return None;
        }
        let vote = self.newest_votes.get(&self.keypair.pubkey())?;
        if !self.accountant.stakes.is_news(vote) {
            return None;
        }
        let event = Event::Here(vote.clone());
        self.said_here = Some(now);
        self.submit(event)
    }

    /// Have it written down which rules this machine knows, if the ledger says something else. It can get lost
    /// too, so try again after a while.
    fn say_ready(&mut self, now: u64) -> Option<Message> {
        let me = self.keypair.pubkey();
        let is_known = self.accountant.stakes.version_of(&me) == self.version;
        if is_known || self.said_ready.map_or(false, |turn| now < turn + SAY_HERE_AGAIN) {
            return None;
        }
        let last_id = match self.rules.stamps {
            Some(ref stamps) => stamps.make(now),
            None => *self.tower.start_hash(),
        };
        let ready = Ready::new(&self.keypair, self.version, last_id);
        if !self.accountant.stakes.can_say(&ready) {
            return None;
        }
        self.said_ready = Some(now);
        self.submit(Event::Ready(ready))
    }

    /// Call this once in every turn. If it is this machine's own, it writes it. A `Message::Quiet`
    /// in here is one that got lost on its way, so give it to another machine than the last time.
    pub fn take_turn(&mut self, now: u64) -> Vec<Message> {
        self.now = now;
        if self.too_old().is_some() {
            return vec![];
        }
        // Something may have come in before its time, by this machine's clock.
        let mut messages = self.add_turns(now);
        messages.extend(self.say_again(now));
        for (event, next) in self.quiet.overdue(now) {
            messages.extend(self.do_next(event, next));
        }
        for (wish, next) in self.quiet_wishes.overdue(now) {
            messages.extend(self.do_next_wish(wish, next));
        }
        self.wishes.retain(|_, (last, ..)| *last >= now);
        messages.extend(self.wish_again(now));
        messages.extend(self.give(now));
        messages.extend(self.tell_on());
        messages.extend(self.heard.drain(..).map(Message::Piece));
        let me = self.keypair.pubkey();
        // If it had nothing new to vote for, its last vote may be one that got lost.
        if let Some(vote) = self.newest_votes.get(&me).filter(|vote| vote.slot < now) {
            messages.push(Message::Vote(vote.clone()));
        }
        messages.extend(self.pledge.clone().map(Message::Pledge));
        messages.extend(self.pass_on_votes(now));
        messages.extend(self.say_here(now));
        messages.extend(self.say_ready(now));
        messages.extend(self.say_caught(now));
        self.asks = 0;
        messages.extend(self.ask(now));
        let is_written = self.last_written.map_or(false, |turn| now <= turn);
        if is_written || self.next_turn() > now || self.leader(now) != me || self.is_behind(now) {
            return messages;
        }
        self.last_written = Some(now);
        let before = self.meter.switch(Some(Work::Moving));
        // The turns that nobody took come first. They can change the price.
        let missed = self.rules.missed(&self.history, now).expect("this turn isn't over");
        missed.iter().for_each(|entry| self.accountant.end_turn(entry));
        // If everyone was off for long, this may be the first turn of new rules.
        self.stopped = self.unknown_at(now);
        if self.stopped.is_some() {
            self.accountant.start_again(&self.history);
            self.meter.switch(before);
            return vec![];
        }
        let events = self.choose_events();
        self.meter.switch(Some(Work::Hashing));
        let turn = self.rules
            .write_after(&self.history, missed, &self.keypair, now, events)
            .expect("it is this machine's turn");
        turn.entries.last().into_iter().for_each(|entry| self.accountant.end_turn(entry));
        self.meter.switch(Some(Work::Pieces));
        let pieces = turn.cut(&self.keypair).expect("a turn is small enough to cut");
        self.meter.switch(before);
        let id = pieces[0].id;
        let said: Vec<Message> = pieces.iter().cloned().map(Message::Piece).collect();
        // The others may send some of these back. Without this, it would put its own turn together
        // again and check it, and that takes as long as writing it.
        if !self.old_way {
            let first = &pieces[0];
            self.finished.insert((now, first.after, first.id, first.piece.root()));
        }
        self.keep_turn(turn.clone(), pieces);
        self.append(turn);
        // Nobody hears of the turn before this is over. So the promise to write no other one can
        // go to the disk together with the vote. It only has to go alone if there is no vote.
        let vote = self.vote();
        let promises = self.promised();
        if vote.is_none() && !self.promise(&promises) {
            // Then it never wrote it. Otherwise somebody who asks could still get to see it.
            self.branches.remove(&id);
            self.go_to_best();
            return messages;
        }
        messages.extend(said);
        messages.extend(vote);
        messages.extend(self.make_pledge());
        messages
    }

    pub fn receive(&mut self, message: Message, now: u64) -> Vec<Message> {
        self.now = now;
        // Whoever asks it something would get an old history as if it was the newest.
        if self.too_old().is_some() {
            return vec![];
        }
        match message {
            // Whoever it was handed to sent it to everyone, so there is no need to pass it on.
            Message::Event(event) => self.receive(Message::Events(vec![event]), now),
            Message::Quiet(event) => self.hand_on(event, false, now),
            Message::QuietWish(wish) => self.pass_wish(wish, false, now),
            Message::Wish(wish) => {
                self.hear_wish(wish);
                vec![]
            }
            Message::Events(events) => {
                for event in self.keep_good(events) {
                    if self.wait(event.clone()) && self.overheard.len() < MAX_WAITING {
                        self.overheard.push_back(Handed { event, said: now + long_wait(0), repeats: 0 });
                    }
                }
                self.make_room();
                vec![]
            }
            Message::Vote(vote) => {
                // Its own history shows how much time went by too, even if its clock is behind.
                if vote.slot > now.max(self.next_turn()).saturating_add(VOTES_AHEAD) {
                    return vec![];
                }
                self.count_vote(vote);
                self.follow()
            }
            Message::Piece(piece) => {
                let before = self.meter.switch(Some(Work::Pieces));
                let is_new = self.keep_piece(piece, now);
                self.meter.switch(before);
                if is_new {
                    self.add_turns(now)
                } else {
                    vec![]
                }
            }
            Message::Caught(stories) => {
                self.catch(stories);
                // Its vote may have been what kept this machine on another side.
                self.follow()
            }
            Message::Pledge(pledge) => {
                self.add_pledge(pledge);
                vec![]
            }
            Message::Ask(known) => self.answer(&known),
            Message::Answered(last) => {
                // A part of it may be lost. But if it brought anything, or got further than the last one, go on from
                // there. If not, wait for the next turn, and then somebody else is asked.
                let is_further = self.branches.contains(&last) && self.reached != Some(last);
                if is_further {
                    self.reached = Some(last);
                }
                if is_further || self.branches.ends(MAX_ENDS) != self.asked_from {
                    // By now the newest votes may all be for the turn that is running. If it only looked at the ones
                    // before that, it would think that nothing is missing, and stop halfway.
                    self.ask(now + 1).into_iter().collect()
                } else {
                    vec![]
                }
            }
            Message::Find(seal) => self.find(&seal).map(Message::Found).into_iter().collect(),
            Message::Balance(owner) => {
                let statement = self.statement(&owner).map(Message::Statement);
                statement.into_iter().collect()
            }
            Message::Holding(holding) => {
                let statement = self.holding(&holding).map(Message::Statement);
                statement.into_iter().collect()
            }
            Message::Read(end) => self.page(end).map(Message::Page).into_iter().collect(),
            // These are for visitors. A machine has its own copy of the ledger.
            Message::Found(_) | Message::Statement(_) | Message::Page(_) => vec![],
            // And these are for the `node`, which knows the addresses.
            Message::Knock(..) | Message::Token(_) | Message::Welcome(_) => vec![],
            Message::Seen(_) => vec![],
            Message::Invite(_) | Message::Paper(_) => vec![],
        }
    }

    /// Proof that this event is in the history that is certain. None if it isn't there.
    pub fn find(&self, seal: &[u8]) -> Option<Proof> {
        let certain = self.certain.as_ref()?;
        // The pledges may be for a turn that hasn't come in here yet.
        let end = self.history.iter().rposition(|entry| entry.id == certain.id)?;
        let entries = &self.history[..end + 1];
        let mut events = entries.iter().flat_map(|entry| &entry.events);
        let event = events.find(|event| event.seal() == seal)?;
        Some(Proof {
            receipt: Receipt::new(entries, event)?,
            votes: self.proving.clone(),
        })
    }

    /// Proof of what someone had at the end of the history that is certain. None if this
    /// machine went past that point without stopping. The next one isn't far away.
    pub fn statement(&self, owner: &PublicKey) -> Option<Statement> {
        self.prove_in(&self.certain_trees()?.balances, owner)
    }

    /// The same for someone's own coins, for the money in a program, or for what it remembers.
    pub fn holding(&self, holding: &Holding) -> Option<Statement> {
        self.prove_in(&self.certain_trees()?.holdings, &holding.key())
    }

    /// What it takes to prove what anybody has now. None if it went past that point without stopping, as in `statement`.
    pub fn sure(&self) -> Option<Sure> {
        let (certain, trees) = (self.certain.as_ref()?, self.certain_trees()?);
        let (balances, holdings) = (trees.balances.clone(), trees.holdings.clone());
        Some(Sure { turns: certain.slot, votes: self.proving.clone(), balances, holdings })
    }

    fn certain_trees(&self) -> Option<&Trees> {
        let certain = self.certain.as_ref()?;
        self.trees.iter().find(|trees| trees.id == certain.id)
    }

    fn prove_in(&self, tree: &BalanceTree, key: &PublicKey) -> Option<Statement> {
        let (account, path) = tree.prove(key);
        Some(Statement {
            account,
            path,
            votes: self.proving.clone(),
        })
    }

    /// Some turns of the history that is certain, up to the entry `end`, or up to the newest
    /// one. None if that isn't here, or if there are no turns before it.
    pub fn page(&self, end: Option<Hash>) -> Option<Page> {
        let certain = self.certain.as_ref()?;
        let newest = self.history.iter().rposition(|entry| entry.id == certain.id)?;
        let end = match end {
            Some(id) => self.history[..newest + 1].iter().rposition(|entry| entry.id == id)?,
            None => newest,
        };
        let opening = self.branches.opening().len();
        let (mut start, mut bytes, mut silent) = (end + 1, 0, 0);
        while start > opening {
            let entry = &self.history[start - 1];
            if entry.is_silent(&self.history[start - 2].id) {
                silent += 1;
            } else {
                bytes += packed::size(entry);
            }
            if (bytes > MAX_PAGE_BYTES || silent > MAX_SILENT) && start <= end {
                break;
            }
            start -= 1;
        }
        if start > end {
            return None;
        }
        Some(Page {
            after: self.history[start - 1].id,
            entries: self.history[start..end + 1].to_vec(),
            votes: if end == newest { self.proving.clone() } else { vec![] },
        })
    }

    /// The votes for turns that are over, but that never came in here.
    fn missed_votes(&self, now: u64) -> impl Iterator<Item = &SignedVote> {
        // A vote's slot is one more than the number of the turn it is for.
        let votes = self.newest_votes.values().filter(move |vote| vote.slot <= now);
        votes.filter(move |vote| !self.branches.contains(&vote.id))
    }

    /// Has more than a third of the stake voted for something that isn't here? Then at least
    /// one honest machine has it, and a turn written now would leave it out. Old votes don't
    /// count, or everyone could wait forever for a turn that is gone. If the vote is its own, it
    /// had the turn itself before it stopped. And it is always behind if it doesn't have what was
    /// decided, no matter how long everyone was off.
    fn is_behind(&self, now: u64) -> bool {
        if self.decided.as_ref().map_or(false, |vote| !self.branches.has_entry(&vote.id)) {
            return true;
        }
        let recent = self.missed_votes(now).filter(|vote| vote.slot + RECENT_TURNS >= now);
        let recent: Vec<&PublicKey> = recent.map(|vote| &vote.voter).collect();
        let voters = self.voters_at(now);
        let stake = |voter: &&PublicKey| voters.get(*voter).map_or(0, |stake| *stake as u128);
        let missed: u128 = recent.iter().map(stake).sum();
        missed * 3 > total(&voters) || recent.contains(&&self.keypair.pubkey())
    }

    /// If something is missing, say what is here. That is where each branch ends, because it may have got
    /// somewhere on one that it doesn't follow yet. Then come turns of this history, each time twice as far back.
    /// Votes that say more than `now` turns are over don't count.
    fn ask(&mut self, now: u64) -> Option<Message> {
        // Those who vote now may all have come after what is here.
        let is_far_behind = self.heard_ahead.map_or(false, |slot| self.is_too_far(slot));
        if self.asks >= MAX_ASKS || (self.missed_votes(now).next().is_none() && !is_far_behind) {
            return None;
        }
        self.asks += 1;
        let path = self.branches.path(&self.last_id()).expect("its own history is known");
        self.asked_from = self.branches.ends(MAX_ENDS);
        let mut known = self.asked_from.clone();
        known.extend(self.reached.filter(|id| self.branches.contains(id)));
        let mut back = 1;
        while back <= path.len() {
            known.push(path[path.len() - back].0);
            back *= 2;
        }
        Some(Message::Ask(known))
    }

    /// The turns of this machine's history that follow the last one that both have. If they
    /// have none in common, start after the opening. The one who asked checks it all again.
    fn answer(&self, known: &[Hash]) -> Vec<Message> {
        let known: HashSet<&Hash> = known.iter().collect();
        let path = self.branches.path(&self.last_id()).expect("its own history is known");
        let shared = path.iter().rposition(|(id, _)| known.contains(id));
        // Whoever asks was away, and may not have been there when somebody was caught.
        let caught = self.caught.values();
        let caught: Vec<_> = caught.map(|(stories, _)| Message::Caught(stories.clone())).collect();
        let mut messages = vec![];
        let mut last = None;
        for (id, _) in &path[shared.map_or(0, |index| index + 1)..] {
            if messages.len() >= MAX_ANSWER_PIECES {
                break;
            }
            messages.extend(self.kept[id].iter().cloned().map(Message::Piece));
            last = Some(*id);
        }
        messages.extend(caught);
        messages.extend(last.map(Message::Answered));
        messages
    }

    /// Keep a turn that was checked, and its pieces for anyone who asks.
    fn keep_turn(&mut self, turn: Turn, pieces: Vec<TurnPiece>) {
        let id = turn.entries.last().expect("a checked turn has an entry").id;
        let is_new = !self.branches.contains(&id);
        if let Some(ledger) = self.ledger.as_mut().filter(|_| is_new) {
            let before = self.meter.switch(Some(Work::Saving));
            let cut = &pieces[0].piece;
            let saved = SavedTurn { turn: turn.clone(), needed: cut.needed, cut_sig: cut.sig };
            // From then on, `is_saved` is false.
            if let Err(err) = ledger.add(&saved) {
                warn!("could not write turn {} to the ledger: {}", turn.number, err);
            }
            self.meter.switch(before);
        }
        // It has all pieces of its own turns, and some of those may come back to it later.
        let kept = self.kept.entry(id).or_insert_with(Vec::new);
        if pieces.len() > kept.len() {
            *kept = pieces;
        }
        self.branches.add(turn);
    }

    fn next_turn(&self) -> u64 {
        TurnRules::next_turn(&self.history).expect("a machine starts with an opening")
    }

    /// Carry out the waiting events, first come first served, until the turn is full. The ones
    /// that aren't possible are dropped, but the next leader may still have them. They take up no
    /// room in the turn, or a crowd without money could make it come out empty.
    fn choose_events(&mut self) -> Vec<Event> {
        let (mut chosen, mut packed, mut bytes) = (vec![], Packed::default(), 0);
        let mut refused = HashSet::new();
        while let Some(event) = self.waiting.first() {
            let size = if self.old_way {
                serialized_size(event).unwrap() as usize
            } else {
                packed.push(event)
            };
            // One from a turn that it left can be too long for any turn.
            let is_possible = self.rules.allows(event, self.now) && fits_in_a_turn(event);
            if is_possible && bytes + size > MAX_TURN_BYTES && !chosen.is_empty() {
                break;
            }
            let event = self.waiting.pop().expect("somebody is first in line");
            if !is_possible {
                // It waited for too long, or it is too long. It can never happen.
                if !self.old_way {
                    packed.undo();
                }
                continue;
            }
            if self.accountant.accept_event(&event).is_ok() {
                bytes += size;
                chosen.push(event);
                continue;
            }
            refused.insert(event.seal());
            if !self.old_way {
                packed.undo();
            }
        }
        // A machine that just came back may not know yet where the money is from. So what somebody
        // handed to it gets a few more chances, because maybe nobody else has it.
        let mut again = vec![];
        for handed in &mut self.handed {
            if handed.repeats < MAX_REPEATS && refused.contains(&handed.event.seal()) {
                handed.repeats += 1;
                again.push(handed.event.clone());
            }
        }
        again.into_iter().for_each(|event| self.waiting.push(event));
        chosen
    }

    /// Keep a piece if it is of use. Clocks differ a little, so it may be one turn early.
    fn keep_piece(&mut self, piece: TurnPiece, now: u64) -> bool {
        let key = (piece.number, piece.after, piece.id, piece.piece.root());
        if piece.number > now.saturating_add(1) || self.finished.contains(&key) {
            return false;
        }
        let is_known = self.branches.contains(&piece.after);
        let leader = if is_known {
            if !self.is_worth_a_look(&piece, now) {
                return false;
            }
            self.leader_after(&piece.after, piece.number)
        } else if self.is_turn_too_far(piece.number) {
            // Whoever has this turn depends on turns that aren't here yet. Ask for those first.
            None
        } else {
            Some(self.leader(piece.number))
        };
        let leader = match leader {
            Some(leader) => leader,
            None => return false,
        };
        if self.old_way {
            self.signatures.forget();
        }
        if !piece.verify_with(&leader, &mut self.signatures) {
            // On a branch that isn't here it could be somebody else's turn.
            if is_known || !self.accountant.stakes.is_open() {
                self.found(Finding::NotSigned { turn: piece.number });
            }
            return false;
        }
        let signed = piece.signed();
        // Pass one piece on, or two machines that heard different stories may never find out. An old
        // turn comes from someone who has it already. Solana's machines pass on all pieces, so
        // that the leader doesn't have to reach everyone, and this helps a little with that too.
        let me = self.keypair.pubkey();
        let has_others = self.voters_at(piece.number).keys().any(|other| *other != me && *other != leader);
        let is_new = !self.first_versions.contains_key(&signed.number);
        if is_new && leader != me && has_others && signed.number + RECENT_TURNS >= now {
            self.heard.push(piece.clone());
        }
        let first = self.first_versions.entry(signed.number).or_insert_with(|| signed.clone());
        if !self.caught.contains_key(&leader) {
            if let Some(stories) = TwoStories::from_turns(leader, first, &signed) {
                self.catch(stories);
            }
        }
        if !self.pieces.contains_key(&key) && !self.has_room_for(&key, &leader) {
            return false;
        }
        self.kept_pieces += 1;
        let heap = self.pieces.entry(key).or_insert_with(|| Heap { pieces: vec![], touched: 0 });
        if heap.pieces.iter().any(|other| other.piece.index == piece.piece.index) {
            return false;
        }
        heap.pieces.push(piece);
        heap.touched = self.kept_pieces;
        true
    }

    /// May pieces of one more version of this turn come in? The first few always may. A thief can
    /// use those up, so there is also room for one that somebody else voted for, or that a later
    /// turn follows. Otherwise a machine that heard the wrong versions first could never go on
    /// with the others.
    ///
    /// The thief can sign broken pieces for that one too. Nobody can see which are broken before
    /// there are enough of them, so when it gets too many, the heap where nothing was added for
    /// the longest time goes. Good pieces come in one after the other, so theirs isn't that one.
    fn has_room_for(&mut self, key: &TurnKey, leader: &PublicKey) -> bool {
        let others = self.pieces.keys().chain(&self.finished);
        if others.filter(|other| other.0 == key.0).count() < MAX_VERSIONS {
            return true;
        }
        let mut votes = self.newest_votes.values();
        let is_wanted = votes.any(|vote| vote.id == key.2 && vote.voter != *leader)
            || self.pieces.keys().any(|other| other.1 == key.2 && other.0 > key.0);
        if !is_wanted {
            return false;
        }
        let same = self.pieces.iter().filter(|(other, _)| (other.0, other.2) == (key.0, key.2));
        let mut same: Vec<(u64, TurnKey)> = same.map(|(key, heap)| (heap.touched, *key)).collect();
        if same.len() >= MAX_VERSIONS {
            same.sort_by_key(|(touched, _)| *touched);
            self.pieces.remove(&same[0].1);
        }
        true
    }

    /// Add every turn that is complete and follows one that is known. One can make room for the
    /// next, so go on until there are no more.
    fn add_turns(&mut self, now: u64) -> Vec<Message> {
        let mut messages = vec![];
        loop {
            let before = self.meter.switch(Some(Work::Pieces));
            let complete = self.complete_turn(now);
            self.meter.switch(before);
            let (key, leader, next, turn) = match complete {
                Some(complete) => complete,
                None => return messages,
            };
            let heap = self.pieces.remove(&key).expect("it was made from these");
            self.finished.insert(key);
            let checked = turn.ok_or(None).and_then(|turn| {
                self.check_turn(&leader, next, &turn, now).map_err(Some)?;
                Ok(turn)
            });
            match checked {
                Ok(turn) => {
                    self.keep_turn(turn, heap.pieces);
                    self.load_after(key.2);
                    messages.extend(self.follow());
                }
                Err(why) => {
                    self.found(Finding::BadTurn { turn: key.0, leader, why });
                }
            }
        }
    }

    /// Everything about a turn that can be checked without knowing who has how much. `next` is
    /// the first turn that isn't in the history it follows.
    fn check_turn(&mut self, leader: &PublicKey, next: u64, turn: &Turn, now: u64)
        -> ::std::result::Result<(), TurnError>
    {
        let before = self.meter.switch(Some(Work::Hashing));
        let (checked, meter, old_way) = (&mut self.checked, &mut self.meter, self.old_way);
        let are_good = |events: &[&Event]| {
            let before = meter.switch(Some(Work::Checking));
            let answers = Self::are_good(old_way, checked, events);
            meter.switch(before);
            answers.iter().all(|is_good| *is_good)
        };
        let result = self.rules.check_from(leader, next, &turn.after, turn, now, are_good);
        self.meter.switch(before);
        result
    }

    /// A turn that has enough pieces, its leader, and the first one that the history it follows doesn't have.
    /// None in place of the turn if the pieces are broken.
    fn complete_turn(&mut self, now: u64) -> Option<(TurnKey, PublicKey, u64, Option<Turn>)> {
        let key = {
            let mut enough = self.pieces.iter().filter(|(key, heap)| {
                key.0 <= now && self.branches.contains(&key.1)
                && heap.pieces.len() >= heap.pieces[0].piece.needed as usize
            });
            *enough.next()?.0
        };
        let next = self.branches.next_turn(&key.1)?;
        // The pieces may have come before what they follow, and then it can be another leader.
        let leader = self.leader_after(&key.1, key.0).unwrap_or_default();
        let turn = Turn::rebuild(&self.pieces[&key].pieces, &leader, key.0.saturating_sub(next));
        Some((key, leader, next, turn))
    }

    fn last_id(&self) -> Hash {
        self.history.last().expect("a machine starts with an opening").id
    }

    /// Go to the history with the most votes, and vote for it if it is a different one now.
    fn follow(&mut self) -> Vec<Message> {
        let before = self.last_id();
        let mut left = self.go_to_best();
        if self.last_id() == before {
            return self.make_pledge().into_iter().collect();
        }
        // Tell the others what still has to be written down. They may never have seen it, and
        // it can take long until this machine has a turn.
        left.retain(|event| self.waiting.contains(event));
        let mut messages: Vec<Message> = left.into_iter().map(Message::Event).collect();
        messages.extend(self.vote());
        messages.extend(self.make_pledge());
        messages
    }

    /// Go to the history with the most votes. Returns what was written on the ones that it left.
    ///
    /// Who has how much of a say is written in the history itself. So while nothing is decided, one road can look
    /// better by the stakes on the other, and that one by the stakes on the first. A machine that went by that alone
    /// would jump between them for ever. When it notices, it only leaves a road by the stakes at the turn where they
    /// part, until something is decided. Those are the same on both, and for every machine.
    fn go_to_best(&mut self) -> Vec<Event> {
        let mut left = vec![];
        let mut seen: HashSet<Hash> = Some(self.last_id()).into_iter().collect();
        loop {
            // What has the most votes may go on with rules that it doesn't know.
            if self.stopped.is_some() {
                return left;
            }
            let work = self.meter.switch(Some(Work::Voting));
            // Go on from what was decided. If everyone does, it will soon be certain.
            let decided = self.decided.as_ref().map(|decided| decided.id);
            if let Some(id) = decided.filter(|id| self.branches.contains(id)) {
                self.firm = Some(id);
            }
            // From the opening on, it would take any side road that nobody follows any more, because the votes
            // are for turns that it doesn't have.
            let start = self.firm.filter(|id| self.branches.contains(id));
            let start = start.unwrap_or_else(|| self.branches.root());
            let voters = self.voters_at(self.next_turn());
            let mut best = self.branches.heaviest_after(&start, &self.vote_ids(), &voters);
            let goes_on = |id: &Hash| {
                let path = self.branches.path(id).unwrap_or_default();
                self.last_id() == self.branches.root() || path.iter().any(|(id, _)| *id == self.last_id())
            };
            let is_torn = self.torn_after == Some(start);
            if is_torn && !goes_on(&best) {
                let turn = self.branches.next_turn(&start).unwrap_or(0);
                best = self.branches.heaviest_after(&start, &self.vote_ids(), &self.voters_at(turn));
            }
            drop(voters);
            self.meter.switch(work);
            if best == self.last_id() {
                return left;
            }
            if !seen.insert(best) {
                if is_torn {
                    return left;
                }
                self.torn_after = Some(start);
                seen.clear();
                continue;
            }
            // This can end early, at a turn that isn't allowed. That one is gone afterwards,
            // so there is something else to pick the next time.
            let work = self.meter.switch(Some(Work::Moving));
            left.extend(self.go_to(&best));
            self.meter.switch(work);
        }
    }

    /// Follow the branch that ends with `id`, as far as the balances allow it. Returns what was
    /// written on the branch that it left, if it had to leave one.
    fn go_to(&mut self, id: &Hash) -> Vec<Event> {
        let path = self.branches.path(id).expect("only known branches are picked");
        let start = self.branches.opening().len();
        let here = self.last_id();
        // Only copy the turns that it doesn't have yet.
        let known = path.iter().rposition(|&(id, _)| id == here);
        let ahead = &path[known.map_or(0, |index| index + 1)..];
        let ahead: Vec<(Hash, Turn)> = ahead.iter().map(|&(id, turn)| (id, turn.clone())).collect();
        let mut left = vec![];
        if known.is_none() && self.history.len() > start {
            let new: HashSet<&Hash> = path.iter().map(|(id, _)| id).collect();
            let old = self.branches.path(&here).unwrap_or_default();
            let count = old.iter().filter(|(id, _)| !new.contains(id)).count();
            if count >= MANY_LEFT {
                self.findings.push(Finding::Left { turns: count });
            }
            // It is on another branch, so do everything again from the opening. What was only
            // written on the old branch still has to be written down somewhere.
            let entries = self.history.split_off(start);
            left = entries.into_iter().flat_map(|entry| entry.events).collect();
            self.waiting.push_front(&left);
            self.root = RunningRoot::new(&self.history);
            self.accountant.start_again(&self.history);
        }
        for (here, turn) in ahead {
            if !self.carry_out(&turn) {
                if self.stopped.is_some() {
                    break;
                }
                let leader = self.leader(turn.number);
                self.found(Finding::Impossible { turn: turn.number, leader });
                self.branches.remove(&here);
                break;
            }
            self.append(turn);
            // People can only get a `Statement` for the balances where the history is settled.
            // At the end of the path the vote takes care of that.
            let settled = self.decided.iter().chain(&self.certain);
            if here != *id && settled.into_iter().any(|vote| vote.id == here) {
                self.keep_balances();
            }
        }
        left
    }

    /// Do what is in someone else's turn. If any of it isn't allowed, none of it happened. That is also so if
    /// this machine doesn't know the rules for it, and then it has `stopped`.
    fn carry_out(&mut self, turn: &Turn) -> bool {
        let events: Vec<&Event> = turn.entries.iter().flat_map(|entry| &entry.events).collect();
        self.check_rings(&events);
        let is_done = turn.entries.iter().all(|entry| self.accountant.accept_entry(entry).is_ok());
        // The turns that nobody took come first in here, so this is known even if it was decided in those.
        self.stopped = self.unknown_at(turn.number);
        if is_done && self.stopped.is_none() {
            return true;
        }
        // Part of it may have been carried out, so work out the balances again without it.
        self.accountant.start_again(&self.history);
        false
    }

    /// See who signed the private payments in here, as far as their coins are known.
    fn check_rings(&mut self, events: &[&Event]) {
        if self.old_way {
            return;
        }
        let before = self.meter.switch(Some(Work::Checking));
        self.accountant.check_rings(events);
        self.meter.switch(before);
    }

    /// Put a turn at the end of the history, after its events were carried out.
    fn append(&mut self, turn: Turn) {
        let written = turn.entries.last().map_or(0, packed::size);
        if written + ROOM < MAX_TURN_BYTES && self.leader(turn.number) != self.keypair.pubkey() {
            self.had_room = Some(turn.number);
        }
        for event in turn.entries.iter().flat_map(|entry| &entry.events) {
            self.waiting.remove(&event.seal());
            self.quiet.forget(&event.seal());
        }
        self.root.add(&turn.entries);
        self.history.extend(turn.entries);
    }

    /// Vote for the history as it is now, if the earlier votes allow that.
    fn vote(&mut self) -> Option<Message> {
        let before = self.meter.switch(Some(Work::Balances));
        let roots = self.keep_balances();
        self.meter.switch(before);
        // Without a stake a vote counts for nothing, so there is no use in sending it.
        if !has_stake(&self.voters_at(self.next_turn() - 1), &self.keypair.pubkey()) {
            return None;
        }
        let mut tower = self.tower.clone();
        let root = if self.old_way { history_root(&self.history) } else { self.root.root() };
        let vote =
            SignedVote::new_for_checked(&mut tower, &self.keypair, &self.history, root, roots);
        let vote = vote.ok()?;
        if !self.others_agree(&tower) || !self.keeps_pledge() {
            return None;
        }
        let left = self.last_left();
        let promises = Promises {
            tower: tower.clone(),
            last_vote: Some(vote.clone()),
            left,
            ..self.promised()
        };
        // Whoever counts this vote relies on it that this machine has the turn.
        if !self.is_saved() || !self.promise(&promises) {
            return None;
        }
        self.tower = tower;
        self.left = left;
        self.count_vote(vote.clone());
        Some(Message::Vote(vote))
    }

    /// Remember the amounts as they are now, in case this is what gets decided. Returns the
    /// roots to vote for.
    fn keep_balances(&mut self) -> (Hash, Hash) {
        let id = self.last_id();
        let acc = &mut self.accountant;
        let (balances, holdings) = if self.old_way {
            (BalanceTree::new(&acc.balances), holding::tree(&acc.coins, &acc.programs))
        } else {
            (acc.balances.tree(), acc.holdings())
        };
        let roots = (balances.root(), holdings.root());
        self.trees.retain(|trees| trees.id != id);
        if self.trees.len() >= MAX_TREES {
            self.trees.remove(0);
        }
        self.trees.push(Trees {
            id,
            balances,
            holdings,
        });
        roots
    }

    /// Did more than two thirds of the stake go along with the vote this many votes back? Those who told two stories
    /// count on neither side. If they did, one of them and one machine that is off could stop all votes, and then it
    /// could never be confirmed that the liar has no say any more.
    fn others_agree(&self, tower: &Tower) -> bool {
        let votes = tower.votes();
        if votes.len() <= MAX_VOTES_ALONE {
            return true;
        }
        let vote = &votes[votes.len() - 1 - MAX_VOTES_ALONE];
        // They did if this was settled since then. Where they are now doesn't matter for that. When each was alone for a
        // while, all of them may have voted last for a road that nobody else has, and then everyone would wait for the
        // others for ever.
        let settled = self.decided.iter().chain(&self.certain);
        if settled.into_iter().any(|settled| vote.slot <= settled.slot && self.is_in_history(&settled.id)) {
            return true;
        }
        let turn = self.branches.turn_with(&vote.id, &self.last_id()).unwrap_or(vote.id);
        let mut voters = self.voters_at(self.next_turn() - 1).into_owned();
        voters.retain(|voter, _| !self.caught.contains_key(voter));
        let support = self.branches.support(&turn, &self.vote_ids(), &voters);
        support * 3 > total(&voters) * 2
    }

    fn is_in_history(&self, id: &Hash) -> bool {
        self.history.iter().rev().any(|entry| entry.id == *id)
    }

    /// May it vote for this history without breaking its pledge? If the turn that it pledged isn't
    /// in it, there has to be a later one in it that enough others voted for. Then the one that was
    /// pledged can't become certain any more.
    fn keeps_pledge(&self) -> bool {
        self.pledge.as_ref().map_or(true, |pledge| {
            let is_later = |decided: &SignedVote| {
                decided.slot > pledge.slot && self.is_in_history(&decided.id)
            };
            self.is_in_history(&pledge.id) || self.decided.as_ref().map_or(false, is_later)
        })
    }

    /// The slot of its last vote that was for something else than the history it follows now.
    fn last_left(&self) -> u64 {
        let last = self.tower.votes().last().filter(|vote| !self.is_in_history(&vote.id));
        last.map_or(self.left, |vote| vote.slot)
    }

    /// Pledge what was decided, if this machine follows it. Not if it voted for something else
    /// that is later, because then its vote may have helped that along already.
    fn make_pledge(&mut self) -> Option<Message> {
        let me = self.keypair.pubkey();
        let decided = self.decided.as_ref()?;
        let voters = self.voters_for(decided.slot);
        let is_new = self.pledge.as_ref().map_or(true, |pledge| pledge.slot < decided.slot);
        if !is_new || !has_stake(&voters, &me) || is_enough_alone(&me, &voters)
            || decided.slot < self.last_left() || !self.is_in_history(&decided.id)
        {
            return None;
        }
        let pledge = decided.pledge(&self.keypair);
        let promises = Promises { pledge: Some(pledge.clone()), ..self.promised() };
        if !self.is_saved() || !self.promise(&promises) {
            return None;
        }
        self.pledge = Some(pledge.clone());
        self.add_pledge(pledge.clone());
        Some(Message::Pledge(pledge))
    }

    fn add_pledge(&mut self, pledge: SignedVote) {
        let is_old = self.certain.as_ref().map_or(false, |certain| pledge.slot <= certain.slot);
        let voters = self.voters_for(pledge.slot);
        let is_enough = is_enough_alone(&pledge.voter, &voters);
        let known = self.pledges.iter().chain(&self.proving);
        let mut same = known.filter(|other| {
            other.voter == pledge.voter && other.slot == pledge.slot
                && other.choice() != pledge.choice() && !self.caught.contains_key(&other.voter)
        });
        let stories = same.filter_map(|other| TwoStories::from_pledges(other, &pledge)).next();
        if is_old || !has_stake(&voters, &pledge.voter) || self.pledges.contains(&pledge) {
            return;
        }
        if let Some(stories) = stories {
            self.catch(stories);
        }
        // The vote of someone who is enough alone was checked before it got here.
        if !pledge.is_pledge() && !(is_enough && pledge.verify()) {
            self.found(Finding::NotVoted { voter: pledge.voter });
            return;
        }
        Self::make_room_for(&mut self.pledges, &pledge.voter);
        self.pledges.push(pledge);
        self.make_certain();
    }

    /// Are there enough pledges for one of them?
    fn make_certain(&mut self) {
        if let Some(certain) = self.agreed(&self.pledges) {
            let (old, new) = mem::replace(&mut self.pledges, vec![])
                .into_iter()
                .partition(|pledge| pledge.slot <= certain.slot);
            self.pledges = new;
            if self.certain.as_ref().map_or(false, |last| self.branches.contains(&last.id)) {
                self.proven_here = mem::replace(&mut self.proving, vec![]);
            }
            self.proving = old;
            self.proving.retain(|pledge| pledge.choice() == certain.choice());
            if let Some(index) = self.trees.iter().position(|trees| trees.id == certain.id) {
                self.trees.drain(..index);
            }
            self.certain = Some(certain);
            self.save_settled();
        }
    }

    /// One voter can't fill up the memory. Its oldest vote makes room for a new one.
    fn make_room_for(votes: &mut Vec<SignedVote>, voter: &PublicKey) {
        if votes.iter().filter(|vote| vote.voter == *voter).count() >= MAX_VOTES_EACH {
            let oldest = votes.iter().position(|vote| vote.voter == *voter).unwrap();
            votes.remove(oldest);
        }
    }

    /// What more than two thirds of these agree on, by the stakes that count at each slot.
    fn agreed(&self, votes: &[SignedVote]) -> Option<SignedVote> {
        let stakes_at = |slot| Some(self.voters_for(slot)).filter(|_| !self.is_too_far(slot));
        agreed_at(votes, &stakes_at).cloned()
    }

    /// What each voter voted for last. One that told two stories has no say in this any more. Its
    /// votes still count for `agreed`, where all have to come to the same answer, also those who
    /// haven't heard of it. That takes more than two thirds, which a few liars can't spoil.
    fn vote_ids(&self) -> HashMap<PublicKey, Hash> {
        let votes = self.newest_votes.iter();
        let votes = votes.filter(|(voter, _)| !self.caught.contains_key(*voter));
        votes.map(|(voter, vote)| (*voter, vote.id)).collect()
    }

    fn count_vote(&mut self, vote: SignedVote) {
        let before = self.meter.switch(Some(Work::Voting));
        self.add_vote(vote);
        self.meter.switch(before);
    }

    fn add_vote(&mut self, vote: SignedVote) {
        let known = self.votes.iter().chain(&self.deciding_votes).chain(self.newest_votes.values());
        let same = known.filter(|other| other.voter == vote.voter && other.slot == vote.slot);
        let same = same.filter(|other| !self.caught.contains_key(&other.voter));
        let stories = same.filter_map(|other| TwoStories::from_votes(other, &vote)).next();
        if let Some(stories) = stories {
            self.catch(stories);
        }
        let is_old = self.decided.as_ref().map_or(false, |decided| vote.slot <= decided.slot);
        let (has_stake, is_enough) = {
            let voters = self.voters_for(vote.slot);
            (has_stake(&voters, &vote.voter), is_enough_alone(&vote.voter, &voters))
        };
        // This may be somebody who got a stake after what is here. It costs nothing to ask.
        if !has_stake && self.is_too_far(vote.slot) && vote.verify() {
            self.heard_ahead = self.heard_ahead.max(Some(vote.slot));
        }
        // A tower only votes for something later than before, so the highest slot is the newest.
        let newest = self.newest_votes.get(&vote.voter);
        let is_newest = newest.map_or(true, |other| vote.slot > other.slot);
        if (is_old && !is_newest) || !has_stake || self.votes.contains(&vote) {
            return;
        }
        if !vote.verify() {
            self.found(Finding::NotVoted { voter: vote.voter });
            return;
        }
        if is_newest {
            self.newest_votes.insert(vote.voter, vote.clone());
        }
        if is_old {
            return;
        }
        Self::make_room_for(&mut self.votes, &vote.voter);
        self.votes.push(vote.clone());
        if is_enough {
            self.add_pledge(vote);
        }
        self.decide();
    }

    /// Are there enough votes for one of them?
    fn decide(&mut self) {
        if let Some(decision) = self.agreed(&self.votes) {
            let (old, votes) = mem::replace(&mut self.votes, vec![])
                .into_iter()
                .partition(|vote| vote.slot <= decision.slot);
            self.votes = votes;
            self.deciding_votes = old;
            self.deciding_votes.retain(|vote| vote.choice() == decision.choice());
            self.decided = Some(decision);
            self.save_settled();
        }
    }
}
