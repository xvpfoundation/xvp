//! Descriptive tags and cover art, from the places that hold them.

use super::{Boxes, child, half, place, word};
use crate::file::{MAX_COVER, Tags};
use std::ops::Range;

fn field(name: &[u8; 4]) -> Option<&'static str> {
    Some(match name {
        b"\xa9nam" => "title",
        b"\xa9ART" => "artist",
        b"\xa9alb" => "album",
        b"aART" => "album_artist",
        b"\xa9wrt" => "composer",
        b"\xa9gen" => "genre",
        b"\xa9day" => "date",
        b"trkn" => "track",
        b"disk" => "disc",
        b"cprt" | b"\xa9cpy" => "copyright",
        _ => return None,
    })
}

// The names that Apple's programs write out.
fn long_field(name: &[u8]) -> Option<&'static str> {
    Some(match name.strip_prefix(b"com.apple.quicktime.")? {
        b"title" => "title",
        b"artist" => "artist",
        b"album" => "album",
        b"author" => "author",
        b"creationdate" => "date",
        b"copyright" => "copyright",
        _ => return None,
    })
}

// A version is in front of a `meta` box, except in QuickTime files.
fn unversioned(meta: &[u8]) -> &[u8] {
    match meta.get(4..8) {
        Some(b"hdlr") => meta,
        _ => meta.get(4..).unwrap_or_default(),
    }
}

/// Tags, and where a cover picture lies in the header.
#[derive(Default)]
pub(super) struct Labels {
    pub tags: Tags,
    pub cover: Range<usize>,
}

impl Labels {
    /// Read a `udta` box of the movie.
    pub fn read(&mut self, udta: &[u8], header: &[u8]) {
        for (name, body) in Boxes(udta) {
            if name == b"meta" {
                let list = child(unversioned(body), b"ilst");
                for (name, item) in Boxes(list.unwrap_or_default()) {
                    if let Some(data) = child(item, b"data") {
                        self.item(name, data, header);
                    }
                }
            } else if name[0] == 0xa9
                && let Some(size) = half(body, 0)
                && let Some(text) = body.get(4..4 + usize::from(size))
            {
                self.tags.push(field(name), text);
            }
        }
    }

    /// Read a `meta` box that names its fields in a list, and whose items have the numbers of
    /// those names. The fields that are here already stay.
    pub fn read_long(&mut self, meta: &[u8]) {
        let meta = unversioned(meta);
        // After a version and their count, the names look like boxes.
        let keys = child(meta, b"keys").and_then(|keys| keys.get(8..));
        let names: Vec<_> = Boxes(keys.unwrap_or_default())
            .map(|(space, name)| long_field(name).filter(|_| space == b"mdta"))
            .collect();
        for (number, item) in Boxes(child(meta, b"ilst").unwrap_or_default()) {
            let place = (u32::from_be_bytes(*number) as usize).checked_sub(1);
            let field = place.and_then(|place| *names.get(place)?);
            // This kind is a text in UTF-8.
            if let Some(data) = child(item, b"data")
                && word(data, 0) == Some(1)
            {
                self.tags.push(field, data.get(8..).unwrap_or_default());
            }
        }
    }

    fn item(&mut self, name: &[u8; 4], data: &[u8], header: &[u8]) {
        let Some((kind, value)) = word(data, 0).zip(data.get(8..)) else {
            return;
        };
        match name {
            b"covr" if matches!(kind, 13 | 14) && value.len() <= MAX_COVER => {
                if self.cover.is_empty() {
                    self.cover = place(header, value);
                }
            }
            // The number of this one and of all, after two unused bytes.
            b"trkn" | b"disk" => {
                let Some(number) = half(value, 2).filter(|&n| n > 0) else {
                    return;
                };
                let text = match half(value, 4) {
                    None | Some(0) => number.to_string(),
                    Some(total) => format!("{number}/{total}"),
                };
                self.tags.push(field(name), text.as_bytes());
            }
            _ if kind == 1 => self.tags.push(field(name), value),
            _ => {}
        }
    }
}
