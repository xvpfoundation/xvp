//! What nobody sees of a film, because it is only there for the pictures after it.
//!
//! After a seek, a decoder has to begin with a key picture that can lie seconds before the
//! right one. Newer devices can be told which pictures are only for that, and then nothing
//! comes out for them that somebody has to give back. But a decoder that gets this wrong can
//! lose the first picture that is to be seen.

use std::{sync::Mutex, time::Duration};
use xvp_native::render::Instant;

/// Some devices change the times a little.
const NEAR: i64 = 2_000;
/// Whoever has nothing to give for so long, although there is enough to do it with, has lost
/// a picture. The renderer would take it for broken a second later.
const PATIENCE: Duration = Duration::from_secs(2);
/// So many packets that are seen are enough for any decoder. The renderer has the same number.
const HUNGER: u32 = 40;
/// The renderer looks at a decoder at least this often. If it does not, the system had stopped
/// the app, and nobody was slow in that time.
const BEAT: Duration = Duration::from_secs(1);

/// The decoders that did, by their name. The app has to start again before they get another
/// chance.
static LOSERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Whether to tell a decoder which pictures nobody sees.
pub fn is_trusted(name: &str, level: i32) -> bool {
    level >= 34 && !crate::bell::lock(&LOSERS).iter().any(|loser| loser == name)
}

/// Do not trust this one any more.
pub fn distrust(name: &str) {
    crate::bell::lock(&LOSERS).push(name.to_owned());
}

/// See the [module](self). There is one for each decoder that is told.
#[derive(Default)]
pub struct Veil {
    /// Whether it got something that nobody sees, and gave nothing since then.
    is_down: bool,
    /// The first picture that has to come out after that.
    first: Option<i64>,
    /// How many packets it got from there on.
    eaten: u32,
    /// Whether it has no room for the next packet.
    is_full: bool,
    /// For how long it could have given something, and when somebody looked at it last.
    waited: Duration,
    looked: Option<Instant>,
}

impl Veil {
    /// The decoder gets a packet with this time. True if it has to hide what comes out of it.
    pub fn feed(&mut self, key: i64, is_shown: bool) -> bool {
        if !is_shown {
            self.is_down = true;
        } else if self.is_down {
            self.first = Some(self.first.map_or(key, |first| first.min(key)));
            self.eaten += 1;
        }
        (self.is_full, self.waited, self.looked) = (false, Duration::ZERO, None);
        !is_shown
    }

    /// There is a next packet, and this tells whether the decoder has room for it.
    pub fn offer(&mut self, has_room: bool) {
        self.is_full = !has_room;
    }

    /// A picture with this time came out. False if there should have been another one first.
    pub fn lift(&mut self, key: i64) -> bool {
        let Some(first) = self.first.filter(|first| key > first - NEAR) else {
            // It does not listen, or it had this one before.
            return true;
        };
        self.forget();
        key < first + NEAR
    }

    /// Nothing came out. Whether it has lost a picture. One that still needs more packets has
    /// not, however long the server takes for them.
    pub fn is_stuck(&mut self, now: Instant) -> bool {
        if self.first.is_none() || !self.is_full && self.eaten < HUNGER {
            return false;
        }
        let last = self.looked.replace(now).unwrap_or(now);
        let passed = Duration::from_nanos(now.since(last).max(0).cast_unsigned());
        self.waited += passed.min(BEAT);
        self.waited > PATIENCE
    }

    /// Everything came out. Whether something was missing.
    pub fn owes(&self) -> bool {
        self.first.is_some()
    }

    /// The decoder had to forget everything.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Instant = Instant::from_nanos(1_000_000_000);

    /// Two pictures that nobody sees, and three that are seen, in the order of a codec.
    fn fed() -> Veil {
        let mut veil = Veil::default();
        for (key, is_shown) in [(0, false), (40_000, false), (160_000, true)] {
            assert_eq!(veil.feed(key, is_shown), !is_shown);
        }
        veil.feed(80_000, true);
        veil.feed(120_000, true);
        veil
    }

    /// Look at it for some seconds, as often as the renderer does.
    fn is_stuck(veil: &mut Veil, seconds: i64) -> bool {
        (0..=seconds).any(|at| veil.is_stuck(START.shifted(at * 1_000_000_000)))
    }

    #[test]
    fn the_first_picture_that_is_seen_has_to_come_out_first() {
        assert!(fed().lift(80_000));
        assert!(fed().lift(80_001));
        assert!(!fed().lift(120_000));
        // Whatever comes after that is not its business.
        let mut veil = fed();
        assert!(veil.lift(80_000) && veil.lift(160_000));
        // This one does not listen.
        let mut veil = fed();
        assert!(veil.lift(0) && veil.lift(40_000) && !veil.lift(120_000));
    }

    #[test]
    fn a_decoder_that_waits_for_the_server_has_lost_nothing() {
        let mut veil = fed();
        assert!(!is_stuck(&mut veil, 60));
        veil.offer(true);
        assert!(!is_stuck(&mut veil, 60));
        // Each packet that it takes gives it more time.
        for key in 5..100 {
            veil.offer(false);
            assert!(!is_stuck(&mut veil, 2));
            veil.feed(key * 40_000, false);
        }
    }

    #[test]
    fn a_decoder_with_enough_packets_has_to_give_something() {
        let mut full = fed();
        full.offer(false);
        assert!(!is_stuck(&mut full, 2) && is_stuck(&mut full, 3));
        let mut fat = fed();
        for key in 5..42 {
            fat.feed(key * 40_000, true);
        }
        assert!(!is_stuck(&mut fat, 2) && is_stuck(&mut fat, 3));
        // The app was stopped for a minute.
        let mut veil = fed();
        veil.offer(false);
        assert!(!veil.is_stuck(START) && !veil.is_stuck(START + Duration::from_secs(60)));
    }

    #[test]
    fn a_decoder_owes_something_only_after_a_run_up() {
        assert!(fed().owes());
        let mut veil = fed();
        veil.forget();
        veil.feed(200_000, true);
        veil.offer(false);
        assert!(!veil.owes() && !is_stuck(&mut veil, 60));
        let mut veil = fed();
        veil.lift(80_000);
        veil.offer(false);
        assert!(!veil.owes() && !is_stuck(&mut veil, 60));
    }

    #[test]
    fn whoever_loses_a_picture_is_not_told_again() {
        assert!(is_trusted("a decoder", 34) && !is_trusted("a decoder", 33));
        distrust("a decoder");
        assert!(!is_trusted("a decoder", 34) && is_trusted("another decoder", 34));
    }
}
