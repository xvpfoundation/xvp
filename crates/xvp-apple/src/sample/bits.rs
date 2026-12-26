//! Single bits, the highest of each byte first.

/// Reads bits.
pub struct Bits<'a> {
    data: &'a [u8],
    /// How many were read or passed.
    pub at: usize,
}

impl<'a> Bits<'a> {
    /// Start at the first bit.
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// Read a number of up to 32 bits.
    pub fn take(&mut self, count: usize) -> Option<u32> {
        let mut value = 0;
        for at in self.at..self.at + count {
            value = value << 1 | u32::from(self.data.get(at / 8)? >> (7 - at % 8) & 1);
        }
        self.at += count;
        Some(value)
    }

    /// Read one bit.
    pub fn flag(&mut self) -> Option<bool> {
        Some(self.take(1)? == 1)
    }

    /// Pass a field that is only there if the bit before it says so.
    pub fn skip(&mut self, count: usize) -> Option<()> {
        if self.flag()? {
            self.at += count;
        }
        Some(())
    }
}

/// Writes bits.
#[derive(Default)]
pub struct Writer {
    /// The last one is filled up with zeros.
    pub bytes: Vec<u8>,
    count: usize,
}

impl Writer {
    /// Write a number with so many bits.
    pub fn put(&mut self, value: u32, count: usize) {
        for bit in (0..count).rev() {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if let Some(last) = self.bytes.last_mut() {
                *last |= ((value >> bit & 1) as u8) << (7 - self.count % 8);
            }
            self.count += 1;
        }
    }

    /// Write a number as H.264 and HEVC do: the larger it is, the more bits it has.
    pub fn count(&mut self, value: u32) {
        let length = (value + 1).ilog2() as usize;
        self.put(0, length);
        self.put(value + 1, length + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let mut out = Writer::default();
        out.put(0b101, 3);
        out.put(0x1234_5678, 32);
        for value in [0, 1, 6, 7] {
            out.count(value);
        }
        let mut bits = Bits::new(&out.bytes);
        assert_eq!(bits.take(3), Some(0b101));
        assert_eq!(bits.take(32), Some(0x1234_5678));
        // One, then two bits after a zero, and so on.
        assert_eq!(bits.take(1 + 3 + 5 + 7), Some(0b1010_0011_1000_1000));
        assert_eq!(bits.flag(), Some(false));
        assert_eq!(bits.take(8), None);
        assert_eq!(Bits::new(&[]).flag(), None);
    }
}
