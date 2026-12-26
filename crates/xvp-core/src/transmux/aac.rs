//! Remove ADTS framing from complete MPEG-4 AAC-LC access units.

use super::bits::pack;
use super::sound::{About, Frame, Framing, Header};
use super::{Codec, Sample};
use std::borrow::Cow;

/// Samples per second for each index.
pub(super) const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];
/// Samples in a unit.
const UNIT: u32 = 1024;

/// If it is `FREE`, the caller feeds its own decoders.
pub(super) struct Adts<const FREE: bool> {
    alone: bool,
    /// Index of the sample rate, and the arrangement of the channels.
    format: Option<(u8, u8)>,
}

impl<const FREE: bool> Adts<FREE> {
    pub fn new(alone: bool) -> Self {
        let format = None;
        Self { alone, format }
    }
}

impl<const FREE: bool> Framing for Adts<FREE> {
    const FREE: bool = FREE;
    const HEADER: usize = 7;

    fn header(&self, data: &[u8]) -> Option<Header> {
        let &[0xff, flags, a, b, c, d, e] = data.first_chunk::<7>()? else {
            return None;
        };
        let index = (a >> 2) & 15;
        let channels = (a & 1) << 2 | b >> 6;
        let size = usize::from(b & 3) << 11 | usize::from(c) << 3 | usize::from(d >> 5);
        // No program configuration elements or multiple raw data blocks. MPEG-2 has another
        // number for the same units.
        let known = flags & 0xf6 == 0xf0 && a >> 6 == 1 && channels > 0 && e & 3 == 0;
        (known && size > start(flags)).then_some(Header {
            format: u32::from(index) << 4 | u32::from(channels),
            size,
        })
    }

    fn open<'a>(&mut self, frame: &'a [u8]) -> Option<Frame<'a>> {
        let format = self.header(frame)?.format;
        let (index, channels) = ((format >> 4) as u8, (format & 15) as u8);
        // Low rates can hide twice as many samples, which only a decoder finds out.
        let least = if self.alone { 1 } else { 32_000 };
        let most = if FREE { 96_000 } else { 48_000 };
        let rate = *RATES
            .get(usize::from(index))
            .filter(|&rate| (least..=most).contains(rate))?;
        self.format = Some((index, channels));
        Some(Frame {
            bytes: Cow::Borrowed(&frame[start(frame[1])..]),
            rate,
            samples: UNIT,
            joins: false,
        })
    }

    fn describe(self, samples: &[Sample]) -> Option<About> {
        let (index, channels) = self.format?;
        // AudioSpecificConfig, audioObjectType 2, GASpecificConfig flags clear.
        let mut config = vec![0x10 | (index >> 1), index << 7 | channels << 3];
        if FREE {
            config.extend(layers(&config, samples));
        }
        Some(About {
            codec: Codec::Aac,
            channels: if channels == 7 { 8 } else { channels.into() },
            unit: UNIT,
            config,
        })
    }
}

/// How long a header is. A checksum can follow it.
fn start(flags: u8) -> usize {
    if flags & 1 == 0 { 9 } else { 7 }
}

/// How many units to look at, at most and at least. One of so many may lack what the others
/// have, because encoders leave a layer out now and then.
pub(crate) const LOOK: usize = 16;
const ENOUGH: usize = 3;
/// The least number where a single unit proves little.
const PLENTY: usize = 8;

