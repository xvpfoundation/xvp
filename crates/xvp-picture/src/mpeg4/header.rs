//! What a stream and its pictures say about themselves: clauses 6.2.2 to 6.2.5.

use super::tables::{INTER, INTRA, Tables, ZIGZAG};
use crate::{Colors, Error, bits::Source};

/// What all pictures of a stream have in common.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layer {
    pub width: usize,
    pub height: usize,
    /// Width and height of one sample.
    pub aspect: (u32, u32),
    /// Whether every picture is shown as soon as it is decoded, if the stream tells.
    pub prompt: Option<bool>,
    /// Ticks per second of the clock.
    pub clock: u32,
    pub interlaced: bool,
    /// How a moving background is described: with how many corners, and how exactly.
    pub warps: Option<(usize, u32)>,
    /// How coarse each frequency is, without and with another picture. None if all are
    /// the same.
    pub matrices: Option<[[u8; 64]; 2]>,
    /// Whether vectors count quarters of a sample, and not halves.
    pub quarters: bool,
    /// Whether a picture can be cut into parts that stand alone.
    pub parts: bool,
}

/// What kind of picture it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// It needs no other picture.
    Intra,
    /// It is made from the reference before it.
    Predicted,
    /// It is made from the references before and after it.
    Between,
    /// Like a predicted one, and its background can move as a whole.
    Warped,
}

/// The head of a picture.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Head {
    pub kind: Kind,
    /// Seconds since the last picture that told, and ticks.
    pub seconds: u32,
    pub ticks: u32,
    /// False repeats the picture before.
    pub coded: bool,
    /// Whether halves round down.
    pub down: bool,
    /// From which coarseness on the averages of blocks have no codes of their own.
    pub threshold: u32,
    pub top_first: bool,
    /// Whether all blocks store their frequencies by columns.
    pub columns: bool,
    /// How far the corners of the background moved.
    pub corners: [[i32; 2]; 3],
    /// How coarse the first macroblock is.
    pub scale: u32,
    /// How far vectors reach, before and after: each step doubles it.
    pub reach: [u32; 2],
}

/// The most samples of brightness that a picture can have. A few bytes of a damaged stream
/// could otherwise ask for 100 MB for each picture. The profiles end at 1280 by 720, but
/// files with 3840 by 2160 exist.
const MOST: usize = 4096 * 4096;

/// How many bits a number below a limit takes.
pub(super) fn bits_below(limit: u32) -> u32 {
    (limit.max(2) - 1).ilog2() + 1
}

/// The version of the standard that a stream follows, and whether it names one.
pub(super) fn version(bits: &mut impl Source) -> Result<(u32, bool), Error> {
    let named = bits.flag()?;
    Ok((if named { bits.take(4)? } else { 1 }, named))
}

/// What follows the version of a stream: its rank among others, if it is named, its
/// kind, and its colors. None if it does not tell, as most do not.
pub(super) fn colors(bits: &mut impl Source, named: bool) -> Result<Option<Colors>, Error> {
    if named {
        bits.take(3)?;
    }
    let video = bits.take(4)? == 1;
    if !video || !bits.flag()? {
        return Ok(None);
    }
    bits.take(3)?; // the kind of television that it was made for
    let full = bits.flag()?;
    let names = if bits.flag()? {
        let mut name = || Ok(bits.take(8)? as u8);
        Some([name()?, name()?, name()?])
    } else {
        None
    };
    Ok(Some(Colors { full, names }))
}

impl Layer {
    pub fn read(bits: &mut impl Source, version: u32) -> Result<Self, Error> {
        let mut version = version;
        bits.take(1)?; // whether it can be entered anywhere
        bits.take(8)?; // what the author calls its kind
        if bits.flag()? {
            version = bits.take(4)?;
            bits.take(3)?;
        }
        let aspect = match bits.valid(4, |ratio| ratio > 0)? {
            2 => (12, 11),
            3 => (10, 11),
            4 => (16, 11),
            5 => (40, 33),
            15 => (bits.take(8)?, bits.take(8)?),
            _ => (1, 1),
        };
        let mut prompt = None;
        if bits.flag()? {
            supported(bits.take(2)? == 1)?;
            prompt = Some(bits.flag()?);
            if bits.flag()? {
                // Buffers of a broadcast receiver.
                for count in [15, 15, 15] {
                    bits.take(count)?;
                    bits.one()?;
                }
                bits.take(14)?;
                bits.one()?;
                bits.take(15)?;
                bits.one()?;
            }
        }
        supported(bits.take(2)? == 0)?; // a shape other than a rectangle
        bits.one()?;
        let clock = bits.valid(16, |clock| clock > 0)?;
        bits.one()?;
        if bits.flag()? {
            bits.take(bits_below(clock))?; // how many ticks every picture lasts
        }
        bits.one()?;
        let width = bits.valid(13, |width| width > 0)? as usize;
        bits.one()?;
        let height = bits.valid(13, |height| height > 0)? as usize;
        bits.one()?;
        supported(width * height <= MOST)?;
        let interlaced = bits.flag()?;
        supported(bits.flag()?)?; // blocks that overlap
        let sprite = bits.take(if version == 1 { 1 } else { 2 })?;
        let warps = match sprite {
            0 => None,
            2 => {
                let points = bits.take(6)? as usize;
                let warps = (points, bits.take(2)?);
                let brightness = bits.flag()?;
                supported(points <= 3 && !brightness)?;
                Some(warps)
            }
            _ => return Err(Error::Unsupported),
        };
        supported(!bits.flag()?)?; // samples of more or less than 8 bits
        let matrices = if bits.flag()? {
            let mut matrix = |default: [u8; 64]| {
                if bits.flag()? {
                    matrix(bits)
                } else {
                    Ok(default)
                }
            };
            Some([matrix(INTRA)?, matrix(INTER)?])
        } else {
            None
        };
        let quarters = version != 1 && bits.flag()?;
        supported(bits.flag()?)?; // estimates of how much work it is
        let parts = !bits.flag()?;
        supported(!bits.flag()?)?; // vectors apart from frequencies
        if version != 1 {
            supported(!bits.flag()?)?; // messages back to the sender
            supported(!bits.flag()?)?; // pictures of half the size
        }
        supported(!bits.flag()?)?; // layers that build on each other
        Ok(Self {
            width,
            height,
            aspect,
            prompt,
            clock,
            interlaced,
            warps,
            matrices,
            quarters,
            parts,
        })
    }

