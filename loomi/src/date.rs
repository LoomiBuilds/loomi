//! The `date` crate reads and writes the dates in events and plans. Signatures are over them, so there is one
//! way only to write each, and it is the one that was always used here: `2014-11-14T08:09:10Z`, with three,
//! six or nine more digits if there is a part of a second.
//!
//! They come from anyone, in messages, and are read before a signature can be looked at. The library that
//! did this before takes many other ways to write a date. It stops the whole thread at some of them, and what
//! it reads isn't always as long when it is written again. So here nothing else is taken, and it is read by
//! hand. A year before 1970 or after 9999 is refused too.

use chrono::prelude::*;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// This many letters come before the part of a second.
const WHOLE: usize = 19;

pub fn serialize<S: Serializer>(date: &DateTime<Utc>, out: S) -> Result<S::Ok, S::Error> {
    Serialize::serialize(date, out)
}

pub fn deserialize<'de, D: Deserializer<'de>>(data: D) -> Result<DateTime<Utc>, D::Error> {
    let text = String::deserialize(data)?;
    read(&text).ok_or_else(|| D::Error::custom("this isn't how a date is written"))
}

/// Digits only, so no sign and no space.
fn number(letters: &[u8]) -> Option<u32> {
    letters.iter().try_fold(0u32, |number, letter| match *letter {
        b'0'..=b'9' => number.checked_mul(10)?.checked_add(u32::from(letter - b'0')),
        _ => None,
    })
}

/// None if it is written in any other way than `serialize` does it.
pub fn read(text: &str) -> Option<DateTime<Utc>> {
    let letters = text.as_bytes().strip_suffix(b"Z")?;
    let whole = letters.get(..WHOLE)?;
    let marks = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if marks.iter().any(|(place, mark)| whole[*place] != *mark) {
        return None;
    }
    let nanos = match letters[WHOLE..] {
        [] => 0,
        [b'.', ref part @ ..] => match part.len() {
            3 => number(part)? * 1_000_000,
            6 => number(part)? * 1_000,
            9 => number(part)?,
            _ => return None,
        },
        _ => return None,
    };
    let year = number(&whole[..4]).filter(|year| *year >= 1970)?;
    let day = Utc.ymd_opt(year as i32, number(&whole[5..7])?, number(&whole[8..10])?).single()?;
    let (hour, minute, second) = (number(&whole[11..13])?, number(&whole[14..16])?, number(&whole[17..])?);
    let date = day.and_hms_nano_opt(hour, minute, second, nanos)?;
    // A part of a second can still have more digits than it needs.
    Some(date).filter(|date| format!("{:?}", date) == text)
}
