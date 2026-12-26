//! The codes and tables of ISO/IEC 14496-2, Annex B and clause 7.4.

use crate::bits::Codes;

/// The orders in which a block stores its frequencies.
pub(super) const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
pub(super) const ROWS_FIRST: [u8; 64] = [
    0, 1, 2, 3, 8, 9, 16, 17, 10, 11, 4, 5, 6, 7, 15, 14, 13, 12, 19, 18, 24, 25, 32, 33, 26, 27,
    20, 21, 22, 23, 28, 29, 30, 31, 34, 35, 40, 41, 48, 49, 42, 43, 36, 37, 38, 39, 44, 45, 46, 47,
    50, 51, 56, 57, 58, 59, 52, 53, 54, 55, 60, 61, 62, 63,
];
pub(super) const COLUMNS_FIRST: [u8; 64] = [
    0, 8, 16, 24, 1, 9, 2, 10, 17, 25, 32, 40, 48, 56, 57, 49, 41, 33, 26, 18, 3, 11, 4, 12, 19,
    27, 34, 42, 50, 58, 35, 43, 51, 59, 20, 28, 5, 13, 6, 14, 21, 29, 36, 44, 52, 60, 37, 45, 53,
    61, 22, 30, 7, 15, 23, 31, 38, 46, 54, 62, 39, 47, 55, 63,
];

/// How coarse each frequency is, unless a stream brings its own numbers.
pub(super) const INTRA: [u8; 64] = [
    8, 17, 18, 19, 21, 23, 25, 27, 17, 18, 19, 21, 23, 25, 27, 28, 20, 21, 22, 23, 24, 26, 28, 30,
    21, 22, 23, 24, 26, 28, 30, 32, 22, 23, 24, 26, 28, 30, 32, 35, 23, 24, 26, 28, 30, 32, 35, 38,
    25, 26, 28, 30, 32, 35, 38, 41, 27, 28, 30, 32, 35, 38, 41, 45,
];
pub(super) const INTER: [u8; 64] = [
    16, 17, 18, 19, 20, 21, 22, 23, 17, 18, 19, 20, 21, 22, 23, 24, 18, 19, 20, 21, 22, 23, 24, 25,
    19, 20, 21, 22, 23, 24, 26, 27, 20, 21, 22, 23, 25, 26, 27, 28, 21, 22, 23, 24, 26, 27, 28, 30,
    22, 23, 24, 26, 27, 28, 30, 31, 23, 24, 25, 27, 28, 30, 31, 33,
];

/// How a macroblock is coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// One vector for all.
    Whole,
    /// A vector for each of the four blocks.
    Four,
    /// Without another picture.
    Intra,
    /// Bits that only fill up the stream.
    Filling,
}

/// What the first code of a macroblock says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Head {
    pub shape: Shape,
    /// Whether the coarseness changes.
    pub changes: bool,
    /// Which of the two color blocks have frequencies.
    pub colors: u8,
}

/// Frequencies of a block: how many zeros come first, then a value, and whether that is
/// the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Event {
    pub last: bool,
    pub run: u8,
    /// Zero stands for a value that has no code of its own.
    pub level: u8,
}

/// Codes for the frequencies of a block, and the greatest values that have one.
pub(super) struct Events {
    pub codes: Codes<Event>,
    /// The greatest level for `last` and a run.
    pub levels: [[u8; 64]; 2],
    /// The greatest run for `last` and a level.
    pub runs: [[u8; 64]; 2],
}

