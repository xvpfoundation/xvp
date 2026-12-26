//! Step through the blocks of a file, from any cluster on.

use super::ebml::{self, HEAD};
use super::id;
use crate::file::window::{Need, Window};
use std::ops::Range;

/// How far one read looks for the next cluster behind damage.
const SEARCH: usize = 128 * 1024;
/// A lace has at most 256 frames, and each states its size in at most this many
/// bytes.
const LACES: usize = 1 + 255 * 8;

/// A stretch of the file with blocks of the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cluster {
    /// Nothing if a live recording did not know.
    end: Option<u64>,
    /// In units of the file.
    time: Option<u64>,
}

/// A block with facts around it.
#[derive(Clone, Copy, Debug)]
struct Group {
    end: u64,
    block: Option<Block>,
    duration: Option<u64>,
    /// It refers to another block, so decoding cannot start here.
    refers: bool,
}

/// How the frames of a block lie in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lacing {
    None,
    Xiph,
    Fixed,
    Ebml,
}

/// One or more frames of one track. All times are in units of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// The number of the track.
    pub track: u64,
    /// When the first frame begins.
    pub time: i64,
    /// How long all of them last, if the file tells.
    pub duration: Option<u64>,
    /// Whether decoding can start here.
    pub key: bool,
    lacing: Lacing,
    start: u64,
    end: u64,
}

impl Block {
    // `data` is what follows the head of the element. The frames end at `end`.
    fn read(data: &[u8], at: u64, end: u64, cluster: u64, simple: bool) -> Option<Self> {
        let (length, track) = ebml::number(data)?;
        let &[high, low, flags] = data.get(length..)?.first_chunk()?;
        let start = at + length as u64 + 3;
        (start <= end).then_some(Self {
            track: track?,
            time: i64::try_from(cluster)
                .ok()?
                .checked_add(i16::from_be_bytes([high, low]).into())?,
            duration: None,
            key: simple && flags & 0x80 != 0,
            lacing: match flags >> 1 & 3 {
                0 => Lacing::None,
                1 => Lacing::Xiph,
                2 => Lacing::Fixed,
                _ => Lacing::Ebml,
            },
            start,
            end,
        })
    }

    /// Where each frame lies. Nothing for a lace that contradicts itself.
    pub fn frames(&self, window: &Window) -> Result<Vec<Range<u64>>, Need> {
        let size = self.end - self.start;
        if self.lacing == Lacing::None {
            return Ok(std::iter::once(self.start..self.end).collect());
        }
        let most = usize::try_from(size).unwrap_or(LACES).min(LACES);
        let data = window.view(self.start, most)?;
        let sizes = self.sizes(data, size);
        Ok(sizes.unwrap_or_default())
    }

    fn sizes(&self, data: &[u8], size: u64) -> Option<Vec<Range<u64>>> {
        let (&more, mut rest) = data.split_first()?;
        let mut sizes: Vec<u64> = Vec::with_capacity(usize::from(more) + 1);
        // The last frame takes what the others leave.
        match self.lacing {
            Lacing::Fixed => {
                let count = u64::from(more) + 1;
                if !(size - 1).is_multiple_of(count) {
                    return None;
                }
                sizes.resize(more.into(), (size - 1) / count);
            }
            Lacing::Xiph => {
                for _ in 0..more {
                    let mut frame = 0;
                    loop {
                        let &byte = rest.split_off_first()?;
                        frame += u64::from(byte);
                        if byte < 255 {
                            break;
                        }
                    }
                    sizes.push(frame);
                }
            }
            _ => {
                for i in 0..more {
                    let (length, value) = ebml::number(rest)?;
                    rest = &rest[length..];
                    let frame = if i == 0 {
                        value?
                    } else {
                        // The difference from the one before, moved to be positive.
                        let middle = (1_i64 << (7 * length - 1)) - 1;
                        let step = value.map_or(middle + 1, u64::cast_signed) - middle;
                        sizes.last()?.checked_add_signed(step)?
                    };
                    sizes.push(frame);
                }
            }
        }
        let mut at = self.end - size + (data.len() - rest.len()) as u64;
        let mut frames = Vec::with_capacity(sizes.len() + 1);
        for frame in sizes {
            let end = at.checked_add(frame).filter(|&end| end <= self.end)?;
            frames.push(at..end);
            at = end;
        }
        frames.push(at..self.end);
        Some(frames)
    }
}

/// A place between two elements, and what surrounds it.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    at: u64,
    /// Where the blocks of the file end.
    end: u64,
    cluster: Option<Cluster>,
    group: Option<Group>,
    /// Where the element of the last block begins.
    last: u64,
    /// Something is damaged, and the next cluster is not found yet.
    lost: bool,
}

impl Walk {
    /// Start at a cluster, or at anything in front of one.
    pub fn new(at: u64, end: u64) -> Self {
        Self {
            at,
            end,
            cluster: None,
            group: None,
            last: at,
            lost: false,
        }
    }

    /// The same place, but in front of the last block.
    pub fn again(&self) -> Self {
        Self {
            at: self.last,
            group: None,
            ..*self
        }
    }

