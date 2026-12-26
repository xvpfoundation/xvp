//! What the tags of a file say, whichever kind they are.

use super::{About, Chapter, MAX_COVER, Part, Tags};
use crate::order::{rank, sort_by_key};
use std::borrow::Cow;

/// What the tags of a file say. The first one that names a field counts.
#[derive(Default)]
pub struct Labels {
    pub tags: Tags,
    pub chapters: Vec<Chapter>,
    /// A picture, and whether it shows the front.
    cover: Option<(Part, bool)>,
}

impl Labels {
    /// Whether the title is known. Nobody waits for the rest.
    pub fn is_named(&self) -> bool {
        self.tags.text.iter().any(|(field, _)| *field == "title")
    }

    /// The best picture so far.
    pub fn cover(&self) -> Option<Part> {
        self.cover.map(|(part, _)| part)
    }

    /// Take a picture from this place on, if it is one that everybody can show.
    pub fn show(&mut self, data: &[u8], offset: u64, end: u64, front: bool) {
        let known = [&b"\xff\xd8\xff"[..], b"\x89PNG\r\n\x1a\n"];
        let size = usize::try_from(end.saturating_sub(offset)).unwrap_or(usize::MAX);
        let data = data.get(..size).unwrap_or(data);
        if known.iter().any(|start| data.starts_with(start))
            && size <= MAX_COVER
            && self.cover.is_none_or(|(_, known)| front && !known)
        {
            self.cover = Some((Part { offset, size }, front));
        }
    }

    /// All of it, for a file that lasts so many seconds.
    pub fn about(self, duration: f64) -> About {
        About {
            cover: self.cover(),
            chapters: in_order(self.chapters, duration),
            tags: self.tags,
            duration,
            ..About::default()
        }
    }
}

/// Chapters in order. Each ends where the next one begins, and the last one with the file.
pub fn in_order(mut chapters: Vec<Chapter>, end: f64) -> Vec<Chapter> {
    sort_by_key(&mut chapters, |chapter| rank(chapter.start));
    let starts = chapters.iter().skip(1).map(|next| next.start);
    let ends: Vec<_> = starts.chain([end]).collect();
    for (chapter, end) in chapters.iter_mut().zip(ends) {
        chapter.end = end;
    }
    chapters.retain(|chapter| chapter.end > chapter.start);
    chapters
}

/// What comes before the first zero.
pub fn until_zero(data: &[u8]) -> &[u8] {
    data.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// Text in the letters of western Europe, as the old standards want it. Many programs write
/// UTF-8 instead, and nothing else looks like that.
pub fn plain(data: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(data) {
        Ok(text) => text.into(),
        Err(_) => data.iter().map(|&byte| char::from(byte)).collect(),
    }
}
