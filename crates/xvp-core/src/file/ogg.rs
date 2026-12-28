//! Ogg with Vorbis, Opus, FLAC, Speex or Theora.
//!
//! The file is a row of pages. Each belongs to one stream, has a checksum and tells the
//! position that its stream reaches with it. There is no index, and packets do not say
//! where they are. So a cursor walks from page to page:
//!
//! - The time of a packet comes from the position of the page on which it ends, and from
//!   how long it and those behind it last, see `clock`. A long packet lies on several
//!   pages, and is a sample in several parts, see [`Sample::more`](super::Sample::more).
//! - To find a moment, a cursor looks where it should be and learns from the positions
//!   there how far off that was, see `seek`. Where a track is silent for long, it goes by
//!   the pages of another one.
//! - Damaged pages are lost, and with them all packets that they had a part of. The times
//!   of the others stay right.
//!
//! Opus starts with sound that only settles the decoder. It lies in front of the start of
//! its track, and so does the first packet of Vorbis, which gives no sound. The end of a
//! stream cuts its last packet short.
//!
//! Files can be put together by writing one after the other, as a recording of a radio
//! station is. If every link of such a chain has one stream, they are one track in which
//! each link begins when the one before it ends. There the decoder has to start anew, see
//! [`Cursor::begins`](super::Cursor::begins). A track has one configuration, and there is no
//! way to say that a part of it plays differently. So links are left out if they do not fit
//! the decoder of the first one, or if their headers are damaged.
//!
//! Speex and Theora are listed for hosts that bring a decoder. Streams that hold neither
//! sound nor pictures are passed over, such as a list of the other streams or captions.

mod clock;
mod codec;
mod comment;
mod links;
mod open;
mod packets;
mod page;
mod seek;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_long;
mod vorbis;

pub use vorbis::Blocks as VorbisBlocks;

use super::window::{Need, READ, Window};
use super::{Kind, Sample, Step, Track};
use clock::{Clock, Timed};
use codec::Codec;
pub(super) use open::Opening;
use packets::Joiner;
use page::Walk;
use seek::Hunt;
use std::collections::VecDeque;

/// How much one look sees at most while it searches.
const MAX_LOOK: u64 = READ as u64;
/// Sound before the wanted moment, for decoders that build on what came before. Opus wants
/// 80 ms.
const SETTLE: f64 = 0.1;
/// More pictures than this never wait for a better start.
const MAX_WAITING: usize = 10_000;
/// How often to go further back for an independent picture, if the one that it takes is
/// lost.
const MAX_BACK: u32 = 4;
/// How far in front of a moment to begin where the pages of another track tell the place.
/// A page can have so many seconds of sound.
const MAX_PAGE: f64 = 5.;
/// Twice as many seconds as most writers of films put on a page.
const PAGE: f64 = 2.;
/// A stream is over if so much of the others follows on its last page. Not all writers mark
/// that as the last one.
const MAX_SILENCE: u64 = 16 * 1024 * 1024;

/// Whether a file starts like one.
pub(super) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"OggS\0")
}

/// One link of a track as far as reading its samples takes.
struct Stream {
    serial: u32,
    /// The first page with something to play, and how many packets on it are headers.
    begin: (u64, usize),
    /// Where the link ends in the file.
    until: u64,
    /// The position where the sound or the pictures begin.
    start: i64,
    /// The last page that tells a position, and that, if it was found.
    last: Option<(u64, i64)>,
    /// The position to expect at the end of the link, whether or not that page was found.
    reach: i64,
    /// Whether it was not there at the start of the file, where the others are.
    late: bool,
    /// What to add to a position so that the links follow each other.
    shift: i64,
    codec: Codec,
}

impl Stream {
    /// The time of a position, in ticks.
    fn time(&self, position: i64) -> i64 {
        let units = position.saturating_add(self.shift);
        units.saturating_mul(self.codec.step())
    }

    /// The position that is reached by then.
    fn position(&self, time: i64) -> i64 {
        time.div_euclid(self.codec.step())
            .saturating_sub(self.shift)
    }

    /// Where the next link begins, in units.
    fn end(&self) -> Option<i64> {
        let (_, position) = self.last?;
        Some(position.saturating_add(self.shift))
    }

