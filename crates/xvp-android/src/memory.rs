//! How much media the players of an app hold.
//!
//! They share the memory of the device with each other and with everybody else. Android tells
//! no app any more that memory is short while it is in front, and ends those that take too
//! much. So no player takes more than its share from the start.

use std::sync::{
    LazyLock,
    atomic::{AtomicU64, Ordering::Relaxed},
};
use xvp_core::memory::Memory;

const MIB: u64 = 1024 * 1024;
/// All players of an app together take one part of the memory of the device out of so many,
const PARTS: u64 = 32;
/// and no less than this, which playback needs, or more than this, which it gains nothing by.
const LEAST: u64 = 32 * MIB;
const MOST: u64 = 160 * MIB;
/// Enough to begin at once. That is for what nobody has started yet and maybe nobody will: the
/// next item of a queue, or a video further down in a list.
const READY: u64 = 8 * MIB;

/// How many players have started something.
#[cfg(not(test))]
fn started() -> &'static AtomicU64 {
    static STARTED: AtomicU64 = AtomicU64::new(0);
    &STARTED
}

/// The same for the tests. Each of them is an app of its own.
#[cfg(test)]
fn started() -> &'static AtomicU64 {
    thread_local!(static STARTED: &'static AtomicU64 = Box::leak(Box::default()));
    STARTED.with(|started| *started)
}

/// A player has started something, as long as it keeps this.
pub struct Seat(());

impl Seat {
    /// One more.
    pub fn new() -> Self {
        started().fetch_add(1, Relaxed);
        Self(())
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        started().fetch_sub(1, Relaxed);
    }
}

/// What a player may hold now. That changes when others come and go.
pub fn share(seat: Option<&Seat>) -> Memory {
    Memory::new(seat.map_or(READY, |_| part(device(), started().load(Relaxed))))
}

/// How much memory the device has.
fn device() -> u64 {
    static ALL: LazyLock<u64> = LazyLock::new(|| {
        // The host of the tests has as much as a usual phone.
        #[cfg(not(target_os = "android"))]
        let device = 4096 * MIB;
        #[cfg(target_os = "android")]
        let device = crate::ndk::memory();
        device
    });
    *ALL
}

/// What each of so many players gets on a device with this much memory.
fn part(device: u64, players: u64) -> u64 {
    let all = (device / PARTS).clamp(LEAST, MOST);
    (all / players.max(1)).max(READY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_gets_its_part_of_the_memory() {
        const GIB: u64 = 1024 * MIB;
        assert_eq!(part(2 * GIB, 1), 64 * MIB);
        assert_eq!(part(4 * GIB, 1), 128 * MIB);
        // A small device has to play as well, and nobody needs more than this.
        assert_eq!(part(0, 1), 32 * MIB);
        assert_eq!(part(GIB, 1), 32 * MIB);
        assert_eq!(part(16 * GIB, 1), 160 * MIB);
        // Several of them share it, down to what one needs to begin.
        assert_eq!(part(4 * GIB, 4), 32 * MIB);
        assert_eq!(part(4 * GIB, 100), READY);
        assert_eq!(part(4 * GIB, 0), 128 * MIB);
    }

    #[test]
    fn what_nobody_has_started_takes_little() {
        let among = |players| Memory::new(part(device(), players));
        assert_eq!(share(None), Memory::new(READY));
        let seat = Seat::new();
        assert_eq!(share(Some(&seat)), among(1));
        let other = Seat::new();
        assert_eq!(share(Some(&seat)), among(2));
        drop(other);
        assert_eq!(share(Some(&seat)), among(1));
        assert_eq!(share(None), Memory::new(READY));
    }
}
