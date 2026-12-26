//! The zlib streams of RFC 1950 and 1951, in which Matroska files pack subtitles.

use xvp_core::order::sort_by_key;

/// The alphabets of lengths and distances: the smallest number, and how many bits tell the
/// rest.
const LENGTHS: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
/// The order in which a block tells the lengths of the codes for its lengths of codes.
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Bits from the lowest one of each byte on.
struct Bits<'a> {
    data: &'a [u8],
    held: u32,
    count: u32,
}

impl Bits<'_> {
    /// No more than 16 of them.
    fn take(&mut self, count: u32) -> Option<u32> {
        while self.count < count {
            let (&byte, rest) = self.data.split_first()?;
            self.held |= u32::from(byte) << self.count;
            (self.data, self.count) = (rest, self.count + 8);
        }
        let bits = self.held & ((1 << count) - 1);
        self.held >>= count;
        self.count -= count;
        Some(bits)
    }

    /// Bytes begin here. Never more than a part of one is held.
    fn align(&mut self) {
        (self.held, self.count) = (0, 0);
    }
}

/// A Huffman code.
struct Codes {
    /// How many codes there are of each length.
    counts: [u16; 16],
    /// What they mean, in their order.
    symbols: Vec<u16>,
}

impl Codes {
    /// From the length of the code of each symbol.
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0; 16];
        for length in lengths.iter().filter(|length| **length > 0) {
            *counts.get_mut(usize::from(*length))? += 1;
        }
        let mut free = 1_i32;
        for count in &counts[1..] {
            free = free * 2 - i32::from(*count);
            if free < 0 {
                return None;
            }
        }
        let used = (0..).zip(lengths).filter(|(_, length)| **length > 0);
        let mut symbols: Vec<(u8, u16)> = used.map(|(at, length)| (*length, at)).collect();
        sort_by_key(&mut symbols, |(length, _)| u64::from(*length));
        let symbols = symbols.into_iter().map(|(_, symbol)| symbol).collect();
        Some(Self { counts, symbols })
    }

    fn read(&self, bits: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for count in &self.counts[1..] {
            let count = u32::from(*count);
            code = code << 1 | bits.take(1)?;
            first <<= 1;
            if code - first < count {
                let symbol = self.symbols.get((index + code - first) as usize)?;
                return Some(usize::from(*symbol));
            }
            (first, index) = (first + count, index + count);
        }
        None
    }
}

/// The bytes that a stream packs, if there are no more than `most` and nothing is wrong
/// with it.
pub fn unpack(data: &[u8], most: usize) -> Option<Vec<u8>> {
    let (&[method, flags], data) = data.split_first_chunk()?;
    let known = method & 15 == 8 && flags & 0x20 == 0;
    if !known || u16::from_be_bytes([method, flags]) % 31 != 0 {
        return None;
    }
    let (held, count) = (0, 0);
    let mut bits = Bits { data, held, count };
    let mut out = Vec::new();
    loop {
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => {
                bits.align();
                let size = bits.take(16)?;
                if size != !bits.take(16)? & 0xffff {
                    return None;
                }
                let (bytes, rest) = bits.data.split_at_checked(size as usize)?;
                bits.data = rest;
                out.extend_from_slice(bytes);
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                block(&mut bits, &lengths, &[5; 30], most, &mut out)?;
            }
            2 => {
                let (lengths, count) = tables(&mut bits)?;
                let (symbols, distances) = lengths.split_at(count);
                block(&mut bits, symbols, distances, most, &mut out)?;
            }
            _ => return None,
        }
        if out.len() > most {
            return None;
        }
        if last {
            break;
        }
    }
    bits.align();
    (bits.data.get(..4)? == sum(&out).to_be_bytes()).then_some(out)
}

