//! The configuration of AC-3 and E-AC-3, read from a frame.
//!
//! MP4 stores it in a box, and other formats leave it out. The system wants the box: it
//! tells the speakers, and for E-AC-3 also whether there are objects for Dolby Atmos.

use super::bits::{Bits, Writer};

/// What the box `dac3` says, from a frame of AC-3.
pub fn dac3(frame: &[u8]) -> Option<Vec<u8>> {
    let mut bits = Bits::new(frame);
    if bits.take(16)? != 0x0b77 {
        return None;
    }
    bits.at += 16; // The checksum.
    let rate = bits.take(2)?;
    let size = bits.take(6)?;
    let version = bits.take(5)?;
    if rate == 3 || size > 37 || version > 10 {
        return None;
    }
    let service = bits.take(3)?;
    let mode = bits.take(3)?;
    // Levels for a mix with fewer speakers.
    if mode & 1 == 1 && mode != 1 {
        bits.at += 2;
    }
    if mode & 4 == 4 {
        bits.at += 2;
    }
    if mode == 2 {
        bits.at += 2;
    }
    let bass = bits.take(1)?;
    let mut out = Writer::default();
    for (value, count) in [
        (rate, 2),
        (version, 5),
        (service, 3),
        (mode, 3),
        (bass, 1),
        (size / 2, 5),
        (0, 5),
    ] {
        out.put(value, count);
    }
    Some(out.bytes)
}

/// What a frame of E-AC-3 says about itself.
struct Frame {
    /// In bytes.
    size: usize,
    /// Whether it adds channels to the frame before it.
    dependent: bool,
    /// Tells the programs in a packet apart.
    program: u32,
    /// How many blocks of 256 samples it has.
    blocks: usize,
    rate: u32,
    version: u32,
    service: u32,
    mode: u32,
    bass: u32,
    /// Which channels a dependent frame adds.
    places: u32,
    /// How many objects it has, if it has some.
    objects: Option<u32>,
}

impl Frame {
    fn read(data: &[u8]) -> Option<Self> {
        let mut bits = Bits::new(data);
        if bits.take(16)? != 0x0b77 {
            return None;
        }
        let kind = bits.take(2)?;
        let program = bits.take(3)?;
        let size = 2 * (bits.take(11)? as usize + 1);
        let rate = bits.take(2)?;
        // Half rates always have six.
        let blocks = match (rate, bits.take(2)?) {
            (3, _) => 6,
            (_, code) => [1, 2, 3, 6][code as usize],
        };
        let mode = bits.take(3)?;
        let bass = bits.take(1)?;
        let version = bits.take(5)?;
        if kind == 3 || rate == 3 || !(11..=16).contains(&version) {
            return None;
        }
        let mut frame = Self {
            size,
            dependent: kind == 1,
            program,
            blocks,
            rate,
            version,
            service: 0,
            mode,
            bass,
            places: 0,
            objects: None,
        };
        // Everything before the part for extensions. It only matters for Atmos, so a
        // frame that ends here has none.
        frame.extension(&mut bits, kind);
        Some(frame)
    }

    fn extension(&mut self, bits: &mut Bits<'_>, kind: u32) -> Option<()> {
        let (mode, blocks) = (self.mode, self.blocks);
        // Loudness and compression, twice for two programs.
        for _ in 0..if mode == 0 { 2 } else { 1 } {
            bits.at += 5;
            bits.skip(8)?;
        }
        if self.dependent && bits.flag()? {
            self.places = bits.take(16)?;
        }
        if bits.flag()? {
            self.mix(bits, kind)?;
        }
        if bits.flag()? {
            self.service = bits.take(3)?;
            bits.at += 2;
            if mode == 2 {
                bits.at += 4;
            }
            if mode >= 6 {
                bits.at += 2;
            }
            for _ in 0..if mode == 0 { 2 } else { 1 } {
                bits.skip(8)?;
            }
            // The rate is never one of the halves here.
            bits.at += 1;
        }
        if kind == 0 && blocks != 6 {
            bits.at += 1;
        }
        if kind == 2 && (blocks == 6 || bits.flag()?) {
            bits.at += 6;
        }
        if bits.flag()? {
            let size = bits.take(6)? + 1;
            if size >= 2 && bits.take(8)? & 1 == 1 {
                self.objects = Some(bits.take(8)?);
            }
        }
        Some(())
    }

