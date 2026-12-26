//! ISO BMFF Segment Index boxes. All offsets are relative to the end of sidx.

use super::{Index, MAX_MANIFEST_BYTES, MAX_SEGMENTS, Rendition, Resource, Result, Timeline};
use crate::{map::Map, time::Timescale};

fn take<const N: usize>(data: &mut &[u8]) -> Result<[u8; N]> {
    let (value, rest) = data.split_first_chunk().ok_or("Truncated DASH index.")?;
    *data = rest;
    Ok(*value)
}

fn word(data: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_be_bytes(take(data)?))
}

fn field(data: &mut &[u8], version: u8) -> Result<u64> {
    match version {
        0 => Ok(u64::from(word(data)?)),
        1 => Ok(u64::from_be_bytes(take(data)?)),
        _ => Err("Unknown DASH index version."),
    }
}

// A child reference can include the entire subsegment, not just its sidx.
// Fetch only the smallest possible nonempty v0 box, then any index tail.
const PREFIX: usize = 44;
const MAX_DEPTH: u8 = 8;
const MAX_BOX: u64 = 1024 * 1024;

/// Limits for a single presentation, shared by every track and period.
#[derive(Debug)]
pub struct IndexBudget {
    requests: usize,
    bytes: usize,
}

impl Default for IndexBudget {
    fn default() -> Self {
        Self {
            requests: 512,
            bytes: MAX_MANIFEST_BYTES,
        }
    }
}

impl IndexBudget {
    fn request(&mut self, start: u64, length: u64) -> Result<Resource> {
        if self.requests == 0 || length == 0 || length > MAX_BOX || length > self.bytes as u64 {
            return Err("DASH index request limit exceeded.");
        }
        let last = start
            .checked_add(length - 1)
            .ok_or("DASH range overflow.")?;
        let resource = Resource::new("#", Some((start, last)))?;
        self.requests -= 1;
        self.bytes -= length as usize;
        Ok(resource)
    }
}

#[derive(Debug)]
struct Reference {
    first: u64,
    size: u32,
    tick: u64,
    duration: u32,
    // Zero denotes a media reference, otherwise the depth of a child index.
    depth: u8,
}

/// Incrementally resolve a SegmentBase without performing I/O in the parser.
#[derive(Debug)]
pub struct IndexReader {
    /// What the manifest says about the segments.
    segments: Index,
    remaining: usize,
    request: Resource,
    prefix: Option<[u8; PREFIX]>,
    current: Option<Reference>,
    pending: Vec<Reference>,
    /// The track and its unit, set by the root index.
    clock: Option<(u32, Timescale)>,
    timing: Timeline,
    list: Vec<Resource>,
    // Child boxes may precede all media, or be interleaved with it.
    occupied: Map<u64, u64>,
}

/// What an index asks for after every response.
#[derive(Debug)]
pub enum IndexStep {
    /// Another range.
    More(Box<IndexReader>),
    /// Nothing. These are the segments.
    Done(Index),
}

impl Rendition {
    /// Start a bounded index traversal. Pass the same budget to every rendition
    /// and subtract the resulting leaf count from the presentation's segment limit.
    pub fn index_reader(&self, remaining: usize, budget: &mut IndexBudget) -> Result<IndexReader> {
        let range = self.index_range.as_ref().ok_or("Unexpected DASH index.")?;
        IndexReader::new(range, self.segments.clone(), remaining, budget)
    }

    /// Resolve a single flat index for hosts that cannot request nested boxes.
    pub fn load_index(&mut self, data: &[u8], remaining: usize) -> Result<usize> {
        let mut budget = IndexBudget::default();
        let reader = self.index_reader(remaining, &mut budget)?;
        match reader.provide(data, &mut budget)? {
            IndexStep::More(_) => Err("DASH index requires additional ranges."),
            IndexStep::Done(index) => {
                self.indexed(index);
                Ok(self.segments.len())
            }
        }
    }

    /// Take the segments that a complete index lists.
    pub fn indexed(&mut self, index: Index) {
        self.segments = index;
        self.index_range = None;
    }
}

fn header(data: &mut &[u8]) -> Result<u64> {
    let size = word(data)?;
    if &take::<4>(data)? != b"sidx" {
        return Err("Invalid DASH index type.");
    }
    let size = if size == 1 {
        u64::from_be_bytes(take(data)?)
    } else {
        u64::from(size)
    };
    if !(PREFIX as u64..=MAX_BOX).contains(&size) {
        return Err("Invalid DASH index size.");
    }
    Ok(size)
}

