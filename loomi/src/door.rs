//! The `door` crate is a small way in for websites. A browser can't speak to a machine as a `wallet` does, because it only knows
//! HTTP. So a machine can open this door, and then it answers plain questions with JSON, and takes in what somebody
//! signed. It is closed unless the owner of the machine opens it. `GUIDE` says what there is to ask, and the door says that too, at /.
//!
//! It never gets a key. Whoever pays signs in their own browser, and only the result comes here. The door checks that, and the
//! machine passes it on quietly, as it does for a wallet, see `quiet`.
//!
//! It keeps nothing about whoever asks: no address, no name of a browser, no time. It doesn't even look at those, nobody is counted, and there is
//! no log. But the machine sees an address for as long as somebody talks to it, like every server on the internet, and
//! its owner could run another program that writes it down.
//!
//! What goes through here isn't locked. So on the internet it needs a server in front that speaks HTTPS. That one often keeps a log with
//! addresses by itself, and whoever runs it has to switch that off. This door can't see to that.
//!
//! Strangers send junk, and want to keep everybody else out. Since nobody is counted here, nobody can be told to
//! wait because they asked too much. Instead everybody gets little: a short question, a few seconds, and one answer. If too many
//! talk at once, the next ones wait outside. Whoever has been there longest has to go then, but not before they had a moment. An
//! honest question takes a few milliseconds, so it is rarely that one. All answers together keep one processor busy at most, and checking signatures another one, so the
//! machine still has the rest.

use bincode::{deserialize, serialize};
use browser_page;
use event::Event;
use home::Invitation;
use node::{Clock, Guest};
use shelf::{Problem, Shelf};
use signature::PublicKey;
use spelled;
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::result::Result;
use std::str::from_utf8;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{sleep, Builder, JoinHandle};
use std::time::{Duration, Instant};
use wish::Wish;

/// What the door says at /. A test goes through every line of it that starts with GET.
pub const GUIDE: &str = "\
what this door answers. all of it is JSON, and amounts of money are text, because a browser rounds big numbers. everything that has
up_to_turn in it is settled up to that turn, and never changes later. for a coin, say its ticker and its number, such as BOAT-1.

GET /turn
  which turn it is, how long one takes, and what a small payment costs now.
GET /machines
  the machines that lead and vote, and how much each has at stake.
GET /coins/1
  the coins with a market, from this number on, and what each costs. if there are more, it says from which number to ask next.
GET /coin/BOAT-1
  everything about one coin: who made it, its picture, its market, and what was settled there last.
GET /candles/BOAT-1/60
  its price as candles, here with 60 turns in each.
GET /prices/BOAT-1/0
  every price from this turn on. it says from which turn to ask next, and whoever does that misses none.
GET /network
  the opening of this network, as bytes in hex. the name of the network is a hash of it.
GET /turns/0
  all that was written down from this turn on, as bytes in hex, and the votes of the machines for it. a wallet finds its hidden money
  in there by itself, so nobody hears what is whose.
GET /accounts/
  what everybody has in the open, with a way to check it against the votes. if that is too many, it says so. then ask for all
  keys that start with one digit, such as /accounts/7, or with two. never say more of your key than that.
GET /holdings/
  the same for coins that people made. each of them is under a hash of the coin and of whoever has it.
POST /transaction
  the text in it is something signed, as bytes in hex. the answer has its id. that only says that it is on its way. it counts
  when it is settled.
POST /wish
  the text in it is a wish for test money, as bytes in hex. it takes a computer some seconds of work to make one, so that nobody
  takes everything. who asks for whom isn't in it. the money comes some turns later, and only its owner can see it.

if something is wrong, the answer has a problem in it, in plain words. never send a secret key here, nobody needs it.
this door keeps no list of who asks. it also has a page with a whole wallet in it, for people, at /wallet
";

/// So many can talk at the same time.
const MOST_AT_ONCE: usize = 128;

/// How long somebody can stay at least, when others wait outside.
const MOMENT: Duration = Duration::from_millis(200);

/// How long somebody has to say what they want, and how long to take the answer.
const TO_ASK: Duration = Duration::from_secs(4);
const TO_LISTEN: Duration = Duration::from_secs(10);

/// How long to go on reading what nobody asked for. If it isn't read at all, the other side may never see the answer.
const TO_FINISH: Duration = Duration::from_millis(300);

