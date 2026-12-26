//! What a frame says about itself before its sound begins.

use crate::{Error, Place, bits::Source};

/// Bits per second in thousands: Table 4.13.
const SPEEDS: [usize; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];

pub const RATES: [u32; 3] = [48_000, 44_100, 32_000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It stands for itself.
    Whole,
    /// It adds channels to the whole one before it, or replaces some of them.
    Extra,
}

#[derive(Clone, Debug)]
pub struct Header {
    /// How many bytes the frame has.
    pub size: usize,
    /// The place of the sample rate in [`RATES`].
    pub rate: usize,
    /// How many blocks of 256 samples follow.
    pub blocks: usize,
    pub kind: Kind,
    /// Which program of the stream it belongs to, or which extra part of one it is.
    pub number: u32,
    /// Which full channels there are: Table 4.3.
    pub mode: usize,
    /// Whether there is a channel for low effects.
    pub low: bool,
    /// Where the channels of an extra frame belong, one bit per place.
    pub map: Option<u32>,
    /// Whether a frame of Enhanced AC-3 can be turned back into AC-3. It then holds
    /// some values for that. None for AC-3 itself.
    pub enhanced: Option<bool>,
}

impl Header {
    /// Whether the frame at the start of the data is Enhanced AC-3. Its version is at
    /// the same place in both formats.
    pub fn is_enhanced(data: &[u8]) -> bool {
        data.get(5).is_some_and(|byte| byte >> 3 > 10)
    }

    pub fn read(bits: &mut impl Source, enhanced: bool) -> Result<Self, Error> {
        bits.valid(16, |sync| sync == 0x0b77)?;
        if enhanced {
            Self::enhanced(bits)
        } else {
            Self::plain(bits)
        }
    }

    /// How many channels have the full range of frequencies.
    pub fn full(&self) -> usize {
        [2, 1, 2, 3, 3, 4, 4, 5][self.mode]
    }

    /// Clauses 4.3.1 and 4.3.2.
    fn plain(bits: &mut impl Source) -> Result<Self, Error> {
        bits.skip(16)?;
        let rate = bits.valid(2, |code| code < 3)? as usize;
        let code = bits.valid(6, |code| code < 38)? as usize;
        let speed = SPEEDS[code / 2];
        let words = match rate {
            0 => 2 * speed,
            // This rate does not come out even, so frames of two sizes take turns.
            1 => speed * 1000 * 1536 / 16 / 44_100 + code % 2,
            _ => 3 * speed,
        };
        if bits.take(5)? > 8 {
            return Err(Error::Unsupported);
        }
        bits.skip(3)?;
        let mode = bits.take(3)? as usize;
        if mode & 1 == 1 && mode != 1 {
            bits.skip(2)?;
        }
        if mode & 4 == 4 {
            bits.skip(2)?;
        }
        if mode == 2 {
            bits.skip(2)?;
        }
        let low = bits.flag()?;
        // Two independent channels bring two sets of descriptions.
        for _ in 0..if mode == 0 { 2 } else { 1 } {
            bits.skip(5)?;
            bits.optional(8)?;
            bits.optional(8)?;
            bits.optional(7)?;
        }
        bits.skip(2)?;
        bits.optional(14)?;
        bits.optional(14)?;
        additions(bits)?;
        Ok(Self {
            size: 2 * words,
            rate,
            blocks: 6,
            kind: Kind::Whole,
            number: 0,
            mode,
            low,
            map: None,
            enhanced: None,
        })
    }

    /// Clauses E.1.2.1 and E.1.2.2.
    fn enhanced(bits: &mut impl Source) -> Result<Self, Error> {
        let kind = bits.valid(2, |code| code < 3)?;
        let number = bits.take(3)?;
        let words = bits.take(11)? as usize + 1;
        let rate = bits.take(2)? as usize;
        if rate == 3 {
            return Err(Error::Unsupported);
        }
        let blocks = [1, 2, 3, 6][bits.take(2)? as usize];
        let mode = bits.take(3)? as usize;
        let low = bits.flag()?;
        if !(11..=16).contains(&bits.take(5)?) {
            return Err(Error::Unsupported);
        }
        let double = mode == 0;
        for _ in 0..if double { 2 } else { 1 } {
            bits.skip(5)?;
            bits.optional(8)?;
        }
        let map = if kind == 1 { bits.optional(16)? } else { None };
        if bits.flag()? {
            mixing(bits, kind == 0, blocks, mode, low)?;
        }
        if bits.flag()? {
            bits.skip(5)?;
            if mode == 2 {
                bits.skip(4)?;
            }
            if mode >= 6 {
                bits.skip(2)?;
            }
            for _ in 0..if double { 2 } else { 1 } {
                bits.optional(8)?;
            }
            bits.skip(1)?;
        }
        if kind == 0 && blocks != 6 {
            bits.skip(1)?;
        }
        if kind == 2 && (blocks == 6 || bits.flag()?) {
            bits.skip(6)?;
        }
        additions(bits)?;
        Ok(Self {
            size: 2 * words,
            rate,
            blocks,
            kind: if kind == 1 { Kind::Extra } else { Kind::Whole },
            number,
            mode,
            low,
            map,
            enhanced: Some(kind == 0),
        })
    }