/// What to add to a configuration for the layers that units hold although it does not say
/// so: an upper band (HE-AAC), and what makes two channels of one (version 2 of it).
///
/// Nothing but a decoder can read a unit from its start, but the band is the last thing in
/// it. So look for it from the end. Units without it can look like that by chance, but never
/// so many of them.
pub(super) fn layers(config: &[u8], samples: &[Sample]) -> Vec<u8> {
    // A longer one says more itself.
    let &[first, second] = config else {
        return Vec::new();
    };
    let (index, channels) = ((first & 7) << 1 | second >> 7, second >> 3 & 15);
    let units = &samples[..samples.len().min(LOOK)];
    let have = |layer: &dyn Fn(&[u8]) -> bool, least| {
        let mut without = units.iter().filter(|unit| !layer(&unit.bytes));
        units.len() >= least && without.nth(units.len() / LOOK).is_none()
    };
    // The last channel of these is for the bass, and has no upper band.
    let (band, least): (fn(&[u8]) -> _, _) = match channels {
        6 | 7 => (|unit| band_before_bass(unit, end(unit)?, 0), PLENTY),
        _ => (band_at_end, ENOUGH),
    };
    // Twice the rate is three further up in the list.
    let double = index.checked_sub(3).filter(|_| (6..12).contains(&index));
    let Some(double) = double.filter(|_| have(&|unit| band(unit).is_some(), least)) else {
        return Vec::new();
    };
    // What came later stands behind the rest, where older decoders do not look.
    let mut more = vec![(0x2b7, 11), (5, 5), (1, 1), (double.into(), 4)];
    let stereo = |unit: &[u8]| band_at_end(unit).is_some_and(|band| makes_stereo(unit, band));
    if channels == 1 && have(&stereo, PLENTY) {
        more.extend([(0x548, 11), (1, 1)]);
    }
    pack(&more)
}

/// The same for units that a reader of files has.
pub(crate) fn hidden_layers(config: &[u8], units: &[Vec<u8>]) -> Vec<u8> {
    let sample = |bytes: &Vec<u8>| Sample {
        dts: 0,
        pts: 0,
        duration: UNIT,
        key: true,
        bytes: bytes.clone(),
    };
    let samples: Vec<_> = units.iter().take(LOOK).map(sample).collect();
    layers(config, &samples)
}

/// Where a unit has its upper band, in bits.
type Band = std::ops::Range<usize>;

/// Where the elements of a unit end.
fn end(unit: &[u8]) -> Option<usize> {
    let &last = unit.last()?;
    // Three ones end a unit, and zeros fill up the byte.
    let end = (unit.len() * 8).checked_sub(last.trailing_zeros() as usize + 3)?;
    (last != 0 && bits(unit, end, 3) == 7).then_some(end)
}

fn band_at_end(unit: &[u8]) -> Option<Band> {
    band_before(unit, end(unit)?, 0)
}

// The channel for the bass is short, but nobody knows how short. Encoders with a steady rate
// fill up the space behind it.
fn band_before_bass(unit: &[u8], end: usize, fillers: u32) -> Option<Band> {
    const LONGEST: usize = 800;
    let mut starts = end.saturating_sub(LONGEST)..end;
    let band = starts.find_map(|at| {
        // Its kind, and that it is the first of them.
        let bass = bits(unit, at, 7) == 3 << 4;
        bass.then(|| band_before(unit, at, FILLERS)).flatten()
    });
    band.or_else(|| {
        let empty = |more: &More| more.is_filler() && fillers < FILLERS;
        let mut before = more_before(unit, end).filter(empty);
        before.find_map(|more| band_before_bass(unit, more.start, fillers + 1))
    })
}

/// How many elements that only fill up space can follow the band.
const FILLERS: u32 = 2;

/// An element with something for the others, or with nothing.
struct More {
    /// Where it starts, and where its content does.
    start: usize,
    body: usize,
    /// How many bytes that has, and what it is.
    size: usize,
    kind: usize,
}

impl More {
    fn is_filler(&self) -> bool {
        matches!(self.kind, 0 | 1)
    }
}

// What can be the last such element before a place.
fn more_before(unit: &[u8], end: usize) -> impl Iterator<Item = More> {
    // It starts with its kind and its length, which can take another byte.
    (0..270).filter_map(move |size: usize| {
        let (head, more) = if size < 15 { (7, 0) } else { (15, 8) };
        let start = end.checked_sub(size * 8 + head)?;
        let length = bits(unit, start + 3, 4 + more);
        let expected = if more == 0 {
            size
        } else {
            15 << 8 | (size - 14)
        };
        let body = start + head;
        (bits(unit, start, 3) == 6 && length == expected).then(|| More {
            start,
            body,
            size,
            kind: if size == 0 { 0 } else { bits(unit, body, 4) },
        })
    })
}

