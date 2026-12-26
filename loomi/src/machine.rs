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
//! Solana calls this a validator. What is missing here: a machine that lost a turn has no way
//! to ask for it, and can't follow a history that has it. Every vote also checks the whole
//! history again, which gets slow when it is long.

use accountant::{Accountant, Result};
use agreement::{agreed, SignedVote};
use bincode::serialize;
use branches::Branches;
use entry::Entry;
use event::Event;
use hash::Hash;
use leader_schedule::LeaderSchedule;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use std::collections::{HashMap, HashSet};
use std::mem;
use turn::{Turn, TurnPiece, TurnRules};
use vote_tower::Tower;

/// How many bytes of events go into one turn. The rest wait for the next one.
const MAX_TURN_BYTES: usize = 64 * 1024;

/// How many events may wait to be written.
const MAX_WAITING: usize = 10_000;

/// How many votes to remember from one voter while nothing is decided.
const MAX_VOTES_EACH: usize = 32;

/// How many versions of the same turn to look at. An honest leader only writes one.
const MAX_VERSIONS: usize = 4;

/// Someone who hears nobody else shouldn't stack up votes, since the wait doubles each time.
/// A vote may only get more votes on top than this if most of the stake went the same way.
/// Solana has such a rule too. I believe it looks eight votes deep. With three, nobody has to
/// wait longer than eight turns for a choice that they made alone.
const MAX_VOTES_ALONE: usize = 3;

/// What machines send each other.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum Message {
    /// Something that somebody wants written down.
    Event(Event),
    Piece(TurnPiece),
    Vote(SignedVote),
}

/// Pieces that share all of these belong to the same turn: its number, the entry it comes
/// after, and the hash of what is in it.
type TurnKey = (u64, Hash, Hash);