    /// A stream that uses nothing special.
    #[cfg(test)]
    pub fn simple(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            aspect: (1, 1),
            prompt: None,
            clock: 25,
            interlaced: false,
            warps: None,
            matrices: None,
            quarters: false,
            parts: false,
        }
    }

    /// How many macroblocks there are in a row, and how many rows.
    pub fn size(&self) -> (usize, usize) {
        (self.width.div_ceil(16), self.height.div_ceil(16))
    }
}

fn supported(is: bool) -> Result<(), Error> {
    is.then_some(()).ok_or(Error::Unsupported)
}

/// How coarse each frequency is, in the order of a block. The last number stands for the
/// rest.
fn matrix(bits: &mut impl Source) -> Result<[u8; 64], Error> {
    let mut matrix = [0; 64];
    let mut last = 0;
    for (at, &place) in ZIGZAG.iter().enumerate() {
        let value = bits.valid(8, |value| value > 0 || at > 0)? as u8;
        if value == 0 {
            for &place in &ZIGZAG[at..] {
                matrix[usize::from(place)] = last;
            }
            break;
        }
        last = value;
        matrix[usize::from(place)] = value;
    }
    Ok(matrix)
}

impl Head {
    /// The head of a picture that says nothing special.
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            seconds: 0,
            ticks: 0,
            coded: true,
            down: false,
            threshold: 0,
            top_first: false,
            columns: false,
            corners: [[0; 2]; 3],
            scale: 1,
            reach: [1; 2],
        }
    }

    pub fn read(bits: &mut impl Source, layer: &Layer, tables: &Tables) -> Result<Self, Error> {
        let kind = match bits.valid(2, |kind| kind < 3 || layer.warps.is_some())? {
            0 => Kind::Intra,
            1 => Kind::Predicted,
            2 => Kind::Between,
            _ => Kind::Warped,
        };
        let mut head = Self::new(kind);
        (head.seconds, head.ticks) = time(bits, layer)?;
        head.coded = bits.flag()?;
        if !head.coded {
            return Ok(head);
        }
        if matches!(kind, Kind::Predicted | Kind::Warped) {
            head.down = bits.flag()?;
        }
        head.threshold = threshold(bits)?;
        if layer.interlaced {
            head.top_first = bits.flag()?;
            head.columns = bits.flag()?;
        }
        if kind == Kind::Warped {
            head.corners = corners(bits, layer, tables)?;
        }
        head.scale = bits.valid(5, |scale| scale > 0)?;
        head.read_reach(bits)?;
        Ok(head)
    }

    fn read_reach(&mut self, bits: &mut impl Source) -> Result<(), Error> {
        if self.kind != Kind::Intra {
            self.reach[0] = bits.valid(3, |reach| reach > 0)?;
        }
        if self.kind == Kind::Between {
            self.reach[1] = bits.valid(3, |reach| reach > 0)?;
        }
        Ok(())
    }

    /// The head of the picture again, in the middle of it. It helps those who missed the
    /// first one.
    pub fn repeat(
        &self,
        bits: &mut impl Source,
        layer: &Layer,
        tables: &Tables,
    ) -> Result<(), Error> {
        time(bits, layer)?;
        bits.take(2)?;
        threshold(bits)?;
        if self.kind == Kind::Warped {
            corners(bits, layer, tables)?;
        }
        self.clone().read_reach(bits)
    }

    /// How many zeros are in front of a part of this picture.
    pub fn zeros(&self) -> u32 {
        let [before, after] = self.reach;
        match self.kind {
            Kind::Intra => 16,
            Kind::Between => (15 + before.max(after)).max(17),
            _ => 15 + before,
        }
    }
}

fn time(bits: &mut impl Source, layer: &Layer) -> Result<(u32, u32), Error> {
    let mut seconds = 0;
    while bits.valid(1, |more| more == 0 || seconds < 60 * 60)? == 1 {
        seconds += 1;
    }
    bits.one()?;
    let ticks = bits.valid(bits_below(layer.clock), |ticks| ticks < layer.clock)?;
    bits.one()?;
    Ok((seconds, ticks))
}

fn threshold(bits: &mut impl Source) -> Result<u32, Error> {
    Ok(match bits.take(3)? {
        0 => 32,
        7 => 0,
        step => 11 + 2 * step,
    })
}

fn corners(bits: &mut impl Source, layer: &Layer, tables: &Tables) -> Result<[[i32; 2]; 3], Error> {
    let mut corners = [[0; 2]; 3];
    let count = layer.warps.map_or(0, |(points, _)| points);
    for value in corners.iter_mut().take(count).flatten() {
        let length = bits.symbol(&tables.corner, |_| true)?.into();
        *value = difference(bits.take(length)?, length);
        bits.one()?;
    }
    Ok(corners)
}

/// What so many bits stand for. A number that begins with a zero is negative.
pub(super) fn difference(value: u32, length: u32) -> i32 {
    let negative = length > 0 && value >> (length - 1) == 0;
    value as i32 - if negative { (1 << length) - 1 } else { 0 }
}