/// The codes of 102 events, and how long each is. Pictures of their own and those with
/// vectors use the same codes, but for other events.
const CODES: [(u16, u8); 102] = [
    (0x2, 2),
    (0xf, 4),
    (0x15, 6),
    (0x17, 7),
    (0x1f, 8),
    (0x25, 9),
    (0x24, 9),
    (0x21, 10),
    (0x20, 10),
    (0x7, 11),
    (0x6, 11),
    (0x20, 11),
    (0x6, 3),
    (0x14, 6),
    (0x1e, 8),
    (0xf, 10),
    (0x21, 11),
    (0x50, 12),
    (0xe, 4),
    (0x1d, 8),
    (0xe, 10),
    (0x51, 12),
    (0xd, 5),
    (0x23, 9),
    (0xd, 10),
    (0xc, 5),
    (0x22, 9),
    (0x52, 12),
    (0xb, 5),
    (0xc, 10),
    (0x53, 12),
    (0x13, 6),
    (0xb, 10),
    (0x54, 12),
    (0x12, 6),
    (0xa, 10),
    (0x11, 6),
    (0x9, 10),
    (0x10, 6),
    (0x8, 10),
    (0x16, 7),
    (0x55, 12),
    (0x15, 7),
    (0x14, 7),
    (0x1c, 8),
    (0x1b, 8),
    (0x21, 9),
    (0x20, 9),
    (0x1f, 9),
    (0x1e, 9),
    (0x1d, 9),
    (0x1c, 9),
    (0x1b, 9),
    (0x1a, 9),
    (0x22, 11),
    (0x23, 11),
    (0x56, 12),
    (0x57, 12),
    (0x7, 4),
    (0x19, 9),
    (0x5, 11),
    (0xf, 6),
    (0x4, 11),
    (0xe, 6),
    (0xd, 6),
    (0xc, 6),
    (0x13, 7),
    (0x12, 7),
    (0x11, 7),
    (0x10, 7),
    (0x1a, 8),
    (0x19, 8),
    (0x18, 8),
    (0x17, 8),
    (0x16, 8),
    (0x15, 8),
    (0x14, 8),
    (0x13, 8),
    (0x18, 9),
    (0x17, 9),
    (0x16, 9),
    (0x15, 9),
    (0x14, 9),
    (0x13, 9),
    (0x12, 9),
    (0x11, 9),
    (0x7, 10),
    (0x6, 10),
    (0x5, 10),
    (0x4, 10),
    (0x24, 11),
    (0x25, 11),
    (0x26, 11),
    (0x27, 11),
    (0x58, 12),
    (0x59, 12),
    (0x5a, 12),
    (0x5b, 12),
    (0x5c, 12),
    (0x5d, 12),
    (0x5e, 12),
    (0x5f, 12),
];
/// The code before a value that has none.
const ESCAPE: (u16, u8) = (3, 7);

/// For each run in turn, how many levels have a code: first those that others follow, and
/// then the last ones.
const INTER_LEVELS: [&[u8]; 2] = [
    &[
        12, 6, 4, 3, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    ],
    &[
        3, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    ],
];
const INTRA_LEVELS: [&[u8]; 2] = [
    &[27, 10, 5, 4, 3, 3, 3, 3, 2, 2, 1, 1, 1, 1, 1],
    &[
        8, 3, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    ],
];
/// For each event of a picture of its own, the place of its code above.
const INTRA_CODES: [(u16, u8); 102] = [
    (0x2, 2),
    (0x6, 3),
    (0xf, 4),
    (0xd, 5),
    (0xc, 5),
    (0x15, 6),
    (0x13, 6),
    (0x12, 6),
    (0x17, 7),
    (0x1f, 8),
    (0x1e, 8),
    (0x1d, 8),
    (0x25, 9),
    (0x24, 9),
    (0x23, 9),
    (0x21, 9),
    (0x21, 10),
    (0x20, 10),
    (0xf, 10),
    (0xe, 10),
    (0x7, 11),
    (0x6, 11),
    (0x20, 11),
    (0x21, 11),
    (0x50, 12),
    (0x51, 12),
    (0x52, 12),
    (0xe, 4),
    (0x14, 6),
    (0x16, 7),
    (0x1c, 8),
    (0x20, 9),
    (0x1f, 9),
    (0xd, 10),
    (0x22, 11),
    (0x53, 12),
    (0x55, 12),
    (0xb, 5),
    (0x15, 7),
    (0x1e, 9),
    (0xc, 10),
    (0x56, 12),
    (0x11, 6),
    (0x1b, 8),
    (0x1d, 9),
    (0xb, 10),
    (0x10, 6),
    (0x22, 9),
    (0xa, 10),
    (0xd, 6),
    (0x1c, 9),
    (0x8, 10),
    (0x12, 7),
    (0x1b, 9),
    (0x54, 12),
    (0x14, 7),
    (0x1a, 9),
    (0x57, 12),
    (0x19, 8),
    (0x9, 10),
    (0x18, 8),
    (0x23, 11),
    (0x17, 8),
    (0x19, 9),
    (0x18, 9),
    (0x7, 10),
    (0x58, 12),
    (0x7, 4),
    (0xc, 6),
    (0x16, 8),
    (0x17, 9),
    (0x6, 10),
    (0x5, 11),
    (0x4, 11),
    (0x59, 12),
    (0xf, 6),
    (0x16, 9),
    (0x5, 10),
    (0xe, 6),
    (0x4, 10),
    (0x11, 7),
    (0x24, 11),
    (0x10, 7),
    (0x25, 11),
    (0x13, 7),
    (0x5a, 12),
    (0x15, 8),
    (0x5b, 12),
    (0x14, 8),
    (0x13, 8),
    (0x1a, 8),
    (0x15, 9),
    (0x14, 9),
    (0x13, 9),
    (0x12, 9),
    (0x11, 9),
    (0x26, 11),
    (0x27, 11),
    (0x5c, 12),
    (0x5d, 12),
    (0x5e, 12),
    (0x5f, 12),
];