/// The lengths of the codes of a block, and how many of them are not for distances.
fn tables(bits: &mut Bits) -> Option<(Vec<u8>, usize)> {
    let count = bits.take(5)? as usize + 257;
    let all = count + bits.take(5)? as usize + 1;
    let known = bits.take(4)? as usize + 4;
    let mut lengths = [0; 19];
    for place in &ORDER[..known] {
        lengths[*place] = bits.take(3)? as u8;
    }
    let codes = Codes::new(&lengths)?;
    let mut lengths = Vec::with_capacity(all);
    while lengths.len() < all {
        let (length, times) = match codes.read(bits)? {
            16 => (*lengths.last()?, bits.take(2)? + 3),
            17 => (0, bits.take(3)? + 3),
            18 => (0, bits.take(7)? + 11),
            length => (length as u8, 1),
        };
        lengths.resize(lengths.len() + times as usize, length);
    }
    (lengths.len() == all).then_some((lengths, count))
}

fn block(
    bits: &mut Bits,
    symbols: &[u8],
    distances: &[u8],
    most: usize,
    out: &mut Vec<u8>,
) -> Option<()> {
    let (symbols, distances) = (Codes::new(symbols)?, Codes::new(distances)?);
    while out.len() <= most {
        let symbol = match symbols.read(bits)? {
            256 => return Some(()),
            byte @ 0..256 => {
                out.push(byte as u8);
                continue;
            }
            symbol => symbol - 257,
        };
        let &(length, more) = LENGTHS.get(symbol)?;
        let length = u32::from(length) + bits.take(more.into())?;
        // Two distances in a row take one more bit than the two before.
        let distance = distances.read(bits).filter(|distance| *distance < 30)? as u32;
        let more = (distance / 2).saturating_sub(1);
        let base = if distance < 4 {
            distance
        } else {
            (2 + distance % 2) << more
        };
        let distance = (base + bits.take(more)? + 1) as usize;
        let from = out.len().checked_sub(distance)?;
        // The copy can go on with what it wrote itself.
        for at in from..from + length as usize {
            out.push(out[at]);
        }
    }
    None
}

