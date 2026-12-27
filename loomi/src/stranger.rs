//! The `stranger` crate works out what somebody without any keys can still know about hidden
//! money. It is here to be honest about how much a hidden payment really hides.
//!
//! A ring names eight coins, but some of them may be known to be spent somewhere else. That
//! can start a chain: when only one coin is left in a ring, it can't be the real one in any
//! other. Miller, Möser and others did this to Monero (2017, 2018), and found the real coin in
//! most of its early payments, because many of those rings had no other coins in them.
//!
//! Amounts have a limit too. A payment can't make more than the largest coins it may have used,
//! and there is never more hidden money than was put in.
//!
//! This believes what is in the history, so check it before. A real stranger may know more: when
//! somebody was awake, which coins they made themselves, or what people say in public.

use commitment::Commitment;
use entry::Entry;
use event::Event;
use hidden_payment::HiddenPayment;
use ring_payment::RingPayment;
use ring_signature::KeyImage;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Stranger {
    /// The coins that each mark may stand for. A mark appears only once in the ledger.
    rings: HashMap<KeyImage, Vec<Commitment>>,
    /// The most that can be in each coin.
    most: HashMap<[u8; 32], u64>,
    hidden_total: u64,
}

/// One payment on the way of a coin. See `Stranger::trail`.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Step {
    pub turn: u64,
    /// The coins on the trail that it used up.
    pub used: Vec<Commitment>,
    /// The new ones. One of these can be the change, and nobody can see which.
    pub made: Vec<Commitment>,
}

impl Stranger {
    /// Read a whole history. What comes late can give away something from early on.
    pub fn new(history: &[Entry]) -> Self {
        Self::knowing(history, &HashMap::new())
    }

    /// The same for somebody who has coins in there too: the mark that each of theirs leaves or left. They
    /// know which payments those were in, and so they know that everybody else's used other ones. Whoever has
    /// many coins sees much more than a stranger. That is known about Monero as well.
    pub fn knowing(history: &[Entry], own: &HashMap<KeyImage, Commitment>) -> Self {
        let mut stranger = Stranger {
            rings: narrow_down(history, own),
            ..Stranger::default()
        };
        for event in history.iter().flat_map(|entry| &entry.events) {
            stranger.limit(event);
        }
        stranger
    }

    /// The coins that this mark can still stand for.
    pub fn candidates(&self, image: &KeyImage) -> Option<&[Commitment]> {
        self.rings.get(image).map(|coins| &coins[..])
    }

    /// Follow a coin through the `history` that this stranger has read: the payment that used it up, the ones
    /// that used the coins from that one, and so on. This only takes what is certain. A coin that could
    /// have been any of several in a ring isn't on the trail, so that is where it ends.
    pub fn trail(&self, history: &[Entry], coin: &Commitment) -> Vec<Step> {
        let mut followed: HashSet<[u8; 32]> = Some(coin.0).into_iter().collect();
        let mut steps = vec![];
        for (i, entry) in history.iter().enumerate() {
            for event in &entry.events {
                let (spent, payment) = match *event {
                    Event::RingPayment { ref payment, .. } => {
                        let rings = payment.images().filter_map(|image| self.candidates(&image));
                        let known = rings.filter(|coins| coins.len() == 1);
                        (known.map(|coins| coins[0]).collect(), &payment.hidden.payment)
                    }
                    _ => match event.hidden_payment() {
                        Some(payment) => (payment.inputs.clone(), payment),
                        None => continue,
                    },
                };
                let used: Vec<Commitment> = spent.into_iter()
                    .filter(|coin| followed.contains(&coin.0))
                    .collect();
                if used.is_empty() {
                    continue;
                }
                let made: Vec<_> = payment.outputs.iter().map(|output| output.amount).collect();
                followed.extend(made.iter().map(|coin| coin.0));
                // The first two entries are the opening.
                steps.push(Step { turn: (i as u64).saturating_sub(2), used, made });
            }
        }
        steps
    }

    /// The most that can be in this coin. None if it isn't in the history.
    pub fn most(&self, coin: &Commitment) -> Option<u64> {
        self.most.get(&coin.0).cloned()
    }

