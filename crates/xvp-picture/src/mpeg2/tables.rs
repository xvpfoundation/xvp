//! The codes and tables of ISO/IEC 13818-2, Annex B and clause 7. Those of ISO/IEC 11172-2
//! are among them.

use crate::bits::Codes;

/// The orders in which a block stores its frequencies: clause 7.3.
pub(super) const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
pub(super) const COLUMNS_FIRST: [u8; 64] = [
    0, 8, 16, 24, 1, 9, 2, 10, 17, 25, 32, 40, 48, 56, 57, 49, 41, 33, 26, 18, 3, 11, 4, 12, 19,
    27, 34, 42, 50, 58, 35, 43, 51, 59, 20, 28, 5, 13, 6, 14, 21, 29, 36, 44, 52, 60, 37, 45, 53,
    61, 22, 30, 7, 15, 23, 31, 38, 46, 54, 62, 39, 47, 55, 63,
];

/// How coarse each frequency is, unless a stream brings its own numbers: clause 6.3.11.
/// With another picture they are all the same.
pub(super) const INTRA: [u8; 64] = [
    8, 16, 19, 22, 26, 27, 29, 34, 16, 16, 22, 24, 27, 29, 34, 37, 19, 22, 26, 27, 29, 34, 34, 38,
    22, 22, 26, 27, 29, 34, 37, 40, 22, 26, 27, 29, 32, 35, 40, 48, 26, 27, 29, 32, 35, 40, 48, 58,
    26, 27, 29, 34, 38, 46, 56, 69, 27, 29, 35, 38, 46, 56, 69, 83,
];
pub(super) const INTER: [u8; 64] = [16; 64];

/// How coarse all frequencies are, for the 31 numbers that a stream has for it. The second
/// way to count reaches further: table 7-6. Zero is not a number that a stream can have.
pub(super) const SCALES: [[u8; 32]; 2] = [
    [
        0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44, 46,
        48, 50, 52, 54, 56, 58, 60, 62,
    ],
    [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 40, 44, 48, 52, 56,
        64, 72, 80, 88, 96, 104, 112,
    ],
];

/// How far a macroblock is from the last one: table B.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Distance {
    /// So many places. The ones that it leaves out are not in the stream.
    Steps(u8),
    /// 33 places, and another code follows.
    Far,
    /// Bits that only fill up an MPEG-1 stream.
    Filling,
}

/// What a macroblock brings: tables B.2 to B.4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Shape {
    /// Whether the coarseness changes.
    pub changes: bool,
    /// Whether it is made from the picture before, and from the one after it.
    pub sides: [bool; 2],
    /// Whether it says which of its blocks have frequencies. Otherwise none has.
    pub coded: bool,
    /// Whether it needs no other picture. Then all blocks have frequencies.
    pub intra: bool,
}

/// How many zeros come before the next frequency of a block, and its size. Both share 16
/// bits with the length of the code, so that a table of them stays small.
#[derive(Clone, Copy, Default)]
pub(super) struct Event(u16);

impl Event {
    /// No code begins like this.
    const NONE: Self = Self(0);
    /// Nothing follows in this block.
    pub const END: u32 = 1;
    /// The run and the level have no code, and follow as numbers.
    pub const ESCAPE: u32 = 2;

    fn new(length: u32, run: u32, level: u32) -> Self {
        Self((length | run << 5 | level << 10) as u16)
    }

    /// How many bits the code has. The sign of the level is behind them.
    #[inline(always)]
    pub fn length(self) -> u32 {
        u32::from(self.0) & 31
    }

    /// How many zeros there are. If the level is zero, this says what the code means.
    #[inline(always)]
    pub fn run(self) -> u32 {
        u32::from(self.0) >> 5 & 31
    }

    #[inline(always)]
    pub fn level(self) -> u32 {
        u32::from(self.0) >> 10
    }
}

/// Codes of up to so many bits have a place of their own for whatever follows them.
const SHORT: u32 = 10;
/// Longer ones begin with so many zeros, and none has more than 16 bits.
const ZEROS: u32 = 7;
const LONG: u32 = 16 - ZEROS;

/// Codes for the frequencies of a block: tables B.14 and B.15.
pub(super) struct Events {
    /// First the short codes, by the next bits, and then the long ones. A single table for
    /// 16 bits would not fit into the memory that a processor has at hand.
    table: Box<[Event; (1 << SHORT) + (1 << LONG)]>,
    /// The codes with their length, run and level, without the two that have none.
    #[cfg(any(test, feature = "lab"))]
    pub list: Vec<(u32, u32, u32, u32)>,
    /// The code at the end of a block, and its length.
    #[cfg(any(test, feature = "lab"))]
    pub end: (u32, u32),
}

