//! Frames of AC-3 and E-AC-3 (ETSI TS 102 366), with Dolby Atmos in the latter
//! (ETSI TS 103 420).

use super::bits::{Bits, pack};
use super::sound::{About, Frame, Framing, Header};
use super::{Accepts, Codec, Sample};
use std::borrow::Cow;

/// Samples in a block, and blocks in a sample of the track.
const BLOCK: u32 = 256;
const BLOCKS: u32 = 6;

/// The kinds of E-AC-3 streams: one that plays alone, and one with more channels for it.
const DEPENDENT: u32 = 1;

/// The start of a frame, up to its volume.
#[derive(Clone, Copy)]
struct Start {
    enhanced: bool,
    size: usize,
    /// The number of the sample rate, and the rate.
    code: u32,
    rate: u32,
    blocks: u32,
    /// The arrangement of the channels, and whether there is one for the bass.
    mode: u32,
    bass: bool,
    version: u32,
    /// Only in AC-3: what the sound is for, and the number of its speed.
    service: u32,
    speed: u32,
    /// Only in E-AC-3.
    kind: u32,
    stream: u32,
}

const RATES: [u32; 3] = [48_000, 44_100, 32_000];

fn start(data: &[u8]) -> Option<Start> {
    let mut b = Bits::plain(data.get(..8)?);
    if b.take(16)? != 0x0b77 {
        return None;
    }
    let version = u32::from(data[5] >> 3);
    if version <= 8 {
        b.take(16)?; // A checksum.
        let code = b.take(2)?;
        let rate = *RATES.get(code as usize)?;
        let speed = b.take(6)?;
        b.take(5)?;
        let service = b.take(3)?;
        let mode = b.take(3)?;
        // How loud the center, the surround channels and hidden ones are.
        let mixes = [mode & 1 != 0 && mode != 1, mode & 4 != 0, mode == 2];
        b.take(2 * mixes.iter().filter(|&&mix| mix).count() as u32)?;
        // Kilobits per second.
        const SPEEDS: [u32; 19] = [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
        ];
        let kilobits = SPEEDS.get(speed as usize / 2)?;
        // In units of two bytes. Only this rate does not divide evenly.
        let odd = if code == 1 { speed & 1 } else { 0 };
        let size = 2 * (kilobits * 96_000 / rate + odd);
        return Some(Start {
            enhanced: false,
            size: size as usize,
            code,
            rate,
            blocks: BLOCKS,
            mode,
            bass: b.flag()?,
            version,
            service,
            speed: speed / 2,
            kind: 0,
            stream: 0,
        });
    }
    if !(11..=16).contains(&version) {
        return None;
    }
    let kind = b.take(2).filter(|&kind| kind < 3)?;
    let stream = b.take(3)?;
    let size = 2 * (b.take(11).filter(|&words| words > 2)? as usize + 1);
    let code = b.take(2)?;
    // There are three more rates of half the size. The description of a track cannot name
    // them, and nobody uses them.
    let rate = *RATES.get(code as usize)?;
    let blocks = [1, 2, 3, BLOCKS][b.take(2)? as usize];
    Some(Start {
        enhanced: true,
        size,
        code,
        rate,
        blocks,
        mode: b.take(3)?,
        bass: b.flag()?,
        version,
        service: 0,
        speed: 0,
        kind,
        stream,
    })
}

/// What the rest of an E-AC-3 header says.
#[derive(Default)]
struct More {
    /// The places of further channels.
    places: Option<u32>,
    service: u32,
    /// How much a decoder has to do for Dolby Atmos, if that is in there.
    atmos: Option<u32>,
}

