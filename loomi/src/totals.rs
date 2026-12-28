//! The `totals` crate reads what many runs of `long-run` printed, and adds it up. One good run says little, because
//! each breaks other things at other moments. So this says how many there were, and how each bad one went wrong. It
//! also names the ones that never came to their end, or somebody could stop a bad run and count only the good ones.

use std::collections::BTreeMap;

/// How long a turn is in every run.
const SECONDS: u64 = 1;

#[derive(Default)]
pub struct Totals {
    /// What was read, to notice the same text twice.
    texts: Vec<String>,
    runs: u64,
    turns: u64,
    kills: u64,
    cuts: u64,
    things: u64,
    private: u64,
    /// How often people did something and it worked, and how often they closed the wallet halfway.
    worked: BTreeMap<String, u64>,
    closed: u64,
    /// In how many runs a liar was caught, and in how many the rules changed.
    caught: u64,
    changed: u64,
    /// The number of each run that went wrong, and what it said about that.
    bad: Vec<(u64, Vec<String>)>,
    /// What couldn't be counted, and why.
    left_out: Vec<String>,
}

/// The first number after these words.
fn after(text: &str, words: &str) -> Option<u64> {
    let rest = text.split(words).nth(1)?;
    rest.split(|letter: char| !letter.is_ascii_digit()).next()?.parse().ok()
}

/// The number at the start of what comes before these words.
fn before(line: &str, words: &str) -> Option<u64> {
    let (start, _) = line.split_once(words)?;
    start.rsplit(' ').next()?.parse().ok()
}

impl Totals {
    /// Count one more run. `name` says where its text comes from.
    pub fn add(&mut self, name: &str, text: &str) {
        let number = match after(text, "the number of this run is ") {
            Some(number) => number,
            None => return self.left_out.push(format!("{} isn't what a run printed", name)),
        };
        if self.texts.iter().any(|other| other == text) {
            return self.left_out.push(format!("{} is the same as another one", name));
        }
        self.texts.push(text.to_string());
        let end = text.lines().find(|line| line.contains("thing went wrong in this run"));
        let end = match end {
            Some(end) => end,
            None => return self.left_out.push(format!("run {} in {} never came to its end", number, name)),
        };

        self.runs += 1;
        self.caught += text.contains(" was caught. ") as u64;
        self.changed += text.contains("the rules changed once") as u64;
        let (mut problems, mut is_about_problem) = (vec![], false);
        for line in text.lines() {
            if line.starts_with("machines were killed ") {
                self.kills += after(line, "were killed ").unwrap_or(0);
                self.cuts += after(line, "cut in two ").unwrap_or(0);
                self.turns += before(line, " turns").unwrap_or(0);
            } else if line.contains(" things are written down up to turn ") {
                self.things += before(line, " things are").unwrap_or(0);
                self.private += before(line, " of them are payments").unwrap_or(0);
            } else if let Some((what, count)) = line.trim().split_once(" worked: ") {
                *self.worked.entry(what.to_string()).or_insert(0) += count.parse().unwrap_or(0);
            } else if line.contains(" was closed halfway: ") {
                self.closed += after(line, " was closed halfway: ").unwrap_or(0);
            }
            is_about_problem = line.contains("no, this isn't true: ")
                || (is_about_problem && line.starts_with("    "));
            if is_about_problem || line.starts_with("this went wrong too: ") {
                problems.push(line.trim().to_string());
            }
        }
        if !end.starts_with("nothing") {
            problems.push(end.to_string());
            self.bad.push((number, problems));
        }
    }

    /// Was there at least one run, did all of them end, and did all go well?
    pub fn is_good(&self) -> bool {
        self.runs > 0 && self.bad.is_empty() && self.left_out.is_empty()
    }

    pub fn explain(&self) -> Vec<String> {
        let worked = |what: &str| self.worked.get(what).cloned().unwrap_or(0);
        let hours = (self.turns * SECONDS) as f64 / 3_600.0;
        let runs = if self.runs == 1 { "run" } else { "runs" };
        let mut lines = vec![
            format!("{} {} came to an end. together they are {:.1} hours of a network", self.runs, runs, hours),
            format!("people had proof of {} payments, {} in secret and {} openly", worked("pay") + worked("pay-openly"),
                worked("pay"), worked("pay-openly")),
            format!("{} things are in the ledgers, and {} of them are payments in secret. test money and what comes out \
                of hiding count as that too", self.things, self.private),
            format!("machines were killed {} times, and the network was cut in two {} times", self.kills, self.cuts),
            format!("people closed their wallet halfway {} times", self.closed),
            format!("a liar was caught in {} of them, and the rules changed in {} of them", self.caught, self.changed),
        ];
        for (number, problems) in &self.bad {
            lines.push(format!("run {}:", number));
            lines.extend(problems.iter().map(|problem| format!("  {}", problem)));
        }
        lines.extend(self.left_out.iter().map(|problem| format!("not counted: {}", problem)));
        if self.is_good() {
            lines.push("nothing went wrong in any of them".to_string());
        } else {
            lines.push(format!("{} of them went wrong, and {} texts weren't counted", self.bad.len(),
                self.left_out.len()));
        }
        lines
    }
}
