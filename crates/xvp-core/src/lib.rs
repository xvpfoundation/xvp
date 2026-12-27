//! Everything that XVP decides, the same on every platform: what to load and when, which stream
//! to take, what is in a file, which subtitle and which picture to show.
//!
//! It reads no clock, file or network, starts no thread and knows no platform. Whoever uses it
//! hands in data and times, and carries out what it answers.
//!
//! [`Timeline`] turns the time of an output into a position in the media. Pass one reading of
//! the output clock to all decisions for a refresh. That clock can start anywhere, and it goes
//! on while the media is paused.

pub mod adaptive;
pub mod address;
pub mod artwork;
mod base64;
pub mod breaks;
pub mod captions;
pub mod client_data;
pub mod controls;
mod decimal;
pub mod decode;
pub mod directional;
pub mod display;
pub mod download;
pub mod engine;
pub mod extract;
pub mod fields;
pub mod file;
pub mod fragment;
pub mod framing;
pub mod hdr;
pub mod history;
pub mod icy;
pub mod json;
pub mod language;
pub mod library;
pub mod live_rate;
pub mod map;
pub mod media;
pub mod memory;
pub mod mix;
pub mod mp4_timing;
pub mod names;
pub mod navigation;
pub mod offline;
pub mod order;
pub mod output;
pub mod pacing;
pub mod pitch;
pub mod playback;
pub mod playlist;
pub mod quality;
pub mod reading;
pub mod recovery;
pub mod reorder;
pub mod reverse;
pub mod rpza;
pub mod sequence;
pub mod silence;
pub mod source;
pub mod speakers;
pub mod splice;
pub mod start;
pub mod stream;
pub mod sync;
mod tags;
pub mod telecine;
pub mod time;
pub mod transmux;
pub mod underrun;

use std::time::Duration;

/// What the renderer should do with the oldest queued picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAction {
    /// Leave the picture in the queue for a later refresh.
    Hold,
    /// Draw and release this picture, then finish the refresh.
    Present,
    /// Release this picture and check the next one at the same clock reading.
    Discard,
}

/// Media time at a particular reading of the output clock.
#[derive(Clone, Copy, Debug)]
struct Anchor {
    media: Duration,
    clock: Duration,
}

/// Maps output clock readings to media positions for one source.
///
/// A seek starts a new epoch. Tag queued pictures with the returned value so
/// [`Self::frame`] can reject output from a previous seek.
#[derive(Clone, Debug)]
pub struct Timeline {
    duration: Duration,
    anchor: Anchor,
    rate: f64,
    running: bool,
    epoch: u32,
}

impl Timeline {
    /// Start paused at the beginning of the source at normal speed.
    pub fn new(duration: Duration) -> Self {
        Self {
            duration,
            anchor: Anchor {
                media: Duration::ZERO,
                clock: Duration::ZERO,
            },
            rate: 1.0,
            running: false,
            epoch: 0,
        }
    }

    /// Return the playhead position, clamped to the end of the source.
    pub fn position(&self, now: Duration) -> Duration {
        let elapsed = if self.running {
            Duration::try_from_secs_f64(
                now.saturating_sub(self.anchor.clock).as_secs_f64() * self.rate,
            )
            .unwrap_or(Duration::MAX)
        } else {
            Duration::ZERO
        };
        self.anchor.media.saturating_add(elapsed).min(self.duration)
    }

    /// Re-anchor before changing the slope so pause and speed changes never jump.
    pub fn set_running(&mut self, now: Duration, running: bool) {
        self.anchor = Anchor {
            media: self.position(now),
            clock: now,
        };
        self.running = running;
    }

    /// Apply a speed multiplier from 0.25 through 4.0. Invalid rates leave
    /// both the speed and anchor unchanged and return `false`.
    pub fn set_rate(&mut self, now: Duration, rate: f64) -> bool {
        if !(0.25..=4.0).contains(&rate) {
            return false;
        }
        self.set_running(now, self.running);
        self.rate = rate;
        true
    }

    /// A seek freezes the clock until the new decoder queues are ready.
    pub fn seek(&mut self, target: Duration) -> u32 {
        self.running = false;
        self.anchor.media = target.min(self.duration);
        self.epoch = self.epoch.wrapping_add(1);
        self.epoch
    }

