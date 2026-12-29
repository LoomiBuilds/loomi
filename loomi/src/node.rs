//! The `node` crate puts a `Machine` on a network. It gives it a socket, a clock and a thread of
//! its own, and passes on what the machine has to say. A second thread takes in what others send
//! while the machine is busy, and puts it in an `Inbox`.
//!
//! Messages go over UDP, one in each packet, straight to every other machine. Payments that go out
//! at the same time share a packet, so that the others can check them together. Solana sends its
//! blocks over UDP too, but through a tree of machines (Turbine), so that the leader doesn't
//! have to reach everyone itself. UDP doesn't promise that anything arrives. The spare pieces
//! make up for some of that, and a machine that still misses a turn asks another one for it.
//! Each time it asks the next one, since any of them may be switched off, and those that sent something
//! made up come last. A payment is sent again
//! by the machine that it was handed to, when that sees that somebody else doesn't have it.
//!
//! It has to be given the address of one other machine at least, and finds the rest by itself, see
//! `neighbours`. So a machine can come in later, also one without a stake. That one can't vote or
//! write, but it has everything that the others have, and wallets can use it.
//!
//! A payment that comes in as `Message::Quiet` first goes to one other machine, see `quiet`. For a
//! while that is the same one for all of them. If each took another way, a spy could wait until
//! somebody had paid often, and see which machine hands on their payments more than the others
//! do. Dandelion++ (Fanti and others, 2018) found that out.
//!
//! A stranger can send as much as they like, but not take the room or the turn of somebody else.
//! The `Inbox` sees to that. A stranger who asks for turns gets no answer. Anyone may ask for a
//! `Proof`, a `Statement` or a `Page`. That is one packet for one packet, but a much bigger one,
//! and a `Proof` takes a pass through the whole ledger. The address on a packet can be made up,
//! so the answer may go to someone who never asked. And if packets come in faster than this
//! computer can read them, some get lost before anyone here can see who they are from.
//!
//! A machine that is started with `Node::start_locked` sends nothing to another machine that others
//! could read, see `wire`. It only listens to machines that say who they are. Wallets do the same without
//! saying who they are, see `Wallet::lock`. One that talks to it in the open still gets an answer, and that
//! one is open too. The program `machine` always does this. With `Node::start` everything is open, as it was
//! at first.

use bincode::{deserialize, serialize};
use crowd::random_below;
use event::Event;
use finding::{Finding, Findings};
use home::Card;
use inbox::Inbox;
use machine::{Machine, Message};
use neighbours::{Letters, Neighbours, News};
use road::Road;
use signature::PublicKey;
use std::io;
use std::mem;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};
use std::thread::{sleep, spawn, JoinHandle};
use std::time::{Duration, SystemTime};
use wire::{Sender, Wire};
use wish::Wish;

/// More than the biggest UDP packet there can be.
const MAX_PACKET: usize = 64 * 1024;

/// How often a node looks at the clock when no messages come in.
pub(crate) const PAUSE: Duration = Duration::from_millis(10);

/// How long to step aside when somebody else wants the machine.
const STEP_ASIDE: Duration = Duration::from_millis(1);

/// For how many turns quiet payments go the same way.
const SAME_WAY: u64 = 100;

/// Says which turn it is. Every machine needs the same start, and a computer clock that is
/// close to the others'. In Solana, as far as I know, the hashes themselves are the clock.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    start: SystemTime,
    turn_length: Duration,
}

impl Clock {
    /// A turn has to be long enough to write it, send it and check it, also on a busy computer.
    /// If one comes too late, the next leader goes on without it. Then there are two histories,
    /// and it takes the machines some turns to get back to one.
    pub fn new(start: SystemTime, turn_length: Duration) -> Self {
        assert!(turn_length > Duration::from_millis(0), "a turn has to take some time");
        Clock { start, turn_length }
    }

    /// The number of the turn it is now. None if the first one hasn't started.
    pub fn turn(&self) -> Option<u64> {
        let passed = self.start.elapsed().ok()?;
        Some((passed.as_nanos() / self.turn_length.as_nanos()) as u64)
    }
}

/// Something that a `Guest` hands in.
enum Handed {
    Event(Event),
    Wish(Wish),
}

