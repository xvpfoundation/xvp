//! Find the cluster where reading should begin.

use super::ebml::{self, Elements, HEAD, uint};
use super::{id, walk};
use crate::file::window::{Need, Window};
use crate::order::{signed, sort_by_key};

/// The longest index worth reading.
pub const MAX_CUES: u64 = 8 * 1024 * 1024;

/// Closer than this, it is quicker to read on than to look for a better place.
const NEAR: i64 = 5_000_000_000;
/// A stretch of the file that is not worth dividing.
const SMALL: u64 = 256 * 1024;

/// An entry of the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cue {
    /// In nanoseconds.
    pub time: i64,
    pub track: u64,
    /// Where its cluster lies.
    pub at: u64,
}

/// Read the index at this place. It is empty if there is none, which only costs time. Places
/// in it count from `start`, and `scale` is how many nanoseconds one unit of time lasts.
pub fn index(window: &Window, at: u64, start: u64, scale: i64) -> Result<Vec<Cue>, Need> {
    let head = ebml::head(window.view(at, HEAD)?).filter(|head| head.id == id::CUES);
    let size = head.and_then(|head| Some((head.length, head.size?)));
    let Some((head, size)) = size.filter(|(_, size)| *size <= MAX_CUES) else {
        return Ok(Vec::new());
    };
    let all = window.view(at, head + size as usize)?;
    Ok(cues(&all[head..], start, scale))
}

/// The entries of an index in order of time.
pub fn cues(body: &[u8], start: u64, scale: i64) -> Vec<Cue> {
    let mut cues = Vec::new();
    for (_, point) in Elements(body).filter(|&(name, _)| name == id::CUE_POINT) {
        let time = Elements(point).find(|&(name, _)| name == id::CUE_TIME);
        let time = time.and_then(|(_, body)| i64::try_from(uint(body)).ok());
        let Some(time) = time.and_then(|time| time.checked_mul(scale)) else {
            continue;
        };
        let places = Elements(point).filter(|&(name, _)| name == id::CUE_TRACK_POSITIONS);
        for (_, place) in places {
            let find = |name| Elements(place).find(|&(id, _)| id == name);
            let (Some((_, track)), Some((_, at))) =
                (find(id::CUE_TRACK), find(id::CUE_CLUSTER_POSITION))
            else {
                continue;
            };
            let at = start.saturating_add(uint(at));
            cues.push(Cue {
                time,
                track: uint(track),
                at,
            });
        }
    }
    sort_by_key(&mut cues, |cue| signed(cue.time));
    cues
}

/// The best entry to start from: the last one of the track until then. Tracks
/// without entries share those of the others.
pub fn cue(cues: &[Cue], track: u64, time: i64) -> Option<Cue> {
    let until = &cues[..cues.partition_point(|cue| cue.time <= time)];
    let own = until.iter().rev().find(|cue| cue.track == track);
    own.or(until.last()).copied()
}

/// A search for the last cluster that begins at or before a time, in a file
/// without a usable index.
///
/// Films spread their bytes roughly evenly over time. So each step tries the place
/// where the cluster should be, or every other time the middle, which bounds the
/// number of steps for films that do not.
#[derive(Clone, Copy, Debug)]
pub struct Hunt {
    /// In nanoseconds.
    time: i64,
    /// How many nanoseconds one unit of the file lasts.
    scale: i64,
    /// A cluster that begins early enough, and when.
    low: (u64, i64),
    /// Nothing from here on begins early enough, and when that is.
    high: (u64, Option<i64>),
    /// Where this step began to look for a cluster, and where it is now.
    search: Option<(u64, u64)>,
    /// A place that may hold one.
    found: Option<u64>,
    steps: u32,
}

impl Hunt {
    /// `low` is a cluster and its time, and `high` the end of the file and, if it
    /// is known, of the film.
    pub fn new(time: i64, scale: i64, low: (u64, i64), high: (u64, Option<i64>)) -> Self {
        Self {
            time,
            scale,
            low,
            high,
            search: None,
            found: None,
            steps: 0,
        }
    }

    /// The cluster and its time.
    pub fn run(&mut self, window: &Window) -> Result<(u64, i64), Need> {
        loop {
            let (low, high) = (self.low, self.high);
            let near = self.time.saturating_sub(low.1) <= NEAR;
            if near || high.0.saturating_sub(low.0) <= SMALL || self.steps > 64 {
                return Ok(low);
            }
            let guess = self.guess();
            let (tried, from) = self.search.get_or_insert((guess, guess));
            let tried = *tried;
            if self.found.is_none() {
                self.found = walk::find(window, from, high.0)?;
            }
            let Some(at) = self.found else {
                self.settle(tried, None);
                continue;
            };
            match walk::time(window, at)?.map(|time| self.stamp(time)) {
                Some(time) if time <= self.time => {
                    self.low = (at, time);
                    self.go_on();
                }
                Some(time) => self.settle(tried, Some(time)),
                // Its name in the middle of a picture.
                None => (self.search, self.found) = (Some((tried, at + 1)), None),
            }
        }
    }