/// The Adler-32 of these bytes.
fn sum(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1, 0);
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    b << 16 | a
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &[u8] = b"{\\i1}Hello,{\\i0} world";
    // Written by zlib: the line in one block of each kind, and then a longer text.
    const STORED: &[u8] = b"\x78\x01\x01\x16\x00\xe9\xff\x7b\x5c\x69\x31\x7d\x48\x65\x6c\x6c\x6f\x2c\x7b\x5c\x69\x30\x7d\x20\x77\x6f\x72\x6c\x64\x5e\xba\x08\x44";
    const FIXED: &[u8] = b"\x78\xda\xab\x8e\xc9\x34\xac\xf5\x48\xcd\xc9\xc9\xd7\xa9\x8e\xc9\x34\xa8\x55\x28\xcf\x2f\xca\x49\x01\x00\x5e\xba\x08\x44";
    const DYNAMIC: &[u8] = b"\x78\xda\x65\x92\x51\x76\xe3\x20\x0c\x45\xff\xb5\x0a\x2d\x41\x12\x06\x8c\x77\x03\x32\xea\x24\x4d\x93\x4c\x9b\xb6\xdb\x1f\x39\x76\x9b\xf8\xcc\xa7\x1e\x3e\xf8\xdd\x8b\x68\x42\x42\xe0\x09\xb9\x77\xc3\x06\x32\x61\x6e\x4d\x51\x67\x08\x1e\x72\x4a\x19\xe7\x6e\x30\xac\x5f\x10\x76\x7b\xf9\x03\x71\xc2\x40\x31\x66\xf4\xe1\x70\x84\x34\xe1\x10\x4b\x51\x5c\xa6\xd7\x13\xe4\x09\x63\x6f\xcd\xf0\x3e\xbe\x9d\x61\x5c\x6f\x25\x5c\xe7\xcb\x15\xca\x84\x45\x4b\x31\xac\x4d\xe7\xe5\xce\x03\x30\x4d\xa8\x1c\xa3\xe2\x4f\x74\x7c\x05\xf6\x6a\xbd\x74\xcb\xf8\x9b\x9d\xde\x80\x65\xeb\x46\xf8\x48\xcf\x17\xe0\xa5\xf3\x90\x9a\x66\x7c\x8a\xaf\x7f\x81\x97\xfe\xb9\x76\x53\x7c\xce\xdf\x3f\x80\x9d\x85\x5b\x20\x32\xdc\x1d\xdc\x3e\x81\xd3\x06\x4d\xb8\x3f\xf9\xfa\x06\x76\x46\x91\xde\xd4\xdc\x9e\xe3\x49\x96\x94\x15\x2b\xb0\x93\x49\x2b\x46\xd9\x31\x40\x68\x33\x45\x4b\x7f\x10\xa7\x09\x71\x28\xed\x2e\xf5\x05\xc4\x39\x42\xcd\x6d\xd6\xb5\x2f\x88\x03\x04\xeb\x6d\xb6\xad\x27\xc8\xb0\xc9\xa5\x9f\x7e\x20\x5e\x79\x68\x63\xcc\xbf\x82\x2f\x20\xde\x35\x72\x35\x56\x7c\x50\xcb\xf2\x10\x23\xa7\x92\x1f\x9a\x8f\x20\xe3\xf6\x3c\xf4\x24\xfa\x04\xe2\xc5\x53\x2c\x26\x3b\xd5\x67\x08\x8e\x90\x54\x29\xe8\xce\xf5\x15\x82\xc3\xe4\x81\x4d\x6c\x2f\xfb\x1d\xc2\xb6\x45\x2e\x6e\x6f\xfb\x06\xc1\x01\xc7\x50\x52\xfd\x4f\xf7\x17\x04\x47\x1d\x5b\x35\xff\x13\x04\x67\x2c\x03\xc5\x9a\xf1\x00\x21\x6d\xdb\x42\xce\x01\xc1\xa9\x6a\x4c\xca\x8b\x61\x5f\x53\xc7\xa9\x3d\x2b\xeb\xbd\x37\x04\xe7\x68\x59\x8b\xd9\xda\x17\xfe\x01\xfe\x39\xd7\x84";

    fn text() -> Vec<u8> {
        const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
        let line = |n: usize| {
            let letters = &LETTERS[n % 9..n % 9 + n % 17];
            format!("{n}: {:x} {letters}\n", n * n * 7919)
        };
        (0..40).map(line).collect::<String>().into_bytes()
    }

    #[test]
    fn every_kind_of_block_is_unpacked() {
        assert_eq!(unpack(STORED, 100).as_deref(), Some(LINE));
        assert_eq!(unpack(FIXED, 100).as_deref(), Some(LINE));
        assert_eq!(unpack(DYNAMIC, 10_000), Some(text()));
        // Exactly as much as somebody wants is fine.
        assert_eq!(unpack(FIXED, LINE.len()).as_deref(), Some(LINE));
        assert_eq!(unpack(FIXED, LINE.len() - 1), None);
        assert_eq!(unpack(STORED, LINE.len() - 1), None);
        assert_eq!(unpack(DYNAMIC, 100), None);
    }

    #[test]
    fn damage_is_noticed() {
        for stream in [STORED, FIXED, DYNAMIC] {
            for size in 0..stream.len() {
                assert_eq!(unpack(&stream[..size], 10_000), None, "{size}");
            }
            for at in 0..stream.len() {
                for bit in 0..8 {
                    let mut other = stream.to_vec();
                    other[at] ^= 1 << bit;
                    let found = unpack(&other, 10_000);
                    // Some bits mean nothing, such as the size of the window.
                    let whole = unpack(stream, 10_000);
                    assert!(found.is_none() || found == whole, "{at} {bit}");
                }
            }
        }
    }
}