impl Events {
    fn new(codes: &[(u16, u8); 102], counts: [&[u8]; 2]) -> Self {
        let (mut levels, mut runs) = ([[0; 64]; 2], [[0; 64]; 2]);
        let mut events = Vec::new();
        for (last, counts) in counts.iter().enumerate() {
            for (run, &count) in counts.iter().enumerate() {
                levels[last][run] = count;
                for level in 1..=count {
                    runs[last][level as usize] = run as u8;
                    events.push(Event {
                        last: last == 1,
                        run: run as u8,
                        level,
                    });
                }
            }
        }
        debug_assert_eq!(events.len(), codes.len());
        let escape = Event {
            last: false,
            run: 0,
            level: 0,
        };
        let all = codes.iter().zip(events).chain([(&ESCAPE, escape)]);
        let list: Vec<_> = all
            .map(|(&(code, length), event)| (code.into(), length.into(), event))
            .collect();
        Self {
            codes: Codes::new(&list),
            levels,
            runs,
        }
    }
}

/// All codes of the format.
pub(super) struct Tables {
    pub intra_head: Codes<Head>,
    pub inter_head: Codes<Head>,
    /// Which of the four blocks of brightness have frequencies.
    pub blocks: Codes<u8>,
    /// Half of the distance that a vector differs, without its sign.
    pub distance: Codes<u8>,
    /// How many bits the difference of an average has: brightness, then color.
    pub averages: [Codes<u8>; 2],
    /// The same for the corners of a moving background.
    pub corner: Codes<u8>,
    /// Frequencies of blocks with and without another picture.
    pub inter: Events,
    pub intra: Events,
}

