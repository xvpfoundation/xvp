//! Where the media clock of each recording lies on the timeline.
//!
//! An HLS playlist lists durations but not timestamps, and an ad brings a clock
//! of its own. The first picture of a recording sets one shift for all of its
//! pictures and sound, so that they stay as far apart as they were recorded.

use crate::time::{Time, Timescale};

/// A transport stream counts to 2^33, which takes 26.5 hours, and starts over.
const TURN: i128 = 1 << 33;
const TICKS: Timescale = Timescale::new(90_000).unwrap();

/// How far such a clock went back, if media lies this much before where it belongs.
/// Nothing else is that far off.
pub(super) fn turns(late: Time) -> Time {
    let turn = i128::from(turn().units());
    let count = (i128::from(late.units()) + turn / 2).div_euclid(turn);
    TICKS.time(count * TURN)
}

pub(super) fn turn() -> Time {
    TICKS.time(TURN)
}

/// How many recordings to remember. A live stream never returns to older ones.
const KNOWN: usize = 256;

/// The shift of every recording that was placed. A recording is named by its
/// discontinuity sequence.
#[derive(Default)]
pub(super) struct Clock {
    shifts: Vec<Shift>,
    /// Counts the seeks.
    run: u32,
}

struct Shift {
    recording: u64,
    by: Time,
    /// The run of playback that last used it.
    run: u32,
}

impl Clock {
    /// Forget which recordings follow each other, but not where they are.
    pub fn restart(&mut self) {
        self.run += 1;
    }

    /// The shift of a recording. Playback that runs on into one joins it to the
    /// media before, so a place that an earlier seek chose does not count then.
    pub fn find(&mut self, recording: u64, crossing: bool) -> Option<Time> {
        let run = self.run;
        let mut shifts = self.shifts.iter_mut();
        let known = shifts.find(|s| s.recording == recording)?;
        if crossing && known.run != run {
            return None;
        }
        known.run = run;
        Some(known.by)
    }

    /// Where a recording was last placed.
    pub fn known(&self, recording: u64) -> Option<Time> {
        let shift = self.shifts.iter().find(|s| s.recording == recording);
        shift.map(|shift| shift.by)
    }

    /// Place a recording: its media time `from` belongs at `to`.
    pub fn place(&mut self, recording: u64, from: Time, to: Time) -> Time {
        let by = to - from;
        self.shifts.retain(|s| s.recording != recording);
        self.shifts.push(Shift {
            recording,
            by,
            run: self.run,
        });
        if self.shifts.len() > KNOWN {
            self.shifts.remove(0);
        }
        by
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_stays_in_place_until_playback_runs_into_it_anew() {
        let time = Time::from_millis;
        let mut clock = Clock::default();
        assert_eq!(clock.find(1, false), None);
        assert_eq!(clock.place(1, time(700), time(9_000)), time(8_300));
        // Both tracks run into it, and share the place.
        assert_eq!(clock.find(1, true), Some(time(8_300)));
        // A seek into it keeps the place, because the output may show it again.
        clock.restart();
        assert_eq!(clock.find(1, false), Some(time(8_300)));
        assert_eq!(clock.find(1, true), Some(time(8_300)));
        // Playback from before joins it to what it follows.
        clock.restart();
        assert_eq!(clock.find(1, true), None);
        assert_eq!(clock.place(1, time(700), time(9_010)), time(8_310));
        assert_eq!(clock.find(1, false), Some(time(8_310)));
    }
}