    /// Search for the last page that ends at or before a position.
    fn hunt(&self, track: &Track, goal: i64, amount: u64) -> Hunt {
        let (begin, _) = self.begin;
        let end = self.last.map_or(self.until, |(at, _)| at);
        let units = self.reach.saturating_sub(self.start);
        let pages = track.seconds(units.saturating_mul(self.codec.step())) / PAGE;
        let bytes = end.saturating_sub(begin) as f64 / pages;
        Hunt::new(goal, (begin, self.start), (end, self.reach), amount).patient(bytes as u64)
    }
}

/// A way through the pages of one stream.
struct Run {
    walk: Walk,
    joiner: Joiner,
    clock: Clock,
    /// What the first page with a position says: where it lies, that position, and the
    /// number of the last independent picture.
    first: Option<(u64, i64, i64)>,
    /// Where the last page of the stream ended.
    seen: u64,
    is_over: bool,
}

impl Run {
    /// Begin with a page.
    fn new(stream: &Stream, at: u64) -> Self {
        let (begin, headers) = stream.begin;
        let at = at.max(begin);
        let (joiner, clock) = if at == begin {
            (Joiner::after(headers), Clock::begin(&stream.codec))
        } else {
            (Joiner::default(), Clock::within(&stream.codec))
        };
        Self {
            walk: Walk::new(at, stream.until),
            joiner,
            clock,
            first: None,
            seen: at,
            is_over: false,
        }
    }

    /// The packets that end on the next page. Nothing at the end of the stream.
    fn next(&mut self, window: &Window, stream: &Stream) -> Result<Option<Vec<Timed>>, Need> {
        while !self.is_over
            && let Some(page) = self.walk.next(window, u64::MAX)?
        {
            if page.serial != stream.serial {
                if stream.last.is_none() && page.at - self.seen > MAX_SILENCE {
                    break;
                }
                continue;
            }
            if page.first && page.at > stream.begin.0 {
                // Another stream took the number.
                break;
            }
            self.seen = page.end();
            let packets = self.joiner.push(&page);
            let end = stream.last.map(|(_, end)| end);
            let packets = self.clock.place(&stream.codec, &page, packets, end);
            if let Some(granule) = page.granule {
                let position = stream.codec.position(granule);
                let key = stream.codec.key(granule);
                self.first.get_or_insert((page.at, position, key));
            }
            self.is_over = stream.last.map_or(page.last, |(last, _)| page.at >= last);
            return Ok(Some(packets));
        }
        self.is_over = true;
        Ok(None)
    }
}

/// Which packets a cursor gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goal {
    /// All of them.
    All,
    /// Sound that ends after this position.
    Sound(i64),
    /// What it takes to show a picture. Until that comes, each independent one is a better
    /// start than what came before.
    Picture {
        /// The number of the wanted picture.
        number: i64,
        /// The number of the independent one that it needs, if a page named that. There is
        /// no better start.
        key: Option<i64>,
        /// How often it may still go further back.
        left: u32,
    },
    /// Pictures from the next independent one on.
    Next,
}

enum Phase {
    /// Find the page to begin with, by the pages of this or of another track.
    Hunt(Hunt, Option<usize>),
    /// Go from page to page.
    Run(Run),
}

/// A position in one track.
pub(super) struct Cursor {
    window: Window,
    need: Option<Need>,
    /// The number of the link.
    link: usize,
    goal: Goal,
    phase: Phase,
    /// The search by the pages of another track, if those of this one do not help.
    aside: Option<(Hunt, usize)>,
    ready: VecDeque<Sample>,
    /// How many of these at the end can still turn out to last longer.
    held: usize,
    /// Whether the next sample is the first one of a later link, and whether the last one was.
    border: bool,
    begins: bool,
}

