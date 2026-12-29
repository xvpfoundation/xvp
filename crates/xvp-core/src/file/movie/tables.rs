//! Sample tables, read where they lie in the movie header.
//!
//! QuickTime counts every moment of plain sound as a sample, which is 48,000 a second.
//! Nothing here ever looks at one of those. [`Tables::bundle`] makes packets of them, and
//! a [`Cursor`] finds the bytes and the time of a packet by numbers alone.

use super::track::Strip;
use super::{child, word};
use crate::file::{Kind, Sample};
use std::ops::Range;

/// Upper bound for the samples of one track: eleven hours at 100 a second.
pub(super) const MAX_SAMPLES: u32 = 1 << 22;

/// How many packets of plain sound a second has at least, unless the file scatters it.
const PACKETS: u32 = 20;
/// The most bytes of plain sound in one packet.
const MAX_PACKET: u32 = 1 << 20;

/// How many rows of a table to add up at once. The compiler makes one large addition of
/// several.
const BLOCK: usize = 256;
/// How many independent pictures before a moment can be shown after it.
const LATE: usize = 8;

/// Where each table lies in the header. Empty when the file has none.
#[derive(Clone, Default)]
pub(super) struct Tables {
    durations: Range<usize>,
    offsets: Range<usize>,
    chunks: Range<usize>,
    positions: Range<usize>,
    wide: bool,
    sizes: Range<usize>,
    size: u32,
    pub count: u32,
    keys: Range<usize>,
    pub all_keys: bool,
    // Whether the list of independent samples is in order, as it should be.
    sorted: bool,
    // The most samples in one packet, or 0 if each is one.
    bundle: u32,
}

fn rows<const N: usize>(data: &[u8]) -> &[[u8; N]] {
    data.as_chunks().0
}

fn pair(row: &[u8; 8]) -> (u32, u32) {
    let [a, b, c, d, e, f, g, h] = *row;
    (
        u32::from_be_bytes([a, b, c, d]),
        u32::from_be_bytes([e, f, g, h]),
    )
}

// The rows of a full box that holds a count and fixed-size entries.
fn list(body: &[u8], width: usize) -> Option<&[u8]> {
    let count = word(body, 4)? as usize;
    body.get(8..8_usize.checked_add(count.checked_mul(width)?)?)
}

impl Tables {
    /// Check that all tables describe the same samples before any is used. There are at
    /// `most` this many.
    pub fn read(stbl: &[u8], most: u32, at: impl Fn(&[u8]) -> Range<usize>) -> Option<Self> {
        let durations = list(child(stbl, b"stts")?, 8)?;
        let offsets = match child(stbl, b"ctts") {
            Some(body) => list(body, 8)?,
            None => &[],
        };
        let chunks = list(child(stbl, b"stsc")?, 12)?;
        let (positions, wide) = match child(stbl, b"stco") {
            Some(body) => (list(body, 4)?, false),
            None => (list(child(stbl, b"co64")?, 8)?, true),
        };
        let sizes = child(stbl, b"stsz")?;
        let (size, count) = (word(sizes, 4)?, word(sizes, 8)?);
        if count > most {
            return None;
        }
        let sizes = if size == 0 {
            sizes.get(12..12_usize.checked_add((count as usize).checked_mul(4)?)?)?
        } else {
            &[]
        };
        let keys = match child(stbl, b"stss") {
            Some(body) => Some(list(body, 4)?),
            None => None,
        };
        let tables = Self {
            durations: at(durations),
            offsets: at(offsets),
            chunks: at(chunks),
            positions: at(positions),
            wide,
            sizes: at(sizes),
            size,
            count,
            keys: keys.map_or(0..0, at),
            all_keys: keys.is_none(),
            // Their numbers have the highest byte first, so bytes compare like them.
            sorted: rows::<4>(keys.unwrap_or_default()).is_sorted(),
            bundle: 0,
        };
        let total = |data: &[u8]| {
            rows::<8>(data)
                .iter()
                .try_fold(0_u32, |sum, row| sum.checked_add(pair(row).0))
        };
        let consistent = total(durations)? == count
            && (offsets.is_empty() || total(offsets)? == count)
            && Self::placed(chunks, positions.len() / if wide { 8 } else { 4 })? == count;
        (count == 0 || consistent).then_some(tables)
    }

