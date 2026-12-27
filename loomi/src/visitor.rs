//! The `visitor` crate is for looking things up on the network without a key and without a copy
//! of the ledger. It asks the machines, and believes nothing that it can't check.
//!
//! It has to be told the machines and their stakes by somebody it trusts. Anyone who wants to
//! know something can use this, so a `Wallet` does too, and so can an explorer.
//!
//! Where the stakes are in the ledger, those who vote now may be others than at the start. Then it
//! `follow`s them: it reads the turns that it hasn't seen, and each change in there has to be
//! confirmed by more than two thirds of those who counted before. The light clients of Ethereum go from
//! one group of voters to the next in this way too. To ask for the ledger says nothing about who is
//! asking, because everyone gets the same.
//!
//! After `Visitor::lock` nobody in between can read what it asks, or what the machines answer, see `wire`.
//! The machines don't hear who is asking. But they see the address, and so does whoever listens.
//!
//! What this can't notice: if more than two thirds of the voters from back then left, and got their stake
//! back, they have nothing to lose any more. They could sign another history from that time. Somebody
//! who comes with nothing but an old opening, and meets nobody else, would believe it. Whoever
//! followed the voters past that point doesn't. Ethereum has the same problem, and
//! starts new clients from a recent point that they get from somebody they trust.

use agreement::{certain, SignedVote};
use bincode::{deserialize, serialize};
use checked::Checked;
use crowd::random_below;
use entry::Entry;
use hash::Hash;
use holding::Holding;
use home::Card;
use machine::Message;
use noise::Me;
use page::{Chapter, Page};
use program::Value;
use proof::{Proof, Statement};
use road::Road;
use signature::PublicKey;
use stake_book::{is_about_stakes, stakes_in, StakeBook};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wire::{Sender, Wire};

/// More than the biggest UDP packet there can be.
const MAX_PACKET: usize = 64 * 1024;

/// How long to wait for one machine before asking the next.
pub const WAIT: Duration = Duration::from_millis(200);

/// How often to ask one machine for the same page. An answer that comes after `WAIT` still counts when it is asked
/// again, so a slow line only has to be faster than all of these together.
const TRIES: usize = 10;

/// How long to read what one machine shows about the voters.
const CATCH_UP: Duration = Duration::from_secs(60);

type Stakes = HashMap<PublicKey, i64>;

/// How far it followed the voters.
struct Followed {
    book: StakeBook,
    /// The last entry of the last turn that is in the book. It was certain, so it stays.
    end: Hash,
    hashes_per_turn: u64,
}

/// What a message turns out to be when it is checked.
enum Answer<T> {
    /// It answers the question, and was true at this slot.
    Good(u64, T),
    /// Its own proof doesn't fit. No honest machine sends that.
    Lie,
    /// It is about something else, such as an earlier question.
    Other,
}

pub struct Visitor {
    stakes: HashMap<PublicKey, i64>,
    machines: Vec<SocketAddr>,
    /// Whose machine should be at an address. Only after `lock`.
    keys: HashMap<SocketAddr, PublicKey>,
    wire: Wire,
    /// The slot of the newest history that anything was proven for. It never goes back.
    newest: Cell<u64>,
    /// Did somebody show it something older than that? It was true once.
    saw_older: Cell<bool>,
    /// How often each machine sent something that was made up.
    lies: RefCell<HashMap<SocketAddr, usize>>,
    /// The events it has checked. Every machine shows the same ones, and the proofs of a hidden
    /// payment take long.
    checked: RefCell<Checked>,
    /// None if the voters are always the same.
    followed: RefCell<Option<Followed>>,
    /// It got an answer that is too new to know who counts there.
    is_behind: Cell<bool>,
}

impl Visitor {
    pub fn new(stakes: HashMap<PublicKey, i64>, machines: &[SocketAddr]) -> io::Result<Self> {
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_read_timeout(Some(WAIT))?;
        Ok(Visitor {
            stakes,
            machines: machines.to_vec(),
            keys: HashMap::new(),
            wire: Wire::open(socket),
            newest: Cell::new(0),
            saw_older: Cell::new(false),
            lies: RefCell::new(HashMap::new()),
            checked: RefCell::new(Checked::default()),
            followed: RefCell::new(None),
            is_behind: Cell::new(false),
        })
    }

    /// From now on, everything goes over this road. Call it before `lock`.
    pub fn use_road(&mut self, road: Arc<dyn Road>) {
        self.wire = Wire::open_on(road);
    }

