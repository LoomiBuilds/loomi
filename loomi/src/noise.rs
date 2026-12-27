//! The `noise` crate is how two machines agree on a secret while others listen, and find out who the
//! other one is. After that nobody else can read what they say, change it, or say it again.
//!
//! This is the Noise Protocol Framework (Perrin, 2016 to 2018), with the pattern XX. WireGuard is built
//! on another pattern of it. The name of what is used here is Noise_XX_25519_ChaChaPoly_SHA256. The
//! caller knows nothing but an address, so both have to say who they are:
//!
//! 1. The caller sends a new key that is used once.
//! 2. The other one sends one too, and from then on they share a secret. It says who it is.
//! 3. The caller says who it is.
//!
//! The first keys are thrown away. So somebody who writes down everything, and gets hold of a machine
//! much later, still can't read it.
//!
//! The keys of machines are made for signing, and Noise needs another kind. So a machine makes one of
//! those each time it starts, and signs it. The networking library libp2p does the same with
//! Noise. Someone who doesn't want to say who they are, like a wallet, sends as many bytes that say
//! nothing.
//!
//! What a listener still sees: which two addresses talk, when, and how long each message is. Someone who
//! calls a machine finds out its public key. The caller hears who answered before it says its own name,
//! so it can stop there if that is the wrong one.
//!
//! This only makes and reads the messages. Whoever answers has to work out three secrets for a stranger,
//! so there has to be a limit on that. Sending them, and the limit, are in `wire`.

use commitment::random_bytes;
use curve25519_dalek::montgomery::MontgomeryPoint;
use bincode::serialize;
use hash::{hash, Hash};
use password::hmac;
use sealed::{open, seal, TAG_BYTES};
use signature::{KeyPair, KeyPairUtil, PublicKey, Signature, SignatureUtil};

/// This is exactly as long as a hash, so Noise starts with the name itself.
const NAME: &[u8; 32] = b"Noise_XX_25519_ChaChaPoly_SHA256";

const KEY_BYTES: usize = 32;

/// One byte that says if there is a name, a public key and a signature.
const PAPER_BYTES: usize = 1 + 32 + 64;

/// The answer to a call is this long. The call is filled up to the same length, so nobody can use a
/// machine to send more to a made-up address than they send themselves.
const ANSWER_BYTES: usize = KEY_BYTES + KEY_BYTES + TAG_BYTES + PAPER_BYTES + TAG_BYTES;

type Secret = [u8; KEY_BYTES];

fn new_secret() -> Secret {
    let mut secret = [0; KEY_BYTES];
    random_bytes(&mut secret);
    secret
}

fn public(secret: &Secret) -> [u8; KEY_BYTES] {
    MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

/// What both can work out, each with their own secret and the key of the other (X25519, RFC 7748). None
/// for the few keys where that is zero for everyone.
fn shared(secret: &Secret, other: &[u8; KEY_BYTES]) -> Option<Secret> {
    let shared = MontgomeryPoint(*other).mul_clamped(*secret).to_bytes();
    Some(shared).filter(|shared| *shared != [0; KEY_BYTES])
}

/// Noise uses a number that counts up as the nonce.
fn nonce(count: u64) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&count.to_le_bytes());
    nonce
}

/// Two new keys out of an old one and something new (HKDF, RFC 5869).
fn derive(chain: &Secret, new: &[u8]) -> (Secret, Secret) {
    let both = hmac(chain, new);
    let first = hmac(&both, &[1]);
    (first, hmac(&both, &[&first[..], &[2]].concat()))
}

/// The parts of a message, in the words of Noise. E is a key that is used once, and S one that stands
/// for somebody. The others mix in a secret of those two, first the caller's and then the other one's.
#[derive(Clone, Copy)]
enum Token {
    E,
    S,
    EE,
    ES,
    SE,
}

