//! The `turn` crate is what one machine writes when the `leader_schedule` says it may.
//!
//! Every turn is one entry and takes the same number of hashes. When a machine is off, nobody
//! writes its turn, and whoever writes next first has to do the hashes of the turns that were
//! missed. So skipping somebody costs as much time as waiting for them, and everyone can see
//! where the gaps are. Solana does this with the ticks of its Proof of History, as far as I know.
//!
//! That is only so for the first hundred in a row. If more were missed, it wasn't somebody who was
//! skipped, but everybody who was off. Then each of the others takes one hash, so that a network
//! that was off for days is back at once. It still counts every turn, so what came before and
//! after stays at its own time. This gives up something: a long silence costs a liar less
//! work than it did. What keeps one from being made up is that turns can't be ahead of the clock,
//! and that more than two thirds of the stake have to vote for it.
//!
//! Solana's leaders send their entries out bit by bit during their turn. Here a turn is
//! sent whole, when it is done.
//!
//! A leader can still sign two different turns with the same number. Each looks fine alone, so
//! it takes someone who has seen both to notice. See `two_stories`.

use bincode::serialize;
use checked::Signatures;
use entry::{next_hash, Entry};
use event::Event;
use hash::{hash, Hash};
use leader_schedule::LeaderSchedule;
use ledger::{next_ticks, verify_hashes};
use packed::{pack, unpack_up_to};
use piece::{join_bytes, root_of, split_again, split_bytes, Piece};
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};
use stamp::Stamps;

/// A history starts with two entries that say who has all the money. Turn 0 comes after them.
const OPENING_ENTRIES: usize = 2;

/// After this many missed turns in a row, the others are silent. See `Entry::new_silent`.
const LONG_GAP: u64 = 100;

/// Pieces are about this size, so that each fits in one packet nearly everywhere, see `wire`. The signatures,
/// the path to the root and the lock need more than 600 bytes of that too.
const PIECE_BYTES: usize = 680;

/// How many more pieces there are than it takes.
const SPARE_PIECES: u8 = 2;

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum TurnError {
    /// It was written after a different history than this one.
    DoesNotFollow,
    /// This turn is already over, or it hasn't come yet.
    WrongTime,
    /// Whoever has this turn didn't sign it, or it was changed after that.
    WrongLeader,
    /// It has too many hashes or too few, or leaves out turns that nobody took.
    WrongLength,
    /// Something was written into a turn that nobody took.
    NotTaken,
    /// Something in it is for another network, or it is too early or too late for it. See `stamp`.
    NotNow,
    /// The hashes were not really done, or an event in it isn't valid.
    BadHistory,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Turn {
    pub number: u64,
    /// The last entry of the history that this one continues.
    pub after: Hash,
    /// An empty entry for each turn that nobody took, and then the leader's own.
    pub entries: Vec<Entry>,
    pub sig: Signature,
}

impl Turn {
    /// Sign a turn. This checks nothing, so use `TurnRules::write` to make one that is right.
    pub fn new(leader: &KeyPair, number: u64, after: Hash, entries: Vec<Entry>) -> Self {
        let mut turn = Turn {
            number,
            after,
            entries,
            sig: Signature::default(),
        };
        turn.sig = Signature::clone_from_slice(leader.sign(&turn.get_sign_data()).as_ref());
        turn
    }

    /// A turn with these events and good hashes, whoever has it and whatever is in there. Only for the `breaker`.
    pub fn with_events(leader: &KeyPair, number: u64, after: Hash, events: Vec<Event>, num_hashes: u64) -> Self {
        let id = next_hash(&after, num_hashes, &events);
        Self::new(leader, number, after, vec![Entry { num_hashes, id, events }])
    }

    /// The last hash alone isn't enough to sign, because the same hashes can be divided over
    /// the entries in many ways. The label keeps this from being read as another signature.
    fn get_sign_data(&self) -> Vec<u8> {
        let entries = hash(&pack(&self.entries));
        sign_data(self.number, &self.after, &self.id(), &entries)
    }

    /// The id of its last entry, which is what a vote for this turn names.
    fn id(&self) -> Hash {
        self.entries.last().map_or(self.after, |entry| entry.id)
    }

    /// Cut the turn into pieces. More than half of them can get lost. `leader` has to be the
    /// one who signed the turn. None if the turn is too big to cut.
    pub fn cut(&self, leader: &KeyPair) -> Option<Vec<TurnPiece>> {
        let data = pack(&self.entries);
        let needed = (data.len() / PIECE_BYTES + 1).min(127) as u8;
        Some(self.label(split_bytes(data, needed, needed + SPARE_PIECES, leader)?))
    }

    /// Cut a turn again that came in pieces, to pass it on. `needed` and `sig` are what those
    /// pieces had. A leader may cut its turn into more pieces than `cut` does, so that number
    /// can't be worked out from the turn. If either is wrong, the pieces won't `verify`.
    pub fn cut_again(&self, needed: u8, sig: Signature) -> Option<Vec<TurnPiece>> {
        let extra = needed.checked_add(SPARE_PIECES)?;
        Some(self.label(split_again(pack(&self.entries), needed, extra, sig)?))
    }

    fn label(&self, pieces: Vec<Piece>) -> Vec<TurnPiece> {
        let id = self.id();
        let label = |piece| TurnPiece {
            number: self.number,
            after: self.after,
            id,
            sig: self.sig,
            piece,
        };
        pieces.into_iter().map(label).collect()
    }

    /// Put a turn back together. None if there aren't enough pieces of it yet, or if it wasn't
    /// cut the way `cut` does it. It can't make up for more than `missed` turns.
    pub fn rebuild(pieces: &[TurnPiece], leader: &PublicKey, missed: u64) -> Option<Self> {
        let first = pieces.first()?;
        let parts: Vec<Piece> = pieces.iter().map(|piece| piece.piece.clone()).collect();
        let data = join_bytes(&parts, leader)?;
        let entries = unpack_up_to(&data, missed)?;
        let needed = first.piece.needed;
        if root_of(data, needed, needed.checked_add(SPARE_PIECES)?)? != first.piece.root() {
            return None;
        }
        Some(Turn {
            number: first.number,
            after: first.after,
            entries,
            sig: first.sig,
        })
    }

    fn is_signed_by(&self, leader: &PublicKey) -> bool {
        self.sig.verify(leader, &self.get_sign_data())
    }
}

fn sign_data(number: u64, after: &Hash, id: &Hash, entries: &Hash) -> Vec<u8> {
    serialize(&("loomi turn", number, after, id, entries)).unwrap()
}

/// What a leader puts its name under: this number, after this entry, the id that it ends with,
/// and a hash of what is in it.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct SignedTurn {
    pub number: u64,
    pub after: Hash,
    pub id: Hash,
    pub batch: Hash,
    pub sig: Signature,
}

