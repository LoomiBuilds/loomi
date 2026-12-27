//! The `wire` crate is what machines send to each other through. Everything on it is locked with a secret
//! that only two of them have, see `noise`. Whoever listens in between only gets noise.
//!
//! To talk to an address, a machine calls it first. The other side doesn't do any work for somebody who
//! may not be there: it only sends back a token, and the call has to come again with that. Then the
//! three messages of `noise` follow, and after that letters. Until then letters wait. Everything can get
//! lost, so whoever calls says things again until an answer comes.
//!
//! After two minutes the next letter leads to a new call, and the old secret is thrown away soon after
//! that. So somebody who gets into a machine can't read what it said an hour ago. If the other side is
//! silent for a while, it may have started again and forgotten the secret, so then it is called again too.
//! WireGuard does nearly all of this like that, and the numbers are close to its.
//!
//! If it is known who should be at an address, letters only go to them. Somebody in between can still
//! take the call, but then the caller hears the wrong name and hangs up.
//!
//! A wallet calls its machine in the same way, but it doesn't say who it is. Somebody who asks for an
//! invitation doesn't know the network yet, so that has a kind of call of its own. There the machine doesn't
//! say who it is either, and nothing else can be said. Somebody in between could take that call and give
//! another invitation, but it wouldn't have the right name.
//!
//! A long letter is cut up, because on the internet only short packets are sure to get through. A few spare
//! parts go along, so that some can get lost. They are made like the pieces of a turn, see `piece`.
//!
//! What a listener still sees: that somebody asks for an invitation, the addresses, when something is sent, and about how much. Letters are
//! filled up, so that a vote and a small payment look the same. A long one still looks long.
//!
//! What this doesn't stop: somebody with many real addresses can use up all the answers that a machine
//! gives in a second, or all the lines that it has for strangers. The machine can still call others then,
//! and it keeps the lines with those that have a stake.

use bincode::serialize;
use commitment::random_bytes;
use hash::{hash, Hash};
use noise::{Answer, Call, Line, Me};
use piece::{cut_plain, join_plain};
use road::Road;
use signature::PublicKey;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::mem;
use std::time::{Duration, Instant};

/// Every packet starts with one of these. No message of the old way starts like that.
const FIRST: [u8; 4] = *b"\x01loo";
const TOKEN: [u8; 4] = *b"\x02loo";
const SECOND: [u8; 4] = *b"\x03loo";
const THIRD: [u8; 4] = *b"\x04loo";
const LETTER: [u8; 4] = *b"\x05loo";
/// Like the first, but from somebody who only wants an invitation.
const FIRST_ASKING: [u8; 4] = *b"\x06loo";

/// How long to wait before something is said again, and how long a call lasts.
const AGAIN: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(10);

/// A third message goes along with the first letters, but not more often than this.
const WITH_LETTERS: Duration = Duration::from_millis(200);

/// Letters that wait for longer than this are thrown away. The others will ask for what they miss.
const STALE: Duration = Duration::from_secs(4);
const MAX_QUEUE_BYTES: usize = 512 * 1024;

/// A line gets a new secret after this long, and ends after twice as long.
pub const RENEW: Duration = Duration::from_secs(120);

/// If nothing came back for this long, call again. So whoever has nothing to say sends an empty letter
/// before that.
const DEAF: Duration = Duration::from_secs(5);
const NOD: Duration = Duration::from_secs(2);

/// How many answers may wait for a third message, and how many of those for one address.
const MAX_ANSWERS: usize = 128;
const MAX_ANSWERS_EACH: usize = 4;

/// How many calls to answer in a second.
const MAX_ANSWERS_A_SECOND: usize = 50;

/// How many lines there can be with those that have no stake.
pub const MAX_STRANGERS: usize = 256;

/// If there are too many, one that was silent for this long has to make room. Most wallets are done sooner.
const SILENT: Duration = Duration::from_secs(30);

/// Letters are filled up to a multiple of this. No message is longer than the last one.
const FILLED_TO: usize = 256;
const MAX_LETTER: usize = 65_536;

/// So much can be locked in one packet. Then it is 1,392 bytes long, and that also gets through a tunnel like
/// WireGuard's. Every piece of a turn fits. There are lines that only take 1,232, and those don't work yet.
const MAX_LOCKED: usize = 1_356;

