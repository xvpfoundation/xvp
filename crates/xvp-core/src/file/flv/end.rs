//! Find out when a film ends, by the last tags of its file.

use super::Flv;
use super::clock::Clock;
use super::tag::{LOOK, TAIL, Tag, nanos};
use super::walk::Tags;
use crate::file::window::{Need, READ, Window};

/// How much of the end to look at first. That holds a few pictures and their sound.
const FIRST: u64 = 64 * 1024;
/// How much at most, if the end is damaged.
const MOST: u64 = 1024 * 1024;

/// A look at the last tags.
pub struct End {
    /// How many bytes at the end of the file to look at.
    span: u64,
    way: Way,
    /// When the last one ends, in nanoseconds.
    last: Option<i64>,
}

enum Way {
    /// Go to the end from the first tag in there.
    Follow(Tags),
    /// None begins there, so the last one is longer. Its size follows it.
    Size,
    /// It should be here.
    Last(u64),
}

impl End {
    /// Start with the last bytes of a file.
    pub fn new(file: &Flv) -> Self {
        Self {
            span: FIRST,
            way: follow(file, FIRST),
            last: None,
        }
    }

    /// When the last sound or picture ends, in nanoseconds. Nothing if there is none near
    /// the end of the file.
    pub fn run(&mut self, window: &Window, file: &Flv) -> Result<Option<i64>, Need> {
        loop {
            let next = match &mut self.way {
                Way::Follow(tags) => {
                    while let Some(tag) = tags.next(window, file)? {
                        self.last = self.last.max(end(file, &tag));
                    }
                    (self.span == FIRST).then_some(Way::Size)
                }
                Way::Size => {
                    let end = file.size.saturating_sub(TAIL);
                    let size = window.view(end, TAIL as usize)?;
                    let size = size.first_chunk().map(|size| u32::from_be_bytes(*size));
                    let at = size.and_then(|size| end.checked_sub(size.into()));
                    // Without the end of the last tag, this can be anything.
                    let at = at.filter(|at| (file.first.at..end).contains(at));
                    at.map(Way::Last)
                }
                &mut Way::Last(at) => {
                    let bytes = window.view(at, LOOK)?;
                    let tag = Tag::read(at, bytes).filter(|tag| tag.next == file.size);
                    let tag = tag.filter(|tag| file.knows(tag, bytes));
                    self.last = tag.and_then(|tag| end(file, &tag));
                    None
                }
            };
            if self.last.is_some() {
                return Ok(self.last);
            }
            self.way = match next {
                Some(way) => way,
                None if self.span < MOST.min(file.size - file.first.at) => {
                    self.span *= 4;
                    follow(file, self.span)
                }
                None => return Ok(None),
            };
        }
    }

    /// How long a read should be at least. What is far from the end comes as a whole.
    pub fn ahead(&self) -> usize {
        if self.span > FIRST { READ } else { 0 }
    }
}

fn follow(file: &Flv, span: u64) -> Way {
    let from = file.size.saturating_sub(span).max(file.first.at);
    Way::Follow(Tags::between(from, file.size))
}

// When the sound or the picture in a tag ends, if a track has it.
fn end(file: &Flv, tag: &Tag) -> Option<i64> {
    let mut entries = file.entries.iter();
    let own = entries.find(|entry| tag.is_media() && entry.has(tag))?;
    let time = nanos(Clock::new(file.part(tag.at)).read(tag.stamp));
    Some(time.saturating_add(tag.later.saturating_add(own.lasts)))
}
