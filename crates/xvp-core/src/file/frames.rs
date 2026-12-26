//! Files that are nothing but frames of sound in a row: MP3 and the older layers of MPEG
//! audio, AAC with a head on each frame (ADTS), AC-3, E-AC-3 and AMR.
//!
//! Only AMR has a name at its start. Everywhere else the reader knows its files by several
//! heads that follow each other, and declines whatever could be something else. It also
//! declines MP3 at a speed that has no number, because no device decodes that.
//!
//! No such file says when something is heard. Frames of one file all last equally long, so
//! their number is their time, and to know that number takes all frames before it. That is
//! cheap where the bytes are already here or on this device. Otherwise there are shortcuts:
//!
//! - **Exact** is everything from the start on, and what is no more than a quarter of a
//!   megabyte away from that. The same goes for all of a file with a constant speed, since
//!   every place can be worked out, and for one with the table of Fraunhofer's encoders,
//!   which has the places of frames. On this device 64 megabytes take no time, so nearly
//!   every place is exact.
//! - **An estimate** is any other place in a file with a changing speed. The table of
//!   contents by Xing and LAME counts in 256ths of the file, which is a second in four
//!   minutes. Without one the reader takes the speed of the first quarter of a megabyte for
//!   all of the file.
//! - The length is exact with a table, with a constant speed, and if the first read or, on
//!   this device, one more has all of the sound. Otherwise it is an estimate as well. On
//!   this device, that is made of the speed in up to 32 places.
//!
//! After an estimate, a cursor counts on from frame to frame, so its times never contradict
//! each other. The file remembers where they were. So a short way back, or a second cursor
//! that goes on where the first one stopped, stays on the same clock.
//!
//! MP3 begins with silence, since its encoders need a start, and LAME says how much. That
//! lies before zero, as in MP4. The one at the end is cut off from the last frames.

mod draft;
mod guide;
mod head;
mod open;
mod passing;
mod start;
mod table;
mod tags;
mod tail;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_damage;
#[cfg(test)]
mod tests_seek;
mod walk;

use super::window::{Need, READ, Window};
use super::{Sample, Step};
use guide::Guide;
pub use open::Opening;
pub use passing::{Passing, Run, Unit};
pub(super) use start::is;
use std::sync::{Mutex, PoisonError};
use walk::{Found, Ground, Mark, Pace, Walk};

/// How much a cursor reads at once to see the next heads.
const PEEK: usize = 4 * 1024;
/// How many bytes to go through for an exact time, on this device and elsewhere. Elsewhere
/// it is one read, and often those bytes are there already.
const NEARBY: u64 = 64 * 1024 * 1024;
const AWAY: u64 = READ as u64;
/// How far apart the places are that a file remembers.
const APART: u64 = 16 * 1024;
/// How near the end the frames are that can hold the silence there.
const LAST: u64 = 16 * 1024;

/// The places of frames that cursors came by.
struct Known {
    /// Those with the number of their frame, from the first one on.
    exact: Vec<Mark>,
    /// Those of the last cursor that began with an estimate, how far it got and its number.
    last: Vec<Mark>,
    reached: i64,
    run: u64,
}

/// The last mark until a moment.
fn before(marks: &[Mark], time: i64) -> Option<Mark> {
    let next = marks.partition_point(|mark| mark.time <= time);
    marks.get(next.checked_sub(1)?).copied()
}

/// Remember a mark if it is far enough from the others.
fn keep(marks: &mut Vec<Mark>, mark: Mark) {
    if marks
        .last()
        .is_none_or(|last| mark.at.saturating_sub(last.at) >= APART)
    {
        marks.push(mark);
    }
}

impl Known {
    fn new(frames: &[Mark]) -> Mutex<Self> {
        let mut exact = Vec::new();
        for mark in frames {
            keep(&mut exact, *mark);
        }
        Mutex::new(Self {
            exact,
            last: Vec::new(),
            reached: i64::MIN,
            run: 0,
        })
    }
}

/// How a cursor finds its first frame.
#[derive(Clone, Copy)]
enum Phase {
    /// Look for the next one from here on. The guide tells its time.
    Find(u64),
    /// It is there, and the others follow.
    Walk,
}

