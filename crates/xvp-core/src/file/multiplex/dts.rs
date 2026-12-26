//! Find the frames of DTS: ETSI TS 102 114.

use crate::file::avi::frames::Frame;

/// As much as it takes to know a frame.
pub const HEAD: usize = 11;
/// What makes a frame better than any old decoder expects comes behind it.
const EXTENSION: u32 = 0x6458_2025;

/// Read the head of a frame. None if no frame begins here.
pub fn read(data: &[u8]) -> Option<Frame> {
    let data = data.first_chunk::<HEAD>()?;
    let mut bits = data[4..]
        .iter()
        .fold(0, |sum, &byte| sum << 8 | u64::from(byte));
    // They stand at the upper end.
    bits <<= 8;
    let mut take = |count: u32| {
        let value = (bits >> (64 - count)) as u32;
        bits <<= count;
        value
    };
    match u32::from_be_bytes(*data.first_chunk()?) {
        0x7ffe_8001 => {}
        EXTENSION => {
            // Its own number and that of the stream come first.
            take(8 + 2);
            let long = take(1) == 1;
            take(if long { 12 } else { 8 });
            return Some(Frame {
                size: take(if long { 20 } else { 16 }) + 1,
                extra: true,
                ..Frame::default()
            });
        }
        _ => return None,
    }
    // Whether it is a usual frame, and how many samples it lacks.
    take(1 + 5 + 1);
    let blocks = take(7) + 1;
    let size = take(14) + 1;
    let layout = take(6);
    const CHANNELS: [u32; 16] = [1, 2, 2, 2, 2, 3, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8];
    const RATES: [u32; 16] = [
        0, 8_000, 16_000, 32_000, 0, 0, 11_025, 22_050, 44_100, 0, 0, 12_000, 24_000, 48_000, 0, 0,
    ];
    let channels = *CHANNELS.get(layout as usize)?;
    let speed = take(4);
    let rate = *RATES.get(speed as usize).filter(|&&rate| rate > 0)?;
    take(5 + 5 + 3 + 1 + 1);
    let low = u32::from(matches!(take(2), 1 | 2));
    (blocks > 5 && size > 95).then(|| Frame {
        codec: "dts",
        size,
        samples: blocks * 32,
        rate,
        channels: channels + low,
        alike: speed << 8 | layout,
        ..Frame::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by FFmpeg: 5.1 channels at 48 kHz.
    const FRAME: [u8; HEAD] = [
        0x7f, 0xfe, 0x80, 0x01, 0xfc, 0x3c, 0x75, 0xb2, 0x76, 0xc0, 0x05,
    ];

    #[test]
    fn a_head_tells_what_is_in_the_frame() {
        let frame = read(&FRAME).unwrap();
        assert_eq!((frame.size, frame.samples), (1884, 512));
        assert_eq!((frame.rate, frame.channels), (48_000, 6));
        assert!(!frame.extra);
        for size in 0..HEAD {
            assert!(read(&FRAME[..size]).is_none());
        }
    }

    #[test]
    fn what_a_newer_decoder_adds_belongs_to_the_frame() {
        let mut data = [0x64, 0x58, 0x20, 0x25, 0, 0x04, 0x00, 0xff, 0xe0, 0, 0];
        let frame = read(&data).unwrap();
        assert!(frame.extra);
        assert_eq!(frame.size, 2048);
        // One with longer numbers.
        data[5..].copy_from_slice(&[0x20, 0x00, 0x0f, 0xff, 0xe0, 0]);
        assert_eq!(read(&data).unwrap().size, 32_768);
    }

    #[test]
    fn a_head_that_makes_no_sense_is_none() {
        // Another start, too few samples and bytes, a layout and a rate that nobody knows.
        for (at, value) in [(0, 0), (5, 0), (6, 0), (7, 0xbf), (8, 0x42)] {
            let mut data = FRAME;
            data[at] = value;
            assert!(read(&data).is_none(), "{at}");
        }
    }
}
