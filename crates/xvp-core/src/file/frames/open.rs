//! Find out what a file holds: read its tags, look at its first frames, and see how long it
//! is.

use super::PEEK;
use super::draft::Draft;
use super::start::{ENOUGH, Start, is};
use super::tags::{self, HEAD};
use super::tail::Tail;
use super::walk::Pace;
use crate::file::id3::Id3;
use crate::file::labels::Labels;
use crate::file::window::{Need, READ, Window};
use crate::file::{About, File, Format, Host, Only, Step};

/// How much to read behind a tag that does not end in the first read. These are the first
/// seconds, so somebody needs them anyway.
const LOOK: usize = 64 * 1024;
/// How many tags can stand in front, and how often to read on in one of them.
const MAX_TAGS: usize = 16;
const MAX_LOOKS: usize = 8;

/// Why a step did not end.
enum Stop {
    /// It has to see these bytes first.
    Need(Need),
    /// The file holds no sound that this reader knows for certain.
    Declined,
}

impl From<Need> for Stop {
    fn from(need: Need) -> Self {
        Self::Need(need)
    }
}

/// What to look at next. A window shows one place at a time, so each of these looks at one
/// place only.
#[derive(Clone, Copy)]
enum Phase {
    /// A tag, or the first frames.
    Front(u64),
    /// The entries of a tag, and how often to read on for them.
    Tag(Id3, usize),
    /// The last bytes, and then the tags there.
    End(Tail),
    Tail(Tail),
    /// The place where the sound ends by the table, although much more follows, and how
    /// many tags to step over there.
    Behind(u64, usize),
    /// Whether the last frames lie where they should if the bytes are spread like this.
    Line(Pace),
    /// All other frames.
    Rest,
    /// The speed in several parts of the file.
    Parts,
    /// Nothing any more.
    Done,
}

/// Reads what a file says about itself.
pub struct Opening {
    host: Host,
    window: Window,
    need: Option<Need>,
    phase: Phase,
    /// How many tags stand in front.
    tags: usize,
    labels: Labels,
    draft: Option<Draft>,
}

impl Opening {
    /// Start with the length of the file.
    pub(in crate::file) fn new(size: u64, host: Host) -> Self {
        let window = Window::new(size, PEEK);
        Self {
            host,
            need: window.view(0, READ).err(),
            window,
            phase: Phase::Front(0),
            tags: 0,
            labels: Labels::default(),
            draft: None,
        }
    }

    /// Whether the first bytes of a file are enough to go on. They are if the rest of the
    /// first read would not tell more.
    pub(in crate::file) fn enough(bytes: &[u8], size: u64, host: Host) -> bool {
        is(bytes, size)
            && match Self::new(size, host).provide(bytes) {
                Step::Read { offset, .. } => offset >= READ as u64,
                Step::Done(file) => file.is_some(),
            }
    }

    /// Whether there is a tag in front.
    pub(in crate::file) fn is_tagged(&self) -> bool {
        self.tags > 0
    }