impl SignedTurn {
    pub fn verify_with(&self, leader: &PublicKey, signatures: &mut Signatures) -> bool {
        let signed = sign_data(self.number, &self.after, &self.id, &self.batch);
        signatures.verify(leader, &signed, &self.sig)
    }
}

/// A piece of a turn, with enough beside it to know where it goes.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct TurnPiece {
    pub number: u64,
    pub after: Hash,
    /// The id of the turn's last entry. So a machine can tell what the others voted for before
    /// it has all of it. `TurnRules::check` finds out if this is a lie.
    pub id: Hash,
    /// The signature of the whole turn.
    pub sig: Signature,
    pub piece: Piece,
}

impl TurnPiece {
    /// What a turn signature covers is the hash of its entries, and every piece has that too.
    /// So one piece is enough to see that the leader made a turn with this number.
    pub fn verify(&self, leader: &PublicKey) -> bool {
        self.verify_with(leader, &mut Signatures::default())
    }

    /// The same, for someone who may have seen other pieces of this turn. All of them share both
    /// signatures, so for the rest it only takes some hashing.
    pub fn verify_with(&self, leader: &PublicKey, signatures: &mut Signatures) -> bool {
        self.signed().verify_with(leader, signatures) && self.piece.verify_with(leader, signatures)
    }

    /// Sign this as it is now, as if there were no other pieces. Only for the `breaker`.
    pub(crate) fn sign_again(&mut self, leader: &KeyPair) {
        self.piece.sign(leader);
        let signed = sign_data(self.number, &self.after, &self.id, &self.piece.batch);
        self.sig = Signature::clone_from_slice(leader.sign(&signed).as_ref());
    }

    /// The part that the leader signed for the turn as a whole.
    pub fn signed(&self) -> SignedTurn {
        SignedTurn {
            number: self.number,
            after: self.after,
            id: self.id,
            batch: self.piece.batch,
            sig: self.sig,
        }
    }
}

/// What all machines have to agree on before they start.
pub struct TurnRules {
    pub schedule: LeaderSchedule,
    pub(crate) hashes_per_turn: u64,
    /// If there are these, whatever is written down has to have one.
    pub(crate) stamps: Option<Stamps>,
}

impl TurnRules {
    pub fn new(schedule: LeaderSchedule, hashes_per_turn: u64) -> Self {
        assert!(hashes_per_turn > 0, "a turn needs at least one hash");
        TurnRules {
            schedule,
            hashes_per_turn,
            stamps: None,
        }
    }

    /// May this be written down in this turn? That says nothing about signatures or money.
    pub fn allows(&self, event: &Event, turn: u64) -> bool {
        self.stamps.as_ref().map_or(true, |stamps| stamps.allows(event, turn))
    }

    /// The first turn that isn't in this history. None if the history has no opening.
    pub fn next_turn(history: &[Entry]) -> Option<u64> {
        history.len().checked_sub(OPENING_ENTRIES).map(|n| n as u64)
    }

