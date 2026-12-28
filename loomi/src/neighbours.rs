//! The `neighbours` crate is how a machine finds the others. It only needs the address of one, which
//! tells it where the rest are. Then it says who it is to each of them, and from then on they send it
//! what they send each other. Solana's machines find each other by gossip as well, but there everyone
//! tells everyone about everybody, and here only those who have a stake are passed on.
//!
//! Whoever is in this list is sent every turn, so nobody may put somebody else in there. The address
//! on a packet can be made up. So the first answer to a `Knock` is only a `Token`, which gets to
//! whoever is really at that address, and the second knock has to have it. Nothing has to be
//! remembered about somebody who knocked once, because the token can be worked out again. WireGuard
//! and DTLS keep out made-up addresses in the same way.
//!
//! Anyone can make a thousand keys. So those without a stake are guests, and only so many get in.
//! They hear everything and can hand in payments, but they are never picked to hand somebody's
//! payment on quietly. Otherwise a spy would only have to come with enough machines, see `quiet`.
//!
//! What this gives away: the address of a machine is known to every machine it talks to. The ones
//! with a stake are passed on to anybody who knocks, and guests aren't passed on to anyone.
//!
//! A machine that moves has the same key at another address. It knocks there with a newer card, and the
//! others send nothing to the old address any more, where somebody else may be by now. Two that move
//! while both are off find each other again through a third one.
//!
//! A machine behind a home router has an address at home, and nobody outside can use that one. When it knocks,
//! the other side tells it from where that came, and it makes a card for that address. STUN (RFC 8489) and
//! libp2p find it out in the same way. Nobody can call such a machine first, but it knocks at everyone
//! else itself, and that opens the way back. Two of those hear of each other from a third one and
//! knock at the same time, so each opens its own router for the other (Ford, Srisuresh and Kegel, 2005).
//! That doesn't work if both routers give out a new door for everyone they talk to. Then these
//! two only hear each other's turns through the others, and not their votes. This only works over lines, see
//! `wire`. The first machine that it knocks at hears its address at home too.
//!
//! If the router starts again, the machine has another address and doesn't know it. Its next letter comes over
//! the same line, so whoever hears it knows who that is, and tells it. Then it knocks with a new card, and
//! that card goes to the others at once. One that is behind a router itself has to knock at the new
//! address first, or nothing from there gets in.
//!
//! Whoever it asks first can stay silent about the others, or tell old addresses. It can't make up
//! machines with a stake, because each signs its own card.

use bincode::serialize;
use commitment::random_bytes;
use hash::{hash, Hash};
use machine::Message;
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};
use std::collections::HashSet;
use std::mem;
use std::net::{IpAddr, SocketAddr};

/// How many without a stake one machine sends everything to.
pub const MAX_GUESTS: usize = 64;

/// How many cards to tell at once, so that it fits in a packet.
const MAX_CARDS: usize = 200;

/// Somebody who is there is asked again after this many turns.
const KNOCK_AGAIN: u64 = 10;

/// Somebody who said nothing for this many turns is gone.
pub const GONE: u64 = 60;

/// Somebody who lied is asked last for this many turns. Not forever, because somebody else could have
/// used their address.
const ASKED_LAST: u64 = 100;

/// Where a machine is, signed by itself.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct SignedCard {
    pub key: PublicKey,
    pub address: SocketAddr,
    /// The turn in which it was made. If a machine moved, the higher number counts.
    pub number: u64,
    pub sig: Signature,
}

impl SignedCard {
    /// `network` is the id of the entry that its opening ends with. A card for one network means nothing in another.
    pub fn new(keypair: &KeyPair, network: &Hash, address: SocketAddr, number: u64) -> Self {
        let key = keypair.pubkey();
        let mut card = SignedCard { key, address, number, sig: Signature::default() };
        card.sig = Signature::clone_from_slice(keypair.sign(&card.sign_data(network)).as_ref());
        card
    }

    fn sign_data(&self, network: &Hash) -> Vec<u8> {
        serialize(&("loomi card", network, self.key, self.address, self.number)).unwrap()
    }

    pub fn verify(&self, network: &Hash) -> bool {
        self.sig.verify(&self.key, &self.sign_data(network))
    }
}