/// The pattern XX. The caller sends the first and the last one.
const MESSAGES: [&[Token]; 3] =
    [&[Token::E], &[Token::E, Token::EE, Token::S, Token::ES], &[Token::S, Token::SE]];

/// One side of the three messages, up to where it is now.
#[derive(Clone)]
pub struct Handshake {
    is_caller: bool,
    /// How many messages there were.
    count: usize,
    own_s: Secret,
    own_e: Secret,
    their_s: Option<[u8; KEY_BYTES]>,
    their_e: Option<[u8; KEY_BYTES]>,
    /// Everything that both sent and said so far, as one hash. Each lock covers it.
    all: Secret,
    /// All secrets so far, and the key that they make with how often it was used.
    chain: Secret,
    key: Option<(Secret, u64)>,
}

impl Handshake {
    /// Both have to give the same `context`. `own_e` has to be random and never used before.
    pub fn new(is_caller: bool, context: &[u8], own_s: Secret, own_e: Secret) -> Self {
        let mut handshake = Handshake {
            is_caller,
            count: 0,
            own_s,
            own_e,
            their_s: None,
            their_e: None,
            all: *NAME,
            chain: *NAME,
            key: None,
        };
        handshake.note(context);
        handshake
    }

    fn note(&mut self, data: &[u8]) {
        let all = hash(&[&self.all[..], data].concat());
        self.all.copy_from_slice(&all);
    }

    /// Lock this, or leave it open as long as there is no key.
    fn put(&mut self, data: &[u8], message: &mut Vec<u8>) {
        let part = match self.key {
            Some((ref key, ref mut count)) => {
                *count += 1;
                seal(key, &nonce(*count - 1), &self.all, data)
            }
            None => data.to_vec(),
        };
        self.note(&part);
        message.extend(part);
    }

    fn take(&mut self, part: &[u8]) -> Option<Vec<u8>> {
        let data = match self.key {
            Some((ref key, ref mut count)) => {
                *count += 1;
                open(key, &nonce(*count - 1), &self.all, part)?
            }
            None => part.to_vec(),
        };
        self.note(part);
        Some(data)
    }

    /// Mix in a secret that both can work out now.
    fn mix(&mut self, token: Token) -> Option<()> {
        // Is it about the caller's lasting key, or the other one's?
        let (own, their) = match (token, self.is_caller) {
            (Token::ES, true) | (Token::SE, false) => (&self.own_e, self.their_s?),
            (Token::ES, false) | (Token::SE, true) => (&self.own_s, self.their_e?),
            _ => (&self.own_e, self.their_e?),
        };
        let (chain, key) = derive(&self.chain, &shared(own, &their)?);
        self.chain = chain;
        self.key = Some((key, 0));
        Some(())
    }

    /// The parts of the next message, if it is this side's turn to write or to read.
    fn next(&mut self, is_writing: bool) -> Option<&'static [Token]> {
        let parts = MESSAGES.get(self.count)?;
        let is_callers = self.count % 2 == 0;
        if (is_callers == self.is_caller) != is_writing {
            return None;
        }
        self.count += 1;
        Some(parts)
    }

    /// The next message, with this inside. In the first one everybody can read it. None if it isn't this
    /// side's turn. After that this handshake is of no use any more.
    pub fn write(&mut self, inside: &[u8]) -> Option<Vec<u8>> {
        let mut message = vec![];
        for token in self.next(true)? {
            match *token {
                Token::E => {
                    let key = public(&self.own_e);
                    self.note(&key);
                    message.extend_from_slice(&key);
                }
                Token::S => {
                    let key = public(&self.own_s);
                    self.put(&key, &mut message);
                }
                secret => self.mix(secret)?,
            }
        }
        self.put(inside, &mut message);
        Some(message)
    }

    /// Read what `write` made on the other side, and return what was inside. None if something is wrong
    /// with it, and then this handshake is of no use any more.
    pub fn read(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        let mut rest = message;
        for token in self.next(false)? {
            match *token {
                Token::E => {
                    let key = cut(&mut rest, KEY_BYTES)?;
                    self.note(key);
                    self.their_e = Some(to_key(key));
                }
                Token::S => {
                    let part = cut(&mut rest, KEY_BYTES + TAG_BYTES)?;
                    let key = self.take(part)?;
                    self.their_s = Some(to_key(&key));
                }
                secret => self.mix(secret)?,
            }
        }
        self.take(rest)
    }

    /// The keys for everything after the three messages: for what the caller says, and for what the
    /// other one says. None before that.
    pub fn keys(&self) -> Option<(Secret, Secret)> {
        Some(derive(&self.chain, &[])).filter(|_| self.count == MESSAGES.len())
    }

    /// Now that it is over, the way to talk to the other one.
    fn line(&self) -> Option<Line> {
        let (caller, other) = self.keys()?;
        let (own, their) = if self.is_caller { (caller, other) } else { (other, caller) };
        Some(Line { own, their, sent: 0, seen: Seen::default() })
    }
}

