//! AAC in the framing that broadcasts use (LATM in LOAS, ISO 14496-3, clause 1.7). It
//! states the configuration of the decoder itself, and does not align units to bytes.

use super::aac::{RATES, layers};
use super::bits::Bits;
use super::sound::{About, Frame, Framing, Header};
use super::{Codec, Sample};
use std::borrow::Cow;

pub(super) struct Latm {
    /// What was stated last, here or in the segment before.
    stated: Option<Layout>,
    /// What the first frame relied on. A track has only one.
    used: Option<Layout>,
}

impl Latm {
    pub fn new(earlier: Option<Layout>) -> Self {
        Self {
            stated: earlier,
            used: None,
        }
    }

    /// What frames in the next segment can rely on.
    pub fn layout(self) -> Option<Layout> {
        self.stated
    }
}

/// What stays the same until a frame states it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The configuration of the decoder.
    pub config: Vec<u8>,
    /// Samples per second, without an upper band.
    pub rate: u32,
    pub channels: u16,
    /// Samples in a unit.
    pub unit: u32,
}

/// Open a frame on its own: the layout, if the frame states it, and the unit in it.
pub(crate) fn read(frame: &[u8]) -> Option<(Option<Layout>, Vec<u8>)> {
    let mut b = Bits::plain(frame.get(3..)?);
    let stated = if b.flag()? {
        None
    } else {
        Some(layout(&mut b)?)
    };
    Some((stated, unit(&mut b, frame.len())?))
}

impl Framing for &mut Latm {
    const FREE: bool = true;
    const HEADER: usize = 3;

    fn header(&self, data: &[u8]) -> Option<Header> {
        let &[0x56, high @ 0xe0..=0xff, low] = data.first_chunk::<3>()? else {
            return None;
        };
        let size = usize::from(high & 31) << 8 | usize::from(low);
        (size > 0).then_some(Header {
            format: 0,
            size: 3 + size,
        })
    }

    fn open<'a>(&mut self, frame: &'a [u8]) -> Option<Frame<'a>> {
        let mut b = Bits::plain(&frame[3..]);
        if !b.flag()? {
            self.stated = Some(layout(&mut b)?);
        }
        let layout = self.stated.as_ref()?;
        if self.used.get_or_insert_with(|| layout.clone()) != layout {
            return None;
        }
        Some(Frame {
            bytes: Cow::Owned(unit(&mut b, frame.len())?),
            rate: layout.rate,
            samples: layout.unit,
            joins: false,
        })
    }

    fn describe(self, samples: &[Sample]) -> Option<About> {
        let mut layout = self.used.clone()?;
        layout.config.extend(layers(&layout.config, samples));
        Some(About {
            codec: Codec::Aac,
            channels: layout.channels,
            unit: layout.unit,
            config: layout.config,
        })
    }
}

// A unit behind its length, which is less than `most` bytes.
fn unit(b: &mut Bits, most: usize) -> Option<Vec<u8>> {
    let mut size = 0;
    loop {
        let part = b.take(8)?;
        size += part as usize;
        if part < 255 {
            break;
        }
    }
    if size == 0 || size > most {
        return None;
    }
    copy(b, 8 * size)
}

// The next bits as bytes.
fn copy(b: &mut Bits, mut count: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(count.div_ceil(8));
    while count > 0 {
        let part = count.min(8);
        bytes.push((b.take(part as u32)? << (8 - part)) as u8);
        count -= part;
    }
    Some(bytes)
}

// A number of one to four bytes.
fn number(b: &mut Bits) -> Option<u32> {
    let bytes = b.take(2)? + 1;
    b.take(8 * bytes)
}

// One program with one layer and one unit in each frame, as every broadcast has it.
fn layout(b: &mut Bits) -> Option<Layout> {
    let newer = b.flag()?;
    if newer {
        if b.flag()? {
            return None;
        }
        number(b)?;
    }
    if !b.flag()? || b.take(6 + 4 + 3)? != 0 {
        return None;
    }
    // Only the newer syntax says how long the configuration is.
    let stated = if newer { Some(number(b)?) } else { None };
    let from = b.pos;
    let mut layout = config(b)?;
    let size = match stated {
        Some(bits) => bits as usize,
        None => b.pos - from,
    };
    if size > 512 || from + size < b.pos {
        return None;
    }
    b.pos = from;
    layout.config = copy(b, size)?;
    if b.take(3)? != 0 {
        return None;
    }
    b.take(8)?;
    // Other data behind the unit, and a checksum.
    if b.flag()? {
        if newer {
            number(b)?;
        } else {
            while b.take(9)? & 0x100 != 0 {}
        }
    }
    b.option(8)?;
    Some(layout)
}

