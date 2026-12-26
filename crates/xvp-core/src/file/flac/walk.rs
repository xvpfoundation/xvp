//! Find the frames in a row of bytes.
//!
//! A frame says when it is heard, and not how long it is. It ends where the next one
//! begins, but the first bits of a head can occur anywhere, and now and then even a whole
//! head with a right checksum. So a frame only counts if the checksum over all of it is
//! right as well, up to a place where a head begins or where the sound ends. A damaged one
//! is left out, which most decoders would do too.
//!
//! What looks like a frame within another one is none. So it has to wait until that one
//! has ended, or is longer than any frame can be. Then its head was false, or its end is
//! damaged.
//!
//! This takes one look at every byte. Until a frame ends, all that is known of it is its
//! head and the checksum so far, so nothing has to stay here.

use super::frame::{self, HEAD, Head, Info};
use crate::file::avi::riff;
use crate::file::window::{Need, Window};
use std::collections::VecDeque;

/// How many heads can wait for the end of their frames. All but one of them are false.
const MAX_OPEN: usize = 4;
/// How many whole frames can wait for the end of one around them. More of them prove that
/// there is none.
const MAX_INNER: usize = 64;
/// The two kinds of tags that other programs put behind the sound: one of a fixed size,
/// and in front of it one that ends with its size.
const ID3: usize = 128;
const APE: usize = 32;

/// One whole frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Position in the file.
    pub at: u64,
    /// Length in bytes.
    pub size: u32,
    pub head: Head,
    /// The head that follows, unless this is the last frame.
    pub next: Option<Head>,
}

/// A head that waits for the end of its frame.
struct Start {
    at: u64,
    head: Head,
    /// The checksum from there to here.
    sum: u16,
}

/// A walk from one frame to the next.
pub struct Walk {
    /// How far it looked, and whether it saw the head that begins here.
    at: u64,
    seen: bool,
    /// Where it ends, and whether the sound ends there too.
    end: u64,
    whole: bool,
    /// Whether it already looked for tags behind the sound.
    trimmed: bool,
    /// In the order of the file, as the frames that follow.
    open: Vec<Start>,
    /// Whole frames that nobody got yet.
    found: VecDeque<Frame>,
    /// Where the last frame ended, and how it began.
    next: u64,
    last: Option<Head>,
}

impl Walk {
    /// Look for frames from one place to another one. `whole` says that the file ends
    /// there. Else the last frame has to end where another one begins before that place.
    pub fn new(from: u64, to: u64, whole: bool) -> Self {
        Self {
            at: from,
            seen: false,
            end: to.max(from),
            whole,
            trimmed: false,
            open: Vec::new(),
            found: VecDeque::new(),
            next: from,
            last: None,
        }
    }

    /// Go on to the end of the file.
    pub fn extend(&mut self, size: u64) {
        (self.end, self.whole) = (size.max(self.at), true);
    }

    /// How far it looked.
    pub fn at(&self) -> u64 {
        self.at
    }

    /// Up to where it can have to look. A head that begins before the end of a part goes on
    /// behind it.
    pub fn reach(&self) -> u64 {
        let more = if self.whole { 0 } else { HEAD - 1 };
        self.end.saturating_add(more as u64)
    }

