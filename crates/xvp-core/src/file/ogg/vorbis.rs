//! The part of a Vorbis setup header that tells how long a packet lasts.
//!
//! A packet has one of two block sizes, and only names a mode that stands for one of them.
//! The modes are the last thing in the header, behind lists of any length. So all of them
//! have to be read to get there.

/// How the packets of a stream are divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocks {
    /// The size of a short block and of a long one, in samples.
    pub sizes: [u32; 2],
    /// A bit for each mode with long blocks.
    long: u64,
    /// The highest number of a mode.
    last: u32,
}

impl Blocks {
    /// The three headers as Matroska stores them. The first two lengths use Xiph lacing.
    pub fn from_config(config: &[u8]) -> Option<Self> {
        let mut bytes = config.strip_prefix(&[2])?;
        let mut lengths = [0usize; 2];
        for length in &mut lengths {
            loop {
                let (byte, rest) = bytes.split_first()?;
                bytes = rest;
                *length = length.checked_add(usize::from(*byte))?;
                if *byte < 255 {
                    break;
                }
            }
        }
        let (head, rest) = bytes.split_at_checked(lengths[0])?;
        let (comment, setup) = rest.split_at_checked(lengths[1])?;
        head.strip_prefix(b"\x01vorbis")?;
        comment.strip_prefix(b"\x03vorbis")?;
        Self::read(head, setup)
    }

    /// The first packet primes the decoder as if a short block came before it.
    pub fn frames(&self, packet: &[u8], previous: &mut Option<u32>) -> Option<u32> {
        let block = self.size(packet)?;
        let before = previous.replace(block).unwrap_or(self.sizes[0]);
        Some((before + block) / 4)
    }

    /// Read the identification header and the setup header. None if they make no sense.
    pub fn read(head: &[u8], setup: &[u8]) -> Option<Self> {
        let channels = (*head.get(11)?).into();
        let sizes = *head.get(28)?;
        let sizes = [sizes & 15, sizes >> 4].map(|power| 1 << power);
        if !(64..=sizes[1]).contains(&sizes[0]) || sizes[1] > 8192 {
            return None;
        }
        let mut bits = Bits {
            data: setup.strip_prefix(b"\x05vorbis")?,
            at: 0,
        };
        for _ in 0..=bits.take(8)? {
            book(&mut bits)?;
        }
        for _ in 0..=bits.take(6)? {
            bits.zeros(16)?;
        }
        for _ in 0..=bits.take(6)? {
            floor(&mut bits)?;
        }
        for _ in 0..=bits.take(6)? {
            residue(&mut bits)?;
        }
        for _ in 0..=bits.take(6)? {
            mapping(&mut bits, channels)?;
        }
        let last = bits.take(6)?;
        let mut long = 0;
        for mode in 0..=last {
            long |= u64::from(bits.take(1)?) << mode;
            // The only window and the only transform that there are.
            bits.zeros(32)?;
            bits.take(8)?;
        }
        // Without the last bit, something was read wrong.
        (bits.take(1)? == 1).then_some(Self { sizes, long, last })
    }

    /// The size of the block in a packet. None if it holds no sound.
    pub fn size(&self, packet: &[u8]) -> Option<u32> {
        let first = u32::from(*packet.first()?);
        let mode = first >> 1 & ((1 << width(self.last)) - 1);
        if first & 1 != 0 || mode > self.last {
            return None;
        }
        self.sizes.get((self.long >> mode & 1) as usize).copied()
    }
}

/// How many bits it takes to write a number.
fn width(number: u32) -> u32 {
    u32::BITS - number.leading_zeros()
}

fn book(bits: &mut Bits<'_>) -> Option<()> {
    if bits.take(24)? != 0x56_4342 {
        return None;
    }
    let dimensions = bits.take(16)?;
    let entries = bits.take(24)?;
    if bits.take(1)? == 1 {
        // In the order of their lengths, so only the count for each length is there.
        bits.take(5)?;
        let mut left = entries;
        while left > 0 {
            left = left.checked_sub(bits.take(width(left))?)?;
        }
    } else if bits.take(1)? == 1 {
        for _ in 0..entries {
            if bits.take(1)? == 1 {
                bits.take(5)?;
            }
        }
    } else {
        bits.skip(5 * u64::from(entries))?;
    }
    let values = match bits.take(4)? {
        0 => return Some(()),
        1 => roots(entries, dimensions)?.into(),
        2 => u64::from(entries) * u64::from(dimensions),
        _ => return None,
    };
    bits.skip(64)?;
    let size = bits.take(4)? + 1;
    bits.take(1)?;
    bits.skip(values * u64::from(size))
}

