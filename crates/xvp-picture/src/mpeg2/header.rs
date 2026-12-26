//! What a stream and its pictures say about themselves: clauses 6.2.2 and 6.2.3.

use super::Fields;
use super::tables::{INTER, INTRA, ZIGZAG};
use crate::{Error, bits::Source};

/// What all pictures of a stream have in common.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sequence {
    pub width: usize,
    pub height: usize,
    /// The number that stands for a shape: that of a sample in MPEG-1, and that of the
    /// whole picture in MPEG-2.
    pub ratio: u32,
    /// The part of the pictures that a television should show, if the stream names one.
    pub window: Option<[u32; 2]>,
    /// Whether it is MPEG-1. That has no fields, and says less about its pictures.
    pub old: bool,
    /// Whether no picture has two fields.
    pub progressive: bool,
    /// Whether the colors have as many lines as the brightness.
    pub tall: bool,
    /// Whether every picture is shown as soon as it is decoded.
    pub prompt: bool,
    /// How coarse each frequency is: without and with another picture, and then the same
    /// for the colors. Only tall colors have numbers of their own.
    pub matrices: [[u8; 64]; 4],
}

/// The most samples of brightness that a picture can have. A few bytes of a damaged stream
/// could otherwise ask for 400 MB for each picture. The levels end at 1920 by 1152.
const MOST: usize = 4096 * 4096;

/// The height of a sample whose width is 10,000, for each number of an MPEG-1 stream:
/// clause 2.4.3.2 of ISO/IEC 11172-2.
const HEIGHTS: [u32; 14] = [
    10_000, 6_735, 7_031, 7_615, 8_055, 8_437, 8_935, 9_157, 9_815, 10_255, 10_695, 10_950, 11_575,
    12_015,
];

impl Sequence {
    /// The head of a stream. It is MPEG-1 until an [extension](Self::extend) follows.
    pub fn read(bits: &mut impl Source) -> Result<Self, Error> {
        let width = bits.valid(12, |width| width > 0)? as usize;
        let height = bits.valid(12, |height| height > 0)? as usize;
        let ratio = bits.take(4)?;
        bits.take(4)?; // how many pictures there are in a second
        bits.take(9)?; // how many bits
        bits.take(9)?;
        bits.one()?;
        bits.take(11)?; // how much a receiver has to store
        let mut sequence = Self {
            width,
            height,
            ratio,
            window: None,
            old: true,
            progressive: true,
            tall: false,
            prompt: false,
            matrices: [INTRA, INTER, INTRA, INTER],
        };
        sequence.read_matrices(bits, false)?;
        sequence.checked()
    }

    fn checked(self) -> Result<Self, Error> {
        if self.width * self.height > MOST {
            return Err(Error::Unsupported);
        }
        Ok(self)
    }

    /// What only an MPEG-2 stream says.
    pub fn extend(&self, bits: &mut impl Source) -> Result<Self, Error> {
        bits.take(8)?; // the profile and the level
        let progressive = bits.flag()?;
        let tall = match bits.valid(2, |colors| colors > 0)? {
            1 => false,
            2 => true,
            _ => return Err(Error::Unsupported), // colors as wide as the brightness
        };
        let width = self.width % 4096 + 4096 * bits.take(2)? as usize;
        let height = self.height % 4096 + 4096 * bits.take(2)? as usize;
        bits.take(13)?;
        bits.take(8)?;
        let prompt = bits.flag()?;
        bits.take(7)?;
        let sequence = Self {
            width,
            height,
            old: false,
            progressive,
            tall,
            prompt,
            ..self.clone()
        };
        sequence.checked()
    }

    /// The same with everything that the last one said and MPEG-1 does not. A stream repeats
    /// its head all the time, so that is right if only the extension got lost. None if this
    /// is something else.
    pub fn like(&self, last: &Self) -> Option<Self> {
        let same = [self.width, self.height] == [last.width, last.height].map(|size| size % 4096);
        (same && !last.old).then(|| Self {
            matrices: self.matrices,
            ..last.clone()
        })
    }

