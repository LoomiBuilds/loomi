//! The `noise` crate is how two machines agree on a secret while others listen, and find out who the
//! other one is. After that nobody else can read what they say, change it, or say it again.
//!
//! This is the Noise Protocol Framework (Perrin, 2016 to 2018), with the pattern XX. WireGuard is built
//! on another pattern of it. The name of what is used here is Noise_XX_25519_ChaChaPoly_SHA256. The
//! caller knows nothing but an address, so both have to say who they are:
//!
//!     1. the caller sends a new key that is used once
//!     2. the other one sends one too, and from then on they share a secret. It says who it is
//!     3. the caller says who it is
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
//! calls a machine finds out its public key, and the caller's own key is only told to whoever answered.
//! If that is the wrong one, the caller knows it, but has said its name by then only if it goes on.
//!
//! This only makes and reads the messages, and nothing sends them yet. Whoever answers has to work out
//! three secrets for a stranger, so it needs a limit before it is used.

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
    context: Vec<u8>,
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
        let context = serialize(&("loomi wire", network)).unwrap();
        Me { secret: new_secret(), paper: vec![0; PAPER_BYTES], context }
    }

    fn start(&self, is_caller: bool) -> Handshake {
        Handshake::new(is_caller, &self.context, self.secret, new_secret())
    }

    /// Whom does the paper name that came with this key? None if it isn't true.
    fn check(&self, their_s: &[u8], paper: &[u8], network: &[u8]) -> Option<Option<PublicKey>> {
        let _ = network;
        let _ = (their_s, paper);
        None
    }

    /// Answer the first message of a call. None if it makes no sense. The `Answer` waits for the third.
    pub fn answer(&self, first: &[u8]) -> Option<(Answer, Vec<u8>)> {
        let mut handshake = self.start(false);
        handshake.read(first)?;
        let second = handshake.write(&self.paper)?;
        Some((Answer { handshake }, second))
    }
}
