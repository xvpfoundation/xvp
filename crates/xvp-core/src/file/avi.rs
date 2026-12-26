//! AVI, with the extensions of OpenDML for files beyond a gigabyte.
//!
//! Such a file ends with an index of all its chunks, so a cursor knows where to read
//! without looking. A file without an index is declined: it was cut short.
//!
//! The format has no times. A stream counts its chunks or its bytes, and says how long
//! one of them lasts:
//!
//! - The time of a picture is its number times that length. An empty chunk repeats the
//!   picture before it, so it uses up its time but is no sample. Some files have a fine
//!   clock and many empty chunks between their pictures.
//! - Sound with a variable bitrate counts chunks, and each is one frame.
//! - Other sound counts bytes. Its frames are cut at any place, so a sample can be only
//!   a part of a frame, see [`Sample::more`](super::Sample::more). The bytes before a
//!   frame only tell about when it begins, so frames in a row follow each other without
//!   a gap, as long as that stays near the stated time.
//!
//! That makes the count of a picture its decoding time. For H.264 the reader works out
//! when each picture is shown, since decoders expect that. For MPEG-4 it does not:
//! **the time of a sample is its decoding time**. A decoder has to hand these times out
//! again in the order in which it shows the pictures, as the one of XVP does. Two
//! pictures in one chunk with a tiny one after them, which some writers do for old
//! players, also stay as they are.

pub(super) mod frames;
pub(super) mod index;
mod mpeg4;
mod open;
pub(super) mod order;
pub(super) mod riff;
#[cfg(test)]
mod tests;
mod track;

use super::window::{Need, Window};
use super::{Kind, Sample, Step, Track};
use crate::order::sort_by_key;
use frames::{Cutter, Place};
pub(super) use frames::{Kind as Frames, read as frame};
use index::Chunk;
pub use open::Opening;
pub(super) use open::tags;
use order::{Coding, Head, Order};
use std::collections::VecDeque;
use track::Form;
pub(super) use track::text;

/// How much a cursor reads at once to see the head of a picture or a frame.
const PEEK: usize = 4 * 1024;
/// The longest way to the first slice of a picture. Notes for the player come first.
const MAX_HEAD: usize = 64 * 1024;
/// Sound before the wanted moment, for decoders that build on what came before.
const SETTLE: f64 = 0.1;
/// How far a row of sound may move away from the times that the file states, in seconds.
/// Nobody sees that lips are off by this much.
const DRIFT: f64 = 0.04;
/// More pictures than this never wait for one.
const MAX_WAITING: usize = 64;

/// Whether a file starts like one.
pub(super) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"AVI ")
}

/// Turns a count of chunks or bytes into a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clock {
    /// How many ticks a chunk or a byte lasts.
    step: u32,
    /// How many of them pass before the stream begins.
    start: u32,
    /// Whether it counts bytes.
    bytes: bool,
}

impl Clock {
    /// The time after so many chunks or bytes, in ticks.
    fn time(&self, count: u64) -> i64 {
        let count = u128::from(self.start) + u128::from(count);
        i64::try_from(count * u128::from(self.step)).unwrap_or(i64::MAX)
    }

    /// How many chunks or bytes have begun by then.
    fn count(&self, time: i64) -> u64 {
        let count = u64::try_from(time).unwrap_or(0) / u64::from(self.step);
        count.saturating_sub(self.start.into())
    }

    /// Whether a chunk or a byte lasts about as long as it takes to play so many samples.
    fn lasts(&self, track: &Track, samples: f64, rate: u32) -> bool {
        let stated = f64::from(self.step) / f64::from(track.scale) * f64::from(rate);
        (stated / samples - 1.).abs() < 0.02
    }
}

/// A stream as far as reading its samples takes.
struct Stream {
    chunks: Vec<Chunk>,
    clock: Clock,
    form: Form,
    /// How to read H.264 and put its pictures in order.
    coding: Option<Coding>,
    /// What all frames of the sound share.
    alike: Option<u32>,
    /// How many bytes at the start of each chunk are not for the decoder.
    head: u32,
}

impl Stream {
    /// When the picture or the frame in a chunk begins, by its number.
    fn time(&self, index: usize) -> i64 {
        self.clock.time(index as u64)
    }

    /// How many pictures a decoder holds back.
    fn held(&self) -> usize {
        let held = self.coding.and_then(|coding| coding.layout.held);
        held.map_or(0, |held| held as usize)
    }

