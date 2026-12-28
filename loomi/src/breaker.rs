//! The `breaker` crate takes good messages and breaks them, to try what a machine does with the result. Anybody can send
//! anything to a machine. Most of it is refused at the first look, and mistakes hide where hardly anybody gets to. So
//! this begins with a good message of every kind, and changes a little at a time. That is called fuzzing (Miller,
//! Fredriksen and So, 1990). The good ones to start from are what makes it get further than junk does, as far as I know.
//!
//! What a stranger changes has a wrong signature after that, and is out. Somebody with a key can sign whatever they
//! like. So `sign_again` does that, and then the message gets as far as a real one, with a number in it that nobody
//! ever meant.
//!
//! Every choice comes from `dice`, so what broke something can be made again. The keys are new each time, so the bytes are
//! never quite the same. No machine or wallet uses this.

use agreement::SignedVote;
use bincode::{deserialize, serialize};
use chrono::prelude::*;
use coin_look::{CoinLook, Picture};
use coin_name::CoinName;
use coin_note::CoinNote;
use dice::Dice;
use event::Event;
use hash::{hash, Hash};
use hidden_deposit::HiddenDeposit;
use hidden_payment::Coin;
use hidden_withdrawal::HiddenWithdrawal;
use addressed_payment::AddressedPayment;
use holding::Holding;
use machine::{Machine, Message};
use market::MarketPart;
use one_time_address::ReceiverKeys;
use plan::Plan;
use pool::{Order, Side};
use program::{Op, Value};
use ring_payment::{RingPayment, RING_SIZE};
use signature::{KeyPair, KeyPairUtil, Signature, SignatureUtil};
use stamp::Stamps;
use std::net::SocketAddr;
use transaction::Transaction;
use turn::Turn;
use two_stories::TwoStories;
use versions::Ready;
use wish::Wish;

/// Numbers at which sums go wrong.
const NUMBERS: [u64; 9] = [
    0, 1, 2, 0xffff_ffff, 0x1_0000_0000,
    0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000, 0xffff_ffff_ffff_fffe, 0xffff_ffff_ffff_ffff,
];

/// How many bytes to put in or take out at most, where it isn't the whole rest.
const MOST: u64 = 80;

pub struct Breaker {
    dice: Dice,
}

impl Breaker {
    /// With the same number, everything breaks in the same way again.
    pub fn new(number: u64) -> Self {
        Breaker { dice: Dice::new(number, "breaker") }
    }

    /// One of these.
    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.dice.below(from.len() as u64) as usize]
    }

    /// A number below this one.
    pub fn below(&mut self, end: u64) -> u64 {
        self.dice.below(end)
    }

    /// The same bytes with one to three things wrong. `other` is a second good message. Sometimes a part of that one
    /// ends up in here.
    pub fn change(&mut self, bytes: &[u8], other: &[u8]) -> Vec<u8> {
        let mut bytes = bytes.to_vec();
        for _ in 0..self.dice.between(1, 3) {
            let place = self.dice.below(bytes.len() as u64 + 1) as usize;
            let len = (self.dice.between(1, MOST) as usize).min(bytes.len() - place);
            match self.dice.below(8) {
                0 => if let Some(byte) = bytes.get_mut(place) {
                    *byte ^= 1 << self.dice.below(8);
                },
                1 => if let Some(byte) = bytes.get_mut(place) {
                    *byte = self.dice.below(256) as u8;
                },
                2 | 3 => {
                    let number = self.pick(&NUMBERS).to_le_bytes();
                    bytes.iter_mut().skip(place).zip(&number).for_each(|(byte, new)| *byte = *new);
                }
                4 => bytes.truncate(place),
                5 => drop(bytes.drain(place..place + len)),
                6 => {
                    let twice = bytes[place..place + len].to_vec();
                    bytes.splice(place..place, twice);
                }
                _ => {
                    let from = self.dice.below(other.len() as u64 + 1) as usize;
                    let part = other[from..].iter().take(MOST as usize).cloned().collect::<Vec<_>>();
                    bytes.splice(place..place + len, part);
                }
            }
        }
        bytes
    }

    /// Change an event, and sign what is left of it with this key. None if nobody can read it any more.
    pub fn change_event(&mut self, event: &Event, other: &Event, key: &KeyPair) -> Option<Event> {
        let changed = self.change(&serialize(event).unwrap(), &serialize(other).unwrap());
        deserialize(&changed).ok().map(|event| sign_event(event, key))
    }

    /// The same for a message.
    pub fn change_message(&mut self, message: &[u8], other: &[u8], key: &KeyPair) -> Option<Message> {
        deserialize(&self.change(message, other)).ok().map(|message| sign_again(message, key))
    }
}

