//! The two kinds of index: the old one at the end of the file, and those of OpenDML,
//! which reach beyond the first gigabyte.
//!
//! See the AVI RIFF File Reference of Microsoft and the OpenDML AVI File Format
//! Extensions, version 1.02.

use super::riff::{half, id, long, stream, word};

/// One stretch of a stream: a picture, a frame of sound, or any amount of sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// Where its data begins, behind its name and size.
    pub at: u64,
    /// Length of its data. Zero for a picture that repeats the last one.
    pub size: u32,
    /// Whether decoding can start here.
    pub key: bool,
}

impl Chunk {
    /// Whether all of it lies in a file of this size.
    pub fn within(&self, size: u64) -> bool {
        self.at
            .checked_add(self.size.into())
            .is_some_and(|end| end <= size)
    }
}

/// Length of one entry of the old index.
pub const OLD: usize = 16;

/// An entry of the old index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name of its chunk, and the stream that it belongs to.
    pub name: [u8; 4],
    pub stream: usize,
    /// Where its chunk begins, as the file states it.
    pub at: u32,
    pub size: u32,
    pub key: bool,
}

/// What an entry of the old index names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Media(Entry),
    /// A list of others, or something that takes no time.
    Nothing,
    /// No chunk that a file can have.
    Damaged,
}

/// Read an entry of the old index.
pub fn old(row: &[u8; OLD]) -> Named {
    let fields = [4, 8, 12].map(|at| word(row, at));
    let (Some(name), [Some(flags), Some(at), Some(size)]) = (row.first_chunk(), fields) else {
        return Named::Damaged;
    };
    // A group of chunks, or a new palette.
    if flags & 1 != 0 || name == b"rec " || name.ends_with(b"pc") || name.starts_with(b"ix") {
        return Named::Nothing;
    }
    match stream(name) {
        Some(stream) => Named::Media(Entry {
            name: *name,
            stream,
            at,
            size,
            key: flags & 0x10 != 0,
        }),
        None => Named::Damaged,
    }
}

/// A list of places, as the header of a stream has it or as a part of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct List {
    /// Whether the places are those of further lists.
    pub above: bool,
    /// Length of one entry.
    pub width: usize,
    /// How many there are.
    pub count: u32,
    /// The stream that it is about.
    stream: usize,
    /// What the places count from.
    base: u64,
}

/// Length of what precedes the entries of a [`List`].
pub const LIST: usize = 24;

impl List {
    /// Read the beginning of a list. None if it is damaged or of a kind that nobody
    /// uses.
    pub fn read(data: &[u8], stream: usize) -> Option<Self> {
        let width = usize::from(half(data, 0)?) * 4;
        let &[kind_below, kind] = data.get(2..4)?.first_chunk()?;
        let list = Self {
            above: kind == 0,
            width,
            count: word(data, 4)?,
            stream: super::riff::stream(&id(data, 8)?)?,
            base: long(data, 12)?,
        };
        let known = match (kind, kind_below) {
            (0, 0 | 1) => width == 16,
            // The second one also tells where the second field of a picture begins.
            (1, 0) => width == 8,
            (1, 1) => width == 12,
            _ => false,
        };
        (known && list.stream == stream).then_some(list)
    }

    /// The chunk that an entry of the lowest list names.
    pub fn chunk(&self, row: &[u8]) -> Option<Chunk> {
        let size = word(row, 4)?;
        Some(Chunk {
            at: self.base.checked_add(word(row, 0)?.into())?,
            size: size & !(1 << 31),
            key: size >> 31 == 0,
        })
    }
}

/// Where a further list begins.
pub fn below(row: &[u8]) -> Option<u64> {
    long(row, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &[u8; 4], flags: u32) -> [u8; OLD] {
        let mut row = [0; OLD];
        row[..4].copy_from_slice(name);
        row[4..8].copy_from_slice(&flags.to_le_bytes());
        row[8..12].copy_from_slice(&40_u32.to_le_bytes());
        row[12..].copy_from_slice(&7_u32.to_le_bytes());
        row
    }

    #[test]
    fn only_media_count_as_pictures_or_sound() {
        let entry = |name: &[u8; 4], stream, key| {
            Named::Media(Entry {
                name: *name,
                stream,
                at: 40,
                size: 7,
                key,
            })
        };
        assert_eq!(old(&row(b"00dc", 0x10)), entry(b"00dc", 0, true));
        assert_eq!(old(&row(b"12wb", 0)), entry(b"12wb", 12, false));
        assert_eq!(old(&row(b"00db", 0x100)), entry(b"00db", 0, false));
        for name in [b"rec ", b"00pc", b"ix00"] {
            assert_eq!(old(&row(name, 0)), Named::Nothing);
        }
        assert_eq!(old(&row(b"00dc", 1)), Named::Nothing);
        assert_eq!(old(&row(b"\0\0\0\0", 0)), Named::Damaged);
    }

    #[test]
    fn a_list_tells_pictures_that_need_others_by_the_top_bit() {
        let mut head = [2, 0, 0, 1, 9, 0, 0, 0].to_vec();
        head.extend(b"01dc");
        head.extend(5_000_000_000_u64.to_le_bytes());
        head.extend([0; 4]);
        let list = List::read(&head, 1).unwrap();
        assert_eq!((list.above, list.width, list.count), (false, 8, 9));
        let key = [100, 0, 0, 0, 5, 0, 0, 0];
        let chunk = Chunk {
            at: 5_000_000_100,
            size: 5,
            key: true,
        };
        assert_eq!(list.chunk(&key), Some(chunk));
        let other = [100, 0, 0, 0, 5, 0, 0, 0x80];
        assert_eq!(
            list.chunk(&other),
            Some(Chunk {
                key: false,
                ..chunk
            })
        );
        // Of another stream, or with entries of a length that does not fit.
        assert_eq!(List::read(&head, 0), None);
        head[0] = 3;
        assert_eq!(List::read(&head, 1), None);
        head[2] = 1;
        assert_eq!(List::read(&head, 1).unwrap().width, 12);
    }
}