/// Something that whoever runs the machine may want to know. It is only about machines with a stake.
/// Who comes and goes as a guest is nobody's business.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum News {
    Moved { from: SocketAddr, to: SocketAddr },
    Gone { address: SocketAddr },
    Back { address: SocketAddr },
    /// Others see this machine at another address than its own.
    Outside { address: SocketAddr },
}

impl News {
    pub fn explain(&self) -> String {
        match *self {
            News::Moved { from, to } => format!("the machine at {} moved to {}", from, to),
            News::Gone { address } => format!("the machine at {} didn't answer for {} turns. it may \
                be off", address, GONE),
            News::Back { address } => format!("the machine at {} is back", address),
            News::Outside { address } => format!("others see this machine at {}, so there seems to be a \
                router in between. it can take part like this, but nobody can join through it", address),
        }
    }
}

/// How much news to keep for somebody who never takes it.
const MAX_NEWS: usize = 100;

struct Neighbour {
    address: SocketAddr,
    /// Who it is. It can be known before there is a card.
    key: Option<PublicKey>,
    /// None as long as only the address is known.
    card: Option<SignedCard>,
    /// Did the owner of this machine name the address? Then it is sent everything from the start.
    is_given: bool,
    has_stake: bool,
    /// Did it answer from this address?
    is_met: bool,
    /// Did it answer before, and then stop?
    is_gone: bool,
    /// The turn in which it was last heard.
    heard: u64,
    /// What it wants to see in a knock.
    token: Option<Hash>,
    knocked: Option<u64>,
    /// When it last sent a token. One answer to that in each turn is enough.
    got_token: Option<u64>,
    /// The card of this machine for the address where that one sees it, if that isn't the usual one, and when
    /// it last said so.
    own: Option<SignedCard>,
    saw: Option<u64>,
    /// When something from it last came from another address.
    strayed: Option<u64>,
    /// The number of the newest card that somebody else showed, and that didn't count.
    hint: Option<u64>,
    /// The turn in which something made up came from this address, see `finding`.
    lied: Option<u64>,
}

impl Neighbour {
    fn new(address: SocketAddr) -> Self {
        Neighbour {
            address,
            key: None,
            card: None,
            is_given: false,
            has_stake: false,
            is_met: false,
            is_gone: false,
            heard: 0,
            token: None,
            knocked: None,
            got_token: None,
            own: None,
            saw: None,
            strayed: None,
            hint: None,
            lied: None,
        }
    }

    /// The first is what this machine tells everyone.
    fn own_card<'a>(&'a self, usual: &'a SignedCard) -> &'a SignedCard {
        self.own.as_ref().unwrap_or(usual)
    }

    fn is_guest(&self) -> bool {
        !self.is_given && !self.has_stake
    }
}

/// Could a machine be here? Whoever says something else is wrong or lies.
fn can_be_at(address: &SocketAddr) -> bool {
    let ip = address.ip();
    let is_nowhere = match ip {
        // These all mean this computer itself, and 255.255.255.255 means everyone (RFC 1122).
        IpAddr::V4(ip) => ip.octets()[0] == 0 || ip.is_broadcast(),
        IpAddr::V6(ip) => ip.is_unspecified(),
    };
    address.port() > 0 && !is_nowhere && !ip.is_multicast()
}

/// What to send, and to whom.
pub type Letters = Vec<(Message, SocketAddr)>;

pub struct Neighbours {
    network: Hash,
    own: SignedCard,
    /// Nobody else knows this. It makes the tokens.
    secret: [u8; 32],
    staked: HashSet<PublicKey>,
    list: Vec<Neighbour>,
    /// What it tells somebody who wants to join.
    paper: Option<Vec<u8>>,
    news: Vec<News>,
    /// Where others see this machine, if that was news, and when.
    outside: Option<(SocketAddr, u64)>,
    /// The turn it is.
    now: u64,
    /// Where somebody may be who moved, to knock there once.
    hints: Vec<SocketAddr>,
}