    /// The next frame. Nothing if there is none up to the end.
    pub fn next(&mut self, window: &Window, info: &Info) -> Result<Option<Frame>, Need> {
        loop {
            if let Some(frame) = self.ready() {
                return Ok(Some(frame));
            }
            let left = usize::try_from(self.end - self.at).unwrap_or(usize::MAX);
            if left == 0 {
                if self.whole {
                    self.close(None);
                }
                if let Some(first) = self.found.front().map(|frame| frame.at) {
                    // What is around that does not end.
                    self.open.retain(|start| start.at > first);
                } else if !self.whole || !self.trim(window)? {
                    return Ok(None);
                }
                continue;
            }
            let room = usize::try_from(self.reach() - self.at).unwrap_or(usize::MAX);
            let is_last = window.view(self.at, room.min(HEAD))?.len() < HEAD;
            let here = window.here(self.at);
            let here = here.get(..room).unwrap_or(here);
            // A head that is only partly here has to wait, unless nothing follows.
            let missing = if is_last { 0 } else { HEAD - 1 };
            let count = left.min(here.len() - missing);
            let mut places = usize::from(self.seen)..count;
            let head = places.find_map(|at| Some((at, Head::read(here.get(at..)?, info)?)));
            let until = head.map_or(count, |(at, _)| at);
            self.pass(here.get(..until).unwrap_or(here), info);
            self.seen = head.is_some();
            if let Some((_, head)) = head {
                self.meet(head);
            }
        }
    }

    // The next frame that is not within an open one.
    fn ready(&mut self) -> Option<Frame> {
        loop {
            let start = self.open.first().map_or(u64::MAX, |start| start.at);
            let frame = *self.found.front().filter(|frame| frame.at < start)?;
            self.found.pop_front();
            if self.is_after(&frame.head) {
                (self.next, self.last) = (frame.at + u64::from(frame.size), Some(frame.head));
                return Some(frame);
            }
        }
    }

    // Time never goes back.
    fn is_after(&self, head: &Head) -> bool {
        self.last.is_none_or(|last| head.is_after(&last))
    }

    // Take in bytes in which no head begins.
    fn pass(&mut self, bytes: &[u8], info: &Info) {
        self.at += bytes.len() as u64;
        // Whatever is longer than any frame never was one.
        self.open
            .retain(|start| self.at - start.at <= info.longest(start.head.samples));
        for start in &mut self.open {
            start.sum = frame::long(start.sum, bytes);
        }
    }

    // A head begins here.
    fn meet(&mut self, head: Head) {
        self.close(Some(head));
        if self.is_after(&head) {
            if self.open.len() == MAX_OPEN {
                // The first one is the most likely to be right.
                self.open.remove(1);
            }
            self.open.push(Start {
                at: self.at,
                head,
                sum: 0,
            });
        }
    }

    // A frame can end here. Then nothing within it is one.
    fn close(&mut self, next: Option<Head>) {
        let mut starts = self.open.iter().enumerate();
        let Some((which, &Start { at, head, .. })) = starts.find(|(_, start)| start.sum == 0)
        else {
            return;
        };
        self.open.truncate(which);
        while self.found.back().is_some_and(|frame| frame.at > at) {
            self.found.pop_back();
        }
        if self.found.len() == MAX_INNER {
            self.open.clear();
        }
        self.found.push_back(Frame {
            at,
            // No frame is that long.
            size: u32::try_from(self.at - at).unwrap_or(u32::MAX),
            head,
            next,
        });
    }

    // Leave out the tags behind the sound, and go back to where the last frame begins.
    // False if there are none.
    fn trim(&mut self, window: &Window) -> Result<bool, Need> {
        if self.trimmed || self.next == self.end {
            return Ok(false);
        }
        let end = end(window)?.clamp(self.next, self.end);
        self.trimmed = true;
        if end == self.end {
            return Ok(false);
        }
        (self.at, self.seen, self.end) = (self.next, false, end);
        self.open.clear();
        Ok(true)
    }
}

/// Where the sound ends. Other programs put their tags behind it.
pub fn end(window: &Window) -> Result<u64, Need> {
    let from = window.size().saturating_sub((ID3 + APE) as u64);
    let tags = tags(window.view(from, ID3 + APE)?);
    Ok(window.size().saturating_sub(tags))
}

