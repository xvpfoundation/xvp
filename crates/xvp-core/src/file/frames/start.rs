//! Where the sound begins, and whether there is any.
//!
//! Most of these formats have no name at the start, only heads of a few fixed bits. Other
//! bytes look like that as well, so it takes several frames that follow each other, or one
//! that is as long as the file. Where something else comes first, it takes many of them, and
//! that must not be the start of a format that can hold sound.

use super::head::{HEAD, Sound};
use super::tags;
use crate::file::id3::Id3;

/// As much of a file as it takes to be sure, unless something else comes first.
pub const ENOUGH: usize = 32 * 1024;
/// How many frames have to follow each other.
const ROW: usize = 4;
/// How far to look for the first frame. A file can begin in the middle of one, or with the
/// rest of a tag. Other players go as far as this.
const MAX_REST: usize = 32 * 1024;
/// How many zeros can stand in front of that.
const MAX_ZEROS: usize = 64 * 1024;
/// How far frames have to reach where nothing else says that there are some.
const PROOF: usize = 64 * 1024;
/// How many heads to look at before giving up.
const PATIENCE: usize = 200_000;

/// The start of a file, or what follows on a tag.
#[derive(Clone, Copy)]
pub struct Start<'a> {
    pub data: &'a [u8],
    /// Whether the file ends with these bytes.
    pub last: bool,
    /// Whether a tag stands in front of them.
    pub tagged: bool,
}

/// Whether a file that begins like this holds nothing but sound. If its tag goes on, that
/// takes a further look.
pub fn is(bytes: &[u8], size: u64) -> bool {
    let (mut data, mut at) = (bytes, 0);
    while let Some(tag) = Id3::new(data, at) {
        let enough = tag.end.saturating_add(ENOUGH as u64).min(size);
        let rest = usize::try_from(tag.end - at).ok();
        let rest = rest.and_then(|rest| data.get(rest..));
        let Some(rest) = rest.filter(|_| enough <= bytes.len() as u64) else {
            return tag.end < size;
        };
        (data, at) = (rest, tag.end);
    }
    let start = Start {
        data,
        last: bytes.len() as u64 == size,
        tagged: at > 0,
    };
    start.find().is_some()
}

impl Start<'_> {
    /// Where the first frame lies, and what it is.
    pub fn find(&self) -> Option<(usize, Sound)> {
        if let Some((at, sound)) = Sound::speech(self.data) {
            return sound.read(self.data.get(at..)?).map(|_| (at, sound));
        }
        let mut patience = PATIENCE;
        if let Some(sound) = Sound::new(self.data) {
            let row = self.row(&sound, 0, &mut patience);
            // The shortest file is a single frame, if that fits into it.
            if row.is_enough() || row.fits && !is_foreign(self.data) {
                return Some((0, sound));
            }
        }
        if !self.tagged && is_foreign(self.data) {
            return None;
        }
        let zeros = self.data.iter().take_while(|&&byte| byte == 0).count();
        if zeros > MAX_ZEROS {
            return None;
        }
        (zeros..zeros + MAX_REST).find_map(|at| {
            let sound = Sound::new(self.data.get(at..)?)?;
            let row = self.row(&sound, at, &mut patience);
            let proven = if self.tagged {
                row.is_enough()
            } else {
                row.count >= ROW && (row.ends || row.length >= PROOF)
            };
            proven.then_some((at, sound))
        })
    }

    /// The frames that follow each other from a place on.
    fn row(&self, sound: &Sound, from: usize, patience: &mut usize) -> Row {
        let (mut at, mut count) = (from, 0);
        let more = loop {
            let rest = self.data.get(at..).unwrap_or_default();
            let frame = sound
                .read(rest)
                .filter(|_| *patience > 0 && at - from < PROOF);
            let Some(frame) = frame else {
                break rest;
            };
            *patience -= 1;
            at += frame.size as usize;
            count += 1;
        };
        let tagged = tags::size(more).is_some();
        Row {
            count,
            length: at - from,
            // The last frame can lack its end, or nearly all of it.
            ends: self.last && (more.len() < HEAD || tagged),
            fits: self.last && (at == self.data.len() || tagged),
        }
    }
}

/// Frames that follow each other.
struct Row {
    count: usize,
    /// How long they are together.
    length: usize,
    /// Whether nothing but tags comes behind them.
    ends: bool,
    /// The same if none of them lacks a part.
    fits: bool,
}

impl Row {
    /// Whether these are as many as it takes, or all that a short file has.
    fn is_enough(&self) -> bool {
        self.count >= ROW || self.count >= 2 && self.ends
    }
}

