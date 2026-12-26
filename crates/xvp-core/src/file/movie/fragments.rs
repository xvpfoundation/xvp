//! The samples of a fragmented file.
//!
//! The header of such a file has tracks without samples. Every fragment behind it
//! lists the next few of them. This writes them into tables as an ordinary file
//! has them, so the rest of the reader knows only one kind of file.
//!
//! [`Share`] and [`Run`] read the lists themselves, for a stream as well.

use super::tables::MAX_SAMPLES;
use super::track::kind;
use super::{Boxes, Kind, child, long, word};

/// What applies to a sample that says nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Usual {
    /// Which description of the track it goes by, counted from one.
    pub description: u32,
    duration: u32,
    size: u32,
    flags: u32,
}

impl Default for Usual {
    fn default() -> Self {
        Self {
            description: 1,
            duration: 0,
            size: 0,
            flags: 0,
        }
    }
}

impl Usual {
    /// Read a `trex` box, which begins with the track that it is about.
    pub fn read(trex: &[u8]) -> Option<(u32, Self)> {
        let usual = Self {
            description: word(trex, 8)?,
            duration: word(trex, 12)?,
            size: word(trex, 16)?,
            flags: word(trex, 20)?,
        };
        Some((word(trex, 4)?, usual))
    }
}

/// What the part of a fragment about one track says about all of its samples.
pub(crate) struct Share {
    pub track: u32,
    pub usual: Usual,
    /// What the places of its data count from.
    pub base: u64,
}

impl Share {
    /// Read the `tfhd` of a `traf` box. The fragment begins at `start`, and the data of
    /// the track before ends at `end`. `usual` knows what the header says about a track.
    pub fn read(
        traf: &[u8],
        start: u64,
        end: u64,
        usual: impl FnOnce(u32) -> Option<Usual>,
    ) -> Option<Self> {
        let tfhd = child(traf, b"tfhd")?;
        let (flags, track) = (word(tfhd, 0)?, word(tfhd, 4)?);
        let usual = usual(track)?;
        let mut at = 8;
        let mut field = |flag: u32| {
            (flags & flag != 0).then(|| {
                at += 4;
                word(tfhd, at - 4)
            })
        };
        let base = match (field(1), field(1)) {
            (Some(high), Some(low)) => u64::from(high?) << 32 | u64::from(low?),
            // Without this flag the data of a track follows that of the one before.
            _ if flags & 0x2_0000 != 0 => start,
            _ => end,
        };
        let usual = Usual {
            description: field(2).unwrap_or(Some(usual.description))?,
            duration: field(8).unwrap_or(Some(usual.duration))?,
            size: field(0x10).unwrap_or(Some(usual.size))?,
            flags: field(0x20).unwrap_or(Some(usual.flags))?,
        };
        Some(Self { track, usual, base })
    }
}

/// The decoding time that a `tfdt` box gives to the next sample, in ticks.
pub(crate) fn decode_time(tfdt: &[u8]) -> Option<u64> {
    match tfdt.first()? {
        1 => long(tfdt, 4),
        _ => word(tfdt, 4).map(Into::into),
    }
}

/// One sample as a run lists it.
pub(crate) struct Row {
    /// Where its data ends.
    pub end: u64,
    pub size: u32,
    pub duration: u32,
    /// By how many ticks it is presented later than it is decoded.
    pub offset: i32,
    /// Whether decoding can start here.
    pub key: bool,
}

/// The samples of a `trun` box.
pub(crate) struct Run<'a> {
    /// Where the data of the next one begins.
    place: u64,
    flags: u32,
    usual: Usual,
    first: Option<u32>,
    left: u32,
    /// The fields of the samples that are left.
    rows: &'a [u8],
}

impl<'a> Run<'a> {
    /// Start with the data at `place` unless the box says otherwise. It takes its samples
    /// from the ones that are `left` for the fragment. None if the list is not whole.
    pub fn read(body: &'a [u8], share: &Share, place: u64, left: &mut u32) -> Option<Self> {
        let (flags, count) = (word(body, 0)?, word(body, 4)?);
        *left = left.checked_sub(count)?;
        let mut rows = body.get(8..)?;
        let mut field = |flag: u32| {
            (flags & flag != 0).then(|| {
                let field = word(rows, 0)?;
                rows = &rows[4..];
                Some(field)
            })
        };
        let place = match field(1) {
            Some(offset) => share
                .base
                .checked_add_signed(offset?.cast_signed().into())?,
            None => place,
        };
        let first = match field(4) {
            Some(first) => Some(first?),
            None => None,
        };
        let width = 4 * (flags & 0xf00).count_ones() as usize;
        rows = rows.get(..width.checked_mul(count as usize)?)?;
        Some(Self {
            place,
            flags,
            usual: share.usual,
            first,
            left: count,
            rows,
        })
    }

    /// Where the data of all samples so far ends, and that of the next one begins.
    pub fn end(&self) -> u64 {
        self.place
    }
}

