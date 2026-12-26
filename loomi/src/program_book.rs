//! The `program_book` module keeps the programs that people published to the ledger.
//!
//! On Solana a program lives in an account, and its memory lives in other accounts. On Ethereum
//! a contract has its code and its memory together at one address, and that is closer to this.
//! The address here is the signature of the transaction that published it, as with a `CoinId`.

use bincode::serialize;
use program::{check, run_with_coins, Call, Op, Outcome, ProgramError, Result, Value};
use program::{MAX_INPUTS, MEMORY_SLOTS};
use signature::{PublicKey, Signature};
use std::collections::HashMap;
use user_coin::CoinId;

/// The signature of the transaction that published the program.
pub type ProgramId = Signature;

/// How much space there is for what comes along with a call, in the packet it has to fit in.
const MAX_CALL_BYTES: usize = 268;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum ProgramAction {
    /// Put a program in the ledger. Nobody can change its steps after that, not even its author.
    Publish { code: Vec<Op> },
    /// Run a program. The transaction's `tokens` go to it.
    Call {
        program: ProgramId,
        input: Vec<Value>,
    },
    /// The same, and hand it some of a coin too.
    CallWith {
        program: ProgramId,
        input: Vec<Value>,
        coin: CoinId,
        amount: u64,
    },
}

impl ProgramAction {
    /// Check what can be checked without knowing which programs there are.
    pub fn verify(&self, tokens: i64) -> bool {
        match *self {
            ProgramAction::Publish { ref code } => tokens == 0 && check(code),
            ProgramAction::Call { ref input, .. } => {
                let bytes = serialize(input).unwrap().len();
                tokens >= 0 && input.len() <= MAX_INPUTS && bytes <= MAX_CALL_BYTES
            }
            ProgramAction::CallWith {
                ref input,
                ref coin,
                amount,
                ..
            } => {
                let bytes = serialize(&(input, coin, amount)).unwrap().len();
                tokens >= 0 && amount > 0 && input.len() <= MAX_INPUTS && bytes <= MAX_CALL_BYTES
            }
        }
    }

    /// The program that is called, what is said to it, and the coins it gets. None if this
    /// isn't a call.
    pub fn as_call(&self) -> Option<(&ProgramId, &[Value], Option<(CoinId, u64)>)> {
        match *self {
            ProgramAction::Publish { .. } => None,
            ProgramAction::Call {
                ref program,
                ref input,
            } => Some((program, input, None)),
            ProgramAction::CallWith {
                ref program,
                ref input,
                coin,
                amount,
            } => Some((program, input, Some((coin, amount)))),
        }
    }
}

pub struct Program {
    pub code: Vec<Op>,
    pub memory: Vec<Value>,
    /// The money it was paid and hasn't paid out.
    pub held: i64,
    /// The same for coins that people made. One that it has none of isn't in here.
    pub coins: HashMap<CoinId, u64>,
}

#[derive(Default)]
pub struct ProgramBook {
    programs: HashMap<ProgramId, Program>,
}

impl ProgramBook {
    pub fn get(&self, id: &ProgramId) -> Option<&Program> {
        self.programs.get(id)
    }

    /// Every program, and the money it holds.
    pub fn iter<'a>(&'a self) -> impl Iterator<Item = (ProgramId, i64)> + 'a {
        self.programs.iter().map(|(id, program)| (*id, program.held))
    }

    /// Add a program with an empty memory. The caller checks that `id` hasn't been used before.
    pub fn publish(&mut self, id: ProgramId, code: Vec<Op>) {
        let memory = vec![Value::Number(0); MEMORY_SLOTS];
        let program = Program {
            code,
            memory,
            held: 0,
            coins: HashMap::new(),
        };
        self.programs.insert(id, program);
    }

    /// Run a program with `paid` added to its money and `came` to its coins, and return what it
    /// does with them. The caller of this function moves both in and out of people's balances.
    /// If the program fails, it keeps the memory, the money and the coins it had before.
    pub fn call(
        &mut self,
        id: &ProgramId,
        caller: PublicKey,
        paid: i64,
        came: Option<(CoinId, u64)>,
        time: i64,
        input: &[Value],
    ) -> Result<Outcome> {
        let program = self.programs.get_mut(id);
        let program = program.ok_or(ProgramError::NoSuchProgram)?;
        // Ethereum lost many coins in contracts that had no way to send them on.
        if came.is_some() && !program.code.contains(&Op::Send) {
            return Err(ProgramError::NoUseForCoins);
        }
        let held = program.held.checked_add(paid).ok_or(ProgramError::TooBig)?;
        let call = Call {
            caller,
            paid,
            held,
            time,
            input: input.to_vec(),
        };
        let outcome =
            run_with_coins(&program.code, &call, came, &program.coins, &program.memory)?;

        // `run` made sure that the payments don't add up to more than `held`.
        let paid_out: i64 = outcome.payments.iter().map(|payment| payment.tokens).sum();
        program.held = held - paid_out;
        program.memory = outcome.memory.clone();
        for (coin, left) in &outcome.coins {
            if *left == 0 {
                program.coins.remove(coin);
            } else {
                program.coins.insert(*coin, *left);
            }
        }
        Ok(outcome)
    }
}
