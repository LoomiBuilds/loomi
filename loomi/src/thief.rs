//! The `thief` crate is a machine that lies whenever it can. It has a stake and a key like all
//! the others, so its signatures are good. It is here to find out what the honest ones believe
//! too easily, and nobody should run it for anything else.
//!
//! What it does when it has the turn: it writes one version for every other machine, and in each
//! of them all of its money goes to somebody else. Some get turns first that spend money it
//! doesn't have, to keep them busy. Everyone also gets pieces that seem to belong to the version
//! of somebody else, but have garbage in them.
//!
//! In between it votes. Whatever a machine votes for, the thief tells that machine that it
//! agrees, so every side of a split believes that it has one more vote than it does. Who asks it
//! for a turn gets garbage, and who asks what somebody has hears about a fortune.
//!
//! Research calls such a machine Byzantine (Lamport, Shostak and Pease, 1982). This one knows a
//! few tricks and doesn't work together with anyone. There can be worse.

use agreement::SignedVote;
use balance_tree::BalanceTree;
use event::Event;
use hash::{hash, Hash};
use machine::{Machine, Message};
use proof::Statement;
use signature::{KeyPair, KeyPairUtil, PublicKey};
use std::collections::HashMap;
use transaction::Transaction;
use turn::{Turn, TurnPiece, TurnRules};
use two_stories::TwoStories;

/// How many turns with made-up money to send. The others don't look at more than a few.
const JUNK_TURNS: i64 = 5;

/// What it says somebody has.
const FORTUNE: i64 = 1_000_000_000;

pub struct Thief {
    keypair: KeyPair,
    rules: TurnRules,
    /// It follows the network like an honest machine would, to know what there is to steal.
    inner: Machine,
    /// The money goes to one of these for each of the other machines.
    friends: Vec<PublicKey>,
    /// The last thing that each of the others voted for.
    heard: HashMap<PublicKey, SignedVote>,
    last_written: Option<u64>,
    thefts: usize,
}

impl Thief {
    /// `inner` has to have the same key and the same rules. The other machines have numbers from
    /// zero on, and there is one friend for each.
    pub fn new(
        keypair: KeyPair,
        rules: TurnRules,
        inner: Machine,
        friends: Vec<PublicKey>,
    ) -> Self {
        Thief {
            keypair,
            rules,
            inner,
            friends,
            heard: HashMap::new(),
            last_written: None,
            thefts: 0,
        }
    }

    /// How many turns it wrote in more than one version.
    pub fn thefts(&self) -> usize {
        self.thefts
    }

    /// The history that it follows itself.
    pub fn machine(&self) -> &Machine {
        &self.inner
    }

    /// Call this once in every turn. Each message comes with the number of who should get it.
    pub fn take_turn(&mut self, now: u64) -> Vec<(usize, Message)> {
        let me = self.keypair.pubkey();
        let everyone = 0..self.friends.len();
        // An answer that nobody asked for, to use up the questions that they may ask.
        let mut messages: Vec<(usize, Message)> = vec![];
        for (other, vote) in everyone.clone().zip(self.heard.values()) {
            messages.push((other, Message::Answered(vote.id)));
        }
        let is_over = self.last_written.map_or(false, |turn| now <= turn);
        if self.inner.leader(now) == me {
            if !is_over {
                self.last_written = Some(now);
                messages.extend(self.steal(now));
            }
        } else {
            // The questions are real, because it wants to know what goes on.
            let said = self.inner.take_turn(now);
            let asked = said.into_iter().filter(|message| matches!(*message, Message::Ask(_)));
            messages.extend(asked.map(|question| (now as usize % everyone.len(), question)));
        }
        messages
    }