/// So much can wait to be taken to the machine. It takes all of it many times in a second.
const MAX_HANDED: usize = 100;

/// For something else in the same program that needs the machine now and then, such as a `door`. It doesn't keep the machine
/// on: when the machine stops, this is of no use any more.
#[derive(Clone)]
pub struct Guest {
    machine: Weak<Mutex<Machine>>,
    visitors: Arc<AtomicUsize>,
    handed: Arc<Mutex<Vec<Handed>>>,
}

impl Guest {
    /// See `Node::look`. None if the machine is off.
    pub fn look<T, F: FnOnce(&Machine) -> T>(&self, question: F) -> Option<T> {
        let machine = self.machine.upgrade()?;
        self.visitors.fetch_add(1, Ordering::SeqCst);
        let answer = machine.lock().ok().map(|machine| question(&machine));
        self.visitors.fetch_sub(1, Ordering::SeqCst);
        answer
    }

    /// Hand in something like a wallet does that only tells this machine. It is passed on quietly from here, see `quiet`. False
    /// if there is no room.
    pub fn hand_in(&self, event: Event) -> bool {
        self.hand(Handed::Event(event))
    }

    /// The same for a wish for test money. It goes from one machine to the next too, before everyone hears it.
    pub fn hand_in_wish(&self, wish: Wish) -> bool {
        self.hand(Handed::Wish(wish))
    }

    fn hand(&self, something: Handed) -> bool {
        let mut handed = self.handed.lock().unwrap();
        let has_room = handed.len() < MAX_HANDED && self.machine.upgrade().is_some();
        if has_room {
            handed.push(something);
        }
        has_room
    }
}

/// A machine that is switched on. It goes on by itself until it is stopped or dropped.
pub struct Node {
    addr: SocketAddr,
    link: Link,
    machine: Arc<Mutex<Machine>>,
    /// How many are waiting to use the machine from outside.
    visitors: Arc<AtomicUsize>,
    /// What a `Guest` handed in, and nobody took to the machine yet.
    handed: Arc<Mutex<Vec<Handed>>>,
    thread: JoinHandle<Arc<Mutex<Machine>>>,
}

impl Node {
    /// Switch a machine on. `addrs` are the addresses of other machines that are known already. Its
    /// own may be among them. One is enough, and none is only right for the very first machine.
    pub fn start(
        machine: Machine,
        socket: UdpSocket,
        addrs: &[SocketAddr],
        clock: Clock,
    ) -> io::Result<Self> {
        socket.set_read_timeout(Some(PAUSE))?;
        Self::start_with(machine, Wire::open(socket), addrs, &[], clock)
    }

    /// The same, but nobody in between can read what the machines say to each other. All of them have
    /// to be started like this.
    pub fn start_locked(
        machine: Machine,
        socket: UdpSocket,
        addrs: &[SocketAddr],
        clock: Clock,
    ) -> io::Result<Self> {
        socket.set_read_timeout(Some(PAUSE))?;
        Self::start_among(machine, Arc::new(socket), addrs, &[], clock)
    }

    /// The same, but it knows whose machine should be at some of these addresses, before it calls the first
    /// one. With `expect` after the start it can be too late: a call for anyone at all is out already, and
    /// goes on for a while although that machine moved long ago. The `road` shouldn't wait for long, as in
    /// `start_on`.
    pub fn start_among(
        machine: Machine,
        road: Arc<dyn Road>,
        addrs: &[SocketAddr],
        cards: &[Card],
        clock: Clock,
    ) -> io::Result<Self> {
        let wire = Wire::locked_on(road, machine.me());
        Self::start_with(machine, wire, addrs, cards, clock)
    }

    /// The same on any `road`. It shouldn't wait for long when nothing comes in, because the clock can't be
    /// looked at in the meantime.
    pub fn start_on(
        machine: Machine,
        road: Arc<dyn Road>,
        addrs: &[SocketAddr],
        clock: Clock,
    ) -> io::Result<Self> {
        let wire = Wire::locked_on(road, machine.me());
        Self::start_with(machine, wire, addrs, &[], clock)
    }

