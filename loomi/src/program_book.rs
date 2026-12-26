//! The `program_book` module keeps the programs that people published to the ledger.
//!
//! On Solana a program lives in an account, and its memory lives in other accounts. On Ethereum
//! a contract has its code and its memory together at one address, and that is closer to this.
//! The address here is the signature of the transaction that published it, as with a `CoinId`.

use plan::Payment;
use bincode::serialize;
use program::{check, run_with, Belongings, Call, CoinPayment, NextCall, Notebook, Op, Outcome,
              ProgramError, Result, SomeCoins, Value, MAX_CALLS, MAX_INPUTS, MEMORY_SLOTS};
use signature::{PublicKey, Signature};
use std::collections::{HashMap, VecDeque};
use std::mem;
use user_coin::CoinId;

/// How long a call may be. The transaction around it has to fit in one packet.
const MAX_CALL_BYTES: usize = 310;

/// The signature of the transaction that published the program.
pub type ProgramId = Signature;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum ProgramAction {
    /// Put a program in the ledger. Nobody can change its steps after that, not even its author.
    Publish { code: Vec<Op> },
    /// Run a program. The transaction's `tokens` go to it.
    Call {
        program: ProgramId,
        input: Vec<Value>,
    },
    /// The same, and give it some of a coin that people made too.
    CallWithCoins {
        program: ProgramId,
        coins: SomeCoins,
        input: Vec<Value>,
    },
}

impl ProgramAction {
    /// Check what can be checked without knowing which programs there are.
    pub fn verify(&self, tokens: i64) -> bool {
        match *self {
            ProgramAction::Publish { ref code } => tokens == 0 && check(code),
            ProgramAction::Call { ref input, .. } => tokens >= 0 && self.is_short(input),
            ProgramAction::CallWithCoins { coins, ref input, .. } => {
                tokens >= 0 && coins.1 > 0 && self.is_short(input)
            }
        }
    }

    fn is_short(&self, input: &[Value]) -> bool {
        input.len() <= MAX_INPUTS && serialize(self).unwrap().len() <= MAX_CALL_BYTES
    }

    /// The program that this calls, what it brings and what it says. None if it is no call.
    pub fn as_call(&self) -> Option<(&ProgramId, Option<SomeCoins>, &[Value])> {
        match *self {
            ProgramAction::Publish { .. } => None,
            ProgramAction::Call { ref program, ref input } => Some((program, None, input)),
            ProgramAction::CallWithCoins { ref program, coins, ref input } => {
                Some((program, Some(coins), input))
            }
        }
    }
}

pub struct Program {
    pub code: Vec<Op>,
    pub memory: Vec<Value>,
    /// The money it was paid and hasn't paid out.
    pub held: i64,
    belongings: Belongings,
}

/// What one program did.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Work {
    pub program: ProgramId,
    pub payments: Vec<Payment>,
    pub coin_payments: Vec<CoinPayment>,
    /// What it asked other programs to do. That comes later in the same list.
    pub calls: Vec<NextCall>,
    /// How much money it held afterwards.
    pub held: i64,
}

/// How a program was before a call, as far as the call changed it.
struct Before {
    id: ProgramId,
    memory: Vec<Value>,
    held: i64,
    coins: HashMap<CoinId, u64>,
    notes: Notebook,
}

impl Program {
    /// The note that is filed under these two values, or zero if there is none.
    pub fn recall(&self, first: Value, second: Value) -> Value {
        self.belongings.notebook.get(&(first, second)).cloned().unwrap_or(Value::Number(0))
    }

    /// All of its notes, and the two values that each one is filed under.
    pub fn notebook(&self) -> &Notebook {
        &self.belongings.notebook
    }

    /// Change what the outcome of a call changes. Returns what was there before.
    fn update(&mut self, id: ProgramId, held: i64, outcome: Outcome) -> Before {
        let coins = outcome.coins.keys().map(|coin| (*coin, self.coins(coin))).collect();
        let places = outcome.written.keys();
        let notes = places.map(|&(first, second)| {
            ((first, second), self.recall(first, second))
        }).collect();
        let before = Before {
            id,
            memory: mem::replace(&mut self.memory, outcome.memory),
            held: mem::replace(&mut self.held, held),
            coins,
            notes,
        };
        self.set(outcome.coins, outcome.written);
        before
    }

