//! What the pictures of Motion JPEG say about themselves.
//!
//! No file tells more than the name of the codec, but decoders of a device only take some
//! kinds of JPEG. So a host that has them gets the header of the first picture as well.

use super::{Cursor, File, Kind, Packing, Step, Track};

/// How much of a picture to look at. Notes and a small copy can precede the header.
const HEAD: usize = 64 * 1024;

/// A look at the first picture of each track that needs one.
pub struct Look {
    file: Option<File>,
    /// The length of the file.
    size: u64,
    /// The track it is about, and the way to its first picture.
    index: usize,
    cursor: Cursor,
    /// Whether that picture is what was asked for.
    found: bool,
    /// Whether the host puts pictures together that hold every second line.
    weaves: bool,
}

impl Look {
    /// Start with a file of `size` bytes and the number of a track. None if that has no
    /// pictures. Only a host that `weaves` gets films whose pictures hold every second line.
    pub fn new(file: File, index: usize, size: u64, weaves: bool) -> Option<Self> {
        Some(Self {
            cursor: file.seek(index, f64::MIN)?,
            file: Some(file),
            size,
            index,
            found: false,
            weaves,
        })
    }

    /// What to read, until the first picture was found.
    pub fn step(&mut self) -> Step<Option<File>> {
        let Some(file) = &self.file else {
            return Step::Done(None);
        };
        match file.next(&mut self.cursor) {
            Step::Read { offset, count } => Step::Read { offset, count },
            Step::Done(Some(first)) if first.offset < self.size && first.size > 0 => {
                self.found = true;
                let count = u64::from(first.size).min(self.size - first.offset);
                Step::Read {
                    offset: first.offset,
                    count: HEAD.min(count as usize),
                }
            }
            Step::Done(_) => Step::Done(None),
        }
    }

    /// Take in the bytes of the last step. The file comes back once its track is known, or
    /// not at all if that cannot be played.
    pub fn provide(&mut self, bytes: &[u8]) -> Step<Option<File>> {
        if !self.found {
            self.cursor.provide(bytes);
            return self.step();
        }
        let file = self.file.take().and_then(|mut file| {
            let is_whole = describe(&mut file.about.tracks[self.index], bytes)?;
            (is_whole || self.weaves).then_some(file)
        });
        Step::Done(file)
    }
}

/// The first track that needs a look: one with only the name of the codec, with the
/// settings of an old player, or with tables that all pictures share.
pub fn unknown(file: &File) -> Option<usize> {
    file.about.tracks.iter().position(|track| {
        let whole = matches!(track.packing, Packing::Plain | Packing::Prefix(_));
        let film = track.kind == Kind::Video && track.codec == "mjpeg";
        film && whole && !matches!(track.config[..], [0xff, 0xc0..=0xcf, ..])
    })
}

/// Whether the picture has all lines of the track. None if it is not one.
fn describe(track: &mut Track, picture: &[u8]) -> Option<bool> {
    let whole;
    let picture = match &track.packing {
        Packing::Prefix(prefix) => {
            whole = [prefix, picture].concat();
            &whole
        }
        _ => picture,
    };
    let header = header(picture)?;
    let height = u16::from_be_bytes([header[5], header[6]]);
    track.config = header;
    // Old cameras store the odd and the even lines as two pictures in a row. For most
    // decoders the first one would fill the screen.
    Some(u32::from(height) > track.height / 4 * 3)
}