impl IndexReader {
    /// Read the index in `range` into what is known about the `segments`.
    pub fn new(
        range: &Resource,
        segments: Index,
        remaining: usize,
        budget: &mut IndexBudget,
    ) -> Result<Self> {
        let (first, last) = range.range.ok_or("Unexpected DASH index.")?;
        let size = last
            .checked_sub(first)
            .and_then(|n| n.checked_add(1))
            .filter(|&n| n >= PREFIX as u64)
            .ok_or("Invalid DASH index size.")?;
        let request = budget.request(first, size)?;
        Ok(Self {
            segments,
            remaining: remaining.min(MAX_SEGMENTS),
            request,
            prefix: None,
            current: None,
            pending: Vec::new(),
            clock: None,
            timing: Timeline::default(),
            list: Vec::new(),
            occupied: Map::new(),
        })
    }

    /// The exact range to read from the representation's original BaseURL.
    pub fn request(&self) -> &Resource {
        &self.request
    }

    /// Accept the requested bytes, and go on until the index is complete.
    pub fn provide(mut self, bytes: &[u8], budget: &mut IndexBudget) -> Result<IndexStep> {
        let (start, last) = self.request.range.ok_or("Missing DASH index range.")?;
        if bytes.len() as u64 != last - start + 1 {
            return Err("Invalid DASH index response length.");
        }
        if let Some(prefix) = self.prefix.take() {
            let full = [&prefix[..], bytes].concat();
            self.parse(start - PREFIX as u64, &full)?;
        } else {
            if let Some(child) = &self.current {
                let size = header(&mut &bytes[..])?;
                if size > u64::from(child.size) {
                    return Err("DASH index exceeds its parent reference.");
                }
                if size > PREFIX as u64 {
                    self.request = budget.request(last + 1, size - PREFIX as u64)?;
                    self.prefix = Some(*bytes.first_chunk().ok_or("Truncated DASH index.")?);
                    return Ok(IndexStep::More(Box::new(self)));
                }
            }
            self.parse(start, bytes)?;
        }
        while let Some(reference) = self.pending.pop() {
            let first = reference.first;
            if reference.depth != 0 {
                self.request = budget.request(first, PREFIX as u64)?;
                self.current = Some(reference);
                return Ok(IndexStep::More(Box::new(self)));
            }
            let last = first + u64::from(reference.size) - 1;
            let resource = Resource::new("#", Some((first, last)))?;
            if self.current.is_some() || !self.occupied.is_empty() {
                self.reserve(first, last)?;
            }
            self.timing.push(
                reference.tick,
                u64::from(reference.duration),
                1,
                self.remaining,
            )?;
            self.list.push(resource);
        }
        let mut index = self.segments;
        index.scale = self.clock.ok_or("Missing DASH index clock.")?.1;
        index.timing = self.timing;
        index.list = self.list;
        index.check()?;
        Ok(IndexStep::Done(index))
    }

    fn reserve(&mut self, first: u64, last: u64) -> Result<()> {
        if self
            .occupied
            .at_most(&last)
            .is_some_and(|(_, &end)| end >= first)
        {
            return Err("Overlapping DASH index ranges.");
        }
        self.occupied.insert(first, last);
        Ok(())
    }