    /// Whether it has seen nothing yet of the place where it looks.
    pub fn jumps(&self) -> bool {
        self.search.is_none_or(|(tried, at)| tried == at)
    }

    // Everything from this place on is too late.
    fn settle(&mut self, tried: u64, time: Option<i64>) {
        self.high = (tried, time.or(self.high.1));
        self.go_on();
    }

    fn go_on(&mut self) {
        (self.search, self.found, self.steps) = (None, None, self.steps + 1);
    }

    fn stamp(&self, time: u64) -> i64 {
        i64::try_from(time)
            .unwrap_or(i64::MAX)
            .saturating_mul(self.scale)
    }

    fn guess(&self) -> u64 {
        let span = self.high.0 - self.low.0;
        let share = match self.high.1 {
            Some(end) if self.steps.is_multiple_of(2) && end > self.low.1 => {
                let part = self.time.saturating_sub(self.low.1) as f64;
                // A little early, since the search looks behind the place.
                (part / (end - self.low.1) as f64 - 0.02).clamp(0., 0.98)
            }
            _ => 0.5,
        };
        self.low.0 + ((span as f64 * share) as u64).clamp(4, span - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_prefers_its_own_entries() {
        let entry = |time, track, at| Cue { time, track, at };
        let cues = [
            entry(0, 1, 10),
            entry(5, 1, 20),
            entry(6, 2, 30),
            entry(9, 1, 40),
        ];
        assert_eq!(cue(&cues, 1, 7), Some(cues[1]));
        assert_eq!(cue(&cues, 2, 7), Some(cues[2]));
        assert_eq!(cue(&cues, 2, 5), Some(cues[1]));
        assert_eq!(cue(&cues, 3, 100), Some(cues[3]));
        assert_eq!(cue(&cues, 1, -1), None);
    }

    // Clusters of these sizes, one second each.
    fn film(sizes: &[usize]) -> (Vec<u8>, Vec<u64>) {
        let mut file = Vec::new();
        let mut places = Vec::new();
        for (second, &size) in sizes.iter().enumerate() {
            places.push(file.len() as u64);
            file.extend([0x1f, 0x43, 0xb6, 0x75, 0x10]);
            file.extend((size as u32).to_be_bytes().iter().skip(1));
            file.extend([0xe7, 0x84]);
            file.extend((second as u32 * 1000).to_be_bytes());
            // The name of a cluster in a picture.
            file.extend([0x1f, 0x43, 0xb6, 0x75, 0, 0]);
            file.resize(places[second] as usize + 8 + size, 0xaa);
        }
        (file, places)
    }

    fn hunt(file: &[u8], time: i64, end: Option<i64>) -> (u64, u32) {
        let size = file.len() as u64;
        let mut window = Window::new(size, 16 * 1024);
        let mut hunt = Hunt::new(time, 1_000_000, (0, 0), (size, end));
        for reads in 0.. {
            match hunt.run(&window) {
                Ok((at, _)) => return (at, reads),
                Err(need) => {
                    let from = need.offset as usize;
                    window.fill(need, &file[from..from + need.count]);
                }
            }
        }
        unreachable!()
    }

    #[test]
    fn a_hunt_ends_shortly_before_the_time() {
        const SECOND: i64 = 1_000_000_000;
        // Even, and with nearly everything at the end.
        let even = vec![100_000; 300];
        let steep: Vec<_> = (0..300).map(|i| 2_000 + i * i * 2).collect();
        for sizes in [even, steep] {
            let (file, places) = film(&sizes);
            for target in [0, 3, 17, 150, 298, 299, 500] {
                for end in [None, Some(300 * SECOND), Some(SECOND), Some(9_000 * SECOND)] {
                    let (at, reads) = hunt(&file, target * SECOND, end);
                    let found = places.binary_search(&at).expect("a real cluster") as i64;
                    let last = target.min(299);
                    // Or within what is not worth dividing.
                    let size = places[last as usize] - at;
                    assert!(
                        found <= last && (last - found <= 5 || size <= SMALL),
                        "{found} for {target} with {end:?}"
                    );
                    assert!(reads < 60, "{reads} reads for {target}");
                }
            }
        }
    }
}