    // Number of samples that the chunk table gives a place.
    fn placed(chunks: &[u8], total: usize) -> Option<u32> {
        let rows = rows::<12>(chunks);
        let total = u32::try_from(total).ok()?;
        let mut count = 0_u32;
        for (i, row) in rows.iter().enumerate() {
            let (first, samples) = pair(row.first_chunk()?);
            let next = match rows.get(i + 1) {
                Some(row) => pair(row.first_chunk()?).0,
                None => total.checked_add(1)?,
            };
            // Exactly one description per track, and chunks in order.
            if word(row, 8)? != 1 || samples == 0 || first == 0 || next <= first {
                return None;
            }
            if i == 0 && first != 1 {
                return None;
            }
            count = count.checked_add((next - first).checked_mul(samples)?)?;
        }
        Some(count)
    }

    /// Make packets of plain sound that has this many bytes and moments in a second. Each
    /// sample lasts `step` ticks. None if the tables are about something else.
    pub fn bundle(&mut self, frame: u32, rate: u32, scale: u32, step: u32) -> Option<()> {
        if self.count == 0 {
            return Some(());
        }
        if self.size == 0 {
            // Each has a size of its own, so they are packets already.
            return (self.count <= MAX_SAMPLES && step >= scale / 1000).then_some(());
        }
        // The first version of QuickTime did not look at the size of plain samples.
        if self.size == 1 {
            self.size = frame;
        }
        let moments = self.size / frame;
        let (stated, meant) = (
            u64::from(step) * u64::from(rate),
            u64::from(moments) * u64::from(scale),
        );
        if !self.size.is_multiple_of(frame)
            || !self.offsets.is_empty()
            || stated.abs_diff(meant) > meant / 50
        {
            return None;
        }
        let most = (rate / PACKETS).min(MAX_PACKET / frame) / moments;
        if most > 1 {
            self.bundle = most;
        }
        (self.bundle > 0 || self.count <= MAX_SAMPLES).then_some(())
    }

    /// Whether every chunk begins inside a file of `size` bytes.
    pub fn within(&self, header: &[u8], size: u64) -> bool {
        let positions = &header[self.positions.clone()];
        if self.wide {
            rows(positions)
                .iter()
                .all(|&at| u64::from_be_bytes(at) < size)
        } else {
            rows(positions)
                .iter()
                .all(|&at| u64::from(u32::from_be_bytes(at)) < size)
        }
    }

    /// Whether the file states that decoding can start nowhere.
    pub fn keyless(&self) -> bool {
        !self.all_keys && self.keys.is_empty()
    }

    /// The most ticks by which a sample is presented before its decoding
    /// time. None if an offset is implausible.
    pub fn early(&self, header: &[u8]) -> Option<i64> {
        rows::<8>(&header[self.offsets.clone()])
            .iter()
            .try_fold(0, |early: i64, row| {
                let offset = i64::from(pair(row).1.cast_signed());
                (offset.abs() <= 1 << 28).then_some(early.max(-offset))
            })
    }

    /// The first time to present, and by how much the last sample in
    /// decoding order is presented later than it is decoded.
    pub fn first(&self, header: &[u8]) -> Option<(i64, i64)> {
        if self.offsets.is_empty() {
            return (self.count > 0).then_some((0, 0));
        }
        let durations = rows(&header[self.durations.clone()]);
        let offsets = rows(&header[self.offsets.clone()]);
        let (mut duration, mut offset) = (Run::default(), Run::default());
        let (mut first, mut last, mut dts, mut end) = (i64::MAX, 0, 0, 0);
        for _ in 0..self.count {
            let time = dts + i64::from(offset.next(offsets).cast_signed());
            first = first.min(time);
            dts += i64::from(duration.next(durations));
            end = end.max(time + dts - last);
            last = dts;
        }
        (self.count > 0).then_some((first, end - dts))
    }

    /// The usual time between two samples, in ticks. None if it varies.
    pub fn step(&self, header: &[u8]) -> Option<u32> {
        let rows = rows::<8>(&header[self.durations.clone()]);
        let (count, step) = pair(rows.first()?);
        // Writers commonly round or stretch the last sample.
        let rest: u32 = rows[1..].iter().map(|row| pair(row).0).sum();
        (step > 0 && rest <= 1 && (count > 1 || rest == 0)).then_some(step)
    }

