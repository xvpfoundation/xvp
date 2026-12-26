//! The table that an encoder leaves in the first frame of an MP3 file.
//!
//! There are two kinds, by Xing and by Fraunhofer. Both say how many frames follow and about
//! where some of them lie. LAME and its followers add how much silence they put in front of
//! the sound and behind it.

use super::head::Frame;
use super::walk::Mark;

/// Where the frames are, as far as a table says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Places {
    Unknown,
    /// How many 256ths of all bytes come before each hundredth of the time.
    Hundredths([u8; 100]),
    /// How many bytes each step takes, and how many frames.
    Steps(Vec<u64>, u32),
}

/// What it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// How many frames follow on this one. Zero if that is not known.
    pub frames: u32,
    /// How many bytes there are, with this frame. Zero if that is not known.
    pub bytes: u32,
    /// How many samples of silence come first and last.
    pub silence: Option<(u32, u32)>,
    places: Places,
}

/// The next number.
fn number<const N: usize>(data: &mut &[u8]) -> Option<u32> {
    let bytes = data.split_off(..N)?;
    Some(
        bytes
            .iter()
            .fold(0, |sum, &byte| sum << 8 | u32::from(byte)),
    )
}

impl Table {
    /// The table in the bytes of a frame, if it has one.
    pub fn read(data: &[u8], frame: &Frame) -> Option<Self> {
        // It lies behind some fields that every frame begins with. Fraunhofer always leaves
        // room for the longest.
        let fields = match (frame.samples, frame.channels) {
            (1152, 1) => 17,
            (1152, _) => 32,
            (_, 1) => 9,
            _ => 17,
        };
        // Few encoders count the check sum in front of those fields.
        let mut places = [4 + fields, 6 + fields].into_iter();
        let table = places.find_map(|place| xing(data.get(place..)?));
        table.or_else(|| fraunhofer(data.get(36..)?))
    }

    /// When and where the sound goes on, as far as the table tells. The frame with the table
    /// lies at `at`, and the first one behind it is heard at `start`.
    pub fn marks(&self, at: u64, start: i64, samples: u32) -> Vec<Mark> {
        let frame = u64::from(samples);
        let time = |frames: u64| start.saturating_add_unsigned(frames * frame);
        match &self.places {
            Places::Unknown => Vec::new(),
            Places::Hundredths(parts) => {
                let mark = |(percent, &part): (u64, &u8)| Mark {
                    // The place was rounded down, so it lies in the middle on average.
                    at: at + u64::from(self.bytes) * (2 * u64::from(part) + 1) / 512,
                    time: time(u64::from(self.frames) * percent / 100),
                };
                (0..).zip(parts).skip(1).map(mark).collect()
            }
            Places::Steps(steps, frames) => {
                let mut place = at;
                let mark = |(count, step): (u64, &u64)| {
                    place = place.saturating_add(*step);
                    Mark {
                        at: place,
                        time: time(count * u64::from(*frames)),
                    }
                };
                (1..).zip(steps).map(mark).collect()
            }
        }
    }

    /// Whether the places are those of frames, and not only near them.
    pub fn is_sharp(&self) -> bool {
        matches!(self.places, Places::Steps(..))
    }
}

/// The table that Xing introduced. Those of files with one speed have another name.
fn xing(mut data: &[u8]) -> Option<Table> {
    let name = data.split_off(..4)?;
    if name != b"Xing" && name != b"Info" {
        return None;
    }
    let has = number::<4>(&mut data)?;
    let frames = if has & 1 != 0 {
        number::<4>(&mut data)?
    } else {
        0
    };
    let bytes = if has & 2 != 0 {
        number::<4>(&mut data)?
    } else {
        0
    };
    let parts = if has & 4 != 0 {
        data.split_off(..100)?.first_chunk()
    } else {
        None
    };
    // Some programs leave them empty.
    let parts = parts.filter(|parts| parts.is_sorted() && parts.last() > Some(&0));
    let parts = parts.filter(|_| frames > 0 && bytes > 0);
    if has & 8 != 0 {
        data = data.get(4..)?;
    }
    // Others use this place for something else.
    let encoder = [&b"LAME"[..], b"L3.99", b"Lavf", b"Lavc"];
    let silence = data.get(21..24).and_then(<[u8]>::first_chunk);
    let silence = silence.filter(|_| encoder.iter().any(|name| data.starts_with(name)));
    Some(Table {
        frames,
        bytes,
        silence: silence.map(|&[a, b, c]| {
            let both = u32::from_be_bytes([0, a, b, c]);
            (both >> 12, both & 0xfff)
        }),
        places: parts.map_or(Places::Unknown, |parts| Places::Hundredths(*parts)),
    })
}

/// The table of encoders by Fraunhofer.
fn fraunhofer(mut data: &[u8]) -> Option<Table> {
    if data.split_off(..4)? != b"VBRI" {
        return None;
    }
    // Its version, how long the encoder takes and how good it was.
    data.split_off(..6)?;
    let bytes = number::<4>(&mut data)?;
    let frames = number::<4>(&mut data)?;
    let count = number::<2>(&mut data)? as usize;
    let scale = u64::from(number::<2>(&mut data)?);
    let width = number::<2>(&mut data)?;
    let each = number::<2>(&mut data)?;
    let step = |data: &mut &[u8]| match width {
        1 => number::<1>(data),
        2 => number::<2>(data),
        3 => number::<3>(data),
        4 => number::<4>(data),
        _ => None,
    };
    let steps = std::iter::from_fn(|| step(&mut data)).take(count);
    let steps: Vec<_> = steps.map(|step| u64::from(step) * scale).collect();
    let places = if steps.len() == count && each > 0 {
        Places::Steps(steps, each)
    } else {
        Places::Unknown
    };
    Some(Table {
        frames,
        bytes,
        silence: None,
        places,
    })
}

