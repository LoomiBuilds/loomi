//! The `program_text` module turns plain words into a program, and a program back into words.
//!
//! The words come in the order they are carried out, so `2 3 add` leaves five. Forth is written
//! this way, and so is Bitcoin's Script. A jump goes to a place with a name, as in an assembler:
//!
//! ```text
//! load 0  paid  less  require   # everything after this sign is a comment
//! load 1  jump-if done
//! caller  5  pay
//! done:
//! ```
//!
//! A person is written as the 64 hex digits of their public key, and a coin or a program
//! as the 128 hex digits of the signature that made it.

use program::{check_up_to, Op, Value, MAX_CODE_BYTES, MAX_INPUTS, MAX_LONG_CODE_BYTES,
              MEMORY_SLOTS};
use signature::PublicKey;
use std::collections::HashMap;
use std::fmt;
use user_coin::CoinId;

/// What is wrong with a text, and the line it is on. The first line is one.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Mistake {
    pub line: usize,
    pub problem: String,
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.problem)
    }
}

/// Read a program. What comes back always passes `program::check`, so it can be published.
pub fn parse(text: &str) -> Result<Vec<Op>, Mistake> {
    parse_up_to(text, MAX_CODE_BYTES)
}

/// The same for a program that may be published in parts. See `Transaction::new_long_program`.
pub fn parse_long(text: &str) -> Result<Vec<Op>, Mistake> {
    parse_up_to(text, MAX_LONG_CODE_BYTES)
}

fn parse_up_to(text: &str, max_bytes: usize) -> Result<Vec<Op>, Mistake> {
    let mut words = text.lines().enumerate().flat_map(|(i, line)| {
        let line = line.split('#').next().unwrap_or("");
        line.split_whitespace().map(move |word| (i + 1, word))
    });
    let mut code = vec![];
    let mut places = HashMap::new();
    let mut jumps = vec![];

    while let Some((line, word)) = words.next() {
        let mistake = |problem| Mistake { line, problem };
        if word.ends_with(':') {
            let name = &word[..word.len() - 1];
            if name.is_empty() {
                return Err(mistake("this place has no name".to_string()));
            }
            if places.insert(name, code.len()).is_some() {
                return Err(mistake(format!("there are two places called {}", name)));
            }
            continue;
        }

        // The word that belongs to this one, such as the slot after `load`.
        let mut after = || match words.next() {
            Some((same, word)) if same == line => Ok(word),
            _ => Err(mistake(format!("{} needs something after it", word))),
        };
        let slot = |text: &str| match text.parse::<u8>() {
            Ok(slot) if (slot as usize) < MEMORY_SLOTS => Ok(slot),
            _ => Err(mistake(format!("there is no memory slot {}", text))),
        };
        let op = match word {
            "caller" => Op::Caller,
            "paid" => Op::Paid,
            "now" => Op::Now,
            "input" => {
                let index = after()?;
                let no_input = |_| mistake(format!("there is no input {}", index));
                Op::Input(index.parse().map_err(no_input)?)
            }
            "load" => Op::Load(slot(after()?)?),
            "store" => Op::Store(slot(after()?)?),
            "call" => {
                let count = after()?;
                match count.parse::<u8>() {
                    Ok(count) if (count as usize) <= MAX_INPUTS => Op::Call(count),
                    _ => return Err(mistake(format!("a call can't say {} things", count))),
                }
            }
            "add" => Op::Add,
            "subtract" => Op::Subtract,
            "less" => Op::Less,
            "equal" => Op::Equal,
            "require" => Op::Require,
            "pay" => Op::Pay,
            "recall" => Op::Recall,
            "remember" => Op::Remember,
            "coin" => Op::Coin,
            "coins-paid" => Op::CoinsPaid,
            "pay-coins" => Op::PayCoins,
            // The place may come later in the text, so fill in the step at the end.
            "jump" | "jump-if" => {
                jumps.push((code.len(), line, after()?));
                if word == "jump" {
                    Op::Jump(0)
                } else {
                    Op::JumpIf(0)
                }
            }
            _ => {
                let value = parse_value(word);
                Op::Push(value.ok_or_else(|| mistake(format!("there is no word {}", word)))?)
            }
        };
        code.push(op);
    }

    let last_line = text.lines().count().max(1);
    let whole = |problem: &str| Mistake {
        line: last_line,
        problem: problem.to_string(),
    };
    if code.is_empty() {
        return Err(whole("there are no steps"));
    }
    // The slots are fine and the jumps don't go anywhere yet, so only its length can be wrong.
    if !check_up_to(&code, max_bytes) {
        return Err(whole("the program is too long"));
    }

    for (index, line, name) in jumps {
        let step = *places.get(name).ok_or_else(|| Mistake {
            line,
            problem: format!("there is no place called {}", name),
        })?;
        code[index] = match code[index] {
            Op::Jump(_) => Op::Jump(step as u16),
            _ => Op::JumpIf(step as u16),
        };
    }
    Ok(code)
}

