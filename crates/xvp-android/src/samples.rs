//! Decoded sound, in one of the two forms that a sound device takes.

use xvp_core::speakers::Speakers;
use xvp_core::time::Timescale;
use xvp_native::render::{self, Depth};

/// How a sample is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    /// A whole number of so many bytes, the lowest one first.
    Little(usize),
    /// The same with the highest one first.
    Big(usize),
    /// One byte, where 128 is silence.
    Byte,
    /// A number with decimals and four bytes, the lowest one first.
    Real,
    /// The same with the highest one first.
    RealBig,
    /// The same with eight bytes, the lowest one first.
    Double,
    /// The same with the highest one first.
    DoubleBig,
    /// One byte, as telephones in Europe have it.
    ALaw,
    /// One byte, as telephones in America have it.
    MuLaw,
}

impl Coding {
    /// The coding of a track without compression, by FFmpeg's name.
    pub fn of_track(codec: &str) -> Option<Self> {
        Some(match codec {
            "pcm_u8" => Self::Byte,
            "pcm_s8" => Self::Little(1),
            "pcm_s16le" => Self::Little(2),
            "pcm_s24le" => Self::Little(3),
            "pcm_s32le" => Self::Little(4),
            "pcm_s16be" => Self::Big(2),
            "pcm_s24be" => Self::Big(3),
            "pcm_s32be" => Self::Big(4),
            "pcm_f32le" => Self::Real,
            "pcm_f32be" => Self::RealBig,
            "pcm_f64le" => Self::Double,
            "pcm_f64be" => Self::DoubleBig,
            "pcm_alaw" => Self::ALaw,
            "pcm_mulaw" => Self::MuLaw,
            _ => return None,
        })
    }

    /// What a decoder of the device gives out, as an `AudioFormat` names it. A decoder that
    /// says nothing means the first one.
    pub fn of_decoder(encoding: i32) -> Option<Self> {
        Some(match encoding {
            0 | 2 => Self::Little(2),
            3 => Self::Byte,
            4 => Self::Real,
            21 => Self::Little(3),
            22 => Self::Little(4),
            _ => return None,
        })
    }

    /// Bytes of one sample.
    pub fn size(self) -> usize {
        match self {
            Self::Little(size) | Self::Big(size) => size,
            Self::Byte | Self::ALaw | Self::MuLaw => 1,
            Self::Real | Self::RealBig => 4,
            Self::Double | Self::DoubleBig => 8,
        }
    }

    /// The form that keeps all of it.
    pub fn depth(self) -> Depth {
        match self {
            Self::Little(1 | 2) | Self::Big(1 | 2) | Self::Byte | Self::ALaw | Self::MuLaw => {
                Depth::Short
            }
            _ => Depth::Float,
        }
    }

    /// The samples in the form of [`Self::depth`]. What is left of a sample at the end is
    /// left out.
    pub fn convert(self, bytes: &[u8]) -> Vec<u8> {
        fn short(bytes: &[u8], size: usize, read: impl Fn(&[u8]) -> i16) -> Vec<u8> {
            let samples = bytes.chunks_exact(size);
            samples.flat_map(|one| read(one).to_ne_bytes()).collect()
        }
        fn real(bytes: &[u8], size: usize, read: impl Fn(&[u8]) -> f32) -> Vec<u8> {
            let samples = bytes.chunks_exact(size);
            samples.flat_map(|one| read(one).to_ne_bytes()).collect()
        }
        /// The value of a whole number, as if it had 32 bits.
        fn whole<'a>(highest_first: impl Iterator<Item = &'a u8>) -> f32 {
            let mut all = [0; 4];
            for (to, from) in all.iter_mut().zip(highest_first) {
                *to = *from;
            }
            i32::from_be_bytes(all) as f32 / 2_147_483_648.
        }
        fn eight(one: &[u8]) -> [u8; 8] {
            one.try_into().unwrap_or_default()
        }
        match self {
            // This is nearly all sound that there is, and nothing has to change.
            Self::Little(2) if cfg!(target_endian = "little") => {
                bytes[..bytes.len() / 2 * 2].to_vec()
            }
            Self::Real if cfg!(target_endian = "little") => bytes[..bytes.len() / 4 * 4].to_vec(),
            Self::Little(1) => short(bytes, 1, |one| i16::from(one[0].cast_signed()) << 8),
            Self::Little(2) => short(bytes, 2, |one| i16::from_le_bytes([one[0], one[1]])),
            Self::Big(1) => Self::Little(1).convert(bytes),
            Self::Big(2) => short(bytes, 2, |one| i16::from_be_bytes([one[0], one[1]])),
            Self::Byte => short(bytes, 1, |one| (i16::from(one[0]) - 128) << 8),
            Self::ALaw => short(bytes, 1, |one| a_law(one[0])),
            Self::MuLaw => short(bytes, 1, |one| mu_law(one[0])),
            Self::Little(size) => real(bytes, size, |one| whole(one.iter().rev())),
            Self::Big(size) => real(bytes, size, |one| whole(one.iter())),
            Self::Real => real(bytes, 4, |one| {
                f32::from_le_bytes([one[0], one[1], one[2], one[3]])
            }),
            Self::RealBig => real(bytes, 4, |one| {
                f32::from_be_bytes([one[0], one[1], one[2], one[3]])
            }),
            Self::Double => real(bytes, 8, |one| f64::from_le_bytes(eight(one)) as f32),
            Self::DoubleBig => real(bytes, 8, |one| f64::from_be_bytes(eight(one)) as f32),
        }
    }
}