/// The code before a run and a level without one, in both tables.
pub(super) const ESCAPE: (u32, u32) = (1, 6);

/// For each run in turn, how many levels have a code.
const LEVELS: [u32; 32] = [
    40, 18, 5, 4, 3, 3, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1,
];

/// The codes for those levels, without their sign, and how long each is: table B.14.
const ZERO: [(u32, u32); 111] = [
    (0x03, 2),
    (0x04, 4),
    (0x05, 5),
    (0x06, 7),
    (0x26, 8),
    (0x21, 8),
    (0x0a, 10),
    (0x1d, 12),
    (0x18, 12),
    (0x13, 12),
    (0x10, 12),
    (0x1a, 13),
    (0x19, 13),
    (0x18, 13),
    (0x17, 13),
    (0x1f, 14),
    (0x1e, 14),
    (0x1d, 14),
    (0x1c, 14),
    (0x1b, 14),
    (0x1a, 14),
    (0x19, 14),
    (0x18, 14),
    (0x17, 14),
    (0x16, 14),
    (0x15, 14),
    (0x14, 14),
    (0x13, 14),
    (0x12, 14),
    (0x11, 14),
    (0x10, 14),
    (0x18, 15),
    (0x17, 15),
    (0x16, 15),
    (0x15, 15),
    (0x14, 15),
    (0x13, 15),
    (0x12, 15),
    (0x11, 15),
    (0x10, 15),
    (0x03, 3),
    (0x06, 6),
    (0x25, 8),
    (0x0c, 10),
    (0x1b, 12),
    (0x16, 13),
    (0x15, 13),
    (0x1f, 15),
    (0x1e, 15),
    (0x1d, 15),
    (0x1c, 15),
    (0x1b, 15),
    (0x1a, 15),
    (0x19, 15),
    (0x13, 16),
    (0x12, 16),
    (0x11, 16),
    (0x10, 16),
    (0x05, 4),
    (0x04, 7),
    (0x0b, 10),
    (0x14, 12),
    (0x14, 13),
    (0x07, 5),
    (0x24, 8),
    (0x1c, 12),
    (0x13, 13),
    (0x06, 5),
    (0x0f, 10),
    (0x12, 12),
    (0x07, 6),
    (0x09, 10),
    (0x12, 13),
    (0x05, 6),
    (0x1e, 12),
    (0x14, 16),
    (0x04, 6),
    (0x15, 12),
    (0x07, 7),
    (0x11, 12),
    (0x05, 7),
    (0x11, 13),
    (0x27, 8),
    (0x10, 13),
    (0x23, 8),
    (0x1a, 16),
    (0x22, 8),
    (0x19, 16),
    (0x20, 8),
    (0x18, 16),
    (0x0e, 10),
    (0x17, 16),
    (0x0d, 10),
    (0x16, 16),
    (0x08, 10),
    (0x15, 16),
    (0x1f, 12),
    (0x1a, 12),
    (0x19, 12),
    (0x17, 12),
    (0x16, 12),
    (0x1f, 13),
    (0x1e, 13),
    (0x1d, 13),
    (0x1c, 13),
    (0x1b, 13),
    (0x1f, 16),
    (0x1e, 16),
    (0x1d, 16),
    (0x1c, 16),
    (0x1b, 16),
];