    // How to mix it with other programs or for fewer speakers.
    fn mix(&self, bits: &mut Bits<'_>, kind: u32) -> Option<()> {
        let (mode, blocks) = (self.mode, self.blocks);
        if mode > 2 {
            bits.at += 2;
        }
        if mode & 1 == 1 && mode > 2 {
            bits.at += 6;
        }
        if mode & 4 == 4 {
            bits.at += 6;
        }
        if self.bass == 1 {
            bits.skip(5)?;
        }
        if kind != 0 {
            return Some(());
        }
        for _ in 0..if mode == 0 { 3 } else { 2 } {
            bits.skip(6)?;
        }
        bits.at += match bits.take(2)? {
            0 => 0,
            1 => 5,
            2 => 12,
            _ => 8 * (bits.take(5)? as usize + 2),
        };
        if mode < 2 {
            for _ in 0..=u32::from(mode == 0) {
                bits.skip(14)?;
            }
        }
        if bits.flag()? {
            if blocks == 1 {
                bits.at += 5;
            } else {
                for _ in 0..blocks {
                    bits.skip(5)?;
                }
            }
        }
        Some(())
    }
}

/// The frames in a packet of E-AC-3.
fn frames(mut packet: &[u8]) -> impl Iterator<Item = Frame> {
    // Six blocks can each have a frame, and one for more channels.
    const MOST: usize = 32;
    let next = move || {
        let frame = Frame::read(packet)?;
        packet = packet.get(frame.size..).unwrap_or_default();
        Some(frame)
    };
    std::iter::from_fn(next).take(MOST)
}

/// How many samples of each channel a packet of E-AC-3 has.
pub fn samples(packet: &[u8]) -> Option<u32> {
    let program = Frame::read(packet)?.program;
    let own = frames(packet).filter(|frame| !frame.dependent && frame.program == program);
    Some(256 * own.map(|frame| frame.blocks as u32).sum::<u32>()).filter(|&count| count > 0)
}

/// What the box `dec3` says, from a packet of E-AC-3. The packet has a frame for the
/// program and one for each set of further channels.
pub fn dec3(packet: &[u8]) -> Option<Vec<u8>> {
    let first = Frame::read(packet).filter(|frame| !frame.dependent)?;
    let size: usize = frames(packet).map(|frame| frame.size).sum();
    let objects = frames(packet).find_map(|frame| frame.objects);
    // The next blocks of the same program have the same channels.
    let sets = frames(packet).skip(1).take_while(|frame| frame.dependent);
    let (further, places) = sets.fold((0, 0), |(count, places), frame| {
        (15.min(count + 1), places | frame.places)
    });
    // Kilobits per second.
    let hertz = [48_000, 44_100, 32_000][first.rate as usize];
    let samples = samples(packet)? as usize;
    let speed = (size * 8 * hertz / samples / 1000).min(0x1fff) as u32;
    let mut out = Writer::default();
    for (value, count) in [
        (speed, 13),
        (0, 3),
        (first.rate, 2),
        (first.version, 5),
        (0, 2),
        (first.service, 3),
        (first.mode, 3),
        (first.bass, 1),
        (0, 3),
        (further, 4),
    ] {
        out.put(value, count);
    }
    if further > 0 {
        out.put(locations(places), 9);
    } else {
        out.put(0, 1);
    }
    if let Some(objects) = objects {
        out.put(1, 8);
        out.put(objects, 8);
    }
    Some(out.bytes)
}

