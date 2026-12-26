//! The `program_book` module keeps the programs that people published to the ledger.
//!
//! On Solana a program lives in an account, and its memory lives in other accounts. On Ethereum
//! a contract has its code and its memory together at one address, and that is closer to this.
//! The address here is the signature of the transaction that published it, as with a `CoinId`.

use plan::Payment;
use program::{check, run, Call, Op, ProgramError, Result, Value, MAX_INPUTS, MEMORY_SLOTS};
use signature::{PublicKey, Signature};
use std::collections::HashMap;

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
}

impl ProgramAction {
    /// Check what can be checked without knowing which programs there are.
    pub fn verify(&self, tokens: i64) -> bool {
        match *self {
            ProgramAction::Publish { ref code } => tokens == 0 && check(code),
            ProgramAction::Call { ref input, .. } => tokens >= 0 && input.len() <= MAX_INPUTS,
        }
    }
}

pub struct Program {
    pub code: Vec<Op>,
    pub memory: Vec<Value>,
    /// The money it was paid and hasn't paid out.
    pub held: i64,
}

#[derive(Default)]
pub struct ProgramBook {
    programs: HashMap<ProgramId, Program>,
}

impl ProgramBook {
    pub fn get(&self, id: &ProgramId) -> Option<&Program> {
        self.programs.get(id)
    }

    /// Add a program with an empty memory. The caller checks that `id` hasn't been used before.
    pub fn publish(&mut self, id: ProgramId, code: Vec<Op>) {
        let memory = vec![Value::Number(0); MEMORY_SLOTS];
        self.programs.insert(id, Program { code, memory });
    }
}
