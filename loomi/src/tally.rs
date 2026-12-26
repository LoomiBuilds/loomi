//! The `tally` crate counts all the money, wherever it is.
//!
//! No event makes or destroys any, so the sum has to be what the mint made, always. Adding up the
//! balances isn't enough to see that: some of the money is hidden, some waits for a signature or
//! a date, and some belongs to programs. How much is in all hidden coins together is public. How
//! much is in any one of them isn't, and this doesn't need it.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// What people have in the open.
    pub balances: i128,
    /// What is in hidden coins.
    pub hidden: i128,
    /// What was paid but still waits for something.
    pub waiting: i128,
    /// What programs hold.
    pub programs: i128,
    /// How many people have less than nothing. The sum could still be right then.
    pub overdrawn: usize,
}

impl Tally {
    pub fn total(&self) -> i128 {
        self.balances + self.hidden + self.waiting + self.programs
    }

    /// Is all the money there that the mint made, no more and no less?
    pub fn is_right(&self, made: i64) -> bool {
        self.total() == i128::from(made) && self.overdrawn == 0
    }
}
