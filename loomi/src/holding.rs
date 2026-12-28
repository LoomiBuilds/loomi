//! The `holding` crate puts people's own coins, the money in programs, and what those programs
//! remember, under one hash. Votes cover it next to the plain balances, so a wallet can check
//! all of this in the same way.
//!
//! Each amount gets a key of its own, which is a hash of what it is about. Then the same
//! `BalanceTree` works for it. Solana finds the account for somebody's tokens in a similar way,
//! from an address worked out from the coin and the owner.
//!
//! These keys look like people's keys, and anyone can send plain money to one. So this is a
//! separate tree, and that money ends up in the other one.
//!
//! Coins that are set aside in an offer are not in here. For those you still have to read the
//! history.
//!
//! A turn changes a few of these, and there can be very many that it doesn't touch. So the books
//! remember what changed, and `Holdings` only brings that up to date. Before, the whole tree was made
//! again for every turn, and somebody could slow all machines down for good by publishing thousands
//! of programs once. Now a program that nobody uses costs no time after it was written down. It still
//! takes up memory for ever.

use balance_tree::BalanceTree;
use bincode::serialize;
use hash::{hash, Hash};
use market::{MarketPart, PARTS};
use program::Value;
use program_book::{ProgramBook, ProgramId};
use signature::PublicKey;
use std::iter::empty;
use user_coin::{CoinBook, CoinId};

/// Something that a wallet can ask about.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Hash, Clone)]
pub enum Holding {
    /// How much somebody has of a coin that people made.
    Coin { coin: CoinId, owner: PublicKey },
    /// How much money a program holds.
    Program(ProgramId),
    /// What a program keeps in one of its memory slots.
    Slot { program: ProgramId, slot: u8 },
    /// The note that a program filed under these two values.
    Note {
        program: ProgramId,
        first: Value,
        second: Value,
    },
    /// How much a program holds of a coin that people made.
    ProgramCoin { program: ProgramId, coin: CoinId },
    /// One of the numbers of a coin's market.
    Market { coin: CoinId, part: MarketPart },
}

impl Holding {
    pub fn key(&self) -> Hash {
        hash(&serialize(&("loomi holding", self)).unwrap())
    }

    /// What is there now. Nothing at all is zero.
    fn value(&self, coins: &CoinBook, programs: &ProgramBook) -> Value {
        // There can be more of a coin than fits in an i64. See `tree`.
        let found = match *self {
            Holding::Coin { ref coin, ref owner } => {
                Some(Value::Number(coins.balance(coin, owner) as i64))
            }
            Holding::Program(ref id) => {
                programs.get(id).map(|program| Value::Number(program.held))
            }
            Holding::Slot { ref program, slot } => {
                let program = programs.get(program);
                program.and_then(|program| program.memory.get(slot as usize).cloned())
            }
            Holding::Note { ref program, first, second } => {
                programs.get(program).map(|program| program.recall(first, second))
            }
            Holding::ProgramCoin { ref program, ref coin } => {
                programs.get(program).map(|program| Value::Number(program.coins(coin) as i64))
            }
            Holding::Market { ref coin, part } => {
                coins.markets().get(coin).map(|market| Value::Number(market.part(part) as i64))
            }
        };
        found.unwrap_or(Value::Number(0))
    }
}

/// The same tree as from `tree`, for somebody who needs it again after every turn.
pub struct Holdings(BalanceTree);

impl Default for Holdings {
    /// For two empty books.
    fn default() -> Self {
        Holdings(BalanceTree::with_values(empty()))
    }
}

impl Holdings {
    /// The tree as the books are now. They have to be the same two every time.
    pub fn tree(&mut self, coins: &mut CoinBook, programs: &mut ProgramBook) -> BalanceTree {
        let changed: Vec<Holding> = coins.take_changed().chain(programs.take_changed()).collect();
        for holding in changed {
            self.0.set(holding.key(), holding.value(coins, programs));
        }
        self.0.clone()
    }
}

/// The tree of everything that isn't a plain balance, made from nothing.
pub fn tree(coins: &CoinBook, programs: &ProgramBook) -> BalanceTree {
    // There can be more of a coin than fits in an i64. The bits are the same either way, and
    // `Statement::verify_holding` turns them back.
    let markets = coins.markets().iter().flat_map(|(coin, market)| {
        PARTS.iter().map(move |part| {
            let holding = Holding::Market { coin: *coin, part: *part };
            (holding.key(), Value::Number(market.part(*part) as i64))
        })
    });
    let coins = coins
        .iter()
        .map(|(coin, owner, amount)| {
            (Holding::Coin { coin, owner }.key(), Value::Number(amount as i64))
        });
    let programs = programs.iter().flat_map(|(id, program)| {
        let program_id = *id;
        let held = (Holding::Program(program_id).key(), Value::Number(program.held));
        let slots = (0..).zip(&program.memory).map(move |(slot, value)| {
            (Holding::Slot { program: program_id, slot }.key(), *value)
        });
        let notes = program.notebook().iter().map(move |(&(first, second), value)| {
            (Holding::Note { program: program_id, first, second }.key(), *value)
        });
        let coins = program.all_coins().iter().map(move |(coin, amount)| {
            let holding = Holding::ProgramCoin { program: program_id, coin: *coin };
            (holding.key(), Value::Number(*amount as i64))
        });
        Some(held).into_iter().chain(slots).chain(notes).chain(coins)
    });
    BalanceTree::with_values(coins.chain(markets).chain(programs))
}
