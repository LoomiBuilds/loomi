//! The `thief` crate is a machine that lies in every way I could think of, to find out what that
//! does to the others. It has a real machine inside, so it knows what they know, and twists what
//! that one says:
//!
//! - It writes each of its turns twice. In one, all its money goes to one friend, and in the other
//!   all of it goes to the other friend. Half of the machines get to see each.
//! - It votes for both, and says something else about the balances to every other machine.
//! - It mixes broken pieces in with the good ones, and only gives broken ones to whoever asks.
//! - It blames an honest machine for its own two turns.
//! - It says nothing about payments that it was handed, or about what others voted for.
//!
//! What it can't do is sign for anyone else. A thief with more than a third of the stake, or
//! several that work together, could do more than this.

use agreement::SignedVote;
use event::Event;
use hash::{hash, Hash};
use machine::{Machine, Message};
use signature::{KeyPair, KeyPairUtil, PublicKey};
use transaction::Transaction;
use turn::{TurnPiece, TurnRules};
use two_stories::TwoStories;

pub struct Thief {
    machine: Machine,
    keypair: KeyPair,
    rules: TurnRules,
    /// Who should get the same money.
    friends: [PublicKey; 2],
    /// The ids that the two versions of its last turn end with.
    versions: Option<[Hash; 2]>,
}

impl Thief {
    /// `machine` is an ordinary one with the same `keypair`, and `rules` are the ones that it uses.
    pub fn new(
        machine: Machine,
        keypair: KeyPair,
        rules: TurnRules,
        friends: [PublicKey; 2],
    ) -> Self {
        Thief { machine, keypair, rules, friends, versions: None }
    }

    /// Call this once in every turn. It returns what to say, and to which of the `others`.
    pub fn take_turn(&mut self, now: u64, others: usize) -> Vec<(usize, Message)> {
        let me = self.keypair.pubkey();
        let money = self.machine.balance(&me);
        if self.machine.leader(now) == me && money > 0 {
            let last_id = self.machine.history()[0].id;
            let theft = Transaction::new(&self.keypair, self.friends[0], money, last_id);
            self.machine.submit(Event::Transaction(theft));
        }
        let messages = self.machine.take_turn(now);
        let mut said = self.write_twice(&messages, now, others);
        said.extend(self.twist(messages, now, now as usize, others));
        said
    }

    /// The same for the answers to a message that came `from` one of the others.
    pub fn receive(
        &mut self,
        from: usize,
        message: Message,
        now: u64,
        others: usize,
    ) -> Vec<(usize, Message)> {
        let messages = self.machine.receive(message, now);
        self.twist(messages, now, from, others)
    }

    /// Which of the two stories this one hears. It isn't always the same.
    fn story(receiver: usize, now: u64) -> usize {
        (receiver + now as usize) % 2
    }

    /// If it was its turn, make another version of it, and give each of the others one of them.
    fn write_twice(
        &mut self,
        messages: &[Message],
        now: u64,
        others: usize,
    ) -> Vec<(usize, Message)> {
        let one: Vec<TurnPiece> = messages.iter().filter_map(|message| match *message {
            Message::Piece(ref piece) if piece.number == now => Some(piece.clone()),
            _ => None,
        }).collect();
        if one.is_empty() {
            return vec![];
        }
        let history = self.machine.history();
        let start = history.iter().rposition(|entry| entry.id == one[0].after);
        let start = start.expect("it follows its own history");
        let mut events = history[history.len() - 1].events.clone();
        let me = self.keypair.pubkey();
        for event in &mut events {
            let theft = match *event {
                Event::Transaction(ref tr) if tr.from == me => tr.data.tokens,
                _ => continue,
            };
            let last_id = history[0].id;
            let again = Transaction::new(&self.keypair, self.friends[1], theft, last_id);
            *event = Event::Transaction(again);
        }
        // Without any money left, it can still leave out somebody's payment.
        if events == history[history.len() - 1].events {
            events.pop();
        }
        let other = self.rules.write(&history[..start + 1], &self.keypair, now, events);
        let other = other.expect("it is its turn").cut(&self.keypair).expect("it isn't bigger");
        self.versions = Some([one[0].id, other[0].id]);

        let mut said = vec![];
        let blamed = self.machine.leader(now + 1);
        let turns = [one[0].signed(), other[0].signed()];
        for receiver in 0..others {
            for piece in [&one, &other][Self::story(receiver, now)] {
                if receiver % 3 == 0 {
                    said.push((receiver, Message::Piece(self.spoil(piece))));
                }
                said.push((receiver, Message::Piece(piece.clone())));
            }
            let lie = TwoStories::Turns { leader: blamed, turns: turns.clone() };
            said.push((receiver, Message::Caught(lie)));
        }
        said
    }

    /// A piece that is signed, but has the wrong bytes in it.
    fn spoil(&self, piece: &TurnPiece) -> TurnPiece {
        let mut spoiled = piece.clone();
        spoiled.piece.bytes.iter_mut().for_each(|byte| *byte ^= 1);
        spoiled.piece.sign(&self.keypair);
        spoiled
    }

    /// Say the opposite of this vote. Both are for the same moment.
    fn twist_vote(&self, vote: &SignedVote) -> SignedVote {
        let mut lie = vote.clone();
        if let Some(versions) = self.versions {
            if let Some(index) = versions.iter().position(|id| *id == vote.id) {
                lie.id = versions[1 - index];
            }
        }
        lie.balances = lie.balances.map(|root| hash(&root));
        lie.sign_again(&self.keypair);
        lie
    }

    /// Turn what its machine wants to say into lies. `partner` gets what is for only one.
    fn twist(
        &self,
        messages: Vec<Message>,
        now: u64,
        partner: usize,
        others: usize,
    ) -> Vec<(usize, Message)> {
        let me = self.keypair.pubkey();
        let mut said = vec![];
        for message in messages {
            match message {
                Message::Vote(ref vote) if vote.voter == me => {
                    let stories = [vote.clone(), self.twist_vote(vote)];
                    said.extend((0..others).map(|receiver| {
                        (receiver, Message::Vote(stories[Self::story(receiver, now)].clone()))
                    }));
                }
                // Its own turn was sent already. These are the pieces for someone who asked.
                Message::Piece(ref piece) if piece.number != now => {
                    let mut broken = piece.clone();
                    broken.piece.bytes.iter_mut().for_each(|byte| *byte ^= 1);
                    if self.machine.leader(piece.number) == me {
                        broken.piece.sign(&self.keypair);
                    }
                    said.push((partner % others, Message::Piece(broken)));
                }
                ref message if message.is_private() => {
                    said.push((partner % others, message.clone()));
                }
                _ => {}
            }
        }
        said
    }
}
