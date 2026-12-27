//! The `hard_day` crate plans what goes wrong in a network, and when. All of it comes from one number, see `dice`.
//! `long-run` does it to real machines, and people who don't know the plan use the network in the meantime.
//!
//! It also says when the network has to go on in spite of it: while more than two thirds of the stake is on, and
//! can hear each other. At all other times nothing can be settled, and nothing should be. How much stake each has
//! isn't in the plan, because people decide that. So whoever asks has to say it, see `judge::who_counts`.

use dice::Dice;
use std::net::SocketAddr;
use weather::{Cut, Weather};

/// Nothing breaks before this turn, so everyone can start.
const CALM: u64 = 20;

/// Newcomers don't come before this turn.
const FIRST_JOIN: u64 = 5;

/// This machine is killed in the turn `from`, and started again in the turn `to`.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Crash {
    pub machine: usize,
    pub from: u64,
    /// How far into the turn, in thousandths of it. It can be writing something then.
    pub after: u64,
    pub to: u64,
}

/// The machines on this side can't hear the others, and the others can't hear them.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Split {
    pub side: Vec<usize>,
    pub from: u64,
    pub to: u64,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Plan {
    pub number: u64,
    /// After this one nothing breaks any more, and everything is on.
    pub turns: u64,
    pub crashes: Vec<Crash>,
    pub splits: Vec<Split>,
    /// In this turn each machine is started for the first time.
    pub joins: Vec<u64>,
    voters: usize,
    machines: usize,
}

impl Plan {
    /// The first machines are the `voters`. They are there from the start, and have the same to say at first. The
    /// others come one by one.
    pub fn new(number: u64, turns: u64, voters: usize, machines: usize) -> Self {
        let (mut crashes, mut splits) = (vec![], vec![]);
        // The two go on side by side, so a machine can also stop while the network is split.
        let mut dice = Dice::new(number, "crashes");
        let mut turn = CALM + dice.below(10);
        loop {
            let to = turn + dice.between(4, 25);
            if to > turns {
                break;
            }
            let who: Vec<usize> = match dice.below(10) {
                // Somebody trips over the cable of all of them.
                0 => (0..machines).collect(),
                1 | 2 => {
                    let one = dice.below(voters as u64) as usize;
                    vec![one, (one + 1) % voters]
                }
                _ => vec![dice.below(machines as u64) as usize],
            };
            for machine in who {
                crashes.push(Crash { machine, from: turn, after: dice.below(1_000), to });
            }
            turn = to + dice.between(5, 30);
        }
        let mut dice = Dice::new(number, "splits");
        let mut turn = CALM + dice.below(60);
        loop {
            let to = turn + dice.between(5, 30);
            if to > turns {
                break;
            }
            // Never all or none. With four that vote it can be two and two, and then nobody has enough.
            let some = dice.between(1, (1 << machines) - 2);
            splits.push(Split { side: (0..machines).filter(|i| some >> i & 1 == 1).collect(), from: turn, to });
            turn = to + dice.between(20, 80);
        }
        let mut dice = Dice::new(number, "newcomers");
        let joins: Vec<u64> = (0..machines).map(|machine| {
            if machine < voters { 0 } else { dice.between(FIRST_JOIN, FIRST_JOIN + turns / 3) }
        }).collect();
        crashes.retain(|crash| crash.from > joins[crash.machine]);
        Plan { number, turns, crashes, splits, joins, voters, machines }
    }

    /// Should this machine be on, `after` thousandths into this turn?
    pub fn is_on(&self, machine: usize, turn: u64, after: u64) -> bool {
        turn >= self.joins[machine] && !self.crashes.iter().any(|crash| {
            crash.machine == machine && (crash.from, crash.after) <= (turn, after) && turn < crash.to
        })
    }

    /// What this machine gets in its folder. `addrs` are the addresses of all of them.
    pub fn weather(&self, machine: usize, addrs: &[SocketAddr]) -> Weather {
        let name = format!("the line of machine {}", machine + 1);
        let mut dice = Dice::new(self.number, &format!("how bad {} is", name));
        let cuts = self.splits.iter().map(|split| {
            let is_in = split.side.contains(&machine);
            let others = (0..self.machines).filter(|other| split.side.contains(other) != is_in);
            Cut { from: split.from, to: split.to, others: others.map(|other| addrs[other]).collect() }
        }).collect();
        Weather {
            number: self.number,
            name,
            delay: dice.between(1, 60),
            shuffle: dice.between(0, 60),
            lost: dice.between(0, 60),
            cuts,
        }
    }

    /// Can something be settled in this turn, if only the first machines count?
    pub fn is_enough(&self, turn: u64) -> bool {
        let stakes: Vec<u64> = (0..self.machines).map(|machine| (machine < self.voters) as u64).collect();
        self.is_enough_with(turn, &stakes)
    }

    /// The same if each machine has so much stake in this turn.
    pub fn is_enough_with(&self, turn: u64, stakes: &[u64]) -> bool {
        let is_on = |machine: usize| {
            turn >= self.joins[machine]
                && self.crashes.iter().all(|crash| crash.machine != machine || turn < crash.from || turn >= crash.to)
        };
        let split = self.splits.iter().find(|split| split.from <= turn && turn < split.to);
        let (mut one_side, mut other_side) = (0, 0);
        for (machine, stake) in stakes.iter().enumerate().filter(|(machine, _)| is_on(*machine)) {
            if split.map_or(false, |split| split.side.contains(&machine)) {
                one_side += stake;
            } else {
                other_side += stake;
            }
        }
        one_side.max(other_side) * 3 > stakes.iter().sum::<u64>() * 2
    }

    /// From when to when it has to go on, up to the turn `end`, if only the first machines count.
    pub fn awake(&self, end: u64) -> Vec<(u64, u64)> {
        Self::join_up((0..=end).filter(|turn| self.is_enough(*turn)))
    }

    /// The same if `stakes` says how much each machine has in a turn.
    pub fn awake_with<F: Fn(u64) -> Vec<u64>>(&self, end: u64, stakes: F) -> Vec<(u64, u64)> {
        Self::join_up((0..=end).filter(|turn| self.is_enough_with(*turn, &stakes(*turn))))
    }

    fn join_up<I: Iterator<Item = u64>>(turns: I) -> Vec<(u64, u64)> {
        let mut awake: Vec<(u64, u64)> = vec![];
        for turn in turns {
            match awake.last_mut() {
                Some(last) if last.1 + 1 == turn => last.1 = turn,
                _ => awake.push((turn, turn)),
            }
        }
        awake
    }
}
