//! The `program_book` module keeps the programs that people published to the ledger.
//!
//! On Solana a program lives in an account, and its memory lives in other accounts. On Ethereum
//! a contract has its code and its memory together at one address, and that is closer to this.
//! The address here is the signature of the transaction that published it, as with a `CoinId`.

use plan::Payment;
use bincode::serialize;
use holding::Holding;
use program::{check, check_up_to, run_with, Belongings, Call, CoinPayment, NextCall, Notebook, Op,
              Outcome, ProgramError, Result, SomeCoins, Value, MAX_CALLS, MAX_INPUTS,
              MAX_LONG_CODE_BYTES, MEMORY_SLOTS};
use signature::{PublicKey, Signature};
use std::collections::{HashMap, HashSet, VecDeque};
use std::mem;
use user_coin::CoinId;

/// How long a call may be. The transaction around it has to fit in one packet.
const MAX_CALL_BYTES: usize = 310;

/// How long one part of a program may be, for the same reason.
const MAX_PART_BYTES: usize = 264;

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
    /// Write down some steps that go on from an earlier part, or from nothing. They can't be
    /// called yet. A part never changes, so whoever goes on from it knows what they get.
    /// On Solana a program doesn't fit in one transaction either. There, as far as I know, the
    /// pieces are written into an account first, and the program is made from that.
    Part {
        after: Option<ProgramId>,
        code: Vec<Op>,
    },
    /// Publish a program that is made of an earlier part and these steps.
    Finish { after: ProgramId, code: Vec<Op> },
}

/// Cut a program into parts that are short enough. Put together again they are the same.
pub fn cut(code: &[Op]) -> Vec<Vec<Op>> {
    let mut parts: Vec<Vec<Op>> = vec![];
    for op in code {
        let fits = parts.last_mut().map_or(false, |part| {
            part.push(*op);
            let fits = is_part(part);
            if !fits {
                part.pop();
            }
            fits
        });
        if !fits {
            parts.push(vec![*op]);
        }
    }
    parts
}

