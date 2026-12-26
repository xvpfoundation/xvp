//! How many steps the values of a band can have, by the number that a frame stores for it.

use super::header::Header;

/// Some bands next to each other that offer the same choice.
#[derive(Debug)]
pub struct Row {
    pub bands: usize,
    /// How many bits their number has.
    pub width: u32,
    /// How many steps each number stands for. Zero is for a band without sound, and behind
    /// the first number for one that is forbidden.
    pub steps: &'static [u32; 16],
}

const fn row(bands: usize, width: u32, steps: &'static [u32; 16]) -> Row {
    Row {
        bands,
        width,
        steps,
    }
}

/// Every power of two, but one step is missing, so that there is one in the middle.
const ALL: [u32; 16] = [
    0, 3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767, 0,
];
const LOWEST: [u32; 16] = [
    0, 3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767, 65535,
];
const LOW: [u32; 16] = [
    0, 3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 65535,
];
const MIDDLE: [u32; 16] = [0, 3, 5, 7, 9, 15, 31, 65535, 0, 0, 0, 0, 0, 0, 0, 0];
const HIGH: [u32; 16] = [0, 3, 5, 65535, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Those of few bits read the start of a longer list.
const SLOW: [u32; 16] = [
    0, 3, 5, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767,
];
const HALVED: [u32; 16] = [
    0, 3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383,
];

/// Clause 2.4.2.5.
const SIMPLE: &[Row] = &[row(32, 4, &ALL)];
/// Tables B.2a to B.2d.
const NORMAL: &[Row] = &[
    row(3, 4, &LOWEST),
    row(8, 4, &LOW),
    row(12, 3, &MIDDLE),
    row(4, 2, &HIGH),
];
const FULL: &[Row] = &[
    row(3, 4, &LOWEST),
    row(8, 4, &LOW),
    row(12, 3, &MIDDLE),
    row(7, 2, &HIGH),
];
const NARROW: &[Row] = &[row(2, 4, &SLOW), row(6, 3, &SLOW)];
const NARROWER: &[Row] = &[row(2, 4, &SLOW), row(10, 3, &SLOW)];
/// Table B.1 of ISO/IEC 13818-3.
const LOWER_RATES: &[Row] = &[row(4, 4, &HALVED), row(7, 3, &SLOW), row(19, 2, &SLOW)];

/// The rows for a frame, from the lowest band up. Bands above them have no sound.
pub fn rows(header: &Header) -> &'static [Row] {
    if header.simple {
        return SIMPLE;
    }
    if header.lower {
        return LOWER_RATES;
    }
    // Without a speed, the frame counts as one of a high speed.
    let speed = header
        .speed
        .map_or(usize::MAX, |all| all / header.channels());
    match (header.rate, speed) {
        (48_000, 56..) | (_, 56..=80) => NORMAL,
        (_, 81..) => FULL,
        (32_000, _) => NARROWER,
        _ => NARROW,
    }
}

/// What the numbers of the scale factors stand for: Table B.1. Each is a third of an octave
/// below the one before. The standard ends one before the last.
pub const SCALES: [f32; 64] = {
    let thirds = [2., 1.587_401_051_968_199_4, 1.259_921_049_894_873_2];
    let mut out = [0.; 64];
    let mut at = 0;
    while at < 64 {
        out[at] = (thirds[at % 3] / (1_u32 << (at / 3)) as f64) as f32;
        at += 1;
    }
    out
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The last line of each table says how many bands it has, and how many bits their
    /// numbers have together.
    #[test]
    fn the_tables_have_as_many_bits_as_the_printed_ones() {
        for (rows, bands, bits) in [
            (SIMPLE, 32, 128),
            (NORMAL, 27, 88),
            (FULL, 30, 94),
            (NARROW, 8, 26),
            (NARROWER, 12, 38),
            (LOWER_RATES, 30, 75),
        ] {
            assert_eq!(rows.iter().map(|row| row.bands).sum::<usize>(), bands);
            let widths = rows.iter().map(|row| row.bands as u32 * row.width);
            assert_eq!(widths.sum::<u32>(), bits);
            for row in rows {
                let steps = &row.steps[1..1 << row.width];
                let steps = if rows.len() == 1 { &steps[..14] } else { steps };
                assert!(steps.is_sorted() && steps[0] == 3, "{steps:?}");
            }
        }
    }

    /// The headings of the tables name the rates and the speeds for each channel.
    #[test]
    fn a_table_goes_with_the_rate_and_the_speed_of_a_channel() {
        let bands = |rate, speed, mono| {
            let header = Header {
                simple: false,
                lower: false,
                rate,
                speed,
                padded: false,
                has_checksum: false,
                mono,
                bound: 32,
            };
            rows(&header).iter().map(|row| row.bands).sum::<usize>()
        };
        for (rate, narrow, high) in [(48_000, 8, 27), (44_100, 8, 30), (32_000, 12, 30)] {
            for speed in [32, 48] {
                assert_eq!(bands(rate, Some(speed), true), narrow);
                assert_eq!(bands(rate, Some(2 * speed), false), narrow);
            }
            for speed in [56, 64, 80] {
                assert_eq!(bands(rate, Some(speed), true), 27);
                assert_eq!(bands(rate, Some(2 * speed), false), 27);
            }
            for speed in [96, 192] {
                assert_eq!(bands(rate, Some(speed), true), high);
                assert_eq!(bands(rate, Some(2 * speed), false), high);
            }
            assert_eq!(bands(rate, None, true), high);
            assert_eq!(bands(rate, None, false), high);
        }
    }

    #[test]
    fn the_scales_are_the_printed_ones() {
        for (at, printed) in [
            (0, 2.),
            (1, 1.587_401),
            (2, 1.259_921),
            (3, 1.),
            (32, 0.001_230_391_6),
            (62, 0.000_001_201_554_3),
        ] {
            assert!((SCALES[at] / printed - 1.).abs() < 1e-6, "{at}");
        }
    }
}