    /// Write the same turn once for everybody.
    fn steal(&mut self, now: u64) -> Vec<(usize, Message)> {
        let balance = self.inner.balance(&self.keypair.pubkey());
        let versions: Option<Vec<Vec<TurnPiece>>> =
            self.friends.iter().map(|friend| self.write(now, *friend, balance)).collect();
        let versions = match versions {
            Some(versions) => versions,
            // The network is further along than this turn already.
            None => return vec![],
        };
        self.thefts += 1;
        let friend = self.friends[0];
        let junk = (1..JUNK_TURNS + 1).filter_map(|n| self.write(now, friend, balance + n));
        let junk: Vec<TurnPiece> = junk.flat_map(|pieces| pieces).collect();

        let mut messages = vec![];
        for (other, version) in versions.iter().enumerate() {
            let next = &versions[(other + 1) % versions.len()];
            let garbage = next.iter().map(|piece| self.garble(piece));
            let mut pieces: Vec<TurnPiece> = version.iter().cloned().chain(garbage).collect();
            // Every second one gets the junk first.
            let place = if other % 2 == 0 { pieces.len() } else { 0 };
            pieces.splice(place..place, junk.iter().cloned());
            messages.extend(pieces.into_iter().map(|piece| (other, Message::Piece(piece))));
        }
        // It has to believe one of them itself.
        for piece in versions.into_iter().next().into_iter().flat_map(|pieces| pieces) {
            self.inner.receive(Message::Piece(piece), now);
        }
        messages
    }

    fn write(&self, now: u64, to: PublicKey, tokens: i64) -> Option<Vec<TurnPiece>> {
        let history = self.inner.history();
        let last_id = history.last()?.id;
        let payment = Transaction::new(&self.keypair, to, tokens, last_id);
        let events = vec![Event::Transaction(payment)];
        let turn: Turn = self.rules.write(history, &self.keypair, now, events)?;
        turn.cut(&self.keypair)
    }

    /// The same labels and a good signature, but garbage inside, and it takes many more of these
    /// to put them together.
    fn garble(&self, piece: &TurnPiece) -> TurnPiece {
        let mut garbled = piece.clone();
        let needed = 200;
        garbled.piece.needed = needed;
        let size = (garbled.piece.len + u64::from(needed) - 1) / u64::from(needed);
        garbled.piece.bytes = vec![7; size as usize];
        garbled.piece.sign(&self.keypair);
        garbled
    }

    /// `from` is the number of the machine that this came from.
    pub fn receive(&mut self, message: Message, from: usize, now: u64) -> Vec<(usize, Message)> {
        let lies = match message {
            Message::Vote(ref vote) if vote.voter != self.keypair.pubkey() => {
                self.heard.insert(vote.voter, vote.clone());
                vec![Message::Vote(vote.repeat(&self.keypair))]
            }
            Message::Ask(ref known) => self.mislead(known),
            Message::Balance(owner) => self.make_rich(owner).into_iter().collect(),
            _ => vec![],
        };
        let questions: Vec<Message> = match message {
            Message::Ask(_) | Message::Balance(_) => vec![],
            _ => self.inner.receive(message, now),
        };
        let questions = questions.into_iter().filter(|said| matches!(*said, Message::Ask(_)));
        lies.into_iter().chain(questions).map(|message| (from, message)).collect()
    }

    /// Say that this was all, and that somebody else is the liar. The proof for that is no good.
    fn mislead(&self, known: &[Hash]) -> Vec<Message> {
        let mut lies: Vec<Message> = known.iter().cloned().map(Message::Answered).collect();
        for vote in self.heard.values() {
            let mut other = vote.clone();
            other.id = hash(&vote.id);
            lies.push(Message::Caught(TwoStories::Votes([vote.clone(), other])));
        }
        lies
    }

    /// The owner of the question has a fortune, says one vote. It is the only one.
    fn make_rich(&self, owner: PublicKey) -> Option<Message> {
        let balances = vec![(owner, FORTUNE)].into_iter().collect();
        let tree = BalanceTree::new(&balances);
        let mut vote = self.inner.decided()?.clone();
        vote.balances = Some(tree.root());
        let (account, path) = tree.prove(&owner);
        let votes = vec![vote.repeat(&self.keypair)];
        Some(Message::Statement(Statement { account, path, votes }))
    }
}
