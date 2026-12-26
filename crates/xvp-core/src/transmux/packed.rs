//! Segments of plain sound, without a container. RFC 8216, section 3.4.

use super::sound::{Framing, parse, resume};
use super::ts::Pes;
use super::{Accepts, Fragment, MAX_ALONE, Past, aac, dolby, id3, join, mpeg, seconds};

/// Where the first frame has to start.
const WINDOW: usize = 64 * 1024;

/// Whether these are the first bytes of plain sound: frames of AAC, MP3, AC-3 or E-AC-3,
/// with or without an ID3 tag in front.
pub fn is_packed_audio(data: &[u8]) -> bool {
    id3::size(data).is_some()
        || starts(&aac::Adts::<true>::new(true), data)
        || starts(&mpeg::Mpeg::default(), data)
        || starts(&dolby::Dolby::new(Accepts::ALL), data)
}

// Whether a frame is here, with another behind it unless the data ends before.
fn starts<F: Framing>(framing: &F, data: &[u8]) -> bool {
    framing.header(data).is_some_and(|header| {
        let next = data.get(header.size..).unwrap_or_default();
        let follows = framing.header(next).map(|next| next.format) == Some(header.format);
        follows || next.len() < F::HEADER
    })
}

// Where the frames start.
fn find<F: Framing>(framing: &F, data: &[u8]) -> Option<usize> {
    if starts(framing, data) {
        return Some(0);
    }
    resume(framing, &data[..data.len().min(WINDOW)], None, false)
}

/// Convert a segment of plain sound, with an ID3 tag in front that states its time. The
/// caller gets AAC in any case, and the rest as far as it accepts that. It says what came
/// before, and gets that for the next segment.
pub fn packed_audio(data: &[u8], accepts: Accepts, past: &Past) -> Option<(Fragment, Past)> {
    // Frames of sound can lie in a transport stream too, but between other things.
    if data.len() > MAX_ALONE || data.first() == Some(&0x47) {
        return None;
    }
    let mut data = data;
    let mut time = None;
    while let Some(size) = id3::size(data) {
        time = time.or(id3::time(data.split_off(..size)?));
    }
    let adts = aac::Adts::<true>::new(true);
    let mpeg = mpeg::Mpeg::default();
    let dolby = dolby::Dolby::new(accepts);
    let places = [
        find(&adts, data),
        find(&mpeg, data).filter(|_| accepts.mp3),
        find(&dolby, data),
    ];
    let start = places.into_iter().flatten().min()?;
    let pts = time.unwrap_or_default();
    let packets = vec![Pes {
        pts,
        dts: pts,
        times: 1,
        bytes: data[start..].to_vec(),
    }];
    let mut audio = match places.iter().position(|place| *place == Some(start))? {
        0 => parse(packets, adts, true)?,
        1 => parse(packets, mpeg, true)?,
        _ => parse(packets, dolby, true)?,
    };
    let past = Past {
        layers: past.layers(Some(&mut audio)),
        ..Past::default()
    };
    let (bytes, changes) = join(Vec::new(), Some(audio), MAX_ALONE)?;
    let fragment = Fragment {
        bytes,
        origin: seconds(pts),
        timed: time.is_some(),
        changes,
    };
    Some((fragment, past))
}

#[cfg(test)]
mod tests {
    use super::super::id3::tests::tag;
    use super::*;
    use crate::fragment::Header;
    use crate::time::Time;

    fn open(data: &[u8], accepts: Accepts) -> Option<Fragment> {
        packed_audio(data, accepts, &Past::default()).map(|(made, _)| made)
    }

    const AAC: [u8; 9] = [0xff, 0xf1, 0x50, 0x40, 1, 0x3f, 0xfc, 0x17, 0x35];

    fn mp3() -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, 0x64];
        frame.resize(417, 0x55);
        frame
    }

    fn ac3() -> Vec<u8> {
        let mut frame = vec![0x0b, 0x77, 0, 0, 0x1e, 0x40, 0xe1];
        frame.resize(1792, 0x55);
        frame
    }

    #[test]
    fn a_tag_says_when_the_sound_starts() {
        for (frame, codec) in [(AAC.to_vec(), "aac"), (mp3(), "mp3"), (ac3(), "ac3")] {
            let film = [tag(900_000), frame.repeat(5)].concat();
            assert!(is_packed_audio(&film) && is_packed_audio(&frame));
            let made = open(&film, Accepts::ALL).unwrap();
            assert_eq!((made.origin, made.timed), (10., true));
            let header = Header::read(&made.bytes).unwrap();
            assert_eq!(header.tracks()[0].codec, codec);
            let samples = header.samples(&made.bytes).unwrap();
            assert_eq!(samples.len(), 5);
            assert_eq!(samples[0].present, Time::from_millis(10_000));
            assert!(samples.iter().all(|sample| sample.key));
        }
    }

    #[test]
    fn sound_without_a_time_starts_at_zero_and_says_so() {
        let made = open(&AAC.repeat(5), Accepts::ALL).unwrap();
        assert_eq!((made.origin, made.timed), (0., false));
        // The first tag with a time counts.
        let other = b"ID3\x04\0\0\0\0\0\x03abc";
        let film = [&other[..], &tag(90_000), &tag(5), &AAC.repeat(5)].concat();
        let made = open(&film, Accepts::ALL).unwrap();
        assert_eq!((made.origin, made.timed), (1., true));
        // The end of a frame from the segment before.
        let film = [&tag(90_000), &AAC[4..], &AAC.repeat(5)].concat();
        assert!(open(&film, Accepts::ALL).is_some());
    }

    #[test]
    fn a_clock_near_its_end_goes_on() {
        let film = [tag((1 << 33) - 1), AAC.repeat(9)].concat();
        let made = open(&film, Accepts::ALL).unwrap();
        let samples = Header::read(&made.bytes).unwrap().samples(&made.bytes);
        let samples = samples.unwrap();
        assert!(samples.is_sorted_by_key(|sample| sample.present));
        assert!((made.origin - 95_443.717_678).abs() < 1e-6);
    }

    #[test]
    fn a_device_gets_only_what_it_decodes() {
        assert!(open(&AAC.repeat(5), Accepts::default()).is_some());
        for frame in [mp3(), ac3()] {
            assert!(open(&frame.repeat(5), Accepts::default()).is_none());
        }
    }

    #[test]
    fn other_data_is_no_sound() {
        let film = include_bytes!("../../tests/damaged/samples/broadcast.ts");
        for data in [
            &film[..],
            b"WEBVTT\n\n",
            b"\0\0\0\x08moof",
            b"ID3",
            b"",
            &[0xff; 99],
        ] {
            assert!(!is_packed_audio(data));
            assert!(open(data, Accepts::ALL).is_none());
        }
        assert!(open(&tag(90_000), Accepts::ALL).is_none());
        // A tag that says it is longer than all there is.
        let mut endless = tag(90_000);
        endless[6..10].fill(0x7f);
        assert!(open(&[endless, AAC.repeat(5)].concat(), Accepts::ALL).is_none());
    }
}
