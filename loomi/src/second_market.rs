//! The `second_market` crate settles the orders of a `market` a second time, for the `second_books`. It is written from
//! how `pool` and `market` describe their rules, and uses nothing of them. This one takes the slow way: after each
//! order that it leaves out, it asks all the others again what they would get.

use signature::PublicKey;

/// So many threads are counted in every pool, and aren't there. The first number is for a market that opens now, and the
/// other one for those that opened while there were still rounds.
const NOT_THERE: u128 = 5_000;
const NOT_THERE_BEFORE: u128 = 1_000;

/// The same where the network counts its money in millions of threads.
const NOT_THERE_IN_LOOMS: u128 = 5_000_000_000;

/// So many of a coin have to be there for a market, at least and at most.
const SUPPLY: (u128, u128) = (1_000, 1_000_000_000_000_000);

/// Now every turn is settled by itself. Before, there was one price for the first turns, and then one for every few.
const OPENING: u64 = 120;
const ROUND: u64 = 10;

struct Wish {
    owner: PublicKey,
    is_buy: bool,
    brings: u128,
    least: u128,
}

impl Wish {
    /// What counts for the price. One part in a hundred of a buyer's threads stays in the pool.
    fn weight(&self) -> u128 {
        if self.is_buy { self.brings * 99 / 100 } else { self.brings }
    }

    /// The least that has to come out for this weight. A seller's threads leave one part in a hundred there too.
    fn needs(&self) -> u128 {
        if self.is_buy { self.least } else { (self.least * 100 + 98) / 99 }
    }

    /// Does this one want more for what it brings?
    fn is_pickier(&self, other: &Wish) -> bool {
        self.needs() * other.weight() > other.needs() * self.weight()
    }
}

/// Who gets how many threads, and how many coins.
pub type Paid = (PublicKey, u64, u64);

pub struct SecondMarket {
    /// With the ones that aren't there.
    threads: u128,
    not_there: u128,
    /// Do the rules have rounds, and does this market still go by them? It can do that a little longer.
    rules_have_rounds: bool,
    has_rounds: bool,
    coins: u128,
    opened: u64,
    maker: PublicKey,
    /// The maker gets one of every 200 threads that change sides, and got so many.
    traded: u128,
    maker_got: u128,
    waiting: Vec<Wish>,
}

impl SecondMarket {
    /// None if there are too few coins, or too many.
    pub fn open(maker: PublicKey, supply: u64, turn: u64, has_rounds: bool) -> Option<Self> {
        let coins = u128::from(supply);
        if coins < SUPPLY.0 || coins > SUPPLY.1 {
            return None;
        }
        let not_there = if has_rounds { NOT_THERE_BEFORE } else { NOT_THERE };
        let (threads, opened, rules_have_rounds) = (not_there, turn, has_rounds);
        Some(SecondMarket {
            threads, not_there, rules_have_rounds, has_rounds, coins, opened, maker, traded: 0, maker_got: 0, waiting: vec![],
        })
    }

    /// The network opened with rules that count in looms. This is for a market that nobody used yet.
    pub fn in_looms(self) -> Self {
        SecondMarket { threads: NOT_THERE_IN_LOOMS, not_there: NOT_THERE_IN_LOOMS, ..self }
    }

    /// The rules have no rounds any more. Whoever waits here is still settled when they were told.
    pub fn end_rounds(&mut self) {
        self.rules_have_rounds = false;
        self.has_rounds = !self.waiting.is_empty();
    }

    /// The threads that are really here, also the ones that buyers brought and that aren't settled yet. Below zero if it
    /// paid out more than it got.
    pub fn threads_here(&self) -> i128 {
        let waits: u128 = self.waiting.iter().filter(|wish| wish.is_buy).map(|wish| wish.brings).sum();
        self.threads as i128 + waits as i128 - self.not_there as i128
    }