    /// From when to when it plays, in ticks. Nothing if it holds nothing.
    fn span(&self) -> Option<(i64, i64)> {
        let mut first = self.full(0)?;
        if self.clock.bytes {
            let bytes = self.chunks.iter().map(|chunk| u64::from(chunk.size));
            return Some((self.time(0), self.clock.time(bytes.sum())));
        }
        for _ in 0..self.held() {
            first = self.full(first + 1).unwrap_or(first + 1);
        }
        // Those that still wait at the end go on at the same pace.
        let end = self.chunks.len() + self.held() * self.pace();
        Some((self.time(first), self.time(end)))
    }

    /// How many chunks there usually are for each picture. A file can have a fine clock
    /// and many empty chunks.
    fn pace(&self) -> usize {
        let full = |(at, chunk): (usize, &Chunk)| (chunk.size > 0).then_some(at);
        let places = || self.chunks.iter().enumerate().filter_map(full);
        let steps = places().skip(1).zip(places());
        let mut steps: Vec<_> = steps.map(|(next, at)| next - at).take(100).collect();
        sort_by_key(&mut steps, |step| *step as u64);
        steps.get(steps.len() / 2).copied().unwrap_or(1)
    }

    /// The first chunk with data from this one on.
    fn full(&self, index: usize) -> Option<usize> {
        let mut rest = self.chunks.get(index..)?.iter();
        Some(index + rest.position(|chunk| chunk.size > 0)?)
    }

    /// The last chunk before this one where decoding can start.
    fn key(&self, before: usize) -> Option<usize> {
        let before = self.chunks.get(..before).unwrap_or(&self.chunks);
        before.iter().rposition(|chunk| chunk.key && chunk.size > 0)
    }

    /// The last chunk where decoding can start, so that a picture is there in time if the
    /// decoder holds so many back.
    fn start(&self, goal: usize, held: usize) -> Option<usize> {
        let mut before = self.chunks.len().min(goal.saturating_add(1));
        // A picture that waits for others comes later than its place says.
        for _ in 0..held {
            let earlier = &self.chunks[..before];
            before = earlier.iter().rposition(|chunk| chunk.size > 0)?;
        }
        self.key(before)
    }

    /// The sample in a chunk. It lasts until the next one.
    fn sample(&self, index: usize) -> Option<Sample> {
        let chunk = self.chunks.get(index)?;
        let time = self.time(index);
        let next = self.full(index + 1).unwrap_or(self.chunks.len());
        Some(Sample {
            offset: chunk.at + u64::from(self.head),
            size: chunk.size.saturating_sub(self.head),
            time,
            duration: self.time(next).abs_diff(time),
            key: chunk.key,
            more: false,
        })
    }

    /// The first bytes of a chunk.
    fn view<'a>(&self, window: &'a Window, index: usize, most: usize) -> Result<&'a [u8], Need> {
        let Some(chunk) = self.chunks.get(index) else {
            return Ok(&[]);
        };
        let count = usize::try_from(chunk.size).unwrap_or(most).min(most);
        window.view(chunk.at, count)
    }

    /// The head of an H.264 picture.
    fn head(&self, window: &Window, index: usize, coding: &Coding) -> Result<Option<Head>, Need> {
        for most in [PEEK, MAX_HEAD] {
            let head = Head::read(self.view(window, index, most)?, coding);
            if head.is_some() {
                return Ok(head);
            }
        }
        Ok(None)
    }
}

/// Pictures on their way to the times at which they are shown.
struct Line {
    coding: Coding,
    /// The next chunk, and the last one with a picture.
    next: usize,
    last: Option<usize>,
    order: Order,
    /// Samples in decoding order, and when each is shown, once that is known.
    samples: VecDeque<(Sample, Option<i64>)>,
    /// How many have left.
    gone: usize,
}

impl Line {
    fn new(coding: Coding, start: usize) -> Self {
        Self {
            coding,
            next: start,
            last: None,
            order: Order::default(),
            samples: VecDeque::new(),
            gone: 0,
        }
    }

    fn next(&mut self, stream: &Stream, window: &Window) -> Result<Option<Sample>, Need> {
        loop {
            if let Some(&(sample, Some(time))) = self.samples.front() {
                self.samples.pop_front();
                self.gone += 1;
                return Ok(Some(Sample { time, ..sample }));
            }
            let index = stream.full(self.next).unwrap_or_else(|| {
                // The ones that still wait go on at the same pace.
                self.last.map_or(self.next, |last| last + stream.pace())
            });
            let time = stream.time(index);
            let due = if let Some(sample) = stream.sample(index) {
                let head = stream.head(window, index, &self.coding)?;
                // One that cannot be read has no place in the order.
                let known = head.is_some_and(|head| head.low.is_some());
                self.samples.push_back((sample, (!known).then_some(time)));
                let place = self.gone + self.samples.len() - 1;
                let head = head.filter(|_| known);
                self.coding.layout = head.map_or(self.coding.layout, |head| head.layout);
                head.and_then(|head| self.order.push(&head, place))
            } else {
                match self.order.pop() {
                    None => return Ok(None),
                    due => due,
                }
            };
            (self.last, self.next) = (Some(index), index + 1);
            let due = due.and_then(|place| place.checked_sub(self.gone));
            if let Some((_, shown)) = due.and_then(|place| self.samples.get_mut(place)) {
                *shown = Some(time);
            }
            if self.samples.len() > MAX_WAITING
                && let Some((_, shown)) = self.samples.front_mut()
            {
                shown.get_or_insert(time);
            }
        }
    }
}