    /// How many bytes all samples have together.
    pub fn bytes(&self, header: &[u8]) -> u64 {
        if self.size > 0 {
            return u64::from(self.size) * u64::from(self.count);
        }
        let sizes = rows(&header[self.sizes.clone()]).iter();
        sizes.map(|&size| u64::from(u32::from_be_bytes(size))).sum()
    }

    /// Total decoding time in ticks.
    pub fn length(&self, header: &[u8]) -> Option<i64> {
        rows::<8>(&header[self.durations.clone()])
            .iter()
            .try_fold(0_i64, |sum, row| {
                let (count, step) = pair(row);
                sum.checked_add(i64::from(count).checked_mul(step.into())?)
            })
            // Leave room for offsets on every later sum.
            .filter(|&ticks| ticks < 1 << 52)
    }
}

// Position within a run-length table.
#[derive(Clone, Copy, Default)]
struct Run {
    row: usize,
    left: u32,
    value: u32,
}

impl Run {
    // How many more have the same value as the next one. Zero at the end.
    fn same(&mut self, rows: &[[u8; 8]]) -> u32 {
        while self.left == 0 {
            let Some(row) = rows.get(self.row) else {
                break;
            };
            (self.left, self.value) = pair(row);
            self.row += 1;
        }
        self.left
    }

    // The value of the next one. As many as `count` have it, and are over then.
    fn take(&mut self, rows: &[[u8; 8]], count: u32) -> u32 {
        if self.same(rows) == 0 {
            return 0;
        }
        self.left -= count;
        self.value
    }

    fn next(&mut self, rows: &[[u8; 8]]) -> u32 {
        self.take(rows, 1)
    }

    // Go from the start over so many, and return the sum of their values.
    fn skip(rows: &[[u8; 8]], mut count: u32) -> (Self, i64) {
        let (mut run, mut sum) = (Self::default(), 0);
        for block in rows.as_chunks::<BLOCK>().0 {
            let (mut all, mut values) = (0, 0);
            for row in block {
                let (same, value) = pair(row);
                all += u64::from(same);
                values += i64::from(same) * i64::from(value);
            }
            let Some(left) = u64::from(count).checked_sub(all) else {
                break;
            };
            count = left as u32;
            sum += values;
            run.row += BLOCK;
        }
        while count > 0 && run.same(rows) > 0 {
            let part = run.left.min(count);
            run.left -= part;
            count -= part;
            sum += i64::from(part) * i64::from(run.value);
        }
        (run, sum)
    }
}

/// How much earlier to begin with a track, in seconds. Sound settles its decoder.
pub(super) fn settle(kind: Kind) -> f64 {
    if kind == Kind::Audio { 0.1 } else { 0. }
}

/// The time to begin with if a moment should be shown or heard, in ticks.
pub(super) fn target(strip: &Strip, seconds: f64) -> i64 {
    // A decimal time such as 0.68 can fall just below its own tick.
    let seconds = seconds.max(-1e9) - settle(strip.about.kind);
    let ticks = seconds * f64::from(strip.about.scale);
    (ticks + ticks.abs() * f64::EPSILON).floor() as i64
}

/// A position in one track. It stays valid while its movie exists.
#[derive(Clone, Copy, Default)]
pub struct Cursor {
    sample: u32,
    dts: i64,
    duration: Run,
    offset: Run,
    // The chunk being read, its row, the samples left in it and the next byte.
    chunk: u32,
    row: usize,
    left: u32,
    at: u64,
    // The next entry in the list of independent samples.
    key: usize,
}

impl Cursor {
    pub(super) fn seek(strip: &Strip, header: &[u8], seconds: f64) -> Self {
        let target = target(strip, seconds);
        if strip.tables.bundle > 0 {
            return Self::default()
                .leap(strip, header, target)
                .unwrap_or_default();
        }
        Self::find(strip, header, target).unwrap_or_else(|| Self::walk(strip, header, target))
    }

