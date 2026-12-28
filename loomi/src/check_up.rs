//! The `check_up` crate says how a saved ledger is doing, for someone who isn't running it. It does
//! everything again that the machines did: the hashes, the signatures, the proofs of the hidden
//! payments, and who had how much. So nobody has to be believed, not even whoever owns the file.
//! For what the machines agreed on it looks at their votes.
//!
//! This only reads. It doesn't cut off a turn that was never finished, and it doesn't put broken
//! files aside, because a machine may be using them right now. It also learns nothing about
//! hidden payments that anyone else with a copy couldn't.
//!
//! In 2018, Solana made a tool that goes through a saved ledger too (`solana-ledger-tool`).

use entry::Entry;
use event::Event;
use ledger_file::Damage;
use threads::threads;

/// What there is of the votes that go with a ledger.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum KeptVotes {
    Nothing,
    /// The file is damaged, or it is about another ledger.
    Unreadable,
    Good,
}

/// A turn that isn't damaged, but isn't true either.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Untrue {
    pub place: u64,
    pub number: u64,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct CheckUp {
    /// How the history goes, as far as it can be followed from the opening.
    pub history: Vec<Entry>,
    /// How many entries of that are the opening.
    pub opening: usize,
    /// How many turns there are that are signed by their leader and follow another one.
    pub turns: usize,
    /// How many of those aren't in the history.
    pub left_out: usize,
    /// Good turns that come after one that is missing.
    pub loose: usize,
    pub damage: Vec<Damage>,
    /// For each damage, the numbers of the good turns next to it in the file.
    pub around: Vec<(Option<u64>, Option<u64>)>,
    pub untrue: Vec<Untrue>,
    pub unfinished: u64,
    pub votes: KeptVotes,
    /// The first turn with rules that this program doesn't know, their version, and how many turns there
    /// are from there on. It can't check those, so it says nothing about them.
    pub unknown: Option<(u64, u32, usize)>,
    /// The last turn that the votes settle, and whether the history gets there.
    pub settled: Option<(u64, bool)>,
    pub hidden_total: u64,
}

impl CheckUp {
    /// Is there nothing to mend? A turn that was cut off at the end doesn't count, because no
    /// machine ever voted for that one. Nor does it count if there are no votes at all. If there are turns
    /// with `unknown` rules, this is only about the ones before them.
    pub fn is_whole(&self) -> bool {
        self.damage.is_empty() && self.untrue.is_empty() && self.loose == 0
            && self.votes != KeptVotes::Unreadable
            && self.settled.map_or(true, |(turn, is_here)| is_here || self.is_unknown(turn))
    }

    /// Does this turn have rules that this program doesn't know?
    fn is_unknown(&self, turn: u64) -> bool {
        self.unknown.map_or(false, |(first, _, _)| turn >= first)
    }

    /// The same in plain words.
    pub fn explain(&self) -> Vec<String> {
        let mut lines = vec![];
        let events = || self.history[self.opening..].iter().flat_map(|entry| &entry.events);
        let is_private = |event: &&Event| match **event {
            Event::HiddenPayment { .. } | Event::AddressedPayment { .. } => true,
            Event::RingPayment { .. } => true,
            _ => false,
        };
        let private = events().filter(is_private).count();
        lines.push(match self.history.len() - self.opening {
            0 => "the history has only its opening, and no turns".to_string(),
            turns => format!(
                "the history goes up to turn {}. every hash, signature and proof in it was done \
                 again and is right, and nobody spent what they didn't have", turns - 1
            ),
        });
        lines.push(format!(
            "things written in it: {}. private payments among them: {}. how much those were for \
             can't be seen here either, only that {} is hidden in all",
            events().count(), private, threads(self.hidden_total).trim_end_matches(" threads")
        ));
        if self.left_out > 0 {
            lines.push(format!(
                "{} more turns are in the file, but not in this history. the machines went on with \
                 others, or something in them wasn't allowed", self.left_out
            ));
        }
        for (damage, around) in self.damage.iter().zip(&self.around) {
            let between = match *around {
                (Some(before), Some(after)) => format!("between turn {} and turn {}", before, after),
                (Some(before), None) => format!("after turn {}", before),
                (None, Some(after)) => format!("before turn {}", after),
                (None, None) => "and there is no good turn in the file".to_string(),
            };
            lines.push(if damage.bytes > 0 {
                format!("damaged: {} bytes from byte {} on, {}", damage.bytes, damage.place, between)
            } else {
                format!("missing: something was taken out at byte {}, {}", damage.place, between)
            });
        }
        for untrue in &self.untrue {
            lines.push(format!(
                "not true: turn {} at byte {} isn't damaged, but its leader didn't sign it like \
                 this, or something in it isn't valid", untrue.number, untrue.place
            ));
        }
        if let Some((first, version, count)) = self.unknown {
            lines.push(format!(
                "from turn {} on, version {} of the rules counts, and this program doesn't know it. so \
                 it can't say whether the {} turns from there on are right", first, version, count
            ));
        }
        if self.loose > 0 {
            lines.push(format!(
                "{} good turns come after what is missing. they can be used again when that is \
                 back", self.loose
            ));
        }
        if self.unfinished > 0 {
            lines.push(format!(
                "at the end are {} bytes of a turn that was never finished. that happens when a \
                 machine is stopped while it writes, or if it is writing right now", self.unfinished
            ));
        }
        lines.push(match (self.votes, self.settled) {
            (KeptVotes::Nothing, _) => {
                "there are no votes next to it, so it doesn't show what was settled".to_string()
            }
            (KeptVotes::Unreadable, _) => {
                "the votes next to it are damaged, or they are for another ledger".to_string()
            }
            (_, None) if self.unknown.is_some() => {
                "the votes next to it are for turns that this program doesn't know the rules of".to_string()
            }
            (_, Some((turn, false))) if self.is_unknown(turn) => format!(
                "the machines settled turn {}, and this program can't check up to there", turn
            ),
            (_, None) => "the votes next to it aren't enough to settle anything".to_string(),
            (_, Some((turn, true))) => format!(
                "more than two thirds of the machines settled it up to turn {}, and their \
                 signatures are right", turn
            ),
            (_, Some((turn, false))) => format!(
                "missing: the machines settled turn {}, and this history doesn't have it", turn
            ),
        });
        lines.push(if self.is_whole() && self.unknown.is_some() {
            "the part that this program can check is whole. get its new version to check the rest"
                .to_string()
        } else if self.is_whole() {
            "this ledger is whole".to_string()
        } else {
            "this ledger is not whole. a machine can keep the good turns and ask others for the \
             rest".to_string()
        });
        lines
    }
}