    /// From now on, lock everything that goes to the machines and back. `network` is the id of the last
    /// entry of its opening. These cards have to come from somebody who can be trusted, because only the
    /// machines that have those keys can read it. Whoever else is at one of the addresses hears nothing.
    pub fn lock(&mut self, network: &Hash, machines: &[Card]) {
        self.wire.lock(Me::nobody(network));
        self.keys = machines.iter().map(|card| (card.address, card.key)).collect();
    }

    /// How many answers from this machine had a proof that doesn't fit. An old answer isn't
    /// counted, because a slow machine can give one too.
    ///
    /// This is only a hint about where to stop asking. The address on a packet can be made up,
    /// so it doesn't show anyone else that the machine did it.
    pub fn lies(&self, machine: &SocketAddr) -> usize {
        self.lies.borrow().get(machine).cloned().unwrap_or(0)
    }

    /// How many events on the pages it read had to be checked in full, good or bad.
    pub fn checks(&self) -> usize {
        self.checked.borrow().count()
    }

    /// How many turns were settled, as far as it has seen proof. That is close to the turn it is now, if
    /// anyone is on.
    pub fn turns(&self) -> u64 {
        self.newest.get()
    }

    /// It knows from an earlier time that so many turns are settled. So it takes nothing older than that.
    pub fn has_seen(&self, turns: u64) {
        self.newest.set(self.newest.get().max(turns));
    }

    /// Did a machine give it an answer that was true, but older than what it saw before? That one may be cut
    /// off from the others.
    pub fn saw_older(&self) -> bool {
        self.saw_older.get()
    }

    /// Follow the voters from this opening on. It has to come from somebody who can be trusted, like
    /// the stakes. This does nothing if the stakes aren't in the ledger, or if it follows them already.
    pub fn follow(&self, opening: &[Entry], hashes_per_turn: u64) {
        let mut followed = self.followed.borrow_mut();
        if let (None, [_, last]) = (followed.as_ref(), opening) {
            if stakes_in(last).is_some() {
                let book = StakeBook::new(last);
                *followed = Some(Followed { book, end: last.id, hashes_per_turn });
            }
        }
    }

    /// The first turn with rules that somebody who knows them up to `version` doesn't know, and their version.
    /// This goes by the turns that it followed. A change is certain long before it starts, and it can't check
    /// anything newer without reading them. So it knows of each change before it sees proof of a turn with
    /// the new rules.
    pub(crate) fn first_beyond(&self, version: u32) -> Option<(u64, u32)> {
        self.followed.borrow().as_ref().and_then(|followed| followed.book.first_beyond(version))
    }

    /// Whose stake counts for these votes. None if it isn't known yet.
    fn voters_for(&self, votes: &[SignedVote]) -> Option<Stakes> {
        let followed = self.followed.borrow();
        let book = match *followed {
            Some(ref followed) => &followed.book,
            None => return Some(self.stakes.clone()),
        };
        // An honest machine only shows votes for the same thing. The slot of a vote is one more than
        // the number of its turn.
        let slot = votes.first().map_or(0, |vote| vote.slot);
        if slot == 0 || votes.iter().any(|vote| vote.slot != slot) {
            return Some(Stakes::new());
        }
        if !book.is_fixed(slot - 1) {
            self.is_behind.set(true);
            return None;
        }
        Some(book.voters_at(slot - 1).clone())
    }

    /// If it was `is_behind`, read what is missing. True if there is something new now.
    fn catch_up(&self) -> bool {
        self.is_behind.replace(false)
            && self.machines.iter().any(|machine| self.follow_with(machine).unwrap_or(false))
    }

