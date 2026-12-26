//! When to stop the output clock because the renderers are running dry.
//!
//! A host queues decoded sound and pictures ahead of its output clock. If the
//! source falls behind, a clock that keeps running plays silence, and the
//! pictures that arrive late are dropped unseen. Holding the clock instead
//! resumes at the sample where the media ran out. The rule is the same for a
//! file and a broadcast.
//!
//! All inputs are seconds of media queued past the clock on one renderer. A
//! negative value means the clock has already passed the end of that queue.
//! A host with a single track passes the same value twice.

use std::time::Duration;

/// Run the clock once a renderer holds this much. The ordinary lookahead
/// limit is 400 ms, so a longer wait could deadlock.
pub const FULL: f64 = 0.35;
/// A held clock stays held until the emptier renderer has this much.
pub const REFILL: f64 = 0.20;
/// Sound this close to its end is about to break up. Pictures may run this
/// late, because uninterrupted sound matters more than one late picture.
pub const DRY: f64 = 0.035;
/// A track this far behind the other has ended or has a gap in it. Waiting for
/// it would hold the clock for media that is not coming.
pub const GAP: f64 = 0.5;

/// A broadcast plays once this much of it is here, or after this time if nothing tells
/// how much there is. A server that sends no faster than it plays needs that long anyway.
pub const RESERVE: Duration = Duration::from_millis(1200);
/// How much a broadcast collects each time that it ran dry.
const REFILLS: [Duration; 3] = [
    RESERVE,
    Duration::from_millis(2500),
    Duration::from_millis(3500),
];
/// Whoever stands still for five seconds connects again. This leaves time to decode.
const PATIENCE: Duration = Duration::from_secs(4);
/// A network that was fast enough for this long had a bad moment, and is not a slow one.
const CALM: Duration = Duration::from_secs(60);

/// How long a broadcast waits when it ran dry. One longer wait is better than many short
/// ones, so each wait on a slow network is longer than the last one.
#[derive(Default)]
pub struct Refill {
    times: usize,
    last: Duration,
}

impl Refill {
    /// How much media to collect now, and until when at the latest. The clock of the
    /// outputs stands still since `dry`.
    pub fn next(&mut self, now: Duration, dry: Duration) -> (Duration, Duration) {
        if now.saturating_sub(self.last) >= CALM {
            self.times = 0;
        }
        let amount = REFILLS[self.times.min(REFILLS.len() - 1)];
        self.times += 1;
        self.last = now;
        (amount, (now + amount).min(dry + PATIENCE))
    }
}

/// Extra lookahead in a live renderer whose readiness flag is advisory.
/// Returns the maximum lead in seconds, or zero to respect backpressure.
/// Only small, regular pictures qualify. Count surfaces still held by any
/// consumer even after the clock passes them. Never use elapsed time as
/// evidence of release. At most 24 extra surfaces of 512 KiB each (12 MiB).
pub fn live_reserve(outstanding: u32, bytes: u64, duration: f64) -> f64 {
    if outstanding < 24 && (1..=512 * 1024).contains(&bytes) && (0.025..=0.05).contains(&duration) {
        0.85
    } else {
        0.0
    }
}

/// Whether one more high-frame-rate picture can cover a short scheduling
/// pause. Count *all* extra submissions since the last positive readiness
/// signal or flush, including pictures the renderer immediately released.
pub fn picture_reserve(count: u32, used: u64, bytes: u64, duration: f64, lead: f64) -> bool {
    const LIMIT: u64 = 24 * 1024 * 1024;
    count < 8
        && bytes > 0
        && bytes <= LIMIT.saturating_sub(used)
        && (0.008_333..0.025).contains(&duration)
        && lead > 0.
        && lead <= 0.225
}

/// Also bound extra surfaces still held across successive refills. At 60 Hz
/// a 187 ms pause can span twelve pictures, some from the preceding refill.
/// Count a surface until release, even across a flush or readiness signal.
/// This second ceiling never increases a single backpressure allowance.
pub fn retained_pictures_fit(count: u32, held: u64, bytes: u64) -> bool {
    const LIMIT: u64 = 36 * 1024 * 1024;
    count < 12 && bytes > 0 && bytes <= LIMIT.saturating_sub(held)
}