fn cut<'a>(rest: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    if rest.len() < len {
        return None;
    }
    let (part, after) = rest.split_at(len);
    *rest = after;
    Some(part)
}

/// These have to be as many bytes as a key.
fn to_key(bytes: &[u8]) -> [u8; KEY_BYTES] {
    let mut key = [0; KEY_BYTES];
    key.copy_from_slice(bytes);
    key
}

/// Who somebody is, for one run of a machine or a wallet.
pub struct Me {
    secret: Secret,
    /// The public key of the machine, and its signature under the key for this run. Or nothing.
    paper: Vec<u8>,
    network: Hash,
}

/// What a machine signs. A key for one network says nothing in another.
fn paper_data(network: &Hash, key: &[u8]) -> Vec<u8> {
    serialize(&("loomi noise key", network, key)).unwrap()
}

impl Me {
    /// `network` is the same as for a `SignedCard`. Machines of two networks can't talk to each other.
    pub fn new(keypair: &KeyPair, network: &Hash) -> Self {
        let mut me = Self::nobody(network);
        let sig = keypair.sign(&paper_data(network, &public(&me.secret)));
        me.paper = [&[1], &keypair.pubkey()[..], sig.as_ref()].concat();
        me
    }

    /// For somebody who doesn't say who they are.
    pub fn nobody(network: &Hash) -> Self {
        Me { secret: new_secret(), paper: vec![0; PAPER_BYTES], network: *network }
    }

    fn start(&self, is_caller: bool) -> Handshake {
        let context = serialize(&("loomi wire", self.network)).unwrap();
        Handshake::new(is_caller, &context, self.secret, new_secret())
    }

    /// Answer the first message of a call. None if it makes no sense. The `Answer` waits for the third.
    pub fn answer(&self, first: &[u8]) -> Option<(Answer, Vec<u8>)> {
        let mut handshake = self.start(false);
        handshake.read(first)?;
        let second = handshake.write(&self.paper)?;
        Some((Answer { handshake, network: self.network }, second))
    }
}

/// Whom does this paper name, if it came with the key in this handshake? None if it isn't true.
fn read_paper(
    handshake: &Handshake,
    network: &Hash,
    paper: &[u8],
) -> Option<Option<PublicKey>> {
    if paper.len() != PAPER_BYTES {
        return None;
    }
    if paper[0] == 0 {
        return Some(None);
    }
    let (key, sig) = paper[1..].split_at(32);
    let sig = Signature::clone_from_slice(sig);
    let is_good = sig.verify(key, &paper_data(network, &handshake.their_s?));
    Some(Some(PublicKey::clone_from_slice(key))).filter(|_| is_good)
}

/// A call that nobody answered yet. The first message can be sent again if it got lost.
pub struct Call {
    handshake: Handshake,
    network: Hash,
    paper: Vec<u8>,
}