/// Whether a file begins like one of another format. Many of those can hold sound, and its
/// frames can even lie in a row there.
fn is_foreign(data: &[u8]) -> bool {
    const NAMES: [&[u8]; 31] = [
        b"RIFF",
        b"RIFX",
        b"RF64",
        b"BW64",
        b"FORM",
        b"caff",
        b"fLaC",
        b"OggS",
        b"FLV",
        b"FWS",
        b"CWS",
        b"ZWS",
        b"GIF8",
        b"\x89PNG",
        b"\xff\xd8\xff",
        b"BM",
        b"PK",
        b"%PDF",
        b"\x1f\x8b",
        b"MThd",
        b"\x7fELF",
        b"MZ",
        b"Rar!",
        b"7z",
        b"\x1a\x45\xdf\xa3",
        b"\x30\x26\xb2\x75",
        b"\x06\x0e\x2b\x34",
        b".RMF",
        b"\0\0\x01",
        b"\0\0\0\x01",
        // The mark of a text in UTF-16.
        b"\xff\xfe",
    ];
    /// A packet of a transport stream, and one with its time in front.
    const PACKETS: [usize; 2] = [188, 192];
    let is_letter = |byte: &u8| matches!(byte, b'\t'..=b'\r' | b' '..=b'~');
    let first = data.get(..16).unwrap_or(data);
    // Encoders fill up their frames with a letter as well.
    let differs = |byte: &u8| !first.starts_with(&[*byte]);
    let is_text = first.iter().all(is_letter) && first.iter().any(differs);
    let packets = |&size: &usize| {
        let mut starts = 0..size;
        starts.any(|at| (0..8).all(|count| data.get(at + count * size) == Some(&b'G')))
    };
    NAMES.iter().any(|name| data.starts_with(name))
        // The boxes of a movie have their name behind their length.
        || data.get(4..8).is_some_and(|name| name.iter().all(u8::is_ascii_lowercase))
        || data.get(257..262) == Some(b"ustar")
        || is_text
        || PACKETS.iter().any(packets)
}

#[cfg(test)]
mod tests {
    use super::super::tail::tests::old;
    use super::super::tests::{adts, enhanced, frame, mp3, noise, open, steady};
    use super::*;
    use crate::file::id3::tests::{entry, tag};

    /// Sound that would be enough for any file.
    fn sound() -> Vec<u8> {
        steady(400).concat()
    }

    fn known(bytes: &[u8]) -> bool {
        let known = is(bytes, bytes.len() as u64);
        assert_eq!(known, open(bytes).is_some());
        known
    }

    #[test]
    fn a_few_frames_are_enough_right_at_the_start() {
        for count in 2..6 {
            assert!(known(&steady(count).concat()), "{count}");
        }
        // Two are not enough if something else follows.
        for count in 2..6 {
            let bytes = [steady(count).concat(), vec![0; 5000]].concat();
            assert_eq!(known(&bytes), count > 3, "{count}");
        }
        // The last frame can be cut off, even in its head.
        let bytes = steady(3).concat();
        for end in [bytes.len() - 1, 418 * 2 + 9, 418 * 2 + 3] {
            assert!(known(&bytes[..end]), "{end}");
        }
        // Everything else says the same as each of the others.
        let mut mixed = steady(3);
        mixed.insert(1, frame(&[0xff, 0xfb, 0x94, 0x40]));
        assert!(!known(&mixed.concat()));
    }

    #[test]
    fn a_single_frame_is_a_file_if_that_fits() {
        for frame in [mp3(9, false), adts(&noise(300, 1)), enhanced(0, 0, 600)] {
            assert!(known(&frame));
            assert!(known(&[&frame[..], &old("Ode", "Ada", 1)].concat()));
            // One that is too long or too short could be anything.
            assert!(!known(&frame[..frame.len() - 1]));
            assert!(!known(&[&frame[..], &[0]].concat()));
            assert!(!known(&[&[0], &frame[..]].concat()));
        }
        // Text can begin like a frame of layer I, and this one is just as long.
        let text = "\u{feff}#EXTM3U\r\nhttp://a.test/song.mp3\r\n\r\n".encode_utf16();
        let text: Vec<_> = text.flat_map(u16::to_le_bytes).collect();
        assert_eq!(Sound::new(&text).unwrap().codec, "mp1");
        assert!(!known(&text));
    }

    #[test]
    fn sound_can_begin_with_the_rest_of_something() {
        // The end of a frame, or of a tag that somebody cut badly.
        for rest in [
            vec![0x55; 300],
            noise(4000, 1),
            noise(30_000, 1),
            vec![0; 40_000],
            // Nearly the start of a film.
            [&[0; 13][..], &[1, 0xdd]].concat(),
        ] {
            assert!(known(&[rest, sound()].concat()));
        }
        // That takes many frames, unless there is nothing but frames.
        let rest = noise(500, 1);
        assert!(known(&[&rest[..], &steady(10).concat()].concat()));
        let other = [&rest[..], &steady(100).concat(), &[0; 5000]].concat();
        assert!(!known(&other));
        assert!(!known(&[&rest[..], &steady(3).concat()].concat()));
        // Nobody looks for it far behind.
        assert!(!known(&[noise(40_000, 1), sound()].concat()));
        assert!(!known(&[vec![0; 70_000], sound()].concat()));
        // Behind a tag there can only be sound.
        let title = tag(3, 0, &[entry(3, "TIT2", b"\0Ode")]);
        assert!(known(
            &[&title[..], &rest, &steady(5).concat(), &[0; 5000]].concat()
        ));
        assert!(!known(&[&title[..], &noise(50_000, 2)].concat()));
        assert!(!known(&title));
    }