    /// Where the channels play, in the order in which the frame stores them, with
    /// the one for low effects last.
    pub fn places(&self) -> Result<Vec<Place>, Error> {
        use Place::{
            BackCenter, BackLeft, BackRight, Center, DirectLeft, DirectRight, Left, LeftOfCenter,
            Low, Right, RightOfCenter, SecondLow, SideLeft, SideRight, TopCenter, TopFrontCenter,
            TopFrontLeft, TopFrontRight, TopSideLeft, TopSideRight, WideLeft, WideRight,
        };
        let count = self.full() + usize::from(self.low);
        let mut places: Vec<Place> = if let Some(map) = self.map {
            // Table E.1.4, the first place in the highest bit.
            let known: [&[Place]; 16] = [
                &[Left],
                &[Center],
                &[Right],
                &[SideLeft],
                &[SideRight],
                &[LeftOfCenter, RightOfCenter],
                &[BackLeft, BackRight],
                &[BackCenter],
                &[TopCenter],
                &[DirectLeft, DirectRight],
                &[WideLeft, WideRight],
                &[TopFrontLeft, TopFrontRight],
                &[TopFrontCenter],
                &[TopSideLeft, TopSideRight],
                &[SecondLow],
                &[Low],
            ];
            let set = known
                .iter()
                .enumerate()
                .filter(|(i, _)| map >> (15 - i) & 1 == 1);
            set.flat_map(|(_, places)| places.iter().copied()).collect()
        } else {
            let full: &[Place] = match self.mode {
                0 | 2 => &[Left, Right],
                1 => &[Center],
                3 => &[Left, Center, Right],
                4 => &[Left, Right, BackCenter],
                5 => &[Left, Center, Right, BackCenter],
                6 => &[Left, Right, SideLeft, SideRight],
                _ => &[Left, Center, Right, SideLeft, SideRight],
            };
            full.to_vec()
        };
        if self.map.is_none() && self.low {
            places.push(Low);
        }
        // A map must name every channel, or nobody knows which ones it leaves out. The one
        // for low effects cannot play anywhere else.
        let low = matches!(places.last(), Some(Low | SecondLow));
        if places.len() == count && low == self.low {
            Ok(places)
        } else {
            Err(Error::Damaged)
        }
    }
}

/// More information, for whom it may concern.
fn additions(bits: &mut impl Source) -> Result<(), Error> {
    if bits.flag()? {
        // The first byte can say that the frame has Dolby Atmos, and then a second one
        // belongs to it. FFmpeg reads it even if there is only one.
        let fair = !bits.is_strict();
        let length = bits.valid(6, |code| fair || code > 0)?;
        bits.skip(8 * (length as usize + 1))?;
    }
    Ok(())
}

/// How a program likes to be mixed with others. None of it matters for one alone.
fn mixing(
    bits: &mut impl Source,
    whole: bool,
    blocks: usize,
    mode: usize,
    low: bool,
) -> Result<(), Error> {
    if mode > 2 {
        bits.skip(2)?;
        if mode & 1 == 1 {
            bits.skip(6)?;
        }
    }
    if mode & 4 == 4 {
        bits.skip(6)?;
    }
    if low {
        bits.optional(5)?;
    }
    if !whole {
        return Ok(());
    }
    bits.optional(6)?;
    if mode == 0 {
        bits.optional(6)?;
    }
    bits.optional(6)?;
    match bits.take(2)? {
        0 => {}
        1 => bits.skip(5)?,
        2 => bits.skip(12)?,
        _ => {
            let length = bits.take(5)? as usize;
            bits.skip(8 * (length + 2))?;
        }
    }
    if mode < 2 {
        bits.optional(14)?;
        if mode == 0 {
            bits.optional(14)?;
        }
    }
    if bits.flag()? {
        if blocks == 1 {
            bits.skip(5)?;
        } else {
            for _ in 0..blocks {
                bits.optional(5)?;
            }
        }
    }
    Ok(())
}
