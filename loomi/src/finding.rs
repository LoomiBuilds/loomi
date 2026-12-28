//! The `finding` crate says in plain words what a machine found wrong with something that it was sent.
//! It never uses such a thing, with or without this. But the owner should hear of it, and a machine
//! that is new should know whom not to ask first.
//!
//! There are two kinds of blame. A signature that doesn't fit is the fault of whoever sent it, because
//! an honest machine checks that before it passes something on. A turn with a good signature that
//! breaks the rules is the fault of whoever signed it, and the sender may know nothing about it.
//!
//! The address on a packet can be made up, so somebody else could make an honest machine look
//! like a liar here. That is why nobody is thrown out for this. It only is asked last for a while.
//!
//! Only machines on the list of `neighbours` are named, and never the address of a wallet.

use signature::PublicKey;
use spelled;
use std::mem;
use std::net::SocketAddr;
use turn::TurnError;

/// Nobody reads more than this, and a crowd that comes and goes could fill up the memory.
const MAX_TOLD: usize = 1_000;

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Finding {
    /// A part of this turn isn't signed by the machine whose turn it was.
    NotSigned { turn: u64 },
    /// A vote in the name of this machine, which it didn't sign.
    NotVoted { voter: PublicKey },
    /// Whoever had this turn did sign it, but it breaks the rules. None if its pieces don't fit
    /// together.
    BadTurn { turn: u64, leader: PublicKey, why: Option<TurnError> },
    /// The same for one that does something that isn't allowed, such as spending money that isn't
    /// there.
    Impossible { turn: u64, leader: PublicKey },
    /// It had this many turns that the votes of the others weren't for, and went over to theirs.
    Left { turns: usize },
    /// Something broke the thread that listens, and there is a new one now. That is a mistake in this program,
    /// whoever sent it.
    Deaf,
}

impl Finding {
    pub fn blames_sender(&self) -> bool {
        match *self {
            Finding::NotSigned { .. } | Finding::NotVoted { .. } => true,
            _ => false,
        }
    }

    /// Is it the same kind of thing about the same machine?
    fn is_like(&self, other: &Finding) -> bool {
        match (self, other) {
            (Finding::NotSigned { .. }, Finding::NotSigned { .. }) => true,
            (Finding::NotVoted { .. }, Finding::NotVoted { .. }) => true,
            (Finding::BadTurn { leader, .. }, Finding::BadTurn { leader: other, .. }) => leader == other,
            (Finding::Impossible { leader, .. }, Finding::Impossible { leader: other, .. }) => {
                leader == other
            }
            (Finding::Deaf, Finding::Deaf) => true,
            _ => false,
        }
    }

    fn explain(&self) -> String {
        match *self {
            Finding::NotSigned { turn } => format!("something that should be turn {}, but the \
                machine that had this turn never signed it", turn),
            Finding::NotVoted { ref voter } => format!("a vote in the name of {}, who never signed \
                it", spelled::open(voter)),
            Finding::BadTurn { turn, ref leader, ref why } => {
                let why = match *why {
                    Some(TurnError::BadHistory) => "it doesn't follow from what was before it, or \
                        something in it isn't signed",
                    Some(TurnError::WrongLength) | Some(TurnError::NotTaken) => "it lies about how \
                        much time went by",
                    Some(TurnError::NotNow) => "something in it is for another network, or it is \
                        too early or too late for it",
                    Some(_) => "it isn't where it should be",
                    None => "its pieces don't fit together",
                };
                format!("{} signed turn {}, but {}. it isn't used", spelled::open(leader), turn, why)
            }
            Finding::Impossible { turn, ref leader } => format!("{} signed turn {}, but something in \
                it can't be done, such as spending money that isn't there. it isn't used",
                spelled::open(leader), turn),
            Finding::Left { turns } => format!("it had {} turns that the others didn't vote for. so \
                it left those, and went over to theirs", turns),
            Finding::Deaf => "the part of it that listens broke, and was started again. whatever came in at \
                that moment is lost, and nothing else. this should never happen, so please tell whoever \
                makes this program".to_string(),
        }
    }
}

/// What was found, and at which machine if that one is to blame.
#[derive(Default)]
pub struct Findings {
    told: Vec<(Option<SocketAddr>, Finding)>,
    new: Vec<(Option<SocketAddr>, Finding)>,
}

impl Findings {
    /// The same kind of thing from the same machine counts once.
    pub fn add(&mut self, from: Option<SocketAddr>, finding: Finding) {
        let is_known = |(who, other): &(Option<SocketAddr>, Finding)| {
            *who == from && other.is_like(&finding)
        };
        if self.told.len() < MAX_TOLD && !self.told.iter().any(is_known) {
            self.told.push((from, finding.clone()));
            self.new.push((from, finding));
        }
    }

    /// Everything since the last time.
    pub fn take(&mut self) -> Vec<(Option<SocketAddr>, Finding)> {
        mem::replace(&mut self.new, vec![])
    }
}

/// A line for whoever runs the machine.
pub fn explain(from: &Option<SocketAddr>, finding: &Finding) -> String {
    match *from {
        Some(ref from) => format!("the machine at {} sent {}. it isn't used, and the others are asked \
            first from now on", from, finding.explain()),
        None => finding.explain(),
    }
}
