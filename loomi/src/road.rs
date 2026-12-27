//! The `road` crate is what packets travel on. Usually that is the socket of this computer.
//!
//! `Router` is a made-up one, to try how a machine does at home without leaving this computer. A home
//! router has one address for everything behind it. It lets a packet out from anyone, remembers where it
//! went, and only lets something in that comes back from there. So nobody can call a machine behind it
//! first. RFC 4787 describes how routers do that, and says that they should give a machine the same
//! door for everyone it talks to. Some don't, and make a new one for each. This can be either kind.
//!
//! The packets really go out through sockets of their own. Only the router itself is imitated, so
//! this doesn't show what else a real one may do.
//!
//! `BadLine` is a line that is slow, mixes up the order and loses things. It can go in front of a
//! router too. A packet can be up to 64 kilobytes long, but on the internet hardly more than 1,500 bytes
//! travel in one part. If one part is lost, so is the packet. So long ones get lost much more often, and
//! many routers throw them all away (RFC 8900).

//!
//! `Rented` is for a real computer that others reach at an address which it doesn't have itself. Most rented
//! servers are like that: whatever is in front of them has that address, and passes on what comes in.

use crowd::random_below;
use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// Something that carries packets. Any of them can get lost.
pub trait Road: Send + Sync {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize>;

    /// Wait a short time for the next one. An error is nearly always that there was none.
    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)>;

    /// Did a packet come in that nobody read yet?
    fn has_more(&self) -> bool;

    /// Where this side thinks that it is.
    fn local_addr(&self) -> io::Result<SocketAddr>;
}

/// How long `recv_from` waits is up to whoever made the socket.
impl Road for UdpSocket {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        UdpSocket::send_to(self, packet, to)
    }

    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        UdpSocket::recv_from(self, buffer)
    }

    fn has_more(&self) -> bool {
        has_more(self)
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        UdpSocket::local_addr(self)
    }
}

/// The way out of a computer that others know by another address.
///
/// Machines and wallets on the same computer know each other by that address too. Often nothing that they send
/// there comes back in. So it also goes the way that stays inside, and what comes in from there looks as if it
/// came from the address that everyone knows. Nobody else hears of the inside one, because it would be of no
/// use to them.
pub struct Rented {
    socket: UdpSocket,
    outside: IpAddr,
    /// The ports at which somebody on this computer said something. What is for those only goes inside.
    near: Mutex<HashSet<u16>>,
}

impl Rented {
    /// Is this an address that the computer doesn't have?
    pub fn is_needed(address: &IpAddr) -> bool {
        let tried = UdpSocket::bind((*address, 0));
        tried.err().map_or(false, |err| err.kind() == io::ErrorKind::AddrNotAvailable)
    }

    /// Listen at this port on every address that the computer has. With port zero it is any that is free.
    pub fn bind(outside: SocketAddr) -> io::Result<UdpSocket> {
        let every: IpAddr =
            if outside.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
        UdpSocket::bind((every, outside.port()))
    }

    /// `outside` is what others call this computer, and the socket is from `bind`.
    pub fn new(socket: UdpSocket, outside: IpAddr) -> Self {
        Rented { socket, outside, near: Mutex::new(HashSet::new()) }
    }

    fn inside(&self) -> IpAddr {
        if self.outside.is_ipv4() { Ipv4Addr::LOCALHOST.into() } else { Ipv6Addr::LOCALHOST.into() }
    }
}

impl Road for Rented {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        if to.ip() != self.outside {
            return self.socket.send_to(packet, to);
        }
        let inside = self.socket.send_to(packet, (self.inside(), to.port()));
        if self.near.lock().unwrap().contains(&to.port()) {
            return inside;
        }
        // It may be another computer behind the same address.
        self.socket.send_to(packet, to).or(inside)
    }

    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let (len, from) = self.socket.recv_from(buffer)?;
        if from.ip() != self.inside() {
            return Ok((len, from));
        }
        self.near.lock().unwrap().insert(from.port());
        Ok((len, SocketAddr::new(self.outside, from.port())))
    }

    fn has_more(&self) -> bool {
        has_more(&self.socket)
    }

    /// The one that everyone knows.
    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(SocketAddr::new(self.outside, self.socket.local_addr()?.port()))
    }
}