impl Iterator for Run<'_> {
    type Item = Row;

    fn next(&mut self) -> Option<Row> {
        self.left = self.left.checked_sub(1)?;
        let mut field = |flag: u32, usual: u32| {
            if self.flags & flag == 0 {
                return Some(usual);
            }
            let (field, rest) = self.rows.split_first_chunk()?;
            self.rows = rest;
            Some(u32::from_be_bytes(*field))
        };
        let duration = field(0x100, self.usual.duration)?;
        let size = field(0x200, self.usual.size)?;
        let flags = field(0x400, self.usual.flags)?;
        // Version 0 calls it unsigned, yet writers store negative ones.
        let offset = field(0x800, 0)?.cast_signed();
        let flags = self.first.take().unwrap_or(flags);
        // Beyond every end if the box asks for more than there can be.
        self.place = self.place.saturating_add(size.into());
        let mut row = Row {
            end: self.place,
            size,
            duration,
            offset,
            key: false,
        };
        // The others are no key, or they need others.
        if flags & 0x1_0000 == 0 && flags >> 24 & 3 != 1 {
            row.key = true;
        }
        Some(row)
    }
}

/// The samples of one track so far, and what its fragments can leave out.
#[derive(Clone, Default)]
struct List {
    id: u32,
    kind: Option<Kind>,
    usual: Usual,
    /// Decoding time of the first sample.
    first: Option<i64>,
    /// Where the fragment with that one begins.
    place: Option<u64>,
    /// Decoding time of the next one.
    time: i64,
    // Runs of samples with the same value.
    durations: Vec<[u32; 2]>,
    offsets: Vec<[u32; 2]>,
    // Where each run of samples begins, and how many there are.
    chunks: Vec<(u64, u32)>,
    sizes: Vec<u32>,
    keys: Vec<u32>,
}

fn push(runs: &mut Vec<[u32; 2]>, value: u32) {
    match runs.last_mut() {
        Some([count, last]) if *last == value => *count += 1,
        _ => runs.push([1, value]),
    }
}

/// All samples that the fragments listed so far.
#[derive(Clone, Default)]
pub(super) struct Fragments {
    lists: Vec<List>,
    /// Length of the file.
    size: u64,
    /// One of them did not say when it begins, which only those before it tell.
    pub untimed: bool,
}

impl Fragments {
    /// Start with a movie header. None if its file has no fragments, or samples
    /// outside of them.
    pub fn new(header: &[u8], size: u64) -> Option<Self> {
        let extends = child(header, b"mvex")?;
        let mut lists = Vec::new();
        let mut boxes = Boxes(header);
        for (name, trak) in &mut boxes {
            if name != b"trak" {
                continue;
            }
            let tkhd = child(trak, b"tkhd")?;
            let id = word(tkhd, if *tkhd.first()? == 1 { 20 } else { 12 })?;
            let mdia = child(trak, b"mdia")?;
            let stbl = child(child(mdia, b"minf")?, b"stbl")?;
            if child(stbl, b"stsz").is_some_and(|sizes| word(sizes, 8) != Some(0)) {
                return None;
            }
            let mut list = List {
                id,
                kind: kind(child(mdia, b"hdlr")?),
                ..List::default()
            };
            for (name, trex) in Boxes(extends) {
                if name == b"trex" && word(trex, 4)? == id {
                    // There is only one description, whatever this one says.
                    let (_, usual) = Usual::read(trex)?;
                    list.usual = Usual {
                        description: 1,
                        ..usual
                    };
                }
            }
            lists.push(list);
        }
        // The tables follow directly behind the header.
        boxes.0.is_empty().then_some(Self {
            lists,
            size,
            untimed: false,
        })
    }

    /// Take the samples of a `moof` box that begins at `start` in the file.
    pub fn add(&mut self, moof: &[u8], start: u64) -> Option<()> {
        let mut end = start;
        for (name, traf) in Boxes(moof) {
            if name != b"traf" {
                continue;
            }
            let left = MAX_SAMPLES.checked_sub(self.count())?;
            let find = |id| self.lists.iter().position(|list| list.id == id);
            let share = Share::read(traf, start, end, |id| Some(self.lists[find(id)?].usual))?;
            if share.usual.description != 1 {
                return None;
            }
            let index = find(share.track)?;
            let list = &mut self.lists[index];
            match child(traf, b"tfdt") {
                Some(tfdt) => list.resume(decode_time(tfdt)?)?,
                None => self.untimed = true,
            }
            end = list.runs(traf, &share, self.size, left)?;
            if list.first.is_some() {
                list.place.get_or_insert(start);
            }
        }
        Some(())
    }

    fn count(&self) -> u32 {
        self.lists.iter().map(|list| list.sizes.len() as u32).sum()
    }

    /// Whether every sound and every film can begin, and lasts. A writer without the next
    /// picture may not know for how long the last one stays.
    pub fn is_complete(&self) -> bool {
        self.lists.iter().all(|list| {
            let lasts = list.first.is_some_and(|first| list.time > first);
            match list.kind {
                Some(Kind::Video) => lasts && !list.keys.is_empty(),
                Some(Kind::Audio) => lasts,
                _ => true,
            }
        })
    }

