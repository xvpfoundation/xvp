//! Find the fragment where reading should begin.

use super::{Pieces, fragment};
use crate::file::window::{Need, Window};

/// Closer than this, it is quicker to read on than to look for a better place, in seconds.
const NEAR: f64 = 5.;
/// A stretch of the file that is not worth dividing.
const SMALL: u64 = 256 * 1024;
/// How much to look at in one step for the name of a fragment.
const SEARCH: usize = 64 * 1024;
/// A length and a name, and the same again for the first box in a fragment.
const NAMES: usize = 16;

/// A fragment, and when it begins in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    pub time: f64,
    pub at: u64,
}

/// Look for a fragment that begins before `end`. The place to look moves on with every read.
pub fn find(window: &Window, at: &mut u64, end: u64) -> Result<Option<u64>, Need> {
    while *at < end {
        let data = window.view(*at, SEARCH)?;
        let mut places = data.windows(NAMES);
        if let Some(found) =
            places.position(|part| &part[4..8] == b"moof" && &part[12..] == b"mfhd")
        {
            let found = *at + found as u64;
            return Ok((found < end).then_some(found));
        }
        if data.len() < SEARCH {
            break;
        }
        // The names can lie across two reads.
        *at += (data.len() - NAMES + 1) as u64;
    }
    Ok(None)
}

/// A search for the last fragment that begins at or before a time, in a file without a
/// usable index. It goes about it like the one for Matroska.
pub struct Hunt {
    time: f64,
    /// How many bytes a fragment usually has.
    usual: u64,
    /// A fragment that begins early enough.
    low: Mark,
    /// Nothing from here on begins early enough.
    high: Mark,
    /// Where this step began to look for a fragment, and where it is now.
    search: Option<(u64, u64)>,
    steps: u32,
}

impl Hunt {
    pub fn new(time: f64, usual: u64, low: Mark, high: Mark) -> Self {
        Self {
            time,
            usual,
            low,
            high,
            search: None,
            steps: 0,
        }
    }

    /// Whether it has seen nothing yet of the place where it looks.
    pub fn jumps(&self) -> bool {
        self.search.is_none_or(|(tried, at)| tried == at)
    }

    pub fn run(&mut self, pieces: &Pieces, window: &Window) -> Result<Mark, Need> {
        loop {
            let (low, high) = (self.low, self.high);
            let near = self.time - low.time <= NEAR;
            if near || high.at.saturating_sub(low.at) <= SMALL || self.steps > 64 {
                return Ok(low);
            }
            let guess = self.guess();
            let (tried, at) = self.search.get_or_insert((guess, guess));
            let tried = *tried;
            let Some(found) = find(window, at, high.at)? else {
                self.settle(tried, None);
                continue;
            };
            *at = found;
            let Some(time) = pieces.time(window, found)? else {
                // Its name in the middle of a picture.
                *at += 1;
                continue;
            };
            if time <= self.time {
                self.low = Mark { time, at: found };
                (self.search, self.steps) = (None, self.steps + 1);
            } else {
                self.settle(tried, Some(time));
            }
        }
    }

    // Everything from this place on is too late.
    fn settle(&mut self, tried: u64, time: Option<f64>) {
        let time = time.unwrap_or(self.high.time);
        self.high = Mark { time, at: tried };
        (self.search, self.steps) = (None, self.steps + 1);
    }

    // Films spread their bytes roughly evenly over time. Every other step tries the middle,
    // which bounds the number of steps for those that do not.
    fn guess(&self) -> u64 {
        let span = self.high.at - self.low.at;
        let place = if self.steps.is_multiple_of(2) && self.high.time > self.low.time {
            let part = (self.time - self.low.time) / (self.high.time - self.low.time);
            // A little early, since the search looks behind the place.
            ((span as f64 * part) as u64).saturating_sub(self.usual)
        } else {
            span / 2
        };
        self.low.at + place.clamp(8, span - 1)
    }
}

impl Pieces {
    // When the fragment at a place begins. None if there is none.
    fn time(&self, window: &Window, at: u64) -> Result<Option<f64>, Need> {
        let mut next = at;
        match fragment(window, &mut next)? {
            Some((start, end)) if next == at => {
                let found = self.list(window, at, start, end)?;
                Ok(found.map(|(_, begin)| begin))
            }
            _ => Ok(None),
        }
    }
}