    /// How far into the file this place is.
    pub fn reached(&self) -> u64 {
        self.at
    }

    /// The next block of any track, or nothing at the end of the file.
    ///
    /// Damage costs the rest of its cluster. The walk goes on with the next one.
    pub fn next(&mut self, window: &Window) -> Result<Option<Block>, Need> {
        loop {
            if self.lost {
                let found = find(window, &mut self.at, self.end)?;
                (self.at, self.lost) = (found.unwrap_or(self.end), false);
            }
            if let Some(group) = self.group.filter(|group| self.at >= group.end) {
                self.group = None;
                if let Some(block) = group.block {
                    return Ok(Some(Block {
                        duration: group.duration,
                        key: !group.refers,
                        ..block
                    }));
                }
                continue;
            }
            let over = |cluster: Cluster| cluster.end.is_some_and(|end| self.at >= end);
            if self.cluster.is_some_and(over) {
                self.cluster = None;
            }
            if self.at >= self.end {
                return Ok(None);
            }
            let Some(head) = ebml::head(window.view(self.at, HEAD)?) else {
                self.lose();
                continue;
            };
            let start = self.at + head.length as u64;
            let end = head.size.and_then(|size| start.checked_add(size));
            if head.id == id::CLUSTER {
                (self.at, self.group) = (start, None);
                self.cluster = Some(Cluster { end, time: None });
                continue;
            }
            // Nothing else inside a cluster may have an unknown size, and nothing
            // may stick out of what surrounds it.
            let outer = self.group.map(|group| group.end);
            let outer = outer.or(self.cluster.and_then(|cluster| cluster.end));
            let fits = |end: &u64| outer.is_none_or(|outer| *end <= outer);
            let Some(end) = end.filter(fits) else {
                self.lose();
                continue;
            };
            if end > self.end {
                return Ok(None); // Cut off.
            }
            if let Some(group) = &mut self.group {
                match head.id {
                    id::BLOCK => {
                        let data = window.view(start, HEAD)?;
                        let time = self.cluster.and_then(|cluster| cluster.time);
                        group.block =
                            time.and_then(|time| Block::read(data, start, end, time, false));
                    }
                    id::BLOCK_DURATION => {
                        group.duration = Some(ebml::uint(value(window, start, end)?));
                    }
                    id::REFERENCE_BLOCK => group.refers = true,
                    _ => {}
                }
                self.at = end;
                continue;
            }
            match (head.id, &mut self.cluster) {
                (id::TIMESTAMP, Some(cluster)) => {
                    cluster.time = Some(ebml::uint(value(window, start, end)?));
                }
                (id::SIMPLE_BLOCK, Some(cluster)) => {
                    let data = window.view(start, HEAD)?;
                    let time = cluster.time;
                    let block = time.and_then(|time| Block::read(data, start, end, time, true));
                    (self.last, self.at) = (self.at, end);
                    if block.is_some() {
                        return Ok(block);
                    }
                    continue;
                }
                (id::BLOCK_GROUP, Some(_)) => {
                    (self.last, self.at) = (self.at, start);
                    self.group = Some(Group {
                        end,
                        block: None,
                        duration: None,
                        refers: false,
                    });
                    continue;
                }
                // Something between clusters, which ends one of unknown size.
                (id::CUES | id::TAGS | id::SEEK_HEAD | id::CHAPTERS | id::ATTACHMENTS, _) => {
                    self.cluster = None;
                }
                _ => {}
            }
            self.at = end;
        }
    }

    // Go on with the next cluster.
    fn lose(&mut self) {
        (self.cluster, self.group) = (None, None);
        (self.at, self.lost) = (self.at + 1, true);
    }
}

// The body of a number. A longer one is damage, and its first bytes will do.
fn value(window: &Window, start: u64, end: u64) -> Result<&[u8], Need> {
    window.view(start, (end - start).min(8) as usize)
}

/// Look for the name of a cluster. It can also stand in the middle of a picture.
/// The place to look moves on with every read.
pub fn find(window: &Window, at: &mut u64, end: u64) -> Result<Option<u64>, Need> {
    let name = id::CLUSTER.to_be_bytes();
    while *at < end {
        let data = window.view(*at, SEARCH)?;
        if let Some(found) = data.windows(4).position(|part| part == name) {
            let found = *at + found as u64;
            return Ok((found < end).then_some(found));
        }
        if data.len() < SEARCH {
            break;
        }
        // The name can lie across two reads.
        *at += data.len() as u64 - 3;
    }
    Ok(None)
}

/// The time of the cluster at a place, or nothing if there is none.
pub fn time(window: &Window, at: u64) -> Result<Option<u64>, Need> {
    // Checksums and the like can come first.
    let data = window.view(at, 64)?;
    let Some(head) = ebml::head(data).filter(|head| head.id == id::CLUSTER) else {
        return Ok(None);
    };
    let first = ebml::Elements(&data[head.length..]).find(|(name, _)| *name == id::TIMESTAMP);
    Ok(first.map(|(_, body)| ebml::uint(body)))
}