impl Neighbours {
    /// `given` are the addresses that the owner of this machine knows already. One is enough.
    pub fn new(
        network: Hash,
        own: SignedCard,
        staked: HashSet<PublicKey>,
        given: &[SocketAddr],
    ) -> Self {
        let mut secret = [0; 32];
        random_bytes(&mut secret);
        let given = given.iter().filter(|address| **address != own.address);
        let given = given.map(|address| Neighbour { is_given: true, ..Neighbour::new(*address) });
        Neighbours {
            network,
            list: given.collect(),
            own,
            secret,
            staked,
            paper: None,
            news: vec![],
            outside: None,
            now: 0,
            hints: vec![],
        }
    }

    /// The one at `from` says that this machine is at another address than on its card. `sign` makes a card
    /// for that one. It is only for them: others may see this machine somewhere else. Somebody who lies
    /// about it can pass that card on. Then whoever hasn't heard from this machine for a while looks for it
    /// in the wrong place, until it knocks at their door itself.
    ///
    /// The owner only hears of it if another one sees this machine at the same computer, or if there is no other. The
    /// port may differ, because some routers have a new one for everybody. So one liar alone can't tell the owner
    /// anything.
    pub fn be_seen<F>(&mut self, from: &SocketAddr, now: u64, sign: F) -> Letters
    where
        F: FnOnce() -> SignedCard,
    {
        let i = match self.at(from) {
            // One new card in each turn is enough.
            Some(i) if self.list[i].knocked.is_some() && self.list[i].saw != Some(now) => i,
            _ => return vec![],
        };
        let card = sign();
        if !can_be_at(&card.address) {
            return vec![];
        }
        let is_shared = self.all().len() < 2 || self.list.iter().enumerate().any(|(j, other)| {
            j != i && other.own.as_ref().map_or(false, |own| own.address.ip() == card.address.ip())
        });
        // Some routers have a new address for everyone, and that isn't news each time.
        let is_news = match self.outside {
            Some((address, told)) => {
                let has_changed = self.list[i].own.as_ref().map_or(false, |own| own.address != card.address);
                has_changed && address != card.address && told + KNOCK_AGAIN <= now
            }
            None => card.address != self.own.address,
        };
        if is_news && is_shared {
            self.outside = Some((card.address, now));
            self.tell(News::Outside { address: card.address });
        }
        let other = &mut self.list[i];
        other.saw = Some(now);
        other.own = Some(card.clone());
        vec![(Message::Knock(card, other.token), *from)]
    }

    /// Something from this machine came from here. Is that a new place, so that it should be told? Once in
    /// each turn is enough.
    pub fn has_strayed(&mut self, key: &PublicKey, from: &SocketAddr) -> bool {
        if self.at(from).is_some() {
            return false;
        }
        let now = self.now;
        match self.list.iter_mut().find(|other| other.key.as_ref() == Some(key)) {
            Some(ref mut other) if other.is_met && other.strayed != Some(now) => {
                other.strayed = Some(now);
                true
            }
            _ => false,
        }
    }

    /// Say who has a stake now. Somebody who came as a guest can have got one since.
    pub fn set_staked(&mut self, staked: HashSet<PublicKey>) {
        for other in &mut self.list {
            other.has_stake = other.key.map_or(false, |key| staked.contains(&key));
        }
        self.staked = staked;
    }

    /// Say who should be at an address that was given. If that machine moved, it is found by its key.
    pub fn expect(&mut self, key: PublicKey, address: &SocketAddr) {
        let known = self.list.iter().position(|other| other.key == Some(key));
        match (known, self.at(address)) {
            // It was faster, and is somewhere else already.
            (Some(i), Some(j)) if i != j && self.list[j].key.is_none() => {
                self.list[i].is_given = true;
                self.list.remove(j);
            }
            (None, Some(j)) if self.list[j].key.is_none() => {
                self.list[j].has_stake = self.staked.contains(&key);
                self.list[j].key = Some(key);
            }
            _ => {}
        }
    }

    /// Everything since the last time.
    pub fn take_news(&mut self) -> Vec<News> {
        mem::replace(&mut self.news, vec![])
    }

    fn tell(&mut self, news: News) {
        if self.news.len() < MAX_NEWS {
            self.news.push(news);
        }
    }

    /// It answered from where it should be.
    fn meet(&mut self, i: usize, now: u64) {
        let other = &mut self.list[i];
        other.is_met = true;
        other.heard = now;
        let address = other.address;
        if mem::replace(&mut other.is_gone, false) && other.has_stake {
            self.tell(News::Back { address });
        }
    }