/// The same for blocks without another picture, if a picture says so: table B.15.
const ONE: [(u32, u32); 111] = [
    (0x02, 2),
    (0x06, 3),
    (0x07, 4),
    (0x1c, 5),
    (0x1d, 5),
    (0x05, 6),
    (0x04, 6),
    (0x7b, 7),
    (0x7c, 7),
    (0x23, 8),
    (0x22, 8),
    (0xfa, 8),
    (0xfb, 8),
    (0xfe, 8),
    (0xff, 8),
    (0x1f, 14),
    (0x1e, 14),
    (0x1d, 14),
    (0x1c, 14),
    (0x1b, 14),
    (0x1a, 14),
    (0x19, 14),
    (0x18, 14),
    (0x17, 14),
    (0x16, 14),
    (0x15, 14),
    (0x14, 14),
    (0x13, 14),
    (0x12, 14),
    (0x11, 14),
    (0x10, 14),
    (0x18, 15),
    (0x17, 15),
    (0x16, 15),
    (0x15, 15),
    (0x14, 15),
    (0x13, 15),
    (0x12, 15),
    (0x11, 15),
    (0x10, 15),
    (0x02, 3),
    (0x06, 5),
    (0x79, 7),
    (0x27, 8),
    (0x20, 8),
    (0x16, 13),
    (0x15, 13),
    (0x1f, 15),
    (0x1e, 15),
    (0x1d, 15),
    (0x1c, 15),
    (0x1b, 15),
    (0x1a, 15),
    (0x19, 15),
    (0x13, 16),
    (0x12, 16),
    (0x11, 16),
    (0x10, 16),
    (0x05, 5),
    (0x07, 7),
    (0xfc, 8),
    (0x0c, 10),
    (0x14, 13),
    (0x07, 5),
    (0x26, 8),
    (0x1c, 12),
    (0x13, 13),
    (0x06, 6),
    (0xfd, 8),
    (0x12, 12),
    (0x07, 6),
    (0x04, 9),
    (0x12, 13),
    (0x06, 7),
    (0x1e, 12),
    (0x14, 16),
    (0x04, 7),
    (0x15, 12),
    (0x05, 7),
    (0x11, 12),
    (0x78, 7),
    (0x11, 13),
    (0x7a, 7),
    (0x10, 13),
    (0x21, 8),
    (0x1a, 16),
    (0x25, 8),
    (0x19, 16),
    (0x24, 8),
    (0x18, 16),
    (0x05, 9),
    (0x17, 16),
    (0x07, 9),
    (0x16, 16),
    (0x0d, 10),
    (0x15, 16),
    (0x1f, 12),
    (0x1a, 12),
    (0x19, 12),
    (0x17, 12),
    (0x16, 12),
    (0x1f, 13),
    (0x1e, 13),
    (0x1d, 13),
    (0x1c, 13),
    (0x1b, 13),
    (0x1f, 16),
    (0x1e, 16),
    (0x1d, 16),
    (0x1c, 16),
    (0x1b, 16),
];

impl Events {
    fn new(codes: &[(u32, u32); 111], end: (u32, u32)) -> Self {
        let steps = (0..).zip(LEVELS);
        let steps = steps.flat_map(|(run, count)| (1..=count).map(move |level| (run, level)));
        let list: Vec<_> = codes
            .iter()
            .zip(steps)
            .map(|(&(code, length), (run, level))| (code, length, run, level))
            .collect();
        let others = [(end, Event::END), (ESCAPE, Event::ESCAPE)];
        let others = others.map(|((code, length), what)| (code, length, what, 0));
        let mut table = Box::new([Event::NONE; _]);
        for &(code, length, run, level) in list.iter().chain(&others) {
            let (first, room) = if length > SHORT {
                (1 << SHORT, 16)
            } else {
                (0, SHORT)
            };
            let free = room - length;
            let from = first + (code << free) as usize;
            for entry in &mut table[from..from + (1 << free)] {
                debug_assert!(entry.0 == 0, "two codes begin with {code:b}");
                *entry = Event::new(length, run, level);
            }
        }
        Self {
            table,
            #[cfg(any(test, feature = "lab"))]
            list,
            #[cfg(any(test, feature = "lab"))]
            end,
        }
    }

    /// What some bits begin with. The next one is the highest.
    #[inline(always)]
    pub fn find(&self, ahead: u64) -> Event {
        let at = if ahead >> (64 - ZEROS) == 0 {
            (1 << SHORT) + (ahead >> 48) as usize
        } else {
            (ahead >> (64 - SHORT)) as usize
        };
        self.table[at % ((1 << SHORT) + (1 << LONG))]
    }
}

/// All codes of the format.
pub(super) struct Tables {
    pub distance: Codes<Distance>,
    /// What macroblocks are like in a picture that needs no other, in one made from the last
    /// one, in one between two others, and in one that has only averages.
    pub shapes: [Codes<Shape>; 4],
    /// Which blocks have frequencies, the first one highest: table B.9.
    pub blocks: Codes<u8>,
    /// By how much a vector differs, before more bits make that exact: table B.10.
    pub motion: Codes<i8>,
    /// By how much the second vector differs from what the first one says: table B.11.
    pub nudge: Codes<i8>,
    /// How many bits the difference of an average has: brightness, then color.
    pub averages: [Codes<u8>; 2],
    /// Frequencies, usually and with the other codes for blocks without another picture.
    pub events: [Events; 2],
}