/// The first line and everything that a browser says about itself.
const LONGEST_HEAD: usize = 8 * 1024;

/// Nothing that fits in a turn is longer than this in hex.
const LONGEST_BODY: usize = 2 * 57 * 1024;

/// So many turns are taken from the machine at once, so that it isn't held up.
const TURNS_AT_ONCE: usize = 200;

/// How often it looks for somebody new, and for new turns.
const PAUSE: Duration = Duration::from_millis(5);
const NEXT_LOOK: Duration = Duration::from_millis(100);

/// What to say, and the number that HTTP has for that.
struct Answer {
    status: &'static str,
    kind: &'static str,
    text: String,
}

impl Answer {
    fn good(text: String) -> Self {
        Answer { status: "200 OK", kind: "application/json", text }
    }

    fn problem(status: &'static str, problem: &str) -> Self {
        #[derive(Serialize)]
        struct Said<'a> {
            problem: &'a str,
        }
        let text = ::serde_json::to_string(&Said { problem }).expect("this is only text");
        Answer { status, kind: "application/json", text }
    }
}

const WRONG: &str = "400 Bad Request";
const MISSING: &str = "404 Not Found";
const BUSY: &str = "503 Service Unavailable";

/// All that it takes in of a question. Everything else that a browser says is thrown away unread.
struct Question {
    method: String,
    path: String,
    body: Vec<u8>,
}

/// What a client sent stopped making sense, or took too long.
enum Trouble {
    /// There is nobody to answer any more.
    Gone,
    Said(Answer),
}

/// Where the empty line is that ends the head.
fn end_of_head(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|four| four == b"\r\n\r\n")
}

/// What the head says: the method, the path, and how many bytes come after it.
fn read_head(head: &[u8]) -> Result<(String, String, usize), Trouble> {
    let wrong = || Trouble::Said(Answer::problem(WRONG, "this isn't a question that a browser would ask"));
    let head = from_utf8(head).map_err(|_| wrong())?;
    let mut lines = head.split("\r\n");
    let words: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
    let (method, path) = match words[..] {
        [method, path, version] if version.starts_with("HTTP/1.") && path.starts_with('/') => (method, path),
        _ => return Err(wrong()),
    };
    let mut len = None;
    for line in lines {
        let mut parts = line.splitn(2, ':');
        let (name, value) = (parts.next().unwrap_or("").to_ascii_lowercase(), parts.next().unwrap_or("").trim());
        // Two lengths, or a body in chunks, is how one question can be made to look like two.
        if name == "transfer-encoding" || (name == "content-length" && len.is_some()) {
            return Err(wrong());
        }
        if name == "content-length" {
            let is_plain = value.bytes().all(|byte| byte.is_ascii_digit());
            len = Some(value.parse::<usize>().ok().filter(|_| is_plain).ok_or_else(wrong)?);
        }
    }
    Ok((method.to_string(), path.to_string(), len.unwrap_or(0)))
}

/// Read a little more, but not after `end`.
fn read_more(stream: &mut TcpStream, bytes: &mut Vec<u8>, end: Instant) -> Result<(), Trouble> {
    let left = end.saturating_duration_since(Instant::now());
    if left == Duration::from_secs(0) || stream.set_read_timeout(Some(left)).is_err() {
        return Err(Trouble::Gone);
    }
    let mut buffer = [0; 4 * 1024];
    match stream.read(&mut buffer) {
        Ok(0) => Err(Trouble::Gone),
        Ok(len) => {
            bytes.extend_from_slice(&buffer[..len]);
            Ok(())
        }
        Err(ref err) if err.kind() == ErrorKind::Interrupted => Ok(()),
        Err(_) => Err(Trouble::Gone),
    }
}

fn hear(stream: &mut TcpStream) -> Result<Question, Trouble> {
    let (end, mut bytes) = (Instant::now() + TO_ASK, vec![]);
    let head = loop {
        if let Some(place) = end_of_head(&bytes) {
            break place;
        }
        if bytes.len() > LONGEST_HEAD {
            return Err(Trouble::Said(Answer::problem("431 Request Header Fields Too Large", "this question is too long")));
        }
        read_more(stream, &mut bytes, end)?;
    };
    let (method, path, len) = read_head(&bytes[..head])?;
    if len > LONGEST_BODY {
        return Err(Trouble::Said(Answer::problem("413 Payload Too Large", "this is too big to be written down")));
    }
    let mut body = bytes.split_off(head + 4);
    while body.len() < len {
        read_more(stream, &mut body, end)?;
    }
    body.truncate(len);
    Ok(Question { method, path, body })
}