    // Look ahead in the timing tables, leaving the packet reader at its key frame.
    // A very long group can wait for the next decoded picture as usual.
    pub(super) fn seek_picture(
        mut self,
        strip: &Strip,
        header: &[u8],
        seconds: f64,
    ) -> Option<i64> {
        if strip.about.kind != Kind::Video || !seconds.is_finite() {
            return None;
        }
        let target = target(strip, seconds);
        let mut best = None;
        for _ in 0..512 {
            if strip.present(self.dts) > target.saturating_add(strip.early)
                || self.sample == strip.tables.count
            {
                return best;
            }
            let (time, _, _) = self.advance(strip, header, 1)?;
            if time <= target {
                if best == Some(time) {
                    return None;
                }
                best = Some(best.map_or(time, |old: i64| old.max(time)));
            }
        }
        None
    }

    // Look at every sample from the start on. That takes milliseconds in a long film.
    fn walk(strip: &Strip, header: &[u8], target: i64) -> Self {
        let mut cursor = Self::default();
        let mut best = None;
        // Pictures are stored in decoding order, so times go back and forth.
        // Once decoding is past the target, no later picture precedes it.
        // Nothing before the first independent picture can be decoded.
        while best.is_none() || strip.present(cursor.dts) <= target.saturating_add(strip.early) {
            let here = cursor;
            let Some((time, _, key)) = cursor.advance(strip, header, 1) else {
                break;
            };
            if key && (time <= target || best.is_none()) {
                best = Some(here);
            }
        }
        best.unwrap_or_default()
    }

    // The same place by numbers alone. None if only a walk can tell.
    fn find(strip: &Strip, header: &[u8], target: i64) -> Option<Self> {
        let tables = &strip.tables;
        let keys = rows::<4>(&header[tables.keys.clone()]);
        let limit = target.saturating_add(strip.early);
        // How many samples a walk would look at.
        let (mut dts, mut before) = (0, 0);
        for row in rows::<8>(&header[tables.durations.clone()]) {
            let (same, step) = pair(row);
            let end = dts + i64::from(same) * i64::from(step);
            if step > 0 && strip.present(end) > limit {
                let ahead = limit.saturating_sub(strip.present(dts)).max(-1);
                let ahead = ahead.div_euclid(step.into()) + 1;
                before += ahead.min(same.into()) as u32;
                break;
            }
            (dts, before) = (end, before + same);
        }
        // How many of them are independent.
        let last = if tables.all_keys {
            before as usize
        } else if tables.sorted {
            keys.partition_point(|key| u32::from_be_bytes(*key) <= before)
        } else {
            return None;
        };
        let place = |key: usize| {
            let sample = if tables.all_keys {
                key as u32
            } else {
                u32::from_be_bytes(*keys.get(key)?).checked_sub(1)?
            };
            Some(Self::jump(tables, header, sample, key))
        };
        for key in (last.saturating_sub(LATE)..last).rev() {
            let here = place(key)?;
            let (time, ..) = { here }.advance(strip, header, 1)?;
            if time <= target {
                return Some(here);
            }
        }
        if last > LATE { None } else { place(0) }
    }

    // Right in front of a sample, which is this one in the list of independent samples.
    fn jump(tables: &Tables, header: &[u8], sample: u32, key: usize) -> Self {
        let (duration, dts) = Run::skip(rows(&header[tables.durations.clone()]), sample);
        let (offset, _) = Run::skip(rows(&header[tables.offsets.clone()]), sample);
        Self {
            sample,
            dts,
            duration,
            offset,
            key,
            ..Self::default()
        }
    }

    // Go from the start to the packet of plain sound that a time lies in.
    fn leap(mut self, strip: &Strip, header: &[u8], target: i64) -> Option<Self> {
        let tables = &strip.tables;
        let durations = rows(&header[tables.durations.clone()]);
        let (same, step) = loop {
            let same = self.duration.same(durations);
            let step = i64::from(self.duration.value);
            let next = self.dts + i64::from(same) * step;
            if same == tables.count - self.sample || strip.present(next) > target {
                break (same, step);
            }
            self.duration.left = 0;
            self.sample += same;
            self.dts = next;
        };
        let ahead = target.saturating_sub(strip.present(self.dts));
        let ahead = ahead.checked_div(step).unwrap_or(0);
        let ahead = ahead.clamp(0, i64::from(same) - 1) as u32;
        self.sample += ahead;
        self.locate(tables, header)?;
        // Packets start at the same places however one gets there.
        let back = (self.within(tables, header)?.1).min(ahead);
        self.sample -= back;
        self.left += back;
        self.at -= u64::from(back) * u64::from(tables.size);
        self.duration.left = same - (ahead - back);
        self.dts += i64::from(ahead - back) * step;
        Some(self)
    }