    /// Read the turns after the ones that it followed, as this machine shows them. False if they don't
    /// follow, or if the votes for them aren't enough. None if it didn't show them.
    fn follow_with(&self, machine: &SocketAddr) -> Option<bool> {
        let (mut book, known, hashes_per_turn) = {
            let followed = self.followed.borrow();
            let followed = followed.as_ref()?;
            (followed.book.clone(), followed.end, followed.hashes_per_turn)
        };
        let start = Instant::now();
        // Who may vote for this comes out at the end.
        let mut page = self.keep_asking(None, machine, |page| {
            page.votes.first().map_or(false, |vote| self.is_linked(page, &vote.id, hashes_per_turn))
        })?;
        let (end, slot) = page.votes.first().map(|vote| (vote.id, vote.slot))?;
        let missing = slot.checked_sub(book.turns()).filter(|missing| *missing > 0)? as usize;
        let votes = page.votes.clone();
        let mut entries = vec![];
        loop {
            let after = page.after;
            let mut before = page.entries;
            before.extend(entries);
            entries = before;
            if entries.len() >= missing {
                break;
            }
            if start.elapsed() > CATCH_UP {
                return None;
            }
            page = self.keep_asking(Some(&after), machine, |page| {
                self.is_linked(page, &after, hashes_per_turn)
            })?;
        }
        // The oldest page may begin before what it knows.
        let first = entries.len() - missing;
        let before = if first == 0 { page.after } else { entries[first - 1].id };
        let follows = before == known && entries[first..].iter().all(|entry| book.read(entry));
        let is_certain = |votes: &[SignedVote]| {
            let vote = certain(votes, book.voters_at(slot - 1));
            vote.map_or(false, |vote| vote.id == end && vote.slot == slot)
        };
        if !follows || !is_certain(&votes) {
            self.count_lie(*machine);
            return Some(false);
        }
        *self.followed.borrow_mut() = Some(Followed { book, end, hashes_per_turn });
        Some(true)
    }

    /// The same as `is_sound`, but of the events it only checks the ones that matter for who counts.
    fn is_linked(&self, page: &Page, end: &Hash, hashes_per_turn: u64) -> bool {
        let mut checked = self.checked.borrow_mut();
        page.leads_to_with(end, hashes_per_turn, |event| {
            !is_about_stakes(event) || checked.verify(event)
        })
    }

    fn is_sound(&self, page: &Page, end: &Hash, hashes_per_turn: u64) -> bool {
        let mut checked = self.checked.borrow_mut();
        page.leads_to_with(end, hashes_per_turn, |event| checked.verify(event))
    }

    fn count_lie(&self, from: SocketAddr) {
        if self.machines.contains(&from) {
            *self.lies.borrow_mut().entry(from).or_insert(0) += 1;
        }
    }

    /// A machine that is on, picked by chance. All it hears is that somebody wants the newest page.
    /// None if none of them answers in time.
    pub fn pick_one(&self, patience: Duration) -> Option<SocketAddr> {
        let start = Instant::now();
        let mut left = vec![];
        while start.elapsed() <= patience {
            if left.is_empty() {
                left = self.machines.clone();
            }
            if left.is_empty() {
                return None;
            }
            let machine = left.swap_remove(random_below(left.len() as u64) as usize);
            self.send(&Message::Read(None), &machine);
            let asked = Instant::now();
            while let Some((_, from)) = self.receive(asked) {
                if from == machine {
                    return Some(machine);
                }
            }
        }
        None
    }

    /// Ask one machine after another for proof that the event with this `Event::seal` was
    /// written down. For a payment that is its signature.
    ///
    /// None if nobody could prove it. It may still be written down later.
    pub fn find(&self, seal: &[u8]) -> Option<Proof> {
        self.find_at(&self.machines, seal)
    }

    /// The same, but ask only these. Whoever asks about a payment before others know of it is
    /// most likely the one who made it, and later it is still one of the two people in it.
    pub fn find_at(&self, machines: &[SocketAddr], seal: &[u8]) -> Option<Proof> {
        for machine in machines {
            let mut proof = self.find_with(machine, seal);
            // The answer may be too new to check. Whoever knows the voters can ask again.
            if proof.is_none() && self.catch_up() {
                proof = self.find_with(machine, seal);
            }
            if proof.is_some() {
                return proof;
            }
        }
        None
    }

    fn find_with(&self, machine: &SocketAddr, seal: &[u8]) -> Option<Proof> {
        self.send(&Message::Find(seal.to_vec()), machine);
        let start = Instant::now();
        // The answer is checked, so it doesn't matter who it comes from.
        while let Some((message, from)) = self.receive(start) {
            if let Message::Found(proof) = message {
                let voters = match self.voters_for(&proof.votes) {
                    Some(voters) => voters,
                    None => continue,
                };
                match proof.verify(&voters).map(|vote| vote.slot) {
                    Some(slot) if proof.receipt.event.seal() == seal => {
                        self.newest.set(self.newest.get().max(slot));
                        return Some(proof);
                    }
                    // A real proof of something else may just have been slow.
                    Some(_) => {}
                    None => self.count_lie(from),
                }
            }
        }
        None
    }

