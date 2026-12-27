//! The `giver` crate works out what whoever hands out test money can know afterwards, from the key of that money
//! and the ledger. The `tap` keeps nothing else, so this is all there is to go through.
//!
//! They know more than a stranger does. A gift was paid with their own coins, so they can tell which payments were
//! gifts, when, and which new coin each one went into. And when somebody else pays, they know that their own
//! coins weren't it, so there are fewer than eight left that it can have been. In a young network most coins
//! belong to them, and then they may even see which gift was spent.
//!
//! What they can't find is a person. A gift goes to a one-time address, and only whoever has the secret keys
//! can tell whose that is. It is no help to know everybody's hidden address, because the coin looks the same
//! for all of them. See `one_time_address`.
//!
//! This is about what was written down. Somebody who changes their machine so that it notes who hands in each
//! wish could guess at an address on the internet from that, see `quiet`.

use commitment::Commitment;
use entry::Entry;
use event::Event;
use explorer::coin_names;
use one_time_address::ReceiverKeys;
use purse::Purse;
use ring_payment::RingPayment;
use signature::{KeyPair, KeyPairUtil};
use std::collections::HashMap;
use std::fs::read;
use std::io::Result;
use std::path::PathBuf;
use stranger::Stranger;

/// Money that went from the giver to somebody.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Gift {
    pub turn: u64,
    pub coin: Commitment,
    pub tokens: u64,
}

/// A payment that somebody else made.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Seen {
    pub turn: u64,
    /// For each coin that it used up, the ones that it can still have been.
    pub from: Vec<Vec<Commitment>>,
    pub made: Vec<Commitment>,
}

pub struct Giver {
    pub gifts: Vec<Gift>,
    pub others: Vec<Seen>,
}

impl Giver {
    /// Read a whole history with the key that the gifts came from. This believes what is in it, so check it
    /// before.
    pub fn new(history: &[Entry], keypair: &KeyPair) -> Self {
        let (owner, keys) = (keypair.pubkey(), ReceiverKeys::from_keypair(keypair));
        let (mut purse, mut own) = (Purse::empty(), HashMap::new());
        let (mut gifts, mut others): (Vec<Gift>, Vec<(u64, &RingPayment)>) = (vec![], vec![]);
        for (i, entry) in history.iter().enumerate() {
            // The first two entries are the opening.
            let turn = (i as u64).saturating_sub(2);
            for event in &entry.events {
                let before = purse.total();
                purse.read(event, &owner, &keys);
                own.extend(purse.marks());
                let payment = match *event {
                    Event::RingPayment { ref payment, .. } => payment,
                    _ => continue,
                };
                if !purse.paid(payment) {
                    others.push((turn, payment));
                    continue;
                }
                let kept: Vec<_> = payment.hidden.coins_for(&keys).into_iter()
                    .map(|(coin, _)| coin.commitment())
                    .collect();
                let gone = before.saturating_sub(purse.total()).saturating_sub(payment.public());
                let made = payment.hidden.payment.outputs.iter().map(|output| output.amount);
                gifts.extend(made.filter(|coin| !kept.contains(coin))
                    .map(|coin| Gift { turn, coin, tokens: gone }));
            }
        }
        let stranger = Stranger::knowing(history, &own);
        let others = others.into_iter().map(|(turn, payment)| Seen {
            turn,
            from: payment.images()
                .map(|image| stranger.candidates(&image).unwrap_or(&[]).to_vec())
                .collect(),
            made: payment.hidden.payment.outputs.iter().map(|output| output.amount).collect(),
        }).collect();
        Giver { gifts, others }
    }

    /// The gift that went into this coin.
    pub fn gift(&self, coin: &Commitment) -> Option<&Gift> {
        self.gifts.iter().find(|gift| gift.coin == *coin)
    }

    /// What can be said about a payment of somebody else, in plain words.
    pub fn explain(&self, seen: &Seen) -> String {
        let from: Vec<String> = seen.from.iter().map(|coins| {
            let gifts = coins.iter().filter(|coin| self.gift(coin).is_some()).count();
            match (coins.len(), coins.first().and_then(|coin| self.gift(coin))) {
                (1, Some(gift)) => format!("it used the gift from turn {}, for certain", gift.turn),
                (1, None) => format!("it used the coin {}, for certain", coin_names(coins)),
                (count, _) => format!("it used one of {} coins that aren't mine, and {} of those were gifts",
                    count, gifts),
            }
        }).collect();
        format!("somebody paid somebody. {}", from.join(". "))
    }
}

/// Which of these files have `what` in them? This looks for the bytes, and for the ways in which this code writes
/// bytes as text: with letters, as a list of numbers, or only the first four.
pub fn find(files: &[PathBuf], what: &[u8]) -> Result<Vec<PathBuf>> {
    let letters: String = what.iter().map(|byte| format!("{:02x}", byte)).collect();
    let numbers: Vec<String> = what.iter().map(|byte| byte.to_string()).collect();
    let mut forms = vec![what.to_vec(), letters.clone().into_bytes(), numbers.join(",").into_bytes()];
    // That is how the explorer names somebody. In fewer than eight letters, anything can turn up by chance.
    forms.extend(letters.get(..8).map(|start| start.as_bytes().to_vec()));
    let mut found = vec![];
    for file in files {
        let bytes = read(file)?;
        let has = |form: &Vec<u8>| bytes.windows(form.len().max(1)).any(|part| part == &form[..]);
        if forms.iter().any(has) {
            found.push(file.clone());
        }
    }
    Ok(found)
}