/// Whether the output clock should be held. `held` is the previous answer.
///
/// The host calls this only while the source has nothing ready to queue and
/// has not ended. A source that ended, or a sample waiting for room in a full
/// renderer, always lets the clock run.
pub fn hold(video: f64, audio: f64, held: bool) -> bool {
    if video.is_nan() || audio.is_nan() {
        return false;
    }
    let lead = video.max(audio);
    if lead >= FULL {
        return false;
    }
    let trail = video.min(audio);
    if lead - trail > GAP {
        // Only the track that still has media decides.
        return lead < if held { REFILL } else { DRY };
    }
    if held {
        return trail < REFILL;
    }
    audio < DRY || video < -DRY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_network_waits_longer_each_time_but_never_until_it_counts_as_lost() {
        let ms = Duration::from_millis;
        let mut refill = Refill::default();
        for (at, amount) in [(1000, 1200), (12_000, 2500), (40_000, 3500), (80_000, 3500)] {
            let until = ms(at + amount);
            assert_eq!(refill.next(ms(at), ms(at)), (ms(amount), until));
        }
        // Nothing came for three seconds, so little time is left.
        assert_eq!(refill.next(ms(93_000), ms(90_000)).1, ms(94_000));
        assert_eq!(refill.next(ms(153_000), ms(153_000)).0, ms(1200));
    }

    #[test]
    fn a_moving_clock_cannot_replenish_a_blocked_picture_queue() {
        for (size, expected) in [(3_114_784, 8), (12_450_304, 2)] {
            let mut count = 0;
            let mut used = 0;
            for frame in 0..36_000 {
                let now = f64::from(frame) / 60.;
                if picture_reserve(count, used, size, 1. / 60., (now + 0.125) - now) {
                    used += size;
                    count += 1;
                }
            }
            assert_eq!(count, expected);
            assert!(used <= 24 * 1024 * 1024);
        }
    }

    #[test]
    fn ready_signals_cannot_replenish_unreleased_surfaces() {
        let limit = 36 * 1024 * 1024;
        assert!(retained_pictures_fit(11, limit - 1, 1));
        assert!(!retained_pictures_fit(11, limit - 1, 2));
        assert!(!retained_pictures_fit(12, 0, 1));
        assert!(!retained_pictures_fit(0, 0, 0));
        assert!(!retained_pictures_fit(0, u64::MAX, 1));
        assert!(!retained_pictures_fit(0, 1, u64::MAX));
        for (size, expected) in [(3_114_784, 12), (12_450_304, 3)] {
            let mut count = 0;
            for _ in 0..36_000 {
                if picture_reserve(0, 0, size, 1. / 60., 0.125)
                    && retained_pictures_fit(count, u64::from(count) * size, size)
                {
                    count += 1;
                }
            }
            assert_eq!(count, expected);
        }
    }

    #[test]
    fn extra_pictures_must_fit_the_time_and_surface_budgets() {
        let limit = 24 * 1024 * 1024;
        assert!(picture_reserve(7, limit - 1, 1, 0.008_333, 0.225));
        for duration in [0., 0.008_332, 0.025, f64::INFINITY, f64::NAN] {
            assert!(!picture_reserve(0, 0, 1, duration, 0.1));
        }
        for lead in [-0.01, 0., 0.225_001, f64::INFINITY, f64::NAN] {
            assert!(!picture_reserve(0, 0, 1, 0.02, lead));
        }
        for (count, used, bytes) in [
            (8, 0, 1),
            (0, 0, 0),
            (0, limit, 1),
            (0, limit - 1, 2),
            (0, 0, u64::MAX),
            (0, u64::MAX, 1),
        ] {
            assert!(!picture_reserve(count, used, bytes, 0.02, 0.1));
        }
    }

    #[test]
    fn live_lookahead_is_bounded_even_for_unreleased_or_invalid_pictures() {
        assert_eq!(live_reserve(23, 524_288, 1. / 24.), 0.85);
        for count in [24, u32::MAX] {
            assert_eq!(live_reserve(count, 1, 0.04), 0.);
        }
        for size in [0, 524_289, u64::MAX] {
            assert_eq!(live_reserve(0, size, 0.04), 0.);
        }
        for duration in [-1., 0., 1. / 60., 0.1, f64::INFINITY, f64::NAN] {
            assert_eq!(live_reserve(0, 1, duration), 0.);
        }
    }

    #[test]
    fn the_clock_waits_for_a_refill_without_deadlocking_skewed_tracks() {
        assert!(hold(0.15, 0.03, false));
        assert!(hold(0.03, 0.03, false));
        // Observed on a 1080p60 display callback with PCM already queued.
        assert!(!hold(0.03, 0.16, false));
        assert!(!hold(-0.02, 0.12, false));
        assert!(hold(-0.04, 0.10, false));
        assert!(hold(0.12, 0.15, true));
        assert!(!hold(0.21, 0.24, true));
        assert!(!hold(0.12, 0.15, false));
        assert!(!hold(-0.1, 0.36, true));
    }

    #[test]
    fn a_full_renderer_always_runs_the_clock() {
        for held in [false, true] {
            assert!(!hold(FULL, -10., held));
            assert!(!hold(-10., FULL, held));
        }
    }

    #[test]
    fn a_track_that_ended_early_does_not_hold_the_other() {
        // Sound stopped two seconds ago and pictures are still queued.
        assert!(!hold(0.2, -2., false));
        assert!(!hold(0.3, -2., true));
        // Pictures stopped and sound continues.
        assert!(!hold(-2., 0.2, false));
        // The remaining track still holds the clock when it runs dry itself.
        assert!(hold(0.01, -2., false));
        assert!(hold(-2., 0.01, false));
        assert!(hold(0.1, -2., true));
    }

    #[test]
    fn a_released_clock_is_not_held_again_at_once() {
        // Every state that releases a held clock must also run when not held.
        let mut video = -1.;
        while video < 0.5 {
            let mut audio = -1.;
            while audio < 0.5 {
                if !hold(video, audio, true) {
                    assert!(!hold(video, audio, false), "{video} {audio}");
                }
                audio += 0.005;
            }
            video += 0.005;
        }
    }

    #[test]
    fn readings_that_are_not_numbers_never_hold() {
        assert!(!hold(f64::NAN, 0., false));
        assert!(!hold(0., f64::NAN, true));
        assert!(hold(f64::NEG_INFINITY, f64::NEG_INFINITY, false));
    }
}