// Clause E.1.2.2.
fn more(frame: &[u8], start: &Start) -> Option<More> {
    let mut more = More::default();
    let mut b = Bits::plain(frame);
    b.pos = 45; // Behind the version.
    // Two single channels say everything twice.
    let programs = if start.mode == 0 { 2 } else { 1 };
    let alone = start.kind != DEPENDENT;
    for _ in 0..programs {
        b.take(5)?;
        b.option(8)?;
    }
    if !alone {
        more.places = b.option(16)?;
    }
    if b.flag()? {
        // How to mix it with less channels or with other streams.
        if start.mode > 2 {
            b.take(2)?;
        }
        if start.mode & 1 != 0 && start.mode > 2 {
            b.take(6)?;
        }
        if start.mode & 4 != 0 {
            b.take(6)?;
        }
        if start.bass {
            b.option(5)?;
        }
        if start.kind == 0 {
            for _ in 0..programs + 1 {
                b.option(6)?;
            }
            let size = match b.take(2)? {
                0 => 0,
                1 => 5,
                2 => 12,
                _ => 8 * (b.take(5)? + 2),
            };
            b.pos += size as usize;
            if start.mode < 2 {
                for _ in 0..programs {
                    b.option(14)?;
                }
            }
            if b.flag()? {
                for _ in 0..start.blocks {
                    if start.blocks == 1 {
                        b.take(5)?;
                    } else {
                        b.option(5)?;
                    }
                }
            }
        }
    }
    if b.flag()? {
        more.service = b.take(3)?;
        b.take(2)?;
        if start.mode == 2 {
            b.take(4)?;
        }
        if start.mode >= 6 {
            b.take(2)?;
        }
        for _ in 0..programs {
            b.option(8)?;
        }
        b.take(1)?;
    }
    if start.kind == 0 && start.blocks != BLOCKS {
        b.take(1)?;
    }
    if start.kind == 2 && (start.blocks == BLOCKS || b.flag()?) {
        b.take(6)?;
    }
    if b.flag()? {
        let size = b.take(6)? + 1;
        b.take(7)?;
        if b.flag()? && size > 1 {
            more.atmos = Some(b.take(8)?);
        }
    }
    Some(more)
}

pub(super) struct Dolby {
    accepts: Accepts,
    /// The first frame, and what the rest of its header says.
    first: Option<Start>,
    more: More,
    /// Blocks in the current sample.
    blocks: u32,
    /// Streams with more channels in the current sample, and the most in any.
    dependents: u32,
    most: u32,
    /// Whether the last frame belongs to another program.
    foreign: bool,
}

impl Dolby {
    pub fn new(accepts: Accepts) -> Self {
        Self {
            accepts,
            first: None,
            more: More::default(),
            blocks: 0,
            dependents: 0,
            most: 0,
            foreign: false,
        }
    }
}

impl Framing for Dolby {
    const FREE: bool = true;
    const HEADER: usize = 8;

    fn header(&self, data: &[u8]) -> Option<Header> {
        let start = start(data)?;
        let accepts = if start.enhanced {
            self.accepts.eac3
        } else {
            self.accepts.ac3
        };
        accepts.then_some(Header {
            format: start.rate << 1 | u32::from(start.enhanced),
            size: start.size,
        })
    }