/// How many bytes at the end of a file are tags, by its last ones.
fn tags(data: &[u8]) -> u64 {
    let (rest, id3) = match data.split_last_chunk::<ID3>() {
        Some((rest, tag)) if tag.starts_with(b"TAG") => (rest, ID3 as u64),
        _ => (data, 0),
    };
    let ape = match rest.split_last_chunk::<APE>() {
        Some((_, foot)) if foot.starts_with(b"APETAGEX") => {
            let head = riff::word(foot, 20).is_some_and(|flags| flags >> 31 == 1);
            u64::from(riff::word(foot, 12).unwrap_or(0)) + if head { APE as u64 } else { 0 }
        }
        _ => 0,
    };
    id3 + ape
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::flac::frame::tests::{INFO, head};

    /// So many frames, and where each one begins.
    fn frames(count: u64) -> (Vec<u8>, Vec<u64>) {
        let (mut bytes, mut places) = (Vec::new(), Vec::new());
        for number in 0..count {
            let mut frame = head(&INFO, false, number, 4096);
            frame.extend((0..20 + number * 7 % 30).map(|at| (at * number) as u8));
            frame.extend(frame::long(0, &frame).to_be_bytes());
            places.push(bytes.len() as u64);
            bytes.extend(frame);
        }
        (bytes, places)
    }

    /// Where the frames begin that a walk finds, if every read is as short as it can be.
    fn follow(walk: &mut Walk, window: &mut Window, bytes: &[u8]) -> Vec<u64> {
        let mut found = Vec::new();
        loop {
            match walk.next(window, &INFO) {
                Ok(Some(frame)) => found.push(frame.at),
                Ok(None) => return found,
                Err(need) => {
                    let part = &bytes[need.offset as usize..][..need.count];
                    window.fill(need, part);
                }
            }
        }
    }

    #[test]
    fn a_walk_can_go_on_behind_any_place() {
        let (bytes, places) = frames(12);
        let size = bytes.len() as u64;
        for end in 0..=size {
            let mut window = Window::new(size, 1);
            let mut walk = Walk::new(0, end, false);
            let mut found = follow(&mut walk, &mut window, &bytes);
            // A frame counts once the next one begins.
            let begun = places.iter().filter(|&&place| place < end).count();
            assert_eq!(found, places[..begun.saturating_sub(1)], "{end}");
            walk.extend(size);
            found.extend(follow(&mut walk, &mut window, &bytes));
            assert_eq!(found, places, "{end}");
        }
    }

    #[test]
    fn a_walk_can_begin_anywhere() {
        let (bytes, places) = frames(12);
        let size = bytes.len() as u64;
        for from in 0..=size {
            let mut window = Window::new(size, 1);
            let found = follow(&mut Walk::new(from, size, true), &mut window, &bytes);
            let first = places.partition_point(|&place| place < from);
            assert_eq!(found, places[first..], "{from}");
        }
    }

    #[test]
    fn the_last_bytes_of_a_file_can_be_tags() {
        let foot = |size: u32, flags: u32| {
            let numbers = [2000, size, 1, flags].map(u32::to_le_bytes);
            [&b"APETAGEX"[..], &numbers.concat(), &[0; 8]].concat()
        };
        let old = [&b"TAG"[..], &[0; 125]].concat();
        let short = foot(1000, 0);
        // The size leaves out a head.
        let long = foot(1000, 1 << 31);
        for (tail, size) in [
            (vec![7; 160], 0),
            (old.clone(), 128),
            ([&[7; 32], &old[..]].concat(), 128),
            (short.clone(), 1000),
            (long.clone(), 1032),
            ([&short[..], &old].concat(), 1128),
            ([&long[..], &old].concat(), 1160),
            // Another one behind, and one that is not whole.
            ([&old[..], &short].concat(), 1000),
            (old[1..].to_vec(), 0),
            (short[1..].to_vec(), 0),
            (foot(u32::MAX, 1 << 31), u64::from(u32::MAX) + 32),
        ] {
            assert_eq!(tags(&tail), size, "{tail:x?}");
        }
    }
}
