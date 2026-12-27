//! The `program` module runs small programs that people write themselves. A program is a list of
//! steps that work on a stack of values, the way Bitcoin's Script and Ethereum's virtual machine
//! do. It can remember a few values between calls and pay out the money it holds.
//! Nothing here touches the ledger: `run` only says what should happen.

use bincode::serialize;
use plan::Payment;
use signature::{PublicKey, Signature};
use std::collections::HashMap;
use std::result;
use user_coin::CoinId;

/// How many values a program can remember.
pub const MEMORY_SLOTS: usize = 8;

/// How many steps one call may take. There is no way to tell beforehand whether a program ends,
/// so stop it when it has had its share. Solana caps each transaction's work in a similar way.
pub const MAX_STEPS: usize = 1_000;

/// How long a program may be. The transaction that publishes it has to fit in one packet.
pub const MAX_CODE_BYTES: usize = 340;

/// How long it may be if it is published in parts.
pub const MAX_LONG_CODE_BYTES: usize = 2_000;

/// How many values a caller can send along. They have to fit in a packet too.
pub const MAX_INPUTS: usize = 5;

/// How many notes one call may write. Every machine has to keep them. Nothing limits how many a
/// program collects over time. Whoever calls it pays once for each, see `fee`. On Solana, storage costs
/// a deposit, and whoever clears it up gets that back.
pub const MAX_NOTES: usize = 16;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub enum Value {
    Number(i64),
    Person(PublicKey),
    /// A coin that somebody made, or a program. Both are named by the signature of the
    /// transaction that made them. For a coin this is which one, not how much of it.
    Coin(CoinId),
}

/// What a program remembers besides its slots. Each note is filed under two values, such as a
/// number that says what it is about and the person it is about. Contracts on Ethereum keep
/// their balances like this, in what Solidity calls a mapping.
pub type Notebook = HashMap<(Value, Value), Value>;

/// How many programs can run because of one transaction.
pub const MAX_CALLS: usize = 4;

/// Some of a coin that people made. A call can bring this along.
pub type SomeCoins = (CoinId, i64);

/// A program paying out coins that people made.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct CoinPayment {
    pub coin: CoinId,
    pub amount: i64,
    pub to: PublicKey,
}

/// A program calling another one.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct NextCall {
    pub program: Signature,
    pub tokens: i64,
    pub input: Vec<Value>,
}

/// What a program has besides its slots and its money.
#[derive(Default)]
pub struct Belongings {
    pub notebook: Notebook,
    pub coins: HashMap<CoinId, u64>,
}

/// One step. Steps take their values from the top of the stack and put the result back there.
/// Where two are taken, the one that was put down first is on the left.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Op {
    Push(Value),
    /// Who is calling the program. This can also be another program.
    Caller,
    /// How much money came with this call.
    Paid,
    /// One of the values the caller sent along.
    Input(u8),
    /// Read a memory slot.
    Load(u8),
    /// Take a value and keep it in a memory slot.
    Store(u8),
    Add,
    Subtract,
    /// One if the left number is smaller, zero if not.
    Less,
    /// One if both values are the same, zero if not.
    Equal,
    /// Go on from another step. The number after the last step ends the program.
    Jump(u16),
    /// Take a number and jump unless it is zero.
    JumpIf(u16),
    /// Take a number and refuse the whole call if it is zero.
    Require,
    /// Take a person and an amount, and pay them.
    Pay,
    /// The time on the ledger's clock, in seconds since 1970. Everyone who replays the ledger
    /// has to see the same time, so it can't be the time on their own machine. Solana gives
    /// its programs a clock for the same reason.
    Now,
    /// Take the two values that a note is filed under, and read it. Without a note it is zero.
    Recall,
    /// Take the two values to file a note under, and then what to write in it.
    Remember,
    /// Which coin came with this call. Zero if it was only money.
    Coin,
    /// How much of that coin came with it.
    CoinsPaid,
    /// Take a person, a coin and an amount, and pay them that. On Solana too, a program can hold
    /// tokens that anybody made, through an account that only it can sign for.
    PayCoins,
    /// Take a program, an amount of money, and then this many values to say to it. The call is
    /// made when this program is done, so it can't get anything back. On Ethereum and Solana the
    /// call happens right away. There, whoever is called may call back into a program that is
    /// only half done, and it takes extra rules or extra care to make that safe.
    Call(u8),
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ProgramError {
    /// The program itself said no.
    Refused,
    /// Nobody published a program at this address.
    NoSuchProgram,
    TooManySteps,
    /// It reached for a value, a slot or a step that doesn't exist.
    NothingThere,
    /// It used a person as a number, or a number as a person.
    WrongKind,
    /// The result doesn't fit in a number.
    TooBig,
    NotEnoughMoney,
    /// It wrote more notes than one call may.
    TooMuchToRemember,
    /// It doesn't hold that much of the coin.
    NotEnoughCoins,
    /// More programs would have to run than one transaction may start.
    TooManyCalls,
    /// Whoever called can't pay for how long this ran, see `fee`.
    TooExpensive,
}

