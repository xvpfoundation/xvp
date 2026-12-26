//! What a FLAC file says about its sound, and how a frame of it begins: RFC 9639.

/// The longest head of a frame.
pub const HEAD: usize = 16;

/// The first block of a file: section 8.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// The fewest and the most samples that a frame has. The last one can have fewer.
    pub least: u32,
    pub most: u32,
    pub rate: u32,
    pub channels: u32,
    /// How many bits a sample has.
    pub bits: u32,
    /// How many samples each channel has. Zero if nobody knew when the file was written.
    pub total: u64,
}

impl Info {
    /// The length of the block.
    pub const SIZE: usize = 34;

    /// None if no decoder could do anything with it.
    pub fn read(data: &[u8]) -> Option<Self> {
        let data: &[u8; Self::SIZE] = data.try_into().ok()?;
        // The shortest and the longest frame in bytes are often missing.
        let &[a, b, c, d, _, _, _, _, _, _, ref rest @ ..] = data;
        // 20 bits for the rate, 3, 5, and then 36 for the total.
        let bits = u64::from_be_bytes(*rest.first_chunk()?);
        let info = Self {
            least: u16::from_be_bytes([a, b]).into(),
            most: u16::from_be_bytes([c, d]).into(),
            rate: (bits >> 44) as u32,
            channels: (bits >> 41) as u32 % 8 + 1,
            bits: (bits >> 36) as u32 % 32 + 1,
            total: bits & 0xf_ffff_ffff,
        };
        (info.rate > 0 && info.bits >= 4 && info.most > 0).then_some(info)
    }

    /// More bytes than a frame has with so many samples of each channel, even if its
    /// encoder did not see that packing them was of no use.
    pub fn longest(&self, samples: u32) -> u64 {
        let channel = u64::from(samples) * u64::from(self.bits + 8) / 8 + 64;
        u64::from(self.channels) * channel + 64
    }
}

/// How a frame begins: section 9.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// Whether frames can have different lengths. Then the number is that of a sample, and
    /// else that of a frame.
    pub variable: bool,
    pub number: u64,
    /// How many samples each channel has.
    pub samples: u32,
}

impl Head {
    /// None if no frame of this file can begin like this. The data has to hold a whole
    /// head, unless the file ends before.
    pub fn read(data: &[u8], info: &Info) -> Option<Self> {
        let &[0xff, sync @ 0xf8..=0xf9, sizes, kinds, ref rest @ ..] = data else {
            return None;
        };
        let variable = sync & 1 == 1;
        let (number, mut rest) = number(rest, variable)?;
        // The least usual lengths and rates follow the number.
        let mut field = |count: usize| {
            let (field, more) = rest.split_at_checked(count)?;
            rest = more;
            let join = |sum: u32, byte: &u8| sum << 8 | u32::from(*byte);
            Some(field.iter().fold(0, join))
        };
        let samples = match sizes >> 4 {
            0 => return None,
            1 => 192,
            code @ 2..=5 => 144 << code,
            6 => field(1)? + 1,
            7 => field(2)? + 1,
            code => 1 << code,
        };
        let rate = match sizes & 15 {
            0 => info.rate,
            code @ 1..=11 => {
                const RATES: [u32; 11] = [
                    88_200, 176_400, 192_000, 8_000, 16_000, 22_050, 24_000, 32_000, 44_100,
                    48_000, 96_000,
                ];
                *RATES.get(usize::from(code) - 1)?
            }
            12 => field(1)? * 1000,
            13 => field(2)?,
            14 => field(2)? * 10,
            _ => return None,
        };
        let channels = match kinds >> 4 {
            // The last three are ways to pack a pair.
            code @ 0..=7 => u32::from(code) + 1,
            8..=10 => 2,
            _ => return None,
        };
        let bits = match kinds >> 1 & 7 {
            0 => info.bits,
            1 => 8,
            2 => 12,
            4 => 16,
            5 => 20,
            6 => 24,
            7 => 32,
            _ => return None,
        };
        let sum = field(1)?;
        let head = data.get(..data.len() - rest.len() - 1)?;
        // The lowest bit is always zero.
        let good = kinds & 1 == 0
            && (rate, channels, bits) == (info.rate, info.channels, info.bits)
            && samples <= info.most
            && u32::from(short(head)) == sum;
        good.then_some(Self {
            variable,
            number,
            samples,
        })
    }

    /// Whether this frame can come at some time after the other one.
    pub fn is_after(&self, other: &Self) -> bool {
        let step = if other.variable { other.samples } else { 1 };
        self.variable == other.variable && self.number >= other.number + u64::from(step)
    }
}

