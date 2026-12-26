//! How long the tags of such a file are, whichever kind they are.

use super::tail::Ape;
use crate::file::id3::Id3;

/// As much as it takes to know a tag.
pub const HEAD: usize = 32;

/// The length of a tag of the oldest version of ID3.
pub const OLD: usize = 128;

/// Whether a tag of the oldest version of ID3 begins here.
pub fn is_old(data: &[u8]) -> bool {
    data.starts_with(b"TAG")
}

/// How many bytes the tag takes that begins here.
pub fn size(data: &[u8]) -> Option<u64> {
    if is_old(data) {
        return Some(OLD as u64);
    }
    let size = Id3::new(data, 0).map(|tag| tag.end);
    size.or_else(|| Some(Ape::read(data)?.whole()))
}