pub type Result<T> = result::Result<T, ProgramError>;

pub struct Call {
    pub caller: PublicKey,
    pub paid: i64,
    /// All the money the program holds, with `paid` already in it.
    pub held: i64,
    /// What the ledger's clock says, in seconds since 1970.
    pub time: i64,
    pub input: Vec<Value>,
}

/// What a call leads to. A call that fails has no outcome, so it can't leave half its work behind.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Outcome {
    pub memory: Vec<Value>,
    pub payments: Vec<Payment>,
    /// What it pays out in coins that people made.
    pub coin_payments: Vec<CoinPayment>,
    /// What it wants other programs to do next.
    pub calls: Vec<NextCall>,
    /// How much it holds now of every coin that came or went.
    pub coins: HashMap<CoinId, u64>,
    /// The notes that it wrote. The others stay as they are.
    pub written: Notebook,
    /// How many steps it took.
    pub steps: usize,
}

fn pop(stack: &mut Vec<Value>) -> Result<Value> {
    stack.pop().ok_or(ProgramError::NothingThere)
}

fn pop_number(stack: &mut Vec<Value>) -> Result<i64> {
    match pop(stack)? {
        Value::Number(n) => Ok(n),
        _ => Err(ProgramError::WrongKind),
    }
}

fn pop_person(stack: &mut Vec<Value>) -> Result<PublicKey> {
    match pop(stack)? {
        Value::Person(person) => Ok(person),
        _ => Err(ProgramError::WrongKind),
    }
}

fn pop_coin(stack: &mut Vec<Value>) -> Result<CoinId> {
    match pop(stack)? {
        Value::Coin(coin) => Ok(coin),
        _ => Err(ProgramError::WrongKind),
    }
}

fn read(values: &[Value], index: u8) -> Result<Value> {
    let value = values.get(index as usize).cloned();
    value.ok_or(ProgramError::NothingThere)
}

/// Look for mistakes that show without running anything: jumps to nowhere and memory that isn't
/// there. Solana also checks a program before it can be used, and looks at far more.
/// Passing this doesn't mean the program works. `run` still checks every step.
pub fn check(code: &[Op]) -> bool {
    check_up_to(code, MAX_CODE_BYTES)
}

/// The same for a program that may have another length.
pub fn check_up_to(code: &[Op], max_bytes: usize) -> bool {
    let steps_exist = code.iter().all(|op| match *op {
        Op::Load(slot) | Op::Store(slot) => (slot as usize) < MEMORY_SLOTS,
        Op::Jump(step) | Op::JumpIf(step) => step as usize <= code.len(),
        Op::Call(count) => (count as usize) <= MAX_INPUTS,
        _ => true,
    });
    let bytes = serialize(code).unwrap().len();
    !code.is_empty() && bytes <= max_bytes && steps_exist
}

/// Run a program from its first step. The same call on the same memory always ends the same way,
/// so everyone who replays the ledger gets the same answer.
pub fn run(code: &[Op], call: &Call, memory: &[Value]) -> Result<Outcome> {
    run_with(code, call, memory, &Belongings::default(), None, None)
}