// Whether an element with the upper band ends here, or one that only fills up space and
// has the band before it.
fn band_before(unit: &[u8], end: usize, fillers: u32) -> Option<Band> {
    more_before(unit, end).find_map(|more| match more.kind {
        13 => Some(more.body + 4..end),
        // Behind a checksum.
        14 if more.size > 1 => Some(more.body + 14..end),
        _ if more.is_filler() && fillers < FILLERS => band_before(unit, more.start, fillers + 1),
        _ => None,
    })
}

/// Whether the last thing in the upper band says how to make two channels of one. It states
/// its length and its kind, and zeros fill up the byte.
fn makes_stereo(unit: &[u8], band: Band) -> bool {
    let ends = (0..8).take_while(|zeros| bits(unit, band.end - zeros, *zeros) == 0);
    let mut ends = ends.map(|zeros| band.end - zeros);
    ends.any(|end| {
        (1..270).any(|size: usize| {
            // A flag that there is more, and how many bytes.
            let (head, expected) = if size < 15 {
                (5, 1 << 4 | size)
            } else {
                (13, 0x1f << 8 | (size - 15))
            };
            let start = end.checked_sub(size * 8 + head);
            let start = start.filter(|start| *start >= band.start);
            start.is_some_and(|start| {
                bits(unit, start, head) == expected && bits(unit, start + head, 2) == 2
            })
        })
    })
}

fn bits(data: &[u8], at: usize, count: usize) -> usize {
    (at..at + count).fold(0, |sum, at| {
        let byte = data.get(at / 8).copied().unwrap_or_default();
        sum << 1 | usize::from(byte >> (7 - at % 8) & 1)
    })
}

#[cfg(test)]
mod tests {
    use super::super::ts::{Pes, tests::song};
    use super::super::{Accepts, Audio, Past, packed_audio, sound, transport_stream_with};
    use super::*;

    const ONE: [u8; 9] = [0xff, 0xf1, 0x50, 0x40, 1, 0x3f, 0xfc, 0x17, 0x35];

    fn pes(pts: u64, bytes: Vec<u8>) -> Pes {
        Pes {
            pts,
            dts: pts,
            times: 1,
            bytes,
        }
    }

    /// What a browser gets.
    fn parse(packets: Vec<Pes>, alone: bool) -> Option<Audio> {
        sound::parse(packets, Adts::<false>::new(alone), alone)
    }

    #[test]
    fn preserves_payload_and_counts_samples_across_fractional_timestamps() {
        let packets = (0..100)
            .map(|n| pes(90_000 + n * 2048 * 90_000 / 44_100, ONE.repeat(2)))
            .collect();
        let audio = parse(packets, false).unwrap();
        assert_eq!(
            (audio.rate, audio.channels, audio.config),
            (44_100, 1, vec![0x12, 8])
        );
        assert_eq!(audio.samples.len(), 200);
        for (i, sample) in audio.samples.iter().enumerate() {
            assert_eq!(sample.bytes, ONE[7..]);
            assert_eq!(sample.pts, 44_100 + i as u64 * 1024);
        }
    }

    #[test]
    fn declines_partial_units_configuration_changes_and_timing_gaps() {
        for n in 0..ONE.len() {
            assert!(parse(vec![pes(0, ONE[..n].to_vec())], false).is_none());
        }
        for (i, byte) in [(0, 0), (1, 0xf0), (2, 0x4c), (3, 0x80), (4, 0), (6, 0xfd)] {
            let mut data = ONE.repeat(2);
            data[ONE.len() + i] = byte;
            assert!(parse(vec![pes(0, data)], false).is_none());
        }
        for pts in [0, 1990, 2190, 9000] {
            let packets = vec![pes(0, ONE.to_vec()), pes(pts, ONE.to_vec())];
            assert!(parse(packets, false).is_none());
        }
        assert!(parse(vec![pes(0, ONE.repeat(4097))], false).is_none());
    }

