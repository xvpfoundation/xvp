//! Find the place where reading should begin.

use super::Flv;
use super::walk::{Tags, moment};
use crate::file::window::{Need, Window};

/// More steps than it takes to find a place in any file.
const MOST: u32 = 64;

/// A place that the notes of a file name. Times are in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cue {
    pub time: i64,
    /// Where a tag begins.
    pub at: u64,
}

/// The last entry until a time, and the one after it.
pub fn around(cues: &[Cue], time: i64) -> (Option<Cue>, Option<Cue>) {
    let next = cues.partition_point(|cue| cue.time <= time);
    let last = next.checked_sub(1).and_then(|last| cues.get(last));
    (last.copied(), cues.get(next).copied())
}

/// A search for a tag that comes shortly before a time, in a stretch that no index
/// divides.
///
/// Each step looks for a tag at the place where it should be if every second has the same
/// number of bytes. After two that hardly helped, the next one takes the middle, and then
/// every second one if need be. That bounds the number of steps for any film.
#[derive(Clone, Copy, Debug)]
pub struct Hunt {
    time: i64,
    /// Closer than this it is quicker to read on, in milliseconds and in bytes.
    near: i64,
    small: u64,
    /// A tag that comes early enough.
    low: Cue,
    /// From here on they come too late. The time is that of the first one.
    high: Cue,
    /// Where this step began to look, and the way from there to a tag.
    step: Option<(u64, Tags)>,
    /// How many steps in a row may hardly help before one takes the middle.
    patience: u32,
    /// How many did, and how many there were.
    poor: u32,
    steps: u32,
}

impl Hunt {
    /// Look between two places. The first one is that of a tag which comes early enough.
    pub fn new(time: i64, low: Cue, high: Cue) -> Self {
        Self {
            time,
            near: 2000,
            small: 256 * 1024,
            low,
            high,
            step: None,
            patience: 2,
            poor: 0,
            steps: 0,
        }
    }

    /// Look right before the second place, which will be read in any case. So a nearer
    /// look costs nothing.
    pub fn close(time: i64, low: Cue, high: Cue) -> Self {
        Self {
            near: 500,
            small: 64 * 1024,
            ..Self::new(time, low, high)
        }
    }

    /// The place from which on all tags come too late, as far as anyone knows.
    pub fn high(&self) -> Cue {
        self.high
    }

    /// The place of the tag, and its time.
    pub fn run(&mut self, window: &Window, file: &Flv) -> Result<Cue, Need> {
        loop {
            let size = self.high.at.saturating_sub(self.low.at);
            let near = self.time.saturating_sub(self.low.time) <= self.near;
            let few = size <= self.small || self.expected(self.time) <= self.small / 2;
            if near || few || self.steps >= MOST {
                return Ok(self.low);
            }
            let middle = self.poor >= self.patience;
            let guess = if middle {
                size / 2
            } else {
                // The goal is not the time itself but what is near enough.
                self.expected(self.time - self.near / 2)
            };
            let guess = self.low.at + guess.clamp(self.small / 4, size - 1);
            let begin = || (guess, Tags::between(guess, self.high.at));
            let (from, tags) = self.step.get_or_insert_with(begin);
            let found = moment(tags, window, file, self.high.at)?;
            match found {
                Some(cue) if cue.time <= self.time => self.low = cue,
                Some(cue) => (self.high.time, self.high.at) = (cue.time, *from),
                None => self.high.at = *from,
            }
            let left = self.high.at.saturating_sub(self.low.at);
            (self.poor, self.patience) = match (middle, left > size / 2) {
                (true, _) => (0, 1),
                (false, true) => (self.poor + 1, self.patience),
                (false, false) => (0, self.patience),
            };
            (self.step, self.steps) = (None, self.steps + 1);
        }
    }

