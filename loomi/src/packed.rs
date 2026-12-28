//! The `packed` crate writes events down in fewer bytes, for when they are sent. What fits into a
//! turn is limited, so shorter payments mean more of them.
//!
//! An ordinary payment says its amount twice, has a length in front of every key although they are
//! all as long, and names the same recent entry as hundreds of others. The short form says each of
//! these once. What a signature covers doesn't change, and what comes out is exactly what went in.
//! Anything that isn't an ordinary payment is written as it was. A private payment is nearly all
//! keys and proofs, which look like random numbers, so there is nothing to leave out.
//!
//! Turns from a time when nobody was there are left out. Anyone can work them out again from the one
//! before, so it is enough to say how many there were. Whoever unpacks them has to say how many
//! there may be, or a few bytes could fill up the memory of a computer.
//!
//! Solana's transactions name every key once and point to it by its place in a list. This does
//! that for the recent entry only.

use bincode::{deserialize, serialize, serialized_size};
use entry::Entry;
use event::Event;
use generic_array::GenericArray;
use hash::Hash;
use plan::{Payment, Plan};
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use transaction::Transaction;

/// How many different recent entries to list. That's what one byte can point to.
const MAX_IDS: usize = 256;

/// How many turns without anybody there can be in something that a stranger may have sent. It
/// takes about as long to work them out as to check a few signatures.
pub const MAX_SILENT: u64 = 1_000;

#[derive(Serialize, Deserialize)]
enum Short {
    Payment {
        from: [u8; 32],
        to: [u8; 32],
        tokens: i64,
        /// Where the `last_id` is in the list.
        id: u8,
        /// The two halves of the signature.
        sig: [[u8; 32]; 2],
    },
    Other(Event),
}

/// Some events in their short form.
#[derive(Serialize, Deserialize, Default)]
pub struct Packed {
    ids: Vec<[u8; 32]>,
    events: Vec<Short>,
}

impl Packed {
    pub fn new<'a, I: IntoIterator<Item = &'a Event>>(events: I) -> Self {
        let mut packed = Packed::default();
        for event in events {
            packed.push(event);
        }
        packed
    }

    /// Add an event, and return how many bytes longer this got.
    pub fn push(&mut self, event: &Event) -> usize {
        let ids = self.ids.len();
        let short = self.shorten(event).unwrap_or_else(|| Short::Other(event.clone()));
        let size = serialized_size(&short).unwrap() as usize + (self.ids.len() - ids) * 32;
        self.events.push(short);
        size
    }

    /// Take out the last event again, as if it had never been added.
    pub fn undo(&mut self) {
        if let Some(Short::Payment { id, .. }) = self.events.pop() {
            let is_same = |other: &Short| match *other {
                Short::Payment { id: other, .. } => other == id,
                Short::Other(_) => false,
            };
            // The recent entry was listed for this one if nobody else needs it.
            if id as usize + 1 == self.ids.len() && !self.events.iter().rev().any(is_same) {
                self.ids.pop();
            }
        }
    }

    /// None if this isn't an ordinary payment, or if the list is full.
    fn shorten(&mut self, event: &Event) -> Option<Short> {
        let (tr, payment) = match *event {
            Event::Transaction(ref tr) => match tr.plan {
                Plan::Pay(ref payment) if payment.tokens == tr.tokens => (tr, payment),
                _ => return None,
            },
            _ => return None,
        };
        let last_id = bytes(&tr.last_id);
        let id = self.ids.iter().position(|id| *id == last_id).unwrap_or(self.ids.len());
        if id >= MAX_IDS {
            return None;
        }
        if id == self.ids.len() {
            self.ids.push(last_id);
        }
        Some(Short::Payment {
            from: bytes(&tr.from),
            to: bytes(&payment.to),
            tokens: tr.tokens,
            id: id as u8,
            sig: [bytes(&tr.sig[..32]), bytes(&tr.sig[32..])],
        })
    }

    /// The events as they were. None if one points to an entry that isn't in the list.
    pub fn unpack(self) -> Option<Vec<Event>> {
        let ids = self.ids;
        let restore = |short| match short {
            Short::Payment { from, to, tokens, id, sig } => {
                let to = GenericArray::clone_from_slice(&to);
                Some(Event::Transaction(Transaction {
                    from: GenericArray::clone_from_slice(&from),
                    plan: Plan::Pay(Payment { tokens, to }),
                    tokens,
                    last_id: GenericArray::clone_from_slice(ids.get(id as usize)?),
                    sig: GenericArray::clone_from_slice(&sig.concat()),
                }))
            }
            Short::Other(event) => Some(event),
        };
        self.events.into_iter().map(restore).collect()
    }
}