enum Phase {
    /// See whether decoding can start with this chunk to show that one.
    Check {
        start: usize,
        goal: usize,
        /// The chunk to look at next, beginning with the start itself.
        next: usize,
    },
    /// Each chunk from this one on is a sample.
    Chunks(usize),
    /// Go through plain sound.
    Samples(Place),
    /// Go through a row of frames.
    Frames(Box<Cutter>),
    /// Go through pictures that are shown in another order.
    Pictures(Box<Line>),
}

impl Phase {
    fn check(start: usize, goal: usize) -> Self {
        Self::Check {
            start,
            goal,
            next: start,
        }
    }
}

/// Puts the times of frames of sound in a row.
///
/// At 44.1 kHz some frames are a little longer than others, and many files state a speed
/// that is slightly off. Played at the times that their bytes stand for, each frame would
/// leave a tiny gap or cover the end of the one before it.
struct Row {
    /// How many ticks and how many samples a second has.
    scale: u32,
    rate: u32,
    /// When the row began, and how many samples it has so far.
    start: i64,
    samples: u64,
    /// The place in the stream that continues it.
    next: Option<u64>,
}

impl Row {
    fn new(track: &Track) -> Self {
        Self {
            scale: track.scale,
            rate: track.sample_rate,
            start: 0,
            samples: 0,
            next: None,
        }
    }

    /// The end of the row, in ticks.
    fn end(&self) -> i64 {
        let ticks = u128::from(self.samples) * u128::from(self.scale) / u128::from(self.rate);
        let ticks = i64::try_from(ticks).unwrap_or(i64::MAX);
        self.start.saturating_add(ticks)
    }

    /// When the bytes from one place to another begin and end, if they hold so many
    /// samples and the file says that they begin at `stated`.
    fn push(&mut self, (from, to): (u64, u64), samples: u32, stated: i64) -> (i64, i64) {
        let off = self.end().abs_diff(stated) as f64;
        if self.next != Some(from) || off > DRIFT * f64::from(self.scale) {
            (self.start, self.samples) = (stated, 0);
        }
        let start = self.end();
        self.samples += u64::from(samples);
        self.next = Some(to);
        (start, self.end())
    }
}

/// A position in one track.
pub(super) struct Cursor {
    window: Window,
    need: Option<Need>,
    phase: Phase,
    row: Row,
    /// The pieces of a frame.
    ready: VecDeque<Sample>,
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
pub(super) struct Avi {
    size: u64,
    streams: Vec<Stream>,
}

impl Avi {
    /// See [`File::end`](super::File::end).
    pub fn end(&self) -> Option<u64> {
        let last = self
            .streams
            .iter()
            .filter_map(|stream| stream.chunks.last());
        last.map(|chunk| chunk.at + u64::from(chunk.size)).max()
    }

    /// See [`File::seek`](super::File::seek).
    pub fn cursor(&self, track: &Track, index: usize, seconds: f64) -> Option<Cursor> {
        let stream = self.streams.get(index)?;
        let sound = track.kind == Kind::Audio;
        // The time of a picture that was rounded to a microsecond still means that one.
        // A whole microsecond earlier means the one before, which can need another start.
        let seconds = seconds + if sound { -SETTLE } else { 0.5e-6 };
        let time = (seconds * f64::from(track.scale)).floor() as i64;
        let count = stream.clock.count(time);
        let place = || {
            let end = Place {
                chunk: stream.chunks.len(),
                ..Place::default()
            };
            Place::default().after(&stream.chunks, count).unwrap_or(end)
        };
        let index = usize::try_from(count).unwrap_or(usize::MAX);
        let phase = match stream.form {
            _ if !sound => {
                let first = || stream.chunks.iter().position(|chunk| chunk.key);
                Phase::check(stream.start(index, stream.held()).or_else(first)?, index)
            }
            Form::Samples { size, .. } => {
                let mut place = place();
                let within = place.within % size;
                place.within -= within;
                place.before -= u64::from(within);
                Phase::Samples(place)
            }
            Form::Frames(kind) if stream.clock.bytes => {
                Phase::Frames(Box::new(Cutter::new(kind, stream.alike, place())))
            }
            _ => Phase::Chunks(index),
        };
        Some(Cursor {
            window: Window::new(self.size, PEEK),
            need: None,
            phase,
            row: Row::new(track),
            ready: VecDeque::new(),
        })
    }