/// The largest number that does not exceed `entries` when it is raised to that power.
fn roots(entries: u32, power: u32) -> Option<u32> {
    match power {
        0 => None,
        1 => Some(entries),
        // Not even the square root of what 24 bits can hold takes many steps.
        _ => (0..=4096)
            .take_while(|root: &u32| root.saturating_pow(power) <= entries)
            .last(),
    }
}

fn floor(bits: &mut Bits<'_>) -> Option<()> {
    match bits.take(16)? {
        0 => {
            bits.skip(8 + 16 + 16 + 6 + 8)?;
            let books = bits.take(4)? + 1;
            bits.skip(8 * u64::from(books))
        }
        1 => {
            let count = bits.take(5)?;
            let classes: Option<Vec<_>> = (0..count).map(|_| bits.take(4)).collect();
            let classes = classes?;
            let mut dimensions = Vec::new();
            for _ in 0..classes.iter().max().map_or(0, |last| last + 1) {
                dimensions.push(bits.take(3)? + 1);
                let subclasses = bits.take(2)?;
                if subclasses > 0 {
                    bits.take(8)?;
                }
                bits.skip(8 << subclasses)?;
            }
            bits.take(2)?;
            let range = bits.take(4)?;
            let points = classes
                .iter()
                .filter_map(|&class| dimensions.get(class as usize));
            bits.skip(u64::from(range * points.sum::<u32>()))
        }
        _ => None,
    }
}

fn residue(bits: &mut Bits<'_>) -> Option<()> {
    if bits.take(16)? > 2 {
        return None;
    }
    bits.skip(24 + 24 + 24)?;
    let classes = bits.take(6)? + 1;
    bits.take(8)?;
    let mut books = 0;
    for _ in 0..classes {
        books += bits.take(3)?.count_ones();
        if bits.take(1)? == 1 {
            books += bits.take(5)?.count_ones();
        }
    }
    bits.skip(8 * u64::from(books))
}

fn mapping(bits: &mut Bits<'_>, channels: u32) -> Option<()> {
    bits.zeros(16)?;
    let submaps = if bits.take(1)? == 1 {
        bits.take(4)? + 1
    } else {
        1
    };
    if bits.take(1)? == 1 {
        let steps = bits.take(8)? + 1;
        bits.skip(u64::from(2 * steps * width(channels.checked_sub(1)?)))?;
    }
    bits.zeros(2)?;
    if submaps > 1 {
        bits.skip(4 * u64::from(channels))?;
    }
    bits.skip(u64::from(submaps) * (8 + 8 + 8))
}

/// Reads numbers whose lowest bit comes first.
struct Bits<'a> {
    data: &'a [u8],
    at: u64,
}

