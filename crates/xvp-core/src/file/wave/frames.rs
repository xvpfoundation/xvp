//! MPEG audio in a WAV file: one row of frames.
//!
//! A frame says how long it is, and not when it is heard. That is a matter of how many
//! came before it. If they come at an even pace, the place of a frame tells its number, so
//! a seek is one look. Else, or if that look finds something else, it has to count them
//! from the start.

use crate::file::avi::{
    frames::{Cutter, Frame, Kind, Place},
    index::Chunk,
};
use crate::file::window::{Need, READ, Window};
use crate::file::{Sample, Step};

/// How much to read at once. Every byte belongs to a frame.
const PEEK: usize = 16 * 1024;
/// How far to look for the first frame.
const MAX_SEARCH: u64 = 64 * 1024;
/// So much sound from there on tells about how long the rest lasts, if the header does not.
const GUESS: u64 = 64 * 1024;
/// The first and the last frame hold some samples that a header does not count.
const SLACK: u64 = 4096;

/// An even pace: so many frames always take so many bytes.
#[derive(Clone, Copy, Debug)]
struct Pace {
    frames: u64,
    bytes: u64,
}

impl Pace {
    /// The one that these frames have on average.
    fn of<'a>(frames: impl Iterator<Item = &'a (Place, Frame)>) -> Self {
        let none = Self {
            frames: 0,
            bytes: 0,
        };
        frames.fold(none, |sum, (_, frame)| Self {
            frames: sum.frames + 1,
            bytes: sum.bytes + u64::from(frame.size),
        })
    }

    /// Where the frame with a number begins, in bytes from the start of the sound. It can
    /// also be one byte earlier or later.
    fn place(self, number: u64) -> u64 {
        let bytes = u128::from(number) * u128::from(self.bytes);
        u64::try_from(bytes / u128::from(self.frames)).unwrap_or(u64::MAX)
    }

    /// How many frames begin before a place, to the nearest one.
    fn number(self, place: u64) -> u64 {
        let frames = u128::from(place) * u128::from(self.frames);
        let frames = (frames + u128::from(self.bytes / 2)) / u128::from(self.bytes);
        u64::try_from(frames).unwrap_or(u64::MAX)
    }

    /// How many whole frames so many bytes have. The last one can end a byte early.
    fn whole(self, size: u64) -> u64 {
        let end = size.saturating_add(1);
        let frames = self.number(end);
        frames - u64::from(self.place(frames) > end)
    }

    /// Whether the frame with a number is where it should be, and as long.
    fn fits(self, number: u64, place: Place, frame: &Frame) -> bool {
        let end = place.before + u64::from(frame.size);
        let expected = [number, number + 1].map(|number| self.place(number));
        let near = |(place, expected): (u64, u64)| place.abs_diff(expected) <= 1;
        [place.before, end].into_iter().zip(expected).all(near)
    }

    /// Whether these are the first frames of a row with this pace.
    fn leads(self, frames: &[(Place, Frame)]) -> bool {
        let mut count = Count::default();
        frames.iter().all(|(place, frame)| {
            let number = count.take(Some(self), *place, frame);
            self.fits(number, *place, frame)
        })
    }
}

/// Gives each frame its number.
#[derive(Default)]
struct Count {
    /// The number of the next frame, and where it begins if nothing is missing.
    number: u64,
    place: u64,
}

impl Count {
    /// The number of the frame that was found at a place.
    fn take(&mut self, pace: Option<Pace>, place: Place, frame: &Frame) -> u64 {
        let mut number = self.number;
        // Behind a gap, only the pace can tell how many are missing.
        if let Some(pace) = pace.filter(|_| place.before != self.place) {
            number = pace.number(place.before).max(number);
        }
        self.number = number + 1;
        self.place = place.before + u64::from(frame.size);
        number
    }
}

/// All frames of a file.
pub struct Row {
    /// The sound, as something that can be cut into frames.
    sound: [Chunk; 1],
    /// What its frames share.
    alike: Option<u32>,
    /// How many samples a frame has.
    samples: u32,
    pace: Option<Pace>,
    /// How many samples all of them have. Without a count and an even pace, this is only
    /// about right.
    pub total: u64,
}

/// What it takes to find the first frame.
pub struct Search {
    sound: [Chunk; 1],
    cutter: Cutter,
}

impl Search {
    /// Look in this part of the file. No MPEG audio is so long that the length of a chunk
    /// could not hold it.
    pub fn new(from: u64, to: u64) -> Self {
        let size = u32::try_from(to.saturating_sub(from)).unwrap_or(u32::MAX);
        Self {
            sound: [Chunk {
                at: from,
                size,
                key: true,
            }],
            cutter: Cutter::new(Kind::Mpeg, None, Place::default()),
        }
    }

