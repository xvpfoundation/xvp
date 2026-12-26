//! What a stream says about its sound, and how a frame of it begins.

use super::codes::Codes;
use crate::Error;

/// The first block of a stream: section 8.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Info {
    /// The fewest and the most samples that a frame has. The last one can have fewer.
    pub least: u32,
    pub most: u32,
    pub rate: u32,
    pub channels: u32,
    /// How many bits a sample has.
    pub depth: u32,
}

impl Info {
    /// The longest frame that a head can describe.
    pub const MOST: u32 = 65_535;

    /// Read it with whatever a container leaves in front of it. No block starts with the
    /// same bytes, as its longest frame would be shorter than the shortest one.
    pub fn read(config: &[u8]) -> Option<Self> {
        let block = match config {
            // A file, and the head of the block.
            [b'f', b'L', b'a', b'C', _, 0, 0, 34, block @ ..]
            // The version of a box in MP4, and the head of the block.
            | [0, 0, 0, 0, 0 | 0x80, 0, 0, 34, block @ ..]
            | [0 | 0x80, 0, 0, 34, block @ ..]
            | block => block,
        };
        // The shortest and the longest frame in bytes say nothing that is needed. The
        // number of samples and a checksum of them all follow.
        let &[a, b, c, d, _, _, _, _, _, _, ref rest @ ..] = block.first_chunk::<34>()?;
        let bits = u32::from_be_bytes(*rest.first_chunk()?);
        let info = Self {
            least: u16::from_be_bytes([a, b]).into(),
            most: match u16::from_be_bytes([c, d]) {
                0 => Self::MOST,
                most => most.into(),
            },
            rate: bits >> 12,
            channels: (bits >> 9 & 7) + 1,
            depth: (bits >> 4 & 31) + 1,
        };
        (info.depth >= 4).then_some(info)
    }
}

/// How the channels of a pair are packed: section 4.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pair {
    /// Each for itself.
    Apart,
    /// The left one, and how it differs from the right one.
    LeftSide,
    /// How the left one differs from the right one, and that one.
    SideRight,
    /// Their average, and their difference.
    MidSide,
}

impl Pair {
    /// Turn what was packed into the left and the right channel. Of a difference with 33
    /// bits, the second channel has the lowest 32, and the others are in `wide`.
    pub fn join(self, first: &mut [i32], second: &mut [i32], wide: Option<&[i64]>) {
        let pairs = first.iter_mut().zip(second);
        match self {
            Self::Apart => {}
            Self::LeftSide => pairs.for_each(|(a, b)| *b = a.wrapping_sub(*b)),
            Self::SideRight => pairs.for_each(|(a, b)| *a = a.wrapping_add(*b)),
            // The average has lost its last bit. The difference has the same one.
            Self::MidSide => {
                let join = |a: &mut i32, b: &mut i32, half: i32| {
                    let right = a.wrapping_sub(half);
                    *a = right.wrapping_add(*b);
                    *b = right;
                };
                match wide {
                    None => pairs.for_each(|(a, b)| join(a, b, *b >> 1)),
                    Some(wide) => {
                        let all = pairs.zip(wide);
                        all.for_each(|((a, b), wide)| join(a, b, (wide >> 1) as i32));
                    }
                }
            }
        }
    }
}

/// How a frame begins: section 9.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Header {
    /// Whether frames can have different lengths.
    pub variable: bool,
    /// How many samples each channel has.
    pub samples: u32,
    pub rate: u32,
    pub channels: u32,
    pub pair: Pair,
    pub depth: u32,
}

const RATES: [u32; 11] = [
    88_200, 176_400, 192_000, 8_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 96_000,
];

impl Header {
    /// Read everything in front of the checksum. A frame can differ from the start of the
    /// stream, and then the frame is right.
    pub fn read(bits: &mut impl Codes, info: &Info) -> Result<Self, Error> {
        let strict = bits.is_strict();
        let long = |samples: u32| samples <= info.most && (!strict || samples >= info.least);
        let rated = |rate: u32| rate > 0 && (!strict || rate == info.rate);
        bits.valid(15, |sync| sync == 0x7ffc)?;
        let variable = bits.flag()?;
        let samples = bits.valid(4, |code| code != 0)?;
        let rate = bits.valid(4, |code| code != 15)?;
        let (channels, pair) = match bits.valid(4, |code| code < 11)? {
            8 => (2, Pair::LeftSide),
            9 => (2, Pair::SideRight),
            10 => (2, Pair::MidSide),
            code => (code + 1, Pair::Apart),
        };
        let depth = match bits.valid(3, |code| code != 3)? {
            0 => info.depth,
            code => [8, 12, 0, 16, 20, 24, 32][code as usize - 1],
        };
        // Reserved, for whatever may come.
        bits.valid(1, |bit| bit == 0)?;
        bits.number(variable)?;
        // The least usual lengths and rates follow the number.
        let samples = match samples {
            1 => 192,
            2..=5 => 144 << samples,
            6 => bits.valid(8, |less| long(less + 1))? + 1,
            7 => bits.valid(16, |less| long(less + 1))? + 1,
            _ => 1 << samples,
        };
        let rate = match rate {
            0 => info.rate,
            1..=11 => RATES[rate as usize - 1],
            12 => 1000 * bits.valid(8, |rate| rated(1000 * rate))?,
            13 => bits.valid(16, rated)?,
            _ => 10 * bits.valid(16, |rate| rated(10 * rate))?,
        };
        let same = (channels, depth) == (info.channels, info.depth);
        if !long(samples) || !rated(rate) || strict && !same {
            return Err(Error::Damaged);
        }
        Ok(Self {
            variable,
            samples,
            rate,
            channels,
            pair,
            depth,
        })
    }

