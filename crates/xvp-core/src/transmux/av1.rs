//! The colors that a stream of AV1 states in front of its pictures.

use super::bits::Bits;

/// Primaries, transfer, matrix and range from the record `av1C`, which ends with the
/// sequence header. None if it does not say.
pub fn colors(config: &[u8]) -> Option<[u16; 4]> {
    const SEQUENCE: u8 = 1;
    let mut rest = config.get(4..)?;
    // The first unit, whose length takes seven bits of each byte.
    let &first = rest.split_off_first()?;
    if first >> 3 & 15 != SEQUENCE {
        return None;
    }
    if first & 4 > 0 {
        rest.split_off_first()?;
    }
    if first & 2 > 0 {
        while rest.split_off_first()? & 128 > 0 {}
    }
    sequence(&mut Bits::plain(rest))
}

// Clause 5.5 of the standard, up to the colors.
fn sequence(bits: &mut Bits<'_>) -> Option<[u16; 4]> {
    let profile = bits.take(3)?;
    bits.pos += 1;
    let still = bits.flag()?;
    if still {
        bits.pos += 5;
    } else {
        points(bits)?;
    }
    let width = bits.take(4)? as usize + 1;
    let height = bits.take(4)? as usize + 1;
    bits.pos += width + height;
    if !still {
        bits.option(7)?;
    }
    bits.pos += 3;
    if !still {
        tools(bits)?;
    }
    bits.pos += 3;
    let deep = bits.flag()?;
    if profile == 2 && deep {
        bits.pos += 1;
    }
    let gray = profile != 1 && bits.flag()?;
    if !bits.flag()? {
        return None;
    }
    let [primaries, transfer, matrix] = [bits.take(8)?, bits.take(8)?, bits.take(8)?];
    // The colors of a screen have no bit for the range.
    let full = (!gray && [primaries, transfer, matrix] == [1, 13, 0]) || bits.flag()?;
    Some([primaries, transfer, matrix, full.into()].map(|part| part as u16))
}

// The clock, and what a decoder needs for each part of the stream.
fn points(bits: &mut Bits<'_>) -> Option<()> {
    let mut delay = None;
    if bits.flag()? {
        bits.pos += 64;
        if bits.flag()? {
            let mut zeros = 0;
            while !bits.flag()? {
                zeros += 1;
            }
            bits.pos += zeros;
        }
        if bits.flag()? {
            delay = Some(bits.take(5)? + 1);
            bits.pos += 42;
        }
    }
    let waits = bits.flag()?;
    for _ in 0..=bits.take(5)? {
        bits.pos += 12;
        if bits.take(5)? > 7 {
            bits.pos += 1;
        }
        if let Some(delay) = delay {
            bits.option(2 * delay + 1)?;
        }
        if waits {
            bits.option(4)?;
        }
    }
    Some(())
}

// Which ways to encode the stream uses.
fn tools(bits: &mut Bits<'_>) -> Option<()> {
    bits.pos += 4;
    let ordered = bits.flag()?;
    if ordered {
        bits.pos += 2;
    }
    let screen = bits.flag()? || bits.flag()?;
    if screen && !bits.flag()? {
        bits.pos += 1;
    }
    if ordered {
        bits.pos += 3;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // From SVT-AV1: HDR10, colors for a computer with full range, and nothing said.
    const HDR: [u8; 20] = [
        0x81, 0, 0x4c, 0, 0x0a, 0x0e, 2, 0, 0, 5, 0x19, 0xbf, 0xc7, 0, 0xbe, 0x14, 0x24, 0x40,
        0x24, 0x10,
    ];
    const FULL: [u8; 20] = [
        0x81, 0, 0x0c, 0, 0x0a, 0x0e, 2, 0, 0, 5, 0x19, 0xbf, 0xc7, 0, 0xbe, 4, 4, 4, 6, 0x10,
    ];
    const SILENT: [u8; 17] = [
        0x81, 0, 0x0c, 0, 0x0a, 0x0b, 2, 0, 0, 5, 0x61, 0xe7, 0xf6, 0x60, 0x17, 0xc0, 2,
    ];
    // The first one with a clock, whose tick is one picture, and with 300 ticks.
    const CLOCK: [u8; 28] = [
        0x81, 0, 0x4c, 0, 0x0a, 0x16, 4, 0, 0, 0, 4, 0, 0, 0, 0x67, 0x40, 0, 0, 0xa3, 0x37, 0xf8,
        0xe0, 0x17, 0xc2, 0x84, 0x89, 4, 0xc2,
    ];
    const LONG_CLOCK: [u8; 30] = [
        0x81, 0, 0x4c, 0, 0x0a, 0x18, 4, 0, 0, 0, 4, 0, 0, 0, 0xca, 1, 0x2c, 0x40, 0, 0, 0xa3,
        0x37, 0xf8, 0xe0, 0x17, 0xc2, 0x80, 0x86, 0x80, 0x82,
    ];

    #[test]
    fn the_sequence_tells_its_colors() {
        assert_eq!(colors(&HDR), Some([9, 16, 9, 0]));
        assert_eq!(colors(&FULL), Some([1, 1, 1, 1]));
        assert_eq!(colors(&SILENT), None);
        assert_eq!(colors(&CLOCK), Some([9, 18, 9, 1]));
        assert_eq!(colors(&LONG_CLOCK), Some([1, 13, 1, 0]));
    }

    #[test]
    fn damaged_sequences_tell_nothing() {
        // Without the last byte, the bits after the colors are missing, and no more.
        for whole in [&HDR[..], &FULL, &CLOCK, &LONG_CLOCK] {
            for size in 0..whole.len() - 2 {
                assert_eq!(colors(&whole[..size]), None, "{size}");
            }
        }
        // A length without an end, and a number that is all zeros.
        assert_eq!(colors(&[0x81, 0, 0, 0, 0x0a, 255, 255, 255]), None);
        let mut endless = CLOCK.to_vec();
        endless.truncate(14);
        endless.resize(10_000, 0);
        assert_eq!(colors(&endless), None);
        for bit in 0..8 * CLOCK.len() {
            let mut changed = CLOCK;
            changed[bit / 8] ^= 1 << (bit % 8);
            colors(&changed);
        }
    }
}