impl Default for Tables {
    fn default() -> Self {
        let distance = [
            (0x1, 1),
            (0x3, 3),
            (0x2, 3),
            (0x3, 4),
            (0x2, 4),
            (0x3, 5),
            (0x2, 5),
            (0x7, 7),
            (0x6, 7),
            (0xb, 8),
            (0xa, 8),
            (0x9, 8),
            (0x8, 8),
            (0x7, 8),
            (0x6, 8),
            (0x17, 10),
            (0x16, 10),
            (0x15, 10),
            (0x14, 10),
            (0x13, 10),
            (0x12, 10),
            (0x23, 11),
            (0x22, 11),
            (0x21, 11),
            (0x20, 11),
            (0x1f, 11),
            (0x1e, 11),
            (0x1d, 11),
            (0x1c, 11),
            (0x1b, 11),
            (0x1a, 11),
            (0x19, 11),
            (0x18, 11),
        ];
        let distance = (1..).zip(distance);
        let distance = distance.map(|(steps, (code, length))| (code, length, steps));
        let mut distance: Vec<_> = distance
            .map(|(code, length, steps)| (code, length, Distance::Steps(steps)))
            .collect();
        distance.extend([(0x8, 11, Distance::Far), (0xf, 11, Distance::Filling)]);

        // Whether the coarseness changes, the two sides, and whether there is a pattern.
        let shape = |(code, length, [changes, before, after, coded]): (u32, u32, [u8; 4])| {
            let shape = Shape {
                changes: changes == 1,
                sides: [before == 1, after == 1],
                coded: coded == 1,
                intra: false,
            };
            (code, length, shape)
        };
        let intra = |code: u32, length: u32, changes: bool| {
            let shape = Shape {
                changes,
                intra: true,
                ..Shape::default()
            };
            (code, length, shape)
        };
        let alone = [intra(1, 1, false), intra(1, 2, true)];
        let mut predicted = vec![intra(3, 5, false), intra(1, 6, true)];
        predicted.extend(
            [
                (1, 1, [0, 1, 0, 1]),
                (1, 2, [0, 0, 0, 1]),
                (1, 3, [0, 1, 0, 0]),
                (2, 5, [1, 1, 0, 1]),
                (1, 5, [1, 0, 0, 1]),
            ]
            .map(shape),
        );
        let mut between = vec![intra(3, 5, false), intra(1, 6, true)];
        between.extend(
            [
                (2, 2, [0, 1, 1, 0]),
                (3, 2, [0, 1, 1, 1]),
                (2, 3, [0, 0, 1, 0]),
                (3, 3, [0, 0, 1, 1]),
                (2, 4, [0, 1, 0, 0]),
                (3, 4, [0, 1, 0, 1]),
                (2, 5, [1, 1, 1, 1]),
                (3, 6, [1, 1, 0, 1]),
                (2, 6, [1, 0, 1, 1]),
            ]
            .map(shape),
        );

        let blocks = [
            (0x01, 9),
            (0x0b, 5),
            (0x09, 5),
            (0x0d, 6),
            (0x0d, 4),
            (0x17, 7),
            (0x13, 7),
            (0x1f, 8),
            (0x0c, 4),
            (0x16, 7),
            (0x12, 7),
            (0x1e, 8),
            (0x13, 5),
            (0x1b, 8),
            (0x17, 8),
            (0x13, 8),
            (0x0b, 4),
            (0x15, 7),
            (0x11, 7),
            (0x1d, 8),
            (0x11, 5),
            (0x19, 8),
            (0x15, 8),
            (0x11, 8),
            (0x0f, 6),
            (0x0f, 8),
            (0x0d, 8),
            (0x03, 9),
            (0x0f, 5),
            (0x0b, 8),
            (0x07, 8),
            (0x07, 9),
            (0x0a, 4),
            (0x14, 7),
            (0x10, 7),
            (0x1c, 8),
            (0x0e, 6),
            (0x0e, 8),
            (0x0c, 8),
            (0x02, 9),
            (0x10, 5),
            (0x18, 8),
            (0x14, 8),
            (0x10, 8),
            (0x0e, 5),
            (0x0a, 8),
            (0x06, 8),
            (0x06, 9),
            (0x12, 5),
            (0x1a, 8),
            (0x16, 8),
            (0x12, 8),
            (0x0d, 5),
            (0x09, 8),
            (0x05, 8),
            (0x05, 9),
            (0x0c, 5),
            (0x08, 8),
            (0x04, 8),
            (0x04, 9),
            (0x07, 3),
            (0x0a, 5),
            (0x08, 5),
            (0x0c, 6),
        ];
        let motion = [
            (0x1, 2),
            (0x1, 3),
            (0x1, 4),
            (0x3, 6),
            (0x5, 7),
            (0x4, 7),
            (0x3, 7),
            (0xb, 9),
            (0xa, 9),
            (0x9, 9),
            (0x11, 10),
            (0x10, 10),
            (0xf, 10),
            (0xe, 10),
            (0xd, 10),
            (0xc, 10),
        ];
        // The last bit is the sign.
        let motion = (1..).zip(motion).flat_map(|(steps, (code, length))| {
            [
                (code << 1, length + 1, steps),
                (code << 1 | 1, length + 1, -steps),
            ]
        });
        let motion: Vec<_> = [(1, 1, 0)].into_iter().chain(motion).collect();
        let brightness = [
            (0x4, 3),
            (0x0, 2),
            (0x1, 2),
            (0x5, 3),
            (0x6, 3),
            (0xe, 4),
            (0x1e, 5),
            (0x3e, 6),
            (0x7e, 7),
            (0xfe, 8),
            (0x1fe, 9),
            (0x1ff, 9),
        ];
        let color = [
            (0x0, 2),
            (0x1, 2),
            (0x2, 2),
            (0x6, 3),
            (0xe, 4),
            (0x1e, 5),
            (0x3e, 6),
            (0x7e, 7),
            (0xfe, 8),
            (0x1fe, 9),
            (0x3fe, 10),
            (0x3ff, 10),
        ];
        Self {
            distance: Codes::new(&distance),
            shapes: [
                Codes::new(&alone),
                Codes::new(&predicted),
                Codes::new(&between),
                Codes::new(&alone[..1]),
            ],
            blocks: numbered(&blocks),
            motion: Codes::new(&motion),
            nudge: Codes::new(&[(0, 1, 0), (2, 2, 1), (3, 2, -1)]),
            averages: [numbered(&brightness), numbered(&color)],
            events: [Events::new(&ZERO, (2, 2)), Events::new(&ONE, (6, 4))],
        }
    }
}