/// The same for a program that has `belongings`, and a call that may bring coins. The outcome
/// only names what changed, so a big notebook doesn't have to be copied for every call. `by` is
/// the program that makes this call. If there is one, it is who the caller seems to be, because
/// a person who called that one didn't agree to anything here.
pub fn run_with(
    code: &[Op],
    call: &Call,
    memory: &[Value],
    belongings: &Belongings,
    brought: Option<SomeCoins>,
    by: Option<Signature>,
) -> Result<Outcome> {
    let mut written = Notebook::new();
    let (mut coins, mut coin_payments, mut calls) = (HashMap::new(), vec![], vec![]);
    let held_before = |coin: &CoinId| belongings.coins.get(coin).cloned().unwrap_or(0);
    if let Some((coin, amount)) = brought {
        let held = held_before(&coin).checked_add(amount.max(0) as u64);
        coins.insert(coin, held.ok_or(ProgramError::TooBig)?);
    }
    let mut memory = memory.to_vec();
    let mut payments = vec![];
    let mut held = call.held;
    let mut stack = vec![];
    let mut next = 0;

    for steps in 0..MAX_STEPS {
        if next == code.len() {
            return Ok(Outcome { memory, payments, coin_payments, calls, coins, written, steps });
        }
        let op = *code.get(next).ok_or(ProgramError::NothingThere)?;
        next += 1;

        match op {
            Op::Push(value) => stack.push(value),
            Op::Caller => stack.push(by.map_or(Value::Person(call.caller), Value::Coin)),
            Op::Paid => stack.push(Value::Number(call.paid)),
            Op::Now => stack.push(Value::Number(call.time)),
            Op::Input(index) => stack.push(read(&call.input, index)?),
            Op::Load(slot) => stack.push(read(&memory, slot)?),
            Op::Store(slot) => {
                let value = pop(&mut stack)?;
                let place = memory.get_mut(slot as usize);
                *place.ok_or(ProgramError::NothingThere)? = value;
            }
            Op::Add | Op::Subtract => {
                let right = pop_number(&mut stack)?;
                let left = pop_number(&mut stack)?;
                let result = if op == Op::Add {
                    left.checked_add(right)
                } else {
                    left.checked_sub(right)
                };
                stack.push(Value::Number(result.ok_or(ProgramError::TooBig)?));
            }
            Op::Less => {
                let right = pop_number(&mut stack)?;
                let left = pop_number(&mut stack)?;
                stack.push(Value::Number((left < right) as i64));
            }
            Op::Equal => {
                let same = pop(&mut stack)? == pop(&mut stack)?;
                stack.push(Value::Number(same as i64));
            }
            Op::Jump(step) => next = step as usize,
            Op::JumpIf(step) => if pop_number(&mut stack)? != 0 {
                next = step as usize;
            },
            Op::Require => if pop_number(&mut stack)? == 0 {
                return Err(ProgramError::Refused);
            },
            Op::Pay => {
                let tokens = pop_number(&mut stack)?;
                let to = pop_person(&mut stack)?;
                if tokens < 0 || tokens > held {
                    return Err(ProgramError::NotEnoughMoney);
                }
                held -= tokens;
                payments.push(Payment { tokens, to });
            }
            Op::Recall => {
                let second = pop(&mut stack)?;
                let place = (pop(&mut stack)?, second);
                let note = written.get(&place).or_else(|| belongings.notebook.get(&place));
                stack.push(note.cloned().unwrap_or(Value::Number(0)));
            }
            Op::Remember => {
                let value = pop(&mut stack)?;
                let second = pop(&mut stack)?;
                written.insert((pop(&mut stack)?, second), value);
                if written.len() > MAX_NOTES {
                    return Err(ProgramError::TooMuchToRemember);
                }
            }
            Op::Coin => stack.push(brought.map_or(Value::Number(0), |(coin, _)| Value::Coin(coin))),
            Op::CoinsPaid => stack.push(Value::Number(brought.map_or(0, |(_, amount)| amount))),
            Op::PayCoins => {
                let amount = pop_number(&mut stack)?;
                let coin = pop_coin(&mut stack)?;
                let to = pop_person(&mut stack)?;
                let held = coins.entry(coin).or_insert_with(|| held_before(&coin));
                if amount < 0 || amount as u64 > *held {
                    return Err(ProgramError::NotEnoughCoins);
                }
                *held -= amount as u64;
                coin_payments.push(CoinPayment { coin, amount, to });
            }
            Op::Call(count) => {
                let start = stack.len().checked_sub(count as usize);
                let input = stack.split_off(start.ok_or(ProgramError::NothingThere)?);
                let tokens = pop_number(&mut stack)?;
                let program = pop_coin(&mut stack)?;
                if tokens < 0 || tokens > held {
                    return Err(ProgramError::NotEnoughMoney);
                }
                if calls.len() >= MAX_CALLS {
                    return Err(ProgramError::TooManyCalls);
                }
                held -= tokens;
                calls.push(NextCall { program, tokens, input });
            }
        }
    }
    Err(ProgramError::TooManySteps)
}