    fn parse(&mut self, start: u64, mut data: &[u8]) -> Result<()> {
        let size = data.len() as u64;
        if header(&mut data)? != size {
            return Err("Invalid DASH index size.");
        }
        let version = take::<4>(&mut data)?[0];
        let track = word(&mut data)?;
        let scale = Timescale::new(word(&mut data)?).ok_or("Invalid DASH index timescale.")?;
        let mut tick = field(&mut data, version)?;
        let mut offset = (start + size)
            .checked_add(field(&mut data, version)?)
            .ok_or("DASH index overflow.")?;
        let count = (word(&mut data)? & 0xffff) as usize;
        // Every pending entry accounts for at least one future media segment.
        let base = self.pending.len();
        if count == 0 || self.list.len() + base + count > self.remaining || count * 12 != data.len()
        {
            return Err("Invalid DASH index count.");
        }
        let mut depth = 0;
        let mut end_tick = None;
        if let Some(child) = &self.current {
            if self.clock != Some((track, scale)) || tick != child.tick {
                return Err("Inconsistent DASH index clock.");
            }
            depth = child.depth;
            end_tick = Some(child.tick + u64::from(child.duration));
            self.reserve(start, start + size - 1)?;
        } else {
            self.clock = Some((track, scale));
        }
        self.pending.reserve(count);
        for _ in 0..count {
            let entry = word(&mut data)?;
            let child = entry >> 31 != 0;
            let size = entry & 0x7fff_ffff;
            let duration = word(&mut data)?;
            let _sap = word(&mut data)?;
            if size == 0 || duration == 0 || (child && (size < PREFIX as u32 || depth >= MAX_DEPTH))
            {
                return Err("Invalid DASH index reference.");
            }
            self.pending.push(Reference {
                first: offset,
                size,
                tick,
                duration,
                depth: if child { depth + 1 } else { 0 },
            });
            offset = offset
                .checked_add(u64::from(size))
                .ok_or("DASH range overflow.")?;
            tick = tick
                .checked_add(u64::from(duration))
                .ok_or("DASH timeline overflow.")?;
        }
        if end_tick.is_some_and(|end| tick != end) {
            return Err("Inconsistent DASH child duration.");
        }
        // Depth-first in presentation order, even when children and media alternate.
        self.pending[base..].reverse();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::seconds;

    const CHILD: u32 = 1 << 31;

    /// The next request, or none once the index is complete.
    fn next(step: IndexStep) -> Option<IndexReader> {
        match step {
            IndexStep::More(reader) => Some(*reader),
            IndexStep::Done(_) => None,
        }
    }

    fn done(step: IndexStep) -> Index {
        let IndexStep::Done(index) = step else {
            panic!("the index asks for more");
        };
        index
    }

    fn rendition(bytes: usize) -> Rendition {
        let xml = r#"<MPD mediaPresentationDuration="PT2S">
            <Period>
                <AdaptationSet mimeType="video/mp4" codecs="avc1.42E01E">
                    <Representation>
                        <BaseURL>movie.mp4</BaseURL>
                        <SegmentBase indexRange="100-143">
                            <Initialization range="0-99"/>
                        </SegmentBase>
                    </Representation>
                </AdaptationSet>
            </Period>
        </MPD>"#;
        let xml = xml.replace("100-143", &format!("100-{}", 99 + bytes));
        let mut p = super::super::parse_at(&xml, false, |_| None).unwrap();
        p.periods[0].video.remove(0)
    }

    fn index(tick: u32, offset: u32, entries: &[(u32, u32)]) -> Vec<u8> {
        let n = entries.len() as u32;
        [32 + 12 * n, 0x73696478, 0, 1, 1000, tick, offset, n]
            .into_iter()
            .chain(entries.iter().flat_map(|&(size, d)| [size, d, 0]))
            .flat_map(u32::to_be_bytes)
            .collect()
    }

    #[test]
    fn range_arithmetic_and_rejections() {
        let mut r = rendition(44);
        let mut data: Vec<_> = [44u32, 0x73696478, 0, 1, 1000, 0, 10, 1, 300, 2000, 0]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        assert!(r.load_index(&data[..43], 1).is_err());
        assert!(r.load_index(&data, 0).is_err());
        data[32] = 0x80;
        assert!(r.load_index(&data, 1).is_err());
        data[32] = 0;
        assert_eq!(r.load_index(&data, 1), Ok(1));
        assert_eq!(r.segments.get(0).unwrap().media.range, Some((154, 453)));
        assert_eq!(r.segments.end(), seconds(2.));
    }

    #[test]
    fn hierarchy_skips_media_and_publishes_only_leaf_ranges() {
        // The parent sizes include both child indexes and their media.
        let root = index(0, 10, &[(CHILD | 116, 1000), (CHILD | 74, 1000)]);
        let a = index(0, 0, &[(20, 500), (40, 500)]);
        let b = index(1000, 0, &[(30, 1000)]);
        let mut r = rendition(root.len());
        let mut budget = IndexBudget::default();
        let reader = r.index_reader(3, &mut budget).unwrap();
        assert_eq!(reader.request().range, Some((100, 155)));
        let reader = next(reader.provide(&root, &mut budget).unwrap()).unwrap();
        assert_eq!(reader.request().range, Some((166, 209)));
        let reader = next(reader.provide(&a[..44], &mut budget).unwrap()).unwrap();
        assert_eq!(reader.request().range, Some((210, 221)));
        let reader = next(reader.provide(&a[44..], &mut budget).unwrap()).unwrap();
        assert_eq!(reader.request().range, Some((282, 325)));
        r.indexed(done(reader.provide(&b, &mut budget).unwrap()));
        assert!(r.index_range.is_none());
        assert_eq!(r.segments.len(), 3);
        assert_eq!(r.segments.end(), seconds(2.));
        for (i, range) in [(222, 241), (242, 281), (326, 355)].into_iter().enumerate() {
            let segment = r.segments.get(i).unwrap();
            assert_eq!(segment.number, 1 + i as u64);
            assert_eq!(segment.start, seconds(i as f64 / 2.));
            assert_eq!(segment.media.range, Some(range));
            assert_eq!(segment.init.unwrap().range, Some((0, 99)));
        }
    }

    #[test]
    fn chained_indexes_use_local_offsets_and_64_bit_fields() {
        let root = index(0, 0, &[(20, 1000), (CHILD | 52, 1000)]);
        let child: Vec<u8> = [
            52u32,
            0x73696478,
            1 << 24,
            1,
            1000,
            0,
            1000,
            1,
            10,
            1,
            30,
            1000,
            0,
        ]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
        let mut r = rendition(root.len());
        let mut budget = IndexBudget::default();
        let reader = {
            let reader = r.index_reader(2, &mut budget).unwrap();
            next(reader.provide(&root, &mut budget).unwrap()).unwrap()
        };
        assert_eq!(reader.request().range, Some((176, 219)));
        let reader = next(reader.provide(&child[..44], &mut budget).unwrap()).unwrap();
        r.indexed(done(reader.provide(&child[44..], &mut budget).unwrap()));
        let first = 176 + 52 + (1u64 << 32) + 10;
        assert_eq!(r.segments.get(0).unwrap().media.range, Some((156, 175)));
        assert_eq!(
            r.segments.get(1).unwrap().media.range,
            Some((first, first + 29))
        );
    }

    #[test]
    fn invalid_children_and_exhausted_budgets_leave_the_rendition_untouched() {
        let root = index(0, 0, &[(CHILD | 44, 2000)]);
        let good = index(0, 0, &[(1, 2000)]);
        let r = rendition(root.len());
        let mut budget = IndexBudget::default();
        for byte in [3, 4, 8, 15, 19, 23, 39] {
            let reader = {
                let reader = r.index_reader(1, &mut budget).unwrap();
                next(reader.provide(&root, &mut budget).unwrap()).unwrap()
            };
            let mut corrupted = good.clone();
            corrupted[byte] ^= 1;
            assert!(reader.provide(&corrupted, &mut budget).is_err());
            assert!(r.index_range.is_some() && r.segments.is_empty());
        }
        for (requests, bytes) in [(1, 1000), (2, 87)] {
            let mut budget = IndexBudget { requests, bytes };
            let reader = r.index_reader(1, &mut budget).unwrap();
            assert!(reader.provide(&root, &mut budget).is_err());
        }
        let mut reader = r.index_reader(1, &mut budget).unwrap();
        for _ in 0..MAX_DEPTH {
            reader = next(reader.provide(&root, &mut budget).unwrap()).unwrap();
        }
        assert!(reader.provide(&root, &mut budget).is_err());
        assert!(r.index_range.is_some() && r.segments.is_empty());
    }

    #[test]
    fn siblings_cannot_alias_media_or_exceed_the_leaf_budget() {
        let root = index(0, 0, &[(CHILD | 56, 1000), (CHILD | 44, 1000)]);
        let first = index(0, 44, &[(1, 500), (1, 500)]);
        let second = index(1000, 1, &[(1, 1000)]);
        let r = rendition(root.len());
        let mut budget = IndexBudget::default();
        for remaining in [2, 3] {
            let reader = {
                let reader = r.index_reader(remaining, &mut budget).unwrap();
                next(reader.provide(&root, &mut budget).unwrap()).unwrap()
            };
            let reader = next(reader.provide(&first[..44], &mut budget).unwrap()).unwrap();
            let last = reader.provide(&first[44..], &mut budget);
            if remaining == 2 {
                assert!(last.is_err());
            } else {
                let reader = next(last.unwrap()).unwrap();
                assert!(reader.provide(&second, &mut budget).is_err());
            }
        }
        assert!(r.index_range.is_some() && r.segments.is_empty());
    }
}
