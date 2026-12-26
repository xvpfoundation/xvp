//! One-way synchronization between independent finite timelines. The host
//! authenticates the leader and estimates transit time on a common clock.
//! No addresses, credentials or civil timestamps cross this boundary.

/// A single observation, in media seconds.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// Strictly increasing, nonzero observation number within one leader epoch.
    pub sequence: u32,
    /// Length of the leader media in seconds.
    pub duration: f64,
    /// Position at the instant of observation.
    pub position: f64,
    /// Playback speed relative to normal time, from 0.5 through 2.
    pub rate: f64,
    /// Whether to advance the observed position during transit.
    pub playing: bool,
}

/// An accepted observation. A positive drift means the follower is behind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Correction {
    /// Projected seek position minus the current follower position in seconds.
    pub drift: f64,
    /// Media position to seek to in seconds, or None to keep the current decoder timeline.
    pub target: Option<f64>,
    /// Requested transport state after accounting for the end of playback.
    pub playing: bool,
}

/// Scope to one media item and one leader epoch. Retain no sample history.
#[derive(Default)]
pub struct Follower {
    sequence: u32,
    last_seek: Option<f64>,
}

impl Follower {
    /// Reject mismatched media, reordered messages and old or future samples
    /// before recording a sequence number. All times are seconds. "now" is
    /// local monotonic time and need not be shared by the leader.
    pub fn accept(
        &mut self,
        remote: Sample,
        age: f64,
        duration: f64,
        position: f64,
        now: f64,
    ) -> Option<Correction> {
        if remote.sequence <= self.sequence
            || !(0.0..=2.).contains(&age)
            || !(0.5..=2.).contains(&remote.rate)
            || !duration.is_finite()
            || duration <= 0.
            || !remote.duration.is_finite()
            || remote.duration <= 0.
            // Compare endpoints. Subtraction rounds 6.001 - 6.0 above 1 ms.
            || duration.max(remote.duration) > duration.min(remote.duration) + 0.001
            || !(0.0..=remote.duration).contains(&remote.position)
            || !(0.0..=duration).contains(&position)
            || !now.is_finite()
            || self.last_seek.is_some_and(|last| now < last)
        {
            return None;
        }
        let advance = if remote.playing {
            age * remote.rate
        } else {
            0.
        };
        let goal = (remote.position + advance).min(duration);
        let playing = remote.playing && goal < duration;
        // A seek at the very end primes the final picture. Do not trigger replay.
        let target = goal.min((duration - 0.001).max(0.));
        let drift = target - position;
        // Preserve scheduled PCM during normal jitter. Let a decoder settle
        // before correcting modest drift again, but propagate large jumps
        // and exact pauses immediately.
        let seek = if playing {
            position >= duration
                || drift.abs() > 0.5
                || (drift.abs() > 0.12 && self.last_seek.is_none_or(|last| now - last >= 1.))
        } else {
            drift.abs() > 0.000_001
        };
        self.sequence = remote.sequence;
        if !playing {
            // Starting after a pause needs a fresh transit correction, even
            // when the pause carried its own seek less than a second ago.
            self.last_seek = None;
        } else if seek {
            self.last_seek = Some(now);
        }
        Some(Correction {
            drift,
            target: seek.then_some(target),
            playing,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PLAY: Sample = Sample {
        sequence: 1,
        duration: 20.,
        position: 4.,
        rate: 1.5,
        playing: true,
    };

    #[test]
    fn inclusive_millisecond_across_native_and_demux_clocks() {
        for longer in [6.001, 6.001000001, 6.001001] {
            for (duration, local) in [(longer, 6.), (6., longer)] {
                let sample = Sample { duration, ..PLAY };
                let result = Follower::default().accept(sample, 0., local, 5., 1.);
                assert_eq!(result.is_some(), longer == 6.001);
            }
        }
    }

    #[test]
    fn rejects_without_consuming_sequence() {
        let mut f = Follower::default();
        for bad in [
            Sample {
                sequence: 0,
                ..PLAY
            },
            Sample {
                duration: 20.01,
                ..PLAY
            },
            Sample {
                position: 21.,
                ..PLAY
            },
            Sample {
                rate: f64::NAN,
                ..PLAY
            },
        ] {
            assert!(f.accept(bad, 0., 20., 5., 1.).is_none());
        }
        for age in [-0.01, 2.1, f64::INFINITY, f64::NAN] {
            assert!(f.accept(PLAY, age, 20., 5., 1.).is_none());
        }
        assert_eq!(f.accept(PLAY, 0.5, 20., 5., 1.).unwrap().target, Some(4.75));
        assert!(f.accept(PLAY, 0., 20., 5., 1.).is_none());
    }

    #[test]
    fn stable_audio_but_discontinuities_and_pauses_win() {
        let mut f = Follower::default();
        let mut next = |sequence, playing, time, position| {
            f.accept(
                Sample {
                    sequence,
                    playing,
                    ..PLAY
                },
                0.,
                20.,
                position,
                time,
            )
            .unwrap()
            .target
        };
        assert_eq!(next(1, true, 1., 3.9), None);
        assert_eq!(next(2, true, 1.1, 3.8), Some(4.));
        assert_eq!(next(3, true, 1.4, 3.8), None);
        assert_eq!(next(4, true, 2.2, 3.8), Some(4.));
        assert_eq!(next(5, true, 2.3, 1.), Some(4.));
        assert_eq!(next(6, false, 2.4, 3.99), Some(4.));
        assert_eq!(next(7, true, 2.6, 3.6), Some(4.));
    }

    #[test]
    fn delayed_end_does_not_wrap() {
        let mut f = Follower::default();
        let c = f
            .accept(
                Sample {
                    position: 19.8,
                    ..PLAY
                },
                0.25,
                20.,
                19.,
                1.,
            )
            .unwrap();
        assert_eq!(c.target, Some(19.999));
        assert!(!c.playing);
    }
}
