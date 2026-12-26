//! Frame complete movie fragments in an ongoing CMAF segment. Only the
//! top-level box headers cross the host boundary. MSE validates the samples.

use super::Result;

/// How large a box at the top level of a file or segment is, from its first 8 or
/// 16 bytes. None if it lasts to the end, as WebM does.
///
/// Nothing but known names can come `first`. That tells media from the page of a
/// login, whose first letters are a size and a name like any other.
pub fn size(header: &[u8], first: bool) -> Result<Option<u64>> {
    const NAMES: [&[u8; 4]; 12] = [
        b"ftyp", b"styp", b"moov", b"moof", b"mdat", b"sidx", b"ssix", b"emsg", b"prft", b"free",
        b"skip", b"uuid",
    ];
    const WEBM: [[u8; 4]; 2] = [[0x1a, 0x45, 0xdf, 0xa3], [0x1f, 0x43, 0xb6, 0x75]];
    let invalid = "This is not a media segment.";
    let (size, name) = header.split_first_chunk::<4>().ok_or(invalid)?;
    let (name, long) = name.split_first_chunk::<4>().ok_or(invalid)?;
    if first && WEBM.contains(size) {
        return Ok(None);
    }
    if first && !NAMES.contains(&name) {
        return Err(invalid);
    }
    let size = match u32::from_be_bytes(*size) {
        0 => return Ok(None),
        1 => u64::from_be_bytes(long.try_into().map_err(|_| invalid)?),
        size => u64::from(size),
    };
    let least = header.len() as u64;
    (size >= least).then_some(Some(size)).ok_or(invalid)
}

/// Bounded state for one response, including leading metadata.
#[derive(Default)]
pub struct Chunks {
    boxes: usize,
    chunks: usize,
    pending: usize,
    movie: bool,
}

impl Chunks {
    /// Supply exactly one 8 or 16 byte header at the declared box boundary.
    /// Returns the full box size. An open-ended size cannot delimit a chunk.
    pub fn header(&mut self, data: &[u8]) -> Result<u32> {
        let invalid = "Invalid streaming MP4 box.";
        let (size, name) = data.split_at_checked(4).ok_or(invalid)?;
        let size = u32::from_be_bytes(size.try_into().map_err(|_| invalid)?);
        let size = match (size, name.len()) {
            (1, 12) => u32::try_from(u64::from_be_bytes(
                name[4..].try_into().map_err(|_| invalid)?,
            ))
            .map_err(|_| invalid)?,
            (_, 4) => size,
            _ => return Err(invalid),
        };
        if (size as usize) < data.len() || self.boxes >= 4096 {
            return Err(invalid);
        }
        let pending = self.pending.checked_add(size as usize).ok_or(invalid)?;
        if pending > 16 * 1024 * 1024 {
            return Err("Streaming MP4 chunk too large.");
        }
        self.boxes += 1;
        self.pending = pending;
        match &name[..4] {
            b"moof" if !self.movie && size as usize > data.len() => self.movie = true,
            b"mdat" if self.movie && size as usize > data.len() => {
                self.movie = false;
                self.pending = 0;
                self.chunks += 1;
            }
            b"styp" | b"sidx" | b"emsg" | b"prft" | b"free" => (),
            _ => return Err("Expected one moof and mdat per streaming fragment."),
        }
        Ok(size)
    }

    /// The caller must receive the complete declared payload before appending.
    pub fn boundary(&self) -> bool {
        self.chunks > 0 && self.pending == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_complete_pair_delimits_media() {
        let mut reader = Chunks::default();
        assert!(!reader.boundary());
        assert_eq!(reader.header(b"\0\0\0\x10styp"), Ok(16));
        for _ in 0..2 {
            assert_eq!(reader.header(b"\0\0\0\x20moof"), Ok(32));
            assert!(!reader.boundary());
            assert_eq!(
                reader.header(b"\0\0\0\x01mdat\0\0\0\0\0\0\x01\x40"),
                Ok(320)
            );
            assert!(reader.boundary());
        }
    }

    #[test]
    fn a_page_is_not_a_box() {
        for data in [
            &b"<!doctype html>"[..8],
            b"<html><h",
            b"{\"error\"",
            b"#EXTM3U\n",
            b"\0",
        ] {
            assert!(size(data, true).is_err());
        }
        assert_eq!(size(b"\0\0\0\x10styp", true), Ok(Some(16)));
        assert_eq!(size(b"\0\0\0\x10abcd", false), Ok(Some(16)));
        assert_eq!(size(b"\0\0\0\0mdat", false), Ok(None));
        assert_eq!(size(b"\x1a\x45\xdf\xa3\0\0\0\0", true), Ok(None));
        let long = b"\0\0\0\x01mdat\0\0\0\x01\0\0\0\0";
        assert_eq!(size(long, false), Ok(Some(1 << 32)));
        for data in [
            &b"\0\0\0\x07mdat"[..],
            b"\0\0\0\x01mdat",
            b"\0\0\0\x01mdat\0\0\0\0\0\0\0\x0f",
        ] {
            assert!(size(data, false).is_err());
        }
    }

    #[test]
    fn rejects_bad_sizes_order_and_excess_metadata() {
        for data in [
            b"\0\0\0\x07moof",
            b"\0\0\0\0styp",
            b"\0\0\0\x20mdat",
            b"\0\0\0\x01moof",
            b"\x01\0\0\x01moof",
        ] {
            assert!(Chunks::default().header(data).is_err());
        }
        let mut reader = Chunks::default();
        reader.header(b"\0\0\0\x20moof").unwrap();
        assert!(reader.header(b"\0\0\0\x20moof").is_err());
        assert!(reader.header(b"\x01\0\0\0mdat").is_err());
        let mut reader = Chunks::default();
        for _ in 0..4096 {
            reader.header(b"\0\0\0\x08free").unwrap();
        }
        assert!(reader.header(b"\0\0\0\x08free").is_err());
    }
}