    /// Take in bytes and say what is next.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if let Some(need) = self.need.take() {
            self.window.fill(need, bytes);
        }
        loop {
            match self.step() {
                Ok(Phase::Done) => return Step::Done(self.finish()),
                Ok(phase) => self.phase = phase,
                Err(Stop::Declined) => return Step::Done(None),
                Err(Stop::Need(need)) => {
                    let Need { offset, count, .. } = need;
                    self.need = Some(need);
                    return Step::Read { offset, count };
                }
            }
        }
    }

    fn step(&mut self) -> Result<Phase, Stop> {
        let size = self.window.size();
        match self.phase {
            Phase::Front(at) => {
                self.window.stride(LOOK);
                let Some(tag) = Id3::new(self.window.view(at, HEAD)?, at) else {
                    return self.frames(at);
                };
                self.window.stride(PEEK);
                self.tags += 1;
                if self.tags > MAX_TAGS || tag.end >= size {
                    return Err(Stop::Declined);
                }
                Ok(Phase::Tag(tag, MAX_LOOKS))
            }
            Phase::Tag(mut tag, looks) => {
                let more = tag.read(self.window.here(tag.at), &mut self.labels);
                // If the sound begins soon, its first frames come in the same read.
                let is_near = tag.end.saturating_sub(tag.at) < PEEK as u64;
                // What does not come with the first read is worth another one only if the
                // title can be there, or if reading takes no time.
                let worth = |more: &usize| {
                    let first = tag.at.saturating_add(*more as u64) <= READ as u64;
                    first || is_near || self.host.nearby || !self.labels.is_named()
                };
                let more = more.filter(|more| looks > 0 && worth(more));
                let Some(more) = more else {
                    return Ok(Phase::Front(tag.end));
                };
                self.phase = Phase::Tag(tag, looks - 1);
                self.window.stride(if is_near { LOOK } else { PEEK });
                self.window.view(tag.at, more)?;
                Ok(self.phase)
            }
            Phase::End(tail) => {
                // Take the last frames as well, and not tag by tag.
                let most = self.draft.as_ref().map_or(0, Draft::last_frames);
                let from = size.saturating_sub(most.max(PEEK as u64));
                self.window.view(from.max(tail.start), READ)?;
                Ok(Phase::Tail(tail))
            }
            Phase::Tail(mut tail) => {
                if tail.step(&self.window, &mut self.labels)? {
                    return Ok(Phase::Tail(tail));
                }
                let draft = self.draft.as_mut().ok_or(Stop::Declined)?;
                draft.ground.end = tail.end;
                Ok(self.rest())
            }
            Phase::Behind(place, tags) => {
                let draft = self.draft.as_mut().ok_or(Stop::Declined)?;
                let data = self.window.view(place, HEAD)?;
                if draft.ground.sound.read(data).is_some() {
                    // Somebody put two files together, and the table only knows the first.
                    draft.forget();
                    return Ok(self.rest());
                }
                let next = tags::size(data).filter(|_| tags > 0);
                let next = next.map(|tag| Phase::Behind(place.saturating_add(tag), tags - 1));
                Ok(next.unwrap_or(Phase::Done))
            }
            Phase::Line(pace) => {
                let draft = self.draft.as_mut().ok_or(Stop::Declined)?;
                let leads = draft.leads(pace, &self.window)?;
                Ok(if leads { Phase::Done } else { self.parts() })
            }
            Phase::Rest => {
                let draft = self.draft.as_mut().ok_or(Stop::Declined)?;
                self.window.view(draft.last().at, READ)?;
                draft.walk(&self.window);
                Ok(Phase::Done)
            }
            Phase::Parts => {
                let draft = self.draft.as_mut().ok_or(Stop::Declined)?;
                let more = draft.part(&self.window)?;
                Ok(if more { Phase::Parts } else { Phase::Done })
            }
            Phase::Done => Ok(Phase::Done),
        }
    }

    /// Go through the first frames, as far as they are here.
    fn frames(&mut self, at: u64) -> Result<Phase, Stop> {
        let size = self.window.size();
        self.window.view(at, ENOUGH)?;
        self.window.stride(PEEK);
        let data = self.window.here(at);
        let start = Start {
            data,
            last: at + data.len() as u64 == size,
            tagged: self.tags > 0,
        };
        let (skip, sound) = start.find().ok_or(Stop::Declined)?;
        let draft = Draft::new(&self.window, at + skip as u64, sound).ok_or(Stop::Declined)?;
        let even = draft.even();
        let is_told = |stop: u64| !draft.guide.sharp && !self.is_much(size.saturating_sub(stop));
        if even.is_none() && !draft.stop.is_some_and(is_told) {
            // The more of the first read is here, the better is what follows from it.
            let rest = (READ as u64).saturating_sub(at);
            self.window.view(at, rest as usize)?;
        }
        let draft = self.draft.insert(draft);
        if draft.whole {
            return Ok(self.tail());
        }
        let Some(stop) = draft.stop else {
            // Often there is nothing but frames up to the end.
            if even.is_some_and(|pace| draft.fits(pace, size)) {
                return Ok(Phase::Done);
            }
            let look = even.is_some() || self.host.nearby || sound.has_old_tags();
            return Ok(if look { self.tail() } else { Phase::Done });
        };
        // The bytes are spread evenly if the numbers of the table say the same.
        if let Some(pace) = even {
            draft.fits(pace, stop);
        }
        Ok(match size.checked_sub(stop) {
            // All that follows did not arrive, or there is nothing.
            None | Some(0) => Phase::Done,
            Some(more) if self.is_much(more) => self.end(),
            Some(_) => self.tail(),
        })
    }

    /// Whether this is more than what tags usually take. Then it can be another file.
    fn is_much(&self, bytes: u64) -> bool {
        bytes > self.window.size() / 16
    }

    /// Look at the end of the file, unless all of it would have to arrive for that.
    fn end(&self) -> Phase {
        let here = self.draft.as_ref().is_some_and(|draft| draft.whole);
        if self.host.in_order && !here {
            return Phase::Done;
        }
        let size = self.window.size();
        let start = self.draft.as_ref().map_or(size, |draft| draft.last().at);
        Phase::End(Tail::new(start, size))
    }

    /// The same, if that can tell something new.
    fn tail(&self) -> Phase {
        let known = |draft: &Draft| draft.whole || draft.stop.is_some();
        if self.labels.is_named() && self.draft.as_ref().is_some_and(known) {
            return Phase::Done;
        }
        self.end()
    }

    /// What to find out now that the end of the sound is known.
    fn rest(&mut self) -> Phase {
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.whole) else {
            return Phase::Done;
        };
        let more = |stop: &u64| self.is_much(draft.ground.end.saturating_sub(*stop));
        if let Some(stop) = draft.stop.filter(more) {
            return Phase::Behind(stop, MAX_TAGS);
        }
        let Some(draft) = self
            .draft
            .as_mut()
            .filter(|draft| draft.guide.even.is_none())
        else {
            return Phase::Done;
        };
        let even = draft.even();
        if even.is_some_and(|pace| draft.fits(pace, draft.ground.end)) || draft.stop.is_some() {
            return Phase::Done;
        }
        even.map_or_else(|| self.parts(), Phase::Line)
    }

    /// Look into the parts of a file whose length nobody knows, if reading takes no time.
    fn parts(&self) -> Phase {
        let unknown = self.draft.as_ref().filter(|draft| draft.end.is_none());
        match unknown.filter(|_| self.host.nearby) {
            Some(draft) if draft.ground.end - draft.last().at <= READ as u64 => Phase::Rest,
            Some(_) => Phase::Parts,
            None => Phase::Done,
        }
    }

    fn finish(&mut self) -> Option<File> {
        let draft = self.draft.take()?;
        let labels = std::mem::take(&mut self.labels);
        let (track, frames) = draft.finish(self.window.size(), self.host.nearby);
        let duration = track.seconds(frames.end());
        (duration > 0.).then(|| File {
            about: About {
                tracks: vec![track],
                ..labels.about(duration)
            },
            format: Format::Frames(Only::new(frames)),
        })
    }
}
