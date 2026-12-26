//! Descriptive tags and cover art, from the two places that hold them.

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
                // A version in front, except in QuickTime files.
                let body = match body.get(4..8) {
                    Some(b"hdlr") => body,
                    _ => body.get(4..).unwrap_or_default(),
                };
                for (name, item) in Boxes(child(body, b"ilst").unwrap_or_default()) {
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