/// Instead of how long a letter is, this says that it is a part of a long one. Then come the number of that
/// one, how long it is, how many parts it takes, and which one this is.
const IS_PART: u32 = 0xffff_ffff;
const PART_HEAD: usize = 4 + 4 + 4 + 1 + 1;

/// How many bytes of unfinished letters one line can hold.
const MAX_UNFINISHED: usize = 256 * 1024;
const MAX_LONG: usize = 512;

/// What to send, and to where.
pub type Packets = Vec<(Vec<u8>, SocketAddr)>;

/// Who sent something.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Sender {
    /// It wasn't locked, so anyone could have sent it, from any address.
    Open,
    /// It came over a line with somebody who didn't say who they are.
    Nameless,
    /// The same, but they only called to ask for an invitation.
    Asking,
    /// This machine sent it.
    Machine(PublicKey),
}

/// A call that this side makes.
struct Calling {
    call: Call,
    kind: [u8; 4],
    first: Vec<u8>,
    id: u64,
    /// Who has to answer, if that is known.
    expected: Option<PublicKey>,
    token: [u8; 32],
    began: Instant,
    said: Instant,
    queue: Vec<(Instant, Vec<u8>)>,
}

/// An answer that went out.
struct Answering {
    answer: Answer,
    second: Vec<u8>,
    from: SocketAddr,
    /// What the caller calls this line.
    their_id: u64,
    is_asking: bool,
    began: Instant,
}

/// A long letter that isn't all there yet.
struct Unfinished {
    number: u32,
    since: Instant,
    len: usize,
    needed: usize,
    parts: Vec<(u8, Vec<u8>)>,
    /// Parts can still come after it was put together.
    is_done: bool,
}

impl Unfinished {
    fn bytes(&self) -> usize {
        self.parts.iter().map(|(_, bytes)| bytes.len()).sum()
    }
}

/// How many spare ones go with this many parts.
fn spare(needed: usize) -> usize {
    needed / 4 + 1
}

/// A line to somebody.
struct Talk {
    line: Line,
    who: Option<PublicKey>,
    /// Did the other one only call to ask for an invitation?
    is_asking: bool,
    address: SocketAddr,
    their_id: u64,
    began: Instant,
    /// When the last letter came in, also an empty one.
    last: Instant,
    /// The third message and when it was sent, until it is sure that it arrived.
    third: Option<(Vec<u8>, Instant)>,
    /// When something was sent that nothing came back for yet.
    unheard: Option<Instant>,
    /// When something came in that this side said nothing after.
    heard: Option<Instant>,
    /// How many long letters went out, and those that come in, the oldest first.
    long: u32,
    unfinished: Vec<Unfinished>,
}

impl Talk {
    fn lock(&mut self, letter: &[u8]) -> Packets {
        self.heard = None;
        let len = (letter.len() + 4 + FILLED_TO - 1) / FILLED_TO * FILLED_TO;
        let mut filled = (letter.len() as u32).to_le_bytes().to_vec();
        filled.extend_from_slice(letter);
        if filled.len() <= MAX_LOCKED {
            filled.resize(len.min(MAX_LOCKED), 0);
            return vec![self.lock_part(&filled)];
        }
        filled.resize(len, 0);
        let needed = len.div_ceil(MAX_LOCKED - PART_HEAD);
        // One that is much longer than any message can be isn't sent.
        let parts = cut_plain(filled, needed.min(255) as u8, spare(needed).min(255) as u8);
        self.long = self.long.wrapping_add(1);
        let mut head = IS_PART.to_le_bytes().to_vec();
        head.extend_from_slice(&self.long.to_le_bytes());
        head.extend_from_slice(&(len as u32).to_le_bytes());
        let parts = parts.filter(|_| len <= MAX_LETTER).unwrap_or_default();
        parts.iter().enumerate().map(|(index, part)| {
            self.lock_part(&[&head[..], &[needed as u8, index as u8], part].concat())
        }).collect()
    }

    fn lock_part(&mut self, bytes: &[u8]) -> (Vec<u8>, SocketAddr) {
        let locked = self.line.lock(bytes);
        (packet(LETTER, &[&self.their_id.to_le_bytes(), &locked]), self.address)
    }

