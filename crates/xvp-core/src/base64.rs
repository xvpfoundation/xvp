//! Bytes as text, the way manifests, comments and addresses carry them.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The text for some bytes.
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let word = group
            .iter()
            .fold(0_u32, |word, byte| word << 8 | u32::from(*byte))
            << (8 * (3 - group.len()));
        for index in 0..4 {
            out.push(if index <= group.len() {
                char::from(ALPHABET[(word >> (18 - 6 * index) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

/// The bytes that a text stands for. None if anything in it does not belong there. Long
/// ones are often broken into lines.
pub(crate) fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let letters = text.iter().copied().filter(|b| !b.is_ascii_whitespace());
    let letters: Vec<_> = letters.collect();
    let text = letters.strip_suffix(b"=").unwrap_or(&letters);
    let text = text.strip_suffix(b"=").unwrap_or(text);
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for four in text.chunks(4) {
        let mut bits = 0_u32;
        for &letter in four {
            let value = match letter {
                b'A'..=b'Z' => letter - b'A',
                b'a'..=b'z' => letter - b'a' + 26,
                b'0'..=b'9' => letter - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            bits = bits << 6 | u32::from(value);
        }
        // Four letters are three bytes, three are two, and two are one.
        let missing = 4 - four.len();
        let [_, all @ ..] = (bits << (6 * missing)).to_be_bytes();
        bytes.extend(all.get(..3 - missing).filter(|_| missing < 3)?);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_the_bytes_that_it_stands_for() {
        for (text, bytes) in [
            (&b""[..], &b""[..]),
            (b"TQ==", b"M"),
            (b"TWE=", b"Ma"),
            (b"TWFu", b"Man"),
            (b"TWFuTQ", b"ManM"),
            (b" +/+/\r\n", b"\xfb\xff\xbf"),
            (b"TW\n  Fu\tTQ= =", b"ManM"),
        ] {
            assert_eq!(decode(text).as_deref(), Some(bytes));
        }
        for text in [&b"TWFuT"[..], b"T-Fu", b"TW=u", b"TWF\0"] {
            assert_eq!(decode(text), None);
        }
        let all: Vec<u8> = (0..=255).collect();
        for size in 0..all.len() {
            assert_eq!(
                decode(encode(&all[..size]).as_bytes()).unwrap(),
                all[..size]
            );
        }
    }
}
