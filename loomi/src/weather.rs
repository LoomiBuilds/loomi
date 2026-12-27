//! The `weather` crate is how bad the line of one machine is, and from when to when it can't hear some of the
//! others. It is only there to try a real machine on a network where things go wrong. If there is a file called
//! `weather` in the folder of a machine, see `home`, everything that it says and hears goes through that.
//! Nobody else can switch it on, because it takes somebody who can write in that folder.
//!
//! All times are turns of the network, so all machines agree on when a cut begins, also one that was started
//! again in the middle of it. This is a `BadLine`, and not the internet. What gets lost comes from `dice`.

use dice::Dice;
use node::Clock;
use road::{BadLine, Line, Road};
use serde_json;
use std::fs::read;
use std::io::{Error, ErrorKind, Result};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Nothing gets through between this machine and these, from the turn `from` up to the one before `to`.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Cut {
    pub from: u64,
    pub to: u64,
    pub others: Vec<SocketAddr>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct Weather {
    /// What the dice begin with, and what they are called.
    pub number: u64,
    pub name: String,
    /// In milliseconds, each way. The second is how much more it can be, by chance.
    pub delay: u64,
    pub shuffle: u64,
    /// How many of 1,000 parts get lost.
    pub lost: u64,
    pub cuts: Vec<Cut>,
}

impl Weather {
    /// None if there is no such file, as nearly always.
    pub fn read(path: &Path) -> Result<Option<Self>> {
        let text = match read(path) {
            Err(ref err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        let problem = "the file called weather in this folder can't be read";
        serde_json::from_slice(&text).map(Some).map_err(|_| Error::new(ErrorKind::InvalidData, problem))
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }

    /// The same road, but in this weather. It shouldn't wait for long when nothing comes in.
    pub fn over(&self, road: Arc<dyn Road>, clock: Clock) -> Arc<dyn Road> {
        let line = Line {
            delay: Duration::from_millis(self.delay),
            shuffle: Duration::from_millis(self.shuffle),
            lost: self.lost,
            is_narrow: false,
        };
        let line = BadLine::with_dice(road, line, Dice::new(self.number, &self.name));
        Arc::new(Torn { road: line, cuts: self.cuts.clone(), clock })
    }
}

/// A road to some places that is cut from time to time.
struct Torn {
    road: BadLine,
    cuts: Vec<Cut>,
    clock: Clock,
}

impl Torn {
    fn is_cut(&self, other: &SocketAddr) -> bool {
        let turn = self.clock.turn().unwrap_or(0);
        self.cuts.iter().any(|cut| cut.from <= turn && turn < cut.to && cut.others.contains(other))
    }
}

impl Road for Torn {
    fn send_to(&self, packet: &[u8], to: SocketAddr) -> Result<usize> {
        // Nobody says so when a packet is lost, so this doesn't either.
        if self.is_cut(&to) { Ok(packet.len()) } else { self.road.send_to(packet, to) }
    }

    fn recv_from(&self, buffer: &mut [u8]) -> Result<(usize, SocketAddr)> {
        let (len, from) = self.road.recv_from(buffer)?;
        if self.is_cut(&from) {
            return Err(Error::new(ErrorKind::WouldBlock, "it was lost on the way"));
        }
        Ok((len, from))
    }

    fn has_more(&self) -> bool {
        self.road.has_more()
    }

    fn local_addr(&self) -> Result<SocketAddr> {
        self.road.local_addr()
    }
}
