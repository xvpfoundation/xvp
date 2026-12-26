//! How large pictures are, as they say it themselves. Notes in a file can be wrong.

use super::tag::{AV1, HEVC, SCREEN, SCREEN_2, SORENSON, VP6, VP6_ALPHA, VP8, VP9};
use crate::file::track::bits;
use crate::transmux::hevc_size;

/// How much of a picture has all of that.
pub const HEAD: usize = 128;

/// Bits in the order in which they are written.
struct Bits<'a>(&'a [u8], usize);

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Option<u32> {
        bits(self.0, &mut self.1, count)
    }

    fn flag(&mut self) -> Option<bool> {
        self.take(1).map(|bit| bit == 1)
    }

    fn skip(&mut self, count: usize) {
        self.1 += count;
    }
}

/// The width and height of an independent picture, by its codec, by what the decoder
/// got to know before and by its first [`HEAD`] bytes.
pub fn size(codec: u32, config: &[u8], picture: &[u8]) -> Option<(u32, u32)> {
    let size = match codec {
        HEVC => hevc_size(config)?,
        AV1 => {
            // A record can leave it to the pictures.
            let own = config.get(4..).and_then(av1);
            own.or_else(|| av1(picture))?
        }
        VP9 => vp9(picture)?,
        VP8 => {
            let Some(&[_, _, _, 0x9d, 1, 0x2a, a, b, c, d]) = picture.first_chunk() else {
                return None;
            };
            let side = |low, high| u32::from(u16::from_le_bytes([low, high]) & 0x3fff);
            (side(a, b), side(c, d))
        }
        SORENSON => sorenson(picture)?,
        VP6 => vp6(config, picture)?,
        // Where the picture of the transparent parts begins comes first.
        VP6_ALPHA => vp6(config, picture.get(3..)?)?,
        SCREEN | SCREEN_2 => {
            let mut bits = Bits(picture, 4);
            let width = bits.take(12)?;
            bits.skip(4);
            (width, bits.take(12)?)
        }
        _ => return None,
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// The header of a picture of H.263 as Sorenson changed it.
fn sorenson(picture: &[u8]) -> Option<(u32, u32)> {
    let mut bits = Bits(picture, 0);
    if bits.take(17)? != 1 {
        return None;
    }
    // Its version and its number.
    bits.skip(5 + 8);
    Some(match bits.take(3)? {
        0 => (bits.take(8)?, bits.take(8)?),
        1 => (bits.take(16)?, bits.take(16)?),
        2 => (352, 288),
        3 => (176, 144),
        4 => (128, 96),
        5 => (320, 240),
        6 => (160, 120),
        _ => return None,
    })
}

/// The header of a picture of VP6 counts blocks. FLV tells how much of the last ones is
/// too much.
fn vp6(config: &[u8], picture: &[u8]) -> Option<(u32, u32)> {
    let &[first, second, ..] = picture else {
        return None;
    };
    if first & 0x80 != 0 {
        return None;
    }
    // Two streams or the simple profile take an offset more.
    let at = if first & 1 == 1 || second & 6 == 0 {
        4
    } else {
        2
    };
    let &[rows, columns] = picture.get(at..)?.first_chunk()?;
    let extra = u32::from(*config.first()?);
    let width = (u32::from(columns) * 16).checked_sub(extra >> 4)?;
    let height = (u32::from(rows) * 16).checked_sub(extra & 15)?;
    Some((width, height))
}

/// The uncompressed header of VP9.
fn vp9(picture: &[u8]) -> Option<(u32, u32)> {
    let mut bits = Bits(picture, 0);
    if bits.take(2)? != 2 {
        return None;
    }
    let profile = bits.take(1)? | bits.take(1)? << 1;
    bits.skip(usize::from(profile == 3));
    // It is not one from before, and stands alone.
    if bits.take(2)? != 0 {
        return None;
    }
    bits.skip(2);
    if bits.take(24)? != 0x49_8342 {
        return None;
    }
    bits.skip(usize::from(profile >= 2));
    let red_green_blue = bits.take(3)? == 7;
    bits.skip(match (red_green_blue, profile & 1) {
        (false, 0) => 1,
        (false, _) => 4,
        (true, 0) => return None,
        (true, _) => 1,
    });
    Some((bits.take(16)? + 1, bits.take(16)? + 1))
}

/// The sequence header among the units of AV1.
fn av1(units: &[u8]) -> Option<(u32, u32)> {
    let mut rest = units;
    loop {
        let head = *rest.split_off_first()?;
        if head & 4 != 0 {
            rest.split_off_first()?;
        }
        // Without a size it is the last one.
        let unit = if head & 2 == 0 {
            std::mem::take(&mut rest)
        } else {
            let mut size = 0;
            for shift in (0..56).step_by(7) {
                let byte = *rest.split_off_first()?;
                size |= u64::from(byte & 127) << shift;
                if byte < 128 {
                    break;
                }
            }
            let size = usize::try_from(size).ok()?;
            let unit = rest.get(..size).unwrap_or(rest);
            rest = rest.get(size..).unwrap_or(&[]);
            unit
        };
        if head >> 3 & 15 == 1 {
            return sequence(unit);
        }
    }
}

/// Clause 5.5.1 of the AV1 specification, as far as the size.
fn sequence(unit: &[u8]) -> Option<(u32, u32)> {
    let mut bits = Bits(unit, 0);
    bits.skip(3 + 1);
    let reduced = bits.flag()?;
    if reduced {
        bits.skip(5);
    } else {
        let mut decoder = None;
        if bits.flag()? {
            bits.skip(32 + 32);
            if bits.flag()? {
                // A number that begins with as many zeros as it has bits after the first.
                let mut zeros = 0;
                while !bits.flag()? {
                    zeros += 1;
                }
                bits.skip(zeros);
            }
            if bits.flag()? {
                decoder = Some(bits.take(5)? as usize + 1);
                bits.skip(32 + 5 + 5);
            }
        }
        let display = bits.flag()?;
        for _ in 0..=bits.take(5)? {
            bits.skip(12);
            if bits.take(5)? > 7 {
                bits.skip(1);
            }
            if let Some(length) = decoder
                && bits.flag()?
            {
                bits.skip(2 * length + 1);
            }
            if display && bits.flag()? {
                bits.skip(4);
            }
        }
    }
    let (width, height) = (bits.take(4)? as usize + 1, bits.take(4)? as usize + 1);
    Some((bits.take(width)? + 1, bits.take(height)? + 1))
}

#[cfg(test)]
mod tests {
    use super::super::tag::AVC;
    use super::*;

    /// Bits from pairs of a value and a length, and then zeros up to a whole byte.
    fn pack(fields: &[(u32, usize)]) -> Vec<u8> {
        let each = fields
            .iter()
            .flat_map(|&(value, count)| (0..count).rev().map(move |bit| value >> bit & 1));
        let mut all: Vec<_> = each.collect();
        all.resize(all.len().next_multiple_of(8), 0);
        all.chunks(8)
            .map(|byte| byte.iter().fold(0, |all, &bit| all << 1 | bit as u8))
            .collect()
    }

    fn check(codec: u32, config: &[u8], picture: &[u8], expected: (u32, u32)) {
        assert_eq!(size(codec, config, picture), Some(expected));
        // One that is cut off says nothing, or the same.
        for end in 0..picture.len() {
            let size = size(codec, config, &picture[..end]);
            assert!(size.is_none_or(|size| size == expected));
        }
    }

    #[test]
    fn sorenson_has_numbers_for_usual_sizes() {
        let picture = |fields: &[(u32, usize)]| {
            pack(&[&[(1, 17), (1, 5), (7, 8)], fields, &[(0xff, 8)]].concat())
        };
        check(
            SORENSON,
            &[],
            &picture(&[(0, 3), (200, 8), (100, 8)]),
            (200, 100),
        );
        check(
            SORENSON,
            &[],
            &picture(&[(1, 3), (640, 16), (360, 16)]),
            (640, 360),
        );
        for (number, expected) in [
            (2, (352, 288)),
            (3, (176, 144)),
            (4, (128, 96)),
            (5, (320, 240)),
            (6, (160, 120)),
        ] {
            check(SORENSON, &[], &picture(&[(number, 3)]), expected);
        }
        assert_eq!(size(SORENSON, &[], &picture(&[(7, 3)])), None);
        assert_eq!(size(SORENSON, &[], &picture(&[(0, 3), (0, 16)])), None);
        assert_eq!(size(SORENSON, &[], &[0xff; 20]), None);
    }

    #[test]
    fn vp6_counts_blocks_and_flv_cuts_them() {
        // FFmpeg reads the same size from these.
        let picture = [0, 0x30, 0, 9, 20, 40, 20, 40];
        check(VP6, &[0x84], &picture, (632, 316));
        check(
            VP6_ALPHA,
            &[0x84],
            &[&[0, 0, 9][..], &picture].concat(),
            (632, 316),
        );
        check(VP6, &[0], &[0, 0x36, 20, 40, 20, 40], (640, 320));
        // One that builds on others has no size.
        assert_eq!(size(VP6, &[0], &[0x80, 0x36, 20, 40, 20, 40]), None);
        assert_eq!(size(VP6, &[], &picture), None);
    }

    #[test]
    fn a_recorded_screen_has_blocks_next_to_its_size() {
        check(SCREEN, &[], &[0x31, 0x40, 0x30, 0xb4, 0], (320, 180));
        check(SCREEN_2, &[], &[0x31, 0x40, 0x30, 0xb4, 0], (320, 180));
        assert_eq!(size(SCREEN, &[], &[0x30, 0, 0x30, 0, 0]), None);
    }

    #[test]
    fn a_picture_of_vp9_has_its_size_behind_the_colors() {
        let picture = |profile: u32, colors: &[(u32, usize)]| {
            let head = [(2, 2), (profile & 1, 1), (profile >> 1, 1)];
            let more = if profile == 3 { &[(0, 1)][..] } else { &[] };
            let rest = [(0, 1), (0, 1), (1, 1), (0, 1), (0x49_8342, 24)];
            let size = [(319, 16), (179, 16)];
            pack(&[&head[..], more, &rest, colors, &size].concat())
        };
        check(VP9, &[], &picture(0, &[(2, 3), (0, 1)]), (320, 180));
        check(VP9, &[], &picture(1, &[(2, 3), (0, 4)]), (320, 180));
        check(VP9, &[], &picture(1, &[(7, 3), (0, 1)]), (320, 180));
        check(VP9, &[], &picture(2, &[(1, 1), (5, 3), (0, 1)]), (320, 180));
        check(VP9, &[], &picture(3, &[(1, 1), (5, 3), (0, 4)]), (320, 180));
        assert_eq!(size(VP9, &[], &picture(0, &[(7, 3), (0, 1)])), None);
        assert_eq!(size(VP9, &[], &[0x86, 0, 0, 0, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn a_picture_of_vp8_has_its_size_behind_its_mark() {
        let picture = [0x10, 2, 0, 0x9d, 1, 0x2a, 0x40, 1, 0xb4, 0x40, 0];
        check(VP8, &[], &picture, (320, 180));
        assert_eq!(size(VP8, &[], &[0x11; 12]), None);
    }

    #[test]
    fn av1_tells_its_size_in_the_record_or_in_the_picture() {
        // Written by SVT-AV1.
        const RECORD: &[u8] = b"\x81\0\x0c\0\x0a\x0b\x02\0\0\x05\x21\xe7\xf6\x60\x17\xc0\x02";
        check(AV1, RECORD, &[], (320, 180));
        let picture = [&[0x12, 0][..], &RECORD[4..]].concat();
        check(AV1, &RECORD[..4], &picture, (320, 180));
        // All that can come before the size.
        let timed = pack(&[
            (0, 3),
            (0, 1),
            (0, 1),
            (1, 1),
            (1, 24),
            (0, 8),
            (1, 24),
            (0, 8),
            (1, 1),
            (0b00101, 5),
            (1, 1),
            (9, 5),
            (0, 32),
            (0, 10),
            (1, 1),
            (1, 5),
            (0, 12),
            (8, 5),
            (0, 1),
            (1, 1),
            (0, 21),
            (1, 1),
            (3, 4),
            (0, 12),
            (5, 5),
            (0, 1),
            (0, 1),
            (9, 4),
            (8, 4),
            (639, 10),
            (359, 9),
        ]);
        let unit = [&[0x0a, timed.len() as u8][..], &timed].concat();
        check(AV1, &[], &unit, (640, 360));
        let reduced = pack(&[
            (0, 3),
            (1, 1),
            (1, 1),
            (0, 5),
            (8, 4),
            (7, 4),
            (319, 9),
            (179, 8),
        ]);
        let unit = [&[0x08][..], &reduced].concat();
        check(AV1, &[], &unit, (320, 180));
        assert_eq!(size(AV1, &[], &[0x12, 0, 0x32, 0xff, 0xff]), None);
        assert_eq!(size(AV1, &[], &[0x0a, 40, 0, 0, 0]), None);
        assert_eq!(size(AVC, &[], &[0; 40]), None);
    }
}