impl Cursor {
    /// See [`super::Cursor::begins`].
    pub fn begins(&self) -> bool {
        self.begins
    }

    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
    }

    // The next sample if nothing can change it.
    fn pop(&mut self) -> Option<Sample> {
        let waits = matches!(self.goal, Goal::Picture { .. }) && self.ready.len() < MAX_WAITING;
        if waits || self.ready.len() <= self.held {
            return None;
        }
        let sample = self.ready.pop_front()?;
        self.begins = std::mem::take(&mut self.border);
        Some(sample)
    }

    // One step within a link. False at its end.
    fn step(&mut self, file: &Ogg, stream: &Stream) -> Result<bool, Need> {
        let amount = file.amount;
        let run = match &mut self.phase {
            Phase::Hunt(hunt, other) => {
                let other = other.and_then(|other| file.tracks.get(other)?.first());
                let at = hunt.run(&self.window, other.unwrap_or(stream))?;
                self.phase = match (at, self.aside.take()) {
                    (None, Some((hunt, other))) => Phase::Hunt(hunt, Some(other)),
                    _ => Phase::Run(Run::new(stream, at.unwrap_or(0))),
                };
                return Ok(true);
            }
            Phase::Run(run) => run,
        };
        let packets = run.next(&self.window, stream)?;
        let first = run.first;
        for packet in packets.iter().flatten() {
            if self.settle(stream, packet.start, first, amount) {
                return Ok(true);
            }
            self.push(stream, packet);
        }
        // The end lies behind every picture.
        Ok(packets.is_some() || self.settle(stream, i64::MAX, first, amount))
    }

    // The next picture has this number. If that is behind the wanted one, there is no better
    // start than what is here. True if that is nothing, and the search goes on further back.
    fn settle(
        &mut self,
        stream: &Stream,
        next: i64,
        first: Option<(u64, i64, i64)>,
        amount: u64,
    ) -> bool {
        let Goal::Picture { number, left, .. } = self.goal else {
            return false;
        };
        if next <= number {
            return false;
        }
        if !self.ready.is_empty() {
            self.goal = Goal::All;
            return false;
        }
        // The first page names the independent picture before it.
        let (begin, _) = stream.begin;
        let Some((at, position, key)) = first.filter(|&(at, ..)| at > begin && left > 0) else {
            self.goal = Goal::Next;
            return false;
        };
        let (low, high) = ((begin, stream.start), (at, position));
        self.phase = Phase::Hunt(Hunt::new(key, low, high, amount), None);
        self.goal = Goal::Picture {
            number,
            key: Some(key),
            left: left - 1,
        };
        true
    }

    // From where to where a packet goes. The first one of Vorbis gives no sound, and lies in
    // front of what does. In a later link that place has sound of the one before, which must
    // not be lost. So there it takes the first moment of the packet that follows it.
    fn place(&self, stream: &Stream, timed: &Timed) -> (i64, i64) {
        let first = stream.start;
        let moves = self.link > 0 && matches!(stream.codec, Codec::Vorbis(_));
        match (timed.start, timed.end) {
            (_, end) if moves && end <= first => (first, first + 1),
            (start, end) if moves && start == first => ((first + 1).min(end - 1), end),
            place => place,
        }
    }

    // Take in a packet, unless nobody asked for it.
    fn push(&mut self, stream: &Stream, timed: &Timed) {
        let starts = stream.codec.starts(&timed.packet);
        match self.goal {
            Goal::All => {}
            Goal::Sound(goal) if timed.end > goal => {}
            Goal::Picture { key, .. } if starts => {
                self.ready.clear();
                if key.is_some_and(|key| timed.start >= key) {
                    self.goal = Goal::All;
                }
            }
            Goal::Picture { .. } if !self.ready.is_empty() => {}
            Goal::Next if starts => self.goal = Goal::All,
            _ => return,
        }
        let (start, end) = self.place(stream, timed);
        let (time, end) = (stream.time(start), stream.time(end));
        if timed.packet.parts.is_empty() {
            // It repeats the picture before it.
            for sample in self.ready.iter_mut().rev().take(self.held) {
                sample.duration = end.abs_diff(sample.time);
            }
            return;
        }
        let count = timed.packet.parts.len();
        for (place, part) in timed.packet.parts.iter().enumerate() {
            self.ready.push_back(Sample {
                offset: part.offset,
                size: u32::try_from(part.size).unwrap_or(u32::MAX),
                time,
                duration: end.abs_diff(time),
                key: starts,
                more: place + 1 < count,
            });
        }
        // An empty packet can follow, which shows this picture for longer.
        self.held = if stream.codec.is_sound() { 0 } else { count };
    }
}