    /// Select at most one picture per display refresh. A picture is due once
    /// the playhead reaches it. While the clock runs it may be presented up
    /// to `early` of output time sooner, so it appears on the refresh nearest
    /// its timestamp. The same allowance decides whether the following
    /// picture has replaced it, which keeps a late renderer from showing
    /// every picture one refresh behind. A stopped clock allows no slack, so
    /// paused seeks and frame steps use the exact media position.
    pub fn frame(
        &self,
        epoch: u32,
        now: Duration,
        early: Duration,
        pts: Duration,
        next: Option<Duration>,
    ) -> FrameAction {
        let due = self.position(now.saturating_add(early));
        if epoch != self.epoch || next.is_some_and(|time| time <= due) {
            FrameAction::Discard
        } else if pts > due {
            FrameAction::Hold
        } else {
            FrameAction::Present
        }
    }

    /// Output seconds from `now` until the playhead reaches `pts` at the
    /// current speed. The value is negative once the picture is overdue.
    pub fn lead(&self, now: Duration, pts: Duration) -> f64 {
        (pts.as_secs_f64() - self.position(now).as_secs_f64()) / self.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Duration as D;
    fn ms(t: u64) -> D {
        D::from_millis(t)
    }

    #[test]
    fn clock_changes_are_continuous_and_clamp_at_end() {
        let mut t = Timeline::new(ms(3000));
        t.set_running(ms(100), true);
        assert!(t.set_rate(ms(600), 2.0));
        assert_eq!(t.position(ms(800)), ms(900));
        t.set_running(ms(800), false);
        assert_eq!(t.position(ms(9000)), ms(900));
        t.set_running(ms(9000), true);
        assert_eq!(t.position(ms(11000)), ms(3000));
        assert_eq!(t.position(Duration::MAX), ms(3000));
    }

    #[test]
    fn a_seek_invalidates_every_old_frame_even_at_the_same_pts() {
        let mut t = Timeline::new(ms(2000));
        let old = t.seek(ms(1000));
        let current = t.seek(ms(1000));
        let frame = |epoch, pts, next| t.frame(epoch, ms(0), ms(8), ms(pts), next);
        assert_eq!(frame(old, 1000, None), FrameAction::Discard);
        assert_eq!(frame(current, 999, Some(ms(1000))), FrameAction::Discard);
        assert_eq!(frame(current, 1000, Some(ms(1050))), FrameAction::Present);
        // A stopped clock ignores the early allowance.
        assert_eq!(frame(current, 1001, None), FrameAction::Hold);
    }

    #[test]
    fn the_early_allowance_is_in_output_time_and_applies_to_replacement() {
        let mut t = Timeline::new(ms(3000));
        let epoch = t.seek(ms(1000));
        let early = ms(8);
        t.set_running(ms(0), true);
        for (rate, lead) in [(0.5, 4), (1.0, 8), (2.0, 16)] {
            assert!(t.set_rate(ms(0), rate));
            let boundary = ms(1000 + lead);
            let frame = |pts, next| t.frame(epoch, ms(0), early, pts, next);
            assert_eq!(frame(boundary, None), FrameAction::Present);
            assert_eq!(frame(boundary + ms(1), None), FrameAction::Hold);
            // The picture after this one is itself presentable, so this one
            // has already been replaced. One more millisecond keeps it.
            assert_eq!(frame(ms(1000), Some(boundary)), FrameAction::Discard);
            assert_eq!(
                frame(ms(1000), Some(boundary + ms(1))),
                FrameAction::Present
            );
            assert_eq!(t.position(ms(0)), ms(1000));
            assert!((t.lead(ms(0), boundary) - 0.008).abs() < 1e-9);
            assert!((t.lead(ms(20), ms(1000)) + 0.02).abs() < 1e-9);
        }
        t.set_running(ms(100), false);
        assert_eq!(
            t.frame(epoch, ms(100), early, ms(1201), None),
            FrameAction::Hold
        );
    }

    #[test]
    fn invalid_rates_preserve_the_clock_slope() {
        let mut t = Timeline::new(ms(2000));
        t.seek(ms(1000));
        assert!(t.set_rate(ms(0), 0.5));
        assert!(!t.set_rate(ms(0), f64::NAN));
        assert!(!t.set_rate(ms(0), 0.0));
        t.set_running(ms(0), true);
        assert_eq!(t.position(ms(500)), ms(1250));
    }
}

#[cfg(test)]
mod input_tests;
