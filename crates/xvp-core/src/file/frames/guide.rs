//! Where in the file a moment is.

use super::walk::{Mark, Pace};

/// Marks from the first frame to the end of the sound, in order.
#[derive(Clone, Debug)]
pub struct Guide {
    first: Mark,
    last: Mark,
    marks: Vec<Mark>,
    /// How many samples a frame has.
    samples: u32,
    /// How the bytes are spread, if they are spread evenly. Then every place can be worked
    /// out.
    pub even: Option<Pace>,
    /// Whether a frame begins at each of the marks. Otherwise they are only near one.
    pub sharp: bool,
}

/// As much of a stretch as `part` is of the whole.
fn share(stretch: u64, part: u64, whole: u64) -> u64 {
    let share = u128::from(stretch) * u128::from(part) / u128::from(whole.max(1));
    u64::try_from(share).unwrap_or(u64::MAX)
}

impl Guide {
    /// Start with the first frame.
    pub fn new(first: Mark, samples: u32) -> Self {
        Self {
            first,
            last: first,
            marks: vec![first],
            samples: samples.max(1),
            even: None,
            sharp: false,
        }
    }

    /// Go on with another mark. One that does not come after the others is left out.
    pub fn push(&mut self, mark: Mark) {
        if mark.at > self.last.at && mark.time > self.last.time {
            self.marks.push(mark);
            self.last = mark;
        }
    }

    /// The first frame.
    pub fn first(&self) -> Mark {
        self.first
    }

    /// The end of the sound.
    pub fn last(&self) -> Mark {
        self.last
    }

    /// The last mark that is no later than this.
    pub fn before(&self, time: i64) -> Mark {
        let next = self.marks.partition_point(|mark| mark.time <= time);
        let before = next.checked_sub(1).and_then(|at| self.marks.get(at));
        before.copied().unwrap_or(self.first)
    }

    /// The last time until this one when a frame begins.
    pub fn whole(&self, time: i64) -> i64 {
        let into = time.saturating_sub(self.first.time);
        time.saturating_sub(into.rem_euclid(self.samples.into()))
    }

    /// About where the bytes for a moment are.
    pub fn place(&self, time: i64) -> u64 {
        if let Some(pace) = self.even {
            let ticks = time.saturating_sub(self.first.time);
            return self.first.at.saturating_add(pace.bytes(ticks));
        }
        let from = self.before(time);
        let next = self.marks.partition_point(|mark| mark.time <= time);
        let Some(to) = self.marks.get(next).filter(|_| time > from.time) else {
            return from.at;
        };
        let ticks = from.time.abs_diff(time);
        from.at + share(to.at - from.at, ticks, from.time.abs_diff(to.time))
    }

    /// When the frame that begins at this place is heard, as far as the marks tell.
    pub fn time(&self, at: u64) -> i64 {
        if let Some(pace) = self.even {
            let bytes = at.saturating_sub(self.first.at);
            return self
                .first
                .time
                .saturating_add(pace.time(bytes, self.samples));
        }
        let next = self.marks.partition_point(|mark| mark.at <= at);
        let from = next.checked_sub(1).and_then(|at| self.marks.get(at));
        let from = from.unwrap_or(&self.first);
        let ticks = match self.marks.get(next) {
            Some(to) => share(
                from.time.abs_diff(to.time),
                at.saturating_sub(from.at),
                to.at - from.at,
            ),
            None => 0,
        };
        // Whichever frame is nearest.
        let half = u64::from(self.samples / 2);
        self.whole(from.time.saturating_add_unsigned(ticks + half))
    }
}