#[cfg(test)]
mod tests {
    use super::super::head::Sound;
    use super::*;

    /// Read a table from a frame with this head, if it lies so far behind that.
    fn read(head: [u8; 4], place: usize, table: &[u8]) -> Option<Table> {
        let mut data = [&head[..], &[0; 40]].concat();
        let frame = Sound::new(&data)?.read(&data)?;
        data.resize(frame.size as usize, 0);
        data[place..place + table.len()].copy_from_slice(table);
        Table::read(&data, &frame)
    }

    /// The usual head: MP3 at 44.1 kHz and 128 kbit/s in stereo.
    const USUAL: [u8; 4] = [0xff, 0xfb, 0x90, 0x40];

    /// What the table by Xing says about frames and bytes, and nothing else.
    fn counts() -> Vec<u8> {
        [&b"Info\0\0\0\x03"[..], &[0, 0, 1, 44, 0, 0, 200, 7]].concat()
    }

    #[test]
    fn a_table_lies_behind_the_fields_of_its_frame() {
        for (head, place) in [
            (USUAL, 36),
            ([0xff, 0xfb, 0x90, 0xc0], 21),
            ([0xff, 0xf3, 0x80, 0x40], 21),
            ([0xff, 0xf3, 0x80, 0xc0], 13),
            // Most encoders do not count the check sum.
            ([0xff, 0xfa, 0x90, 0x40], 36),
            ([0xff, 0xfa, 0x90, 0x40], 38),
        ] {
            let table = read(head, place, &counts()).unwrap();
            assert_eq!(
                (table.frames, table.bytes, table.silence),
                (300, 51_207, None)
            );
            assert_eq!(table.marks(0, 0, 1152), []);
            assert_eq!(read(head, place + 1, &counts()), None);
        }
        assert_eq!(read(USUAL, 36, b"Song"), None);
        // A frame that is too short for what its table claims to have.
        assert_eq!(read([0xff, 0xfb, 0x10, 0x40], 36, b"Xing\0\0\0\x07"), None);
        let nothing = read(USUAL, 36, b"Xing\0\0\0\0").unwrap();
        assert_eq!((nothing.frames, nothing.bytes), (0, 0));
    }

    #[test]
    fn only_encoders_that_are_known_for_it_tell_about_silence() {
        let table = |name: &[u8]| {
            let mut table = counts();
            // With a note about how good it is.
            table[7] = 11;
            table.extend([0, 0, 0, 78]);
            let end = table.len() + 21;
            table.extend(name);
            table.resize(end, 0);
            table.extend([0x24, 0x04, 0x56]);
            read(USUAL, 36, &table).unwrap().silence
        };
        for name in [&b"LAME3.100"[..], b"L3.99r1", b"Lavf60.3", b"Lavc60.3"] {
            assert_eq!(table(name), Some((576, 1110)));
        }
        for name in [&b"GOGO3.13"[..], b"\0\0\0\0", b"Xing"] {
            assert_eq!(table(name), None);
        }
    }

    #[test]
    fn a_table_of_contents_has_to_make_sense() {
        let places = |change: &dyn Fn(&mut [u8])| {
            let mut contents: Vec<u8> = (0..100).map(|percent| percent * 2).collect();
            change(&mut contents);
            let mut table = counts();
            table[7] = 7;
            table.extend(contents);
            read(USUAL, 36, &table).unwrap().marks(1000, -5, 1152)
        };
        let marks = places(&|_| {});
        assert_eq!(marks.len(), 99);
        // Half of the time, and 100 or 101 of 256 parts of the bytes.
        let half = Mark {
            at: 1000 + 51_207 * 201 / 512,
            time: 150 * 1152 - 5,
        };
        assert_eq!(marks[49], half);
        assert!(marks.is_sorted_by(|a, b| a.at < b.at && a.time < b.time));
        assert_eq!(places(&|contents| contents.fill(0)), []);
        assert_eq!(places(&|contents| contents[40] = 255), []);
    }

    #[test]
    fn fraunhofer_writes_steps_of_any_width() {
        let table = |width: u8, scale: u8, count: u8, steps: &[u8]| {
            let numbers = [0, 1, 0, 0, 0, 80, 0, 0, 200, 7, 0, 0, 1, 44];
            let shape = [0, count, 0, scale, 0, width, 0, 100];
            let table = [&b"VBRI"[..], &numbers, &shape, steps].concat();
            read(USUAL, 36, &table).unwrap()
        };
        let expected = [
            Mark {
                at: 1512,
                time: 115_200,
            },
            Mark {
                at: 1514,
                time: 230_400,
            },
        ];
        for (width, scale, steps) in [
            (1, 2, &[1, 0, 1][..]),
            (2, 2, &[1, 0, 0, 1]),
            (3, 2, &[0, 1, 0, 0, 0, 1]),
            (4, 1, &[0, 0, 2, 0, 0, 0, 0, 2]),
        ] {
            let table = table(width, scale, 2, steps);
            assert_eq!((table.frames, table.bytes), (300, 51_207));
            assert!(table.is_sharp());
            let marks = table.marks(1000, 0, 1152);
            if width > 1 {
                assert_eq!(marks, expected, "{width}");
            } else {
                assert_eq!(
                    marks[1],
                    Mark {
                        at: 1002,
                        ..expected[1]
                    }
                );
            }
        }
        // More steps than there are, or none of a known width.
        for table in [table(2, 1, 255, &[1; 300]), table(5, 1, 2, &[1; 10])] {
            assert!(!table.is_sharp());
            assert_eq!(table.marks(0, 0, 1152), []);
        }
    }
}
