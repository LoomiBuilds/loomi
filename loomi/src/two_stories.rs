//! The `two_stories` crate shows that a machine told two different stories, in a way that nobody
//! has to take on trust.
//!
//! A leader who wants to spend the same money twice can write a turn twice, and send one version
//! to some machines and the other to the rest. A voter can sign for two histories at the same
//! point. Every message looks honest alone. But each has a signature on it, so the two next to
//! each other are proof. An honest machine never signs such a pair, and nobody else can make one.
//!
//! This is called equivocation. Networks like Ethereum's take away part of what such a machine
//! has at stake, and Solana collects the same kind of proof, as far as I know. Here it goes into the
//! ledger as an `Event::Caught`, and the machine loses its stake, see `stake_book`. Before that is
//! written down it doesn't change what machines agree on, because not all of them hear of it at the same
//! moment.
//!
//! In Ethereum a vote names two points, and one that goes around an earlier one is proof too. Here a
//! vote names only one, so there is nothing to go around. A machine that switches to another history
//! too soon breaks its word as well, but its signatures alone don't show that.
//!
//! What a machine signs doesn't say which ledger it is for. So a key should be used for one
//! ledger only, or an honest pair of turns from two ledgers would look like two stories, and cost it
//! its stake.

use agreement::SignedVote;
use checked::Signatures;
use signature::PublicKey;
use turn::SignedTurn;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum TwoStories {
    /// Two turns with the same number.
    Turns {
        leader: PublicKey,
        turns: [SignedTurn; 2],
    },
    /// Two votes that say something else about the same point in the history.
    Votes([SignedVote; 2]),
    /// Two pledges like that. An honest machine makes only one for each point.
    Pledges([SignedVote; 2]),
}

impl TwoStories {
    /// Put two turns of the same leader next to each other. None if they aren't two stories.
    pub fn from_turns(leader: PublicKey, one: &SignedTurn, other: &SignedTurn) -> Option<Self> {
        let turns = [one.clone(), other.clone()];
        Some(TwoStories::Turns { leader, turns }).filter(|stories| stories.verify())
    }

    /// The same for two votes.
    pub fn from_votes(one: &SignedVote, other: &SignedVote) -> Option<Self> {
        Some(TwoStories::Votes([one.clone(), other.clone()])).filter(|stories| stories.verify())
    }

    /// The same for two pledges.
    pub fn from_pledges(one: &SignedVote, other: &SignedVote) -> Option<Self> {
        Some(TwoStories::Pledges([one.clone(), other.clone()])).filter(|stories| stories.verify())
    }

    /// The machine that this is about.
    pub fn liar(&self) -> PublicKey {
        match *self {
            TwoStories::Turns { leader, .. } => leader,
            TwoStories::Votes(ref votes) | TwoStories::Pledges(ref votes) => votes[0].voter,
        }
    }

    /// Did it really sign both, and can't both be true? Anyone can check this without a copy of
    /// the ledger.
    pub fn verify(&self) -> bool {
        match *self {
            TwoStories::Turns { ref leader, turns: [ref one, ref other] } => {
                let mut signatures = Signatures::default();
                one.number == other.number
                    && (one.after, one.id, one.batch) != (other.after, other.id, other.batch)
                    && one.verify_with(leader, &mut signatures)
                    && other.verify_with(leader, &mut signatures)
            }
            TwoStories::Votes([ref one, ref other]) => {
                one.voter == other.voter && one.slot == other.slot
                    && one.choice() != other.choice() && one.verify() && other.verify()
            }
            TwoStories::Pledges([ref one, ref other]) => {
                one.voter == other.voter && one.slot == other.slot
                    && one.choice() != other.choice() && one.is_pledge() && other.is_pledge()
            }
        }
    }
}