/// Codes for 0, 1, 2 and so on.
fn numbered(codes: &[(u32, u32)]) -> Codes<u8> {
    let list = codes.iter().zip(0..);
    let list: Vec<_> = list
        .map(|(&(code, length), at)| (code, length, at))
        .collect();
    Codes::new(&list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_order_visits_each_frequency_once() {
        for order in [ZIGZAG, COLUMNS_FIRST] {
            let mut seen = order;
            seen.sort_unstable();
            assert!((0..64).eq(seen));
        }
    }

    /// How much of all that could follow has no code, in parts of 65,536.
    fn free(lengths: impl Iterator<Item = u32>) -> u32 {
        (1 << 16) - lengths.map(|length| 1 << (16 - length)).sum::<u32>()
    }

    #[test]
    fn codes_leave_little_unused() {
        fn all<T>(codes: &Codes<T>) -> u32 {
            free(codes.list.iter().map(|code| code.1))
        }
        let tables = Tables::default();
        // Codes with too many zeros could be mistaken for the start of something.
        assert_eq!(all(&tables.shapes[1]), 1 << 10);
        assert_eq!(all(&tables.shapes[2]), 1 << 10);
        assert_eq!(all(&tables.blocks), 1 << 7);
        assert_eq!(all(&tables.nudge), 0);
        assert_eq!(all(&tables.averages[0]), 0);
        assert_eq!(all(&tables.averages[1]), 0);
        // Six and three quarters are for codes that other tables have.
        assert_eq!(all(&tables.distance), (24 - 2) << 5);
        assert_eq!(all(&tables.motion), 24 << 5);
        for (events, unused) in tables.events.iter().zip([0, (6 << 4) + (4 << 3)]) {
            let lengths = events.list.iter().map(|code| code.1);
            let rest = free(lengths.chain([events.end.1, ESCAPE.1]));
            assert_eq!(rest, (1 << 4) + unused);
        }
    }

    #[test]
    fn a_code_for_frequencies_is_found_whatever_follows_it() {
        let tables = Tables::default();
        for events in &tables.events {
            assert_eq!(events.list.len(), 111);
            for &(code, length, run, level) in &events.list {
                let first = u64::from(code) << (64 - length);
                for rest in [0, u64::MAX >> length] {
                    let event = events.find(first | rest);
                    let found = (event.length(), event.run(), event.level());
                    assert_eq!(found, (length, run, level));
                }
            }
            for ((code, length), what) in [(events.end, Event::END), (ESCAPE, Event::ESCAPE)] {
                let event = events.find(u64::from(code) << (64 - length));
                let found = (event.length(), event.run(), event.level());
                assert_eq!(found, (length, what, 0));
            }
            let none = events.find(0xf << 48);
            assert_eq!((none.run(), none.level()), (0, 0));
        }
    }
}