// AudioSpecificConfig, clause 1.6.2.1.
fn config(b: &mut Bits) -> Option<Layout> {
    let rate = |b: &mut Bits| match b.take(4)? {
        15 => b.take(24),
        index => RATES.get(index as usize).copied(),
    };
    let mut object = b.take(5)?;
    let core = rate(b).filter(|&rate| rate > 0)?;
    let channels = b.take(4)?;
    if matches!(object, 5 | 29) {
        rate(b)?;
        object = b.take(5)?;
    }
    if object != 2 {
        return None;
    }
    let short = b.flag()?;
    b.option(14)?;
    if b.flag()? {
        return None;
    }
    Some(Layout {
        config: Vec::new(),
        rate: core,
        channels: match channels {
            1..=6 => channels as u16,
            7 => 8,
            _ => return None,
        },
        unit: if short { 960 } else { 1024 },
    })
}

#[cfg(test)]
mod tests {
    use super::super::Audio;
    use super::super::bits::pack;
    use super::super::sound::parse;
    use super::super::ts::{Pes, tests::song};
    use super::super::{Accepts, Past, transport_stream_with};
    use super::*;
    use crate::fragment::Header as Setup;

    const UNIT: [u8; 4] = [0x21, 0x43, 0x65, 0x87];

    /// Low complexity in stereo at 48 kHz.
    const PLAIN: [(u32, u32); 6] = [(2, 5), (3, 4), (2, 4), (0, 1), (0, 1), (0, 1)];

    /// A frame with the configuration, or one that relies on the frame before.
    fn frame(config: Option<&[(u32, u32)]>) -> Vec<u8> {
        holding(config, &UNIT)
    }

    fn holding(config: Option<&[(u32, u32)]>, unit: &[u8]) -> Vec<u8> {
        let mut bits = vec![(u32::from(config.is_none()), 1)];
        if let Some(config) = config {
            // The first version of the syntax, and one of everything.
            bits.extend([(0, 1), (1, 1), (0, 6), (0, 4), (0, 3)]);
            bits.extend(config);
            bits.extend([(0, 3), (0xff, 8), (0, 1), (0, 1)]);
        }
        bits.push((unit.len() as u32, 8));
        bits.extend(unit.iter().map(|byte| ((*byte).into(), 8)));
        framed(&bits)
    }

    fn framed(bits: &[(u32, u32)]) -> Vec<u8> {
        let body = pack(bits);
        [&[0x56, 0xe0, body.len() as u8], &body[..]].concat()
    }

    fn open(bytes: Vec<u8>) -> Option<Audio> {
        let packet = Pes {
            pts: 0,
            dts: 0,
            times: 1,
            bytes,
        };
        parse(vec![packet], &mut Latm::new(None), true)
    }

    #[test]
    fn units_lose_their_framing_and_the_track_gets_the_configuration() {
        // The first frame relies on one that is not there.
        let film = [
            frame(None),
            frame(Some(&PLAIN)),
            frame(None),
            frame(Some(&PLAIN)),
        ];
        let audio = open(film.concat()).unwrap();
        assert_eq!(
            (audio.codec, audio.rate, audio.channels),
            (Codec::Aac, 48_000, 2)
        );
        assert_eq!((audio.unit, &audio.config[..]), (1024, &[0x11, 0x90][..]));
        assert_eq!(audio.samples.len(), 3);
        for (at, sample) in audio.samples.iter().enumerate() {
            assert_eq!(sample.bytes, UNIT);
            assert_eq!(sample.pts, 1024 * at as u64);
        }
    }

