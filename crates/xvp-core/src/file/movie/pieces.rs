//! Fragmented files that are too long to look at all fragments first.
//!
//! The header of such a file has tracks without samples, and each fragment lists the next few
//! of them. So a cursor walks from one fragment to the next one. An index, which is `sidx` in
//! front of the media or `mfra` behind it, only names places to start from. Without one the
//! cursor looks for the right fragment itself.
//!
//! The list of a fragment becomes tables as an ordinary file has them, see [`Fragments`].

mod open;
mod seek;
#[cfg(test)]
mod tests;

use super::fragments::Fragments;
use super::track::Strip;
use super::{HEAD, MAX_HEADER, extent, tables};
use crate::file::window::{Need, Window};
use crate::file::{Kind, Sample, Step, Track};
pub(in crate::file) use open::Opening;
use seek::{Hunt, Mark};

/// How much to read at once, mostly to see the list of a fragment.
const PEEK: usize = 16 * 1024;
/// How long before the wanted moment a caption can begin, in seconds.
const LASTING: f64 = 10.;
/// How far to go back at first for a picture to begin with, in seconds.
const BACK: f64 = 5.;
/// Further from an entry of the index, it is worth looking for a nearer fragment.
const SPARSE: f64 = 30.;

/// A file whose samples are found on the way.
#[derive(Default)]
pub(in crate::file) struct Pieces {
    size: u64,
    /// The tracks, without the samples.
    strips: Vec<Strip>,
    /// What the header says about the samples of every fragment, and none of them.
    fragments: Fragments,
    first: Mark,
    /// The first fragment with something of each track.
    begins: Vec<Mark>,
    /// How many bytes a fragment has with its media, by the first ones.
    usual: u64,
    /// Places of fragments in order of time.
    index: Vec<Mark>,
    /// When the film ends, in seconds.
    end: f64,
}

/// The samples of one track in one fragment.
struct Piece {
    strip: Strip,
    list: Vec<u8>,
    place: tables::Cursor,
}

/// What a fragment has for a track.
struct Seen {
    /// When its first sample of any track is decoded, in seconds.
    begin: f64,
    piece: Option<Box<Piece>>,
}

/// A walk from fragment to fragment.
struct Walk {
    window: Window,
    /// Where the next one can begin.
    at: u64,
    /// When the last one begins that it saw, in ticks of the track.
    reached: Option<i64>,
}

/// A search for the sample to begin with.
#[derive(Default)]
struct Look {
    /// It began with the first fragment of the track, so there is nothing before.
    whole: bool,
    /// The first piece that decoding can begin with, and the last one that begins early
    /// enough, each with the place of the next fragment.
    first: Option<(Box<Piece>, u64)>,
    best: Option<(Box<Piece>, u64)>,
}

enum Phase {
    /// Choose where to begin.
    Approach,
    /// Find a fragment without an index.
    Hunt(Hunt),
    /// Read on to the wanted moment.
    Look(Look),
    /// Give the samples.
    Run(Option<Box<Piece>>),
}

/// A position in one track.
pub(in crate::file) struct Cursor {
    walk: Walk,
    need: Option<Need>,
    phase: Phase,
    /// Where the track begins.
    first: Mark,
    /// The moment to show or to hear, in seconds.
    goal: f64,
    /// From where on to look for it, and by how much that moves back the next time.
    aim: f64,
    back: f64,
    /// How long before the goal to look for captions.
    lead: f64,
    /// The index led nowhere.
    lost: bool,
}

impl Cursor {
    /// Take in the bytes that the last step asked for.
    pub fn provide(&mut self, bytes: &[u8]) {
        if let Some(need) = self.need.take() {
            self.walk.window.fill(need, bytes);
        }
    }

    /// See [`Cursor::lead`](crate::file::Cursor::lead).
    pub fn lead(&mut self, seconds: f64) {
        self.lead = seconds.clamp(0., LASTING);
    }

    /// See [`Cursor::is_hunting`](crate::file::Cursor::is_hunting).
    pub fn is_hunting(&self) -> bool {
        matches!(&self.phase, Phase::Hunt(hunt) if hunt.jumps())
    }

