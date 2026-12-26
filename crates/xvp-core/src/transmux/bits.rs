//! Read the headers of pictures and sound bit by bit.

pub(super) struct Bits<'a> {
    pub data: &'a [u8],
    pub pos: usize,
    /// Whether a three keeps two zeros from looking like a start code.
    escaped: bool,
}

impl<'a> Bits<'a> {
    /// Read a unit of H.264 or H.265.
    pub fn new(data: &'a [u8]) -> Self {
        let escaped = true;
        Self {
            data,
            pos: 0,
            escaped,
        }
    }

    /// Read bytes that mean what they say.
    pub fn plain(data: &'a [u8]) -> Self {
        Self {
            escaped: false,
            ..Self::new(data)
        }
    }

    pub fn flag(&mut self) -> Option<bool> {
        let i = self.pos / 8;
        let mut byte = *self.data.get(i)?;
        // Consume emulation-prevention bytes only while reading syntax.
        // Keep the escaped bytes in both avcC and the samples.
        if self.escaped
            && self.pos.is_multiple_of(8)
            && i >= 2
            && byte <= 3
            && self.data[i - 1] == 0
            && self.data[i - 2] == 0
        {
            if byte != 3 {
                return None;
            }
            byte = *self.data.get(i + 1)?;
            if byte > 3 {
                return None;
            }
            self.pos += 8;
        }
        let bit = byte & (0x80 >> (self.pos % 8)) != 0;
        self.pos += 1;
        Some(bit)
    }

    pub fn take(&mut self, n: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..n {
            value = (value << 1) | u32::from(self.flag()?);
        }
        Some(value)
    }

    /// Take a flag, and if it is set some bits that say more.
    pub fn option(&mut self, n: u32) -> Option<Option<u32>> {
        Some(if self.flag()? {
            Some(self.take(n)?)
        } else {
            None
        })
    }

    pub fn ue(&mut self, max: u32) -> Option<u32> {
        let mut leading = 0;
        while !self.flag()? {
            leading += 1;
            if leading > 31 {
                return None;
            }
        }
        let value = (1_u32 << leading) - 1 + self.take(leading)?;
        (value <= max).then_some(value)
    }

    /// A signed value of any size.
    pub fn offset(&mut self) -> Option<i64> {
        let mut leading = 0;
        while !self.flag()? {
            leading += 1;
            if leading > 32 {
                return None;
            }
        }
        let code = (1_i64 << leading) - 1 + i64::from(self.take(leading)?);
        Some(if code % 2 == 0 {
            -code / 2
        } else {
            code / 2 + 1
        })
    }

    pub fn trailing(&self) -> bool {
        self.pos / 8 + 1 == self.data.len()
            && self.data[self.pos / 8] & (0xff >> (self.pos % 8)) == (0x80 >> (self.pos % 8))
    }
}

/// Put values of a few bits each into bytes, with zeros at the end.
pub(super) fn pack(fields: &[(u32, u32)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut at = 0;
    for &(value, count) in fields {
        for shift in (0..count).rev() {
            if at % 8 == 0 {
                bytes.push(0);
            }
            if let Some(last) = bytes.last_mut() {
                *last |= ((value >> shift & 1) as u8) << (7 - at % 8);
            }
            at += 1;
        }
    }
    bytes
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A number as headers write it, for [`pack`].
    pub fn ue(value: u32) -> (u32, u32) {
        (value + 1, 2 * (value + 1).ilog2() + 1)
    }

    #[test]
    fn a_three_behind_two_zeros_says_nothing_in_a_unit_of_pictures() {
        let data = [0, 0, 3, 1, 0x80];
        assert_eq!(Bits::new(&data).take(32), Some(0x0180));
        assert_eq!(Bits::plain(&data).take(32), Some(0x0301));
        assert_eq!(Bits::new(&[0, 0, 2]).take(24), None);
        assert_eq!(Bits::plain(&[0, 0, 2]).take(24), Some(2));
    }

    #[test]
    fn numbers_that_never_end_are_no_numbers() {
        assert_eq!(Bits::plain(&[0; 9]).ue(u32::MAX), None);
        assert_eq!(Bits::plain(&[0; 9]).offset(), None);
        assert_eq!(Bits::plain(&[0b0010_1000]).ue(9), Some(4));
        assert_eq!(Bits::plain(&[0b0010_1000]).ue(3), None);
        assert_eq!(Bits::plain(&[]).option(1), None);
        assert_eq!(Bits::plain(&[0]).option(9), Some(None));
        assert_eq!(Bits::plain(&[0xff]).option(3), Some(Some(7)));
    }

    #[test]
    fn small_values_share_bytes() {
        assert_eq!(pack(&[(1, 2), (0x3f, 6), (5, 3)]), [0x7f, 0xa0]);
        assert!(pack(&[]).is_empty());
    }
}
