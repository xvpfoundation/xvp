//! When H.264 pictures are shown.
//!
//! An AVI file stores pictures in decoding order and has no other times. A decoder of
//! H.264 puts them in order by a number that each one carries, and wants to know when
//! to show the one that it is given. So this does what a decoder does with the numbers
//! alone: it holds back as many pictures as the stream says, and when another one
//! comes, the first of them is due. That is also how a writer lines them up with the
//! sound.
//!
//! A picture can end the use of all numbers before it without being a place to start
//! from (operation 5 of clause 7.4.3.3). Encoders of films do not do that, and here it
//! would mix up the times of a few pictures.

use crate::transmux::{AvcLayout, Number, after_start_code};

/// How a stream of H.264 is written down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coding {
    pub layout: AvcLayout,
    /// How many bytes precede each part with its length. Zero for start codes.
    pub prefix: usize,
}

impl Coding {
    fn units<'a>(&self, data: &'a [u8]) -> Box<dyn Iterator<Item = &'a [u8]> + 'a> {
        let prefix = self.prefix;
        if prefix == 0 {
            return Box::new(units(data));
        }
        let mut rest = data;
        Box::new(std::iter::from_fn(move || {
            let (head, tail) = rest.split_at_checked(prefix)?;
            let size = head
                .iter()
                .fold(0, |size, &byte| size << 8 | usize::from(byte));
            // Only the start of a picture may be here.
            let (unit, tail) = tail.split_at(size.min(tail.len()));
            rest = tail;
            Some(unit)
        }))
    }
}

/// The parts of a stream, each without its start code.
pub fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = after_start_code(data).map(|at| &data[at..]);
    std::iter::from_fn(move || {
        let unit = rest?;
        let next = after_start_code(unit);
        rest = next.map(|at| &unit[at..]);
        Some(&unit[..next.map_or(unit.len(), |at| at - 3)])
    })
}

/// What the beginning of a picture tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// Whether it needs no other picture, and none after it needs one from before.
    fresh: bool,
    /// Whether the headers of the stream come first, or are elsewhere.
    headed: bool,
    /// The lower part of its number, if it has one.
    pub low: Option<u32>,
    /// Whether other pictures can need it.
    needed: bool,
    /// How to read it, and the ones after it. A file that was joined from others
    /// changes this in the middle.
    pub layout: AvcLayout,
}

impl Head {
    /// Whether a decoder can start here.
    pub fn starts(&self) -> bool {
        self.fresh && self.headed
    }

    /// Read it from the start of a chunk. Nothing if that is too short to reach the
    /// picture itself.
    pub fn read(data: &[u8], coding: &Coding) -> Option<Self> {
        // The headers are elsewhere if parts have a length.
        let mut headed = coding.prefix > 0;
        let mut own = None;
        for unit in coding.units(data) {
            let &kind = unit.first()?;
            match kind & 31 {
                7 => {
                    headed = true;
                    own = own.or_else(|| AvcLayout::of(unit));
                }
                1 | 5 => {
                    let mut layout = own.unwrap_or(coding.layout);
                    layout.held = layout.held.or(coding.layout.held);
                    return Some(Self {
                        fresh: kind & 31 == 5,
                        headed,
                        low: layout.low(unit),
                        needed: kind & 0x60 != 0,
                        layout,
                    });
                }
                _ => {}
            }
        }
        None
    }
}

/// The headers of a stream, up to its first picture. None without a full set.
pub fn headers(data: &[u8]) -> Option<&[u8]> {
    let mut found = [false; 2];
    let mut end = data.len();
    for unit in units(data) {
        match unit.first()? & 31 {
            7 => found[0] = true,
            8 => found[1] = true,
            1..=5 => {
                end = unit.as_ptr().addr() - data.as_ptr().addr() - 3;
                break;
            }
            _ => {}
        }
    }
    (found == [true; 2]).then(|| &data[..end])
}

/// Counts pictures as clause 8.2.1.1 of H.264 does, and H.265 does the same.
#[derive(Clone, Copy, Debug, Default)]
pub struct Count {
    /// Grows with each fresh start, which leaves all pictures before it behind.
    start: u32,
    high: i64,
    low: i64,
}

impl Count {
    /// The place of the next picture in decoding order. The lower ones are shown first.
    pub fn next(&mut self, number: Number) -> (u32, i64) {
        if number.fresh {
            *self = Self {
                start: self.start.wrapping_add(1),
                ..Self::default()
            };
        }
        let low = i64::from(number.low);
        let whole = 1_i64 << number.bits;
        let high = if low < self.low && self.low - low >= whole / 2 {
            self.high + whole
        } else if low > self.low && low - self.low > whole / 2 {
            self.high - whole
        } else {
            self.high
        };
        if number.needed {
            (self.high, self.low) = (high, low);
        }
        (self.start, high + low)
    }
}

/// Holds back pictures as a decoder does.
#[derive(Clone, Debug, Default)]
pub struct Order {
    count: Count,
    /// The rank of each picture that waits, and which one it is.
    waiting: Vec<((u32, i64), usize)>,
}

impl Order {
    /// Take in the next picture in decoding order. The result is the one that is due.
    pub fn push(&mut self, head: &Head, picture: usize) -> Option<usize> {
        let rank = self.count.next(Number {
            low: head.low.unwrap_or(0),
            bits: head.layout.low_bits.unwrap_or(4),
            fresh: head.fresh,
            needed: head.needed,
        });
        self.waiting.push((rank, picture));
        let held = head.layout.held.unwrap_or(0) as usize;
        if self.waiting.len() > held {
            self.pop()
        } else {
            None
        }
    }

    /// The next one that is due once no more pictures come.
    pub fn pop(&mut self) -> Option<usize> {
        let first = self.waiting.iter().enumerate();
        let (at, _) = first.min_by_key(|(_, (rank, _))| *rank)?;
        Some(self.waiting.swap_remove(at).1)
    }
}