/// A position in the sound.
pub(super) struct Cursor {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    walk: Walk,
    /// The frame that it is at, while what follows is still to be seen.
    found: Option<Found>,
    /// Frames that are over by then are not for the decoder.
    from: i64,
    /// The number of its clock. None if that is exact.
    run: Option<u64>,
    /// The last place that the file remembers of it.
    kept: Option<u64>,
}

impl Cursor {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
    }
}

/// A file as far as reading its samples takes.
pub(super) struct Frames {
    size: u64,
    ground: Ground,
    /// The mean speed at the start.
    pace: Pace,
    guide: Guide,
    /// How many ticks of silence come last.
    silence: u64,
    /// How many ticks a decoder needs until it is settled.
    settle: i64,
    /// How many bytes to go through for an exact time.
    most: u64,
    known: Mutex<Known>,
}

impl Frames {
    /// The short name of the format, as FFmpeg spells it.
    pub fn format(&self) -> &'static str {
        self.ground.sound.format()
    }

    /// When the sound ends, in ticks.
    fn end(&self) -> i64 {
        let last = self.guide.last();
        if last.at > self.size {
            // The rest of the file did not arrive, and so the last frame can lack its end.
            let half = self.pace.bytes(i64::from(self.ground.sound.samples / 2));
            self.guide.time(self.size.saturating_sub(half))
        } else {
            last.time.saturating_sub_unsigned(self.silence)
        }
    }

    /// See [`File::seek`](super::File::seek).
    pub fn cursor(&self, seconds: f64) -> Cursor {
        let ticks = (seconds * f64::from(self.ground.sound.rate)).floor() as i64;
        let from = ticks.saturating_sub(self.settle);
        let (phase, start, run) = self.way(from);
        let walk = Walk::new(start);
        Cursor {
            window: Window::new(self.size, self.stride(&walk, from, 0)),
            need: None,
            phase,
            walk,
            found: None,
            from,
            run,
            kept: None,
        }
    }

    /// About how many bytes there are from a mark to a moment.
    fn length(&self, mark: Mark, time: i64) -> u64 {
        self.pace.bytes(time.saturating_sub(mark.time))
    }

    /// Where to begin so that everything from a moment on is found, and on which clock.
    fn way(&self, from: i64) -> (Phase, Mark, Option<u64>) {
        let first = self.guide.first();
        if from <= first.time {
            return (Phase::Walk, first, None);
        }
        if self.guide.even.is_some() {
            let time = self.guide.whole(from);
            // Where a frame would not have a whole number of bytes, it lies a step off.
            let place = self.guide.place(time);
            let low = place.saturating_sub(self.ground.sound.step());
            let at = low.max(first.at).min(self.ground.end);
            return (Phase::Find(at), Mark { at, time }, None);
        }
        let is_short = |mark: &Mark| self.length(*mark, from) <= self.most;
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        // Stay on the clock of what was heard last.
        if let Some(mark) = before(&known.last, from).filter(|_| from < known.reached) {
            return (Phase::Walk, mark, Some(known.run));
        }
        (known.last, known.reached) = (Vec::new(), i64::MIN);
        known.run += 1;
        if let Some(mark) = before(&known.exact, from).filter(is_short) {
            return (Phase::Walk, mark, None);
        }
        let mark = Some(self.guide.before(from));
        let mark = mark.filter(|mark| self.guide.sharp && is_short(mark));
        let mark = mark.unwrap_or_else(|| {
            // The place lies within a frame, and only the next one can be found.
            let time = from.saturating_sub(2 * i64::from(self.ground.sound.samples));
            let at = self.guide.place(time);
            Mark { at, time }
        });
        (Phase::Find(mark.at), mark, Some(known.run))
    }

    /// The next sample.
    pub fn next(&self, cursor: &mut Cursor) -> Step<Option<Sample>> {
        loop {
            match self.sample(cursor) {
                Ok(Some(None)) => {}
                Ok(sample) => return Step::Done(sample.flatten()),
                Err(need) => {
                    let Need { offset, count, .. } = need;
                    cursor.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    /// The next frame, if it is for the decoder.
    fn sample(&self, cursor: &mut Cursor) -> Result<Option<Option<Sample>>, Need> {
        if cursor.found.is_none() {
            cursor.found = self.step(cursor)?;
        }
        let Some(found) = cursor.found else {
            return Ok(None);
        };
        let duration = self.heard(&cursor.window, &found)?;
        cursor.found = None;
        self.remember(cursor, &found);
        let Found { start, end, head } = found;
        let size = u32::try_from(end.at - start.at).unwrap_or(u32::MAX);
        let sample = Sample {
            offset: start.at + u64::from(head),
            size: size.saturating_sub(head),
            time: start.time,
            duration,
            key: true,
            more: false,
        };
        Ok(Some(
            (duration > 0 && end.time > cursor.from).then_some(sample),
        ))
    }

    /// How many ticks of a frame are heard. The rest is silence that an encoder added at the
    /// end. How many frames follow tells how much, wherever the clock of the cursor stands.
    fn heard(&self, window: &Window, found: &Found) -> Result<u64, Need> {
        let (Found { start, end, .. }, Ground { sound, stop, .. }) = (*found, self.ground);
        let all = end.time.abs_diff(start.time);
        let rest = stop.saturating_sub(end.at);
        // Nobody knows how much of another file is silence that somebody put behind this one.
        if self.silence == 0 || start.at >= stop || rest > LAST {
            return Ok(all);
        }
        let mut data = window.view(end.at, rest as usize)?;
        let mut after = 0;
        while after < self.silence && !data.is_empty() {
            let Some(frame) = sound.read(data) else {
                // Damaged ones last as long as the others.
                after += self
                    .pace
                    .time(data.len() as u64, sound.samples)
                    .unsigned_abs();
                break;
            };
            after += u64::from(frame.samples);
            data = data.get(frame.size as usize..).unwrap_or_default();
        }
        Ok(all.saturating_sub(self.silence.saturating_sub(after)))
    }

    /// How much to read at once. The bytes on the way to the first frame for the decoder come
    /// together, and some more, because the speed can change. So does a place without sound,
    /// and the end, if that shows how much of it is silence.
    fn stride(&self, walk: &Walk, from: i64, strayed: u64) -> usize {
        let way = self.length(walk.next, from);
        let rest = self.ground.stop.saturating_sub(walk.next.at);
        let last = match self.silence {
            1.. if rest.saturating_sub(way) <= LAST => rest.saturating_add(PEEK as u64),
            _ => 0,
        };
        let ahead = way.saturating_add(way / 4).max(strayed).max(last);
        usize::try_from(ahead).unwrap_or(READ).clamp(PEEK, READ)
    }

    /// The next frame, wherever the cursor is.
    fn step(&self, cursor: &mut Cursor) -> Result<Option<Found>, Need> {
        let Cursor { window, walk, .. } = cursor;
        if let Phase::Find(from) = cursor.phase {
            let strayed = walk.next.at.saturating_sub(from);
            window.stride(self.stride(walk, cursor.from, strayed));
            if walk.find(window, &self.ground, from)? {
                walk.next.time = self.guide.time(walk.next.at);
            } else {
                walk.next.at = self.ground.end;
            }
            cursor.phase = Phase::Walk;
        }
        window.stride(self.stride(walk, cursor.from, walk.strayed()));
        walk.next(window, &self.ground)
    }

    /// Remember where a frame is, so that another cursor can start there.
    fn remember(&self, cursor: &mut Cursor, found: &Found) {
        let Found { start, end, .. } = *found;
        let is_near = |kept: u64| start.at.saturating_sub(kept) < APART;
        let is_near = cursor.kept.is_some_and(is_near);
        if self.guide.even.is_some() || is_near && cursor.run.is_none() {
            return;
        }
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if cursor.run.is_none() {
            keep(&mut known.exact, start);
        } else if cursor.run == Some(known.run) {
            keep(&mut known.last, start);
            known.reached = known.reached.max(end.time);
        }
        cursor.kept = Some(start.at);
    }
}
