//! The tables that a stream does not have to bring: ITU-T T.81, Annex K.

use super::codes::{Codes, Use};

/// Where each frequency of a block is, in the order in which a stream has them: figure A.6.
/// A block has them column by column, because the [transform](super::transform) begins with
/// the lines.
pub(super) const ZIGZAG: [u8; 64] = [
    0, 8, 1, 2, 9, 16, 24, 17, 10, 3, 4, 11, 18, 25, 32, 40, 33, 26, 19, 12, 5, 6, 13, 20, 27, 34,
    41, 48, 56, 49, 42, 35, 28, 21, 14, 7, 15, 22, 29, 36, 43, 50, 57, 58, 51, 44, 37, 30, 23, 31,
    38, 45, 52, 59, 60, 53, 46, 39, 47, 54, 61, 62, 55, 63,
];

/// How coarse each frequency of the brightness is, and of the colors: tables K.1 and K.2 in the
/// order of a stream.
const BRIGHT: [u16; 64] = [
    16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37,
    29, 40, 58, 51, 61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81,
    87, 95, 98, 103, 104, 103, 62, 77, 113, 121, 112, 100, 120, 92, 101, 103, 99,
];
const COLOR: [u16; 64] = [
    17, 18, 18, 24, 21, 24, 47, 26, 26, 47, 99, 66, 56, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// How many codes there are of each length, and what they stand for: tables K.3 to K.6.
type Usual = ([u8; 16], &'static [u8]);

const SIZES: &[u8] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const BRIGHT_AVERAGES: Usual = ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], SIZES);
const COLOR_AVERAGES: Usual = ([0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], SIZES);
const BRIGHT_REST: Usual = (
    [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
    &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
        0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52,
        0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25,
        0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45,
        0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
        0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83,
        0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
        0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
        0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3,
        0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8,
        0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
);
const COLOR_REST: Usual = (
    [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119],
    &[
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61,
        0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33,
        0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18,
        0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44,
        0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
        0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a,
        0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97,
        0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
        0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca,
        0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7,
        0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
);

/// All that a stream can set, and that stays until it sets it again. A film may have it in its
/// first picture alone, or not at all.
#[derive(Clone)]
pub(super) struct Tables {
    /// How coarse each frequency is, in the order of a stream.
    pub steps: [[u16; 64]; 4],
    /// The codes for averages.
    pub averages: [Codes; 4],
    /// The codes for all other frequencies.
    pub rest: [Codes; 4],
}

impl Default for Tables {
    fn default() -> Self {
        let codes = |[bright, color]: [Usual; 2], task| {
            let [bright, color] =
                [bright, color].map(|(counts, symbols)| Codes::new(&counts, symbols, task));
            // Nobody says what the others are, and most often they are not there either.
            let (bright, color) = (bright.unwrap_or_default(), color.unwrap_or_default());
            [bright.clone(), color.clone(), bright, color]
        };
        Self {
            steps: [BRIGHT, COLOR, BRIGHT, COLOR],
            averages: codes([BRIGHT_AVERAGES, COLOR_AVERAGES], Use::Averages),
            rest: codes([BRIGHT_REST, COLOR_REST], Use::Rest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_goes_along_the_diagonals() {
        // Figure A.6, line by line. Ours is the same with lines and columns exchanged.
        let mut place = (0_i32, 0_i32);
        for at in ZIGZAG {
            assert_eq!(i32::from(at), 8 * place.1 + place.0);
            let up = (place.0 + place.1) % 2 == 0;
            place = match (up, place) {
                (true, (line, 7)) => (line + 1, 7),
                (true, (0, column)) => (0, column + 1),
                (true, (line, column)) => (line - 1, column + 1),
                (false, (7, column)) => (7, column + 1),
                (false, (line, 0)) => (line + 1, 0),
                (false, (line, column)) => (line + 1, column - 1),
            };
        }
    }

    #[test]
    fn the_usual_tables_are_complete() {
        for (counts, symbols) in [BRIGHT_AVERAGES, COLOR_AVERAGES, BRIGHT_REST, COLOR_REST] {
            let count: usize = counts.iter().map(|count| usize::from(*count)).sum();
            assert_eq!(count, symbols.len());
            let mut sorted = symbols.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), symbols.len(), "a symbol has two codes");
            assert!(Codes::new(&counts, symbols, Use::Rest).is_some());
        }
        // Every mix of up to 15 zeros and ten sizes, the end, and 16 zeros.
        assert_eq!(BRIGHT_REST.1.len(), 162);
        // In the order of the standard, the first line of K.1 ends with 61 and its last with 99.
        let place = |at: u8| ZIGZAG.iter().position(|place| *place == at).unwrap();
        assert_eq!(BRIGHT[place(7 * 8)], 61);
        assert_eq!(BRIGHT[place(7)], 72);
        assert_eq!(BRIGHT[place(3 * 8 + 3)], 29);
        assert_eq!(COLOR[place(3 * 8)], 47);
        assert_eq!(COLOR[place(2 * 8 + 2)], 56);
    }
}