    fn limit(&mut self, event: &Event) {
        match *event {
            Event::HiddenDeposit(ref deposit) => {
                self.most.insert(deposit.coin.0, deposit.tokens);
                self.hidden_total = self.hidden_total.saturating_add(deposit.tokens);
            }
            Event::RingPayment { ref payment, .. } => {
                let spent = self.most_in_rings(payment);
                self.make(&payment.hidden.payment, spent, payment.public());
            }
            Event::HiddenWithdrawal(ref taken) => {
                let payment = &taken.payment.payment;
                self.make(payment, self.most_named(payment), taken.tokens);
            }
            Event::AddressedPayment { ref payment, .. } => {
                self.make(&payment.payment, self.most_named(&payment.payment), 0);
            }
            Event::HiddenPayment { ref payment, .. } => {
                self.make(payment, self.most_named(payment), 0);
            }
            Event::Transaction(_) | Event::Signature { .. } | Event::Timestamp { .. } => {}
            Event::Price(_) | Event::Period(_) | Event::Rules(_) | Event::Ready(_) => {}
            Event::FirstStakes { .. } | Event::Here(_) | Event::Caught { .. } => {}
        }
    }

    /// The new coins of a payment can't have more in them than went in and didn't come out.
    fn make(&mut self, payment: &HiddenPayment, spent: u64, public: u64) {
        self.hidden_total = self.hidden_total.saturating_sub(public);
        let left = spent.saturating_sub(public).min(self.hidden_total);
        self.most.extend(payment.outputs.iter().map(|output| (output.amount.0, left)));
    }

    fn most_named(&self, payment: &HiddenPayment) -> u64 {
        let coins = payment.inputs.iter().map(|coin| self.most_or_all(coin));
        coins.fold(0, u64::saturating_add)
    }

    /// For each ring, the largest coin that may be the real one.
    fn most_in_rings(&self, payment: &RingPayment) -> u64 {
        let rings = payment.images().map(|image| self.candidates(&image).unwrap_or(&[]));
        let most = rings.map(|coins| coins.iter().map(|coin| self.most_or_all(coin)).max());
        most.fold(0, |sum, most| sum.saturating_add(most.unwrap_or(self.hidden_total)))
    }

    /// A coin that nobody saw being made can hold all there is.
    fn most_or_all(&self, coin: &Commitment) -> u64 {
        self.most(coin).unwrap_or(self.hidden_total)
    }
}

/// Take coins out of rings until nothing more can be ruled out.
fn narrow_down(
    history: &[Entry],
    own: &HashMap<KeyImage, Commitment>,
) -> HashMap<KeyImage, Vec<Commitment>> {
    let own_coins: HashSet<[u8; 32]> = own.values().map(|coin| coin.0).collect();
    let look = |image: KeyImage, ring: &[Commitment]| match own.get(&image) {
        Some(coin) => vec![*coin],
        None => ring.iter().filter(|coin| !own_coins.contains(&coin.0)).cloned().collect(),
    };
    let (mut rings, mut named) = (vec![], HashSet::new());
    for event in history.iter().flat_map(|entry| &entry.events) {
        match *event {
            Event::RingPayment { ref payment, .. } => {
                let seen = payment.images().zip(&payment.rings);
                rings.extend(seen.map(|(image, ring)| (image, look(image, ring))));
            }
            Event::HiddenPayment { ref payment, .. } => named.extend(names(payment)),
            Event::AddressedPayment { ref payment, .. } => named.extend(names(&payment.payment)),
            Event::HiddenWithdrawal(ref taken) => named.extend(names(&taken.payment.payment)),
            _ => {}
        }
    }
    // Whoever names a coin leaves its mark, so it wasn't spent in a ring before or after.
    rings.iter_mut().for_each(|(_, ring)| ring.retain(|coin| !named.contains(&coin.0)));

    // Three rings that all have the same three coins use up all three, whichever is whose. So
    // they can't be the real one anywhere else. With one ring and one coin it is the same.
    let mut is_done = false;
    while !is_done {
        is_done = true;
        for i in 0..rings.len() {
            let group = rings[i].1.clone();
            let is_inside = |ring: &[Commitment]| ring.iter().all(|coin| group.contains(coin));
            if rings.iter().filter(|(_, ring)| is_inside(ring)).count() < group.len() {
                continue;
            }
            for (_, ring) in rings.iter_mut().filter(|(_, ring)| !is_inside(ring)) {
                let before = ring.len();
                ring.retain(|coin| !group.contains(coin));
                is_done &= ring.len() == before;
            }
        }
    }
    rings.into_iter().collect()
}

fn names<'a>(payment: &'a HiddenPayment) -> impl Iterator<Item = [u8; 32]> + 'a {
    payment.inputs.iter().map(|coin| coin.0)
}