    /// The part to show, and the names of the colors as ITU-T H.273 counts them.
    pub fn display(&mut self, bits: &mut impl Source) -> Result<Option<[u8; 3]>, Error> {
        bits.take(3)?; // the kind of television that it was made for
        let names = if bits.flag()? {
            let mut name = || Ok(bits.take(8)? as u8);
            Some([name()?, name()?, name()?])
        } else {
            None
        };
        let width = bits.take(14)?;
        bits.take(1)?;
        let height = bits.take(14)?;
        self.window = (width > 0 && height > 0).then_some([width, height]);
        Ok(names)
    }

    /// Numbers for how coarse each frequency is. A stream can change them before any
    /// picture, and then also those of the colors.
    pub fn read_matrices(&mut self, bits: &mut impl Source, colors: bool) -> Result<(), Error> {
        for at in 0..if colors { 4 } else { 2 } {
            if bits.flag()? {
                let own = matrix(bits)?;
                self.matrices[at] = own;
                if at < 2 {
                    self.matrices[at + 2] = own;
                }
            }
        }
        Ok(())
    }

    /// How many macroblocks there are in a row, and how many rows. Two fields have as many
    /// rows, so their number is even.
    pub fn size(&self) -> (usize, usize) {
        let down = self.height.div_ceil(16);
        let down = if self.progressive {
            down
        } else {
            down.next_multiple_of(2)
        };
        (self.width.div_ceil(16), down)
    }

    /// The width and height of one sample.
    pub fn aspect(&self) -> (u32, u32) {
        if self.old {
            let number = (self.ratio as usize).checked_sub(1);
            let height = number.and_then(|number| HEIGHTS.get(number));
            return height.map_or((1, 1), |height| reduced(10_000, *height));
        }
        // The widest shape that has a number.
        let widest = 221;
        let (wide, high) = match self.ratio {
            2 => (4, 3),
            3 => (16, 9),
            4 => (widest, 100),
            _ => return (1, 1),
        };
        let all = [self.width as u32, self.height as u32];
        let shape = |[width, height]: [u32; 2]| (wide * height, high * width);
        if let Some(window) = self.window {
            // The shape is that of the window: clause 6.3.3. DVDs name a window that cuts
            // off the sides of a wide picture, and mean the whole picture nevertheless.
            // That would then be wider than any.
            let (x, y) = shape(window);
            let [width, height] = all.map(u64::from);
            if 100 * u64::from(x) * width <= u64::from(widest) * u64::from(y) * height {
                return reduced(x, y);
            }
        }
        let (x, y) = shape(all);
        reduced(x, y)
    }
}

/// The same ratio in the smallest numbers.
fn reduced(x: u32, y: u32) -> (u32, u32) {
    let (mut a, mut b) = (x, y);
    while b > 0 {
        (a, b) = (b, a % b);
    }
    (x / a.max(1), y / a.max(1))
}

/// How coarse each frequency is. It always comes in the usual order.
fn matrix(bits: &mut impl Source) -> Result<[u8; 64], Error> {
    let mut matrix = [0; 64];
    for place in ZIGZAG {
        matrix[usize::from(place)] = bits.valid(8, |value| value > 0)? as u8;
    }
    Ok(matrix)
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
    /// It has nothing but the average of each block. An MPEG-1 stream for searching has
    /// only such pictures.
    Averages,
}

/// The head of a picture, which is a frame or one of its fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Head {
    pub kind: Kind,
    /// Its place among those that are shown. Both fields of a frame have the same.
    pub number: u32,
    /// Which field it is: the lower one, or the upper one with the first line. None if it
    /// has all lines.
    pub lower: Option<bool>,
    /// How far vectors reach, before and after, across and down: each step doubles it.
    pub reach: [[u32; 2]; 2],
    /// Whether vectors count whole samples and not halves, before and after.
    pub whole: [bool; 2],
    /// How many bits an average has more than eight.
    pub precision: u32,
    /// Whether the upper field is shown first.
    pub upper_first: bool,
    /// Whether no macroblock treats the lines of the two fields differently.
    pub plain: bool,
    /// Whether macroblocks have a vector even if they need no other picture. It helps to
    /// replace the ones below them.
    pub helped: bool,
    /// Which of the two ways to count is used for how coarse a macroblock is.
    pub steep: bool,
    /// Whether macroblocks without another picture have codes of their own.
    pub other_codes: bool,
    /// Whether all blocks store their frequencies by columns.
    pub columns: bool,
    /// Whether the picture is shown for longer than usual.
    pub repeated: bool,
    /// Whether both fields show the same moment.
    pub at_once: bool,
    /// Whether it said what only MPEG-2 pictures say.
    pub extended: bool,
}

