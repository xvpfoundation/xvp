//! The way from one frame to the next, also across what is no sound.

use super::head::{Role, Sound};
use super::tags;
use crate::file::window::{Need, Window};

/// Where nothing looks like a frame for this long, nothing more comes. A file that did not
/// arrive as a whole can have holes of some megabytes.
const MAX_HOLE: u64 = 16 * 1024 * 1024;
/// How many frames behind such a place show how many it had room for.
const NEXT: usize = 16;
/// No frame is longer than this, with everything that belongs to it.
const MAX_FRAME: u32 = 64 * 1024;

/// A place in the file, and when the frame there is heard, in ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub at: u64,
    pub time: i64,
}

/// How many bytes there are for how many ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    pub bytes: u64,
    pub ticks: u64,
}

impl Pace {
    /// How long so many bytes last, in ticks. Only whole frames count, to the nearest one.
    pub fn time(self, bytes: u64, samples: u32) -> i64 {
        let samples = u128::from(samples.max(1));
        let frame = u128::from(self.bytes.max(1)) * samples;
        let frames = (u128::from(bytes) * u128::from(self.ticks) + frame / 2) / frame;
        i64::try_from(frames * samples).unwrap_or(i64::MAX)
    }

    /// How many bytes so many ticks take.
    pub fn bytes(self, ticks: i64) -> u64 {
        let ticks = u128::try_from(ticks).unwrap_or(0);
        let bytes = ticks * u128::from(self.bytes) / u128::from(self.ticks.max(1));
        u64::try_from(bytes).unwrap_or(u64::MAX)
    }
}

/// A frame with all that belongs to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// Where it lies, and when it is heard.
    pub start: Mark,
    /// What follows on it.
    pub end: Mark,
    /// How many bytes at its start are not for the decoder.
    pub head: u32,
}

/// What a way leads through.
#[derive(Clone, Copy)]
pub struct Ground {
    pub sound: Sound,
    /// Where the file says that the sound ends. If more frames follow right there, it is
    /// wrong, but nobody looks for them.
    pub stop: u64,
    /// Where the bytes end that can be sound.
    pub end: u64,
}

/// Goes from frame to frame, and keeps the time.
///
/// Damage does not stop it. The next place that looks like a frame counts if more of them
/// follow there. The bytes in between were sound once, so the time goes on by as many frames
/// as they had room for. That only depends on what lies there, so every cursor comes to the
/// same time. The tags between files that somebody put together never were sound, so they
/// take no time.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    /// Where the next frame should begin, and when it is heard.
    pub next: Mark,
    /// Where the last one ended, while nobody knows where the next one begins.
    lost: Option<u64>,
}

impl Walk {
    /// Start where a frame begins.
    pub fn new(next: Mark) -> Self {
        Self { next, lost: None }
    }

    /// How far it went across something that is no sound, which can be long.
    pub fn strayed(&self) -> u64 {
        self.lost
            .map_or(0, |from| self.next.at.saturating_sub(from))
    }

    /// The next frame. Nothing after the last one that is all there.
    pub fn next(&mut self, window: &Window, ground: &Ground) -> Result<Option<Found>, Need> {
        loop {
            let Mark { at, time } = self.next;
            if at >= ground.end {
                return Ok(None);
            }
            if let Some(from) = self.lost {
                if self.find(window, ground, from)? {
                    let gone = gone(window, ground, from, self.next.at)?;
                    self.next.time = time.saturating_add(gone);
                    self.lost = None;
                } else {
                    self.next.at = ground.end;
                }
                continue;
            }
            let data = window.view(at, tags::HEAD)?;
            let Some(frame) = ground.sound.read(data) else {
                if let Some(after) = behind_tag(data, at, ground) {
                    self.next.at = after;
                } else if at < ground.stop {
                    self.lose(at);
                } else {
                    self.next.at = ground.end;
                }
                continue;
            };
            if frame.role != Role::Main {
                self.next.at = at.saturating_add(frame.size.into());
                continue;
            }
            let (size, goes_on) = whole(window, ground, at, frame.size)?;
            let end = at.saturating_add(size.into());
            if !goes_on && is_cut(window, ground, at, size)? {
                self.lose(at);
                continue;
            }
            if end > ground.end {
                self.next.at = ground.end;
                continue;
            }
            self.next = Mark {
                at: end,
                time: time.saturating_add(frame.samples.into()),
            };
            return Ok(Some(Found {
                start: Mark { at, time },
                end: self.next,
                head: frame.head,
            }));
        }
    }

