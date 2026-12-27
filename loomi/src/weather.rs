//! The `weather` crate makes the lines between machines good or bad while they run, to see how they do. It is in
//! a file that all of them read again and again. So machines that are programs of their own can have the same
//! storm at the same time. Nothing but a test uses this. The program `machine` has no way to switch it on.
//!
//! It is only between machines. A wallet is on the same computer as its machine, and nothing gets lost there.

use road::{Line, Sky};
use serde_json;
use settled::with_end;
use std::fs::{read, rename, write};
use std::io::Result;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How often to look at the file.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Default)]
pub struct Weather {
    /// It is only between these.
    pub machines: Vec<SocketAddr>,
    /// How many milliseconds everything takes, and how many more it can be by chance.
    pub delay: u64,
    pub shuffle: u64,
    /// How many of 1,000 parts get lost.
    pub lost: u64,
    /// The ones that hear nothing from all others, only from each other.
    pub cut_off: Vec<SocketAddr>,
}

impl Weather {
    /// Whoever reads at the same time gets the old one or the new one, and never a part.
    pub fn write(&self, path: &Path) -> Result<()> {
        let new = with_end(path, ".new");
        write(&new, serde_json::to_vec(self)?)?;
        rename(&new, path)
    }

    pub fn read(path: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&read(path)?)?)
    }

    fn between(&self, one: &SocketAddr, other: &SocketAddr) -> Option<Line> {
        let is_far = self.machines.contains(one) && self.machines.contains(other);
        if is_far && self.cut_off.contains(one) != self.cut_off.contains(other) {
            return None;
        }
        let (delay, shuffle, lost) = if is_far { (self.delay, self.shuffle, self.lost) } else { (0, 0, 0) };
        Some(Line {
            delay: Duration::from_millis(delay),
            shuffle: Duration::from_millis(shuffle),
            lost,
            is_narrow: false,
        })
    }
}

/// The weather as it is in this file now.
pub struct Outside {
    path: PathBuf,
    last: Mutex<(Instant, Weather)>,
}

impl Outside {
    pub fn new(path: &Path) -> Result<Self> {
        let last = Mutex::new((Instant::now(), Weather::read(path)?));
        Ok(Outside { path: path.to_path_buf(), last })
    }
}

impl Sky for Outside {
    fn between(&self, one: &SocketAddr, other: &SocketAddr) -> Option<Line> {
        let mut last = self.last.lock().unwrap();
        if last.0.elapsed() >= LOOK_AGAIN {
            last.0 = Instant::now();
            // If it can't be read, it stays as it was.
            Weather::read(&self.path).into_iter().for_each(|weather| last.1 = weather);
        }
        last.1.between(one, other)
    }
}