    #[test]
    fn other_files_stay_unknown_even_with_sound_in_them() {
        let text = "Nothing here is sound, and nobody should hear it.\n".repeat(900);
        let html = format!("<!DOCTYPE html>\n<html><body>{text}</body></html>");
        let wave = |tag: u8| [b"RIFF\0\0\x01\0WAVEfmt \x1e\0\0\0", &[tag, 0, 2, 0][..]].concat();
        let film = b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41\0\0\0\x08mdat";
        // A stream that everybody can join has the same letter every 188 bytes.
        let packets = |size: usize| {
            let sound = sound();
            let each = sound.chunks(size - 4).map(|part| {
                let mut packet = [b"G\x41\0\x10", part].concat();
                packet.resize(size, 0xff);
                packet
            });
            each.collect::<Vec<_>>().concat()
        };
        let timed = packets(188)
            .chunks(188)
            .flat_map(|packet| [b"\0\0\0\0", packet].concat())
            .collect();
        for (name, start) in [
            ("text", text.as_bytes().to_vec()),
            (
                "a letter",
                b"Here is the song that you asked for:\n".to_vec(),
            ),
            ("a page", html.into_bytes()),
            (
                "a picture",
                b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0".to_vec(),
            ),
            ("another picture", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec()),
            ("an archive", b"PK\x03\x04\x14\0\0\0\x08\0song.mp3".to_vec()),
            ("another archive", [&[0; 257][..], b"ustar\x0000"].concat()),
            ("a recording", wave(0x55)),
            ("plain sound", wave(1)),
            ("a film", film.to_vec()),
            (
                "an old film",
                b"\0\0\x01\xba\x44\0\x04\0\x04\x01\0\0\x03\xf8".to_vec(),
            ),
            ("pictures", b"\0\0\0\x01\x67\x64\0\x28".to_vec()),
            (
                "a film for browsers",
                b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec(),
            ),
            ("sound in pages", b"OggS\0\x02\0\0\0\0\0\0\0\0".to_vec()),
            ("sound without loss", b"fLaC\0\0\0\x22".to_vec()),
            ("notes", b"MThd\0\0\0\x06\0\x01".to_vec()),
            ("a book", b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec()),
            ("a stream", packets(188)),
            ("a short stream", packets(188)[..10 * 188].to_vec()),
            ("a stream from a disc", timed),
            ("nothing", vec![0; 100_000]),
            ("nonsense", noise(200_000, 1)),
        ] {
            assert!(!known(&start), "{name}");
            // Even if the frames in there lie in a row.
            let bytes = [&start[..], &sound()].concat();
            assert!(!known(&bytes) || name == "nothing", "{name} with sound");
        }
    }

    #[test]
    fn noise_is_never_taken_for_sound() {
        for seed in 0..40 {
            let bytes = noise(100_000, seed);
            assert!(!known(&bytes), "{seed}");
            // Not even if it begins like a frame.
            for head in [[0xff, 0xfb, 0x90, 0x40], [0xff, 0xf1, 0x50, 0x80]] {
                let bytes = [&head[..], &bytes].concat();
                assert!(!known(&bytes), "{seed} {head:?}");
            }
        }
    }

    #[test]
    fn a_speed_without_a_number_stays_unknown() {
        let frame = [&[0xff, 0xfb, 0, 0x40][..], &noise(196, 3)].concat();
        assert!(!known(&frame.repeat(400)));
    }

    #[test]
    fn every_kind_needs_heads_that_agree() {
        let aac = adts(&noise(300, 1));
        assert!(known(&aac.repeat(4)));
        let other = [
            &aac.repeat(3)[..],
            &mp3(9, false),
            &aac.repeat(3),
            &[0; 3000],
        ]
        .concat();
        assert!(!known(&other));
        // The first frame says what the program is, and not one with more channels.
        let pair = [enhanced(0, 0, 600), enhanced(1, 0, 400)].concat();
        assert!(known(&pair.repeat(3)));
        assert!(!known(&pair.repeat(3)[600..].repeat(2)[..900]));
        // A name without anything behind it.
        assert!(!known(
            b"#!AMR\n\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff"
        ));
        assert!(!known(b"#!AMR_MC1.0\n\0\0\0\x02\x3c\x3c\x3c\x3c\x3c"));
    }
}