    /// How far the file has been read, in ticks of the track.
    pub fn reached(&self) -> Option<i64> {
        self.walk.reached
    }
}

/// Go to the next fragment from a place on where a box begins. Returns where its contents
/// start and end. None if there is no other one.
fn fragment(window: &Window, at: &mut u64) -> Result<Option<(u64, u64)>, Need> {
    loop {
        let rest = window.size().saturating_sub(*at);
        // A recording that was cut off ends in the middle of a box.
        let Some((name, start, length)) = extent(window.view(*at, HEAD)?, rest) else {
            return Ok(None);
        };
        match name {
            b"moof" if length <= MAX_HEADER as u64 => {
                return Ok(Some((*at + start as u64, *at + length)));
            }
            b"moof" => return Ok(None),
            // Whoever joins segments can repeat the header. The first one counts, as in FFmpeg.
            _ => *at += length,
        }
    }
}

/// What is in a box. Its start stays here as well, since whoever looks at it comes back there.
fn contents(window: &Window, at: u64, start: u64, end: u64) -> Result<&[u8], Need> {
    let all = window.view(at, (end - at) as usize)?;
    Ok(&all[(start - at) as usize..])
}

/// Read on from a fragment. The `first` one is where the track begins.
fn look(from: Mark, first: Mark, walk: &mut Walk) -> Phase {
    walk.at = from.at;
    Phase::Look(Look {
        whole: from.at == first.at,
        ..Look::default()
    })
}

impl Pieces {
    /// See [`File::seek`](crate::file::File::seek).
    pub fn cursor(&self, track: &Track, index: usize, seconds: f64) -> Option<Cursor> {
        let (strip, first) = (self.strips.get(index)?, *self.begins.get(index)?);
        (track.kind != Kind::Other && strip.known).then(|| Cursor {
            walk: Walk {
                window: Window::new(self.size, PEEK),
                at: first.at,
                reached: None,
            },
            need: None,
            phase: Phase::Approach,
            first,
            goal: seconds,
            // Beyond the end there is only the end.
            aim: seconds.min(self.end),
            back: BACK,
            lead: LASTING,
            lost: false,
        })
    }

