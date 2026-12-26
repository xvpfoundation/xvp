//! Find out how long the sound is, where the header does not say so.

use super::frame::Info;
use super::walk::{self, Walk};
use super::{Clock, Point};
use crate::file::window::{Need, READ, Window};

/// The least to read at once.
const PEEK: usize = 32 * 1024;
/// How often to read, each time further from the end unless a frame is very long.
const MAX_READS: usize = 8;

/// A look for the last frame.
pub struct Last {
    first: Point,
    /// Where the sound ends, as far as it is known.
    end: u64,
    /// Where the walk begins. There is none before the first read.
    from: u64,
    walk: Option<Walk>,
    reads: usize,
    /// The first sample behind the frames so far. Zero if there was none.
    time: u64,
}

impl Last {
    /// Start with the first frame and the length of the file.
    pub fn new(first: Point, size: u64, info: &Info) -> Self {
        Self {
            first,
            end: size,
            from: size.saturating_sub(tail(info) as u64).max(first.at),
            walk: None,
            reads: 0,
            time: 0,
        }
    }

    /// The end of the sound. Its time is zero if no frame ends near there.
    pub fn find(&mut self, window: &Window, info: &Info, clock: Clock) -> Result<Point, Need> {
        match self.look(window, info, clock) {
            Err(need) if self.reads < MAX_READS => {
                self.reads += 1;
                Err(need)
            }
            _ => Ok(Point {
                at: self.end,
                time: self.time,
            }),
        }
    }

    fn look(&mut self, window: &Window, info: &Info, clock: Clock) -> Result<(), Need> {
        loop {
            let Some(walk) = &mut self.walk else {
                // Tags and the last frame in one read, unless the tags are long.
                window.view(self.from, tail(info))?;
                self.end = walk::end(window)?.max(self.first.at);
                if self.end < self.from.saturating_add(2 * info.longest(info.most)) {
                    self.from = self.before(self.end, info);
                }
                self.walk = Some(Walk::new(self.from, self.end, true));
                continue;
            };
            if walk.at() == self.from {
                let count = usize::try_from(walk.reach() - self.from).unwrap_or(READ);
                window.view(self.from, count.min(READ))?;
            }
            if let Some(frame) = walk.next(window, info)? {
                self.time = clock.time(&frame.head) + u64::from(frame.head.samples);
            } else if self.time > 0 || self.from == self.first.at {
                return Ok(());
            } else {
                // Something else lies there. A frame can go on beyond the place where the
                // last look began.
                let to = self.from.saturating_add(info.longest(info.most));
                self.from = self.before(self.from, info);
                self.walk = Some(Walk::new(self.from, to.min(self.end), to >= self.end));
            }
        }
    }

    fn before(&self, at: u64, info: &Info) -> u64 {
        at.saturating_sub(tail(info) as u64).max(self.first.at)
    }
}

/// How much of the end is likely to hold a whole frame.
fn tail(info: &Info) -> usize {
    let frames = 2 * info.longest(info.most) + 1024;
    usize::try_from(frames).unwrap_or(READ).clamp(PEEK, READ)
}