    fn open<'a>(&mut self, frame: &'a [u8]) -> Option<Frame<'a>> {
        let start = start(frame)?;
        // Another program in the same stream. The first one is enough.
        self.foreign = if start.kind == DEPENDENT {
            self.foreign
        } else {
            start.stream > 0
        };
        if self.foreign {
            return None;
        }
        let mut samples = start.blocks * BLOCK;
        let mut joins = false;
        if start.enhanced {
            let more = more(frame, &start);
            if start.kind == DEPENDENT {
                (samples, joins) = (0, true);
                self.dependents += 1;
                self.most = self.most.max(self.dependents);
                let places = more.as_ref().and_then(|more| more.places);
                let known = self.more.places.unwrap_or_default();
                self.more.places = Some(known | places.unwrap_or_default());
            } else {
                joins = (1..BLOCKS).contains(&self.blocks);
                self.blocks = if joins { self.blocks } else { 0 } + start.blocks;
                self.dependents = 0;
            }
            let atmos = more.as_ref().and_then(|more| more.atmos);
            self.more.atmos = self.more.atmos.or(atmos);
            if self.first.is_none() {
                self.more.service = more.map_or(0, |more| more.service);
            }
        }
        if start.kind != DEPENDENT {
            self.first.get_or_insert(start);
        }
        Some(Frame {
            bytes: Cow::Borrowed(frame),
            rate: start.rate,
            samples,
            joins,
        })
    }

    fn describe(self, samples: &[Sample]) -> Option<About> {
        let first = self.first?;
        let main = [2, 1, 2, 3, 3, 4, 4, 5][first.mode as usize] + u16::from(first.bass);
        let bass = u32::from(first.bass);
        if !first.enhanced {
            let config = [
                (first.code, 2),
                (first.version, 5),
                (first.service, 3),
                (first.mode, 3),
                (bass, 1),
                (first.speed, 5),
                (0, 5),
            ];
            return Some(About {
                codec: Codec::Ac3,
                channels: main,
                unit: BLOCKS * BLOCK,
                config: pack(&config),
            });
        }
        // Clause F.6 of the first standard, and C.3 of the second.
        let most = samples.iter().map(|sample| sample.bytes.len()).max()?;
        let speed = most as u64 * 8 * u64::from(first.rate) / u64::from(BLOCKS * BLOCK * 1000);
        let mut config = vec![
            ((speed as u32).min(0x1fff), 13),
            (0, 3),
            (first.code, 2),
            (first.version, 5),
            (0, 2),
            (self.more.service, 3),
            (first.mode, 3),
            (bass, 1),
            (0, 3),
            (self.most.min(15), 4),
        ];
        let mut channels = main;
        if self.most > 0 {
            // The frames name every channel. Here only those count that are not in the main
            // stream, from the pair beside the center to the second bass.
            let places = self.more.places.unwrap_or_default();
            let mut further = 0;
            for (bit, (from, count)) in (5..13)
                .chain([14])
                .zip([2, 2, 1, 1, 2, 2, 2, 1, 1])
                .enumerate()
            {
                if places & 0x8000 >> from != 0 {
                    further |= 1 << bit;
                    channels += count;
                }
            }
            config.push((further, 9));
        } else {
            config.push((0, 1));
        }
        if let Some(atmos) = self.more.atmos {
            config.extend([(1, 8), (atmos, 8)]);
        }
        Some(About {
            codec: Codec::Eac3,
            channels: channels.min(8),
            unit: BLOCKS * BLOCK,
            config: pack(&config),
        })
    }
}

/// How many channels a frame of E-AC-3 has, together with those that the frames behind it
/// add.
pub(crate) fn channels(mut packet: &[u8]) -> Option<u32> {
    let whole = Sample::untimed(packet);
    let mut dolby = Dolby::new(Accepts::ALL);
    while !packet.is_empty() {
        dolby.open(packet.split_off(..start(packet)?.size)?);
    }
    Some(dolby.describe(&[whole])?.channels.into())
}

#[cfg(test)]
mod tests {
    use super::super::sound::parse;
    use super::super::ts::Pes;
    use super::super::{Accepts, Audio};
    use super::*;

    /// A frame of AC-3 with the numbers of its rate, its speed and its channels.
    fn plain(code: u32, speed: u32, mode: u32, bass: u32, size: usize) -> Vec<u8> {
        let mut start = vec![(0x0b77, 16), (0, 16), (code, 2), (speed, 6)];
        start.extend([(8, 5), (0, 3), (mode, 3)]);
        // How loud the center and the surround channels are.
        start.extend(match mode {
            7 => vec![(1, 4)],
            2 => vec![(0, 2)],
            _ => Vec::new(),
        });
        start.push((bass, 1));
        let mut frame = pack(&start);
        frame.resize(size, 0x5a);
        frame
    }

    struct Enhanced {
        kind: u32,
        stream: u32,
        /// The number for how many blocks.
        blocks: u32,
        mode: u32,
        places: Option<u32>,
        atmos: Option<u32>,
    }