impl Head {
    /// The head of an MPEG-1 picture.
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            number: 0,
            lower: None,
            reach: [[1; 2]; 2],
            whole: [false; 2],
            precision: 0,
            upper_first: true,
            plain: true,
            helped: false,
            steep: false,
            other_codes: false,
            columns: false,
            repeated: false,
            at_once: true,
            extended: false,
        }
    }

    pub fn read(bits: &mut impl Source) -> Result<Self, Error> {
        let number = bits.take(10)?;
        let kind = match bits.valid(3, |kind| (1..5).contains(&kind))? {
            1 => Kind::Intra,
            2 => Kind::Predicted,
            3 => Kind::Between,
            _ => Kind::Averages,
        };
        let mut head = Self {
            number,
            ..Self::new(kind)
        };
        bits.take(16)?; // how full the store of a receiver is
        let sides = match kind {
            Kind::Predicted => 1,
            Kind::Between => 2,
            _ => 0,
        };
        for side in 0..sides {
            head.whole[side] = bits.flag()?;
            // MPEG-2 says it elsewhere, so there it can be anything.
            head.reach[side] = [bits.take(3)?; 2];
        }
        Ok(head)
    }

    /// What only an MPEG-2 picture says.
    pub fn extend(&mut self, bits: &mut impl Source) -> Result<(), Error> {
        // Vectors that the picture does not have reach nowhere.
        let kind = self.kind;
        let mut reach = [[0; 2]; 2];
        for reach in reach.iter_mut().flatten() {
            *reach = bits.take(4)?;
        }
        self.precision = bits.take(2)?;
        self.lower = match bits.valid(2, |lines| lines > 0)? {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        };
        self.upper_first = bits.flag()?;
        self.plain = bits.flag()?;
        self.helped = bits.flag()?;
        self.steep = bits.flag()?;
        self.other_codes = bits.flag()?;
        self.columns = bits.flag()?;
        self.repeated = bits.flag()?;
        bits.take(1)?;
        self.at_once = bits.flag()?;
        self.reach = reach;
        self.whole = [false; 2];
        let sides = match kind {
            Kind::Averages => return Err(Error::Damaged),
            Kind::Between => 2,
            Kind::Intra if !self.helped => 0,
            _ => 1,
        };
        let mut used = reach.iter().take(sides).flatten();
        if !used.all(|reach| (1..10).contains(reach)) {
            return Err(Error::Damaged);
        }
        self.extended = true;
        Ok(())
    }

    /// What somebody who paints the picture has to know about its fields.
    pub fn fields(&self, sequence: &Sequence) -> Fields {
        let count = match (self.repeated, sequence.progressive, self.upper_first) {
            (true, true, true) => 6,
            (true, true, false) => 4,
            (true, false, _) if self.at_once => 3,
            _ => 2,
        };
        Fields {
            apart: !self.at_once,
            // One that comes alone is shown before the next one.
            upper_first: self.lower.map_or(self.upper_first, |lower| !lower),
            count,
        }
    }
}

/// Bytes that no standard has given a meaning yet.
pub(super) fn skip_extra(bits: &mut impl Source) -> Result<(), Error> {
    while bits.flag()? {
        bits.take(8)?;
    }
    Ok(())
}

/// How pictures belong together: whether those before the first one can do without the last
/// group, and whether that is missing.
pub(super) fn group(bits: &mut impl Source) -> Result<(bool, bool), Error> {
    bits.take(13)?; // the time of day
    bits.take(12)?;
    Ok((bits.flag()?, bits.flag()?))
}