impl Bits<'_> {
    /// Up to 32 bits. None if there are fewer.
    fn take(&mut self, count: u32) -> Option<u32> {
        let first = usize::try_from(self.at / 8).ok()?;
        let shift = self.at % 8;
        self.skip(count.into())?;
        let bytes = self.data.get(first..)?.iter().take(5);
        let value = bytes.rev().fold(0, |sum, &byte| sum << 8 | u64::from(byte));
        Some((value >> shift & ((1 << count) - 1)) as u32)
    }

    fn skip(&mut self, count: u64) -> Option<()> {
        let end = self.at.checked_add(count)?;
        (end <= self.data.len() as u64 * 8).then(|| self.at = end)
    }

    /// Bits that have no other value yet.
    fn zeros(&mut self, count: u32) -> Option<()> {
        (self.take(count)? == 0).then_some(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Writes numbers with the lowest bit first.
    #[derive(Default)]
    struct Pen {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl Pen {
        fn put(&mut self, count: usize, value: u64) -> &mut Self {
            for bit in 0..count {
                if self.bits.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let last = self.bytes.last_mut().unwrap();
                *last |= ((value.unbounded_shr(bit as u32) & 1) as u8) << (self.bits % 8);
                self.bits += 1;
            }
            self
        }
    }

    /// An identification header for so many channels, with the powers of both block sizes.
    pub fn head(channels: u8, rate: u32, powers: (u8, u8)) -> Vec<u8> {
        let mut head = b"\x01vorbis\0\0\0\0".to_vec();
        head.push(channels);
        head.extend(rate.to_le_bytes());
        head.extend([0; 12]);
        head.extend([powers.0 | powers.1 << 4, 1]);
        head
    }

    /// A setup header that has one of every kind of list, and these modes. True stands for
    /// a long block.
    pub fn setup(channels: u32, modes: &[bool]) -> Vec<u8> {
        let mut pen = Pen::default();
        pen.put(8, 5 - 1);
        // Plain lengths, and no values.
        pen.put(24, 0x56_4342)
            .put(16, 1)
            .put(24, 9)
            .put(1, 0)
            .put(1, 0);
        pen.put(45, 0).put(4, 0);
        // Lengths only for some, and a value for each step along both dimensions: three.
        pen.put(24, 0x56_4342)
            .put(16, 2)
            .put(24, 15)
            .put(1, 0)
            .put(1, 1);
        for entry in 0..15 {
            pen.put(1, entry & 1)
                .put(if entry & 1 == 1 { 5 } else { 0 }, 3);
        }
        pen.put(4, 1)
            .put(64, 7)
            .put(4, 6 - 1)
            .put(1, 0)
            .put(3 * 6, 0x155);
        // In order of the lengths, and a value for everything.
        pen.put(24, 0x56_4342)
            .put(16, 3)
            .put(24, 8)
            .put(1, 1)
            .put(5, 0);
        pen.put(4, 2)
            .put(3, 6)
            .put(4, 2)
            .put(64, 7)
            .put(4, 0)
            .put(1, 1)
            .put(24, 9);
        // One with a single dimension, and the last one without anything.
        pen.put(24, 0x56_4342)
            .put(16, 1)
            .put(24, 4)
            .put(1, 0)
            .put(1, 0)
            .put(20, 0);
        pen.put(4, 1).put(64, 0).put(4, 3).put(1, 0).put(16, 0xffff);
        pen.put(24, 0x56_4342)
            .put(16, 0)
            .put(24, 0)
            .put(1, 0)
            .put(1, 0)
            .put(4, 0);
        // The transforms, and a floor of each kind.
        pen.put(6, 0).put(16, 0);
        pen.put(6, 1);
        pen.put(16, 0).put(54, 0x1234).put(4, 1).put(16, 0x0102);
        pen.put(16, 1).put(5, 3).put(4, 0).put(4, 1).put(4, 0);
        pen.put(3, 1).put(2, 0).put(8, 1);
        pen.put(3, 2).put(2, 2).put(8, 1).put(32, 0x0102_0304);
        pen.put(2, 1).put(4, 7).put(7 * 7, 0x5555);
        // A residue in which one class has books for both halves.
        pen.put(6, 0).put(16, 2).put(72, 0x99).put(6, 1).put(8, 0);
        pen.put(3, 5).put(1, 0).put(3, 1).put(1, 1).put(5, 17);
        pen.put(5 * 8, 0x77);
        // A mapping with coupled channels, and one with several parts.
        let size = width(channels - 1) as usize;
        pen.put(6, 1)
            .put(16, 0)
            .put(1, 0)
            .put(1, 1)
            .put(8, 1)
            .put(4 * size, 0);
        pen.put(2, 0).put(24, 0);
        pen.put(16, 0).put(1, 1).put(4, 1).put(1, 0).put(2, 0);
        pen.put(4 * channels as usize, 0).put(48, 0);
        pen.put(6, modes.len() as u64 - 1);
        for &long in modes {
            pen.put(1, long.into()).put(32, 0).put(8, 1);
        }
        pen.put(1, 1);
        [&b"\x05vorbis"[..], &pen.bytes].concat()
    }

    #[test]
    fn a_laced_configuration_keeps_the_block_size_across_packets() {
        let first = head(2, 48_000, (8, 11));
        let mut comment = b"\x03vorbis".to_vec();
        comment.resize(510, 0);
        let last = setup(2, &[false, true]);
        let config = [&[2, 30, 255, 255, 0][..], &first, &comment, &last].concat();
        for end in 0..config.len() {
            assert!(Blocks::from_config(&config[..end]).is_none());
        }
        let blocks = Blocks::from_config(&config).unwrap();
        let mut previous = None;
        for (byte, count) in [(0, 128), (2, 576), (2, 1024), (0, 576)] {
            assert_eq!(blocks.frames(&[byte], &mut previous), Some(count));
        }
    }

    #[test]
    fn a_packet_names_a_mode_that_stands_for_a_block_size() {
        let all: Vec<bool> = (0..64).map(|mode| mode % 3 == 1).collect();
        for (count, powers) in [
            (1, (8, 8)),
            (2, (8, 11)),
            (3, (6, 13)),
            (4, (7, 9)),
            (64, (8, 11)),
        ] {
            let modes = &all[..count];
            let blocks = Blocks::read(&head(2, 48_000, powers), &setup(2, modes)).unwrap();
            for (mode, &long) in modes.iter().enumerate() {
                let power = if long { powers.1 } else { powers.0 };
                let size = Some(1 << power);
                assert_eq!(blocks.size(&[(mode << 1) as u8]), size, "{mode} of {count}");
                // What follows the mode is not a part of it.
                let rest = (1 << (1 + width(count as u32 - 1))) as usize;
                if rest < 256 {
                    assert_eq!(blocks.size(&[(mode << 1 | rest) as u8, 9]), size);
                }
            }
        }
    }

    #[test]
    fn a_packet_without_sound_has_no_block() {
        let blocks = Blocks::read(&head(2, 48_000, (8, 11)), &setup(2, &[false, true, true]));
        let blocks = blocks.unwrap();
        // A header, nothing at all, and a mode that there is not.
        assert_eq!(blocks.size(b"\x03vorbis"), None);
        assert_eq!(blocks.size(b""), None);
        assert_eq!(blocks.size(&[3 << 1]), None);
        assert_eq!(blocks.size(&[2 << 1]), Some(2048));
    }

    #[test]
    fn a_setup_that_ends_early_or_makes_no_sense_is_refused() {
        let (head, setup) = (head(6, 44_100, (8, 11)), setup(6, &[false, true]));
        assert!(Blocks::read(&head, &setup).is_some());
        // Bytes at the end may follow, but none may be missing.
        assert!(Blocks::read(&head, &[&setup[..], b"\0\0"].concat()).is_some());
        for size in 0..setup.len() {
            assert!(Blocks::read(&head, &setup[..size]).is_none(), "{size}");
        }
        // The last bit says that the lists end where they should.
        let mut other = setup.clone();
        let last = other.last_mut().unwrap();
        *last ^= 1 << last.ilog2();
        assert!(Blocks::read(&head, &other).is_none());
        for (at, value) in [(28, 0x5b), (28, 0xe8), (28, 0x8b)] {
            let mut head = head.clone();
            head[at] = value;
            assert!(Blocks::read(&head, &setup).is_none(), "{value:x}");
        }
        // Whatever the lists say, reading them ends.
        for at in 0..setup.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut setup = setup.clone();
                setup[at] = value;
                let _ = Blocks::read(&head, &setup);
            }
        }
    }

    #[test]
    fn a_root_is_never_too_large() {
        for (entries, power, root) in [(15, 2, 3), (16, 2, 4), (81, 4, 3), (80, 4, 2), (1, 9, 1)] {
            assert_eq!(roots(entries, power), Some(root));
        }
        assert_eq!(roots(0xff_ffff, 1), Some(0xff_ffff));
        assert_eq!(roots(0xff_ffff, 2), Some(4095));
        assert_eq!((roots(9, 0), roots(0, 2)), (None, Some(0)));
    }
}