fn bytes(slice: &[u8]) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes.copy_from_slice(slice);
    bytes
}

/// The number of hashes, the id and the events of an entry.
type PackedEntry = (u64, [u8; 32], Packed);

fn pack_entry(entry: &Entry) -> PackedEntry {
    (entry.num_hashes, bytes(&entry.id), Packed::new(&entry.events))
}

fn unpack_entries(packed: Vec<PackedEntry>) -> Option<Vec<Entry>> {
    let entry = |(num_hashes, id, events): PackedEntry| {
        let id = Hash::clone_from_slice(&id);
        Some(Entry { num_hashes, id, events: events.unpack()? })
    };
    packed.into_iter().map(entry).collect()
}

/// Turns that were left out: how many of the others come before them, and how many they are.
type Gap = (u64, u64);

fn leave_out(entries: &[Entry]) -> (Vec<PackedEntry>, Vec<Gap>) {
    let (mut kept, mut gaps): (Vec<PackedEntry>, Vec<Gap>) = (vec![], vec![]);
    for (i, entry) in entries.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| &entries[i].id);
        // One that comes first stays, because the one before it isn't here.
        if !before.map_or(false, |id| entry.is_silent(id) && entry.follows(id)) {
            kept.push(pack_entry(entry));
            continue;
        }
        let place = kept.len() as u64;
        match gaps.last_mut() {
            Some(ref mut gap) if gap.0 == place => gap.1 += 1,
            _ => gaps.push((place, 1)),
        }
    }
    (kept, gaps)
}

fn fill_in(kept: Vec<PackedEntry>, gaps: Vec<Gap>, most: u64) -> Option<Vec<Entry>> {
    let count = gaps.iter().fold(0u64, |sum, gap| sum.saturating_add(gap.1));
    if count > most {
        return None;
    }
    let mut entries = vec![];
    let mut gaps = gaps.into_iter().peekable();
    for (i, entry) in unpack_entries(kept)?.into_iter().enumerate() {
        let mut last = entry.id;
        entries.push(entry);
        if gaps.peek().map_or(false, |gap| gap.0 == i as u64 + 1) {
            for _ in 0..gaps.next()?.1 {
                let silent = Entry::new_silent(&last);
                last = silent.id;
                entries.push(silent);
            }
        }
    }
    if gaps.next().is_some() { None } else { Some(entries) }
}

/// How many bytes an entry takes up when it is sent, if it isn't left out.
pub fn size(entry: &Entry) -> usize {
    serialized_size(&pack_entry(entry)).unwrap() as usize
}

pub fn pack(entries: &[Entry]) -> Vec<u8> {
    let (kept, gaps) = leave_out(entries);
    let mut data = serialize(&kept).unwrap();
    if !gaps.is_empty() {
        data.extend(serialize(&gaps).unwrap());
    }
    data
}

/// None if these bytes don't come from `pack`. There can be more than one way to write the same
/// entries, so whoever cares has to `pack` them again and compare.
pub fn unpack(data: &[u8]) -> Option<Vec<Entry>> {
    unpack_up_to(data, MAX_SILENT)
}

/// The same with another limit on how many turns there can be that were left out.
pub fn unpack_up_to(data: &[u8], most: u64) -> Option<Vec<Entry>> {
    let kept: Vec<PackedEntry> = deserialize(data).ok()?;
    // Something can be read from fewer bytes than it takes when it is written again.
    let rest = data.get(serialized_size(&kept).ok()? as usize..)?;
    let gaps: Vec<Gap> = if rest.is_empty() { vec![] } else { deserialize(rest).ok()? };
    fill_in(kept, gaps, most)
}

/// For a field with entries that is part of a message.
pub mod entries {
    use super::*;

    pub fn serialize<S: Serializer>(entries: &[Entry], out: S) -> Result<S::Ok, S::Error> {
        leave_out(entries).serialize(out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(data: D) -> Result<Vec<Entry>, D::Error> {
        let (kept, gaps) = <(Vec<PackedEntry>, Vec<Gap>)>::deserialize(data)?;
        fill_in(kept, gaps, MAX_SILENT).ok_or_else(|| D::Error::custom("no such entries"))
    }
}

/// The same for a field with events.
pub mod events {
    use super::*;

    pub fn serialize<S: Serializer>(events: &[Event], out: S) -> Result<S::Ok, S::Error> {
        Packed::new(events).serialize(out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(data: D) -> Result<Vec<Event>, D::Error> {
        let packed = Packed::deserialize(data)?;
        packed.unpack().ok_or_else(|| D::Error::custom("no such recent entry"))
    }
}