    #[test]
    fn reads_every_arrangement_and_a_checksum() {
        let unit = |index: u8, channels: u8| {
            let (a, b) = (0x40 | index << 2 | channels >> 2, channels << 6);
            [0xff, 0xf1, a, b, 1, 0x3f, 0xfc, 0x17, 0x35]
        };
        let open = |index, channels, alone| {
            let audio = parse(vec![pes(0, unit(index, channels).to_vec())], alone)?;
            Some((audio.rate, audio.channels, audio.config))
        };
        assert_eq!(open(3, 6, false), Some((48_000, 6, vec![0x11, 0xb0])));
        assert_eq!(open(3, 7, false), Some((48_000, 8, vec![0x11, 0xb8])));
        assert_eq!(open(3, 0, true), None);
        // A low rate can hide more than it says.
        assert_eq!(open(7, 2, false), None);
        assert_eq!(open(7, 2, true), Some((22_050, 2, vec![0x13, 0x90])));
        assert_eq!(open(0, 2, true), None);
        assert_eq!(open(13, 2, true), None);
        let checked = [0xff, 0xf8, 0x50, 0x40, 1, 0x7f, 0xfc, 9, 9, 0x17, 0x35];
        let audio = parse(vec![pes(0, checked.to_vec())], false).unwrap();
        assert_eq!(audio.samples[0].bytes, [0x17, 0x35]);
    }

    #[test]
    fn units_run_on_into_the_next_packet_without_another_demuxer() {
        let whole: Vec<_> = (0..6).flat_map(|_| ONE).collect();
        let ticks = |unit: u64| unit * 1024 * 90_000 / 44_100;
        // In the middle of the second unit, and in the header of the fourth. The third
        // packet starts no unit, and so its time says nothing.
        let packets = || {
            vec![
                pes(0, whole[..13].to_vec()),
                pes(ticks(2), whole[13..29].to_vec()),
                pes(77, whole[29..31].to_vec()),
                pes(ticks(4), whole[31..].to_vec()),
            ]
        };
        assert!(parse(packets(), false).is_none());
        let audio = parse(packets(), true).unwrap();
        assert_eq!(audio.samples.len(), 6);
        assert!(audio.samples.iter().all(|s| s.bytes == ONE[7..]));
        // The segment before has the start of the first one, and the next one has the
        // end of the last.
        let cut = || vec![pes(0, whole[4..33].to_vec())];
        assert!(parse(cut(), false).is_none());
        assert_eq!(parse(cut(), true).unwrap().samples.len(), 2);
        assert!(parse(vec![pes(0, vec![1; 40])], true).is_none());
    }

    #[test]
    fn a_gap_lengthens_the_unit_before_it() {
        let times = |second| {
            let packets = vec![pes(0, ONE.to_vec()), pes(second, ONE.to_vec())];
            let audio = parse(packets, true)?;
            Some(audio.samples.iter().map(|s| (s.dts, s.duration)).collect())
        };
        // 1024 samples take 2090 ticks. A clock can be unsteady by less than half of it.
        let steady: Vec<_> = vec![(0, 1024), (1024, 1024)];
        assert_eq!(times(2090), Some(steady.clone()));
        assert_eq!(times(3000), Some(steady.clone()));
        assert_eq!(times(1200), Some(steady));
        assert_eq!(times(90_000), Some(vec![(0, 44_100), (44_100, 1024)]));
        assert_eq!(times(900), Some(vec![(0, 441), (441, 1024)]));
        assert_eq!(times(0), None);
    }

    /// A unit with an upper band as its last element, or something else that only fills up
    /// space.
    fn unit(kind: u32, padding: bool) -> Vec<u8> {
        let mut bits = vec![
            (0x1234_5678, 32),
            (3, 3),
            (6, 3),
            (3, 4),
            (kind, 4),
            (0x9abcd, 20),
        ];
        if padding {
            bits.extend([(6, 3), (15, 4), (2, 8), (0, 4), (0, 4)]);
            bits.extend([
                (0xa5a5_a5a5, 32),
                (0xa5a5_a5a5, 32),
                (0xa5a5_a5a5, 32),
                (0xa5a5_a5a5, 24),
            ]);
        }
        bits.push((7, 3));
        pack(&bits)
    }

