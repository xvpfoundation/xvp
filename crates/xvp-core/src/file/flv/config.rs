//! Another configuration in the middle of a file.
//!
//! Recordings that were joined, and streams whose sender changed its mind, have one. A
//! track has a single description, so what a decoder has to know later goes in front of
//! the next independent picture, as in formats that have no other place for it. Both
//! write the size of each header in front of it, so the bytes come from the file as they
//! are.

use super::tag::{AAC, AVC, FLAC, HEVC, OPUS, Tag};
use crate::file::track::{Kind, Track};
use std::ops::Range;

/// The longest configuration worth reading. Two or three headers make it up.
pub const LONGEST: u32 = 64 * 1024;

/// How many bytes state the size of a unit in a picture.
fn width(codec: u32, record: &[u8]) -> Option<u8> {
    let at = if codec == AVC { 4 } else { 21 };
    record.get(at).map(|byte| (byte & 3) + 1)
}

/// The headers for a decoder in a record, each with the two bytes of its size.
fn headers(codec: u32, record: &[u8]) -> Option<Vec<Range<usize>>> {
    let mut found = Vec::new();
    let mut take = |at: &mut usize, count: usize, wanted: bool| {
        for _ in 0..count {
            let size = u16::from_be_bytes(*record.get(*at..)?.first_chunk()?);
            let end = *at + 2 + usize::from(size);
            record.get(..end)?;
            if wanted {
                found.push(*at..end);
            }
            *at = end;
        }
        Some(())
    };
    if codec == AVC {
        let mut at = 5;
        for most in [31, 255] {
            let count = record.get(at)? & most;
            at += 1;
            take(&mut at, count.into(), true)?;
        }
    } else {
        let mut at = 23;
        for _ in 0..*record.get(22)? {
            let &[kind, high, low] = record.get(at..)?.first_chunk()?;
            at += 3;
            // The others are remarks.
            let wanted = matches!(kind & 63, 32..=34);
            take(&mut at, u16::from_be_bytes([high, low]).into(), wanted)?;
        }
    }
    Some(found)
}

/// Where the parts lie that turn a new configuration into units of a picture, for a track
/// that began with an `old` one. None if a decoder cannot go on from there.
pub fn parts(tag: &Tag, old: &[u8], record: &[u8]) -> Option<Vec<(u64, u32)>> {
    if !matches!(tag.codec, AVC | HEVC) {
        // Independent pictures of the other codecs have everything in them.
        return Some(Vec::new());
    }
    let width = width(tag.codec, record)?;
    if width < 2 || Some(width) != self::width(tag.codec, old) {
        return None;
    }
    // A longer size begins with zeros. Those of the number of the stream will do, or
    // those of the header of the file, which tells where the first tag is.
    let zeros = if tag.stream == [0; 3] { tag.at + 8 } else { 5 };
    let mut parts = Vec::new();
    for header in headers(tag.codec, record)? {
        if width > 2 {
            parts.push((zeros, u32::from(width) - 2));
        }
        parts.push((tag.offset + header.start as u64, header.len() as u32));
    }
    Some(parts)
}