    /// How many bits the samples of a channel have. A difference needs one more.
    pub fn depth_of(&self, channel: usize) -> u32 {
        let differs = match self.pair {
            Pair::Apart => false,
            Pair::SideRight => channel == 0,
            Pair::LeftSide | Pair::MidSide => channel == 1,
        };
        self.depth + u32::from(differs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::Bits;

    const INFO: Info = Info {
        least: 16,
        most: 65_535,
        rate: 44_100,
        channels: 2,
        depth: 16,
    };

    #[test]
    fn the_start_of_a_stream_is_found_behind_whatever_a_container_adds() {
        // As FFmpeg writes it for a second of stereo.
        let mut block = b"\x10\0\x10\0\0\x02\x4c\0\x31\x8b\x0a\xc4\x42\xf0\0\0\xac\x44".to_vec();
        block.resize(34, 7);
        let info = Info {
            least: 4096,
            most: 4096,
            ..INFO
        };
        for front in [
            &b""[..],
            b"\0\0\0\x22",
            b"\x80\0\0\x22",
            b"fLaC\0\0\0\x22",
            b"fLaC\x80\0\0\x22",
            b"\0\0\0\0\x80\0\0\x22",
            b"\0\0\0\0\0\0\0\x22",
        ] {
            for behind in [&b""[..], b"\x84\0\0\x04more"] {
                let config = [front, &block, behind].concat();
                assert_eq!(Info::read(&config), Some(info), "{front:?}");
            }
            assert_eq!(Info::read(&[front, &block[..33]].concat()), None);
        }
        assert_eq!(Info::read(b""), None);
    }

    #[test]
    fn the_start_of_a_stream_can_leave_out_the_longest_frame() {
        let mut block = [0; 34];
        // 8 channels of 32 bits at the highest rate that fits.
        block[10..14].copy_from_slice(&[0xff, 0xff, 0xff, 0xf0]);
        let info = Info {
            least: 0,
            most: 65_535,
            rate: 0xf_ffff,
            channels: 8,
            depth: 32,
        };
        assert_eq!(Info::read(&block), Some(info));
        // Four bits are the fewest.
        block[12..14].copy_from_slice(&[0xf0, 0x30]);
        assert_eq!(Info::read(&block).map(|info| info.depth), Some(4));
        block[12..14].copy_from_slice(&[0xf0, 0x20]);
        assert_eq!(Info::read(&block), None);
    }

    fn read(data: &[u8]) -> Result<Header, Error> {
        Header::read(&mut Bits::new(data), &INFO)
    }

    #[test]
    fn a_head_has_a_length_or_a_code_for_it() {
        let samples = |data: &[u8]| read(data).map(|header| header.samples);
        let codes = [
            192, 576, 1152, 2304, 4608, 0, 0, 256, 512, 1024, 2048, 4096, 8192, 16_384, 32_768,
        ];
        for (code, expected) in (1..).zip(codes) {
            if expected > 0 {
                assert_eq!(samples(&[0xff, 0xf8, code << 4, 0, 0]), Ok(expected));
            }
        }
        assert_eq!(samples(&[0xff, 0xf8, 0x60, 0, 0, 0]), Ok(1));
        assert_eq!(samples(&[0xff, 0xf8, 0x60, 0, 0, 255]), Ok(256));
        assert_eq!(samples(&[0xff, 0xf8, 0x70, 0, 0, 1, 2]), Ok(259));
        assert_eq!(samples(&[0xff, 0xf8, 0x70, 0, 0, 0xff, 0xfe]), Ok(65_535));
        // One more than a head may say, and a reserved code.
        assert_eq!(
            samples(&[0xff, 0xf8, 0x70, 0, 0, 0xff, 0xff]),
            Err(Error::Damaged)
        );
        assert_eq!(samples(&[0xff, 0xf8, 0, 0, 0]), Err(Error::Damaged));
        // More than the start of the stream promised.
        let data = &[0xff, 0xf8, 0xc0, 0, 0];
        for (most, is_fine) in [(4096, true), (4095, false)] {
            let info = Info { most, ..INFO };
            assert_eq!(Header::read(&mut Bits::new(data), &info).is_ok(), is_fine);
        }
    }

    #[test]
    fn a_head_has_a_rate_or_takes_that_of_the_stream() {
        let rate = |data: &[u8]| read(data).map(|header| header.rate);
        let codes = [
            44_100, 88_200, 176_400, 192_000, 8_000, 16_000, 22_050, 24_000, 32_000, 44_100,
            48_000, 96_000,
        ];
        for (code, expected) in (0..).zip(codes) {
            assert_eq!(rate(&[0xff, 0xf8, 0x10 | code, 0, 0]), Ok(expected));
        }
        assert_eq!(rate(&[0xff, 0xf8, 0x1c, 0, 0, 255]), Ok(255_000));
        assert_eq!(rate(&[0xff, 0xf8, 0x1d, 0, 0, 0x2b, 0x11]), Ok(11_025));
        assert_eq!(rate(&[0xff, 0xf8, 0x1e, 0, 0, 0xff, 0xff]), Ok(655_350));
        // Nobody can play a stream without a rate.
        for data in [
            &[0xff, 0xf8, 0x1c, 0, 0, 0][..],
            &[0xff, 0xf8, 0x1d, 0, 0, 0, 0],
            &[0xff, 0xf8, 0x1e, 0, 0, 0, 0],
            &[0xff, 0xf8, 0x1f, 0, 0, 1, 1],
        ] {
            assert_eq!(rate(data), Err(Error::Damaged));
        }
        let silent = Info { rate: 0, ..INFO };
        let mut bits = Bits::new(&[0xff, 0xf8, 0x10, 0, 0]);
        assert_eq!(Header::read(&mut bits, &silent), Err(Error::Damaged));
        let mut bits = Bits::new(&[0xff, 0xf8, 0x19, 0, 0]);
        assert!(Header::read(&mut bits, &silent).is_ok());
    }

    #[test]
    fn a_length_comes_before_a_rate() {
        let header = read(&[0xff, 0xf9, 0x6d, 0, 0, 9, 0x2b, 0x11]).unwrap();
        assert_eq!(
            (header.variable, header.samples, header.rate),
            (true, 10, 11_025)
        );
    }

    #[test]
    fn a_head_says_how_channels_are_packed() {
        let kinds = |kinds: u8| read(&[0xff, 0xf8, 0x10, kinds, 0]);
        for channels in 1..=8 {
            let header = kinds((channels as u8 - 1) << 4).unwrap();
            assert_eq!((header.channels, header.pair), (channels, Pair::Apart));
            assert_eq!([0, 1].map(|channel| header.depth_of(channel)), [16; 2]);
        }
        for (code, pair, depths) in [
            (8, Pair::LeftSide, [16, 17]),
            (9, Pair::SideRight, [17, 16]),
            (10, Pair::MidSide, [16, 17]),
        ] {
            let header = kinds(code << 4).unwrap();
            assert_eq!((header.channels, header.pair), (2, pair));
            assert_eq!([0, 1].map(|channel| header.depth_of(channel)), depths);
        }
        for code in 11..16 {
            assert_eq!(kinds(code << 4), Err(Error::Damaged));
        }
    }

    #[test]
    fn a_head_says_how_many_bits_a_sample_has() {
        let depth = |code: u8| read(&[0xff, 0xf8, 0x10, code << 1, 0]).map(|header| header.depth);
        for (code, expected) in [(0, 16), (1, 8), (2, 12), (4, 16), (5, 20), (6, 24), (7, 32)] {
            assert_eq!(depth(code), Ok(expected));
        }
        assert_eq!(depth(3), Err(Error::Damaged));
        // The last bit is reserved.
        assert_eq!(read(&[0xff, 0xf8, 0x10, 1, 0]), Err(Error::Damaged));
    }

    #[test]
    fn nothing_else_begins_like_a_frame() {
        for start in [[0xff, 0xfa], [0xff, 0xf0], [0x7f, 0xf8], [0xfe, 0xf8]] {
            let data = [start[0], start[1], 0x10, 0, 0];
            assert_eq!(read(&data), Err(Error::Damaged), "{start:?}");
        }
        assert_eq!(read(&[0xff, 0xf8, 0x10, 0]), Err(Error::Damaged));
    }
}