impl Call {
    /// Call somebody. Returns the first message for them.
    pub fn new(me: &Me) -> (Self, Vec<u8>) {
        let mut handshake = me.start(true);
        let filling = vec![0; ANSWER_BYTES - KEY_BYTES];
        let first = handshake.write(&filling).expect("the caller goes first");
        (Call { handshake, network: me.network, paper: me.paper.clone() }, first)
    }

    /// Read the second message. Returns the way to talk to them, who they are if they said so, and the
    /// third message for them. None if it isn't an answer to this call. Anybody can send such a thing,
    /// so the real one may still come.
    pub fn finish(&self, second: &[u8]) -> Option<(Line, Option<PublicKey>, Vec<u8>)> {
        let mut handshake = self.handshake.clone();
        let paper = handshake.read(second)?;
        let who = read_paper(&handshake, &self.network, &paper)?;
        let third = handshake.write(&self.paper)?;
        Some((handshake.line()?, who, third))
    }
}

/// An answer that went out. The second message can be sent again too.
pub struct Answer {
    handshake: Handshake,
    network: Hash,
}

impl Answer {
    /// Read the third message. None if it doesn't belong to this, and then the real one may still come.
    pub fn finish(&self, third: &[u8]) -> Option<(Line, Option<PublicKey>)> {
        let mut handshake = self.handshake.clone();
        let paper = handshake.read(third)?;
        let who = read_paper(&handshake, &self.network, &paper)?;
        Some((handshake.line()?, who))
    }
}

/// How many letters back one may still arrive. This is a multiple of 64.
const WINDOW: u64 = 1_024;

/// Which letters came in. Their numbers are on them, and one that is too old counts as seen. IPsec and
/// WireGuard do this too (RFC 6479).
#[derive(Default)]
struct Seen {
    /// One more than the highest number.
    next: u64,
    /// One bit for each number. A number comes back to the same place, but only after it is too old.
    bits: [u64; (WINDOW / 64) as usize],
}

impl Seen {
    fn place(number: u64) -> (usize, u64) {
        ((number % WINDOW / 64) as usize, 1 << (number % 64))
    }

    fn has(&self, number: u64) -> bool {
        let (word, bit) = Self::place(number);
        number.saturating_add(WINDOW) < self.next
            || (number < self.next && self.bits[word] & bit != 0)
    }

    fn add(&mut self, number: u64) {
        if number >= self.next {
            // Whatever was in the places between is too old now.
            for skipped in self.next.max((number + 1).saturating_sub(WINDOW))..=number {
                let (word, bit) = Self::place(skipped);
                self.bits[word] &= !bit;
            }
            self.next = number + 1;
        }
        let (word, bit) = Self::place(number);
        self.bits[word] |= bit;
    }
}

/// A way to talk that only two can read. Its letters can get lost or come in any order, because each
/// has its number in front. Everyone can see that number.
pub struct Line {
    own: Secret,
    their: Secret,
    /// How many letters went out.
    sent: u64,
    seen: Seen,
}

impl Line {
    pub fn lock(&mut self, letter: &[u8]) -> Vec<u8> {
        let number = self.sent;
        self.sent += 1;
        let locked = seal(&self.own, &nonce(number), &[], letter);
        [&number.to_le_bytes()[..], &locked].concat()
    }

    /// None if it isn't from the other one, was changed, came before, or is much too late.
    pub fn unlock(&mut self, letter: &[u8]) -> Option<Vec<u8>> {
        let mut rest = letter;
        let mut number = [0; 8];
        number.copy_from_slice(cut(&mut rest, 8)?);
        let number = u64::from_le_bytes(number);
        // The very last number can't be counted any more. Nobody ever gets there.
        if number == u64::max_value() || self.seen.has(number) {
            return None;
        }
        let data = open(&self.their, &nonce(number), &[], rest)?;
        // Only now it is sure that the number is real.
        self.seen.add(number);
        Some(data)
    }
}