/// The number in a head, and what follows it. It is written like a letter in UTF-8: the
/// first byte says how many others there are, and each one adds six bits.
fn number(data: &[u8], variable: bool) -> Option<(u64, &[u8])> {
    let (&first, rest) = data.split_first()?;
    let count = first.leading_ones() as usize;
    // Frames have shorter numbers than samples.
    if count == 1 || count > if variable { 7 } else { 6 } {
        return None;
    }
    let (more, rest) = rest.split_at_checked(count.saturating_sub(1))?;
    let start = u64::from(first & (0x7f >> count));
    let number = more.iter().try_fold(start, |sum, byte| {
        (byte >> 6 == 2).then(|| sum << 6 | u64::from(byte & 63))
    });
    Some((number?, rest))
}

/// The checksum of a head.
fn short(data: &[u8]) -> u8 {
    const TABLE: [u8; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let mut sum = at as u8;
            let mut bit = 0;
            while bit < 8 {
                sum = sum << 1 ^ if sum & 0x80 == 0 { 0 } else { 0x07 };
                bit += 1;
            }
            table[at] = sum;
            at += 1;
        }
        table
    };
    let add = |sum: u8, byte: &u8| TABLE[usize::from(sum ^ byte)];
    data.iter().fold(0, add)
}

/// Go on with the checksum of a frame. A frame ends with its own one, and with that it
/// comes to zero.
pub fn long(sum: u16, data: &[u8]) -> u16 {
    const TABLE: [u16; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let mut sum = (at as u16) << 8;
            let mut bit = 0;
            while bit < 8 {
                sum = sum << 1 ^ if sum & 0x8000 == 0 { 0 } else { 0x8005 };
                bit += 1;
            }
            table[at] = sum;
            at += 1;
        }
        table
    };
    let add = |sum: u16, byte: &u8| {
        let [high, low] = sum.to_be_bytes();
        u16::from(low) << 8 ^ TABLE[usize::from(high ^ byte)]
    };
    data.iter().fold(sum, add)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const INFO: Info = Info {
        least: 4096,
        most: 4096,
        rate: 44_100,
        channels: 2,
        bits: 16,
        total: 0,
    };

    /// A number in the way of a head.
    pub fn spell(number: u64) -> Vec<u8> {
        if number < 0x80 {
            return vec![number as u8];
        }
        let count = (1..7).find(|count| number >> (6 * count + 6 - count) == 0);
        let count = count.expect("a number of at most 36 bits");
        let low = (0..count)
            .rev()
            .map(|at| 0x80 | (number >> (6 * at)) as u8 & 63);
        let first = (0xff00_u16 >> (count + 1)) as u8 | (number >> (6 * count)) as u8;
        std::iter::once(first).chain(low).collect()
    }

    /// A head for the sound of `info`, with the length and the rate behind the number.
    pub fn head(info: &Info, variable: bool, number: u64, samples: u32) -> Vec<u8> {
        let kinds = (info.channels as u8 - 1) << 4;
        let mut head = vec![0xff, 0xf8 | u8::from(variable), 0x70, kinds];
        head.extend(spell(number));
        head.extend((samples as u16).wrapping_sub(1).to_be_bytes());
        head.push(short(&head));
        head
    }

    // The same bytes with a right checksum at the end.
    fn sealed(data: &[u8]) -> Vec<u8> {
        [data, &[short(data)]].concat()
    }

    fn read(data: &[u8]) -> Option<Head> {
        Head::read(&sealed(data), &INFO)
    }

    #[test]
    fn the_first_block_describes_the_sound() {
        // As FFmpeg writes it for a second of stereo.
        let mut data = b"\x10\0\x10\0\0\x02\x4c\0\x31\x8b\x0a\xc4\x42\xf0\0\0\xac\x44".to_vec();
        data.resize(34, 7);
        let info = Info {
            total: 44_100,
            ..INFO
        };
        assert_eq!(Info::read(&data), Some(info));
        for (at, value, expected) in [
            (13, 0xff, (0xf_0000_ac44, 16)),
            (12, 0x43, (44_100, 32)),
            (12, 0x40, (44_100, 16)),
        ] {
            let mut data = data.clone();
            data[at] = value;
            let info = Info::read(&data).unwrap();
            assert_eq!((info.total, info.bits), expected, "{at}");
        }
        // Too short, too long, without a rate, without a length, and with too few bits.
        assert_eq!(Info::read(&data[..33]), None);
        assert_eq!(Info::read(&[&data[..], &[0]].concat()), None);
        for (at, zeros) in [(10, 3), (2, 2), (12, 2)] {
            let mut data = data.clone();
            data[at..at + zeros].fill(0);
            assert_eq!(Info::read(&data), None, "{at}");
        }
    }

    #[test]
    fn a_head_has_the_length_and_the_number_of_its_frame() {
        let head = |variable, number, samples| {
            Some(Head {
                variable,
                number,
                samples,
            })
        };
        // One of FFmpeg, with its own checksum.
        let own = b"\xff\xf8\xc9\xa8\x00\x8d\x4e\x00\x00\x00\x7b\x00\xf6\x01\x71\x01";
        assert_eq!(Head::read(own, &INFO), head(false, 0, 4096));
        assert_eq!(read(b"\xff\xf8\xc9\x18\x00"), head(false, 0, 4096));
        assert_eq!(read(b"\xff\xf8\x19\xa8\x7f"), head(false, 127, 192));
        assert_eq!(read(b"\xff\xf8\x39\xa8\xc2\x80"), head(false, 128, 1152));
        assert_eq!(read(b"\xff\xf9\x69\xa8\x05\x0f"), head(true, 5, 16));
        assert_eq!(read(b"\xff\xf9\x79\xa8\x05\x01\x00"), head(true, 5, 257));
        // The rate in other words: nothing, 16 bits, and tens of 16 bits.
        assert_eq!(read(b"\xff\xf8\xc0\x10\x00"), head(false, 0, 4096));
        assert_eq!(read(b"\xff\xf8\xcd\x10\x00\xac\x44"), head(false, 0, 4096));
        assert_eq!(read(b"\xff\xf8\xce\x10\x00\x11\x3a"), head(false, 0, 4096));
        let info = Info {
            rate: 48_000,
            ..INFO
        };
        let data = sealed(b"\xff\xf8\xcc\x10\x00\x30");
        assert_eq!(Head::read(&data, &info), head(false, 0, 4096));
    }

    #[test]
    fn a_head_that_does_not_fit_is_none() {
        for bad in [
            // No sync, a bit that is always zero, and no length.
            &b"\xff\xfa\xc9\x18\x00"[..],
            b"\xff\xf8\xc9\x19\x00",
            b"\xff\xf8\x09\x18\x00",
            // Another rate, other channels, other bits, and more samples than any frame has.
            b"\xff\xf8\xca\x18\x00",
            b"\xff\xf8\xcf\x18\x00",
            b"\xff\xf8\xc9\x08\x00",
            b"\xff\xf8\xc9\xb8\x00",
            b"\xff\xf8\xc9\x1c\x00",
            b"\xff\xf8\xc9\x16\x00",
            b"\xff\xf8\xd9\x18\x00",
            // A number that goes on where none begins, and one that ends too early.
            b"\xff\xf8\xc9\x18\x80",
            b"\xff\xf8\xc9\x18\xff",
            b"\xff\xf8\xc9\x18\xc2\x40",
            // Only samples have such long numbers.
            b"\xff\xf8\xc9\x18\xfe\x80\x80\x80\x80\x80\x80",
        ] {
            assert_eq!(read(bad), None, "{bad:x?}");
        }
        assert!(read(b"\xff\xf9\xc9\x18\xfe\x80\x80\x80\x80\x80\x80").is_some());
        // Every end of the data, and every wrong bit.
        let good = sealed(b"\xff\xf9\x7d\x18\xfe\x80\x80\x80\x80\x80\x80\x01\x00\xac\x44");
        assert_eq!(good.len(), HEAD);
        assert!(Head::read(&good, &INFO).is_some());
        for at in 0..HEAD {
            assert_eq!(Head::read(&good[..at], &INFO), None);
            for bit in 0..8 {
                let mut bad = good.clone();
                bad[at] ^= 1 << bit;
                assert_eq!(Head::read(&bad, &INFO), None, "{at} {bit}");
            }
        }
    }

    #[test]
    fn a_number_has_up_to_36_bits() {
        for (number, size) in [
            (0, 1),
            (0x7f, 1),
            (0x80, 2),
            (0x7ff, 2),
            (0x800, 3),
            (0xffff, 3),
            (0x1_0000, 4),
            (0x1f_ffff, 4),
            (0x20_0000, 5),
            (0x400_0000, 6),
            (0x7fff_ffff, 6),
            (0x8000_0000, 7),
            (0xf_ffff_ffff, 7),
        ] {
            let data = spell(number);
            assert_eq!(data.len(), size, "{number:x}");
            assert_eq!(super::number(&data, true), Some((number, &[][..])));
            let head = head(&INFO, true, number, 4096);
            assert_eq!(Head::read(&head, &INFO).unwrap().number, number);
        }
    }

    #[test]
    fn numbers_tell_which_frame_can_follow() {
        let head = |variable, number| Head {
            variable,
            number,
            samples: 100,
        };
        let frame = head(false, 5);
        assert!(head(false, 6).is_after(&frame) && head(false, 7).is_after(&frame));
        assert!(!head(false, 5).is_after(&frame) && !head(true, 105).is_after(&frame));
        let sample = head(true, 500);
        assert!(head(true, 600).is_after(&sample) && head(true, 700).is_after(&sample));
        assert!(!head(true, 501).is_after(&sample) && !head(false, 600).is_after(&sample));
    }

    #[test]
    fn a_frame_and_its_checksum_come_to_zero() {
        // The values that everybody checks such code with.
        assert_eq!(short(b"123456789"), 0xf4);
        assert_eq!(long(0, b"123456789"), 0xfee8);
        assert_eq!(long(long(0, b"1234"), b"56789\xfe\xe8"), 0);
    }
}