    /// The first frame, and the row that it begins. `speed` is how many bytes a second
    /// takes, as the header says. It can also say how many bytes there are, even if some of
    /// them are missing, and how many samples of each channel those have. None if the sound
    /// is something else.
    pub fn run(
        &mut self,
        window: &Window,
        speed: u32,
        whole: Option<(u64, u64)>,
    ) -> Result<Option<(Frame, Row)>, Need> {
        if self.cutter.at() > MAX_SEARCH {
            return Ok(None);
        }
        let [sound] = self.sound;
        let size = u64::from(sound.size);
        let is_whole = whole.is_some_and(|(bytes, _)| bytes == size);
        if speed == 0 && !is_whole {
            window.view(sound.at, (MAX_SEARCH + 2 * GUESS) as usize)?;
        }
        let found = self.cutter.next(window, &self.sound)?;
        let Some((place, first)) = found.filter(|(place, _)| place.before <= MAX_SEARCH) else {
            return Ok(None);
        };
        let alike = self.cutter.alike();
        let mut here = vec![(place, first)];
        while let Ok(Some(next)) = self.cutter.next(window, &self.sound) {
            here.push(next);
        }
        let samples = u64::from(first.samples);
        // Most programs add a byte now and then to keep the speed. None of them has one if
        // every frame has a size of its own.
        let speed = (speed > 0).then(|| Pace {
            frames: first.rate.into(),
            bytes: samples * u64::from(speed),
        });
        let whole = whole.map(|(bytes, count)| {
            // Some programs count the samples of every channel.
            let channels = u64::from(first.channels);
            let all = speed.map(|speed| speed.number(bytes).saturating_mul(samples * channels));
            let is_all = all.is_some_and(|all| all.abs_diff(count) < count / 4);
            (bytes, if is_all { count / channels } else { count })
        });
        // All of it has to last as long as the header says. Without that number, the last
        // frame has to be whole.
        let fits = |pace: &Pace| {
            let end = pace.place(pace.number(size));
            pace.leads(&here)
                && whole.map_or(end.abs_diff(size) <= 1, |(bytes, stated)| {
                    let all = pace.number(bytes).saturating_mul(samples);
                    all.abs_diff(stated) <= SLACK
                })
        };
        // Some never add that byte, but then the header does not say how long a frame is.
        let equal = whole.map(|_| Pace::of(here.iter().take(1)));
        let pace = [speed, equal].into_iter().flatten().find(fits);
        // A count leaves out what only fills the last frame.
        let count = whole.filter(|_| is_whole).map(|(_, count)| count);
        let total = count.unwrap_or_else(|| {
            let some = here.iter();
            let some = some.take_while(|(next, _)| next.before < place.before + GUESS);
            let about = pace.or(speed).unwrap_or_else(|| Pace::of(some));
            about.whole(size).saturating_mul(samples)
        });
        let row = Row {
            sound: self.sound,
            alike,
            samples: first.samples,
            pace,
            total,
        };
        Ok(Some((first, row)))
    }
}

impl Row {
    /// Start with the frame that has a sample. The length of the file is `size`.
    pub fn walk(&self, goal: u64, size: u64) -> Walk {
        let number = goal / u64::from(self.samples);
        let place = self.pace.map_or(0, |pace| pace.place(number));
        // Whoever has to count all frames may as well read more of them at once.
        let counts = goal > 0 && self.pace.is_none();
        let ahead = if counts { READ } else { PEEK };
        self.begin(place.saturating_sub(1), goal, Window::new(size, ahead))
    }

    // Look for frames from so many bytes on.
    fn begin(&self, from: u64, goal: u64, window: Window) -> Walk {
        let start = Place::default();
        let place = start.after(&self.sound, from).unwrap_or(Place {
            // There is nothing behind the last frame.
            chunk: self.sound.len(),
            ..start
        });
        Walk {
            window,
            need: None,
            cutter: Cutter::new(Kind::Mpeg, self.alike, place),
            guessed: from > 0,
            count: Count::default(),
            goal,
        }
    }

    /// The next frame that ends behind the goal.
    pub fn next(&self, walk: &mut Walk) -> Step<Option<Sample>> {
        loop {
            let found = match walk.cutter.next(&walk.window, &self.sound) {
                Ok(found) => found,
                Err(need) => {
                    let Need { offset, count, .. } = need;
                    walk.need = Some(need);
                    return Step::Read { offset, count };
                }
            };
            let Some((place, frame)) = found else {
                return Step::Done(None);
            };
            let number = walk.count.take(self.pace, place, &frame);
            let fits = |pace: Pace| pace.fits(number, place, &frame);
            if walk.guessed && !self.pace.is_some_and(fits) {
                // The pace was another one on the way.
                *walk = self.begin(0, walk.goal, Window::new(walk.window.size(), READ));
                continue;
            }
            walk.guessed = false;
            let time = number.saturating_mul(self.samples.into());
            if time.saturating_add(self.samples.into()) > walk.goal
                && let (Ok(time), [sound]) = (time.try_into(), self.sound)
            {
                return Step::Done(Some(Sample {
                    offset: sound.at + place.before,
                    size: frame.size,
                    time,
                    duration: self.samples.into(),
                    key: true,
                    more: false,
                }));
            }
        }
    }
}

/// A position in a row of frames.
pub struct Walk {
    window: Window,
    need: Option<Need>,
    cutter: Cutter,
    /// Whether only the pace says which frame comes first.
    guessed: bool,
    count: Count,
    /// What ends before this sample is of no use.
    goal: u64,
}

impl Walk {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
    }
}