/// The box names pairs of speakers by other bits than the frame does.
fn locations(places: u32) -> u32 {
    // From the pair between left, center and right to the second bass. The box begins
    // with the lowest bit and leaves out the places that the program itself has.
    const ORDER: [u32; 9] = [10, 9, 8, 7, 6, 5, 4, 3, 1];
    let bits = ORDER.iter().enumerate();
    bits.fold(0, |sum, (bit, place)| sum | (places >> place & 1) << bit)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The begin of a frame is enough, since it states its size.
    const SMALL: [u8; 8] = [0x0b, 0x77, 0x96, 0xb9, 0x00, 0x40, 0x2f, 0x84];
    const LARGE: [u8; 8] = [0x0b, 0x77, 0x43, 0xb9, 0x08, 0x40, 0xeb, 0xf8];
    const MONO: [u8; 12] = [0x0b, 0x77, 0, 0x3f, 0x32, 0x87, 0xc0, 0, 0, 7, 0x50, 1];

    /// A frame of E-AC-3 with nothing but its header.
    fn frame(kind: u32, places: Option<u32>, objects: Option<u32>) -> Vec<u8> {
        let mut out = Writer::default();
        for (value, count) in [
            (0x0b77, 16),
            (kind, 2),
            (0, 3),
            (15, 11), // 32 bytes.
            (0, 2),
            (3, 2),
            (7, 3),
            (1, 1),
            (16, 5),
            (31, 5),
            (0, 1),
        ] {
            out.put(value, count);
        }
        if kind == 1 {
            out.put(places.is_some().into(), 1);
            out.put(places.unwrap_or(0), if places.is_some() { 16 } else { 0 });
        }
        out.put(0, 2); // Nothing about mixing, nothing about the program.
        out.put(objects.is_some().into(), 1);
        if let Some(objects) = objects {
            for (value, count) in [(1, 6), (1, 8), (objects, 8)] {
                out.put(value, count);
            }
        }
        out.bytes.resize(32, 0);
        out.bytes
    }

    /// The same with two blocks in place of six.
    fn short(kind: u32, places: Option<u32>) -> Vec<u8> {
        let mut frame = frame(kind, places, None);
        frame[4] = frame[4] & 0xcf | 0x10;
        frame
    }

    #[test]
    fn a_frame_gives_the_box_that_a_muxer_writes() {
        // As FFmpeg has them.
        assert_eq!(dac3(&SMALL), Some(vec![0x10, 0x08, 0]));
        assert_eq!(dac3(&LARGE), Some(vec![0x10, 0x3c, 0x80]));
        assert_eq!(dec3(&MONO), Some(vec![1, 0, 0x20, 2, 0]));
    }

    #[test]
    fn further_channels_and_objects_are_noticed() {
        let program = frame(0, None, None);
        let plain = dec3(&program).unwrap();
        assert_eq!(plain, [0, 0x40, 0x20, 0x0f, 0]);
        // Two in the back of a dependent frame make eight channels.
        let back = frame(1, Some(1 << 9), None);
        let eight = dec3(&[program, back].concat()).unwrap();
        assert_eq!(eight, [0, 0x80, 0x20, 0x0f, 0b10, 0b10]);
        // Three pairs of frames with two blocks each are still one set of channels.
        let pair = [short(0, None), short(1, Some(1 << 9))].concat();
        let pairs = dec3(&pair.repeat(3)).unwrap();
        assert_eq!(pairs, [1, 0x80, 0x20, 0x0f, 0b10, 0b10]);
        assert_eq!(samples(&pair.repeat(3)), Some(1536));
        assert_eq!(samples(&pair), Some(512));
        // Sixteen objects, which also makes the box longer.
        let atmos = dec3(&frame(0, None, Some(16))).unwrap();
        assert_eq!(atmos, [0, 0x40, 0x20, 0x0f, 0, 1, 16]);
    }

    #[test]
    fn damaged_frames_are_refused() {
        for size in 0..7 {
            assert_eq!(dac3(&SMALL[..size]), None);
        }
        for size in 0..6 {
            assert_eq!(dec3(&MONO[..size]), None);
        }
        assert_eq!(dac3(&MONO), None);
        assert_eq!(dec3(&SMALL), None);
        assert_eq!(dec3(&frame(1, None, None)), None);
        // Many frames of the smallest size end somewhere.
        let mut small = MONO;
        small[3] = 0;
        assert!(dec3(&small.repeat(10_000)).is_some());
    }
}