    /// From now on, give this to anyone who asks what network it is.
    pub fn show(&mut self, paper: Vec<u8>) {
        self.paper = Some(paper);
    }

    /// Everyone who is sent what is for all.
    pub fn all(&self) -> Vec<SocketAddr> {
        let there = self.list.iter().filter(|other| other.is_met || other.is_given);
        there.map(|other| other.address).collect()
    }

    /// The same without the guests.
    pub fn members(&self) -> Vec<SocketAddr> {
        let there = self.list.iter().filter(|other| other.is_met || other.is_given);
        there.filter(|other| !other.is_guest()).map(|other| other.address).collect()
    }

    /// Something made up came from this address.
    pub fn blame(&mut self, address: &SocketAddr, now: u64) {
        if let Some(i) = self.at(address) {
            self.list[i].lied = Some(now);
        }
    }

    /// Whom to ask when something is missing: the members that didn't lie, or all if there are none.
    pub fn to_ask(&self, now: u64) -> Vec<SocketAddr> {
        let is_liar = |address: &SocketAddr| {
            let lied = self.at(address).and_then(|i| self.list[i].lied);
            lied.map_or(false, |turn| turn + ASKED_LAST > now)
        };
        let members = self.members();
        let good: Vec<_> = members.iter().filter(|member| !is_liar(member)).cloned().collect();
        if good.is_empty() { members } else { good }
    }

    pub fn contains(&self, address: &SocketAddr) -> bool {
        self.at(address).map_or(false, |i| self.list[i].is_met || self.list[i].is_given)
    }

    /// Who should be at this address, if that is known.
    pub fn key_of(&self, address: &SocketAddr) -> Option<PublicKey> {
        self.at(address).and_then(|i| self.list[i].key)
    }

    fn at(&self, address: &SocketAddr) -> Option<usize> {
        self.list.iter().position(|other| other.address == *address)
    }

    fn token_for(&self, address: &SocketAddr) -> Hash {
        hash(&serialize(&(self.secret, address)).unwrap())
    }

    /// Call this in every turn. It says who has to be asked, and forgets those who are gone.
    pub fn take_turn(&mut self, now: u64) -> Letters {
        self.now = now;
        self.list.retain(|other| !other.is_guest() || other.heard + GONE >= now);
        for i in 0..self.list.len() {
            let other = &mut self.list[i];
            if other.is_met && other.heard + GONE < now {
                other.is_met = false;
                other.is_gone = true;
                let address = other.address;
                if other.has_stake {
                    self.tell(News::Gone { address });
                }
            }
        }
        self.knock(now)
    }

    fn knock(&mut self, now: u64) -> Letters {
        let own = &self.own;
        let due = self.list.iter_mut().filter(|other| {
            let pause = if other.is_met { KNOCK_AGAIN } else { 1 };
            !other.is_guest() && other.knocked.map_or(true, |turn| turn + pause <= now)
        });
        due.map(|other| {
            other.knocked = Some(now);
            (Message::Knock(other.own_card(own).clone(), other.token), other.address)
        }).collect()
    }