fn is_part(code: &[Op]) -> bool {
    !code.is_empty() && serialize(code).unwrap().len() <= MAX_PART_BYTES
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
            ProgramAction::Part { ref code, .. } | ProgramAction::Finish { ref code, .. } => {
                tokens == 0 && is_part(code)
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
            ProgramAction::Part { .. } | ProgramAction::Finish { .. } => None,
            ProgramAction::Call { ref program, ref input } => Some((program, None, input)),
            ProgramAction::CallWithCoins { ref program, coins, ref input } => {
                Some((program, Some(coins), input))
            }
        }
    }

    /// The steps that this writes down. None if it is a call.
    pub fn code(&self) -> Option<&[Op]> {
        match *self {
            ProgramAction::Publish { ref code }
            | ProgramAction::Part { ref code, .. }
            | ProgramAction::Finish { ref code, .. } => Some(code),
            ProgramAction::Call { .. } | ProgramAction::CallWithCoins { .. } => None,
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
    /// How many steps it took.
    pub steps: usize,
    /// How many notes it wrote.
    pub notes: usize,
}

/// How a program was before a call, as far as the call changed it.
struct Before {
    id: ProgramId,
    memory: Vec<Value>,
    held: i64,
    coins: HashMap<CoinId, u64>,
    notes: Notebook,
}

impl Before {
    /// What the call may have changed.
    fn changed(&self, program: &Program) -> Vec<Holding> {
        let id = self.id;
        let slots = (0..).zip(self.memory.iter().zip(&program.memory));
        let slots = slots.filter(|(_, (old, new))| old != new);
        let mut changed: Vec<_> =
            slots.map(|(slot, _)| Holding::Slot { program: id, slot }).collect();
        changed.push(Holding::Program(id));
        changed.extend(self.coins.keys().map(|coin| Holding::ProgramCoin { program: id, coin: *coin }));
        changed.extend(self.notes.keys().map(|&(first, second)| {
            Holding::Note { program: id, first, second }
        }));
        changed
    }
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
    /// The steps up to the end of each part. Nothing removes a part that nobody goes on from.
    parts: HashMap<ProgramId, Vec<Op>>,
    /// What calls changed since `take_changed`. A new program has nothing yet, so it isn't in here.
    changed: HashSet<Holding>,
}

impl ProgramBook {
    pub fn get(&self, id: &ProgramId) -> Option<&Program> {
        self.programs.get(id)
    }

    /// Every program and its address.
    pub fn iter<'a>(&'a self) -> impl Iterator<Item = (&'a ProgramId, &'a Program)> + 'a {
        self.programs.iter()
    }

    /// What may have changed since the last time that somebody asked.
    pub(crate) fn take_changed<'a>(&'a mut self) -> impl Iterator<Item = Holding> + 'a {
        self.changed.drain()
    }

    /// Carry out an action that writes down steps. A call does nothing here. The caller checks
    /// the action, and that `id` hasn't been used before.
    pub fn write_down(&mut self, id: ProgramId, action: &ProgramAction) -> Result<()> {
        match *action {
            ProgramAction::Publish { ref code } => self.publish(id, code.clone()),
            ProgramAction::Part { ref after, ref code } => {
                let code = self.go_on(after.as_ref(), code)?;
                self.parts.insert(id, code);
            }
            ProgramAction::Finish { ref after, ref code } => {
                let code = self.go_on(Some(after), code)?;
                // It isn't too long, so a slot or a step must be missing.
                if !check_up_to(&code, MAX_LONG_CODE_BYTES) {
                    return Err(ProgramError::NothingThere);
                }
                self.publish(id, code);
            }
            ProgramAction::Call { .. } | ProgramAction::CallWithCoins { .. } => {}
        }
        Ok(())
    }

    fn go_on(&self, after: Option<&ProgramId>, code: &[Op]) -> Result<Vec<Op>> {
        let mut whole = match after {
            Some(id) => self.parts.get(id).cloned().ok_or(ProgramError::NoSuchProgram)?,
            None => vec![],
        };
        whole.extend(code);
        if serialize(&whole).unwrap().len() > MAX_LONG_CODE_BYTES {
            return Err(ProgramError::TooBig);
        }
        Ok(whole)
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
    /// too, in and out. Returns what each program did, starting with this one.
    ///
    /// The calls that a program makes come after it, in the order that it made them. If one of
    /// them fails, everything is put back as it was.
    pub fn call_with(
        &mut self,
        id: &ProgramId,
        caller: PublicKey,
        paid: i64,
        brought: Option<SomeCoins>,
        time: i64,
        input: &[Value],
    ) -> Result<Vec<Work>> {
        self.call_if(id, caller, paid, brought, time, input, &|_| true)
    }

    /// The same for someone who has to pay for the work. `can_pay` is asked after each program
    /// that ran, with everything that was done so far. If it says no, nothing happened. So a program
    /// can't make the machines go on working for a caller who has no money.
    pub fn call_if(
        &mut self,
        id: &ProgramId,
        caller: PublicKey,
        paid: i64,
        brought: Option<SomeCoins>,
        time: i64,
        input: &[Value],
        can_pay: &dyn Fn(&[Work]) -> bool,
    ) -> Result<Vec<Work>> {
        let (mut done, mut changed) = (vec![], vec![]);
        let result =
            self.call_all(id, caller, paid, brought, time, input, can_pay, &mut done, &mut changed);
        // One that was called twice is in here twice.
        for before in changed.into_iter().rev() {
            let program = self.programs.get_mut(&before.id).expect("it was just called");
            if result.is_ok() {
                self.changed.extend(before.changed(program));
            } else {
                program.undo(before);
            }
        }
        result.map(|_| done)
    }

    fn call_all(
        &mut self,
        id: &ProgramId,
        caller: PublicKey,
        paid: i64,
        mut brought: Option<SomeCoins>,
        time: i64,
        input: &[Value],
        can_pay: &dyn Fn(&[Work]) -> bool,
        done: &mut Vec<Work>,
        changed: &mut Vec<Before>,
    ) -> Result<()> {
        let first = NextCall {
            program: *id,
            tokens: paid,
            input: input.to_vec(),
        };
        let mut waiting = VecDeque::new();
        waiting.push_back((first, None));
        while let Some((next, by)) = waiting.pop_front() {
            if done.len() >= MAX_CALLS {
                return Err(ProgramError::TooManyCalls);
            }
            let program = self.programs.get_mut(&next.program);
            let program = program.ok_or(ProgramError::NoSuchProgram)?;
            let held = program.held.checked_add(next.tokens).ok_or(ProgramError::TooBig)?;
            let call = Call {
                caller,
                paid: next.tokens,
                held,
                time,
                input: next.input,
            };
            // Only the first one gets the coins. A program can't pass any on yet.
            let coins = brought.take();
            let mut outcome =
                run_with(&program.code, &call, &program.memory, &program.belongings, coins, by)?;

            // `run_with` made sure that all of this doesn't add up to more than `held`.
            let payments = mem::replace(&mut outcome.payments, vec![]);
            let calls = mem::replace(&mut outcome.calls, vec![]);
            let paid_out: i64 = payments.iter().map(|payment| payment.tokens).sum();
            let handed_on: i64 = calls.iter().map(|call| call.tokens).sum();
            let held = held - paid_out - handed_on;
            let by = Some(next.program);
            waiting.extend(calls.iter().cloned().map(|call| (call, by)));
            done.push(Work {
                program: next.program,
                payments,
                coin_payments: mem::replace(&mut outcome.coin_payments, vec![]),
                calls,
                held,
                steps: outcome.steps,
                notes: outcome.written.len(),
            });
            changed.push(program.update(next.program, held, outcome));
            if !can_pay(done) {
                return Err(ProgramError::TooExpensive);
            }
        }
        Ok(())
    }
}
