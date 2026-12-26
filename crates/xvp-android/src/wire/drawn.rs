//! Which pictures of subtitles Kotlin has.

use std::sync::Arc;
use xvp_core::captions::{Cue, Picture};

/// The pictures of a message about cues, each with a number. The pixels of one travel once,
/// and as long as it is on the screen only its number does.
#[derive(Debug, Default)]
pub struct Drawn {
    last: u32,
    all: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    number: u32,
    /// Whether Kotlin has not seen it yet.
    is_new: bool,
    picture: Arc<Picture>,
}

impl Drawn {
    /// Take the cues of the next message. Kotlin forgets all other pictures then.
    pub fn renew<'a>(&mut self, cues: impl Iterator<Item = &'a Cue>) {
        let before = std::mem::take(&mut self.all);
        for picture in cues.filter_map(|cue| cue.picture.as_ref()) {
            if self.number(picture).is_some() {
                continue;
            }
            let known = before.iter().find(|entry| entry.picture == *picture);
            let number = known.map(|entry| entry.number);
            let is_new = number.is_none();
            let number = number.unwrap_or_else(|| {
                self.last += 1;
                self.last
            });
            let picture = Arc::clone(picture);
            self.all.push(Entry {
                number,
                is_new,
                picture,
            });
        }
    }

    /// The number of a picture, and whether its pixels have to go along.
    pub(super) fn number(&self, picture: &Picture) -> Option<(u32, bool)> {
        let entry = self.all.iter().find(|entry| *entry.picture == *picture)?;
        Some((entry.number, entry.is_new))
    }
}