/// Give the answer, unless they take too long to listen.
fn say(stream: &mut TcpStream, answer: &Answer) {
    // Any website may ask, because there is nothing in here that isn't public.
    let head = format!("HTTP/1.1 {}\r\nContent-Type: {}; charset=utf-8\r\nContent-Length: {}\r\n\
        Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST\r\nAccess-Control-Allow-Headers: Content-Type\r\n\
        X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        answer.status, answer.kind, answer.text.len());
    let all = [head.as_bytes(), answer.text.as_bytes()].concat();
    let (end, mut rest) = (Instant::now() + TO_LISTEN, &all[..]);
    while !rest.is_empty() {
        let left = end.saturating_duration_since(Instant::now());
        if left == Duration::from_secs(0) || stream.set_write_timeout(Some(left)).is_err() {
            return;
        }
        match stream.write(rest) {
            Ok(0) => return,
            Ok(len) => rest = &rest[len..],
            Err(ref err) if err.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
    let _ = stream.shutdown(Shutdown::Write);
    let (end, mut unread) = (Instant::now() + TO_FINISH, vec![]);
    while unread.len() < LONGEST_BODY && read_more(stream, &mut unread, end).is_ok() {}
}

/// Bytes in hex, in small or big letters. None if it is something else.
fn read_hex(text: &[u8]) -> Option<Vec<u8>> {
    let digit = |letter: u8| (letter as char).to_digit(16).map(|digit| digit as u8);
    if text.is_empty() || text.len() % 2 != 0 {
        return None;
    }
    text.chunks(2).map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?)).collect()
}

/// Is this something that a person signs? The rest is what machines say to each other, and it doesn't come in here.
fn is_from_a_person(event: &Event) -> bool {
    match *event {
        Event::Transaction(_) | Event::Signature { .. } => true,
        Event::HiddenDeposit(_) | Event::HiddenWithdrawal(_) | Event::RingPayment { .. } => true,
        _ => false,
    }
}

/// Whoever broke something while they held this can't be here any more, and what is in it is still whole.
fn enter<T>(lock: &Mutex<T>) -> MutexGuard<T> {
    lock.lock().unwrap_or_else(|broken| broken.into_inner())
}

struct Desk {
    shelf: Mutex<Shelf>,
    /// It has read everything that was there when it opened.
    is_ready: AtomicBool,
    guest: Guest,
    clock: Clock,
    /// How much test money somebody gets here, if anybody gives some away.
    gift: Option<u64>,
    /// The wallet for people, see `browser_page`.
    page: String,
    /// Only one at a time checks signatures.
    checking: Mutex<()>,
    /// Everybody who talks now, and since when, the one who came first in front. A number tells them apart, and it says nothing
    /// about them.
    talks: Mutex<VecDeque<(u64, Instant, TcpStream)>>,
    is_closed: AtomicBool,
}

impl Desk {
    fn answer(&self, question: &Question) -> Answer {
        // Some browsers put something behind a question mark, so that they get no old answer.
        let path = question.path.split('?').next().unwrap_or("");
        match (&question.method[..], path) {
            ("GET", "/") => Answer { status: "200 OK", kind: "text/plain", text: GUIDE.to_string() },
            ("GET", "/wallet") => Answer { status: "200 OK", kind: "text/html", text: self.page.clone() },
            ("OPTIONS", _) => Answer { status: "204 No Content", kind: "text/plain", text: String::new() },
            ("POST", "/transaction") => self.take(&question.body),
            ("POST", "/wish") => self.take_wish(&question.body),
            ("GET", _) if !self.is_ready.load(Ordering::SeqCst) => {
                Answer::problem(BUSY, "this door still reads the ledger. ask again in a moment")
            }
            ("GET", path) => match enter(&self.shelf).answer(path) {
                Ok(text) => Answer::good(text),
                Err(Problem::Missing(problem)) => Answer::problem(MISSING, &problem),
                Err(Problem::Senseless(problem)) => Answer::problem(WRONG, &problem),
            },
            _ => Answer::problem("405 Method Not Allowed", "this door only knows GET, and POST for /transaction and /wish"),
        }
    }

    /// Somebody signed something. Look at it, cheap things first, and hand it to the machine.
    fn take(&self, body: &[u8]) -> Answer {
        let event = read_hex(body).and_then(|bytes| {
            let event: Event = deserialize(&bytes).ok()?;
            // There is only one way to write it, with nothing behind it.
            Some(event).filter(|event| serialize(event).ok() == Some(bytes))
        });
        let event = match event.filter(is_from_a_person) {
            Some(event) => event,
            None => return Answer::problem(WRONG, "this isn't something signed, as bytes in hex"),
        };
        let now = self.clock.turn().unwrap_or(0);
        match self.guest.look(|machine| machine.refusal(&event, now)) {
            None => return Answer::problem(BUSY, "this machine is off"),
            Some(Some(problem)) => return Answer::problem(WRONG, problem),
            Some(None) => {}
        }
        let is_good = {
            let _one_at_a_time = enter(&self.checking);
            event.verify() && self.is_from_its_ring(&event)
        };
        if !is_good {
            return Answer::problem(WRONG, "the signature or a proof in this doesn't fit");
        }
        #[derive(Serialize)]
        struct Taken {
            id: String,
            says: &'static str,
        }
        let id = event.seal().iter().map(|byte| format!("{:02x}", byte)).collect();
        if !self.guest.hand_in(event) {
            return Answer::problem(BUSY, "too much comes in right now. send it again in a moment");
        }
        let taken = Taken { id, says: "it is on its way. it counts when it is settled" };
        Answer::good(::serde_json::to_string(&taken).expect("this is only text"))
    }

    /// Was one of the coins that a private payment names really used? That can only be checked with the ledger. The machine
    /// isn't held up by it, because it only looks up the coins.
    fn is_from_its_ring(&self, event: &Event) -> bool {
        match *event {
            Event::RingPayment { ref payment, ref last_id } => {
                let members = self.guest.look(|machine| machine.ring_members(payment)).and_then(|members| members);
                members.map_or(false, |members| payment.verify_rings(&members, last_id))
            }
            _ => true,
        }
    }

    /// Somebody wants test money. Nothing in here says who, and this doesn't look at where it came from.
    fn take_wish(&self, body: &[u8]) -> Answer {
        let gift = match self.gift {
            Some(gift) => gift,
            None => return Answer::problem(MISSING, "nobody gives away test money in this network"),
        };
        let wish = read_hex(body).and_then(|bytes| {
            let wish: Wish = deserialize(&bytes).ok()?;
            Some(wish).filter(|wish| serialize(wish).ok() == Some(bytes))
        });
        let wish = match wish {
            Some(wish) => wish,
            None => return Answer::problem(WRONG, "this isn't a wish, as bytes in hex"),
        };
        let now = self.clock.turn().unwrap_or(0);
        match self.guest.look(|machine| machine.refusal_of_wish(&wish, gift, now)) {
            None => return Answer::problem(BUSY, "this machine is off"),
            Some(Some(problem)) => return Answer::problem(WRONG, problem),
            Some(None) => {}
        }
        if !self.guest.hand_in_wish(wish) {
            return Answer::problem(BUSY, "too much comes in right now. send it again in a moment");
        }
        #[derive(Serialize)]
        struct Heard {
            says: &'static str,
        }
        let heard = Heard { says: "it is on its way. whoever worked most gets something next" };
        Answer::good(::serde_json::to_string(&heard).expect("this is only text"))
    }

    /// Read what is settled, for as long as the machine is on.
    fn follow(&self) {
        while !self.is_closed.load(Ordering::SeqCst) {
            let known = enter(&self.shelf).turns();
            let news = self.guest.look(|machine| {
                (machine.settled_after(known, TURNS_AT_ONCE).map(<[_]>::to_vec), machine.sure())
            });
            let (entries, sure) = match news {
                Some(news) => news,
                None => break,
            };
            let count = entries.as_ref().map(Vec::len);
            for entry in entries.unwrap_or_default() {
                // The machine checked it before, so this never happens. If it does, saying nothing is better than saying it wrong.
                if !enter(&self.shelf).read(&entry) {
                    return self.is_closed.store(true, Ordering::SeqCst);
                }
            }
            sure.into_iter().for_each(|sure| enter(&self.shelf).trust(sure));
            // None may only mean that it doesn't have the newest turns yet.
            if count.map_or(false, |count| count < TURNS_AT_ONCE) {
                self.is_ready.store(true, Ordering::SeqCst);
                sleep(NEXT_LOOK);
            } else if count.is_none() {
                sleep(NEXT_LOOK);
            }
        }
        self.is_closed.store(true, Ordering::SeqCst);
    }

    /// Is there room for one more? If not, whoever came first has to go, once they had their moment.
    fn has_room(&self) -> bool {
        let mut talks = enter(&self.talks);
        let is_full = talks.len() >= MOST_AT_ONCE;
        if is_full && talks.front().map_or(false, |(_, since, _)| since.elapsed() > MOMENT) {
            if let Some((_, _, oldest)) = talks.pop_front() {
                let _ = oldest.shutdown(Shutdown::Both);
                return true;
            }
        }
        !is_full
    }

    fn talk(&self, stream: &mut TcpStream) {
        let answer = match hear(stream) {
            Ok(question) => self.answer(&question),
            Err(Trouble::Said(answer)) => answer,
            Err(Trouble::Gone) => return,
        };
        say(stream, &answer);
    }

    fn receive(self: &Arc<Self>, listener: &TcpListener) {
        let mut number = 0;
        while !self.is_closed.load(Ordering::SeqCst) {
            // Those who wait outside aren't lost. The system holds the line for them.
            if !self.has_room() {
                sleep(PAUSE);
                continue;
            }
            // This is the only place that hears an address, and it drops it right here.
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(_) => {
                    sleep(PAUSE);
                    continue;
                }
            };
            number += 1;
            // On some systems it doesn't wait, because the listener doesn't.
            let own = match stream.set_nonblocking(false).and_then(|_| stream.try_clone()) {
                Ok(own) => own,
                Err(_) => continue,
            };
            enter(&self.talks).push_back((number, Instant::now(), own));
            let desk = self.clone();
            let talk = Builder::new().name("door".to_string()).spawn(move || {
                let leave = Leave { desk: &desk, number };
                desk.talk(&mut stream);
                drop(leave);
            });
            if talk.is_err() {
                enter(&self.talks).retain(|(other, _, _)| *other != number);
            }
        }
    }
}