    fn undo(&mut self, before: Before) {
        self.memory = before.memory;
        self.held = before.held;
        self.set(before.coins, before.notes);
    }

    fn set(&mut self, coins: HashMap<CoinId, u64>, notes: Notebook) {
        for (coin, amount) in coins {
            if amount == 0 {
                self.belongings.coins.remove(&coin);
            } else {
                self.belongings.coins.insert(coin, amount);
            }
        }
        for (place, value) in notes {
            // No note reads as zero too, so a zero doesn't have to be kept.
            if value == Value::Number(0) {
                self.belongings.notebook.remove(&place);
            } else {
                self.belongings.notebook.insert(place, value);
            }
        }
    }

    /// How much of this coin it holds.
    pub fn coins(&self, coin: &CoinId) -> u64 {
        self.belongings.coins.get(coin).cloned().unwrap_or(0)
    }

    /// Every coin it holds, and how much.
    pub fn all_coins(&self) -> &HashMap<CoinId, u64> {
        &self.belongings.coins
    }

    /// How many notes it has.
    pub fn notes(&self) -> usize {
        self.belongings.notebook.len()
    }
}

#[derive(Default)]
pub struct ProgramBook {
    programs: HashMap<ProgramId, Program>,
}

impl ProgramBook {
    pub fn get(&self, id: &ProgramId) -> Option<&Program> {
        self.programs.get(id)
    }

    /// Every program and its address.
    pub fn iter<'a>(&'a self) -> impl Iterator<Item = (&'a ProgramId, &'a Program)> + 'a {
        self.programs.iter()
    }

    /// Add a program with an empty memory. The caller checks that `id` hasn't been used before.
    pub fn publish(&mut self, id: ProgramId, code: Vec<Op>) {
        let memory = vec![Value::Number(0); MEMORY_SLOTS];
        let program = Program {
            code,
            memory,
            held: 0,
            belongings: Belongings::default(),
        };
        self.programs.insert(id, program);
    }

    /// Run a program with `paid` added to its money, and return the payments it makes. The
    /// caller of this function moves the money in and out of people's balances.
    /// If the program fails, it keeps the memory and the money it had before.
    pub fn call(
        &mut self,
        id: &ProgramId,
        caller: PublicKey,
        paid: i64,
        time: i64,
        input: &[Value],
    ) -> Result<Vec<Payment>> {
        let work = self.call_with(id, caller, paid, None, time, input)?;
        Ok(work.into_iter().flat_map(|work| work.payments).collect())
    }

    /// The same for a call that may bring coins that people made. Those are the caller's to move
    /// too, in and out.
    pub fn call_with(
        &mut self,
        id: &ProgramId,
        caller: PublicKey,
        paid: i64,
        brought: Option<SomeCoins>,
        time: i64,
        input: &[Value],
    ) -> Result<Payout> {
        let program = self.programs.get_mut(id);
        let program = program.ok_or(ProgramError::NoSuchProgram)?;
        let held = program.held.checked_add(paid).ok_or(ProgramError::TooBig)?;
        let call = Call {
            caller,
            paid,
            held,
            time,
            input: input.to_vec(),
        };
        let outcome =
            run_with(&program.code, &call, &program.memory, &program.belongings, brought)?;

        // `run` made sure that the payments don't add up to more than `held`.
        let paid_out: i64 = outcome.payments.iter().map(|payment| payment.tokens).sum();
        program.held = held - paid_out;
        program.memory = outcome.memory;
        for (coin, amount) in outcome.coins {
            if amount == 0 {
                program.belongings.coins.remove(&coin);
            } else {
                program.belongings.coins.insert(coin, amount);
            }
        }
        let notebook = &mut program.belongings.notebook;
        for (place, value) in outcome.written {
            // No note reads as zero too, so a zero doesn't have to be kept.
            if value == Value::Number(0) {
                notebook.remove(&place);
            } else {
                notebook.insert(place, value);
            }
        }
        Ok(Payout {
            payments: outcome.payments,
            coin_payments: outcome.coin_payments,
        })
    }
}