    /// Six blocks of 5.1 channels.
    const USUAL: Enhanced = Enhanced {
        kind: 0,
        stream: 0,
        blocks: 3,
        mode: 7,
        places: None,
        atmos: None,
    };

    impl Enhanced {
        fn frame(&self, size: usize) -> Vec<u8> {
            let mut start = vec![(0x0b77, 16), (self.kind, 2), (self.stream, 3)];
            start.extend([(size as u32 / 2 - 1, 11), (0, 2), (self.blocks, 2)]);
            start.extend([(self.mode, 3), (1, 1), (16, 5)]);
            // Its volume, and nothing about its range.
            start.extend([(31, 5), (0, 1)]);
            if self.kind == DEPENDENT {
                start.push((self.places.is_some().into(), 1));
                start.extend(self.places.map(|places| (places, 16)));
            }
            // Some of what is said about mixing and about the sound.
            start.extend([(1, 1), (0, 2), (0, 6), (0, 6), (1, 1), (9, 5)]);
            if self.kind == 0 {
                start.extend([(1, 1), (7, 6), (0, 1), (1, 2), (3, 5), (0, 1)]);
            }
            start.extend([(1, 1), (0, 3), (0, 2), (0, 2), (1, 1), (0, 8), (0, 1)]);
            if self.kind == 0 && self.blocks != 3 {
                start.push((0, 1));
            }
            start.push((self.atmos.is_some().into(), 1));
            if let Some(atmos) = self.atmos {
                start.extend([(1, 6), (0, 7), (1, 1), (atmos, 8)]);
            }
            let mut frame = pack(&start);
            frame.resize(size, 0x5a);
            frame
        }
    }

    fn open(bytes: Vec<u8>, accepts: Accepts) -> Option<Audio> {
        let packet = Pes {
            pts: 0,
            dts: 0,
            times: 1,
            bytes,
        };
        parse(vec![packet], Dolby::new(accepts), true)
    }

    fn sizes(audio: &Audio) -> Vec<(usize, u32)> {
        let samples = audio.samples.iter();
        samples.map(|s| (s.bytes.len(), s.duration)).collect()
    }

    #[test]
    fn describes_the_channels_of_the_first_codec() {
        // 448 kilobits per second, as on every disc.
        let audio = open(plain(0, 30, 7, 1, 1792).repeat(3), Accepts::ALL).unwrap();
        assert_eq!(
            (audio.codec, audio.rate, audio.channels),
            (Codec::Ac3, 48_000, 6)
        );
        assert_eq!(audio.config, [0x10, 0x3d, 0xe0]);
        assert_eq!(sizes(&audio), [(1792, 1536); 3]);
        // At this rate frames differ by two bytes.
        let uneven = [plain(1, 8, 2, 0, 278), plain(1, 9, 2, 0, 280)].concat();
        let audio = open(uneven.repeat(2), Accepts::ALL).unwrap();
        assert_eq!((audio.rate, audio.channels), (44_100, 2));
        assert_eq!(audio.config, [0x50, 0x10, 0x80]);
        assert_eq!(sizes(&audio).iter().map(|s| s.0).sum::<usize>(), 4 * 279);
        let slow = open(plain(2, 0, 1, 0, 192), Accepts::ALL).unwrap();
        assert_eq!((slow.rate, slow.channels), (32_000, 1));
    }

    #[test]
    fn only_a_device_that_knows_it_gets_the_newer_codec() {
        let (older, newer) = (plain(0, 30, 7, 1, 1792), USUAL.frame(1792));
        let (ac3, eac3) = (true, true);
        let only = |ac3, eac3| Accepts {
            ac3,
            eac3,
            ..Accepts::default()
        };
        assert!(open(older.clone(), only(ac3, false)).is_some());
        assert!(open(older.clone(), only(false, eac3)).is_none());
        assert!(open(newer.clone(), only(false, eac3)).is_some());
        assert!(open(newer.clone(), only(ac3, false)).is_none());
        // Nobody can play one track of both.
        assert!(open([older, newer].concat(), Accepts::ALL).is_none());
    }

