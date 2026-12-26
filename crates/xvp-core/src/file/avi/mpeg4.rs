//! The little that a reader has to know about MPEG-4 video, ISO/IEC 14496-2.

use super::order::units;

/// What the headers of a stream say about its pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    /// Width and height of one sample.
    pub aspect: (u32, u32),
}

/// Whether a part describes all pictures of a stream.
fn is_layer(unit: &[u8]) -> bool {
    matches!(unit, [0x20..0x30, ..])
}

/// The headers of a stream, up to its first picture. Nothing without a description of
/// the pictures.
pub fn headers(data: &[u8]) -> Option<&[u8]> {
    let mut found = false;
    let mut end = data.len();
    for unit in units(data) {
        found |= is_layer(unit);
        if unit.first() == Some(&0xb6) {
            end = unit.as_ptr().addr() - data.as_ptr().addr() - 3;
            break;
        }
    }
    found.then(|| &data[..end])
}

/// Read the headers: clause 6.2.3 of the standard. None for a kind of stream that films
/// do not have.
pub fn shape(headers: &[u8]) -> Option<Shape> {
    let layer = &units(headers).find(|unit| is_layer(unit))?[1..];
    let mut at = 0;
    let mut take = |count: usize| {
        let mut value = 0;
        for at in at..at + count {
            value = value << 1 | u32::from(layer.get(at / 8)? >> (7 - at % 8) & 1);
        }
        at += count;
        Some(value)
    };
    take(9)?;
    if take(1)? == 1 {
        take(7)?;
    }
    let aspect = match take(4)? {
        2 => (12, 11),
        3 => (10, 11),
        4 => (16, 11),
        5 => (40, 33),
        15 => (take(8)?, take(8)?),
        _ => (1, 1),
    };
    if take(1)? == 1 {
        take(3)?;
        if take(1)? == 1 {
            // Buffers of a broadcast receiver.
            take(79)?;
        }
    }
    // Another shape than a rectangle.
    if take(2)? != 0 {
        return None;
    }
    take(1)?;
    let clock = take(16)?;
    take(1)?;
    if take(1)? == 1 {
        // As many bits as the largest number below the clock has.
        take(clock.max(2).wrapping_sub(1).ilog2() as usize + 1)?;
    }
    take(1)?;
    let width = take(13)?;
    take(1)?;
    let height = take(13)?;
    (width > 0 && height > 0).then_some(Shape {
        width,
        height,
        aspect: if aspect.0 > 0 && aspect.1 > 0 {
            aspect
        } else {
            (1, 1)
        },
    })
}

/// The [`kind`] of a picture that needs no other.
pub const OWN: u8 = 0;
/// The [`kind`] of a picture that is made from the ones before and after it, and so is
/// shown at once.
pub const BETWEEN: u8 = 2;

/// What the first picture of a packet is made from: `vop_coding_type` in clause 6.3.5.
pub fn kind(packet: &[u8]) -> Option<u8> {
    let picture = units(packet).find(|unit| unit.first() == Some(&0xb6))?;
    Some(picture.get(1)? >> 6)
}
