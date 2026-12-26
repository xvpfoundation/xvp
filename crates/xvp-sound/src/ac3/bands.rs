//! Neighboring frequencies that share a scale.

use crate::{Error, bits::Source};
use std::{iter::once, ops::Range};

/// Which sub-bands belong to the band below them. Every frame starts with the usual
/// answer, and a block can give another one for itself and those behind it.
#[derive(Clone, Copy, Debug)]
pub struct Joins {
    /// One bit for each sub-band.
    joined: u32,
    /// Whether the first block of the frame needed to know.
    is_early: bool,
}

impl Joins {
    pub const fn usual(joined: u32) -> Self {
        Self {
            joined,
            is_early: false,
        }
    }

    /// Read another answer if there is one. `must` tells that there has to be.
    ///
    /// If the first block did not need the bands, FFmpeg goes on with those of the last
    /// frame, so a stream for all decoders gives them again.
    pub fn read(
        &mut self,
        bits: &mut impl Source,
        block: usize,
        must: bool,
        parts: Range<usize>,
    ) -> Result<(), Error> {
        self.is_early |= block == 0;
        let fair = self.is_early || !bits.is_strict();
        if must || bits.valid(1, |code| fair || code == 1)? == 1 {
            for part in parts {
                self.joined = self.joined & !(1 << part) | bits.take(1)? << part;
            }
        }
        Ok(())
    }

    fn joins(self, part: usize) -> bool {
        self.joined >> part & 1 == 1
    }
}

#[derive(Clone, Debug)]
pub struct Bands {
    /// Where each starts, and where the last one ends.
    edges: Vec<usize>,
}

impl Bands {
    /// Join sub-bands. `start_of` tells where one starts.
    pub fn new(parts: Range<usize>, start_of: fn(usize) -> usize, joins: Joins) -> Self {
        let own = (parts.start + 1..parts.end).filter(|&part| !joins.joins(part));
        let starts = once(parts.start).chain(own).chain(once(parts.end));
        Self {
            edges: starts.map(start_of).collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.edges.len() - 1
    }

    pub fn iter(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.edges.windows(2).map(|pair| pair[0]..pair[1])
    }
}