    /// The next sample of a track.
    pub fn next(&self, index: usize, cursor: &mut Cursor) -> Step<Option<Sample>> {
        let Some(stream) = self.streams.get(index) else {
            return Step::Done(None);
        };
        loop {
            if let Some(sample) = cursor.ready.pop_front() {
                return Step::Done(Some(sample));
            }
            match stream.step(cursor) {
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
}

impl Stream {
    // One step of a cursor. False at the end of the stream.
    fn step(&self, cursor: &mut Cursor) -> Result<bool, Need> {
        let Cursor {
            window,
            phase,
            row,
            ready,
            ..
        } = cursor;
        match phase {
            &mut Phase::Check { start, goal, next } => {
                let begins = match (self.form, &self.coding) {
                    (Form::Avc, Some(coding)) => {
                        let head = self.head(window, start, coding)?;
                        head.is_some_and(|head| {
                            // It can hold more back than the start of the file did.
                            let held = head.layout.held.unwrap_or(0) as usize;
                            head.starts() && self.start(goal, held) >= Some(start)
                        })
                    }
                    // Pictures between two others that come right after an independent
                    // one are shown before it. They need the one before it too.
                    (Form::Mpeg4, _) => match self.full(next) {
                        Some(index) => {
                            let kind = mpeg4::kind(self.view(window, index, PEEK)?);
                            let between = kind == Some(mpeg4::BETWEEN);
                            let (more, begins) = if index == start {
                                // Some writers call every picture a start.
                                (kind.is_none_or(|kind| kind == mpeg4::OWN), false)
                            } else {
                                (between && index <= goal, !between)
                            };
                            if more {
                                let next = index + 1;
                                *phase = Phase::Check { start, goal, next };
                                return Ok(true);
                            }
                            begins
                        }
                        None => true,
                    },
                    _ => true,
                };
                *phase = match self.key(start) {
                    Some(earlier) if !begins => Phase::check(earlier, goal),
                    _ => match self.coding {
                        Some(coding) if self.held() > 0 => {
                            Phase::Pictures(Box::new(Line::new(coding, start)))
                        }
                        _ => Phase::Chunks(start),
                    },
                };
            }
            Phase::Chunks(next) => {
                let Some(index) = self.full(*next) else {
                    return Ok(false);
                };
                *next = index + 1;
                ready.extend(self.sample(index));
            }
            Phase::Samples(place) => {
                let Form::Samples { size: most, count } = self.form else {
                    return Ok(false);
                };
                let Some(chunk) = self.chunks.get(place.chunk) else {
                    return Ok(false);
                };
                let size = most.min(chunk.size - place.within);
                let samples = u64::from(size) * u64::from(count) / u64::from(most);
                let time = row.push(
                    place.reach(size),
                    samples as u32,
                    self.clock.time(place.before),
                );
                self.pieces(*place, size, time, ready);
                let Some(next) = place.after(&self.chunks, size.into()) else {
                    return Ok(false);
                };
                *place = next;
            }
            Phase::Frames(cutter) => {
                let Some((place, frame)) = cutter.next(window, &self.chunks)? else {
                    return Ok(false);
                };
                let stated = self.clock.time(place.before);
                let time = row.push(place.reach(frame.size), frame.samples, stated);
                if let Some(place) = place.after(&self.chunks, frame.head.into()) {
                    self.pieces(place, frame.size - frame.head, time, ready);
                }
            }
            Phase::Pictures(line) => {
                let Some(sample) = line.next(self, window)? else {
                    return Ok(false);
                };
                ready.push_back(sample);
            }
        }
        Ok(true)
    }

    // A stretch of sound, in as many parts as there are chunks with a share of it.
    fn pieces(
        &self,
        mut place: Place,
        size: u32,
        (time, end): (i64, i64),
        ready: &mut VecDeque<Sample>,
    ) {
        let mut left = size;
        while left > 0
            && let Some(chunk) = self.chunks.get(place.chunk)
        {
            let size = left.min(chunk.size - place.within);
            left -= size;
            if size > 0 {
                ready.push_back(Sample {
                    offset: chunk.at + u64::from(place.within),
                    size,
                    time,
                    duration: end.abs_diff(time),
                    key: true,
                    more: left > 0,
                });
            }
            match place.after(&self.chunks, size.into()) {
                Some(next) => place = next,
                None => break,
            }
        }
    }
}