    /// Continue a history with `events`, and make up for every turn that was missed before
    /// this one. None if the turn is over, or belongs to someone else. The events should have
    /// been accepted by an `Accountant`, or the others will refuse them.
    pub fn write(
        &self,
        history: &[Entry],
        leader: &KeyPair,
        number: u64,
        events: Vec<Event>,
    ) -> Option<Turn> {
        let missed = self.missed(history, number)?;
        if self.schedule.leader(number) != leader.pubkey() {
            return None;
        }
        self.write_after(history, missed, leader, number, events)
    }

    /// An empty entry for each turn after this history that nobody took before `number`.
    pub(crate) fn missed(&self, history: &[Entry], number: u64) -> Option<Vec<Entry>> {
        let missed = number.checked_sub(Self::next_turn(history)?)?;
        let after = history.last()?.id;
        let mut entries = next_ticks(&after, self.hashes_per_turn, missed.min(LONG_GAP) as usize);
        let mut start = entries.last().map_or(after, |entry| entry.id);
        for _ in LONG_GAP..missed {
            let silent = Entry::new_silent(&start);
            start = silent.id;
            entries.push(silent);
        }
        Some(entries)
    }

    /// The same as `write`, for whoever has the `missed` entries already, and knows that it is this
    /// leader's turn.
    pub(crate) fn write_after(
        &self,
        history: &[Entry],
        missed: Vec<Entry>,
        leader: &KeyPair,
        number: u64,
        events: Vec<Event>,
    ) -> Option<Turn> {
        let after = history.last()?.id;
        let mut entries = missed;
        let start = entries.last().map_or(after, |entry| entry.id);
        entries.push(Entry {
            num_hashes: self.hashes_per_turn,
            id: next_hash(&start, self.hashes_per_turn, &events),
            events,
        });
        Some(Turn::new(leader, number, after, entries))
    }

    /// Can this turn be added to the end of `history`? That has to be a history that was
    /// checked before. `latest` is the turn it is now, by the caller's own clock.
    ///
    /// Hashing is the slow part, so it comes last. By then only the real leader could have
    /// sent this, and there are no more hashes in it than the time that went by allows.
    /// Whether everyone had the money they spent is for `Accountant::replay` to say.
    pub fn check(&self, history: &[Entry], turn: &Turn, latest: u64) -> Result<(), TurnError> {
        let next = Self::next_turn(history).ok_or(TurnError::DoesNotFollow)?;
        let last = history.last().ok_or(TurnError::DoesNotFollow)?.id;
        let are_good = |events: &[&Event]| events.iter().all(|event| event.verify());
        self.check_with(next, &last, turn, latest, are_good)
    }

    /// The same without the history itself. All that matters is its `next_turn` and the id of its
    /// `last` entry, so this takes as long for a long history as for a short one.
    ///
    /// Someone who calls this may have checked some of the events before, or can check many at
    /// once. `are_good` has to say whether `Event::verify` would be true for all of them.
    pub fn check_with<F>(
        &self,
        next: u64,
        last: &Hash,
        turn: &Turn,
        latest: u64,
        are_good: F,
    ) -> Result<(), TurnError>
    where
        F: FnOnce(&[&Event]) -> bool,
    {
        self.check_from(&self.schedule.leader(turn.number), next, last, turn, latest, are_good)
    }

    /// The same when somebody else worked out who the `leader` has to be. Where the voters change
    /// with the ledger, that depends on the history that this turn follows.
    pub(crate) fn check_from<F>(
        &self,
        leader: &PublicKey,
        next: u64,
        last: &Hash,
        turn: &Turn,
        latest: u64,
        are_good: F,
    ) -> Result<(), TurnError>
    where
        F: FnOnce(&[&Event]) -> bool,
    {
        if *last != turn.after {
            return Err(TurnError::DoesNotFollow);
        }
        if turn.number < next || turn.number > latest {
            return Err(TurnError::WrongTime);
        }
        if !turn.is_signed_by(leader) {
            return Err(TurnError::WrongLeader);
        }

        let missed = turn.number - next;
        let is_late = |i: usize| i as u64 >= LONG_GAP && (i as u64) < missed;
        let right_length = |(i, entry): (usize, &Entry)| {
            if is_late(i) {
                entry.is_silent(&turn.entries[i - 1].id)
            } else {
                entry.num_hashes == self.hashes_per_turn
            }
        };
        // The number of entries is one more than the missed turns, for the leader's own.
        if turn.entries.len().checked_sub(1).map(|n| n as u64) != Some(missed)
            || !turn.entries.iter().enumerate().all(right_length)
        {
            return Err(TurnError::WrongLength);
        }
        if !turn.entries[..missed as usize].iter().all(|entry| entry.events.is_empty()) {
            return Err(TurnError::NotTaken);
        }
        let events: Vec<&Event> = turn.entries.iter().flat_map(|entry| &entry.events).collect();
        if !events.iter().all(|event| self.allows(event, turn.number)) {
            return Err(TurnError::NotNow);
        }
        if !verify_hashes(&turn.entries, &turn.after) || !are_good(&events) {
            return Err(TurnError::BadHistory);
        }
        Ok(())
    }
}