    /// Keep this part, without `IS_PART` in front. Returns the letter if that was the last one it took.
    fn collect(&mut self, part: &[u8], now: Instant) -> Option<Vec<u8>> {
        let (head, bytes) = (part.get(..10)?, &part[10..]);
        let number = read_u32(&head[..4])?;
        let len = read_u32(&head[4..8])? as usize;
        let (needed, index) = (head[8] as usize, head[9]);
        let is_right = needed > 1
            && len <= MAX_LETTER
            && bytes.len() == len.div_ceil(needed)
            && (index as usize) < needed + spare(needed);
        if !is_right {
            return None;
        }
        let known = self.unfinished.iter().position(|letter| letter.number == number);
        let i = known.unwrap_or_else(|| {
            let parts = vec![];
            let is_done = false;
            self.unfinished.push(Unfinished { number, since: now, len, needed, parts, is_done });
            self.unfinished.len() - 1
        });
        let letter = &mut self.unfinished[i];
        let is_new = letter.parts.iter().all(|(known, _)| *known != index);
        if letter.is_done || !is_new || (letter.len, letter.needed) != (len, needed) {
            return None;
        }
        letter.parts.push((index, bytes.to_vec()));
        if letter.parts.len() == needed {
            letter.is_done = true;
            return Some(join_plain(&mem::replace(&mut letter.parts, vec![]), len));
        }
        // The oldest is the least likely to be finished.
        let mut all: usize = self.unfinished.iter().map(Unfinished::bytes).sum();
        while all > MAX_UNFINISHED || self.unfinished.len() > MAX_LONG {
            all -= self.unfinished.remove(0).bytes();
        }
        None
    }
}

fn read_u32(bytes: &[u8]) -> Option<u32> {
    let mut number = [0; 4];
    number.copy_from_slice(bytes.get(..4)?);
    Some(u32::from_le_bytes(number))
}