fn sign(key: &KeyPair, data: &[u8]) -> Signature {
    Signature::clone_from_slice(key.sign(data).as_ref())
}

/// The same event, as if whoever has this key had made it. What nobody signs stays as it is.
pub fn sign_event(event: Event, key: &KeyPair) -> Event {
    let from = key.pubkey();
    match event {
        Event::Transaction(mut tr) => {
            tr.from = from;
            tr.sign(key);
            Event::Transaction(tr)
        }
        Event::HiddenDeposit(mut deposit) => {
            deposit.from = from;
            deposit.sign(key);
            Event::HiddenDeposit(deposit)
        }
        Event::Signature { tx_sig, .. } => Event::Signature { from, tx_sig, sig: sign(key, &tx_sig) },
        Event::Timestamp { dt, .. } => Event::new_timestamp(key, dt),
        Event::Here(vote) => Event::Here(vote.sign_again(key)),
        Event::Ready(ready) => Event::Ready(Ready::new(key, ready.version, ready.last_id)),
        other => other,
    }
}

/// The same for a message. A piece of a turn is signed as if it was the only one.
pub fn sign_again(message: Message, key: &KeyPair) -> Message {
    match message {
        Message::Event(event) => Message::Event(sign_event(event, key)),
        Message::Quiet(event) => Message::Quiet(sign_event(event, key)),
        Message::Events(events) => {
            Message::Events(events.into_iter().map(|event| sign_event(event, key)).collect())
        }
        Message::Vote(vote) => Message::Vote(vote.sign_again(key)),
        Message::Pledge(vote) => Message::Pledge(vote.pledge(key)),
        Message::Piece(mut piece) => {
            piece.sign_again(key);
            Message::Piece(piece)
        }
        other => other,
    }
}

