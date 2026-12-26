//! Matroska and WebM, [RFC 9559](https://www.rfc-editor.org/rfc/rfc9559).
//!
//! Such a file lists no samples in advance. Its blocks tell what they hold as they
//! come, so a cursor walks through the file and asks for the head of each block. An
//! index, if there is one, only names places to start from. Without a usable index,
//! which is how a browser records and how an interrupted recording ends, the cursor
//! looks for the right cluster itself.
//!
//! Damage costs no more than the cluster around it.

mod ebml;
mod id;
mod open;
mod seek;
#[cfg(test)]
mod tests;
mod track;
mod walk;

use super::window::{Need, READ, Window};
use super::{Kind, Sample, Step};
pub use open::Opening;
use seek::{Cue, Hunt};
use std::collections::VecDeque;
use std::sync::OnceLock;
use track::Entry;
pub(super) use track::{VP9_HEAD, describe_vp9, level_vp9, vp9, vp9_profile};
use walk::{Block, Walk};

/// How much a cursor reads at once, mostly to see the head of a block.
const PEEK: usize = 16 * 1024;
const SECOND: i64 = 1_000_000_000;
/// Closer to each other than this, two times are the same moment. Seconds come from the times
/// of samples in whole microseconds, and a float can miss those by a hair.
const HAIR: i64 = 999;
/// Sound before the wanted moment, for decoders that build on what came before.
const SETTLE: i64 = SECOND / 10;
/// How long before the wanted moment a caption can begin.
const LASTING: i64 = 10 * SECOND;
/// Pictures are stored in decoding order, so the wanted one can come this much
/// later than those after it.
const REORDERED: i64 = SECOND;
/// Further from an entry of the index, it is worth looking for a nearer cluster.
const SPARSE: i64 = 30 * SECOND;

/// Whether a file starts like one.
pub(super) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(&id::EBML.to_be_bytes())
}

/// A file as far as reading its blocks takes.
pub(super) struct Matroska {
    size: u64,
    /// The first cluster, and its time in nanoseconds.
    first: (u64, i64),
    /// Where the blocks end.
    end: u64,
    /// When the film ends, if the header tells.
    length: Option<i64>,
    /// How many nanoseconds one unit of time lasts.
    scale: i64,
    /// What it takes to read each track.
    entries: Vec<Entry>,
    /// Where its body begins, from which the places in an index count.
    start: u64,
    /// Where the index lies.
    index: Option<u64>,
    /// The index in order of time. The first cursor that needs it reads it for all.
    cues: OnceLock<Vec<Cue>>,
}

enum Phase {
    /// Choose where to begin.
    Approach,
    /// Read the index.
    Index(u64),
    /// See whether the index tells the truth.
    Check(Cue),
    /// Find a place without it.
    Hunt(Hunt),
    /// Find the picture to begin with.
    Scan(Box<Scan>),
    /// Read on, from this block if there is one.
    Run(Walk, Option<Block>),
}

/// A search for the last independent picture until a moment.
struct Scan {
    walk: Walk,
    /// When its first cluster begins.
    from: i64,
    /// It began with the first cluster, so there is nothing before.
    whole: bool,
    /// A picture from then on is the last one, says the index.
    enough: Option<i64>,
    /// The first block of the track, and the best one to begin with.
    first: Option<Walk>,
    best: Option<Walk>,
}

/// A position in one track.
pub(super) struct Cursor {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    /// The moment to show or to hear, in nanoseconds.
    goal: i64,
    /// The moment to look for. It moves back until there is a picture to begin with.
    aim: i64,
    /// How long before that moment to look for captions.
    lead: i64,
    /// Whether to give captions that are over by then, because later ones need them.
    builds_up: bool,
    /// How far it moved the last time.
    back: i64,
    /// The index sent it to a wrong place.
    lost: bool,
    /// Frames of the last block.
    frames: VecDeque<Sample>,
    /// The time of the last block of any track.
    reached: Option<i64>,
}