    fn framed(index: u8, channels: u8, unit: &[u8]) -> Vec<u8> {
        let size = unit.len() + 7;
        let (a, b) = (0x40 | index << 2 | channels >> 2, channels << 6);
        let start = [
            0xff,
            0xf1,
            a,
            b,
            (size >> 3) as u8,
            (size << 5) as u8 | 0x1f,
            0xfc,
        ];
        [&start, unit].concat()
    }

    /// What someone with decoders gets.
    fn free(packets: Vec<Pes>) -> Option<Audio> {
        sound::parse(packets, Adts::<true>::new(true), true)
    }

    #[test]
    fn says_if_units_hide_an_upper_band() {
        let all = [unit(13, false), unit(14, false), unit(13, true)];
        assert_eq!(config(6, 2, &all), [0x13, 0x10, 0x56, 0xe5, 0x98]);
        assert_eq!(config(8, 1, &all), [0x14, 0x08, 0x56, 0xe5, 0xa8]);
        // One without it is enough to know, and two units are too few.
        let plain = [&all[..], &[unit(0, false)]].concat();
        assert_eq!(config(6, 2, &plain), [0x13, 0x10]);
        assert_eq!(config(6, 2, &all[..2]), [0x13, 0x10]);
        // Twice this rate does not exist.
        assert_eq!(config(3, 2, &all), [0x11, 0x90]);
        // A browser finds out by itself.
        let film: Vec<_> = all.iter().flat_map(|unit| framed(6, 2, unit)).collect();
        assert_eq!(
            parse(vec![pes(0, film)], true).unwrap().config,
            [0x13, 0x10]
        );
    }

    /// One of 5.1 channels: whatever comes first, a band of 16 bits, and the bass.
    fn surround(kind: u32, bass: usize) -> Vec<u8> {
        filled(kind, bass, &[])
    }

    /// The same with elements behind it that only fill up space, of so many bytes.
    fn filled(kind: u32, bass: usize, fillers: &[u32]) -> Vec<u8> {
        let mut bits = vec![(0x1234_5678, 32), (6, 3), (2, 4), (kind, 4), (0xabc, 12)];
        bits.extend([(3, 3), (0, 4)]);
        bits.extend(std::iter::repeat_n((0x5a, 8), bass));
        for size in fillers {
            bits.extend([(6, 3), (15, 4), (size - 14, 8), (0, 8)]);
            bits.extend(std::iter::repeat_n((0xa5, 8), *size as usize - 1));
        }
        bits.push((7, 3));
        pack(&bits)
    }

    /// A unit with one channel, whose band ends with more, and some zeros.
    fn mono(more: &[(u32, u32)], zeros: u32) -> Vec<u8> {
        let size = 4 + 13 + more.iter().map(|(_, count)| count).sum::<u32>() + zeros;
        assert_eq!(size % 8, 0);
        let mut bits = vec![(0x1234_5678, 32), (6, 3)];
        match size / 8 {
            size @ 0..15 => bits.push((size, 4)),
            size => bits.extend([(15, 4), (size - 14, 8)]),
        }
        bits.extend([(13, 4), (0x1abc, 13)]);
        bits.extend(more);
        bits.extend([(0, zeros), (7, 3)]);
        pack(&bits)
    }

    fn config(index: u8, channels: u8, units: &[Vec<u8>]) -> Vec<u8> {
        let units = units
            .iter()
            .flat_map(|unit| framed(index, channels, unit))
            .collect();
        free(vec![pes(0, units)]).unwrap().config
    }

