//! Chunks: a name of four letters, a length, and data up to an even place. Numbers
//! have their lowest byte first.

/// Length of the name and the size of a chunk.
pub const HEAD: usize = 8;

/// The name and the length of the data of a chunk.
pub fn head(data: &[u8]) -> Option<([u8; 4], u32)> {
    Some((id(data, 0)?, word(data, 4)?))
}

/// The chunks in a piece of data. The last one can be cut short.
pub struct Chunks<'a>(pub &'a [u8]);

impl<'a> Iterator for Chunks<'a> {
    type Item = ([u8; 4], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let (name, size) = head(self.0)?;
        let rest = &self.0[HEAD..];
        let size = usize::try_from(size).unwrap_or(usize::MAX).min(rest.len());
        let (body, rest) = rest.split_at(size);
        self.0 = rest.get(size % 2..).unwrap_or_default();
        Some((name, body))
    }
}

pub fn id(data: &[u8], at: usize) -> Option<[u8; 4]> {
    data.get(at..)?.first_chunk().copied()
}

pub fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

pub fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(id(data, at)?))
}

pub fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// The number of the stream that the name of its chunks begins with.
pub fn stream(name: &[u8]) -> Option<usize> {
    let digit = |at: usize| char::from(*name.get(at)?).to_digit(10);
    Some((digit(0)? * 10 + digit(1)?) as usize)
}