impl Cursor {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
    }

    /// Do not look for captions that began longer ago than this.
    pub fn lead(&mut self, seconds: f64) {
        self.lead = ((seconds * 1e9) as i64).clamp(0, LASTING);
    }

    /// Give captions that are over as well.
    pub fn build_up(&mut self) {
        self.builds_up = true;
    }

    /// Whether it still looks for its place. A cluster can be long, so a search that found
    /// nothing at a place needs what follows on it.
    pub fn is_hunting(&self) -> bool {
        match &self.phase {
            Phase::Index(_) => true,
            Phase::Hunt(hunt) => hunt.jumps(),
            _ => false,
        }
    }

    /// How far the file has been read, in nanoseconds.
    pub fn reached(&self) -> Option<i64> {
        self.reached
    }
}

impl Matroska {
    /// Start reading a track so that this second can be shown or heard.
    pub fn cursor(&self, index: usize, seconds: f64) -> Option<Cursor> {
        self.entries.get(index)?;
        let goal = (seconds * 1e9 + HAIR as f64) as i64;
        Some(Cursor {
            window: Window::new(self.size, PEEK),
            need: None,
            phase: Phase::Approach,
            goal,
            aim: goal,
            lead: LASTING,
            builds_up: false,
            back: 0,
            lost: false,
            frames: VecDeque::new(),
            reached: None,
        })
    }