fn has_more(socket: &UdpSocket) -> bool {
    if socket.set_nonblocking(true).is_err() {
        return false;
    }
    let is_there = socket.peek(&mut [0; 64 * 1024]).is_ok();
    socket.set_nonblocking(false).expect("it could be switched on");
    is_there
}

/// A door is forgotten if nothing went out through it for this long. Real ones wait for 30 seconds at least.
const FORGET: Duration = Duration::from_secs(30);

const PAUSE: Duration = Duration::from_millis(1);
const PAUSES: usize = 10;

/// One address that the router has on the outside.
struct Door {
    socket: UdpSocket,
    /// The only one it is for, in a router that makes a new one for each.
    only: Option<SocketAddr>,
    /// When something last went to these.
    called: HashMap<SocketAddr, Instant>,
}

/// The road of one machine that is behind a home router.
pub struct Router {
    inside: SocketAddr,
    is_strict: bool,
    doors: Mutex<Vec<Door>>,
    refused: Mutex<usize>,
}

impl Router {
    /// `inside` is the address that the machine has at home. Nobody outside can use it, so it can be made
    /// up. A router that `is_strict` makes a new door for each address that the machine talks to.
    pub fn new(inside: SocketAddr, is_strict: bool) -> Self {
        Router { inside, is_strict, doors: Mutex::default(), refused: Mutex::default() }
    }

    /// Where others see this machine.
    pub fn outside(&self) -> Vec<SocketAddr> {
        let doors = self.doors.lock().unwrap();
        doors.iter().filter_map(|door| door.socket.local_addr().ok()).collect()
    }

    /// Switch it off and on again. It has forgotten every door, and gets another address.
    pub fn restart(&self) {
        self.doors.lock().unwrap().clear();
    }

    /// How many packets it didn't let in.
    pub fn refused(&self) -> usize {
        *self.refused.lock().unwrap()
    }

    /// The next packet that may come in, if there is one already.
    fn let_in(&self, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
        for door in self.doors.lock().unwrap().iter() {
            while let Ok((len, from)) = door.socket.recv_from(buffer) {
                if door.called.get(&from).map_or(false, |called| called.elapsed() < FORGET) {
                    return Some((len, from));
                }
                *self.refused.lock().unwrap() += 1;
            }
        }
        None
    }
}

impl Road for Router {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        let only = if self.is_strict { Some(to) } else { None };
        let mut doors = self.doors.lock().unwrap();
        let known = doors.iter().position(|door| door.only == only);
        let index = match known {
            Some(index) => index,
            None => {
                let socket = UdpSocket::bind("127.0.0.1:0")?;
                socket.set_nonblocking(true)?;
                doors.push(Door { socket, only, called: HashMap::new() });
                doors.len() - 1
            }
        };
        let door = &mut doors[index];
        door.called.insert(to, Instant::now());
        door.socket.send_to(packet, to)
    }

    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        for _ in 0..PAUSES {
            if let Some(received) = self.let_in(buffer) {
                return Ok(received);
            }
            sleep(PAUSE);
        }
        Err(io::Error::new(io::ErrorKind::WouldBlock, "nothing came in"))
    }

    fn has_more(&self) -> bool {
        let doors = self.doors.lock().unwrap();
        doors.iter().any(|door| door.socket.peek(&mut [0; 64 * 1024]).is_ok())
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.inside)
    }
}

/// This much of a packet travels in one part.
pub const PART_BYTES: usize = 1_472;

type Late = Vec<(Instant, Vec<u8>, SocketAddr)>;

/// What is on its way right now, in one direction.
#[derive(Default)]
struct Travelling {
    late: Mutex<Late>,
    /// How many packets there were, and how many of them got lost.
    all: AtomicUsize,
    lost: AtomicUsize,
}

