//! One piece of a subtitle track that comes in segments.

use super::{Cue, MAX_BYTES, fragment, parse, parse_ttml_segment};
use crate::{
    adaptive::{hls, smooth},
    time::Time,
};
use std::borrow::Cow;

/// How a segment holds its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// What an HLS playlist lists: WebVTT with a map to the media clock, or TTML
    /// in MP4 if its setup says so.
    Hls,
    /// A WebVTT document.
    WebVtt,
    /// A TTML document.
    Ttml,
    /// WebVTT in MP4.
    Wvtt,
    /// TTML in MP4.
    Stpp,
}

impl Format {
    /// The format that a DASH manifest names.
    pub fn of(mime: &str) -> Option<Self> {
        Some(match mime {
            "text/vtt" => Self::WebVtt,
            "application/ttml+xml" => Self::Ttml,
            "wvtt" => Self::Wvtt,
            "stpp" => Self::Stpp,
            _ => return None,
        })
    }

    /// A short name for a menu.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hls | Self::WebVtt => "webvtt",
            Self::Ttml => "ttml",
            Self::Wvtt => "wvtt",
            Self::Stpp => "stpp",
        }
    }
}

/// Where a segment lies.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    /// How it holds its text.
    pub format: Format,
    /// Its start on the timeline.
    pub start: Time,
    /// Its end on the timeline.
    pub end: Time,
    /// What to add to the times on its media clock.
    pub shift: Time,
}

type Result<T> = std::result::Result<T, &'static str>;

impl Piece {
    /// The cues of a segment, on the timeline. They keep their whole length, even
    /// where a packager repeats one in the next segment. `path` names the segment,
    /// because Smooth Streaming times its fragments in a way of its own.
    pub fn read(&self, path: &str, setup: &[u8], data: &[u8]) -> Result<Vec<Cue>> {
        if setup.len().saturating_add(data.len()) > MAX_BYTES {
            return Err("The subtitles exceed 2 MiB.");
        }
        let mark = b"\xef\xbb\xbf";
        let document = setup.strip_prefix(mark).unwrap_or(setup);
        // Only the setup tells what an HLS playlist holds.
        let binary = !setup.is_empty() && !document.starts_with(b"WEBVTT");
        let format = match self.format {
            Format::Hls if binary => Format::Stpp,
            format => format,
        };
        let data = if smooth::is_fragment(path) {
            Cow::Owned(smooth::fragment(path, data)?)
        } else {
            Cow::Borrowed(data)
        };
        let shift = self.shift.as_seconds();
        if let Format::Wvtt | Format::Stpp = format {
            return fragment::parse(setup, &data, format.name(), shift);
        }
        let bytes = if setup.is_empty() {
            data
        } else {
            Cow::Owned([setup, &data].concat())
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| "Invalid subtitle encoding.")?;
        let text = text.trim_start_matches('\u{feff}');
        let shift = match format {
            Format::Hls => hls::webvtt_offset(text, self.start, self.shift)?.as_seconds(),
            Format::WebVtt if text.split_whitespace().next() == Some("WEBVTT") => shift,
            Format::Ttml if text.trim_start().starts_with('<') => shift,
            _ => return Err("Invalid subtitle format."),
        };
        let mut cues = if format == Format::Ttml {
            let end = self.end.as_seconds() - shift;
            parse_ttml_segment(text, end).ok_or("Invalid TTML segment.")?
        } else {
            match parse(text) {
                Some(cues) => cues,
                None if text.starts_with("WEBVTT") && !text.contains("-->") => Vec::new(),
                None => return Err("Invalid subtitle document."),
            }
        };
        for cue in &mut cues {
            cue.start += shift;
            cue.end += shift;
        }
        Ok(cues)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(format: Format) -> Piece {
        let seconds = |value| Time::from_seconds(value).unwrap();
        Piece {
            format,
            start: seconds(3.0),
            end: seconds(4.5),
            shift: seconds(0.5),
        }
    }

    #[test]
    fn a_document_moves_to_its_place_on_the_timeline() {
        let timed = br#"<tt><body><p begin="2.5s">Here</p></body></tt>"#;
        let cues = piece(Format::Ttml).read("a", &[], timed).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (3.0, 4.5));
        let quiet = piece(Format::Ttml).read("a", &[], b"<tt><body/></tt>");
        assert_eq!(quiet, Ok(Vec::new()));
        let vtt = b"\xef\xbb\xbfWEBVTT\n\n00:03.000 --> 00:05.000\nThere\n";
        let cues = piece(Format::WebVtt).read("a", &[], vtt).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (3.5, 5.5));
        assert_eq!(cues[0].text, "There");
    }

    #[test]
    fn a_header_from_the_playlist_belongs_to_every_segment() {
        let header = b"WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:270000\n\n";
        let cue = b"00:00.250 --> 00:01.000\nMapped\n";
        let cues = piece(Format::Hls).read("a", header, cue).unwrap();
        assert_eq!((cues[0].start, cues[0].end), (3.75, 4.5));
        assert_eq!(piece(Format::Hls).read("a", header, b""), Ok(Vec::new()));
    }

    #[test]
    fn what_is_not_a_subtitle_is_refused() {
        let page = b"<html>Not found</html>";
        for format in [Format::Hls, Format::WebVtt, Format::Wvtt, Format::Stpp] {
            assert!(piece(format).read("a", &[], page).is_err(), "{format:?}");
        }
        assert!(piece(Format::Ttml).read("a", &[], b"\xff").is_err());
        let large = vec![b' '; MAX_BYTES + 1];
        assert!(piece(Format::WebVtt).read("a", &[], &large).is_err());
    }
}