pub struct Machine {
    keypair: KeyPair,
    rules: TurnRules,
    stakes: HashMap<PublicKey, i64>,
    /// Every turn that passed the check, also the ones that aren't in `history`.
    branches: Branches,
    /// The branch this machine follows.
    history: Vec<Entry>,
    /// The balances at the end of `history`.
    accountant: Accountant,
    tower: Tower,
    waiting: Vec<Event>,
    pieces: HashMap<TurnKey, Vec<TurnPiece>>,
    /// The turns that were put together and checked, good or bad.
    finished: HashSet<TurnKey>,
    /// The last turn that this machine wrote. It never writes one twice.
    last_written: Option<u64>,
    /// The newest vote of each voter.
    newest_votes: HashMap<PublicKey, SignedVote>,
    /// Votes for something later than what was decided.
    votes: Vec<SignedVote>,
    decided: Option<SignedVote>,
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
            branches: Branches::new(opening.to_vec()),
            history: opening.to_vec(),
            accountant,
            tower: Tower::new(*seed, hashes_per_turn),
            waiting: vec![],
            pieces: HashMap::new(),
            finished: HashSet::new(),
            last_written: None,
            newest_votes: HashMap::new(),
            votes: vec![],
            decided: None,
        })
    }

    pub fn history(&self) -> &[Entry] {
        &self.history
    }

    pub fn balance(&self, owner: &PublicKey) -> i64 {
        self.accountant.get_balance(owner).unwrap_or(0)
    }

    pub fn leader(&self, turn: u64) -> PublicKey {
        self.rules.schedule.leader(turn)
    }

    /// The furthest history that more than two thirds of the stake voted for, as far as this
    /// machine has heard.
    pub fn decided(&self) -> Option<&SignedVote> {
        self.decided.as_ref()
    }

    /// Hand in a payment or anything else to be written down. The others need it too, since
    /// any of them may have the next turn. None if it isn't valid or there is no room.
    pub fn submit(&mut self, event: Event) -> Option<Message> {
        if self.waiting.len() >= MAX_WAITING || !event.verify() {
            return None;
        }
        if !self.waiting.contains(&event) {
            self.waiting.push(event.clone());
        }
        Some(Message::Event(event))
    }

    /// Call this once in every turn. If it is this machine's own, it writes it.
    pub fn take_turn(&mut self, now: u64) -> Vec<Message> {
        // Something may have come in before its time, by this machine's clock.
        let mut messages = self.add_turns(now);
        let me = self.keypair.pubkey();
        // If it had nothing new to vote for, its last vote may be one that got lost.
        if let Some(vote) = self.newest_votes.get(&me).filter(|vote| vote.slot < now) {
            messages.push(Message::Vote(vote.clone()));
        }
        let is_written = self.last_written.map_or(false, |turn| now <= turn);
        if is_written || self.next_turn() > now || self.leader(now) != me {
            return messages;
        }

        let events = self.choose_events();
        let turn = self.rules
            .write(&self.history, &self.keypair, now, events)
            .expect("it is this machine's turn");
        let pieces = turn.cut(&self.keypair).expect("a turn is small enough to cut");
        messages.extend(pieces.into_iter().map(Message::Piece));
        self.last_written = Some(now);
        self.branches.add(turn.clone());
        self.append(turn);
        messages.extend(self.vote());
        messages
    }

    pub fn receive(&mut self, message: Message, now: u64) -> Vec<Message> {
        match message {
            // Whoever it was handed to sent it to everyone, so there is no need to pass it on.
            Message::Event(event) => {
                self.submit(event);
                vec![]
            }
            Message::Vote(vote) => {
                self.count_vote(vote);
                self.follow().into_iter().collect()
            }
            Message::Piece(piece) => {
                if self.keep_piece(piece, now) {
                    self.add_turns(now)
                } else {
                    vec![]
                }
            }
        }
    }

    fn next_turn(&self) -> u64 {
        TurnRules::next_turn(&self.history).expect("a machine starts with an opening")
    }

    /// Carry out the waiting events, first come first served, until the turn is full. The ones
    /// that aren't possible are dropped, but the next leader may still have them.
    fn choose_events(&mut self) -> Vec<Event> {
        let (mut chosen, mut bytes) = (vec![], 0);
        for event in mem::replace(&mut self.waiting, vec![]) {
            bytes += serialize(&event).unwrap().len();
            if bytes > MAX_TURN_BYTES && !chosen.is_empty() {
                self.waiting.push(event);
            } else if self.accountant.accept_event(&event).is_ok() {
                chosen.push(event);
            }
        }
        chosen
    }

    /// Keep a piece if it is of use. Clocks differ a little, so it may be one turn early.
    fn keep_piece(&mut self, piece: TurnPiece, now: u64) -> bool {
        let key = (piece.number, piece.after, piece.piece.batch);
        if piece.number > now.saturating_add(1) || self.finished.contains(&key)
            || !piece.verify(&self.leader(piece.number))
        {
            return false;
        }
        if !self.pieces.contains_key(&key) {
            let others = self.pieces.keys().chain(&self.finished);
            if others.filter(|other| other.0 == key.0).count() >= MAX_VERSIONS {
                return false;
            }
        }
        let pieces = self.pieces.entry(key).or_insert_with(Vec::new);
        if pieces.iter().any(|other| other.piece.index == piece.piece.index) {
            return false;
        }
        pieces.push(piece);
        true
    }

    /// Add every turn that is complete and follows from the history. One can make room for the
    /// next, so go on until there are no more.
    fn add_turns(&mut self, now: u64) -> Vec<Message> {
        let mut messages = vec![];
        while let Some((key, turn)) = self.complete_turn(now) {
            if self.rules.check(&self.history, &turn, now).is_ok() && self.carry_out(&turn) {
                messages.extend(self.append(turn));
            } else {
                self.pieces.remove(&key);
                self.refused.insert(key);
            }
        }
        messages
    }

    fn complete_turn(&self, now: u64) -> Option<(TurnKey, Turn)> {
        let last = self.history.last()?.id;
        let next = self.pieces.iter().filter(|&(key, pieces)| {
            key.0 <= now && key.1 == last && pieces.len() >= pieces[0].piece.needed as usize
        });
        let mut turns = next.filter_map(|(key, pieces)| {
            Turn::rebuild(pieces, &self.leader(key.0)).map(|turn| (*key, turn))
        });
        turns.next()
    }

    /// Do what is in someone else's turn. If any of it isn't allowed, none of it happened.
    fn carry_out(&mut self, turn: &Turn) -> bool {
        let mut events = turn.entries.iter().flat_map(|entry| &entry.events);
        if events.all(|event| self.accountant.accept_event(event).is_ok()) {
            return true;
        }
        // Part of it may have been carried out, so work out the balances again without it.
        self.accountant = Accountant::new_from_entries(self.history.clone(), None);
        false
    }

    /// Put a turn at the end of the history, after its events were carried out, and vote.
    fn append(&mut self, turn: Turn) -> Option<Message> {
        self.history.extend(turn.entries);
        let next = self.next_turn();
        self.pieces.retain(|key, _| key.0 >= next);
        self.refused.retain(|key| key.0 >= next);

        let new = self.history.last()?.events.iter();
        let written: HashSet<Vec<u8>> = new.map(|event| event.seal()).collect();
        self.waiting.retain(|event| !written.contains(&event.seal()));

        // Without a stake a vote counts for nothing, so there is no use in sending it.
        if self.stakes.get(&self.keypair.pubkey()).map_or(true, |stake| *stake <= 0) {
            return None;
        }
        let vote = SignedVote::new(&mut self.tower, &self.keypair, &self.history).ok()?;
        self.count_vote(vote.clone());
        Some(Message::Vote(vote))
    }

    fn count_vote(&mut self, vote: SignedVote) {
        let is_old = self.decided.as_ref().map_or(false, |decided| vote.slot <= decided.slot);
        let has_stake = self.stakes.get(&vote.voter).map_or(false, |stake| *stake > 0);
        if is_old || !has_stake || self.votes.contains(&vote) || !vote.verify() {
            return;
        }
        // One voter can't fill up the memory. Its oldest vote makes room for the new one.
        let of_voter = |other: &SignedVote| other.voter == vote.voter;
        if self.votes.iter().filter(|other| of_voter(other)).count() >= MAX_VOTES_EACH {
            let oldest = self.votes.iter().position(of_voter).unwrap();
            self.votes.remove(oldest);
        }
        self.votes.push(vote);

        if let Some(decision) = agreed(&self.votes, &self.stakes).cloned() {
            self.votes.retain(|vote| vote.slot > decision.slot);
            self.decided = Some(decision);
        }
    }
}
