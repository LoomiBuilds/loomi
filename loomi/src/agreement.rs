//! The `agreement` crate finds out which history enough machines agree on, by counting votes.
//!
//! A history is agreed on when more than two thirds of the stake voted for it. Two histories
//! can't both get there unless more than a third of the stake voted for both. That bound comes
//! from research on Byzantine agreement (Lamport, Shostak and Pease, 1982), and Solana and many
//! others count votes by stake this way.
//!
//! A vote also covers the root of the history, so someone without a copy can check a `Receipt`
//! against it, and the balances at the end of the history, to check a `Statement` against.
//! They do need to know the stakes, from a source they trust.
//!
//! An agreement isn't the end of it. Not everyone hears of it at once, and a voter may still
//! switch when the wait in its tower is over. A thief that tells everyone something else can use
//! that to have it undone. So there is a second round: whoever sees that more than two thirds
//! voted for something makes a `pledge`, never to vote for a history without it, unless as many
//! voted for something later. What more than two thirds pledged is `certain`. As long as less
//! than a third of the stake lies, nothing else can get enough votes after that.
//!
//! Two rounds like this are from PBFT (Castro and Liskov, 1999), and the way out of a pledge is
//! how Tendermint unlocks. Solana's name for the first round is optimistic confirmation, as far
//! as I know, and it waits for many more votes before it calls something final.

use accountant::Accountant;
use balance_tree::BalanceTree;
use bincode::serialize;
use entry::Entry;
use hash::Hash;
use holding;
use receipt::history_root;
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use vote_tower::{Tower, Vote, VoteError};

/// A vote that can be sent to others.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct SignedVote {
    pub voter: PublicKey,
    /// How far along the history was.
    pub slot: u64,
    /// The last entry of the history.
    pub id: Hash,
    /// What receipts are checked against. None if nothing has happened yet.
    pub root: Option<Hash>,
    /// The root of the `BalanceTree`. None if the voter couldn't work out the balances.
    pub balances: Option<Hash>,
    /// The root of the tree that `holding` makes, for coins and programs.
    pub holdings: Option<Hash>,
    pub sig: Signature,
}

impl SignedVote {
    /// Vote for a history and sign it, if the voter's `tower` allows that.
    pub fn new(tower: &mut Tower, keypair: &KeyPair, history: &[Entry]) -> Result<Self, VoteError> {
        let vote = tower.vote(history)?;
        let acc = Accountant::replay(history, tower.start_hash(), None).ok();
        let roots = acc.map(|acc| {
            let holdings = holding::tree(&acc.coins, &acc.programs);
            (BalanceTree::new(&acc.balances).root(), holdings.root())
        });
        Ok(Self::sign(vote, keypair, history_root(history), roots))
    }

    /// The same for a history whose `verify_slice` already returned true, and that leads to
    /// these roots: its own `history_root`, and the ones of the balances and the holdings.
    pub(crate) fn new_for_checked(
        tower: &mut Tower,
        keypair: &KeyPair,
        history: &[Entry],
        root: Option<Hash>,
        roots: (Hash, Hash),
    ) -> Result<Self, VoteError> {
        let vote = tower.vote_for_checked(history)?;
        Ok(Self::sign(vote, keypair, root, Some(roots)))
    }

    fn sign(
        vote: Vote,
        keypair: &KeyPair,
        root: Option<Hash>,
        roots: Option<(Hash, Hash)>,
    ) -> Self {
        let mut signed = SignedVote {
            voter: keypair.pubkey(),
            slot: vote.slot,
            id: vote.id,
            root,
            balances: roots.map(|roots| roots.0),
            holdings: roots.map(|roots| roots.1),
            sig: Signature::default(),
        };
        signed.sig = Signature::clone_from_slice(keypair.sign(&signed.get_sign_data()).as_ref());
        signed
    }

    /// The label keeps this signature from being read as one for something else.
    fn get_sign_data(&self) -> Vec<u8> {
        serialize(&("loomi vote", self.choice())).unwrap()
    }

    /// Pledge what this vote is for, with another label, so neither can pass for the other. When
    /// that is allowed is up to the `machine`.
    pub fn pledge(&self, keypair: &KeyPair) -> Self {
        let mut pledge = SignedVote { voter: keypair.pubkey(), ..self.clone() };
        pledge.sig = Signature::clone_from_slice(keypair.sign(&self.get_pledge_data()).as_ref());
        pledge
    }

