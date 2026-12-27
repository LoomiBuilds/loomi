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
//! travel in one part. If one part is lost, so is the packet. So long ones get lost much more often.

use crowd::random_below;
use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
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
