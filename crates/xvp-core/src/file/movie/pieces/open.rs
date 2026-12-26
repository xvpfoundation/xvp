//! Find out what a fragmented file holds: its first fragments tell about its tracks, and an
//! index or the last ones how long it is.

use super::seek::{Mark, find};
use super::{PEEK, Pieces, contents, fragment};
use crate::file::movie::{
    Boxes, FRAGMENTS, HEAD, Movie, NEARBY, PATIENT, child, extent, fragments::Fragments, half,
    long, word,
};
use crate::file::window::{Need, READ, Window};
use crate::file::{File, Format, Host, Kind, Step, Track};
use crate::order::{rank, sort_by_key};

/// After so many fragments without something of every track, one of them begins much later.
const LATE: u32 = 16;
/// The longest index worth reading.
const MAX_INDEX: u64 = 8 * 1024 * 1024;

enum Phase {
    /// Read fragments until there is something of every track.
    First,
    /// See whether there is an index at the end of the file.
    Tail,
    /// Read the index that begins here.
    Index(u64),
    /// Look for a fragment in a stretch of the file.
    Find { from: u64, at: u64, end: u64 },
    /// Read all fragments from here on. The search for them began at `from`.
    Rest { from: u64, at: u64 },
}

/// The search for the first and the last fragments.
pub(in crate::file) struct Opening {
    host: Host,
    /// The contents of the movie header and where they lie.
    header: Vec<u8>,
    offset: u64,
    window: Window,
    need: Option<Need>,
    phase: Phase,
    /// Where the next of the first fragments can begin, what those so far list, and how many
    /// they are.
    at: u64,
    known: Fragments,
    count: u32,
    /// How many reads it may still spend on them.
    left: u64,
    /// What stands in front of the first one.
    fronts: Vec<Front>,
    pieces: Pieces,
}

/// An index in front of the media.
#[derive(Debug, PartialEq)]
struct Front {
    track: u32,
    /// Where the fragments begin. The times are by the clock of the samples.
    marks: Vec<Mark>,
    /// Where the last one ends.
    end: Mark,
}

impl Opening {
    /// Begin with the movie header, which lies at `offset`, and what is `here` behind it.
    pub fn new(header: Vec<u8>, offset: u64, here: Vec<u8>, size: u64, host: Host) -> Self {
        let at = offset + header.len() as u64;
        let fragments = Fragments::new(&header, size).unwrap_or_default();
        Self {
            host,
            header,
            offset,
            window: Window::with(size, PEEK, at, here),
            need: None,
            phase: Phase::First,
            at,
            known: fragments.clone(),
            count: 0,
            left: match host {
                Host { nearby: true, .. } => NEARBY,
                Host { alone: true, .. } => PATIENT,
                _ => FRAGMENTS,
            },
            fronts: Vec::new(),
            pieces: Pieces {
                size,
                fragments,
                ..Pieces::default()
            },
        }
    }

    /// Whether it gave up because the fragments do not tell when they begin.
    pub fn is_untimed(&self) -> bool {
        self.known.untimed
    }

    /// See [`Opening::ahead`](crate::file::Opening::ahead).
    pub fn ahead(&self) -> u64 {
        match (&self.phase, &self.need) {
            (Phase::Find { end, .. }, Some(need)) => end.saturating_sub(need.offset),
            _ => 0,
        }
    }

