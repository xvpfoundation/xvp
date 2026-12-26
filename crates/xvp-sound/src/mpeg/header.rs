//! What a frame says about itself: clauses 2.4.1.3 and 2.4.2.3.

use super::filter::BANDS;
use crate::{Error, bits::Source};

/// Bits per second in thousands, for all channels together.
const SPEEDS: [[usize; 14]; 4] = [
    // Layer I, and layer II.
    [
        32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ],
    [
        32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ],
    // The same for the lower rates of ISO/IEC 13818-3.
    [
        32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
    ],
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

const RATES: [u32; 3] = [44_100, 48_000, 32_000];

/// How many bits a header has.
pub const HEADER: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Whether this is layer I. Its frames are shorter, and need no tables. The others are
    /// those of layer II.
    pub simple: bool,
    /// Whether the rate is one of those that came with ISO/IEC 13818-3, or lower still.
    pub lower: bool,
    /// Samples per second.
    pub rate: u32,
    /// Bits per second in thousands. A frame can also have a speed that is not in the list,
    /// and does not say which. Then it ends where the next one begins.
    pub speed: Option<usize>,
    /// Whether the frame is a little longer than others, because its speed does not come out
    /// even.
    pub padded: bool,
    /// Whether a checksum follows.
    pub has_checksum: bool,
    /// Whether there is one channel. The others have two, which may have nothing to do with
    /// each other.
    pub mono: bool,
    /// The band from which on both channels have the same values, only not equally loud.
    pub bound: usize,
}

impl Header {
    pub fn read(bits: &mut impl Source) -> Result<Self, Error> {
        // The standard has a twelfth bit that is always set. Without it, the rates are half of
        // those of ISO/IEC 13818-3. That is not in any standard, and known as MPEG-2.5.
        bits.valid(11, |sync| sync == 0x7ff)?;
        let version = bits.valid(2, |code| code != 1)?;
        let layer = bits.valid(2, |code| code != 0)?;
        if layer == 1 {
            return Err(Error::Unsupported);
        }
        let (simple, lower) = (layer == 3, version != 3);
        let has_checksum = !bits.flag()?;
        let code = bits.valid(4, |code| code < 15)? as usize;
        let speeds = &SPEEDS[usize::from(!simple) + 2 * usize::from(lower)];
        let speed = code.checked_sub(1).map(|code| speeds[code]);
        let rate = RATES[bits.valid(2, |code| code < 3)? as usize];
        let padded = bits.flag()?;
        bits.skip(1)?;
        let mode = bits.take(2)?;
        let bound = 4 * (bits.take(2)? as usize + 1);
        bits.skip(2)?;
        // How the sound was changed for a recording, which no player turns back.
        let fair = !bits.is_strict();
        bits.valid(2, |code| fair || code != 2)?;
        let mono = mode == 3;
        if bits.is_strict() && !simple && !lower && !is_allowed(speed, mono) {
            return Err(Error::Damaged);
        }
        Ok(Self {
            simple,
            lower,
            rate: match version {
                3 => rate,
                2 => rate / 2,
                _ => rate / 4,
            },
            speed,
            padded,
            has_checksum,
            mono,
            bound: if mode == 1 { bound } else { BANDS },
        })
    }

    pub fn channels(&self) -> usize {
        if self.mono { 1 } else { 2 }
    }

    /// How many samples each channel has.
    pub fn samples(&self) -> usize {
        if self.simple { 384 } else { 1152 }
    }

    /// How many bytes the frame has: clause 2.4.3.1. None if it does not say.
    pub fn size(&self) -> Option<usize> {
        // Layer I counts in fours.
        let unit = if self.simple { 4 } else { 1 };
        let whole = self.samples() / 8 / unit * 1000 * self.speed? / self.rate as usize;
        Some(unit * (whole + usize::from(self.padded)))
    }

    /// Whether both can belong to one stream.
    pub fn is_like(&self, other: &Self) -> bool {
        let kind = |header: &Self| (header.simple, header.rate, header.speed.is_none());
        kind(self) == kind(other)
    }
}

/// Which speeds of layer II are for one channel only, and which are for two: a table in
/// clause 2.4.2.3. Others can be read just as well.
fn is_allowed(speed: Option<usize>, mono: bool) -> bool {
    match speed {
        Some(32 | 48 | 56 | 80) => mono,
        Some(224..) => !mono,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::Bits;

    fn header(bytes: [u8; 4]) -> Header {
        Header::read(&mut Bits::new(&bytes)).unwrap()
    }

    #[test]
    fn a_frame_is_as_long_as_its_speed_and_rate_say() {
        for (bytes, rate, samples, size) in [
            // Layer II with 192, 128 and 384 kbit/s.
            ([0xff, 0xfd, 0xa4, 0x00], 48_000, 1152, 576),
            ([0xff, 0xfd, 0x80, 0x00], 44_100, 1152, 417),
            ([0xff, 0xfd, 0x82, 0x00], 44_100, 1152, 418),
            ([0xff, 0xfd, 0xe8, 0x00], 32_000, 1152, 1728),
            // Layer I with 128 and 448 kbit/s. It fills up with four bytes.
            ([0xff, 0xff, 0x40, 0x00], 44_100, 384, 136),
            ([0xff, 0xff, 0x42, 0x00], 44_100, 384, 140),
            ([0xff, 0xff, 0xe8, 0x00], 32_000, 384, 672),
            // Both at half of the rates, with 64 and 144 kbit/s.
            ([0xff, 0xf5, 0x80, 0x00], 22_050, 1152, 417),
            ([0xff, 0xf7, 0x94, 0x00], 24_000, 384, 288),
            // And at a quarter, with 8 kbit/s.
            ([0xff, 0xe5, 0x18, 0x00], 8000, 1152, 144),
        ] {
            let header = header(bytes);
            let found = (header.rate, header.samples(), header.size());
            assert_eq!(found, (rate, samples, Some(size)), "{bytes:x?}");
        }
        assert_eq!(header([0xff, 0xfd, 0x04, 0x00]).size(), None);
    }

    /// The sums are those of the printed lists.
    #[test]
    fn no_speed_has_a_wrong_digit() {
        for (speeds, sum) in SPEEDS.iter().zip([3360, 2152, 1768, 1008]) {
            assert!(speeds.is_sorted(), "{speeds:?}");
            assert_eq!(speeds.iter().sum::<usize>(), sum, "{speeds:?}");
        }
    }

    #[test]
    fn what_nobody_should_write_is_read_if_its_meaning_is_clear() {
        // Two channels with 32 kbit/s, one channel with 384 kbit/s, and an unknown emphasis.
        for (bytes, speed, mono) in [
            ([0xff, 0xfd, 0x14, 0x00], 32, false),
            ([0xff, 0xfd, 0xe4, 0xc0], 384, true),
            ([0xff, 0xfd, 0xa4, 0x02], 192, false),
        ] {
            let header = header(bytes);
            assert_eq!((header.speed, header.mono), (Some(speed), mono));
        }
    }

    #[test]
    fn only_joint_stereo_has_a_bound() {
        let bound = |mode| header([0xff, 0xfd, 0xa4, mode]).bound;
        assert_eq!([0x40, 0x50, 0x60, 0x70].map(bound), [4, 8, 12, 16]);
        assert_eq!([0x00, 0x30, 0x80, 0xb0, 0xc0, 0xf0].map(bound), [32; 6]);
        let mono = |mode| header([0xff, 0xfd, 0xa4, mode]).mono;
        assert_eq!(
            [0x00, 0x40, 0x80, 0xc0].map(mono),
            [false, false, false, true]
        );
    }
}