    // How many samples a packet of this chunk has, and how many of them are over. A chunk
    // is cut into equal parts, or a tiny one could be left at its end.
    fn within(&self, tables: &Tables, header: &[u8]) -> Option<(u32, u32)> {
        let row = rows::<12>(&header[tables.chunks.clone()]).get(self.row)?;
        let (_, samples) = pair(row.first_chunk()?);
        let part = samples.div_ceil(samples.div_ceil(tables.bundle));
        Some((part, (samples - self.left) % part))
    }

    // Step over samples of the same length, without looking up their place.
    fn advance(&mut self, strip: &Strip, header: &[u8], count: u32) -> Option<(i64, u64, bool)> {
        let tables = &strip.tables;
        if self.sample >= tables.count {
            return None;
        }
        self.sample += count;
        let key = tables.all_keys || {
            let keys = rows::<4>(&header[tables.keys.clone()]);
            while keys
                .get(self.key)
                .is_some_and(|key| u32::from_be_bytes(*key) < self.sample)
            {
                self.key += 1;
            }
            keys.get(self.key)
                .is_some_and(|key| u32::from_be_bytes(*key) == self.sample)
        };
        let offset = self.offset.next(rows(&header[tables.offsets.clone()]));
        // Version 0 calls these unsigned, yet writers store negative ones.
        let time = strip.present(self.dts + i64::from(offset.cast_signed()));
        let durations = rows(&header[tables.durations.clone()]);
        let duration = u64::from(self.duration.take(durations, count)) * u64::from(count);
        self.dts += duration.cast_signed();
        Some((time, duration, key))
    }

    // Find the chunk that holds the current sample.
    fn locate(&mut self, tables: &Tables, header: &[u8]) -> Option<()> {
        let chunks = rows::<12>(&header[tables.chunks.clone()]);
        let mut skip = self.sample;
        // Continue from the current chunk unless a seek has moved the cursor.
        for (i, row) in chunks.iter().enumerate() {
            let (first, samples) = pair(row.first_chunk()?);
            let next = match chunks.get(i + 1) {
                Some(row) => u64::from(pair(row.first_chunk()?).0),
                None => u64::MAX,
            };
            let whole = skip / samples;
            if u64::from(first) + u64::from(whole) < next {
                self.row = i;
                self.chunk = first + whole;
                skip %= samples;
                self.left = samples - skip;
                self.at = Self::position(tables, header, self.chunk)?;
                if tables.size > 0 {
                    let skipped = u64::from(skip) * u64::from(tables.size);
                    self.at = self.at.checked_add(skipped)?;
                } else {
                    for n in self.sample - skip..self.sample {
                        self.at = self.at.checked_add(Self::size(tables, header, n)?.into())?;
                    }
                }
                return Some(());
            }
            skip -= (next - u64::from(first)) as u32 * samples;
        }
        None
    }

    fn position(tables: &Tables, header: &[u8], chunk: u32) -> Option<u64> {
        let positions = &header[tables.positions.clone()];
        let i = chunk.checked_sub(1)? as usize;
        Some(if tables.wide {
            u64::from_be_bytes(*rows(positions).get(i)?)
        } else {
            u32::from_be_bytes(*rows(positions).get(i)?).into()
        })
    }

    fn size(tables: &Tables, header: &[u8], sample: u32) -> Option<u32> {
        if tables.size > 0 {
            return Some(tables.size);
        }
        let sizes = rows(&header[tables.sizes.clone()]);
        Some(u32::from_be_bytes(*sizes.get(sample as usize)?))
    }