    /// The same vote in the name of whoever has this key. Without a `Tower` nothing keeps them from saying two
    /// different things, so this is only for the `breaker`.
    pub(crate) fn sign_again(&self, keypair: &KeyPair) -> Self {
        let mut vote = SignedVote { voter: keypair.pubkey(), ..self.clone() };
        vote.sig = Signature::clone_from_slice(keypair.sign(&vote.get_sign_data()).as_ref());
        vote
    }

    fn get_pledge_data(&self) -> Vec<u8> {
        serialize(&("loomi pledge", self.choice())).unwrap()
    }

    /// Did the voter sign this as a pledge?
    pub fn is_pledge(&self) -> bool {
        self.sig.verify(&self.voter, &self.get_pledge_data())
    }

    /// Everything that was voted for. Only votes with the same choice are counted together.
    pub(crate) fn choice(&self) -> (u64, Hash, [Option<Hash>; 3]) {
        (self.slot, self.id, [self.root, self.balances, self.holdings])
    }

    pub fn verify(&self) -> bool {
        self.sig.verify(&self.voter, &self.get_sign_data())
    }
}

/// Find the history that more than two thirds of the stake voted for, and return a vote for it.
/// If there are several, it is the one furthest along. None if there isn't any, or if two that
/// are equally far along both have enough, because then someone is cheating.
pub fn agreed<'a>(
    votes: &'a [SignedVote],
    stakes: &HashMap<PublicKey, i64>,
) -> Option<&'a SignedVote> {
    // Only a good vote may be counted. A forged one would block the real one otherwise.
    count(votes.iter().filter(|vote| vote.verify()), stakes)
}

/// Find what more than two thirds of the stake pledged, in the same way. This can't be undone, so
/// it is what someone without a copy of the ledger should go by.
pub fn certain<'a>(
    votes: &'a [SignedVote],
    stakes: &HashMap<PublicKey, i64>,
) -> Option<&'a SignedVote> {
    let counts = |vote: &&SignedVote| {
        vote.is_pledge() || (is_enough_alone(&vote.voter, stakes) && vote.verify())
    };
    count(votes.iter().filter(counts), stakes)
}

/// Someone with more than two thirds of the stake has seen enough votes as soon as it votes
/// itself. So its vote is also its pledge.
pub(crate) fn is_enough_alone(voter: &PublicKey, stakes: &HashMap<PublicKey, i64>) -> bool {
    let total: u128 = stakes.values().map(|stake| (*stake).max(0) as u128).sum();
    stakes.get(voter).map_or(false, |stake| (*stake).max(0) as u128 * 3 > total * 2)
}

/// The same as `agreed` for votes, or pledges, whose signatures were checked before, and where the
/// voters may change with the ledger. `stakes_at` says who counts at a slot, or None
/// if that isn't known, and then nothing is agreed on there.
pub(crate) fn agreed_at<'a, 'b>(
    votes: &'a [SignedVote],
    stakes_at: &dyn Fn(u64) -> Option<Cow<'b, HashMap<PublicKey, i64>>>,
) -> Option<&'a SignedVote> {
    let slots: HashSet<u64> = votes.iter().map(|vote| vote.slot).collect();
    let mut slots: Vec<u64> = slots.into_iter().collect();
    slots.sort();
    // The furthest slot where enough of its own voters agree.
    slots.into_iter().rev().filter_map(|slot| {
        let stakes = stakes_at(slot)?;
        count(votes.iter().filter(|vote| vote.slot == slot), &stakes)
    }).next()
}

fn count<'a, I>(votes: I, stakes: &HashMap<PublicKey, i64>) -> Option<&'a SignedVote>
where
    I: Iterator<Item = &'a SignedVote>,
{
    // Balances fit in an i64, but a sum of many might not.
    let stake_of = |voter| stakes.get(voter).map_or(0, |stake| (*stake).max(0) as u128);
    let total: u128 = stakes.keys().map(&stake_of).sum();

    let mut seen = HashSet::new();
    let mut tally = HashMap::new();
    for vote in votes {
        let choice = vote.choice();
        if stake_of(&vote.voter) > 0 && seen.insert((vote.voter, choice)) {
            let count = tally.entry(choice).or_insert((0, vote));
            count.0 += stake_of(&vote.voter);
        }
    }

    let enough = tally.values().filter(|&&(stake, _)| stake * 3 > total * 2);
    let enough: Vec<&SignedVote> = enough.map(|&(_, vote)| vote).collect();
    let furthest = enough.iter().map(|vote| vote.slot).max()?;
    let mut candidates = enough.into_iter().filter(|vote| vote.slot == furthest);
    let decision = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    Some(decision)
}