    /// The next sample of a track.
    pub fn next(&self, index: usize, kind: Kind, cursor: &mut Cursor) -> Step<Option<Sample>> {
        let Some(entry) = self.entries.get(index) else {
            return Step::Done(None);
        };
        loop {
            if let Some(sample) = cursor.frames.pop_front() {
                return Step::Done(Some(sample));
            }
            match self.step(entry, kind, cursor) {
                Ok(true) => {}
                Ok(false) => return Step::Done(None),
                Err(need) => {
                    cursor.need = Some(need);
                    let Need { offset, count, .. } = need;
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // One step of a cursor. False at the end of the track.
    fn step(&self, entry: &Entry, kind: Kind, cursor: &mut Cursor) -> Result<bool, Need> {
        let window = &cursor.window;
        let begin = |(at, from): (u64, i64), enough| match kind {
            Kind::Video => Phase::Scan(Box::new(Scan {
                walk: Walk::new(at, self.end),
                from,
                whole: at == self.first.0,
                enough,
                first: None,
                best: None,
            })),
            _ => Phase::Run(Walk::new(at, self.end), None),
        };
        cursor.phase = match &mut cursor.phase {
            Phase::Approach => {
                let time = cursor.aim.saturating_sub(match kind {
                    Kind::Video => 0,
                    Kind::Audio => SETTLE.max(entry.settle),
                    _ => cursor.lead,
                });
                let cues = self.cues.get().filter(|_| !cursor.lost);
                let cue = cues.and_then(|cues| seek::cue(cues, entry.number, time));
                let index = self.index.filter(|_| self.cues.get().is_none());
                if time <= self.first.1.saturating_add(HAIR) {
                    // No picture comes before the first one. After a step back there may be
                    // later ones to begin with.
                    begin(self.first, (cursor.back == 0).then_some(self.first.1))
                } else if let Some(at) = index {
                    // All of it is needed.
                    cursor.window.stride(READ);
                    Phase::Index(at)
                } else if let Some(cue) = cue {
                    Phase::Check(cue)
                } else {
                    let end = (self.end, self.length);
                    Phase::Hunt(Hunt::new(time, self.scale, self.first, end))
                }
            }
            Phase::Index(at) => {
                let cues = seek::index(window, *at, self.start, self.scale)?;
                self.cues.get_or_init(|| cues);
                // An index can be large, and this is done with it.
                cursor.window = Window::new(self.size, PEEK);
                Phase::Approach
            }
            Phase::Check(cue) => {
                if walk::time(window, cue.at)?.is_none() {
                    cursor.lost = true;
                    Phase::Approach
                } else if cursor.aim.saturating_sub(cue.time) > SPARSE {
                    let end = (self.end, self.length);
                    Phase::Hunt(Hunt::new(cursor.aim, self.scale, (cue.at, cue.time), end))
                } else {
                    // After a step back there may be later pictures to begin with.
                    let own = cue.track == entry.number && cursor.back == 0;
                    begin((cue.at, cue.time), own.then_some(cue.time))
                }
            }
            Phase::Hunt(hunt) => {
                let found = hunt.run(window)?;
                begin(found, None)
            }
            Phase::Scan(scan) => {
                let found = scan.run(window, entry, self.scale, cursor.goal)?;
                if let Some(walk) = found.or(scan.first.filter(|_| scan.whole)) {
                    Phase::Run(walk, None)
                } else if scan.whole {
                    return Ok(false);
                } else {
                    cursor.back = cursor.back.saturating_mul(2).max(5 * SECOND);
                    cursor.aim = scan.from.min(cursor.aim).saturating_sub(cursor.back);
                    Phase::Approach
                }
            }
            Phase::Run(walk, next) => {
                if next.is_none() {
                    *next = walk.next(window)?;
                }
                let Some(block) = *next else {
                    return Ok(false);
                };
                if block.track == entry.number {
                    let from = match kind {
                        Kind::Video => i64::MIN,
                        Kind::Audio => cursor.goal.saturating_sub(SETTLE.max(entry.settle)),
                        _ if cursor.builds_up => i64::MIN,
                        _ => cursor.goal,
                    };
                    let samples = self.samples(&block, entry, window)?;
                    let late = |sample: &Sample| {
                        // Nobody knows how long a frame without a duration lasts.
                        sample.duration == 0
                            || sample.time.saturating_add_unsigned(sample.duration) > from
                    };
                    cursor.frames.extend(samples.into_iter().filter(late));
                }
                cursor.reached = block.time.checked_mul(self.scale);
                *next = None;
                return Ok(true);
            }
        };
        Ok(true)
    }

    // The frames of a block with a time each.
    fn samples(&self, block: &Block, entry: &Entry, window: &Window) -> Result<Vec<Sample>, Need> {
        let frames = block.frames(window)?;
        let Some(start) = block.time.checked_mul(self.scale) else {
            return Ok(Vec::new());
        };
        let start = start.saturating_sub(entry.delay);
        let count = frames.len() as u64;
        let whole = block
            .duration
            .map(|time| time.saturating_mul(self.scale as u64));
        // What the block says is rounded, so it only counts if nothing else does.
        let step = if entry.frame > 0 {
            entry.frame
        } else {
            whole.unwrap_or(0) / count.max(1)
        };
        let duration = whole.filter(|_| count == 1).unwrap_or(step);
        let sample = |(i, frame): (usize, std::ops::Range<u64>)| {
            Some(Sample {
                offset: frame.start,
                size: (frame.end - frame.start).try_into().ok()?,
                time: start.checked_add_unsigned(step.checked_mul(i as u64)?)?,
                duration: duration.min(i64::MAX as u64 / 4),
                key: block.key,
                more: false,
            })
        };
        Ok(frames.into_iter().enumerate().filter_map(sample).collect())
    }
}

impl Scan {
    fn run(
        &mut self,
        window: &Window,
        entry: &Entry,
        scale: i64,
        goal: i64,
    ) -> Result<Option<Walk>, Need> {
        while let Some(block) = self.walk.next(window)? {
            let time = block.time.saturating_mul(scale);
            if time.saturating_sub(goal) > REORDERED && (self.first.is_some() || !self.whole) {
                break;
            }
            if block.track != entry.number {
                continue;
            }
            let here = self.walk.again();
            self.first.get_or_insert(here);
            if block.key {
                // The next one to begin with is later as well.
                if time.saturating_sub(entry.delay) > goal {
                    break;
                }
                self.best = Some(here);
                if self.enough.is_some_and(|enough| time >= enough) {
                    break;
                }
            }
        }
        Ok(self.best)
    }
}
