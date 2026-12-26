//! How much media a player holds, on a device that has to share its memory.
//!
//! What it costs depends on the bits per second, so a limit in seconds is not enough: the
//! same half a minute takes 10 MB of one film and 400 MB of another one.

use crate::time::Time;

/// The most bytes of media in a player, ahead of the position and behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory(u64);

impl Memory {
    /// So many bytes. Playback comes first, so a player can take a little more.
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// What may lie ahead of the position. That is more than behind it, because a viewer
    /// rather goes on than back.
    pub const fn ahead(self) -> u64 {
        self.0 - self.behind()
    }

    /// What may stay behind it.
    pub const fn behind(self) -> u64 {
        self.0 / 4
    }

    /// How much media that is, ahead of the position and behind it, if it has this many bits
    /// per second. If nobody knows them, there is no limit.
    pub fn lasts(self, bandwidth: u64) -> (Time, Time) {
        let time = |bytes| lasts(bytes, bandwidth).unwrap_or(Time::MAX);
        (time(self.ahead()), time(self.behind()))
    }
}

/// How long so many bytes last, if anybody can say that.
fn lasts(bytes: u64, bandwidth: u64) -> Option<Time> {
    let bits = bytes as f64 * 8.;
    Time::from_seconds(bits / bandwidth as f64).filter(|_| bandwidth > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn a_viewer_goes_on_more_often_than_back() {
        let memory = Memory::new(64 * MIB);
        assert_eq!((memory.ahead(), memory.behind()), (48 * MIB, 16 * MIB));
        assert_eq!(memory.ahead() + memory.behind(), 64 * MIB);
        let nothing = Memory::new(0);
        assert_eq!((nothing.ahead(), nothing.behind()), (0, 0));
    }

    #[test]
    fn what_costs_more_lasts_less() {
        let seconds = |megabits: u64| {
            let (ahead, behind) = Memory::new(64 * MIB).lasts(megabits * 1_000_000);
            (ahead.as_seconds().round(), behind.as_seconds().round())
        };
        assert_eq!(seconds(8), (50., 17.));
        assert_eq!(seconds(25), (16., 5.));
        // Nobody knows what this costs.
        let endless = (Time::MAX, Time::MAX);
        assert_eq!(Memory::new(64 * MIB).lasts(0), endless);
        assert_eq!(Memory::new(u64::MAX).lasts(1), endless);
        assert_eq!(Memory::new(0).lasts(u64::MAX), (Time::ZERO, Time::ZERO));
    }
}
