//! The `hard_day` crate plans what goes wrong in a network, and when. All of it comes from one number, see `dice`.
//! `long-run` does it to real machines, and people who don't know the plan use the network in the meantime.
//!
//! It also says when the network has to go on in spite of it: while machines with more than two thirds of the stake
//! are on, and can hear each other. At all other times nothing can be settled, and nothing should be. Who has how
//! much isn't part of the plan, because people decide that. It is in the ledger afterwards.

use dice::Dice;
use std::net::SocketAddr;
use weather::{Cut, Weather};

/// Nothing breaks before this turn, so everyone can start.
const CALM: u64 = 20;

/// The owner of a machine forgot about the new program.
pub const NEVER: u64 = 0xffff_ffff_ffff_ffff;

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
    /// The turn in which each machine is switched on for the first time.
    pub arrivals: Vec<u64>,
    /// If there is a liar, which machine that is, and from which turn on it waits for its chance.
    pub liar: Option<(usize, u64)>,
    /// From which turn on each machine has the new program. One that is told `NEVER` gets it when it can't go on.
    pub updates: Vec<u64>,
    voters: usize,
    machines: usize,
}

impl Plan {
    /// The first machines are the `voters`, and all of those have the same to say.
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
        Plan { number, turns, crashes, splits, arrivals: vec![0; machines], liar: None, updates: vec![0; machines], voters, machines }
    }

    /// The last of the `voters` lies, once, in the middle third. Everything else stays as it was.
    pub fn with_liar(mut self) -> Self {
        let mut dice = Dice::new(self.number, "the liar");
        self.liar = Some((self.voters - 1, dice.between(self.turns / 3, self.turns * 2 / 3)));
        self
    }

    /// The last `count` machines come later, in the first half, when there is a history that they have to catch up on.
    /// Everything else stays as it was.
    pub fn with_newcomers(mut self, count: usize) -> Self {
        let mut dice = Dice::new(self.number, "newcomers");
        let first = CALM.min(self.turns / 2);
        for arrival in self.arrivals.iter_mut().rev().take(count) {
            *arrival = dice.between(first, self.turns / 2);
        }
        self
    }

    /// All start with an old program, except for the liar and those who come later. In the first sixth they get the new
    /// one, each on its own day, and one of them is forgotten. Everything else stays as it was.
    pub fn with_updates(mut self) -> Self {
        let mut dice = Dice::new(self.number, "updates");
        let liar = self.liar.map(|(liar, _)| liar);
        let old: Vec<usize> = (0..self.machines).filter(|i| self.arrivals[*i] == 0 && Some(*i) != liar).collect();
        let first = CALM.min(self.turns / 6);
        for i in &old {
            self.updates[*i] = dice.between(first, self.turns / 6);
        }
        self.updates[old[dice.below(old.len() as u64) as usize]] = NEVER;
        self
    }

    /// Should this machine be on, `after` thousandths into this turn?
    pub fn is_on(&self, machine: usize, turn: u64, after: u64) -> bool {
        turn >= self.arrivals[machine] && !self.crashes.iter().any(|crash| {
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

    /// Can something be settled in this turn, if nobody else ever gets a say?
    pub fn is_enough(&self, turn: u64) -> bool {
        self.is_enough_of(&self.first_stakes(), turn)
    }

    fn first_stakes(&self) -> Vec<u64> {
        (0..self.machines).map(|machine| (machine < self.voters) as u64).collect()
    }

    /// The same if each machine has this much at stake. One that is killed in this turn doesn't count any more, and
    /// nobody should need one that waits for its chance to lie. As long as it has a say, the others need more than two
    /// thirds in spite of it.
    pub fn is_enough_of(&self, stakes: &[u64], turn: u64) -> bool {
        let split = self.splits.iter().find(|split| split.from <= turn && turn < split.to);
        let (mut here, mut there, mut all) = (0, 0, 0);
        for (machine, stake) in stakes.iter().enumerate() {
            let stake = u128::from(*stake);
            all += stake;
            let is_liar = self.liar.map_or(false, |(liar, from)| liar == machine && turn >= from);
            if self.is_on(machine, turn, 999) && !is_liar {
                let is_here = split.map_or(false, |split| split.side.contains(&machine));
                *(if is_here { &mut here } else { &mut there }) += stake;
            }
        }
        here.max(there) * 3 > all * 2
    }

    /// From when to when it has to go on, up to the turn `end`, if nobody else ever gets a say.
    pub fn awake(&self, end: u64) -> Vec<(u64, u64)> {
        let stakes = self.first_stakes();
        self.awake_with(end, |_| stakes.clone())
    }

    /// The same if each machine has as much at stake in a turn as `stakes` says.
    pub fn awake_with<F: Fn(u64) -> Vec<u64>>(&self, end: u64, stakes: F) -> Vec<(u64, u64)> {
        let mut awake: Vec<(u64, u64)> = vec![];
        for turn in (0..=end).filter(|turn| self.is_enough_of(&stakes(*turn), *turn)) {
            match awake.last_mut() {
                Some(last) if last.1 + 1 == turn => last.1 = turn,
                _ => awake.push((turn, turn)),
            }
        }
        awake
    }
}