    /// What does this person have? None if nobody could prove anything in time.
    pub fn balance_of(&self, owner: &PublicKey, patience: Duration) -> Option<i64> {
        self.ask_for_statement(&Message::Balance(*owner), patience, |statement, voters| {
            let (tokens, vote) = statement.verify(owner, voters)?;
            Some((vote.slot, tokens))
        })
    }

    /// How much of a coin does somebody have, or how much money does a program hold? None if
    /// nobody could prove anything in time.
    pub fn amount_of(&self, holding: &Holding, patience: Duration) -> Option<u64> {
        let question = Message::Holding(holding.clone());
        self.ask_for_statement(&question, patience, |statement, voters| {
            let (amount, vote) = statement.verify_holding(holding, voters)?;
            Some((vote.slot, amount))
        })
    }

    /// What does a program remember here? This works for amounts too. Nothing reads as zero.
    pub fn value_of(&self, holding: &Holding, patience: Duration) -> Option<Value> {
        let question = Message::Holding(holding.clone());
        self.ask_for_statement(&question, patience, |statement, voters| {
            let (value, vote) = statement.verify_value(holding, voters)?;
            Some((vote.slot, value))
        })
    }

    /// Ask everyone what somebody has. `read` checks the answer, and says how old it is.
    fn ask_for_statement<T, F>(&self, question: &Message, patience: Duration, read: F) -> Option<T>
    where
        F: Fn(&Statement, &Stakes) -> Option<(u64, T)>,
    {
        self.ask_everyone(question, patience, |message| {
            let statement = match message {
                Message::Statement(statement) => statement,
                _ => return Answer::Other,
            };
            let voters = match self.voters_for(&statement.votes) {
                Some(voters) => voters,
                None => return Answer::Other,
            };
            match read(&statement, &voters) {
                Some((slot, answer)) => Answer::Good(slot, answer),
                None if statement.is_sound(&voters) => Answer::Other,
                None => Answer::Lie,
            }
        })
    }

    /// The last `count` turns that were decided, or all of them if there are fewer. A turn that
    /// nobody took looks the same as one where nothing happened. `hashes_per_turn` is the same
    /// on every machine, and has to come from somebody who can be trusted, like the stakes.
    ///
    /// None if nobody could show them all in time.
    pub fn newest_turns(
        &self,
        count: usize,
        hashes_per_turn: u64,
        patience: Duration,
    ) -> Option<Chapter> {
        let start = Instant::now();
        let (slot, page) =
            self.ask_everyone(&Message::Read(None), patience, |message| match message {
                // Only the newest page comes with votes, so this is an earlier one.
                Message::Page(ref page) if page.votes.is_empty() => Answer::Other,
                Message::Page(page) => {
                    let voters = match self.voters_for(&page.votes) {
                        Some(voters) => voters,
                        None => return Answer::Other,
                    };
                    match certain(&page.votes, &voters).map(|vote| (vote.slot, vote.id)) {
                        Some((slot, end)) if self.is_sound(&page, &end, hashes_per_turn) => {
                            Answer::Good(slot, (slot, page))
                        }
                        _ => Answer::Lie,
                    }
                }
                _ => Answer::Other,
            })?;

        // The slot of a vote is how many turns there are. Go back until there are enough.
        let count = (slot as usize).min(count);
        let mut after = page.after;
        let mut found = page.entries.len();
        let mut pages = vec![page];
        let mut machines = self.machines.iter().cycle();
        let mut machine = machines.next()?;
        while found < count {
            if start.elapsed() > patience {
                return None;
            }
            match self.page_before(&after, hashes_per_turn, machine) {
                Some(page) => {
                    after = page.after;
                    found += page.entries.len();
                    pages.push(page);
                }
                None => machine = machines.next()?,
            }
        }

        let mut entries: Vec<_> = pages.into_iter().rev().flat_map(|page| page.entries).collect();
        let extra = entries.len().checked_sub(count)?;
        if let Some(last) = entries.drain(..extra).last() {
            after = last.id;
        }
        Some(Chapter {
            first: slot - count as u64,
            after,
            entries,
        })
    }

    /// Everything that was decided, from the start of the ledger. `opening` is what every
    /// machine starts with, and it has to come from somebody who can be trusted.
    ///
    /// Nothing can be missing in here, up to the end that was voted for. The price is that all
    /// of it is sent and checked, so this gets slower as the ledger grows. None if nobody could
    /// show it all in time, or if it doesn't follow from this opening.
    pub fn whole_history(
        &self,
        opening: &[Entry],
        hashes_per_turn: u64,
        patience: Duration,
    ) -> Option<Vec<Entry>> {
        self.follow(opening, hashes_per_turn);
        let turns = self.newest_turns(usize::max_value(), hashes_per_turn, patience)?;
        if opening.last()?.id != turns.after {
            return None;
        }
        Some(opening.iter().cloned().chain(turns.entries).collect())
    }