impl Travelling {
    fn add(&self, packet: &[u8], other: SocketAddr, line: Option<Line>) {
        let parts = packet.len().max(1).div_ceil(PART_BYTES);
        self.all.fetch_add(1, Ordering::Relaxed);
        let line = match line {
            Some(line) => line,
            None => {
                self.lost.fetch_add(1, Ordering::Relaxed);
                return;
            }
        };
        if (line.is_narrow && parts > 1) || (0..parts).any(|_| random_below(1_000) < line.lost) {
            self.lost.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let more = random_below(line.shuffle.as_millis() as u64 + 1);
        let due = Instant::now() + line.delay + Duration::from_millis(more);
        self.late.lock().unwrap().push((due, packet.to_vec(), other));
    }

    /// The first one that is there by now.
    fn take(&self) -> Option<(Vec<u8>, SocketAddr)> {
        let mut late = self.late.lock().unwrap();
        let first = (0..late.len()).min_by_key(|i| late[*i].0)?;
        if late[first].0 > Instant::now() {
            return None;
        }
        let (_, packet, other) = late.swap_remove(first);
        Some((packet, other))
    }

    fn has_more(&self) -> bool {
        let now = Instant::now();
        self.late.lock().unwrap().iter().any(|(due, _, _)| *due <= now)
    }
}

/// How bad a line is.
#[derive(Debug, Clone, Copy)]
pub struct Line {
    /// How long everything takes, each way.
    pub delay: Duration,
    /// Up to this much more, by chance. So what was sent later can come first.
    pub shuffle: Duration,
    /// How many of 1,000 parts get lost.
    pub lost: u64,
    /// Does everything get lost that doesn't fit into one part?
    pub is_narrow: bool,
}

/// Says how good the way between two addresses is at this moment.
pub trait Sky: Send + Sync {
    /// None if nothing gets through at all.
    fn between(&self, one: &SocketAddr, other: &SocketAddr) -> Option<Line>;
}

/// The same line to everybody, all the time.
impl Sky for Line {
    fn between(&self, _: &SocketAddr, _: &SocketAddr) -> Option<Line> {
        Some(*self)
    }
}

/// A road that is as bad as this `Line`, in both directions.
pub struct BadLine {
    here: SocketAddr,
    sky: Arc<dyn Sky>,
    road: Arc<dyn Road>,
    going: Arc<Travelling>,
    coming: Arc<Travelling>,
}

impl BadLine {
    /// `road` is the way from the end of this line on. It shouldn't wait for long when nothing comes in.
    pub fn new(road: Arc<dyn Road>, line: Line) -> Self {
        Self::under(road, Arc::new(line)).expect("the road is there")
    }

    /// The same, but how bad it is can change, and be different for each address.
    pub fn under(road: Arc<dyn Road>, sky: Arc<dyn Sky>) -> io::Result<Self> {
        let here = road.local_addr()?;
        let (going, coming) = (Arc::new(Travelling::default()), Arc::new(Travelling::default()));
        // This ends when nobody has the line any more.
        let (out, back, end) = (going.clone(), Arc::downgrade(&coming), road.clone());
        let above = sky.clone();
        spawn(move || {
            let mut buffer = vec![0; 64 * 1024];
            while let Some(back) = back.upgrade() {
                while let Some((packet, to)) = out.take() {
                    let _ = end.send_to(&packet, to);
                }
                match end.recv_from(&mut buffer) {
                    Ok((len, from)) => back.add(&buffer[..len], from, above.between(&here, &from)),
                    Err(_) => sleep(PAUSE),
                }
            }
        });
        Ok(BadLine { here, sky, road, going, coming })
    }

    /// How many packets it was given, and how many of those it lost, in both directions.
    pub fn count(&self) -> (usize, usize) {
        let both = [&self.going, &self.coming];
        let sum = |count: fn(&Travelling) -> &AtomicUsize| {
            both.iter().map(|way| count(way).load(Ordering::Relaxed)).sum()
        };
        (sum(|way| &way.all), sum(|way| &way.lost))
    }
}

impl Road for BadLine {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> io::Result<usize> {
        self.going.add(packet, to, self.sky.between(&self.here, &to));
        Ok(packet.len())
    }

    fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        for _ in 0..PAUSES {
            if let Some((packet, from)) = self.coming.take() {
                let len = packet.len().min(buffer.len());
                buffer[..len].copy_from_slice(&packet[..len]);
                return Ok((len, from));
            }
            sleep(PAUSE);
        }
        Err(io::Error::new(io::ErrorKind::WouldBlock, "nothing came in"))
    }

    fn has_more(&self) -> bool {
        self.coming.has_more()
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.road.local_addr()
    }
}