    #[test]
    fn says_if_units_with_a_channel_for_the_bass_hide_an_upper_band() {
        let all: Vec<_> = (0..12)
            .map(|at| surround(13 + at % 2, 3 + at as usize * 7))
            .collect();
        for channels in [6, 7] {
            let plain = [0x13, channels << 3];
            let more = [0x56, 0xe5, 0x98];
            assert_eq!(config(6, channels, &all), [&plain[..], &more].concat());
            // A few of them can look like that by chance.
            assert_eq!(config(6, channels, &all[..7]), plain);
            let other = [&all[..], &[surround(0, 3)]].concat();
            assert_eq!(config(6, channels, &other), plain);
        }
        // Encoders with a steady rate fill up what is left behind it.
        let full: Vec<_> = (0..8).map(|at| filled(13, 9, &[269, 90 + at])).collect();
        assert_eq!(config(6, 6, &full), [0x13, 0x30, 0x56, 0xe5, 0x98]);
        let plain: Vec<_> = (0..8).map(|at| filled(0, 9, &[90 + at])).collect();
        assert_eq!(config(6, 6, &plain), [0x13, 0x30]);
        // Without such a channel, the band comes last.
        assert_eq!(config(6, 5, &all), [0x13, 0x28]);
        let last = vec![unit(13, false); 3];
        assert_eq!(config(6, 5, &last), [0x13, 0x28, 0x56, 0xe5, 0x98]);
        assert_eq!(config(6, 6, &vec![unit(13, false); 9]), [0x13, 0x30]);
    }

    #[test]
    fn says_if_units_make_two_channels_of_one() {
        // More follows, how many bytes of it, what it is, and the bytes.
        let short = [(1, 1), (3, 4), (2, 2), (0x3f_ffff, 22)];
        let long = [(1, 1), (15, 4), (2, 8), (2, 2), (0x3f_ffff, 22)];
        let long = [&long[..], &[(0x5a5a_5a5a, 32); 3], &[(0x5a5a, 16)]].concat();
        let all: Vec<_> = (0..12)
            .map(|at| match at % 2 {
                0 => mono(&short, 2),
                _ => mono(&long, 2),
            })
            .collect();
        let band = [0x13, 0x08, 0x56, 0xe5, 0x98];
        let stereo = [0x13, 0x08, 0x56, 0xe5, 0x9d, 0x48, 0x80];
        assert_eq!(config(6, 1, &all), stereo);
        assert_eq!(config(6, 1, &all[..7]), band);
        // Something else can follow the band as well.
        let other = [(1, 1), (3, 4), (1, 2), (0x3f_ffff, 22)];
        for one in [mono(&other, 2), mono(&[(0, 7)], 0)] {
            assert_eq!(config(6, 1, &[&all[..], &[one]].concat()), band);
        }
        // Two channels need no help.
        assert_eq!(config(6, 2, &all), [0x13, 0x10, 0x56, 0xe5, 0x98]);
    }

    #[test]
    fn a_short_segment_has_the_layers_of_the_one_before() {
        let one = framed(6, 1, &mono(&[(1, 1), (3, 4), (2, 2), (0x3f_ffff, 22)], 2));
        let read = |frames: &[Vec<u8>], past: &Past| {
            let made = transport_stream_with(&song(0x0f, frames), Accepts::ALL, past).unwrap();
            let header = crate::fragment::Header::read(&made.0.bytes).unwrap();
            (header.tracks()[0].config.clone(), made.1)
        };
        let stereo = [0x13, 0x08, 0x56, 0xe5, 0x9d, 0x48, 0x80];
        let few = vec![one.clone(); 2];
        assert_eq!(read(&few, &Past::default()).0, [0x13, 0x08]);
        let (config, past) = read(&vec![one; 20], &Past::default());
        assert_eq!(config, stereo);
        // Three of them only show one of both layers.
        for few in [&few[..], &vec![few[0].clone(); 3]] {
            let (config, past) = read(few, &past);
            assert_eq!(config, stereo);
            assert_eq!(read(few, &past.apart()).0, stereo);
        }
        // Nor does a decoder change if more of them are without it. It can do that too.
        let plain = framed(6, 1, &unit(0, false));
        assert_eq!(read(&vec![plain; 20], &past).0, stereo);
        // This does not count for other sound.
        let other = framed(6, 2, &unit(13, false));
        assert_eq!(read(&[other.clone(), other], &past).0, [0x13, 0x10]);

        // The same without a container.
        let read = |frames: &[Vec<u8>], past: &Past| {
            let made = packed_audio(&frames.concat(), Accepts::ALL, past).unwrap();
            let header = crate::fragment::Header::read(&made.0.bytes).unwrap();
            (header.tracks()[0].config.clone(), made.1)
        };
        let (config, past) = read(&vec![few[0].clone(); 8], &Past::default());
        assert_eq!(
            (&config[..], &read(&few, &past).0[..]),
            (&stereo[..], &stereo[..])
        );
    }