    /// Nothing begins here, so look for it from the next byte on.
    fn lose(&mut self, at: u64) {
        self.lost = Some(at);
        self.next.at = at + 1;
    }

    /// Go to the next place where a frame or a tag certainly begins. False if there is none.
    /// The last frame ended at `from`.
    pub fn find(&mut self, window: &Window, ground: &Ground, from: u64) -> Result<bool, Need> {
        while self.next.at < ground.end && self.next.at.saturating_sub(from) <= MAX_HOLE {
            if begins(window, ground, self.next.at, 0)? {
                return Ok(true);
            }
            self.next.at += 1;
        }
        Ok(false)
    }
}

/// What follows on the tag that begins at a place. One that claims more than there is counts
/// as damage, because sound can follow on it as well.
fn behind_tag(data: &[u8], at: u64, ground: &Ground) -> Option<u64> {
    let end = at.saturating_add(tags::size(data)?);
    (end > at && end <= ground.end).then_some(end)
}

/// How long the bytes up to a place were heard, if the frames there were as long as the next
/// ones.
fn gone(window: &Window, ground: &Ground, from: u64, at: u64) -> Result<i64, Need> {
    let (mut place, mut ticks) = (0, 0);
    for _ in 0..NEXT {
        let data = window.view(at, place + tags::HEAD)?;
        let next = data.get(place..).unwrap_or_default();
        let Some(frame) = ground.sound.read(next) else {
            break;
        };
        place += frame.size as usize;
        if frame.role == Role::Main {
            ticks += u64::from(frame.samples);
        }
    }
    let bytes = place as u64;
    Ok(Pace { bytes, ticks }.time(at - from, ground.sound.samples))
}

/// How long a frame is with those that belong to it, and whether something known follows.
fn whole(window: &Window, ground: &Ground, at: u64, size: u32) -> Result<(u32, bool), Need> {
    let mut whole = size;
    loop {
        let data = window.view(at, whole as usize + tags::HEAD)?;
        let behind = data.get(whole as usize..).unwrap_or_default();
        let next = ground.sound.read(behind);
        let more = next.filter(|next| next.role == Role::More);
        let more = more.map(|more| whole + more.size);
        let ends = |size: u32| at.saturating_add(size.into());
        let fits = |more: &u32| *more <= MAX_FRAME && ends(*more) <= ground.end;
        match more.filter(fits) {
            Some(more) => whole = more,
            None => {
                let known = next.is_some() || tags::size(behind).is_some();
                return Ok((whole, known || ends(whole) == ground.end));
            }
        }
    }
}

/// Whether a frame lost its end, because another one or a tag begins in it.
fn is_cut(window: &Window, ground: &Ground, at: u64, size: u32) -> Result<bool, Need> {
    for within in 1..size as usize {
        if begins(window, ground, at, within)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a frame or a tag certainly begins so many bytes behind a place. Other bytes can
/// look like the head of a frame, but not like several heads that follow each other.
pub fn begins(window: &Window, ground: &Ground, at: u64, within: usize) -> Result<bool, Need> {
    let mut place = within;
    for heads in 0..ground.sound.proof() {
        let data = window.view(at, place + tags::HEAD)?;
        let data = data.get(place..).unwrap_or_default();
        place += match ground.sound.read(data) {
            Some(frame) => frame.size as usize,
            // This tag only has three letters to know it by, so it is no more than a head.
            None if tags::is_old(data) => tags::OLD,
            None => {
                // The file can end here, or within the last of several frames.
                let end = at.saturating_add(place as u64);
                let ends = heads > 0 && end == ground.end || heads > 1 && end > ground.end;
                return Ok(ends || behind_tag(data, end, ground).is_some());
            }
        };
    }
    Ok(true)
}
