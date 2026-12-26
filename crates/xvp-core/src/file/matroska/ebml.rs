//! The binary format under Matroska, [RFC 8794](https://www.rfc-editor.org/rfc/rfc8794).
//!
//! A file is a tree of elements. Each has an identifier, a size and a body, and
//! both numbers state their own length in their first bits.

/// What precedes the body of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// The identifier with its length marker, as every table of them lists it.
    pub id: u32,
    /// The length of the head itself.
    pub length: usize,
    /// The length of the body. A live recording cannot know it.
    pub size: Option<u64>,
}

/// The longest head: four bytes of identifier and eight of size.
pub const HEAD: usize = 12;

/// A number that states its own length in its first bits. Returns that length and
/// the number without its marker, or nothing where all its bits are set.
pub fn number(data: &[u8]) -> Option<(usize, Option<u64>)> {
    let length = data.first()?.leading_zeros() as usize + 1;
    if length > 8 {
        return None;
    }
    let value = uint(data.get(..length)?);
    let most = (1_u64 << (7 * length)) - 1;
    let value = value & most;
    Some((length, (value < most).then_some(value)))
}

/// Read the head of the element in front. None if there cannot be one.
pub fn head(data: &[u8]) -> Option<Head> {
    let width = data.first()?.leading_zeros() as usize + 1;
    if width > 4 {
        return None;
    }
    let id = uint(data.get(..width)?) as u32;
    let (length, size) = number(data.get(width..)?)?;
    Some(Head {
        id,
        length: width + length,
        size,
    })
}

/// Walk the elements of a body. It stops at the first one that is not whole.
pub struct Elements<'a>(pub &'a [u8]);

impl<'a> Iterator for Elements<'a> {
    type Item = (u32, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let head = head(self.0)?;
        let rest = &self.0[head.length..];
        let size = usize::try_from(head.size?).ok()?;
        let (body, rest) = rest.split_at_checked(size)?;
        self.0 = rest;
        Some((head.id, body))
    }
}

/// The body of an unsigned number. Nothing at all means zero.
pub fn uint(body: &[u8]) -> u64 {
    let last = &body[body.len().saturating_sub(8)..];
    last.iter().fold(0, |sum, &byte| sum << 8 | u64::from(byte))
}

/// The body of a floating-point number.
pub fn float(body: &[u8]) -> f64 {
    if let Ok(bytes) = body.try_into() {
        return f64::from_be_bytes(bytes);
    }
    body.try_into()
        .map_or(0., |bytes| f64::from(f32::from_be_bytes(bytes)))
}

/// The body of a text. Zeros can fill it up.
pub fn text(body: &[u8]) -> String {
    let text = body.split(|&byte| byte == 0).next().unwrap_or_default();
    String::from_utf8_lossy(&text[..text.len().min(4096)]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_state_their_length() {
        assert_eq!(number(&[0x81]), Some((1, Some(1))));
        assert_eq!(number(&[0x40, 0x7f]), Some((2, Some(127))));
        assert_eq!(number(&[0x10, 0, 1, 0]), Some((4, Some(256))));
        assert_eq!(number(&[1, 0, 0, 0, 0, 0, 1, 0]), Some((8, Some(256))));
        // Every bit set: nobody knows.
        assert_eq!(number(&[0xff]), Some((1, None)));
        assert_eq!(
            number(&[1, 255, 255, 255, 255, 255, 255, 255]),
            Some((8, None))
        );
        assert_eq!(number(&[0x40]), None);
        assert_eq!(number(&[0]), None);
        assert_eq!(number(&[]), None);
    }

    #[test]
    fn heads_keep_the_marker_of_the_identifier() {
        let head = head(&[0x1a, 0x45, 0xdf, 0xa3, 0x84]);
        let expected = Head {
            id: 0x1a45_dfa3,
            length: 5,
            size: Some(4),
        };
        assert_eq!(head, Some(expected));
        assert_eq!(super::head(&[0x08, 0, 0, 0, 0, 0x81]), None);
    }

    #[test]
    fn a_walk_stops_at_damage() {
        let body = [0xd7, 0x81, 5, 0x86, 0x82, b'h', b'i', 0xae, 0x90, 1];
        let found: Vec<_> = Elements(&body).collect();
        assert_eq!(found, [(0xd7, &[5][..]), (0x86, b"hi")]);
    }

    #[test]
    fn bodies_can_be_shorter_than_their_type() {
        assert_eq!(uint(&[]), 0);
        assert_eq!(uint(&[1, 0]), 256);
        assert_eq!(float(&[]), 0.);
        assert_eq!(float(&1.5_f32.to_be_bytes()), 1.5);
        assert_eq!(float(&2.5_f64.to_be_bytes()), 2.5);
        assert_eq!(text(b"name\0\0"), "name");
    }
}