    /// The same without a lock. That is only there to compare.
    pub fn start_open_on(
        machine: Machine,
        road: Arc<dyn Road>,
        addrs: &[SocketAddr],
        clock: Clock,
    ) -> io::Result<Self> {
        Self::start_with(machine, Wire::open_on(road), addrs, &[], clock)
    }

    fn start_with(
        machine: Machine,
        wire: Wire,
        addrs: &[SocketAddr],
        cards: &[Card],
        clock: Clock,
    ) -> io::Result<Self> {
        let addr = wire.road().local_addr()?;
        let mut neighbours = machine.neighbours(addr, addrs, clock.turn().unwrap_or(0));
        cards.iter().for_each(|card| neighbours.expect(card.key, &card.address));
        let link = Link {
            wire,
            neighbours: Arc::new(RwLock::new(neighbours)),
            findings: Arc::default(),
        };
        let machine = Arc::new(Mutex::new(machine));
        let visitors = Arc::new(AtomicUsize::new(0));
        let (own_link, own_machine) = (link.clone(), machine.clone());
        let own_visitors = visitors.clone();
        let handed: Arc<Mutex<Vec<Handed>>> = Arc::default();
        let own_handed = handed.clone();
        Ok(Node {
            addr,
            link,
            machine,
            visitors,
            handed,
            thread: spawn(move || run(own_machine, &own_visitors, &own_handed, &own_link, clock)),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The machines that this one sends everything to, as far as it found them.
    pub fn others(&self) -> Vec<SocketAddr> {
        self.link.others()
    }

    /// What was wrong with things that came in since the last time, and who sent it if that one is to
    /// blame. See `finding`.
    pub fn take_findings(&self) -> Vec<(Option<SocketAddr>, Finding)> {
        self.link.findings.lock().unwrap().take()
    }

    /// Say whose machine should be at an address that was given to `start`. If it moved since then, this
    /// is how it is found, and nothing more is sent to where it was.
    pub fn expect(&self, key: PublicKey, address: &SocketAddr) {
        self.link.neighbours.write().unwrap().expect(key, address);
    }

    /// Which machines moved, are gone or came back, since the last time.
    pub fn take_news(&self) -> Vec<News> {
        self.link.neighbours.write().unwrap().take_news()
    }

    /// From now on, give this invitation to anyone who asks for it.
    pub fn show(&self, paper: Vec<u8>) {
        self.link.neighbours.write().unwrap().show(paper);
    }

    /// False if something broke that it can't mend by itself. It does nothing any more then, so whoever
    /// started it should say so instead of waiting.
    pub fn is_running(&self) -> bool {
        !self.thread.is_finished()
    }

    pub fn guest(&self) -> Guest {
        Guest {
            machine: Arc::downgrade(&self.machine),
            visitors: self.visitors.clone(),
            handed: self.handed.clone(),
        }
    }

    fn enter(&self) -> MutexGuard<Machine> {
        self.visitors.fetch_add(1, Ordering::SeqCst);
        let machine = self.machine.lock().unwrap();
        self.visitors.fetch_sub(1, Ordering::SeqCst);
        machine
    }

    /// Hand in something to be written down. False if it isn't valid or there is no room.
    pub fn submit(&self, event: Event) -> bool {
        self.submit_all(vec![event]) == 1
    }

    /// The same for many at once, which is faster. Returns how many of them were valid.
    pub fn submit_all(&self, events: Vec<Event>) -> usize {
        let messages = self.enter().submit_all(events);
        let count = messages.len();
        self.link.send(messages);
        count
    }

    /// Look at the machine while it runs. It waits in the meantime, so be quick.
    pub fn look<T, F: FnOnce(&Machine) -> T>(&self, question: F) -> T {
        question(&self.enter())
    }

    /// The same, and change something in it. That is only there for machines that cheat, see `cutter`.
    pub(crate) fn meddle<T, F: FnOnce(&mut Machine) -> T>(&self, change: F) -> T {
        change(&mut self.enter())
    }

    /// Switch it off, and get the machine back with everything it knew.
    pub fn stop(self) -> Machine {
        // The thread ends when it is the only one left that holds the machine.
        drop(self.machine);
        let mut machine = self.thread.join().expect("the machine crashed");
        loop {
            match Arc::try_unwrap(machine) {
                Ok(machine) => return machine.into_inner().unwrap(),
                // A `Guest` looks at it right now.
                Err(shared) => machine = shared,
            }
            sleep(STEP_ASIDE);
        }
    }
}

/// The way to the others, and everyone to tell.
#[derive(Clone)]
struct Link {
    wire: Wire,
    neighbours: Arc<RwLock<Neighbours>>,
    findings: Arc<Mutex<Findings>>,
}

impl Link {
    fn others(&self) -> Vec<SocketAddr> {
        self.neighbours.read().unwrap().all()
    }

    /// The ones that aren't guests.
    fn members(&self) -> Vec<SocketAddr> {
        self.neighbours.read().unwrap().members()
    }

    fn knows(&self, other: &SocketAddr) -> bool {
        self.neighbours.read().unwrap().contains(other)
    }

    /// Remember what was wrong. `from` is who sent the last message, if there was one.
    fn report(&self, findings: Vec<Finding>, from: Option<SocketAddr>, now: u64) {
        for finding in findings {
            let liar = if finding.blames_sender() { from } else { None };
            match liar {
                // It could be a wallet, and that is nobody's business. Its junk is just dropped.
                Some(ref liar) if !self.knows(liar) => continue,
                Some(ref liar) => self.neighbours.write().unwrap().blame(liar, now),
                None => {}
            }
            self.findings.lock().unwrap().add(liar, finding);
        }
    }

    fn deliver(&self, letters: Letters) {
        for (message, to) in &letters {
            match *message {
                Message::Knock(..) => self.send_to(message, &[*to]),
                _ => self.answer(message, to),
            }
        }
    }

    /// Answer whoever asked, in the way that they asked.
    fn answer(&self, message: &Message, to: &SocketAddr) {
        // A line without a name can seem to come from the address of a machine. That one gets nothing.
        if self.wire.is_locked() && self.neighbours.read().unwrap().key_of(to).is_some() {
            return self.send_to(message, &[*to]);
        }
        if let Err(err) = self.wire.answer(&serialize(message).unwrap(), *to) {
            debug!("could not answer {}: {}", to, err);
        }
    }

    /// May this one say this? What comes over a line is only from whoever has it, and whoever isn't
    /// where they should be has to knock first.
    fn is_welcome(&self, message: &Message, from: &SocketAddr, sender: Sender) -> bool {
        if !self.wire.is_locked() {
            return is_for_anyone(message) || self.knows(from);
        }
        let key = match sender {
            Sender::Machine(key) => key,
            Sender::Asking => return is_invite(message),
            Sender::Nameless | Sender::Open => return is_from_wallet(message) && !self.knows(from),
        };
        if let Message::Knock(ref card, _) = *message {
            return card.key == key;
        }
        let neighbours = self.neighbours.read().unwrap();
        neighbours.key_of(from).map_or(true, |known| known == key)
            && (is_for_anyone(message) || neighbours.contains(from))
    }

    /// If this came from a machine that is known at another address, tell it where it is now.
    fn notice(&self, from: &SocketAddr, sender: Sender) {
        if let Sender::Machine(key) = sender {
            // This happens for every letter, and nearly always they are where they should be.
            if self.neighbours.read().unwrap().key_of(from) != Some(key)
                && self.neighbours.write().unwrap().has_strayed(&key, from)
            {
                self.answer(&Message::Seen(*from), from);
            }
        }
    }

    /// Tell everyone.
    fn send(&self, messages: Vec<Message>) {
        let others = self.others();
        for message in Message::pack(messages) {
            self.send_to(&message, &others);
        }
    }

    fn send_to(&self, message: &Message, receivers: &[SocketAddr]) {
        let bytes = serialize(message).unwrap();
        for receiver in receivers {
            let who = self.neighbours.read().unwrap().key_of(receiver);
            // The other one may be switched off. That is no reason to stop.
            if let Err(err) = self.wire.send(&bytes, *receiver, who) {
                debug!("could not send to {}: {}", receiver, err);
            }
        }
    }
}

/// Which two machines get quiet payments now. The second is for what got lost on the first way.
#[derive(Default)]
struct Ways {
    picked_at: Option<u64>,
    ways: Vec<SocketAddr>,
}

impl Ways {
    /// `members` are the ones to pick from. If one that was picked isn't among them any more, this
    /// picks another in its place, and leaves the other one as it is.
    fn pick(&mut self, now: u64, members: &[SocketAddr]) {
        let period = Some(now / SAME_WAY);
        if self.picked_at != period {
            self.ways.clear();
        }
        self.ways.retain(|way| members.contains(way));
        let left = members.iter().filter(|member| !self.ways.contains(member));
        let mut left: Vec<SocketAddr> = left.cloned().collect();
        while self.ways.len() < 2 && !left.is_empty() {
            self.ways.push(left.swap_remove(random_below(left.len() as u64) as usize));
        }
        self.picked_at = period;
    }

    /// Send off the quiet ones, and return the others.
    fn send(&self, link: &Link, messages: Vec<Message>, is_lost: bool) -> Vec<Message> {
        let (quiet, rest): (Vec<_>, Vec<_>) = messages.into_iter().partition(|message| {
            match *message {
                Message::Quiet(_) | Message::QuietWish(_) => true,
                _ => false,
            }
        });
        // Without anyone else it stays here, until the machine stops waiting for them.
        let way = if is_lost { self.ways.last() } else { self.ways.first() };
        if let Some(next) = way {
            quiet.iter().for_each(|message| link.send_to(message, &[*next]));
        }
        rest
    }
}

/// Is this only between the one who sent it and the one who gets it?
fn is_private(message: &Message) -> bool {
    match *message {
        Message::Event(_) | Message::Events(_) | Message::Quiet(_) => false,
        Message::Wish(_) | Message::QuietWish(_) => false,
        Message::Piece(_) | Message::Vote(_) => false,
        Message::Pledge(_) | Message::Caught(_) => false,
        _ => true,
    }
}

/// Is this about who is there?
fn is_greeting(message: &Message) -> bool {
    match *message {
        Message::Knock(..) | Message::Token(_) | Message::Welcome(_) => true,
        Message::Invite(_) | Message::Seen(_) => true,
        _ => false,
    }
}

/// Would a machine do something with this if it came from a stranger?
fn is_for_anyone(message: &Message) -> bool {
    match *message {
        Message::Find(_) | Message::Balance(_) => true,
        Message::Holding(_) | Message::Read(_) => true,
        _ if is_greeting(message) => true,
        _ => !is_private(message),
    }
}

fn is_invite(message: &Message) -> bool {
    if let Message::Invite(_) = *message { true } else { false }
}

/// Is this something that a wallet says, or somebody who wants to join?
fn is_from_wallet(message: &Message) -> bool {
    match *message {
        Message::Event(_) | Message::Events(_) | Message::Quiet(_) | Message::QuietWish(_) => true,
        Message::Find(_) | Message::Balance(_) => true,
        Message::Holding(_) | Message::Read(_) | Message::Invite(_) => true,
        _ => false,
    }
}

/// Handle a message about who is there.
fn greet(
    link: &Link,
    machine: &Mutex<Machine>,
    message: Message,
    from: SocketAddr,
    now: u64,
) -> Letters {
    let mut neighbours = link.neighbours.write().unwrap();
    if let Message::Seen(address) = message {
        return neighbours.be_seen(&from, now, || machine.lock().unwrap().card(address, now));
    }
    let is_knock = if let Message::Knock(..) = message { true } else { false };
    let letters = neighbours.receive(message, from, now);
    // Over a line it is sure who that was, and that they are there. In the open it isn't.
    if letters.is_empty() && is_knock && link.wire.is_locked() {
        return vec![(Message::Seen(from), from)];
    }
    letters
}

/// Take in everything that comes, until told to stop.
fn listen(link: &Link, inbox: &Inbox, stop: &AtomicBool) {
    let mut buffer = vec![0; MAX_PACKET];
    while !stop.load(Ordering::Relaxed) {
        // An error is nearly always that nothing came in.
        if let Ok((bytes, from, sender)) = link.wire.receive(&mut buffer) {
            link.notice(&from, sender);
            // Anyone can send anything here. What doesn't make sense is skipped.
            if let Ok(message) = deserialize(&bytes) {
                let is_welcome = link.is_welcome(&message, &from, sender);
                if is_welcome && !inbox.add(message, from, bytes.len()) {
                    debug!("no room for a message from {}", from);
                }
            }
        }
    }
}

fn run(
    machine: Arc<Mutex<Machine>>,
    visitors: &AtomicUsize,
    handed: &Mutex<Vec<Handed>>,
    link: &Link,
    clock: Clock,
) -> Arc<Mutex<Machine>> {
    let (inbox, stop) = (Arc::new(Inbox::new(&link.members())), Arc::new(AtomicBool::new(false)));
    let start_listening = || {
        let link = link.clone();
        let (inbox, stop) = (inbox.clone(), stop.clone());
        spawn(move || listen(&link, &inbox, &stop))
    };
    let mut listener = start_listening();
    let (mut last_turn, mut ways) = (None, Ways::default());
    while Arc::strong_count(&machine) > 1 {
        // In a flood there is always a next message. Without this, nobody else would get in.
        if visitors.load(Ordering::SeqCst) > 0 {
            sleep(STEP_ASIDE);
        }
        let turn = clock.turn();
        // Nobody told it to stop. A machine that hears nothing would look like one that is off.
        if listener.is_finished() {
            let _ = mem::replace(&mut listener, start_listening()).join();
            link.report(vec![Finding::Deaf], None, turn.unwrap_or(0));
        }
        if let Some(now) = turn {
            if turn != last_turn {
                last_turn = turn;
                let letters = link.neighbours.write().unwrap().take_turn(now);
                link.deliver(letters);
                let members = link.members();
                inbox.know(&members);
                ways.pick(now, &members);
                let (messages, findings, staked) = {
                    let mut machine = machine.lock().unwrap();
                    (machine.take_turn(now), machine.take_findings(), machine.staked())
                };
                link.wire.set_members(staked.clone());
                link.neighbours.write().unwrap().set_staked(staked);
                link.report(findings, None, now);
                let messages = ways.send(link, messages, true);
                let (questions, rest): (Vec<_>, Vec<_>) =
                    messages.into_iter().partition(|message| is_private(message));
                link.send(rest);
                // One answer is enough, so ask someone else each turn.
                let to_ask = link.neighbours.read().unwrap().to_ask(now);
                if !to_ask.is_empty() {
                    let someone = now as usize % to_ask.len();
                    for question in questions {
                        link.send_to(&question, &to_ask[someone..someone + 1]);
                    }
                }
            }
        }

        // What a guest handed in goes the same quiet way as if a wallet had sent it.
        let all = mem::replace(&mut *handed.lock().unwrap(), vec![]);
        for something in all {
            let now = turn.unwrap_or(0);
            ways.pick(now, &link.members());
            let messages = match something {
                Handed::Event(event) => machine.lock().unwrap().hand_on(event, true, now),
                Handed::Wish(wish) => machine.lock().unwrap().pass_wish(wish, true, now),
            };
            link.send(ways.send(link, messages, false));
        }

        // Handle one message, or none, and then look at the clock again.
        if let Some((message, from)) = inbox.take(PAUSE) {
            let now = clock.turn().unwrap_or(0);
            if is_greeting(&message) {
                let letters = greet(link, &machine, message, from, now);
                link.deliver(letters);
                inbox.know(&link.members());
                continue;
            }
            let is_private = is_private(&message);
            ways.pick(now, &link.members());
            let messages = match message {
                Message::Quiet(event) => {
                    let is_first = !link.knows(&from);
                    machine.lock().unwrap().hand_on(event, is_first, now)
                }
                Message::QuietWish(wish) => {
                    let is_first = !link.knows(&from);
                    machine.lock().unwrap().pass_wish(wish, is_first, now)
                }
                message => {
                    let mut machine = machine.lock().unwrap();
                    let messages = machine.receive(message, now);
                    let findings = machine.take_findings();
                    drop(machine);
                    link.report(findings, Some(from), now);
                    messages
                }
            };
            let messages = ways.send(link, messages, false);
            if is_private {
                messages.iter().for_each(|message| link.answer(message, &from));
            } else {
                link.send(messages);
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    // If it broke at the very end, the machine is still good.
    let _ = listener.join();
    machine
}