impl Default for Tables {
    fn default() -> Self {
        use Shape::{Filling, Four, Intra, Whole};
        let head = |(code, length, shape, changes, colors)| {
            let head = Head {
                shape,
                changes,
                colors,
            };
            (code, length, head)
        };
        let intra_head = [
            (1, 1, Intra, false, 0),
            (1, 3, Intra, false, 1),
            (2, 3, Intra, false, 2),
            (3, 3, Intra, false, 3),
            (1, 4, Intra, true, 0),
            (1, 6, Intra, true, 1),
            (2, 6, Intra, true, 2),
            (3, 6, Intra, true, 3),
            (1, 9, Filling, false, 0),
        ];
        let inter_head = [
            (1, 1, Whole, false, 0),
            (3, 4, Whole, false, 1),
            (2, 4, Whole, false, 2),
            (5, 6, Whole, false, 3),
            (3, 3, Whole, true, 0),
            (7, 7, Whole, true, 1),
            (6, 7, Whole, true, 2),
            (5, 9, Whole, true, 3),
            (2, 3, Four, false, 0),
            (5, 7, Four, false, 1),
            (4, 7, Four, false, 2),
            (5, 8, Four, false, 3),
            (3, 5, Intra, false, 0),
            (4, 8, Intra, false, 1),
            (3, 8, Intra, false, 2),
            (3, 7, Intra, false, 3),
            (4, 6, Intra, true, 0),
            (4, 9, Intra, true, 1),
            (3, 9, Intra, true, 2),
            (2, 9, Intra, true, 3),
            (1, 9, Filling, false, 0),
        ];
        let blocks = [
            (3, 4),
            (5, 5),
            (4, 5),
            (9, 4),
            (3, 5),
            (7, 4),
            (2, 6),
            (11, 4),
            (2, 5),
            (3, 6),
            (5, 4),
            (10, 4),
            (4, 4),
            (8, 4),
            (6, 4),
            (3, 2),
        ];
        let distance = [
            (1, 1),
            (1, 2),
            (1, 3),
            (1, 4),
            (3, 6),
            (5, 7),
            (4, 7),
            (3, 7),
            (11, 9),
            (10, 9),
            (9, 9),
            (17, 10),
            (16, 10),
            (15, 10),
            (14, 10),
            (13, 10),
            (12, 10),
            (11, 10),
            (10, 10),
            (9, 10),
            (8, 10),
            (7, 10),
            (6, 10),
            (5, 10),
            (4, 10),
            (7, 11),
            (6, 11),
            (5, 11),
            (4, 11),
            (3, 11),
            (2, 11),
            (3, 12),
            (2, 12),
        ];
        let brightness = [
            (3, 3),
            (3, 2),
            (2, 2),
            (2, 3),
            (1, 3),
            (1, 4),
            (1, 5),
            (1, 6),
            (1, 7),
            (1, 8),
            (1, 9),
            (1, 10),
            (1, 11),
        ];
        let color = [
            (3, 2),
            (2, 2),
            (1, 2),
            (1, 3),
            (1, 4),
            (1, 5),
            (1, 6),
            (1, 7),
            (1, 8),
            (1, 9),
            (1, 10),
            (1, 11),
            (1, 12),
        ];
        let corner = [
            (0, 2),
            (2, 3),
            (3, 3),
            (4, 3),
            (5, 3),
            (6, 3),
            (14, 4),
            (30, 5),
            (62, 6),
            (126, 7),
            (254, 8),
            (510, 9),
            (1022, 10),
            (2046, 11),
            (4094, 12),
        ];
        Self {
            intra_head: Codes::new(&intra_head.map(head)),
            inter_head: Codes::new(&inter_head.map(head)),
            blocks: numbered(&blocks),
            distance: numbered(&distance),
            averages: [numbered(&brightness), numbered(&color)],
            corner: numbered(&corner),
            inter: Events::new(&CODES, INTER_LEVELS),
            intra: Events::new(&INTRA_CODES, INTRA_LEVELS),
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
    fn both_lists_of_events_use_the_same_codes() {
        let mut lists = [CODES, INTRA_CODES];
        lists.iter_mut().for_each(|list| list.sort_unstable());
        assert_eq!(lists[0], lists[1]);
    }

    #[test]
    fn every_order_visits_each_frequency_once() {
        for order in [ZIGZAG, ROWS_FIRST, COLUMNS_FIRST] {
            let mut seen = order;
            seen.sort_unstable();
            assert!(
                seen.iter()
                    .enumerate()
                    .all(|(at, &place)| at == place.into())
            );
        }
    }

    #[test]
    fn codes_leave_little_unused() {
        fn free<T>(codes: &Codes<T>) -> u32 {
            let taken = codes.list.iter().map(|(_, length, _)| 1 << (16 - length));
            (1 << 16) - taken.sum::<u32>()
        }
        let tables = Tables::default();
        // Codes with too many zeros could be mistaken for a marker.
        assert_eq!(free(&tables.inter_head), 1 << 7);
        assert_eq!(free(&tables.blocks), 2 << 10);
        assert_eq!(free(&tables.distance), 2 << 4);
        assert_eq!(free(&tables.averages[0]), 1 << 5);
        assert_eq!(free(&tables.averages[1]), 1 << 4);
        assert_eq!(free(&tables.corner), 1 << 4);
        for events in [&tables.inter, &tables.intra] {
            assert_eq!(free(&events.codes), free(&tables.inter.codes));
            assert!(free(&events.codes) < 1 << 10);
        }
    }
}