    #[test]
    fn a_layer_that_one_unit_leaves_out_is_still_there() {
        let with = mono(&[(1, 1), (3, 4), (2, 2), (0x3f_ffff, 22)], 2);
        let without = mono(&[(0, 7)], 0);
        let mut units = vec![with; 20];
        units[5] = without.clone();
        assert_eq!(config(6, 1, &units).len(), 7);
        // More of them mean something.
        units[9] = without;
        assert_eq!(config(6, 1, &units), [0x13, 0x08, 0x56, 0xe5, 0x98]);
    }

    #[test]
    fn units_of_anything_are_searched_without_harm() {
        let search = |unit: &[u8]| {
            end(unit).and_then(|end| band_before_bass(unit, end, 0));
            band_at_end(unit).is_some_and(|band| makes_stereo(unit, band))
        };
        for bytes in [
            &[][..],
            &[0],
            &[7],
            &[0xe0],
            &[0xff; 3],
            &[0; 600],
            &[0xff; 600],
        ] {
            assert!(!search(bytes));
        }
        let mut seed = 7_u32;
        for size in 0..600 {
            let mut unit: Vec<_> = (0..size % 90)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed >> 24) as u8
                })
                .collect();
            unit.push(7);
            search(&unit);
        }
        // Cut anywhere, and with every bit wrong.
        let whole = mono(&[(1, 1), (3, 4), (2, 2), (0x3f_ffff, 22)], 2);
        assert!(search(&whole));
        for at in 0..whole.len() * 8 {
            let mut unit = whole[..at / 8 + 1].to_vec();
            unit[at / 8] ^= 0x80 >> (at % 8);
            search(&unit);
        }
    }

    #[test]
    fn damage_and_tags_cost_only_what_they_touch() {
        let tag = b"ID3\x04\0\0\0\0\0\x03abc";
        let film = [&ONE[..], tag, &ONE, &[0xff, 0xf1, 9], &ONE, &ONE].concat();
        assert!(parse(vec![pes(0, film.clone())], true).is_none());
        let audio = free(vec![pes(0, film)]).unwrap();
        assert_eq!(audio.samples.len(), 4);
        // Without a header anywhere there is nothing.
        assert!(free(vec![pes(0, vec![0xff; 999])]).is_none());
        // Whoever feeds decoders can take a high rate.
        let high = framed(0, 2, &unit(0, false));
        assert_eq!(free(vec![pes(0, high)]).unwrap().rate, 96_000);
    }

    #[test]
    fn half_a_frame_needs_proof() {
        // Its end is in the next packet, together with another frame or without one.
        let halves = |behind: &[u8]| {
            let (start, end) = ONE.split_at(5);
            free(vec![
                pes(0, start.to_vec()),
                pes(2090, [end, behind].concat()),
            ])
        };
        assert_eq!(halves(&ONE).unwrap().samples.len(), 2);
        assert_eq!(halves(&[]).unwrap().samples.len(), 1);
        // Other sound can look like that by chance.
        assert!(halves(&[0x55; 40]).is_none());
    }

    #[test]
    fn sound_never_goes_back() {
        let untimed = |bytes| Pes {
            times: 0,
            ..pes(0, bytes)
        };
        let audio = free(vec![
            // Nobody knows when this one plays.
            untimed(ONE.to_vec()),
            pes(90_000, ONE.to_vec()),
            untimed(ONE.to_vec()),
            // This one starts over, and only its last unit is new.
            pes(90_000, ONE.repeat(3)),
        ]);
        let times = audio
            .unwrap()
            .samples
            .iter()
            .map(|s| (s.pts, s.duration))
            .collect::<Vec<_>>();
        assert_eq!(times, [(44_100, 1024), (45_124, 1024), (46_148, 1024)]);
    }
}