// The segment that says how a picture is coded, with its marker. It has the size and at
// least one component. Red, green and blue go by their letters, also if only a note of
// Adobe says that they are no brightness with two colors.
fn header(picture: &[u8]) -> Option<Vec<u8>> {
    let mut rest = picture.strip_prefix(&[0xff, 0xd8])?;
    let mut letters = false;
    loop {
        // Any number of these can precede the name of a segment.
        while rest.starts_with(&[0xff, 0xff]) {
            rest = &rest[1..];
        }
        let &[0xff, name, high, low, ..] = rest else {
            return None;
        };
        let length = 2 + usize::from(u16::from_be_bytes([high, low]));
        let segment = rest.get(..length)?;
        match name {
            // Tables.
            0xc4 | 0xc8 | 0xcc => {}
            0xc0..=0xcf => {
                let mut header = segment.to_vec();
                if letters && *header.get(9)? == 3 {
                    for (part, letter) in header[10..].chunks_mut(3).zip(*b"RGB") {
                        part[0] = letter;
                    }
                }
                return Some(header).filter(|header| header.len() > 10);
            }
            // The picture itself, or its end.
            0xd9 | 0xda => return None,
            0xee if segment.get(4..9) == Some(b"Adobe") => letters = segment.get(15) == Some(&0),
            _ => {}
        }
        rest = &rest[length..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: [u8; 13] = [0xff, 0xc0, 0, 11, 8, 0, 90, 0, 160, 1, 1, 0x11, 0];

    fn picture() -> Vec<u8> {
        let note = [0xff, 0xe0, 0, 6, 0xff, 0xc0, 0, 0];
        let table = [0xff, 0xff, 0xff, 0xc4, 0, 3, 7];
        [
            &[0xff, 0xd8][..],
            &note,
            &table,
            &HEADER,
            &[0xff, 0xda, 0, 2, 1],
        ]
        .concat()
    }

    #[test]
    fn the_header_is_found_behind_notes_and_tables() {
        assert_eq!(header(&picture()), Some(HEADER.to_vec()));
    }

    #[test]
    fn a_note_tells_that_the_colors_are_red_green_and_blue() {
        let three = [
            0xff, 0xc0, 0, 17, 8, 0, 90, 0, 160, 3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1,
        ];
        let read = |note: &[u8], frame: &[u8]| {
            let start = [0xff, 0xd8, 0xff, 0xee, 0, note.len() as u8 + 2];
            header(&[&start[..], note, frame].concat()).unwrap()
        };
        let letters = [
            0xff, 0xc0, 0, 17, 8, 0, 90, 0, 160, 3, b'R', 0x11, 0, b'G', 0x11, 1, b'B', 0x11, 1,
        ];
        let adobe = |colors| [&b"Adobe\0\x64\0\0\0\0"[..], &[colors]].concat();
        assert_eq!(read(&adobe(0), &three), letters);
        assert_eq!(read(&adobe(1), &three), three);
        assert_eq!(read(b"Ducky\0\x64\0\0\0\0\0", &three), three);
        assert_eq!(read(b"Adobe", &three), three);
        // It is about three colors, not about gray.
        assert_eq!(read(&adobe(0), &HEADER), HEADER);
        // Notes with less than nothing in them.
        for length in [0, 1] {
            let start = [0xff, 0xd8, 0xff, 0xee, 0, length];
            assert_eq!(header(&[&start[..], &three].concat()), None);
        }
    }

    #[test]
    fn what_is_cut_or_damaged_has_no_header() {
        let good = picture();
        let end = good.len() - 5;
        for size in 0..end {
            assert_eq!(header(&good[..size]), None, "{size}");
        }
        for at in 0..good.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[at] = value;
                assert!(header(&bad).is_none_or(|header| header.len() > 10));
            }
        }
        // The picture begins without one, and one says nothing.
        assert_eq!(header(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None);
        assert_eq!(
            header(&[0xff, 0xd8, 0xff, 0xc0, 0, 2, 8, 0, 8, 0, 8, 1]),
            None
        );
        assert_eq!(header(&[0xff; 100]), None);
    }

    #[test]
    fn half_of_the_lines_are_no_whole_picture() {
        let mut track = Track::new(Kind::Video, 25);
        for (height, whole) in [(90, true), (96, true), (180, false), (0, true)] {
            track.height = height;
            let is_whole = describe(&mut track, &picture());
            assert_eq!(is_whole, Some(whole), "{height}");
        }
        track.height = u32::MAX;
        assert_eq!(describe(&mut track, &picture()), Some(false));
        assert_eq!(track.config, HEADER);
        assert_eq!(describe(&mut track, &picture()[1..]), None);
    }

    #[test]
    fn bytes_that_a_file_leaves_out_count() {
        let mut track = Track::new(Kind::Video, 25);
        let picture = picture();
        track.packing = Packing::Prefix(picture[..5].to_vec());
        assert!(describe(&mut track, &picture[5..]).is_some());
        assert_eq!(track.config, HEADER);
    }
}