/// A file as far as reading its samples takes.
pub(super) struct Ogg {
    size: u64,
    /// For each track the links in which it goes on. None if this reader does not know
    /// what is in it.
    tracks: Vec<Vec<Stream>>,
    /// How much a look sees while a cursor searches. A few pages fit into it.
    amount: u64,
}

impl Ogg {
    /// See [`File::seek`](super::File::seek).
    pub fn cursor(&self, tracks: &[Track], index: usize, seconds: f64) -> Option<Cursor> {
        let (streams, track) = (self.tracks.get(index)?, tracks.get(index)?);
        let ticks = |seconds: f64| (seconds * f64::from(track.scale)).floor() as i64;
        let sound = track.kind == Kind::Audio;
        // The time of a picture that was rounded to a microsecond still means that one.
        let time = ticks(if sound { seconds } else { seconds + 0.5e-6 });
        let begun = |stream: &Stream| stream.time(stream.start) <= time;
        let link = streams.iter().rposition(begun).unwrap_or(0);
        let stream = streams.get(link)?;
        let end = stream.last.map_or(i64::MAX, |(_, end)| end);
        let (goal, from) = if sound {
            let settle = SETTLE.max(track.seconds(stream.codec.settle()));
            let from = stream.position(ticks(seconds - settle));
            (Goal::Sound(from), from)
        } else {
            let number = stream.position(time).min(end - 1).max(stream.start);
            let goal = Goal::Picture {
                number,
                key: None,
                left: MAX_BACK,
            };
            (goal, number)
        };
        let begins = from <= stream.start;
        // More is to come after a silence if the last page was seen, or if the first one was
        // not. Otherwise the search has to find out whether the stream is over.
        let aside = if sound && (stream.last.is_some() || stream.late) {
            self.aside(tracks, index, seconds - SETTLE - MAX_PAGE)
        } else {
            None
        };
        let mut hunt = stream.hunt(track, from, self.amount);
        hunt.yields = aside.is_some();
        Some(Cursor {
            window: Window::new(self.size, self.amount as usize / 4),
            need: None,
            // Behind the end there is nothing to look for.
            link: if from < end { link } else { streams.len() },
            goal: if begins && sound { Goal::All } else { goal },
            phase: if begins {
                Phase::Run(Run::new(stream, stream.begin.0))
            } else {
                Phase::Hunt(hunt, None)
            },
            aside,
            ready: VecDeque::new(),
            held: 0,
            border: begins && link > 0,
            begins: false,
        })
    }

    // Search for a moment by the pages of another track, and which one that is.
    fn aside(&self, tracks: &[Track], index: usize, seconds: f64) -> Option<(Hunt, usize)> {
        let mut others = tracks.iter().zip(&self.tracks).enumerate();
        others.find_map(|(other, (track, streams))| {
            let stream = streams.first().filter(|stream| stream.last.is_some())?;
            let goal = stream.position((seconds * f64::from(track.scale)).floor() as i64);
            (other != index).then(|| (stream.hunt(track, goal, self.amount), other))
        })
    }

    /// The next sample of a track.
    pub fn next(&self, index: usize, cursor: &mut Cursor) -> Step<Option<Sample>> {
        let streams = self.tracks.get(index).map_or(&[][..], Vec::as_slice);
        loop {
            if let Some(sample) = cursor.pop() {
                return Step::Done(Some(sample));
            }
            let Some(stream) = streams.get(cursor.link) else {
                return Step::Done(None);
            };
            match cursor.step(self, stream) {
                Ok(true) => {}
                Ok(false) => {
                    // Nothing follows that could change them.
                    (cursor.goal, cursor.held) = (Goal::All, 0);
                    if !cursor.ready.is_empty() {
                        continue;
                    }
                    cursor.link += 1;
                    cursor.border = true;
                    if let Some(next) = streams.get(cursor.link) {
                        cursor.phase = Phase::Run(Run::new(next, next.begin.0));
                    }
                }
                Err(need) => {
                    cursor.need = Some(need);
                    let Need { offset, count, .. } = need;
                    return Step::Read { offset, count };
                }
            }
        }
    }
}