/// Whether a decoder of sound that got one configuration can take what follows another.
pub fn is_alike(codec: u32, one: &[u8], other: &[u8]) -> bool {
    let aac = |config: &[u8]| {
        let mut track = Track::new(Kind::Audio, 1);
        track.config = config.to_vec();
        let known = track.describe_aac(config);
        known.or_else(|| track.describe_layout(config))?;
        Some((track.profile, track.core_rate(), track.channels))
    };
    one == other
        || match codec {
            // Writers can add how the upper band is coded, which a decoder finds as well.
            AAC => aac(one).is_some_and(|one| aac(other) == Some(one)),
            // The rate, the channels and the depth. FFmpeg repeats it at the end, when it
            // knows how long the sound is.
            FLAC => {
                let format =
                    |info: &[u8]| Some(u32::from_be_bytes(*info.get(10..)?.first_chunk()?) >> 4);
                format(one).is_some_and(|one| format(other) == Some(one))
            }
            // How many channels, and what they mean.
            OPUS => one.get(9) == other.get(9) && one.get(18..) == other.get(18..),
            _ => true,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AVCC: &[u8] = b"\x01\x64\0\x0c\xff\xe1\0\x03\x67\x64\0\x01\0\x02\x68\xef\xfd\xf8\xf8\0";

    fn tag(kind: u8, stream: u8, second: &[u8], record: &[u8]) -> Tag {
        let size = (second.len() + record.len()) as u32;
        let [_, a, b, c] = size.to_be_bytes();
        let head = [kind, a, b, c, 0, 0, 0, 0, 0, 0, stream];
        let tag = Tag::read(1000, &[&head, second, record].concat()).unwrap();
        assert_eq!(tag.size as usize, record.len());
        tag
    }

    #[test]
    fn new_headers_become_units_of_a_picture() {
        let tag = tag(9, 0, &[0x17, 0, 0, 0, 0], AVCC);
        let at = tag.offset;
        // The zeros of the stream number, and then size and header.
        let expected = [(1008, 2), (at + 6, 5), (1008, 2), (at + 12, 4)];
        assert_eq!(parts(&tag, AVCC, AVCC).unwrap(), expected);
        // Sizes of two bytes need no zeros.
        let mut short = AVCC.to_vec();
        short[4] = 0xfd;
        let expected = [(at + 6, 5), (at + 12, 4)];
        assert_eq!(parts(&tag, &short, &short).unwrap(), expected);
        // Other sizes than before would turn every picture into noise.
        assert_eq!(parts(&tag, AVCC, &short), None);
        for end in 0..14 {
            assert_eq!(parts(&tag, AVCC, &AVCC[..end]), None);
        }
    }

    #[test]
    fn zeros_come_from_the_header_of_the_file_if_the_stream_has_a_number() {
        let tag = tag(9, 1, &[0x17, 0, 0, 0, 0], AVCC);
        assert_eq!(parts(&tag, AVCC, AVCC).unwrap()[0], (5, 2));
    }

    #[test]
    fn headers_of_hevc_come_without_remarks() {
        let mut record = vec![1; 23];
        (record[21], record[22]) = (0x0f, 3);
        record.extend(b"\xa0\0\x01\0\x02\x40\x01\xa1\0\x02\0\x02\x42\x01\0\x01\x42");
        record.extend(b"\x27\0\x01\0\x03\x4e\x01\x05");
        let tag = tag(9, 0, b"\x90hvc1", &record);
        let sizes: Vec<_> = parts(&tag, &record, &record).unwrap();
        let sizes: Vec<_> = sizes.iter().map(|part| part.1).collect();
        assert_eq!(sizes, [2, 4, 2, 4, 2, 3]);
    }

    #[test]
    fn pictures_of_other_codecs_have_their_headers_in_them() {
        let tag = tag(9, 0, b"\x90av01", &[0x81, 0, 0, 0]);
        assert_eq!(parts(&tag, &[], &[0x81, 1, 1, 1]), Some(Vec::new()));
    }

    #[test]
    fn sound_is_alike_if_its_rate_and_channels_are() {
        // With and without a word about the upper band.
        assert!(!is_alike(AAC, &[0x11, 0x90], &[0x11, 0x88, 0x56, 0xe5, 0]));
        assert!(is_alike(AAC, &[0x11, 0x88], &[0x11, 0x88, 0x56, 0xe5, 0]));
        assert!(!is_alike(AAC, &[0x11, 0x90], &[0x12, 0x10]));
        assert!(!is_alike(AAC, &[0x11, 0x90], &[]));
        let mut info = vec![0; 34];
        info[10..14].copy_from_slice(&[0x0b, 0xb8, 0, 0xf0]);
        let mut late = info.clone();
        (late[13], late[20]) = (0xf5, 7);
        assert!(is_alike(FLAC, &info, &late));
        late[10] = 0x0a;
        assert!(!is_alike(FLAC, &info, &late));
        assert!(is_alike(
            OPUS,
            b"OpusHead\x01\x02\x38\x01\0\0\0\0\0\0\0",
            b"OpusHead\x01\x02\0\0\0\0\0\0\0\0\0"
        ));
        assert!(!is_alike(
            OPUS,
            b"OpusHead\x01\x02\0\0\0\0\0\0\0\0\0",
            b"OpusHead\x01\x01\0\0\0\0\0\0\0\0\0"
        ));
    }
}