    pub(super) fn next(&mut self, strip: &Strip, header: &[u8]) -> Option<Sample> {
        let tables = &strip.tables;
        // Everything from here on lies behind the end of the edit.
        if strip.end > 0 && strip.present(self.dts) >= strip.end.saturating_add(strip.early) {
            return None;
        }
        if self.chunk == 0 {
            self.locate(tables, header)?;
        } else if self.left == 0 {
            let chunks = rows::<12>(&header[tables.chunks.clone()]);
            self.chunk += 1;
            if let Some(next) = chunks.get(self.row + 1)
                && pair(next.first_chunk()?).0 == self.chunk
            {
                self.row += 1;
            }
            self.left = pair(chunks.get(self.row)?.first_chunk()?).1;
            self.at = Self::position(tables, header, self.chunk)?;
        }
        let mut count = 1;
        if tables.bundle > 0 {
            let (part, over) = self.within(tables, header)?;
            let durations = rows(&header[tables.durations.clone()]);
            count = (part - over).min(self.left);
            // Whatever follows a gap has a time of its own.
            count = count.min(self.duration.same(durations));
        }
        let size = Self::size(tables, header, self.sample)?.checked_mul(count)?;
        let (time, duration, key) = self.advance(strip, header, count)?;
        let offset = self.at;
        self.at = offset.checked_add(size.into())?;
        self.left -= count;
        Some(Sample {
            offset,
            size,
            time,
            duration: strip.lasts(time, duration),
            key,
            more: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::movie::{
        Movie,
        tests::{Sketch, atom, video, words},
    };
    use crate::file::{Format, Host};

    /// Numbers that look random and are the same in every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u32) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % u64::from(sides)) as u32
        }
    }

    // Every place in a track, as a walk and as numbers find it.
    fn compare(sketch: &Sketch, dice: &mut Dice) -> u32 {
        let mvhd = atom(b"mvhd", &[&words(&[0, 0, 0, 1000, 0])]);
        let header = [mvhd, sketch.build()].concat();
        // A table that makes no sense as a whole has nothing to compare.
        let Some(file) = Movie::open(header, 0, 1 << 32, Host::default()) else {
            return 0;
        };
        let Format::Movie(movie) = &file.format else {
            panic!("a movie");
        };
        let (strip, header) = (&movie.strips[0], &movie.header);
        let end: u32 = sketch.durations.iter().sum();
        let mut found = 0;
        for _ in 0..40 {
            let target = i64::from(dice.roll(end + end / 4 + 9)) - i64::from(end / 8);
            let walked = Cursor::walk(strip, header, target);
            let samples = |mut cursor: Cursor| {
                let next = || cursor.next(strip, header);
                std::iter::from_fn(next).take(30).collect::<Vec<_>>()
            };
            if let Some(cursor) = Cursor::find(strip, header, target) {
                found += 1;
                assert_eq!(samples(cursor), samples(walked), "{target}");
            }
        }
        found
    }

    #[test]
    fn numbers_find_the_same_place_as_a_walk() {
        let mut dice = Dice(88_172_645_463_325_252);
        let mut found = 0;
        for round in 0..300 {
            let count = 1 + dice.roll(900);
            // Some samples take no time, and some are shown before they are decoded.
            let durations = (0..count).map(|at| match round % 4 {
                0 => 40,
                1 if at > 0 && dice.roll(4) > 0 => 0,
                _ => 1 + dice.roll(90),
            });
            let durations: Vec<_> = durations.collect();
            let early = [0, 0, 100, 1_000][round % 4];
            let offsets = (0..count).map(|_| dice.roll(300) as i32 - early);
            let offsets: Vec<_> = offsets.collect();
            let keys: Vec<_> = (1..=count).filter(|_| dice.roll(20) == 0).collect();
            let sketch = Sketch {
                edits: &[],
                durations: &durations,
                offsets: if round % 5 == 0 { &[] } else { &offsets },
                keys: (round % 7 > 0).then_some(&*keys),
                chunks: &[count],
                ..video()
            };
            found += compare(&sketch, &mut dice);
        }
        assert!(found > 9_000, "{found}");
    }

    #[test]
    fn a_disordered_list_of_keys_takes_a_walk() {
        let sketch = |keys| Sketch {
            edits: &[],
            durations: &[40; 9],
            offsets: &[],
            keys: Some(keys),
            chunks: &[9],
            ..video()
        };
        assert_eq!(compare(&sketch(&[1, 4, 7]), &mut Dice(1)), 40);
        assert_eq!(compare(&sketch(&[1, 7, 4]), &mut Dice(1)), 0);
    }
}