    /// When the first sample of a track is decoded, in ticks. None without any.
    pub fn first(&self, index: usize) -> Option<i64> {
        self.lists.get(index)?.first
    }

    /// Where the fragment with that sample begins.
    pub fn place(&self, index: usize) -> Option<u64> {
        self.lists.get(index)?.place
    }

    /// The table of one track. None without any samples.
    pub fn list(&self, index: usize) -> Option<Vec<u8>> {
        let list = self
            .lists
            .get(index)
            .filter(|list| !list.sizes.is_empty())?;
        let mut table = Vec::new();
        list.write(&mut table);
        Some(table)
    }

    /// Add the tables behind the header, in the order of its tracks.
    pub fn write(&self, header: &mut Vec<u8>) {
        for list in &self.lists {
            list.write(header);
        }
    }
}

impl List {
    // The next sample is decoded at this time. A gap lengthens the one before.
    fn resume(&mut self, time: u64) -> Option<()> {
        let time = i64::try_from(time).ok().filter(|&time| time < 1 << 52)?;
        if let Some([count, last]) = self.durations.last_mut() {
            let longer = i64::from(*last) + time - self.time;
            let longer = u32::try_from(longer).ok()?;
            // A line of text stays only as long as it says, so it cannot fill a gap.
            if self.kind == Some(Kind::Text) && longer > *last {
                let gap = longer - *last;
                self.empty(gap);
            } else if longer != *last {
                *count -= 1;
                if *count == 0 {
                    self.durations.pop();
                }
                push(&mut self.durations, longer);
            }
        }
        self.time = time;
        Some(())
    }

    // A sample without any data.
    fn empty(&mut self, duration: u32) {
        push(&mut self.durations, duration);
        push(&mut self.offsets, 0);
        self.sizes.push(0);
        self.keys.push(self.sizes.len() as u32);
        self.chunks.push((0, 1));
    }

    // Returns where the data of the last run ends.
    fn runs(&mut self, traf: &[u8], share: &Share, size: u64, mut left: u32) -> Option<u64> {
        let mut place = share.base;
        for (name, body) in Boxes(traf) {
            // Pictures between random access points that only decoders recognize.
            if name == b"sbgp" && body.get(4..8)? == b"rap " {
                return None;
            }
            if name != b"trun" {
                continue;
            }
            let mut run = Run::read(body, share, place, &mut left)?;
            let (start, before) = (run.end(), self.sizes.len());
            for row in &mut run {
                // A recording that was cut off lacks the last ones.
                if row.end > size {
                    break;
                }
                self.first.get_or_insert(self.time);
                push(&mut self.durations, row.duration);
                self.time += i64::from(row.duration);
                push(&mut self.offsets, row.offset.cast_unsigned());
                self.sizes.push(row.size);
                if row.key {
                    self.keys.push(self.sizes.len() as u32);
                }
            }
            place = run.end();
            let taken = (self.sizes.len() - before) as u32;
            if taken > 0 {
                self.chunks.push((start, taken));
            }
        }
        Some(place)
    }

    fn write(&self, header: &mut Vec<u8>) {
        let first = self.first.unwrap_or(0) as u64;
        let mut rows = Vec::<[u32; 3]>::new();
        for (&(_, count), number) in self.chunks.iter().zip(1..) {
            if rows.last().is_none_or(|row| row[1] != count) {
                rows.push([number, count, 1]);
            }
        }
        let places: Vec<_> = (self.chunks.iter())
            .map(|&(place, _)| [(place >> 32) as u32, place as u32])
            .collect();
        let sizes = [&[0, self.sizes.len() as u32], &*self.sizes].concat();
        let mut boxes = vec![
            (b"tfdt", vec![1 << 24, (first >> 32) as u32, first as u32]),
            (b"stts", table(&self.durations)),
            (b"stsc", table(&rows)),
            (b"co64", table(&places)),
            (b"stsz", [&[0], &*sizes].concat()),
        ];
        if self.offsets.iter().any(|run| run[1] != 0) {
            boxes.push((b"ctts", table(&self.offsets)));
        }
        if self.keys.len() < self.sizes.len() {
            boxes.push((
                b"stss",
                table(&self.keys.iter().map(|&n| [n]).collect::<Vec<_>>()),
            ));
        }
        let start = header.len();
        header.extend(b"\0\0\0\0stbl");
        for (name, words) in boxes {
            header.extend((words.len() as u32 * 4 + 8).to_be_bytes());
            header.extend(name);
            header.extend(words.iter().flat_map(|word| word.to_be_bytes()));
        }
        let size = (header.len() - start) as u32;
        header[start..start + 4].copy_from_slice(&size.to_be_bytes());
    }
}

// A version, the number of rows, and the rows.
fn table<const N: usize>(rows: &[[u32; N]]) -> Vec<u32> {
    [&[0, rows.len() as u32], rows.as_flattened()].concat()
}
