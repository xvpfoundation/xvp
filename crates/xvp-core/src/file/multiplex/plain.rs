//! Sound without compression, as discs have it. The highest byte of a sample comes first.
//!
//! On a Blu-ray disc, a few samples stand behind a header that says what they are and how
//! many bytes they take. So they are read like a frame of any other codec. On a DVD, each
//! packet of the file has such a header, and the rest of the packet is all samples.

use super::timeline::SECOND;
use crate::file::avi::frames::Frame;

/// As much as it takes to know the samples behind it on a Blu-ray disc.
pub const HEAD: usize = 4;
/// Samples that nobody can play as they are. More than two channels have an order of their
/// own, and an odd number of them is filled up.
pub const MIXED: &str = "pcm_bluray";

/// Read what stands in front of some samples on a Blu-ray disc. None if there is no such
/// header.
pub fn read(data: &[u8]) -> Option<Frame> {
    let &[high, low, shape, depth, ..] = data else {
        return None;
    };
    let rate = match shape & 15 {
        1 => 48_000,
        4 => 96_000,
        5 => 192_000,
        _ => return None,
    };
    const CHANNELS: [u32; 12] = [0, 1, 0, 2, 3, 3, 4, 4, 5, 6, 7, 8];
    let channels = *CHANNELS.get(usize::from(shape >> 4))?;
    let bytes = match depth >> 6 {
        1 => 2,
        3 => 3,
        _ => return None,
    };
    let size = u32::from(u16::from_be_bytes([high, low]));
    let moment = channels.next_multiple_of(2) * bytes;
    (channels > 0 && size > 0 && size.is_multiple_of(moment)).then(|| Frame {
        codec: match (channels, bytes) {
            (2, 2) => "pcm_s16be",
            (2, _) => "pcm_s24be",
            _ => MIXED,
        },
        size: size + HEAD as u32,
        samples: size / moment,
        rate,
        channels,
        head: HEAD as u32,
        // Samples of another kind would only be noise.
        config: Some([shape, depth >> 6]),
        alike: u32::from(shape) << 2 | u32::from(depth >> 6),
        ..Frame::default()
    })
}

/// Samples of 16 bits, as a DVD has them for one channel or two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Samples {
    rate: u32,
    channels: u32,
}

impl Samples {
    /// What stands in front of them in a packet, from the number of the stream on.
    pub const FRONT: usize = 7;

    /// Read that. None if they are of another kind. Those with more bits have the lower ones
    /// in another place.
    pub fn read(front: &[u8]) -> Option<Self> {
        const RATES: [u32; 4] = [48_000, 96_000, 44_100, 32_000];
        let &[_, _, _, _, _, shape, _] = front else {
            return None;
        };
        let channels = u32::from(shape & 7) + 1;
        let rate = *RATES.get(usize::from(shape >> 4))?;
        (channels <= 2).then_some(Self { rate, channels })
    }

    // Bytes of one sample for each channel.
    fn moment(self) -> usize {
        2 * self.channels as usize
    }

    /// As many of these bytes as are whole samples.
    pub fn whole(self, data: &[u8]) -> &[u8] {
        let size = data.len() - data.len() % self.moment();
        data.get(..size).unwrap_or_default()
    }

    /// The samples come in units of 1/600 second, which begin anywhere in a packet. The time
    /// that the packet states is that of the first one. So many ticks earlier is the first
    /// sample heard.
    pub fn early(self, front: &[u8]) -> u64 {
        let &[_, _, high, low, ..] = front else {
            return 0;
        };
        // Counted from the second byte of this number, with three more in front of the samples.
        let bytes = usize::from(u16::from_be_bytes([high, low])).saturating_sub(4);
        let rate = u64::from(self.rate);
        // Half a tick is rounded down, so that the time itself is rounded up.
        ((bytes / self.moment()) as u64 * SECOND as u64 + (rate - 1) / 2) / rate
    }

    /// All of these samples together. None if there is not one.
    pub fn frame(self, data: &[u8]) -> Option<Frame> {
        let size = self.whole(data).len();
        (size > 0).then(|| Frame {
            codec: "pcm_s16be",
            size: size as u32,
            samples: (size / self.moment()) as u32,
            rate: self.rate,
            channels: self.channels,
            ..Frame::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_tells_how_the_samples_behind_it_are_stored() {
        // Stereo of 16 bits at 48 kHz, for 5 ms, and the same with 24 bits at 192 kHz.
        let frame = read(&[0x03, 0xc0, 0x31, 0x40]).unwrap();
        assert_eq!((frame.codec, frame.size, frame.head), ("pcm_s16be", 964, 4));
        assert_eq!(
            (frame.samples, frame.rate, frame.channels),
            (240, 48_000, 2)
        );
        let frame = read(&[0x16, 0x80, 0x35, 0xc0]).unwrap();
        assert_eq!(
            (frame.codec, frame.samples, frame.rate),
            ("pcm_s24be", 960, 192_000)
        );
        // 5.1 channels, and one that is filled up to two.
        let frame = read(&[0x0b, 0x40, 0x91, 0x40]).unwrap();
        assert_eq!(
            (frame.codec, frame.channels, frame.samples),
            (MIXED, 6, 240)
        );
        let frame = read(&[0x03, 0xc0, 0x11, 0x40]).unwrap();
        assert_eq!(
            (frame.codec, frame.channels, frame.samples),
            (MIXED, 1, 240)
        );
        // No samples, half of one, and rates, channels and sizes that nobody knows.
        for head in [
            [0, 0, 0x31, 0x40],
            [0x03, 0xc2, 0x31, 0x40],
            [0x03, 0xc0, 0x32, 0x40],
            [0x03, 0xc0, 0x21, 0x40],
            [0x03, 0xc0, 0xc1, 0x40],
            [0x03, 0xc0, 0x31, 0],
            [0x03, 0xc0, 0x31, 0x80],
        ] {
            assert!(read(&head).is_none(), "{head:x?}");
        }
        assert!(read(&[0x03, 0xc0, 0x31]).is_none());
    }

    #[test]
    fn a_packet_of_a_dvd_says_when_its_first_sample_is_heard() {
        // The first unit that begins here lies 40 bytes behind the header.
        let front = |shape| [0xa0, 7, 0, 44, 0, shape, 0x80];
        for (shape, rate, channels, early) in [
            (0x01, 48_000, 2, 19),
            (0x00, 48_000, 1, 37),
            (0x11, 96_000, 2, 9),
            (0x21, 44_100, 2, 20),
            (0x31, 32_000, 2, 28),
        ] {
            let samples = Samples::read(&front(shape)).unwrap();
            assert_eq!(samples, Samples { rate, channels });
            assert_eq!(samples.early(&front(shape)), early, "{shape:x}");
        }
        // 20 and 24 bits, and three channels.
        for shape in [0x41, 0x81, 0xc1, 0x02, 0x07] {
            assert!(Samples::read(&front(shape)).is_none(), "{shape:x}");
        }
        assert!(Samples::read(&front(1)[..6]).is_none());
        // None begins here.
        let samples = Samples::read(&front(1)).unwrap();
        assert_eq!(samples.early(&[0xa0, 0, 0, 0, 0, 1, 0x80]), 0);
    }

    #[test]
    fn half_a_sample_is_left_out() {
        let samples = Samples {
            rate: 48_000,
            channels: 2,
        };
        assert_eq!(samples.whole(&[1; 11]), [1; 8]);
        let frame = samples.frame(&[1; 11]).unwrap();
        assert_eq!((frame.size, frame.samples), (8, 2));
        assert!(samples.frame(&[1; 3]).is_none());
    }
}