/// Something of nearly every kind that can be written down, all signed by this key, and in an order in which one can
/// follow on the other. If the key has some money, most of them are good, and the private payment uses coins
/// that are hidden in here. `vote` is any vote.
pub fn every_event(key: &KeyPair, stamps: &Stamps, turn: u64, vote: &SignedVote) -> Vec<Event> {
    let id = || stamps.make(turn);
    let (me, bob) = (key.pubkey(), KeyPair::new().pubkey());
    let noon = Utc.ymd(2018, 3, 28).and_hms(12, 0, 0);

    // Eight coins of the same owner. Whoever pays with one of them hides among the others.
    let keys = ReceiverKeys::from_keypair(key);
    let made: Vec<_> = (0..RING_SIZE).filter_map(|_| CoinNote::new(&keys.address(), 5)).collect();
    let mut events: Vec<Event> = made.iter().map(|(coin, note)| {
        Event::HiddenDeposit(HiddenDeposit::with_note(key, coin, Some(*note), id()))
    }).collect();
    let ring: Vec<_> = made.iter().map(|(coin, note)| (note.to, coin.commitment())).collect();
    let own: Vec<Coin> = made.iter()
        .filter_map(|(coin, note)| note.open(&keys, &coin.commitment()).map(|(coin, _)| coin)).collect();
    let (to, last_id) = ([(keys.address(), 2), (ReceiverKeys::new().address(), 3)], id());
    let payment = RingPayment::new(&[(own[0].clone(), ring)], &to, &last_id);
    events.extend(payment.map(|payment| Event::RingPayment { payment, last_id }));
    // The older ways, which show the coin.
    let payment = AddressedPayment::new(&own[1..2], &to, &last_id);
    events.extend(payment.map(|payment| Event::AddressedPayment { payment, last_id }));
    let out = HiddenWithdrawal::new(&own[2..3], &keys.address(), me, 4, last_id);
    events.extend(out.map(Event::HiddenWithdrawal));
    events.extend(Event::new_hidden_payment(&own[3..4], &[Coin::new(1), Coin::new(4)], last_id));

    let (name, look) = (CoinName::new("Paper Boat", "BOAT"), Picture::read(&("0123456789abcdef".repeat(2) + "\n").repeat(32)));
    let look = CoinLook::new("a boat, for trying things out.", look.ok()).unwrap_or_default();
    let name = name.expect("this is a good name");
    let coin = Transaction::new_named_coin(key, 1_000, name.clone(), id());
    let market = Transaction::new_coin_with_look(key, 1_000_000, name, look, id());
    let offer = Transaction::new_offer(key, coin.sig, 10, 3, id());
    let order = |side, brings| {
        Transaction::new_trade(key, market.sig, Order { side, brings, least: 1 }, turn + 500, id())
    };
    let later = Transaction::new_on_date(key, bob, noon, 3, id());
    let later_sig = later.sig;
    let both = Transaction::new_joint_payment(key, (me, bob), bob, 4, noon, id());
    let mut after = Transaction::new(key, bob, 6, id());
    after.plan = Plan::new_authorized_payment(me, 6, bob);
    after.sign(key);
    // This one counts what it was paid, remembers who paid it, and pays a part back.
    let code = vec![
        Op::Load(0), Op::Paid, Op::Add, Op::Store(0), Op::Caller, Op::Push(Value::Number(1)), Op::Load(0), Op::Remember,
        Op::Caller, Op::Push(Value::Number(1)), Op::Pay, Op::Input(0), Op::JumpIf(14), Op::Now, Op::Coin, Op::CoinsPaid,
    ];
    let program = Transaction::new_program(key, code, id());
    let long: Vec<Op> = (0..40).flat_map(|n| vec![Op::Push(Value::Number(n)), Op::Store(3)]).collect();
    let (call, input) = (program.sig, vec![Value::Number(1), Value::Person(bob), Value::Coin(coin.sig)]);
    let mut trs = vec![
        Transaction::new(key, bob, 7, id()),
        later,
        both,
        after,
        Transaction::new_purchase(key, bob, 2, id()),
        Transaction::new_coin(key, 100, id()),
        Transaction::new_coin_payment(key, coin.sig, bob, 5, id()),
        Transaction::new_offer_payment(key, offer.sig, 3, id()),
        Transaction::new_offer_withdrawal(key, offer.sig, id()),
        order(Side::Buy, 20),
        order(Side::Sell, 20),
        Transaction::new_program_call(key, call, 5, input.clone(), id()),
        Transaction::new_program_call_with_coins(key, call, 5, (coin.sig, 2), input, id()),
        Transaction::new_stake(key, 9, id()),
        Transaction::new_stake_withdrawal(key, 9, id()),
    ];
    trs.splice(5..5, vec![coin, market, offer, program]);
    trs.extend(Transaction::new_long_program(key, &long, id()));
    events.extend(trs.into_iter().map(Event::Transaction));

    let changed = SignedVote { id: hash(b"something else"), ..vote.clone() }.sign_again(key);
    let stories = TwoStories::from_votes(&vote.sign_again(key), &changed);
    events.extend(stories.map(|stories| Event::Caught { stories, by: bob }));
    events.extend(vec![
        Event::Signature { from: me, tx_sig: later_sig, sig: sign(key, &later_sig) },
        Event::new_timestamp(key, noon),
        Event::Here(vote.sign_again(key)),
        Event::Ready(Ready::new(key, 1, id())),
        Event::Price(3),
        Event::Period(4),
        Event::FirstStakes { stakes: vec![(me, 5), (bob, 6)], reward: 7 },
        Event::Rules(2),
    ]);
    events
}

