//! The `tally` crate adds up many runs of `long-run`. It reads what each of them printed, so whoever runs one only has to
//! keep that. One bad run among many good ones is easy to overlook, so each that wasn't good gets a line of its own,
//! and so does each that never got to its end.

use std::iter::Sum;
use std::ops::Add;

/// What is counted, from one run or from many.
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub struct Counts {
    pub runs: u64,
    pub good: u64,
    /// The program was stopped before the checker was done, or something stopped it.
    pub unfinished: u64,
    /// How long the networks were on. A turn is a second.
    pub turns: u64,
    pub kills: u64,
    pub cuts: u64,
    /// How many things are written down in the ledgers, and how many of those are private payments.
    pub written: u64,
    pub private: u64,
    /// How many orders were settled at markets.
    pub orders: u64,
}

impl Add for Counts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Counts {
            runs: self.runs + other.runs,
            good: self.good + other.good,
            unfinished: self.unfinished + other.unfinished,
            turns: self.turns + other.turns,
            kills: self.kills + other.kills,
            cuts: self.cuts + other.cuts,
            written: self.written + other.written,
            private: self.private + other.private,
            orders: self.orders + other.orders,
        }
    }
}

impl Sum for Counts {
    fn sum<I: Iterator<Item = Self>>(runs: I) -> Self {
        runs.fold(Self::default(), |all, run| all + run)
    }
}

/// What one run printed.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Run {
    pub counts: Counts,
    /// How to play it again.
    again: String,
    /// What was wrong, in its own words.
    problems: Vec<String>,
}

/// The numbers in this line, in the order in which they come.
fn numbers(line: &str) -> Vec<u64> {
    line.split(|c: char| !c.is_ascii_digit()).filter_map(|word| word.parse().ok()).collect()
}

impl Run {
    /// None if this isn't what a run printed.
    pub fn read(text: &str) -> Option<Self> {
        let again = text.lines().find_map(|line| {
            line.strip_prefix("the number of this run is ")?.split(" to play it again: ").nth(1)
        })?;
        let has = |line: &str| text.lines().any(|other| other == line);
        let is_good = has("nothing went wrong in this run");
        let is_over = is_good || text.lines().any(|line| line.starts_with("something went wrong in this run"));
        let mut counts = Counts { runs: 1, good: is_good as u64, unfinished: !is_over as u64, ..Counts::default() };
        for line in text.lines() {
            // Only these two lines start like this, and people have no way to write anything in here.
            match (line.starts_with("machines were killed "), &numbers(line)[..]) {
                (true, [kills, cuts, _, turns]) => {
                    counts.kills = *kills;
                    counts.cuts = *cuts;
                    counts.turns = *turns;
                }
                (false, [written, _, private]) if line.contains(" things are written down up to turn ") => {
                    counts.written = *written;
                    counts.private = *private;
                }
                (false, [orders, _, _]) if line.contains(" orders were settled at ") => counts.orders = *orders,
                _ => {}
            }
        }
        // The checker's words about a problem are moved in further than its answer.
        let is_problem = |line: &&str| {
            ["no, this isn't true: ", "this went wrong too: ", "something went wrong", "this didn't work: "].iter()
                .any(|start| line.trim_start().starts_with(start))
        };
        let problems = text.lines().filter(is_problem).map(|line| line.trim_start().to_string()).collect();
        Some(Run { counts, again: again.to_string(), problems })
    }

    /// None if it was good.
    pub fn explain_problem(&self) -> Option<String> {
        match (self.counts.good, self.counts.unfinished) {
            (1, _) => None,
            (_, 0) => Some(format!("{}: {}", self.again, self.problems.join(". "))),
            _ => Some(format!("{}: it never got to its end. {}", self.again, self.problems.join(". "))),
        }
    }
}

/// All of them together, in plain words.
pub fn explain(runs: &[Run]) -> Vec<String> {
    let all: Counts = runs.iter().map(|run| run.counts).sum();
    let mut lines = vec![
        format!("{} runs, and nothing went wrong in {} of them", all.runs, all.good),
        format!("together the networks were on for {} turns of a second. that is {} hours and {} minutes", all.turns,
            all.turns / 3_600, all.turns / 60 % 60),
        format!("machines were killed {} times, and networks were cut in two {} times", all.kills, all.cuts),
        format!("{} things were written down, and {} of them were payments in secret", all.written, all.private),
    ];
    if all.orders > 0 {
        lines.push(format!("{} orders were settled at markets", all.orders));
    }
    if all.unfinished > 0 {
        lines.push(format!("{} never got to the end, so nobody checked them, and what happened in them isn't counted here",
            all.unfinished));
    }
    lines.extend(runs.iter().filter_map(Run::explain_problem));
    lines
}
