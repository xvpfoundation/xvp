//! Frames of MP3 (MPEG-1 and MPEG-2 audio, layer III).

use super::sound::{About, Frame, Framing, Header};
use super::{Codec, Sample};
use std::borrow::Cow;

/// Samples per second and in a frame, and channels.
type Format = (u32, u32, u16);

#[derive(Default)]
pub(super) struct Mpeg(Option<Format>);

/// Kilobits per second by the version and the number in the header.
const SPEEDS: [[u8; 15]; 2] = [
    // In steps of eight, which is what every speed is a multiple of.
    [0, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 18, 20],
];

fn read(data: &[u8]) -> Option<(Format, usize)> {
    let &[0xff, version, speed, mode] = data.first_chunk::<4>()? else {
        return None;
    };
    // MPEG-1, MPEG-2 with half of its rates, or an extension with a quarter of them.
    let low = match version >> 3 & 3 {
        3 => 0,
        2 => 1,
        0 => 2,
        _ => return None,
    };
    if version & 0xe6 != 0xe2 {
        return None;
    }
    let speed_of = SPEEDS[low.min(1)].get(usize::from(speed >> 4));
    let bits = u32::from(*speed_of.filter(|&&speed| speed > 0)?) * 8000;
    let rate = [44_100, 48_000, 32_000].get(usize::from(speed >> 2 & 3))? >> low;
    let samples = if low == 0 { 1152 } else { 576 };
    let size = samples / 8 * bits / rate + u32::from(speed >> 1 & 1);
    let channels = if mode >> 6 == 3 { 1 } else { 2 };
    Some(((rate, samples, channels), size as usize))
}

impl Framing for Mpeg {
    const FREE: bool = true;
    const HEADER: usize = 4;

    fn header(&self, data: &[u8]) -> Option<Header> {
        let ((rate, _, channels), size) = read(data)?;
        let format = rate << 2 | u32::from(channels);
        Some(Header { format, size })
    }

    fn open<'a>(&mut self, frame: &'a [u8]) -> Option<Frame<'a>> {
        let (format, _) = read(frame)?;
        let (_, samples, channels) = format;
        if self.0.replace(format).is_none() {
            // The first frame of a file can hold a table instead of sound, behind the room
            // for what a decoder needs besides.
            let room = match (samples, channels) {
                (1152, 2) => 32,
                (576, 1) => 9,
                _ => 17,
            };
            let table = frame.get(4 + room..8 + room)?;
            if table == b"Xing" || table == b"Info" {
                return None;
            }
        }
        Some(Frame {
            bytes: Cow::Borrowed(frame),
            rate: format.0,
            samples: format.1,
            joins: false,
        })
    }

    fn describe(self, _: &[Sample]) -> Option<About> {
        let (_, unit, channels) = self.0?;
        Some(About {
            codec: Codec::Mp3,
            channels,
            unit,
            config: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Audio;
    use super::super::sound::parse;
    use super::super::ts::Pes;
    use super::*;

    fn frame(start: [u8; 4], size: usize) -> Vec<u8> {
        let mut frame = start.to_vec();
        frame.resize(size, 0x55);
        frame
    }

    fn open(bytes: Vec<u8>) -> Option<Audio> {
        let packet = Pes {
            pts: 0,
            dts: 0,
            times: 1,
            bytes,
        };
        parse(vec![packet], Mpeg::default(), true)
    }

    #[test]
    fn reads_every_version_of_layer_three() {
        for (start, size, expected) in [
            ([0xff, 0xfb, 0x90, 0x64], 417, (44_100, 2, 1152)),
            ([0xff, 0xfa, 0x92, 0x64], 418, (44_100, 2, 1152)),
            ([0xff, 0xfb, 0xe4, 0xc4], 960, (48_000, 1, 1152)),
            ([0xff, 0xf3, 0x80, 0xc4], 208, (22_050, 1, 576)),
            ([0xff, 0xe3, 0x18, 0xc4], 72, (8000, 1, 576)),
        ] {
            let audio = open(frame(start, size).repeat(3)).unwrap();
            assert_eq!((audio.rate, audio.channels, audio.unit), expected);
            assert_eq!((audio.codec, audio.config.len()), (Codec::Mp3, 0));
            assert_eq!(audio.samples.len(), 3);
            for (at, sample) in audio.samples.iter().enumerate() {
                assert_eq!(sample.bytes, frame(start, size));
                assert_eq!(
                    (sample.pts, sample.duration),
                    (at as u64 * u64::from(expected.2), expected.2)
                );
            }
        }
    }

    #[test]
    fn declines_other_layers_and_numbers_without_a_meaning() {
        // Layers I and II and none, the version that does not exist, no and any speed, and a
        // rate that is not in use.
        for start in [
            [0xff, 0xff, 0x90, 0x64],
            [0xff, 0xfd, 0x90, 0x64],
            [0xff, 0xf9, 0x90, 0x64],
            [0xff, 0xeb, 0x90, 0x64],
            [0xff, 0xfb, 0xf0, 0x64],
            [0xff, 0xfb, 0x00, 0x64],
            [0xff, 0xfb, 0x9c, 0x64],
            [0xfe, 0xfb, 0x90, 0x64],
        ] {
            assert!(open(frame(start, 417).repeat(3)).is_none(), "{start:?}");
        }
    }

    #[test]
    fn a_table_in_front_of_the_sound_is_not_played() {
        let start = [0xff, 0xfb, 0x90, 0x64];
        for name in [b"Xing", b"Info"] {
            let mut table = frame(start, 417);
            table[36..40].copy_from_slice(name);
            let audio = open([table, frame(start, 417).repeat(2)].concat()).unwrap();
            assert_eq!(audio.samples.len(), 2);
            assert_eq!(audio.samples[0].pts, 0);
        }
    }
}