/// ITU-T G.711.
fn a_law(byte: u8) -> i16 {
    let byte = byte ^ 0x55;
    let (step, part) = (byte >> 4 & 7, i16::from(byte & 15) << 4 | 8);
    let size = match step {
        0 => part,
        _ => (part | 0x100) << (step - 1),
    };
    if byte & 0x80 == 0 { -size } else { size }
}

/// ITU-T G.711.
fn mu_law(byte: u8) -> i16 {
    let byte = !byte;
    let size = ((i16::from(byte & 15) << 3 | 0x84) << (byte >> 4 & 7)) - 0x84;
    if byte & 0x80 == 0 { size } else { -size }
}

/// Which speakers the channels are for, in the numbers of an `AudioFormat`. `stated` is what
/// a decoder says about it, or zero.
pub fn speakers(codec: &str, channels: u32, stated: u32) -> u32 {
    // Some decoders use the numbers that Android has inside. They begin two bits earlier, at
    // the ones that apps do not have.
    let stated = if stated & 3 == 0 { stated } else { stated << 2 };
    if stated.count_ones() == channels {
        return stated;
    }
    let usual = Speakers::usual(codec, channels as usize);
    usual.map_or(0, |speakers| places(speakers.places()))
}

/// The numbers of an `AudioFormat` for places in the order of WAV files. The first 18 are
/// the same but for two bits, and none of the others has a speaker of its own on every
/// device.
pub fn places(places: u64) -> u32 {
    if places < 1 << 18 {
        (places as u32) << 2
    } else {
        0
    }
}

/// How sound of a decoder lies in memory. None if that makes no sense.
pub fn shape(rate: u32, channels: u32, speakers: u32, depth: Depth) -> Option<render::Shape> {
    // More than any device or file has.
    let is_possible = (4_000..=768_000).contains(&rate) && (1..=24).contains(&channels);
    Some(render::Shape {
        rate: Timescale::new(rate).filter(|_| is_possible)?,
        channels,
        speakers,
        depth,
    })
}

/// Some decoders give the channels in the order that Vorbis has: the left, the center, the
/// right, the sides, the back, and the low sounds last. For each channel this says where it
/// comes from. None if nothing has to move.
pub fn vorbis_order(channels: u32) -> Option<&'static [usize]> {
    Some(match channels {
        3 => &[0, 2, 1],
        5 => &[0, 2, 1, 3, 4],
        6 => &[0, 2, 1, 5, 3, 4],
        7 => &[0, 2, 1, 6, 5, 3, 4],
        8 => &[0, 2, 1, 7, 5, 6, 3, 4],
        _ => return None,
    })
}

/// Put the channels of all frames in another order.
pub fn reorder(bytes: &mut [u8], sample: usize, order: &[usize]) {
    let mut frame = vec![0; sample * order.len()];
    for part in bytes.chunks_exact_mut(frame.len()) {
        frame.copy_from_slice(part);
        for (to, &from) in part.chunks_exact_mut(sample).zip(order) {
            to.copy_from_slice(&frame[from * sample..][..sample]);
        }
    }
}

