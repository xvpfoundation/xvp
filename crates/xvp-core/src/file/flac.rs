//! FLAC as a file of its own: RFC 9639.
//!
//! Such a file begins with a few blocks that describe the sound, and then comes one frame
//! after the other. A frame has the number of its first sample, or its own one if all
//! frames have equally many. So it tells when it is heard, but nothing tells where it
//! ends. A [`Walk`] finds out.
//!
//! A few files have an index, usually with an entry for every ten seconds. Without one, a
//! seek looks at some places on the way to the right one, see [`Hunt`]. Either way the
//! frames themselves tell their times, so an index that is wrong only takes longer.
//!
//! A frame does not need the ones before it. Yet reading begins shortly before the wanted
//! moment, as for all other sound.

mod comments;
mod frame;
mod last;
mod open;
mod seek;
#[cfg(test)]
mod tests;
mod walk;

use super::id3::Id3;
use super::window::{Need, READ, Window};
use super::{Sample, Step, Track, wave};
use frame::{Head, Info};
pub use open::Opening;
use seek::{Hunt, Move, NEAR, Point};
use walk::{Frame, Walk};

/// Sound before the wanted moment, as from every other format.
const SETTLE: f64 = 0.1;
/// The first bytes of a file.
const MARK: &[u8] = b"fLaC";

/// Whether a file begins like this. Some have a tag of the kind ID3 in front. As long as its
/// end is not here, nobody can tell, because other files have such tags as well.
pub(super) fn is(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while let Some(tag) = Id3::new(rest, 0) {
        let end = usize::try_from(tag.end).ok();
        let Some(more) = end.and_then(|end| rest.get(end..)) else {
            return false;
        };
        rest = more;
    }
    rest.starts_with(MARK)
}

/// Say which speaker each channel is for, if the blocks behind the first one do. Other files
/// that hold FLAC have the same blocks.
pub(super) fn place(track: &mut Track, mut blocks: &[u8]) {
    while let &[kind, a, b, c, ref rest @ ..] = blocks {
        let size = u32::from_be_bytes([0, a, b, c]) as usize;
        let Some((body, next)) = rest.split_at_checked(size) else {
            return;
        };
        if kind & 0x7f == 4
            && let Some(speakers) = comments::speakers(body)
        {
            wave::place(track, speakers);
        }
        blocks = next;
    }
}

/// What the numbers of the frames count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clock {
    Samples,
    /// Frames with so many samples each.
    Frames(u32),
}

impl Clock {
    /// By the first frame. None if nobody can tell.
    fn new(info: &Info, first: &Frame) -> Option<Self> {
        let Frame { head, next, .. } = first;
        if head.variable {
            return Some(Self::Samples);
        }
        let step = next.and_then(|next| next.number.checked_sub(head.number));
        match step {
            Some(1) => Some(Self::Frames(head.samples)),
            // The first encoders did not say so when they counted samples.
            Some(step) if step == head.samples.into() => Some(Self::Samples),
            // A single frame, or some are missing.
            _ if info.least == info.most => Some(Self::Frames(info.most)),
            _ => (head.number == 0 && next.is_none()).then_some(Self::Samples),
        }
    }

    /// The first sample of a frame.
    fn time(self, head: &Head) -> u64 {
        match self {
            Self::Samples => head.number,
            Self::Frames(samples) => head.number * u64::from(samples),
        }
    }
}

/// A file as far as reading its samples takes.
pub(super) struct Flac {
    info: Info,
    clock: Clock,
    /// The first frame, and the end of the file.
    start: Point,
    end: Point,
    /// What the file says about the places of some frames.
    index: Vec<Point>,
    /// The usual length of a frame.
    frame: u64,
}

/// A position in the sound.
pub(super) struct Cursor {
    window: Window,
    need: Option<Need>,
    walk: Walk,
    /// The search for the first frame, as long as it goes on.
    hunt: Option<Hunt>,
    /// Where the walk began, and up to where one read is better than several. Only the
    /// search needs them.
    from: u64,
    until: u64,
}

impl Cursor {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
    }

    // The next frame of the walk.
    fn frame(&mut self, info: &Info) -> Result<Option<Frame>, Need> {
        let frame = self.walk.next(&self.window, info);
        if frame.is_err() && self.hunt.is_some() {
            let at = self.walk.at();
            if at >= self.until {
                // The way is longer than it seemed. So go as far again as this walk came.
                self.until = at.saturating_add(at - self.from);
            }
            let count = usize::try_from(self.until - at).unwrap_or(READ);
            self.window.view(at, count.min(READ))?;
        }
        frame
    }
}

impl Flac {
    /// See [`File::seek`](super::File::seek).
    pub fn cursor(&self, track: &Track, seconds: f64) -> Cursor {
        // Whatever comes before the start is the start.
        let goal = ((seconds - SETTLE) * f64::from(track.scale)) as u64;
        let mut hunt = Hunt::new(goal, self.start, self.end, self.frame);
        let first = hunt.start(&self.index);
        let mut cursor = Cursor {
            window: Window::new(self.end.at, self.ahead()),
            need: None,
            walk: Walk::new(self.start.at, self.end.at, true),
            hunt: Some(hunt),
            from: 0,
            until: 0,
        };
        self.go(&mut cursor, first);
        cursor
    }

    // How much to read at once.
    fn ahead(&self) -> usize {
        let frames = usize::try_from(3 * self.frame).unwrap_or(READ);
        frames.clamp(READ / 16, READ / 2)
    }

    // Do what the search says.
    fn go(&self, cursor: &mut Cursor, next: Move) {
        let end = self.end.at;
        let ahead = self.ahead() as u64;
        let goal = cursor.hunt.as_ref().map_or(0, Hunt::place);
        cursor.until = goal.saturating_add(ahead);
        match next {
            Move::Look(from) => {
                // Two frames are enough to see a whole one, if nothing is damaged.
                let far = 2 * self.info.longest(self.info.most) + ahead;
                let to = from.saturating_add(far).min(end);
                (cursor.walk, cursor.from) = (Walk::new(from, to, to == end), from);
                // The goal is too far away for one read. So a frame is all there is to see.
                if cursor.until - from > NEAR {
                    cursor.until = from + ahead;
                }
            }
            Move::Walk(from) => {
                (cursor.walk, cursor.from) = (Walk::new(from, end, true), from);
            }
            Move::Stay => cursor.walk.extend(end),
            Move::Take => {
                cursor.walk.extend(end);
                cursor.hunt = None;
            }
        }
    }

    /// The next sample of the only track.
    pub fn next(&self, cursor: &mut Cursor) -> Step<Option<Sample>> {
        loop {
            let frame = match cursor.frame(&self.info) {
                Ok(frame) => frame,
                Err(need) => {
                    let Need { offset, count, .. } = need;
                    cursor.need = Some(need);
                    return Step::Read { offset, count };
                }
            };
            let time = frame.map_or(0, |frame| self.clock.time(&frame.head));
            if let Some(hunt) = &mut cursor.hunt {
                let point = frame.map(|frame| Point { at: frame.at, time });
                let next = hunt.go_on(point, frame.map_or(0, |frame| frame.head.samples));
                self.go(cursor, next);
                if next != Move::Take {
                    continue;
                }
            }
            return Step::Done(frame.map(|frame| Sample {
                offset: frame.at,
                size: frame.size,
                time: time as i64,
                duration: frame.head.samples.into(),
                key: true,
                more: false,
            }));
        }
    }
}