    /// The next sample in decoding order. None at the end of the track.
    pub fn next(&self, index: usize, cursor: &mut Cursor) -> Step<Option<Sample>> {
        let Some(strip) = self.strips.get(index) else {
            return Step::Done(None);
        };
        loop {
            if let Phase::Run(Some(piece)) = &mut cursor.phase
                && let Some(sample) = piece.place.next(&piece.strip, &piece.list)
            {
                return Step::Done(Some(sample));
            }
            match self.step(index, strip, cursor) {
                Ok(true) => {}
                Ok(false) => return Step::Done(None),
                Err(need) => {
                    let Need { offset, count, .. } = need;
                    cursor.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    // One step towards the next sample. False at the end of the track.
    fn step(&self, index: usize, strip: &Strip, cursor: &mut Cursor) -> Result<bool, Need> {
        let kind = strip.about.kind;
        cursor.phase = match &mut cursor.phase {
            Phase::Approach => {
                let lead = if kind == Kind::Text { cursor.lead } else { 0. };
                let time = cursor.aim - tables::settle(kind) - lead;
                self.approach(time, cursor.first, cursor.lost, &mut cursor.walk)
            }
            Phase::Hunt(hunt) => {
                let found = hunt.run(self, &cursor.walk.window)?;
                look(found, cursor.first, &mut cursor.walk)
            }
            Phase::Run(_) => {
                let Some(seen) = self.seen(index, strip, &mut cursor.walk)? else {
                    return Ok(false);
                };
                Phase::Run(seen.piece)
            }
            Phase::Look(look) => {
                let seen = self.seen(index, strip, &mut cursor.walk)?;
                let is_over = seen.is_none();
                if let Some(Seen { begin, piece }) = seen
                    && !look.take(piece, begin, strip, cursor.goal, cursor.walk.at)
                {
                    return Ok(true);
                }
                // Nothing that comes later is a better start.
                let sure = look.whole || kind == Kind::Text;
                let first = look.first.take().filter(|_| sure);
                match look.best.take().or(first) {
                    Some((piece, next)) => {
                        // What it saw behind that comes again.
                        (cursor.walk.at, cursor.walk.reached) = (next, None);
                        Phase::Run(Some(piece))
                    }
                    // There is no fragment at all where the index says.
                    None if is_over && !cursor.lost && cursor.walk.reached.is_none() => {
                        cursor.lost = true;
                        Phase::Approach
                    }
                    None if sure && is_over => return Ok(false),
                    // Captions can be far apart.
                    None if kind == Kind::Text => Phase::Run(None),
                    None if sure => return Ok(true),
                    None => {
                        cursor.lost |= is_over;
                        cursor.aim -= cursor.back;
                        cursor.back *= 2.;
                        Phase::Approach
                    }
                }
            }
        };
        Ok(true)
    }

    // Choose a fragment that begins before this time, or find one.
    fn approach(&self, time: f64, first: Mark, lost: bool, walk: &mut Walk) -> Phase {
        let index = if lost { &[] } else { &self.index[..] };
        let after = index.partition_point(|mark| mark.time <= time);
        let low = after.checked_sub(1).map(|last| index[last]);
        // The track can begin later than the film.
        let low = low.filter(|low| low.at > first.at).unwrap_or(first);
        if !index.is_empty() && time - low.time <= SPARSE {
            return look(low, first, walk);
        }
        let end = Mark {
            time: self.end,
            at: self.size,
        };
        let high = index.get(after).copied().unwrap_or(end);
        Phase::Hunt(Hunt::new(time, self.usual, low, high))
    }

    // Look into the next fragment and go behind its list. None if there is no other one.
    fn seen(&self, index: usize, strip: &Strip, walk: &mut Walk) -> Result<Option<Seen>, Need> {
        while let Some((start, end)) = fragment(&walk.window, &mut walk.at)? {
            let found = self.list(&walk.window, walk.at, start, end)?;
            walk.at = end;
            // What is damaged costs no more than itself.
            let Some((found, begin)) = found else {
                continue;
            };
            walk.reached = Some((begin * f64::from(strip.about.scale)) as i64);
            let piece = found.list(index).and_then(|list| {
                let strip = strip.with(&list)?;
                let place = tables::Cursor::default();
                Some(Box::new(Piece { strip, list, place }))
            });
            return Ok(Some(Seen { begin, piece }));
        }
        Ok(None)
    }

    // The samples of a fragment, and when the first one is decoded. That is by the clock of
    // what is presented, in seconds. None if it is damaged or empty.
    fn list(
        &self,
        window: &Window,
        at: u64,
        start: u64,
        end: u64,
    ) -> Result<Option<(Fragments, f64)>, Need> {
        let body = contents(window, at, start, end)?;
        let mut found = self.fragments.clone();
        let whole = found.add(body, at).is_some();
        let begin = self.begin(&found).filter(|_| whole && !found.untimed);
        Ok(begin.map(|begin| (found, begin)))
    }

    fn begin(&self, found: &Fragments) -> Option<f64> {
        let strips = self.strips.iter().enumerate();
        let begins = strips.filter_map(|(index, strip)| {
            let first = strip.present(found.first(index)?);
            Some(strip.about.seconds(first))
        });
        begins.reduce(f64::min)
    }
}

impl Look {
    // Take in what the next fragment has. Returns whether all that comes later is behind the
    // goal.
    fn take(
        &mut self,
        piece: Option<Box<Piece>>,
        begin: f64,
        strip: &Strip,
        goal: f64,
        next: u64,
    ) -> bool {
        let target = tables::target(strip, goal);
        let Some(mut piece) = piece else {
            let early = strip.about.seconds(strip.early);
            return begin > strip.about.seconds(target) + early;
        };
        let length = piece.strip.tables.length(&piece.list).unwrap_or(0);
        let passed = piece.strip.present(length) > target.saturating_add(piece.strip.early);
        piece.place = tables::Cursor::seek(&piece.strip, &piece.list, goal);
        let sample = { piece.place }.next(&piece.strip, &piece.list);
        match sample.filter(|sample| sample.key) {
            Some(sample) if sample.time <= target => self.best = Some((piece, next)),
            Some(_) if self.first.is_none() => self.first = Some((piece, next)),
            _ => {}
        }
        passed
    }
}
