//! The checksums of frames: sections 9.1.8 and 9.3 of FLAC. AC-3 has the long one, too.

/// The checksum of a head of FLAC.
pub(crate) fn short(data: &[u8]) -> u8 {
    const TABLE: [u8; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let mut sum = at as u8;
            let mut bit = 0;
            while bit < 8 {
                sum = sum << 1 ^ if sum & 0x80 == 0 { 0 } else { 0x07 };
                bit += 1;
            }
            table[at] = sum;
            at += 1;
        }
        table
    };
    let add = |sum: u8, byte: &u8| TABLE[usize::from(sum ^ byte)];
    data.iter().fold(0, add)
}

/// The checksum of a frame. With its own one at the end, it comes to zero.
pub(crate) fn long(data: &[u8]) -> u16 {
    let (eights, rest) = data.as_chunks::<8>();
    let sum = eights.iter().fold(0, |sum: u16, eight| {
        let [a, b, c, d, e, f, g, h] = *eight;
        let [high, low] = sum.to_be_bytes();
        let far = |zeros: usize, byte: u8| TABLES[zeros][usize::from(byte)];
        far(7, a ^ high)
            ^ far(6, b ^ low)
            ^ far(5, c)
            ^ far(4, d)
            ^ far(3, e)
            ^ far(2, f)
            ^ far(1, g)
            ^ far(0, h)
    });
    rest.iter().fold(sum, |sum, &byte| add(sum, byte))
}

const fn add(sum: u16, byte: u8) -> u16 {
    let [high, low] = sum.to_be_bytes();
    (low as u16) << 8 ^ TABLES[0][(high ^ byte) as usize]
}

/// What a byte adds to the sum if so many zeros follow it. That way, eight bytes need no
/// more steps after each other than one.
static TABLES: [[u16; 256]; 8] = {
    let mut tables = [[0; 256]; 8];
    let mut at = 0;
    while at < 256 {
        let mut sum = (at as u16) << 8;
        let mut zeros = 0;
        while zeros < 8 {
            let mut bit = 0;
            while bit < 8 {
                sum = sum << 1 ^ if sum & 0x8000 == 0 { 0 } else { 0x8005 };
                bit += 1;
            }
            tables[zeros][at] = sum;
            zeros += 1;
        }
        at += 1;
    }
    tables
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_the_known_ones() {
        assert_eq!(short(b"123456789"), 0xf4);
        assert_eq!(long(b"123456789"), 0xfee8);
        assert_eq!((short(b""), long(b"")), (0, 0));
    }

    #[test]
    fn many_bytes_at_once_make_the_same_sum_as_one_by_one() {
        let data: Vec<u8> = (0..60_u32).map(|at| (at * at * 7 + 3) as u8).collect();
        for end in 0..=data.len() {
            let slow = data[..end].iter().fold(0, |sum: u16, &byte| {
                (0..8).fold(sum ^ u16::from(byte) << 8, |sum: u16, _| {
                    sum << 1 ^ if sum >> 15 == 1 { 0x8005 } else { 0 }
                })
            });
            assert_eq!(long(&data[..end]), slow, "{end} bytes");
            let sealed = [&data[..end], &slow.to_be_bytes()].concat();
            assert_eq!(long(&sealed), 0);
        }
    }
}