/// Weave the samples of all channels together, for a device that wants one frame after the
/// other.
pub fn weave<'a>(channels: impl Iterator<Item = &'a [f32]> + Clone, length: usize) -> Vec<u8> {
    let frames = (0..length).flat_map(|at| {
        let samples = channels.clone().map(move |channel| channel.get(at));
        samples.flat_map(|sample| sample.copied().unwrap_or(0.).to_ne_bytes())
    });
    frames.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shorts(bytes: &[u8]) -> Vec<i16> {
        let (pairs, _) = bytes.as_chunks();
        pairs.iter().map(|&pair| i16::from_ne_bytes(pair)).collect()
    }

    fn reals(bytes: &[u8]) -> Vec<f32> {
        let (fours, _) = bytes.as_chunks();
        fours.iter().map(|&four| f32::from_ne_bytes(four)).collect()
    }

    #[test]
    fn every_coding_keeps_the_sound() {
        let short = |codec: &str, bytes: &[u8]| {
            let coding = Coding::of_track(codec).unwrap();
            assert_eq!(coding.depth(), Depth::Short, "{codec}");
            shorts(&coding.convert(bytes))
        };
        assert_eq!(short("pcm_s16le", &[0, 0x40, 0, 0xc0, 9]), [16384, -16384]);
        assert_eq!(short("pcm_s16be", &[0x40, 0, 0xc0, 0]), [16384, -16384]);
        assert_eq!(short("pcm_u8", &[128, 255, 0]), [0, 32512, -32768]);
        assert_eq!(short("pcm_s8", &[0, 127, 128]), [0, 32512, -32768]);
        let real = |codec: &str, bytes: &[u8]| {
            let coding = Coding::of_track(codec).unwrap();
            assert_eq!(coding.depth(), Depth::Float, "{codec}");
            reals(&coding.convert(bytes))
        };
        assert_eq!(real("pcm_s24le", &[0, 0, 0x40, 0, 0, 0x80]), [0.5, -1.]);
        assert_eq!(real("pcm_s24be", &[0x40, 0, 0, 0x80, 0, 0]), [0.5, -1.]);
        assert_eq!(real("pcm_s32le", &[0, 0, 0, 0x40]), [0.5]);
        assert_eq!(real("pcm_s32be", &[0x40, 0, 0, 0]), [0.5]);
        assert_eq!(real("pcm_f32le", &0.25_f32.to_le_bytes()), [0.25]);
        assert_eq!(real("pcm_f32be", &0.25_f32.to_be_bytes()), [0.25]);
        assert_eq!(real("pcm_f64le", &0.25_f64.to_le_bytes()), [0.25]);
        assert_eq!(real("pcm_f64be", &0.25_f64.to_be_bytes()), [0.25]);
        assert_eq!(Coding::of_track("aac"), None);
    }

    #[test]
    fn telephones_sound_as_the_standard_says() {
        // The quietest and the loudest of each sign, by the tables of G.711.
        let a = [0xd5, 0x55, 0xaa, 0x2a].map(a_law);
        assert_eq!(a, [8, -8, 32256, -32256]);
        let mu = [0xff, 0x7f, 0x80, 0].map(mu_law);
        assert_eq!(mu, [0, 0, 32124, -32124]);
        // Every value of a sign is larger than the one before.
        let sizes: Vec<_> = (0..128).map(|byte| mu_law(255 - byte)).collect();
        assert!(sizes.is_sorted());
        let sizes: Vec<_> = (0..128).map(|byte| a_law((byte | 0x80) ^ 0x55)).collect();
        assert!(sizes.is_sorted());
    }

    #[test]
    fn channels_go_to_their_speakers() {
        // Stereo and 5.1 in the numbers of `AudioFormat`.
        assert_eq!(speakers("aac", 2, 0), 0xc);
        assert_eq!(speakers("aac", 6, 0), 0xfc);
        assert_eq!(speakers("aac", 1, 0), 0x10);
        assert_eq!(speakers("aac", 8, 0), 0x18fc);
        // What a decoder says counts, in either way of counting.
        assert_eq!(speakers("aac", 1, 0x4), 0x4);
        assert_eq!(speakers("aac", 2, 0x3), 0xc);
        // But not if it is about another number of channels.
        assert_eq!(speakers("aac", 6, 0xc), 0xfc);
        // Nobody knows where eleven channels go.
        assert_eq!(speakers("aac", 11, 0), 0);
    }

    #[test]
    fn channels_change_their_order() {
        let frame: Vec<u8> = (0..6).flat_map(|channel| [channel, 10 + channel]).collect();
        let mut two = [frame.clone(), frame].concat();
        reorder(&mut two, 2, vorbis_order(6).unwrap());
        let expected = [0, 10, 2, 12, 1, 11, 5, 15, 3, 13, 4, 14];
        assert_eq!(two, [expected, expected].concat());
        assert_eq!(vorbis_order(2), None);
        // Every channel is used once.
        for channels in 3..=8 {
            let mut order = vorbis_order(channels).unwrap_or(&[0, 1, 2, 3]).to_vec();
            order.sort_unstable();
            assert_eq!(order, (0..channels as usize).collect::<Vec<_>>());
        }
    }

    #[test]
    fn channels_are_woven_together() {
        let channels = [&[1., 2.][..], &[3.]];
        let woven = weave(channels.into_iter(), 2);
        assert_eq!(reals(&woven), [1., 3., 2., 0.]);
    }
}