    /// Ask one machine for the page that ends with this entry.
    fn page_before(&self, end: &Hash, hashes_per_turn: u64, machine: &SocketAddr) -> Option<Page> {
        self.page_with(Some(end), machine, |page| self.is_sound(page, end, hashes_per_turn))
    }

    /// The same as `page_with`, but don't give up when nothing came in time. It may be on its way, or lost.
    fn keep_asking<F>(&self, end: Option<&Hash>, machine: &SocketAddr, is_good: F) -> Option<Page>
    where
        F: Fn(&Page) -> bool,
    {
        (0..TRIES).filter_map(|_| self.page_with(end, machine, &is_good)).next()
    }

    /// Without an `end` this asks for the newest one.
    fn page_with<F>(&self, end: Option<&Hash>, machine: &SocketAddr, is_good: F) -> Option<Page>
    where
        F: Fn(&Page) -> bool,
    {
        self.send(&Message::Read(end.cloned()), machine);
        let start = Instant::now();
        while let Some((message, _)) = self.receive(start) {
            if let Message::Page(page) = message {
                if is_good(&page) {
                    return Some(page);
                }
            }
        }
        None
    }

    /// Ask all machines, and take the newest answer that `check` calls good. Anything older than
    /// what was seen before doesn't count.
    ///
    /// One machine can't lie about it, but it can give an answer that was true before. That is
    /// why everyone is asked. It takes one honest machine that is up to date to notice.
    fn ask_everyone<T, F>(&self, question: &Message, patience: Duration, check: F) -> Option<T>
    where
        F: Fn(Message) -> Answer<T>,
    {
        let start = Instant::now();
        while start.elapsed() <= patience {
            // An answer to an earlier question was true then, and could pass for the newest one.
            self.forget_unread();
            self.send_to_all(question);
            let (mut asked, mut answered) = (Instant::now(), HashSet::new());
            let mut best = None;
            while answered.len() < self.machines.len() {
                let (message, from) = match self.receive(asked) {
                    Some(received) => received,
                    None => break,
                };
                // Checking can take longer than the wait, and the others may have answered by then.
                let checking = Instant::now();
                let checked = check(message);
                asked += checking.elapsed();
                match checked {
                    Answer::Good(slot, answer) => {
                        if slot >= self.newest.get() {
                            self.newest.set(slot);
                            best = Some(answer);
                        } else {
                            self.saw_older.set(true);
                        }
                        if self.machines.contains(&from) {
                            answered.insert(from);
                        }
                    }
                    Answer::Lie => self.count_lie(from),
                    Answer::Other => {}
                }
            }
            if best.is_some() {
                return best;
            }
            // Maybe the answers were only too new to check.
            self.catch_up();
        }
        None
    }

    /// Throw away everything that came in already.
    fn forget_unread(&self) {
        // Someone could keep sending, so stop after a while. What the lines need may be among it, so they
        // still get to see it.
        let (start, mut buffer) = (Instant::now(), vec![0; MAX_PACKET]);
        while start.elapsed() < WAIT && self.wire.road().has_more() {
            let _ = self.wire.receive(&mut buffer);
        }
    }

    /// The next message that makes sense, if it comes within `WAIT` after `start`.
    fn receive(&self, start: Instant) -> Option<(Message, SocketAddr)> {
        let mut buffer = vec![0; MAX_PACKET];
        while start.elapsed() < WAIT {
            if let Ok((bytes, from, sender)) = self.wire.receive(&mut buffer) {
                // Once it is locked, nothing else counts. Anyone could have sent that.
                if self.wire.is_locked() && sender == Sender::Open {
                    continue;
                }
                if let Ok(message) = deserialize(&bytes) {
                    return Some((message, from));
                }
            }
        }
        None
    }

    pub(crate) fn send_to_all(&self, message: &Message) {
        for machine in &self.machines {
            self.send(message, machine);
        }
    }

    pub(crate) fn send(&self, message: &Message, machine: &SocketAddr) {
        // It may be switched off. There are others to ask.
        let who = self.keys.get(machine).cloned();
        if let Err(err) = self.wire.send(&serialize(message).unwrap(), *machine, who) {
            debug!("could not send to {}: {}", machine, err);
        }
    }
}