    #[test]
    fn a_segment_goes_on_with_what_the_one_before_stated() {
        let mut mono = PLAIN;
        mono[2] = (1, 4);
        let (plain, mono, same) = (frame(Some(&PLAIN)), frame(Some(&mono)), frame(None));
        // How many units each segment has, and what the decoder learns.
        let read = |segments: &[&[&[u8]]]| {
            let mut past = Past::default();
            let read = segments.iter().map(|frames| {
                let film = song(0x11, frames);
                let (made, next) = transport_stream_with(&film, Accepts::ALL, &past).ok()?;
                past = next.apart();
                let header = Setup::read(&made.bytes)?;
                let samples = header.samples(&made.bytes)?;
                Some((samples.len(), header.tracks()[0].channels))
            });
            read.collect::<Vec<_>>()
        };
        let start: &[&[u8]] = &[&plain, &same];
        assert_eq!(read(&[&[&same]]), [None]);
        let (two, one) = (Some((2, 2)), Some((1, 1)));
        assert_eq!(read(&[start, &[&same, &plain]]), [two; 2]);
        assert_eq!(read(&[start, &[&mono]]), [two, one]);
        // One that changes in the middle counts for the next.
        let change: &[&[u8]] = &[&same, &same, &mono, &same];
        assert_eq!(read(&[start, change, &[&same]]), [two, two, one]);
    }

    #[test]
    fn keeps_what_the_configuration_says_about_an_upper_band() {
        // The band first, with twice the rate, and then the sound below it.
        let hidden = [(5, 5), (6, 4), (2, 4), (3, 4), (2, 5), (0, 3)];
        let audio = open(frame(Some(&hidden))).unwrap();
        assert_eq!((audio.rate, audio.channels), (24_000, 2));
        assert_eq!(audio.config, [0x2b, 0x11, 0x88, 0]);
    }

    #[test]
    fn finds_an_upper_band_that_the_configuration_leaves_out() {
        let plain = [(2, 5), (6, 4), (2, 4), (0, 1), (0, 1), (0, 1)];
        // An element with the band, and the end of the unit.
        let unit = pack(&[(6, 3), (2, 4), (13, 4), (0xabc, 12), (7, 3)]);
        let config = |first: &[u8]| {
            let film = [holding(Some(&plain), first), holding(None, &unit).repeat(5)];
            open(film.concat()).unwrap().config
        };
        assert_eq!(config(&unit), [0x13, 0x10, 0x56, 0xe5, 0x98]);
        assert_eq!(config(&[1, 2, 3]), [0x13, 0x10]);
    }

    #[test]
    fn reads_the_newer_syntax() {
        // The size of a buffer, and a configuration that says how long it is.
        let mut bits = vec![(0, 1), (1, 1), (0, 1), (0, 2), (9, 8)];
        bits.extend([(1, 1), (0, 6), (0, 4), (0, 3), (0, 2), (24, 8)]);
        bits.extend(PLAIN);
        bits.extend([
            (0, 8),
            (0, 3),
            (0xff, 8),
            (1, 1),
            (0, 2),
            (0, 8),
            (1, 1),
            (7, 8),
        ]);
        bits.extend([(1, 8), (0xab, 8)]);
        let audio = open(framed(&bits)).unwrap();
        assert_eq!(audio.config, [0x11, 0x90, 0]);
        assert_eq!(audio.samples[0].bytes, [0xab]);
    }

    #[test]
    fn declines_what_broadcasts_do_not_have() {
        let with = |at: usize, value: (u32, u32)| {
            let mut config = PLAIN;
            config[at] = value;
            open(frame(Some(&config)))
        };
        assert!(with(5, (0, 1)).is_some());
        // Another codec, no such rate, no such channels, and a unit in parts.
        for (at, value) in [
            (0, (1, 5)),
            (1, (14, 4)),
            (2, (0, 4)),
            (2, (9, 4)),
            (5, (1, 1)),
        ] {
            assert!(with(at, value).is_none(), "{at}");
        }
        assert_eq!(with(3, (1, 1)).unwrap().unit, 960);
        assert!(open(frame(None).repeat(3)).is_none());
        // The configuration cannot change, and a unit is not longer than its frame.
        let mut mono = PLAIN;
        mono[2] = (1, 4);
        let changed = open([frame(Some(&PLAIN)), frame(Some(&mono))].concat()).unwrap();
        assert_eq!(changed.samples.len(), 1);
        for bits in [
            &[(1, 1), (0, 8)][..],
            &[(1, 1), (0xff, 8), (0xff, 8), (9, 8)],
        ] {
            let film = [frame(Some(&PLAIN)), framed(bits)].concat();
            assert_eq!(open(film).unwrap().samples.len(), 1);
        }
        let whole = frame(Some(&PLAIN));
        for end in 0..whole.len() {
            assert!(open(whole[..end].to_vec()).is_none());
        }
    }
}