/// Is this the same program as `form`, apart from the values in `blanks`? Returns what is there
/// instead of each of them. One that is in the form more than once has to be the same each time.
pub fn read_form(code: &[Op], form: &[Op], blanks: &[Value]) -> Option<Vec<Value>> {
    let mut found: Vec<Option<Value>> = vec![None; blanks.len()];
    if code.len() != form.len() {
        return None;
    }
    for (op, expected) in code.iter().zip(form) {
        let blank = blanks.iter().position(|blank| *expected == Op::Push(*blank));
        match (blank, *op) {
            (Some(index), Op::Push(value)) => {
                if found[index].map_or(false, |before| before != value) {
                    return None;
                }
                found[index] = Some(value);
            }
            _ if op == expected => {}
            _ => return None,
        }
    }
    found.into_iter().collect()
}

/// A key can be all digits, so look for one before trying a number.
fn parse_value(word: &str) -> Option<Value> {
    if word.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        if word.len() == 64 {
            let mut person = PublicKey::default();
            read_hex(word, &mut person)?;
            return Some(Value::Person(person));
        }
        if word.len() == 128 {
            let mut coin = CoinId::default();
            read_hex(word, &mut coin)?;
            return Some(Value::Coin(coin));
        }
    }
    word.parse().ok().map(Value::Number)
}

fn read_hex(word: &str, bytes: &mut [u8]) -> Option<()> {
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&word[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(())
}

fn write_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{:02x}", byte)).collect()
}

/// Write a program with one step on each line. Names and comments aren't in the ledger, so the
/// places that jumps go to are named after their step.
pub fn write(code: &[Op]) -> String {
    let is_place = |step: usize| {
        code.iter().any(|op| match *op {
            Op::Jump(to) | Op::JumpIf(to) => to as usize == step,
            _ => false,
        })
    };
    let mut text = String::new();
    for step in 0..code.len() + 1 {
        if is_place(step) {
            text += &format!("step-{}:\n", step);
        }
        if let Some(op) = code.get(step) {
            text += &write_op(op);
            text += "\n";
        }
    }
    text
}

fn write_op(op: &Op) -> String {
    let word = match *op {
        Op::Push(Value::Number(n)) => return n.to_string(),
        Op::Push(Value::Person(ref person)) => return write_hex(person),
        Op::Push(Value::Coin(ref coin)) => return write_hex(coin),
        Op::Input(index) => return format!("input {}", index),
        Op::Call(count) => return format!("call {}", count),
        Op::Load(slot) => return format!("load {}", slot),
        Op::Store(slot) => return format!("store {}", slot),
        Op::Jump(step) => return format!("jump step-{}", step),
        Op::JumpIf(step) => return format!("jump-if step-{}", step),
        Op::Caller => "caller",
        Op::Paid => "paid",
        Op::Now => "now",
        Op::Add => "add",
        Op::Subtract => "subtract",
        Op::Less => "less",
        Op::Equal => "equal",
        Op::Require => "require",
        Op::Pay => "pay",
        Op::Recall => "recall",
        Op::Remember => "remember",
        Op::Coin => "coin",
        Op::CoinsPaid => "coins-paid",
        Op::PayCoins => "pay-coins",
    };
    word.to_string()
}
