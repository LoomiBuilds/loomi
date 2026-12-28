//! The `liar` crate makes a machine tell two stories, once. It is only there to try what the others do then. The program
//! `machine` doesn't use it, and has no way to lie.
//!
//! Until its hour comes it is a machine like any other. Then it waits for a turn of its own, and writes that twice. In
//! one version it pays somebody nearly all it has, and in the other it pays the same money to somebody else. Half of
//! the first machines hear one version, and the other half the other. Both have a good signature, so whoever hears
//! only one can't tell. See `two_stories` for how they find out.
//!
//! It goes on after the turn is over until somebody on each side has answered. If one side never hears its version,
//! there is only one story, and nobody could find anything.
//!
//! What it tells them goes straight there, also if it has a bad line otherwise, see `weather`.

use bincode::serialize;
use event::Event;
use hash::Hash;
use home::Home;
use leader_schedule::LeaderSchedule;
use machine::{Machine, Message};
use node::PAUSE;
use price::period_in;
use signature::{KeyPairUtil, PublicKey};
use stamp::Stamps;
use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};
use std::net::UdpSocket;
use std::thread::sleep;
use std::time::{Duration, Instant};
use transaction::Transaction;
use turn::{Turn, TurnRules};
use wire::{Sender, Wire};

/// How often it says each version in that turn. A packet can get lost, and so can the first one to a machine that
/// it has no line to.
const SAY_AGAIN: Duration = Duration::from_millis(150);

/// Whoever answers has a line to it, and heard it once this many more times were said. And it gives up if one side is
/// silent for so many turns.
const TIMES: usize = 4;
const LONGEST: u64 = 40;

/// What it did.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Lie {
    /// The turn that it wrote twice.
    pub turn: u64,
    /// How much each of the two should get.
    pub tokens: i64,
}

/// Switch this machine on, and lie in its first good turn from `from` on. `before` hears of it before anybody else
/// does. If that fails, nothing happens. When this comes back, the machine is off again and that turn is over. The error
/// is `TimedOut` if one of the two versions wasn't heard by anybody.
pub fn lie_once<F, G>(home: &Home, from: u64, to: [PublicKey; 2], before: F, tell: G) -> Result<Lie>
where
    F: FnOnce(&Lie) -> Result<()>,
    G: FnMut(String),
{
    let (invitation, key) = (home.invitation()?, home.key()?);
    let (network, clock, me) = (&invitation.network, invitation.clock(), key.pubkey());
    let period = network.opening.get(1).map_or(1, period_in);
    let now = || clock.turn().unwrap_or(0);
    let node = home.start(false, tell)?;
    let (turn, tokens, schedule) = loop {
        sleep(PAUSE);
        let next = now() + 1;
        if next < from || next % period == 0 {
            continue;
        }
        if let Some((tokens, schedule)) = node.look(|machine| chance(machine, &me, next, &network.seed, network.price())) {
            break (next, tokens, schedule);
        }
    };
    let machine = node.stop();

    let stamps = Stamps::with_period(&network.seed, &network.stakes(), period);
    let rules = TurnRules::new(schedule, network.hashes_per_turn);
    let versions: Option<Vec<Turn>> = to.iter().map(|to| {
        let payment = Transaction::new(&key, *to, tokens, stamps.make(turn));
        rules.write(machine.history(), &key, turn, vec![Event::Transaction(payment)])
    }).collect();
    let versions = versions.ok_or_else(|| Error::new(ErrorKind::Other, "it can't write this turn"))?;
    // With a bad line, somebody else still has the socket for a moment after the machine is off.
    let socket = loop {
        match UdpSocket::bind(home.card().address) {
            Err(ref err) if err.kind() == ErrorKind::AddrInUse && now() < turn => sleep(PAUSE),
            socket => break socket?,
        }
    };
    socket.set_read_timeout(Some(PAUSE))?;
    let lie = Lie { turn, tokens };
    before(&lie)?;

    let others: Vec<_> = invitation.machines.iter().filter(|card| card.key != me).collect();
    let wire = Wire::locked(socket, machine.me());
    wire.set_members(others.iter().map(|card| card.key).collect());
    while now() < turn {
        sleep(PAUSE);
    }
    let mut buffer = vec![0; 65_536];
    let halves: Vec<_> = others.chunks((others.len() + 1) / 2).collect();
    // How often it told each of them since they answered.
    let mut told: HashMap<PublicKey, usize> = HashMap::new();
    let is_heard = |told: &HashMap<PublicKey, usize>| halves.iter().all(|half| {
        half.iter().any(|card| told.get(&card.key).map_or(false, |times| *times >= TIMES))
    });
    while now() == turn || !is_heard(&told) {
        if now() > turn + LONGEST {
            return Err(Error::new(ErrorKind::TimedOut, "nobody heard one of its two stories"));
        }
        told.values_mut().for_each(|times| *times += 1);
        for (version, half) in versions.iter().zip(&halves) {
            for piece in version.cut(&key).unwrap_or_default() {
                let bytes = serialize(&Message::Piece(piece)).unwrap();
                half.iter().for_each(|card| drop(wire.send(&bytes, card.address, Some(card.key))));
            }
        }
        // What the others say doesn't matter now, but without their answers there is no line to them.
        let again = Instant::now();
        while again.elapsed() < SAY_AGAIN {
            if let Ok((_, _, Sender::Machine(key))) = wire.receive(&mut buffer) {
                told.entry(key).or_insert(0);
            }
        }
    }
    Ok(lie)
}

/// Can it lie in the turn `next`? Then this is how much it could pay twice, and who has which turn.
fn chance(
    machine: &Machine,
    me: &PublicKey,
    next: u64,
    seed: &Hash,
    price: u64,
) -> Option<(i64, LeaderSchedule)> {
    // The turn before has to be here already, or hardly anybody would go on from what it writes.
    if machine.leader(next) != *me || TurnRules::next_turn(machine.history())? != next {
        return None;
    }
    // Something is left for a fee that went up. It has to be more than half, or it could really pay both.
    let (balance, spare) = (machine.balance(me), 2 * price as i64);
    let tokens = balance.checked_sub(spare).filter(|tokens| *tokens > spare)?;
    let stakes: HashMap<PublicKey, i64> = machine.staked().into_iter().map(|key| (key, machine.stake(&key))).collect();
    LeaderSchedule::new(&stakes, *seed).map(|schedule| (tokens, schedule))
}