/// Gives up a seat, also if something broke.
struct Leave<'a> {
    desk: &'a Desk,
    number: u64,
}

impl<'a> Drop for Leave<'a> {
    fn drop(&mut self) {
        enter(&self.desk.talks).retain(|(number, _, _)| *number != self.number);
    }
}

/// Open until it is dropped, or until the machine stops.
pub struct Door {
    address: SocketAddr,
    desk: Arc<Desk>,
    threads: Vec<JoinHandle<()>>,
}

impl Door {
    /// `address` is where websites can reach it, and it is for TCP. `own` is the key of the machine.
    pub fn open(address: SocketAddr, guest: Guest, invitation: Invitation, own: PublicKey) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        // So it can look now and then whether it should close.
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let (clock, gift) = (invitation.clock(), invitation.gift);
        let page = browser_page::page(&spelled::network(&invitation.name()), None);
        let shelf = Shelf::new(invitation, own);
        let shelf = shelf.ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "the opening of this network isn't valid"))?;
        let desk = Arc::new(Desk {
            shelf: Mutex::new(shelf),
            is_ready: AtomicBool::new(false),
            guest,
            clock,
            gift,
            page,
            checking: Mutex::new(()),
            talks: Mutex::default(),
            is_closed: AtomicBool::new(false),
        });
        let (reader, host) = (desk.clone(), desk.clone());
        let threads = vec![
            Builder::new().spawn(move || reader.follow())?,
            Builder::new().spawn(move || host.receive(&listener))?,
        ];
        Ok(Door { address, desk, threads })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// False if the machine is off, or something broke in here. The machine doesn't mind.
    pub fn is_open(&self) -> bool {
        !self.desk.is_closed.load(Ordering::SeqCst) && self.threads.iter().all(|thread| !thread.is_finished())
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.desk.is_closed.store(true, Ordering::SeqCst);
        self.threads.drain(..).for_each(|thread| drop(thread.join()));
    }
}
