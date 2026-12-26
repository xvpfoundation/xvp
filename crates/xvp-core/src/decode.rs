//! Decisions for a demuxer and decoder loop reading untrusted media.
//!
//! The host's codec glue reports what happened to each packet and frame.
//! This module decides whether to continue, how far to scan a broadcast for
//! its picture format and when a joined broadcast may start. No function
//! here reads media or allocates.

use std::time::Duration;

/// Consecutive damaged packets or frames skipped before the source counts as
/// undecodable. At 60 pictures per second this spans about eight seconds.
pub const DAMAGE_LIMIT: u32 = 512;

/// Counts damage in one demuxer and decoder loop.
///
/// Recordings and broadcasts carry damaged packets. A player skips them and
/// continues with the next one. It gives up only when nothing decodes for a
/// long stretch. Allocation and transport failures are not damage. The host
/// reports those as errors without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    run: u32,
    total: u64,
}

impl Damage {
    /// Record one decoded picture, sound block or forwarded packet.
    pub fn decoded(&mut self) {
        self.run = 0;
    }

    /// Record one damaged packet or frame. Returns `false` when the run of
    /// damage has exceeded [`DAMAGE_LIMIT`] and the source must fail.
    pub fn skip(&mut self) -> bool {
        self.run = self.run.saturating_add(1);
        self.total = self.total.saturating_add(1);
        self.run <= DAMAGE_LIMIT
    }

    /// Every damaged packet or frame skipped since the loop started.
    pub fn total(&self) -> u64 {
        self.total
    }
}

/// Largest broadcast prefix a host retains so a longer scan can replay it.
pub const SCAN_BYTES: u32 = 24 * 1024 * 1024;

/// Longest scan, in whole seconds past the first half second.
const SCAN_PASSES: u32 = 12;

/// Byte and media-time budget for one scan of a broadcast's first packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scan {
    /// Stop after reading this many bytes.
    pub bytes: u32,
    /// Stop after this much media time.
    pub duration: Duration,
}

/// Budget for scan number `pass`, counted from zero, of a broadcast that has
/// not yet shown its picture format. `None` ends the search.
///
/// The first scan is short. A broadcast that starts at a random access point
/// carries its parameter sets in the first packets, and every extra byte
/// delays the first picture. A viewer who joins between random access points
/// sees no parameter sets until the next key picture. Each later scan replays
/// the retained prefix and reads one more second, so the search ends within a
/// second of the key picture without restarting the connection.
pub fn broadcast_scan(pass: u32) -> Option<Scan> {
    match pass {
        0 => Some(Scan {
            bytes: 128 * 1024,
            duration: Duration::from_millis(500),
        }),
        1..=SCAN_PASSES => Some(Scan {
            bytes: SCAN_BYTES,
            duration: Duration::from_millis(u64::from(pass) * 1000 + 500),
        }),
        _ => None,
    }
}

/// Longest wait for a key picture before sound starts alone, in seconds.
pub const JOIN_LIMIT: f64 = 15.0;

/// Holds a joined broadcast until its first video random access point.
///
/// Pictures before that point cannot be decoded. Sound played before it
/// would run ahead of the first picture and fill the audio queue. A stream
/// without video, or one whose key pictures never arrive, starts with sound
/// alone after [`JOIN_LIMIT`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Join {
    origin: Option<f64>,
    started: bool,
}

impl Join {
    /// Start a gate. A broadcast without a video stream has nothing to wait for.
    pub fn new(video: bool) -> Self {
        Self {
            origin: None,
            started: !video,
        }
    }

    /// Whether the broadcast has started.
    pub fn started(&self) -> bool {
        self.started
    }

    /// Report one demuxed packet in stream order. `seconds` is its decode
    /// time when the stream supplies one. Returns whether to use the packet.
    pub fn admit(&mut self, video: bool, key: bool, seconds: Option<f64>) -> bool {
        if self.started {
            return true;
        }
        if video && key {
            self.started = true;
            return true;
        }
        if let Some(now) = seconds.filter(|time| time.is_finite()) {
            let origin = *self.origin.get_or_insert(now);
            // A timestamp wrap or reset also ends the wait.
            self.started = (now - origin).abs() > JOIN_LIMIT;
        }
        self.started
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_damage_never_ends_playback() {
        let mut damage = Damage::default();
        for _ in 0..10_000 {
            for _ in 0..DAMAGE_LIMIT {
                assert!(damage.skip());
            }
            damage.decoded();
        }
        assert_eq!(damage.total(), 10_000 * u64::from(DAMAGE_LIMIT));
    }

    #[test]
    fn unbroken_damage_fails_after_the_limit() {
        let mut damage = Damage::default();
        for _ in 0..DAMAGE_LIMIT {
            assert!(damage.skip());
        }
        assert!(!damage.skip());
        // The counter cannot wrap back into the permitted range.
        damage.run = u32::MAX;
        assert!(!damage.skip());
        damage.decoded();
        assert!(damage.skip());
    }

    #[test]
    fn scans_grow_by_one_second_and_stop() {
        let first = broadcast_scan(0).unwrap();
        assert_eq!(first.bytes, 128 * 1024);
        assert_eq!(first.duration, Duration::from_millis(500));
        let mut previous = first.duration;
        for pass in 1..=SCAN_PASSES {
            let scan = broadcast_scan(pass).unwrap();
            assert_eq!(scan.bytes, SCAN_BYTES);
            assert_eq!(scan.duration - previous, Duration::from_secs(1));
            previous = scan.duration;
        }
        assert_eq!(previous, Duration::from_millis(12_500));
        assert_eq!(broadcast_scan(SCAN_PASSES + 1), None);
        assert_eq!(broadcast_scan(u32::MAX), None);
    }

    #[test]
    fn join_waits_for_the_first_key_picture() {
        let mut join = Join::new(true);
        assert!(!join.admit(false, true, Some(10.0))); // An audio packet is always "key".
        assert!(!join.admit(true, false, Some(10.02)));
        assert!(!join.admit(false, true, Some(12.0)));
        assert!(!join.started());
        assert!(join.admit(true, true, Some(13.5)));
        assert!(join.started());
        // Everything after the key picture passes, including earlier timestamps.
        assert!(join.admit(false, true, Some(13.4)));
        assert!(join.admit(true, false, None));
    }

    #[test]
    fn join_starts_with_sound_alone_when_no_key_picture_arrives() {
        let mut join = Join::new(true);
        assert!(!join.admit(false, true, Some(100.0)));
        assert!(!join.admit(true, false, Some(100.0 + JOIN_LIMIT)));
        assert!(!join.admit(true, false, None));
        assert!(!join.admit(true, false, Some(f64::NAN)));
        assert!(join.admit(false, true, Some(100.1 + JOIN_LIMIT)));

        // A timestamp reset is as good as a timeout.
        let mut reset = Join::new(true);
        assert!(!reset.admit(false, true, Some(95_000.0)));
        assert!(reset.admit(false, true, Some(1.0)));

        assert!(Join::new(false).admit(false, true, None));
    }
}