    /// Continue with the bytes that the last step asked for, if there was one.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
            self.left = self.left.saturating_sub(1);
        }
        loop {
            match self.step() {
                Ok(Some(true)) => {}
                Ok(Some(false)) => return Step::Done(self.finish()),
                Ok(None) => return Step::Done(None),
                Err(need) => {
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // One step. False once all is known, and nothing if this is no file for this reader.
    fn step(&mut self) -> Result<Option<bool>, Need> {
        let size = self.window.size();
        self.phase = match &mut self.phase {
            Phase::First => {
                let more = self.first()?;
                if self.known.untimed {
                    return Ok(None);
                }
                if more && !self.known.is_complete() && self.left > 0 {
                    let usual = (self.at - self.pieces.first.at) / u64::from(self.count);
                    if self.count > LATE && usual < READ as u64 {
                        // One read finds several small ones.
                        self.window.stride(READ);
                    }
                    return Ok(Some(true));
                }
                if self.survey().is_none() {
                    return Ok(None);
                }
                if self.pieces.end > 0. {
                    return Ok(Some(false));
                }
                Phase::Tail
            }
            Phase::Tail => {
                if self.pieces.usual == 0 {
                    // The media of a fragment is behind its list.
                    let media = extent(self.window.view(self.at, HEAD)?, size - self.at);
                    let end = self.at + media.map_or(0, |(_, _, length)| length);
                    self.pieces.usual = (end - self.pieces.first.at) / u64::from(self.count);
                }
                let tail = self.window.view(size.saturating_sub(PEEK as u64), PEEK)?;
                // The last box says how long all of the index is.
                let last = tail.last_chunk::<16>();
                let last = last.filter(|last| &last[4..8] == b"mfro");
                let length = last.and_then(|last| word(last, 12)).unwrap_or(0).into();
                if (HEAD as u64..=MAX_INDEX.min(size)).contains(&length) {
                    Phase::Index(size - length)
                } else {
                    self.ending(size, size)
                }
            }
            Phase::Index(at) => {
                let index = self.window.view(*at, (size - *at) as usize)?;
                self.pieces.learn(index);
                match self.pieces.index.last() {
                    Some(last) => Phase::Rest {
                        from: size,
                        at: last.at,
                    },
                    None => self.ending(size, size),
                }
            }
            Phase::Find { from, at, end } => match find(&self.window, at, *end)? {
                Some(at) => Phase::Rest { from: *from, at },
                None if *from == self.pieces.first.at => return Ok(None),
                None => {
                    let from = *from;
                    self.ending(from, from)
                }
            },
            Phase::Rest { from, at } => {
                while let Some((start, end)) = fragment(&self.window, at)? {
                    let found = self.pieces.list(&self.window, *at, start, end)?;
                    let over = found.map_or(0., |(found, _)| self.pieces.over(&found));
                    self.pieces.end = self.pieces.end.max(over);
                    *at = end;
                }
                if self.pieces.end > self.pieces.first.time {
                    return Ok(Some(false));
                }
                // The last one can lack its end, or it was only a part of a picture.
                if *from == self.pieces.first.at {
                    return Ok(None);
                }
                let from = *from;
                self.ending(from, size)
            }
        };
        Ok(Some(true))
    }

    // Look for the last fragment where one should be, and then twice as far from the end.
    fn ending(&mut self, from: u64, end: u64) -> Phase {
        // It takes nearly all of the stretch.
        self.window.stride(READ);
        let size = self.window.size();
        // Some fragments are longer than others.
        let least = (self.pieces.usual + self.pieces.usual / 4).max(READ as u64);
        let from = size.saturating_sub((2 * (size - from)).max(least));
        let from = from.max(self.pieces.first.at);
        Phase::Find {
            from,
            at: from,
            end,
        }
    }

    // Take in the next fragment, and an index in front of the first one. False if there is no
    // other one.
    fn first(&mut self) -> Result<bool, Need> {
        while self.count == 0 {
            let rest = self.window.size().saturating_sub(self.at);
            let head = self.window.view(self.at, HEAD)?;
            let Some((name, start, length)) = extent(head, rest) else {
                return Ok(false);
            };
            if name == b"moof" {
                break;
            }
            if name == b"sidx" && length <= MAX_INDEX {
                let body = &self.window.view(self.at, length as usize)?[start..];
                let front = Front::read(body, self.at + length);
                // One for each segment is of no use, nor is that of a file that was cut off.
                let whole = |front: &Front| {
                    (front.end.at..=front.end.at + rest / 16).contains(&self.pieces.size)
                };
                self.fronts.extend(front.filter(whole));
            }
            self.at += length;
        }
        let Some((start, end)) = fragment(&self.window, &mut self.at)? else {
            return Ok(false);
        };
        let at = self.at;
        let body = contents(&self.window, at, start, end)?;
        let whole = self.known.add(body, at).is_some();
        if self.count == 0 {
            self.pieces.first.at = at;
        }
        (self.at, self.count) = (end, self.count + 1);
        Ok(whole)
    }

    // Read the tracks. None if this reader does not understand one of them.
    fn survey(&mut self) -> Option<()> {
        self.known.write(&mut self.header);
        let (file, pieces) = (self.open(0.)?, &mut self.pieces);
        let Format::Movie(movie) = file.format else {
            return None;
        };
        pieces.strips = movie.strips;
        for (index, strip) in pieces.strips.iter_mut().enumerate() {
            // Their clock counted from the first fragment.
            strip.shift += self.known.first(index).unwrap_or(0);
        }
        pieces.first.time = pieces.begin(&self.known)?;
        let begins = pieces.strips.iter().enumerate().map(|(index, strip)| {
            let (ticks, at) = self.known.first(index).zip(self.known.place(index))?;
            let time = strip.about.seconds(strip.present(ticks));
            Some(Mark { time, at })
        });
        let begins = begins.map(|begin| begin.unwrap_or(pieces.first));
        pieces.begins = begins.collect();
        for front in &self.fronts {
            // Each track can have one, about the same fragments.
            let strip = pieces.strips.iter().find(|strip| strip.id == front.track);
            let Some(shift) = strip.map(|strip| strip.about.seconds(strip.shift)) else {
                continue;
            };
            pieces.end = pieces.end.max(front.end.time - shift);
            if pieces.index.is_empty() {
                let marks = front.marks.iter().map(|mark| Mark {
                    time: mark.time - shift,
                    ..*mark
                });
                pieces.index = marks.collect();
            }
        }
        Some(())
    }

    fn open(&self, end: f64) -> Option<File> {
        let (header, size) = (self.header.clone(), self.window.size());
        Movie::open_until(header, self.offset, size, self.host, end)
    }

    // The file, now that its end is known.
    fn finish(&mut self) -> Option<File> {
        let pieces = std::mem::take(&mut self.pieces);
        let mut about = self.open(pieces.end)?.about;
        // The first fragments show how much the sound takes. The rest of the file is the film.
        let sounds = about.tracks.iter();
        let sounds = sounds.filter(|track| track.kind == Kind::Audio);
        let sounds: f64 = sounds.map(|track| f64::from(track.bitrate)).sum();
        let bytes = pieces.size as f64 - sounds / 8. * about.duration;
        let film = |track: &&mut Track| track.kind == Kind::Video;
        if let Some(film) = about.tracks.iter_mut().find(film) {
            film.weigh(bytes as u64, about.duration);
        }
        let format = Format::Pieces(pieces);
        Some(File { about, format })
    }
}

impl Front {
    // Read the contents of a `sidx` box. Its places count from where it ends. None if it
    // leads to others of its kind, or if it is damaged.
    fn read(body: &[u8], end: u64) -> Option<Self> {
        let (track, scale) = (word(body, 4)?, f64::from(word(body, 8)?));
        let (mut ticks, skip, rest) = match body.first()? {
            0 => (word(body, 12)?.into(), word(body, 16)?.into(), 20),
            _ => (long(body, 12)?, long(body, 20)?, 28),
        };
        let mut at = end.checked_add(skip)?;
        let mark = |ticks: u64, at| Mark {
            time: ticks as f64 / scale,
            at,
        };
        let count = usize::from(half(body, rest + 2)?);
        let rows = body.get(rest + 4..)?.as_chunks::<12>().0;
        let mut marks = Vec::with_capacity(count);
        for row in rows.get(..count)? {
            let (size, length) = (word(row, 0)?, word(row, 4)?);
            if size >> 31 != 0 {
                return None;
            }
            marks.push(mark(ticks, at));
            ticks = ticks.checked_add(length.into())?;
            at = at.checked_add(size.into())?;
        }
        let end = mark(ticks, at);
        (scale > 0. && count > 0).then_some(Self { track, marks, end })
    }
}

impl Pieces {
    // Take in an index at the end of the file. The one of the pictures tells where decoding
    // can begin.
    fn learn(&mut self, index: &[u8]) {
        let index = child(index, b"mfra").unwrap_or_default();
        for (_, tfra) in Boxes(index).filter(|(name, _)| *name == b"tfra") {
            let id = word(tfra, 4);
            let Some(strip) = self.strips.iter().find(|strip| Some(strip.id) == id) else {
                continue;
            };
            if !self.index.is_empty() && strip.about.kind != Kind::Video {
                continue;
            }
            let rows = rows(tfra).unwrap_or_default().into_iter();
            let rows = rows.filter(|(_, at)| (self.first.at..self.size).contains(at));
            let marks = rows.map(|(ticks, at)| Mark {
                time: strip.about.seconds(strip.present(ticks)),
                at,
            });
            let marks: Vec<_> = marks.collect();
            if !marks.is_empty() {
                self.index = marks;
            }
        }
        sort_by_key(&mut self.index, |mark| rank(mark.time));
    }

    // When the last sound or picture of a fragment is over, in seconds.
    fn over(&self, found: &Fragments) -> f64 {
        let strips = self.strips.iter().enumerate();
        let ends = strips.filter_map(|(index, strip)| {
            let sound = matches!(strip.about.kind, Kind::Video | Kind::Audio);
            let list = found.list(index).filter(|_| sound && strip.known)?;
            let (_, end) = strip.with(&list)?.span(&list)?;
            Some(strip.about.seconds(end))
        });
        ends.fold(0., f64::max)
    }
}

// The time and the place of each entry in a `tfra` box.
fn rows(tfra: &[u8]) -> Option<Vec<(i64, u64)>> {
    // Behind these are three numbers that say which sample it is.
    let widths = word(tfra, 8)?;
    let rest: u32 = [0, 2, 4].iter().map(|at| (widths >> at & 3) + 1).sum();
    let wide = *tfra.first()? > 0;
    let width = if wide { 16 } else { 8 } + rest as usize;
    let rows = tfra.get(16..)?.chunks_exact(width);
    let rows = rows.take(word(tfra, 12)? as usize).map(|row| {
        Some(if wide {
            (i64::try_from(long(row, 0)?).ok()?, long(row, 8)?)
        } else {
            (word(row, 0)?.into(), word(row, 4)?.into())
        })
    });
    rows.collect()
}