    /// How many bytes behind the lower place a time should be.
    fn expected(&self, time: i64) -> u64 {
        let size = self.high.at.saturating_sub(self.low.at) as f64;
        let part = time.saturating_sub(self.low.time) as f64;
        let whole = self.high.time.saturating_sub(self.low.time) as f64;
        // Damage can turn the times around.
        let share = if whole > 0. { part / whole } else { 0.5 };
        (size * share.clamp(0., 1.)) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::super::tag::HEAD;
    use super::*;

    /// A film with a tag of so many bytes for each second, and the places of the tags.
    fn film(sizes: impl Iterator<Item = usize>) -> (Vec<u8>, Vec<Cue>) {
        let (mut bytes, mut cues) = (Vec::new(), Vec::new());
        for (second, size) in sizes.enumerate() {
            let time = second as i64 * 1000;
            let at = bytes.len() as u64;
            cues.push(Cue { time, at });
            let [_, x, y, z] = (size as u32).to_be_bytes();
            let [high, a, b, c] = (time as u32).to_be_bytes();
            bytes.extend([9, x, y, z, a, b, c, high, 0, 0, 0, 0x12]);
            bytes.resize(bytes.len() + size - 1, 0x33);
            bytes.extend((size as u32 + HEAD as u32).to_be_bytes());
        }
        (bytes, cues)
    }

    /// Look for a time, and count the reads.
    fn hunt(bytes: &[u8], end: i64, time: i64) -> (Cue, usize) {
        let size = bytes.len() as u64;
        let file = Flv {
            size,
            ..Flv::default()
        };
        let mut window = Window::new(size, 16 * 1024);
        let high = Cue {
            time: end,
            at: size,
        };
        let mut hunt = Hunt::new(time, Cue::default(), high);
        let mut reads = 0;
        loop {
            match hunt.run(&window, &file) {
                Ok(cue) => return (cue, reads),
                Err(need) => {
                    reads += 1;
                    window.fill(need, &bytes[need.offset as usize..][..need.count]);
                }
            }
        }
    }

    #[test]
    fn a_place_in_an_even_film_is_found_at_once() {
        let (bytes, cues) = film((0..1000).map(|second| 9_000 + second % 7 * 500));
        for time in [100_000, 456_789, 999_000] {
            let (cue, reads) = hunt(&bytes, 1_000_000, time);
            assert!(cues.contains(&cue));
            assert!(
                (time - 14_000..=time).contains(&cue.time),
                "{cue:?} for {time}"
            );
            assert!(reads <= 2, "{reads} for {time}");
        }
        // Close to the start there is nothing to look for.
        assert_eq!(hunt(&bytes, 1_000_000, 1_900), (cues[0], 0));
    }

    #[test]
    fn a_place_in_any_film_is_found_with_few_reads() {
        // Most of the bytes are in the last tenth.
        let sizes = (0..2000).map(|second| if second < 1800 { 300 } else { 60_000 });
        let (bytes, cues) = film(sizes);
        // The end can be wrong as well. Then the place may be further off.
        for end in [2_000_000, 9_000_000, 1_000, 0] {
            for time in [5_000, 900_000, 1_795_000, 1_810_000, 1_999_000] {
                let (cue, reads) = hunt(&bytes, end, time);
                assert!(cues.contains(&cue) && cue.time <= time);
                assert!(reads <= 20, "{reads} for {time} of {end}");
                let next = cues.iter().find(|next| next.time > time);
                let next = next.map_or(bytes.len() as u64, |next| next.at);
                let near = next - cue.at <= 512 * 1024;
                assert!(near || end != 2_000_000, "{cue:?} for {time}");
            }
        }
    }

    #[test]
    fn the_last_entry_until_a_time_counts() {
        let cue = |time| Cue {
            time,
            at: time as u64,
        };
        let cues = [cue(10), cue(20), cue(30)];
        assert_eq!(around(&cues, 9), (None, Some(cue(10))));
        assert_eq!(around(&cues, 20), (Some(cue(20)), Some(cue(30))));
        assert_eq!(around(&cues, 99), (Some(cue(30)), None));
        assert_eq!(around(&[], 9), (None, None));
    }
}