    /// The same for coins.
    pub fn coins_here(&self) -> u128 {
        self.coins + self.waiting.iter().filter(|wish| !wish.is_buy).map(|wish| wish.brings).sum::<u128>()
    }

    /// Are orders settled at the end of this turn?
    pub fn is_over(&self, turn: u64) -> bool {
        if !self.has_rounds {
            return true;
        }
        let turns = turn + 1 - self.opened;
        turns >= OPENING && (turns - OPENING) % ROUND == 0
    }

    /// Would an order of this turn be settled until `last`?
    pub fn is_in_time(&self, turn: u64, last: u64) -> bool {
        last >= turn && (turn..last.saturating_add(1)).take((OPENING + ROUND) as usize).any(|turn| self.is_over(turn))
    }

    pub fn add(&mut self, owner: PublicKey, is_buy: bool, brings: u64, least: u64) {
        self.waiting.push(Wish { owner, is_buy, brings: u128::from(brings), least: u128::from(least) });
    }

    /// Threads for each order, and coins, in the order in which they came. The last one is what the maker earns. Empty if
    /// nobody ordered anything.
    pub fn settle(&mut self) -> Vec<Paid> {
        if self.waiting.is_empty() {
            return vec![];
        }
        let wishes: Vec<Wish> = self.waiting.drain(..).collect();
        self.has_rounds = self.rules_have_rounds;
        let mut counts: Vec<bool> = wishes.iter().map(|wish| wish.weight() > 0).collect();
        loop {
            let sum = |is_buy: bool| -> u128 {
                let all = wishes.iter().zip(&counts).filter(|(wish, counts)| **counts && wish.is_buy == is_buy);
                all.map(|(wish, _)| wish.weight()).sum()
            };
            // The price that the pool has when all of this is over.
            let (threads, coins) = (self.threads + 2 * sum(true), self.coins + 2 * sum(false));
            let gets = |wish: &Wish| {
                if wish.is_buy { wish.weight() * coins / threads } else { wish.weight() * threads / coins }
            };
            // Of those who would get too little, the one who wants the most goes, on each side.
            let mut leaves = vec![];
            for &side in &[true, false] {
                let mut worst: Option<&Wish> = None;
                for (wish, _) in wishes.iter().zip(&counts).filter(|(wish, counts)| **counts && wish.is_buy == side) {
                    if gets(wish) < wish.needs() && worst.map_or(true, |worst| wish.is_pickier(worst)) {
                        worst = Some(wish);
                    }
                }
                leaves.extend(worst);
            }
            if leaves.is_empty() {
                return self.pay(&wishes, &counts, &gets);
            }
            for (wish, counts) in wishes.iter().zip(&mut counts) {
                if leaves.iter().any(|worst| worst.is_buy == wish.is_buy && !worst.is_pickier(wish)) {
                    *counts = false;
                }
            }
        }
    }

    fn pay(&mut self, wishes: &[Wish], counts: &[bool], gets: &dyn Fn(&Wish) -> u128) -> Vec<Paid> {
        // All that they brought goes in first, and then everybody gets something out of it.
        for wish in wishes {
            *(if wish.is_buy { &mut self.threads } else { &mut self.coins }) += wish.brings;
        }
        let mut paid: Vec<Paid> = wishes.iter().zip(counts).map(|(wish, counts)| {
            if *counts {
                self.traded += if wish.is_buy { wish.brings } else { gets(wish) };
            }
            let (threads, coins) = match (*counts, wish.is_buy) {
                (true, true) => (0, gets(wish)),
                (true, false) => (gets(wish) * 99 / 100, 0),
                (false, true) => (wish.brings, 0),
                (false, false) => (0, wish.brings),
            };
            self.threads -= threads;
            self.coins -= coins;
            (wish.owner, threads as u64, coins as u64)
        }).collect();
        let part = self.traded / 200 - self.maker_got;
        self.maker_got += part;
        self.threads -= part;
        paid.push((self.maker, part as u64, 0));
        paid
    }
}