/// A good message of every kind. The answers come from this machine, as far as it has any. `events` are what to
/// say and to ask about, and `paper` is an invitation. A turn takes `num_hashes` in this network.
pub fn every_message(
    machine: &Machine,
    key: &KeyPair,
    address: SocketAddr,
    events: &[Event],
    paper: Vec<u8>,
    now: u64,
    num_hashes: u64,
) -> Vec<Message> {
    let (me, last) = (key.pubkey(), machine.history().last().map_or(Hash::default(), |entry| entry.id));
    let mut messages: Vec<Message> = events.iter().cloned().map(Message::Event).collect();
    messages.extend(events.iter().cloned().map(Message::Quiet));
    messages.push(Message::Events(events.to_vec()));
    // What machines say to each other. The turn has some of the events in it.
    let turn = Turn::with_events(key, now, last, events[..events.len().min(5)].to_vec(), num_hashes);
    messages.extend(turn.cut(key).unwrap_or_default().into_iter().map(Message::Piece));
    if let Some(vote) = machine.certain() {
        let vote = vote.sign_again(key);
        let other = SignedVote { id: last, ..vote.clone() }.sign_again(key);
        messages.push(Message::Pledge(vote.pledge(key)));
        messages.extend(TwoStories::from_votes(&vote, &other).map(Message::Caught));
        messages.push(Message::Caught(TwoStories::Pledges([vote.pledge(key), other.pledge(key)])));
        messages.push(Message::Vote(vote));
    }
    let two = [&turn, &Turn::with_events(key, now, last, vec![], num_hashes)];
    let two: Vec<_> = two.iter().filter_map(|turn| Some(turn.cut(key)?.first()?.signed())).collect();
    messages.extend(TwoStories::from_turns(me, &two[0], &two[1]).map(Message::Caught));
    let known: Vec<Hash> = machine.history().iter().rev().take(5).map(|entry| entry.id).collect();
    messages.extend(vec![Message::Ask(known), Message::Answered(last)]);
    // Questions, and the answers.
    messages.extend(vec![Message::Balance(me), Message::Read(None), Message::Read(Some(last))]);
    messages.extend(machine.page(None).map(Message::Page));
    messages.extend(machine.statement(&me).map(Message::Statement));
    let sigs: Vec<Signature> = events.iter().filter_map(Event::get_signature).collect();
    for (i, id) in sigs.into_iter().enumerate() {
        messages.push(Message::Find(id.to_vec()));
        messages.extend(machine.find(&id).map(Message::Found));
        let (value, other) = (Value::Number(i as i64), Value::Person(me));
        let holding = match i % 6 {
            0 => Holding::Coin { coin: id, owner: me },
            1 => Holding::Program(id),
            2 => Holding::Slot { program: id, slot: 1 },
            3 => Holding::Note { program: id, first: value, second: other },
            4 => Holding::ProgramCoin { program: id, coin: id },
            _ => Holding::Market { coin: id, part: MarketPart::Coins },
        };
        messages.extend(machine.holding(&holding).map(Message::Statement));
        messages.push(Message::Holding(holding));
    }
    // Who is there, and test money.
    let card = machine.card(address, now);
    messages.extend(vec![
        Message::Knock(card.clone(), Some(last)),
        Message::Token(last),
        Message::Welcome(vec![card.clone(), card]),
        Message::Invite(Some(last)),
        Message::Paper(paper),
        Message::Seen(address),
    ]);
    let stamp = events.iter().filter_map(|event| event.last_id()).next().cloned().unwrap_or_default();
    if let Some(mut wish) = Wish::new(&ReceiverKeys::from_keypair(key).address(), 5, stamp) {
        wish.dig(100);
        messages.extend(vec![Message::Wish(wish.clone()), Message::QuietWish(wish)]);
    }
    messages
}