    /// Handle a message about who is there. All others are none of its business.
    pub fn receive(&mut self, message: Message, from: SocketAddr, now: u64) -> Letters {
        match message {
            Message::Knock(card, token) => {
                if card.address != from {
                    return vec![];
                }
                let right = self.token_for(&from);
                if token != Some(right) {
                    return vec![(Message::Token(right), from)];
                }
                // Only somebody who is really there can make this machine check a signature.
                let before = self.list.iter().find(|other| other.key == Some(card.key));
                let has_moved = before.map_or(false, |other| other.has_stake && other.address != from);
                if !card.verify(&self.network) || !self.add(card.clone(), true, now) {
                    return vec![];
                }
                let mut letters = vec![(Message::Welcome(self.cards(&from)), from)];
                if has_moved {
                    let others = self.members().into_iter().filter(|other| *other != from);
                    letters.extend(others.map(|other| (Message::Welcome(vec![card.clone()]), other)));
                }
                letters
            }
            Message::Invite(token) => {
                let right = self.token_for(&from);
                if token != Some(right) {
                    return vec![(Message::Token(right), from)];
                }
                self.paper.iter().map(|paper| (Message::Paper(paper.clone()), from)).collect()
            }
            Message::Token(token) => match self.at(&from) {
                Some(i) if !self.list[i].is_guest() && self.list[i].got_token != Some(now) => {
                    let other = &mut self.list[i];
                    other.token = Some(token);
                    other.got_token = Some(now);
                    vec![(Message::Knock(other.own_card(&self.own).clone(), Some(token)), from)]
                }
                _ => vec![],
            },
            Message::Welcome(cards) => {
                // Only from somebody that this machine knocked at.
                match self.at(&from) {
                    Some(i) if self.list[i].token.is_some() => self.meet(i, now),
                    _ => return vec![],
                }
                for card in cards.into_iter().take(MAX_CARDS) {
                    let mut known = self.list.iter().filter_map(|other| other.card.as_ref());
                    if self.staked.contains(&card.key) && !known.any(|other| *other == card)
                        && card.verify(&self.network)
                    {
                        self.add(card, false, now);
                    }
                }
                let mut letters = self.knock(now);
                for address in mem::replace(&mut self.hints, vec![]) {
                    letters.push((Message::Knock(self.own.clone(), None), address));
                }
                letters
            }
            _ => vec![],
        }
    }

    /// The cards of those with a stake, and its own if it has one, for whoever is at this address.
    fn cards(&self, to: &SocketAddr) -> Vec<SignedCard> {
        let own = self.at(to).map_or(&self.own, |i| self.list[i].own_card(&self.own));
        let own = Some(own).into_iter().filter(|own| self.staked.contains(&own.key));
        let others = self.list.iter().filter(|other| other.has_stake);
        own.chain(others.filter_map(|other| other.card.as_ref())).take(MAX_CARDS).cloned().collect()
    }

    /// Put in a card that was checked. `is_here` says whether it came from that very address. False
    /// if there is no room for it, or if it is older than what is known.
    fn add(&mut self, card: SignedCard, is_here: bool, now: u64) -> bool {
        if card.key == self.own.key || card.address == self.own.address {
            return false;
        }
        let known = self.list.iter().position(|other| other.key == Some(card.key));
        if let Some(old) = known.and_then(|i| self.list[i].card.as_ref()) {
            let is_same = old.number == card.number && old.address == card.address;
            if old.number >= card.number && !is_same {
                return false;
            }
        }
        // Whoever is behind a router can be somewhere else for each of the others. So if it was here a short
        // while ago, what the others say doesn't count. But it may just have moved, so knock there once.
        let is_near = |i: &usize| self.list[*i].is_met && self.list[*i].heard + 2 * KNOCK_AGAIN >= now;
        if let Some(i) = known.filter(is_near).filter(|_| !is_here) {
            let other = &mut self.list[i];
            if other.address != card.address && other.hint.map_or(true, |hint| hint < card.number) {
                other.hint = Some(card.number);
                self.hints.push(card.address);
            }
            return false;
        }
        let there = self.at(&card.address);
        let has_stake = self.staked.contains(&card.key);
        let index = match (known, there) {
            (Some(i), Some(j)) if i != j => {
                // Somebody else was at the address that it moved to. Only it itself can show that.
                if !is_here && self.list[j].key.is_some() {
                    return false;
                }
                self.list[i].is_given |= self.list[j].is_given;
                self.list.remove(j);
                if j < i { i - 1 } else { i }
            }
            (Some(i), _) => i,
            (None, Some(j)) => {
                if !is_here && self.list[j].key.is_some() {
                    return false;
                }
                j
            }
            (None, None) => {
                let guests = self.list.iter().filter(|other| other.is_guest()).count();
                if !has_stake && (!is_here || guests >= MAX_GUESTS) {
                    return false;
                }
                self.list.push(Neighbour::new(card.address));
                self.list.len() - 1
            }
        };
        let other = &mut self.list[index];
        let from = other.address;
        let to = card.address;
        if from != to {
            other.address = to;
            other.is_met = false;
            other.is_gone = false;
            other.token = None;
            other.knocked = None;
        }
        other.has_stake = has_stake;
        other.key = Some(card.key);
        other.card = Some(card);
        if from != to && has_stake {
            self.tell(News::Moved { from, to });
        }
        if is_here {
            self.meet(index, now);
        }
        true
    }
}
