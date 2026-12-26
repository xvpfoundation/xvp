//! User controls that persist when a renderer or a media source changes.
//! The host owns focus, gestures and device-specific volume application.

use crate::order::within;
use std::time::Duration;

/// User intent on a finite timeline or a sliding DVR window, in seconds.
#[derive(Clone, Copy, Debug)]
pub enum SeekTarget {
    /// An absolute timestamp on the presentation clock.
    Time(f64),
    /// A signed jump from the latest requested or rendered timestamp.
    Offset {
        /// Origin on the presentation clock, in seconds.
        from: f64,
        /// Signed displacement, negative for a backward jump.
        seconds: f64,
    },
    /// A position between the earliest (0) and latest (1) seekable timestamps.
    Fraction(f64),
}

impl SeekTarget {
    /// Resolve against one snapshot of the window. A jump past an edge
    /// lands on that edge. An invalid slider value leaves playback alone.
    pub fn resolve(self, start: f64, end: f64) -> Option<f64> {
        if !start.is_finite() || !end.is_finite() || start >= end {
            return None;
        }
        let target = match self {
            Self::Time(time) => time,
            Self::Offset { from, seconds } => from + seconds,
            Self::Fraction(value) if (0.0..=1.0).contains(&value) => {
                (1.0 - value) * start + value * end
            }
            Self::Fraction(_) => return None,
        };
        target.is_finite().then(|| within(target, start, end))
    }
}

/// An input independent of keyboard layout or device type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    /// Play, pause or replay according to the current session.
    Toggle,
    /// Seek back by one step.
    Backward,
    /// Seek ahead by one step.
    Forward,
    /// Raise the volume by one step.
    Louder,
    /// Lower the volume by one step.
    Quieter,
    /// Toggle between silence and the most recent nonzero volume.
    Mute,
}

/// A playback operation for the active host.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    /// Toggle the current session's playback intent.
    Toggle,
    /// Seek to the given media position.
    Seek(Duration),
    /// Set linear gain in the range from zero to one.
    Volume(f64),
}

/// Current volume and the restore value for muted playback. Use integer
/// percentages so repeated key presses always reach exactly zero.
pub struct Volume {
    percent: u8,
    restore: u8,
}

impl Default for Volume {
    fn default() -> Self {
        Self {
            percent: 80,
            restore: 80,
        }
    }
}

impl Volume {
    /// The current gain to send to a new device.
    pub fn level(&self) -> f64 {
        f64::from(self.percent) / 100.0
    }

    /// Normalize a slider value and remember the last audible level.
    pub fn set(&mut self, value: f64) -> f64 {
        if value.is_finite() {
            self.percent = (value.clamp(0.0, 1.0) * 100.0).round() as u8;
            if self.percent != 0 {
                self.restore = self.percent;
            }
        }
        self.level()
    }

    /// Restore the previous level when toggling out of silence.
    pub fn mute(&mut self) -> f64 {
        self.percent = if self.percent == 0 { self.restore } else { 0 };
        self.level()
    }

    /// Translate a user action for either a file or a stream. Live sources
    /// have no seek range. Finite players clamp the upper bound at the source.
    pub fn apply(&mut self, input: Input, position: Duration, live: bool) -> Option<Command> {
        let step = Duration::from_secs(5);
        let command = match input {
            Input::Toggle => Command::Toggle,
            Input::Backward | Input::Forward if live => return None,
            Input::Backward => Command::Seek(position.saturating_sub(step)),
            Input::Forward => Command::Seek(position.saturating_add(step)),
            Input::Louder => Command::Volume(self.set(self.level() + 0.05)),
            Input::Quieter => Command::Volume(self.set(self.level() - 0.05)),
            Input::Mute => Command::Volume(self.mute()),
        };
        Some(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeking_uses_presentation_time_even_when_the_window_moves() {
        use SeekTarget::*;
        let jump = Offset {
            from: 115.,
            seconds: -10.,
        };
        assert_eq!(jump.resolve(100., 160.), Some(105.));
        assert_eq!(jump.resolve(110., 170.), Some(110.));
        assert_eq!(Time(180.).resolve(110., 170.), Some(170.));
        assert_eq!(Fraction(0.25).resolve(110., 170.), Some(125.));
        assert_eq!(Fraction(1.0).resolve(110., 170.), Some(170.));
        assert_eq!(Fraction(1.1).resolve(110., 170.), None);
        assert_eq!(Time(f64::NAN).resolve(0., 10.), None);
        assert_eq!(jump.resolve(1., 1.), None);
        assert_eq!(jump.resolve(1., f64::INFINITY), None);
    }

    #[test]
    fn muting_preserves_the_last_audible_gain_even_after_slider_zero() {
        let mut volume = Volume::default();
        assert_eq!(volume.set(0.63), 0.63);
        assert_eq!(volume.set(0.), 0.);
        assert_eq!(volume.mute(), 0.63);
        assert_eq!(volume.set(f64::NAN), 0.63);
        assert_eq!(volume.mute(), 0.);
        for _ in 0..20 {
            volume.apply(Input::Louder, Duration::ZERO, false);
        }
        assert_eq!(volume.level(), 1.);
        for _ in 0..20 {
            volume.apply(Input::Quieter, Duration::ZERO, false);
        }
        assert_eq!(volume.level(), 0.);
    }

    #[test]
    fn navigation_respects_seekability_and_bounds() {
        let mut controls = Volume::default();
        assert_eq!(controls.apply(Input::Forward, Duration::ZERO, true), None);
        assert_eq!(
            controls.apply(Input::Backward, Duration::from_secs(2), false),
            Some(Command::Seek(Duration::ZERO))
        );
        assert_eq!(
            controls.apply(Input::Forward, Duration::MAX, false),
            Some(Command::Seek(Duration::MAX))
        );
    }
}