    #[test]
    fn describes_the_newer_codec_and_dolby_atmos() {
        let audio = open(USUAL.frame(1792).repeat(2), Accepts::ALL).unwrap();
        assert_eq!(
            (audio.codec, audio.rate, audio.channels),
            (Codec::Eac3, 48_000, 6)
        );
        // 448 kilobits per second and one stream, in the channels of the first test.
        assert_eq!(audio.config, [0x0e, 0, 0x20, 0x0f, 0]);
        assert_eq!(sizes(&audio), [(1792, 1536); 2]);
        let atmos = Enhanced {
            atmos: Some(16),
            ..USUAL
        };
        let audio = open(atmos.frame(3072), Accepts::ALL).unwrap();
        // One more flag, and how much a decoder has to do.
        assert_eq!(audio.config, [0x18, 0, 0x20, 0x0f, 0, 1, 16]);
        assert_eq!(audio.channels, 6);
    }

    #[test]
    fn more_channels_are_part_of_the_same_sample() {
        let further = Enhanced {
            kind: DEPENDENT,
            // Both channels in the back, besides those on the sides.
            places: Some(0b0001_1010_0000_0000),
            ..USUAL
        };
        let one = [USUAL.frame(1000), further.frame(600)].concat();
        let audio = open(one.repeat(2), Accepts::ALL).unwrap();
        assert_eq!(audio.channels, 8);
        assert_eq!(sizes(&audio), [(1600, 1536); 2]);
        assert_eq!(audio.config, [0x0c, 0x80, 0x20, 0x0f, 0x02, 0x02]);
        assert_eq!(channels(&one), Some(8));
        assert_eq!(channels(&one[..1000]), Some(6));
        assert_eq!(channels(&one[..1599]), None);
        // A film in another language in the same stream is left out, with its channels.
        let foreign = Enhanced { stream: 1, ..USUAL };
        let both = [USUAL.frame(1000), foreign.frame(800), further.frame(600)].concat();
        let audio = open(both.repeat(2), Accepts::ALL).unwrap();
        assert_eq!(sizes(&audio), [(1000, 1536); 2]);
        // Without its main stream, it is nothing.
        assert!(open(further.frame(600), Accepts::ALL).is_none());
    }

    #[test]
    fn short_frames_make_up_a_whole_sample() {
        let pair = Enhanced { blocks: 1, ..USUAL };
        let audio = open(pair.frame(300).repeat(7), Accepts::ALL).unwrap();
        assert_eq!(sizes(&audio), [(900, 1536), (900, 1536), (300, 512)]);
    }

    #[test]
    fn declines_frames_that_cannot_be() {
        for (at, byte) in [(0, 0), (4, 0xc0), (4, 38), (5, 9 << 3), (5, 17 << 3)] {
            let mut frame = plain(0, 30, 7, 1, 1792);
            frame[at] = byte;
            assert!(open(frame, Accepts::ALL).is_none(), "{at} {byte}");
        }
        // Sizes of nearly nothing, a kind that does not exist, and half of a rate.
        for (at, byte) in [(2, 0), (2, 0xc0), (4, 0xff)] {
            let mut frame = USUAL.frame(1792);
            (frame[at], frame[3]) = (byte, if at == 2 { 1 } else { frame[3] });
            assert!(open(frame, Accepts::ALL).is_none(), "{at} {byte}");
        }
        for frame in [plain(0, 30, 7, 1, 1792), USUAL.frame(1792)] {
            for end in 0..40 {
                assert!(open(frame[..end].to_vec(), Accepts::ALL).is_none());
            }
        }
        // The shortest frame has no room for all of its header.
        let mut tiny = USUAL.frame(64);
        tiny.truncate(8);
        tiny[3] = 3;
        let _ = open(tiny.repeat(4), Accepts::ALL);
    }
}