fn packet(kind: [u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let mut packet = kind.to_vec();
    parts.iter().for_each(|part| packet.extend_from_slice(part));
    packet
}

fn read_id(rest: &mut &[u8]) -> Option<u64> {
    let mut id = [0; 8];
    id.copy_from_slice(rest.get(..8)?);
    *rest = &rest[8..];
    Some(u64::from_le_bytes(id))
}

fn new_id() -> u64 {
    let mut id = [0; 8];
    random_bytes(&mut id);
    u64::from_le_bytes(id)
}

/// All lines of one machine. This only says what to send. `Wire` has the socket and the clock.
pub struct Lines {
    me: Me,
    /// Who it is for those who ask for an invitation: nobody.
    host: Me,
    /// Does this side only ask for an invitation?
    is_asking: bool,
    /// Nobody else knows this. It makes the tokens.
    secret: [u8; 32],
    calls: HashMap<SocketAddr, Calling>,
    /// These two go by the name that this side gave to a line. It is on every letter that comes in.
    answers: HashMap<u64, Answering>,
    talks: HashMap<u64, Talk>,
    /// Those with a stake always get a line.
    members: HashSet<PublicKey>,
    /// How many calls were answered in the second that began then.
    answered: Option<(Instant, usize)>,
    /// The last addresses from which something came that wasn't locked.
    in_the_open: VecDeque<SocketAddr>,
}

/// How many addresses to remember of those who asked without a lock. If somebody is forgotten, they have to
/// ask again.
const MAX_IN_THE_OPEN: usize = 1_024;

/// Everyone knows this. It stands in for the network when somebody doesn't know that yet.
fn any_network() -> Hash {
    hash(b"loomi invitation")
}

impl Lines {
    /// For somebody who only wants to ask for an invitation.
    pub fn asking() -> Self {
        Lines { is_asking: true, ..Self::new(Me::nobody(&any_network())) }
    }

    pub fn new(me: Me) -> Self {
        let mut secret = [0; 32];
        random_bytes(&mut secret);
        Lines {
            me,
            host: Me::nobody(&any_network()),
            is_asking: false,
            secret,
            calls: HashMap::new(),
            answers: HashMap::new(),
            talks: HashMap::new(),
            members: HashSet::new(),
            answered: None,
            in_the_open: VecDeque::new(),
        }
    }

    /// Something that wasn't locked came from here.
    fn hear_in_the_open(&mut self, from: SocketAddr) {
        if !self.in_the_open.contains(&from) {
            self.in_the_open.push_back(from);
            if self.in_the_open.len() > MAX_IN_THE_OPEN {
                self.in_the_open.pop_front();
            }
        }
    }

    pub fn set_members(&mut self, members: HashSet<PublicKey>) {
        self.members = members;
    }

    /// The best line to this address: one that surely works, and of those the newest.
    fn talk_to(&mut self, to: &SocketAddr, who: Option<PublicKey>) -> Option<&mut Talk> {
        let talks = self.talks.values_mut().filter(|talk| talk.address == *to);
        let talks = talks.filter(|talk| who.is_none() || talk.who == who);
        talks.max_by_key(|talk| (talk.third.is_none(), talk.began))
    }

    pub fn has_line(&mut self, to: &SocketAddr) -> bool {
        self.talk_to(to, None).is_some()
    }

    /// Send a letter to this address. With `who` only they can read it. If there is no line yet, this
    /// calls them, and the letter waits.
    pub fn send(
        &mut self,
        letter: &[u8],
        to: SocketAddr,
        who: Option<PublicKey>,
        now: Instant,
    ) -> Packets {
        let mut packets = vec![];
        if who.is_some() {
            // It moved here. Somebody else may be at the old address by now, so don't go on calling there.
            self.calls.retain(|address, calling| *address == to || calling.expected != who);
        }
        let is_fine = match self.talk_to(&to, who) {
            Some(talk) => {
                if let Some((ref third, ref mut said)) = talk.third {
                    if now >= *said + WITH_LETTERS {
                        *said = now;
                        packets.push((third.clone(), to));
                    }
                }
                packets.extend(talk.lock(letter));
                let unheard = *talk.unheard.get_or_insert(now);
                now < unheard + DEAF && now < talk.began + RENEW
            }
            None => false,
        };
        if is_fine {
            // The old line is only over when this one works.
            if who.is_some() {
                self.talks.retain(|_, talk| talk.address == to || talk.who != who);
            }
            return packets;
        }
        let is_sent = !packets.is_empty();
        if self.calls.get(&to).map_or(true, |calling| who.is_some() && calling.expected != who) {
            let (call, first) = Call::new(&self.me);
            let calling = Calling {
                call,
                kind: if self.is_asking { FIRST_ASKING } else { FIRST },
                first,
                id: new_id(),
                expected: who,
                token: [0; 32],
                began: now,
                said: now,
                queue: vec![],
            };
            packets.push(calling.packet(to));
            self.calls.insert(to, calling);
        }
        let calling = self.calls.get_mut(&to).expect("it is there now");
        let waiting: usize = calling.queue.iter().map(|(_, letter)| letter.len()).sum();
        if !is_sent && waiting + letter.len() <= MAX_QUEUE_BYTES {
            calling.queue.push((now, letter.to_vec()));
        }
        packets
    }

    /// Say again what may have got lost, and forget what is over. Call this a few times each second.
    pub fn look_after(&mut self, now: Instant) -> Packets {
        let mut packets = vec![];
        self.calls.retain(|_, calling| now < calling.began + PATIENCE);
        for (to, calling) in &mut self.calls {
            calling.queue.retain(|(since, _)| now < *since + STALE);
            if now >= calling.said + AGAIN {
                calling.said = now;
                packets.push(calling.packet(*to));
            }
        }
        self.answers.retain(|_, answering| now < answering.began + PATIENCE);
        self.talks.retain(|_, talk| {
            now < talk.began + RENEW * 2 && (talk.third.is_none() || now < talk.began + PATIENCE)
        });
        for talk in self.talks.values_mut() {
            talk.unfinished.retain(|letter| now < letter.since + STALE);
            let address = talk.address;
            if talk.heard.map_or(false, |heard| now >= heard + NOD) {
                packets.extend(talk.lock(&[]));
            }
            if let Some((ref third, ref mut said)) = talk.third {
                if now >= *said + AGAIN {
                    *said = now;
                    packets.push((third.clone(), address));
                }
            }
        }
        packets
    }

    /// Is this one of the packets that `receive` is for?
    pub fn is_locked(packet: &[u8]) -> bool {
        let kinds = [FIRST, TOKEN, SECOND, THIRD, LETTER, FIRST_ASKING];
        kinds.iter().any(|kind| packet.starts_with(kind))
    }

    /// Read a packet. Returns what to send now, and the letter if it was one.
    pub fn receive(
        &mut self,
        packet: &[u8],
        from: SocketAddr,
        now: Instant,
    ) -> (Packets, Option<(Vec<u8>, Sender)>) {
        if packet.len() < 4 {
            return (vec![], None);
        }
        let (kind, rest) = packet.split_at(4);
        let packets = match [kind[0], kind[1], kind[2], kind[3]] {
            FIRST => self.hear_call(rest, from, false, now),
            FIRST_ASKING => self.hear_call(rest, from, true, now),
            TOKEN => self.hear_token(rest, from, now),
            SECOND => self.hear_answer(rest, from, now),
            THIRD => self.hear_third(rest, from, now),
            LETTER => return (vec![], self.hear_letter(rest, from, now)),
            _ => None,
        };
        (packets.unwrap_or_default(), None)
    }

    fn token_for(&self, address: &SocketAddr) -> [u8; 32] {
        let mut token = [0; 32];
        token.copy_from_slice(&hash(&serialize(&(self.secret, address)).unwrap()));
        token
    }

    fn may_answer(&mut self, from: &SocketAddr, now: Instant) -> bool {
        let same = self.answers.values().filter(|answering| answering.from == *from).count();
        if self.answers.len() >= MAX_ANSWERS || same >= MAX_ANSWERS_EACH {
            return false;
        }
        let (began, count) = match self.answered {
            Some((began, count)) if now < began + Duration::from_secs(1) => (began, count),
            _ => (now, 0),
        };
        self.answered = Some((began, count + 1));
        count < MAX_ANSWERS_A_SECOND
    }

    fn hear_call(
        &mut self,
        mut rest: &[u8],
        from: SocketAddr,
        is_asking: bool,
        now: Instant,
    ) -> Option<Packets> {
        let their_id = read_id(&mut rest)?;
        let right = self.token_for(&from);
        if rest.len() < 32 {
            return None;
        }
        let (token, first) = rest.split_at(32);
        if *token != right {
            return Some(vec![(packet(TOKEN, &[&their_id.to_le_bytes(), &right]), from)]);
        }
        let mut old = self.answers.values();
        if let Some(old) = old.find(|old| old.from == from && old.their_id == their_id) {
            return Some(vec![(old.second.clone(), from)]);
        }
        if !self.may_answer(&from, now) {
            return None;
        }
        let me = if is_asking { &self.host } else { &self.me };
        let (answer, said) = me.answer(first)?;
        let id = new_id();
        let second = packet(SECOND, &[&their_id.to_le_bytes(), &id.to_le_bytes(), &said]);
        let packets = vec![(second.clone(), from)];
        let answering = Answering { answer, second, from, their_id, is_asking, began: now };
        self.answers.insert(id, answering);
        Some(packets)
    }

    fn hear_token(&mut self, mut rest: &[u8], from: SocketAddr, now: Instant) -> Option<Packets> {
        let id = read_id(&mut rest)?;
        let calling = self.calls.get_mut(&from).filter(|calling| calling.id == id)?;
        if rest.len() != 32 || calling.token == *rest {
            return None;
        }
        calling.token.copy_from_slice(rest);
        calling.said = now;
        Some(vec![calling.packet(from)])
    }

    fn hear_answer(&mut self, mut rest: &[u8], from: SocketAddr, now: Instant) -> Option<Packets> {
        let (id, their_id) = (read_id(&mut rest)?, read_id(&mut rest)?);
        let calling = self.calls.get(&from).filter(|calling| calling.id == id)?;
        let (line, who, said) = calling.call.finish(rest)?;
        // If this is somebody else, they don't hear who called. The right one may still answer.
        if calling.expected.is_some() && calling.expected != who {
            return None;
        }
        let queue = self.calls.remove(&from).expect("it was just there").queue;
        let third = packet(THIRD, &[&their_id.to_le_bytes(), &said]);
        let mut packets = vec![(third.clone(), from)];
        let mut talk = Talk {
            line,
            who,
            is_asking: false,
            address: from,
            their_id,
            began: now,
            last: now,
            third: Some((third, now)),
            unheard: Some(now),
            heard: None,
            long: 0,
            unfinished: vec![],
        };
        packets.extend(queue.iter().flat_map(|(_, letter)| talk.lock(letter)));
        self.talks.insert(id, talk);
        Some(packets)
    }

    fn hear_third(&mut self, mut rest: &[u8], from: SocketAddr, now: Instant) -> Option<Packets> {
        let id = read_id(&mut rest)?;
        // An empty letter says that it arrived. That one may have got lost.
        if let Some(talk) = self.talks.get_mut(&id).filter(|talk| talk.third.is_none()) {
            return Some(talk.lock(&[])).filter(|_| talk.address == from);
        }
        let (line, who) = self.answers.get(&id)?.answer.finish(rest)?;
        let answering = self.answers.remove(&id).expect("it was just there");
        if !self.is_member(who) && !self.make_room(&from, now) {
            return None;
        }
        let mut talk = Talk {
            line,
            who,
            is_asking: answering.is_asking,
            address: from,
            their_id: answering.their_id,
            began: now,
            last: now,
            third: None,
            unheard: None,
            heard: None,
            long: 0,
            unfinished: vec![],
        };
        let packets = talk.lock(&[]);
        self.talks.insert(id, talk);
        Some(packets)
    }

    fn is_member(&self, who: Option<PublicKey>) -> bool {
        who.map_or(false, |who| self.members.contains(&who))
    }

    /// Is there room for one more stranger from this address? If not, the computer that has the most
    /// lines loses one, or else whoever was silent for long. Many people can be behind one address, but
    /// they can't keep out those at another one.
    fn make_room(&mut self, from: &SocketAddr, now: Instant) -> bool {
        let mut lines: HashMap<IpAddr, Vec<(Instant, u64)>> = HashMap::new();
        for (id, talk) in self.talks.iter().filter(|(_, talk)| !self.is_member(talk.who)) {
            lines.entry(talk.address.ip()).or_default().push((talk.last, *id));
        }
        if lines.values().map(Vec::len).sum::<usize>() < MAX_STRANGERS {
            return true;
        }
        let own = lines.get(&from.ip()).map_or(0, Vec::len);
        let most = lines.values().max_by_key(|lines| lines.len()).filter(|most| most.len() > own + 1);
        let loser = match most {
            Some(most) => most.iter().min(),
            None => lines.values().flatten().min().filter(|(last, _)| now >= *last + SILENT),
        };
        loser.map_or(false, |(_, id)| self.talks.remove(id).is_some())
    }

    fn hear_letter(
        &mut self,
        mut rest: &[u8],
        from: SocketAddr,
        now: Instant,
    ) -> Option<(Vec<u8>, Sender)> {
        let id = read_id(&mut rest)?;
        let talk = self.talks.get_mut(&id)?;
        let mut filled = talk.line.unlock(rest)?;
        talk.third = None;
        talk.unheard = None;
        talk.last = now;
        // Nobody else can write this, so if it comes from another address, that is where they are.
        talk.address = from;
        self.in_the_open.retain(|address| *address != from);
        if read_u32(&filled)? == IS_PART {
            talk.heard = talk.heard.or(Some(now));
            filled = talk.collect(&filled[4..], now)?;
        }
        let letter = filled.get(4..)?.get(..read_u32(&filled)? as usize)?;
        if letter.is_empty() {
            return None;
        }
        talk.heard = talk.heard.or(Some(now));
        let nameless = if talk.is_asking { Sender::Asking } else { Sender::Nameless };
        Some((letter.to_vec(), talk.who.map_or(nameless, Sender::Machine)))
    }
}

impl Calling {
    fn packet(&self, to: SocketAddr) -> (Vec<u8>, SocketAddr) {
        (packet(self.kind, &[&self.id.to_le_bytes(), &self.token, &self.first]), to)
    }
}

/// A road, and all the lines that go over it. Without lines everything is sent as it is, like the
/// machines did at first.
#[derive(Clone)]
pub struct Wire {
    road: Arc<dyn Road>,
    lines: Option<Arc<Mutex<(Lines, Instant)>>>,
}

/// How often to look after the lines.
const LOOK: Duration = Duration::from_millis(100);

impl Wire {
    pub fn open(socket: UdpSocket) -> Self {
        Self::open_on(Arc::new(socket))
    }

    pub fn open_on(road: Arc<dyn Road>) -> Self {
        Wire { road, lines: None }
    }

    /// Lock everything that goes through here. `me` is what the others hear about who this is.
    pub fn locked(socket: UdpSocket, me: Me) -> Self {
        Self::locked_on(Arc::new(socket), me)
    }

    /// The same on any `road`.
    pub fn locked_on(road: Arc<dyn Road>, me: Me) -> Self {
        Self::with_lines(road, Lines::new(me))
    }

    /// Lock an open one from now on.
    pub fn lock(&mut self, me: Me) {
        *self = Self::locked_on(self.road.clone(), me);
    }

    /// For somebody who only wants to ask for an invitation.
    pub fn asking(socket: UdpSocket) -> Self {
        Self::with_lines(Arc::new(socket), Lines::asking())
    }

    fn with_lines(road: Arc<dyn Road>, lines: Lines) -> Self {
        let lines = Arc::new(Mutex::new((lines, Instant::now())));
        Wire { road, lines: Some(lines) }
    }

    pub fn road(&self) -> &dyn Road {
        &*self.road
    }

    pub fn is_locked(&self) -> bool {
        self.lines.is_some()
    }

    pub fn set_members(&self, members: HashSet<PublicKey>) {
        if let Some(ref lines) = self.lines {
            lines.lock().unwrap().0.set_members(members);
        }
    }

    fn send_all(&self, packets: Packets) -> io::Result<()> {
        // One that can't be sent is no reason to leave out the others.
        let sent = packets.iter().map(|(packet, to)| self.road.send_to(packet, *to));
        sent.fold(Ok(()), |all, sent| all.and(sent.map(|_| ())))
    }

    /// Send this to a machine. With `who`, only if it is them.
    pub fn send(&self, bytes: &[u8], to: SocketAddr, who: Option<PublicKey>) -> io::Result<()> {
        let packets = match self.lines {
            Some(ref lines) => lines.lock().unwrap().0.send(bytes, to, who, Instant::now()),
            None => vec![(bytes.to_vec(), to)],
        };
        self.send_all(packets)
    }

    /// Answer somebody who asked something. If they asked in the open, so is the answer.
    ///
    /// The line that a question came over can be gone by now, because the other one moved. Then they get no
    /// answer, and have to ask again. It used to go out in the open here, and somebody else may be at that
    /// address.
    pub fn answer(&self, bytes: &[u8], to: SocketAddr) -> io::Result<()> {
        if let Some(ref lines) = self.lines {
            let mut lines = lines.lock().unwrap();
            let has_line = lines.0.has_line(&to);
            let was_open = lines.0.in_the_open.contains(&to);
            drop(lines);
            if has_line {
                return self.send(bytes, to, None);
            }
            if !was_open {
                debug!("the line to {} is over, so there is no answer", to);
                return Ok(());
            }
        }
        self.road.send_to(bytes, to).map(|_| ())
    }

    /// Wait for a packet, as long as the socket does. The `buffer` has to have room for any packet. An
    /// error is nearly always that there was nothing to read.
    pub fn receive(&self, buffer: &mut [u8]) -> io::Result<(Vec<u8>, SocketAddr, Sender)> {
        let received = self.road.recv_from(buffer);
        if let Some(ref lines) = self.lines {
            let now = Instant::now();
            let mut lines = lines.lock().unwrap();
            if now >= lines.1 + LOOK {
                lines.1 = now;
                let packets = lines.0.look_after(now);
                let _ = self.send_all(packets);
            }
            if let Ok((len, from)) = received {
                if Lines::is_locked(&buffer[..len]) {
                    let (packets, letter) = lines.0.receive(&buffer[..len], from, now);
                    drop(lines);
                    let _ = self.send_all(packets);
                    let nothing = || io::Error::new(io::ErrorKind::WouldBlock, "no letter");
                    return letter.map(|(letter, who)| (letter, from, who)).ok_or_else(nothing);
                }
                lines.0.hear_in_the_open(from);
            }
        }
        received.map(|(len, from)| (buffer[..len].to_vec(), from, Sender::Open))
    }
}
