//! Find ID3 tags, and the time that a segment of plain sound states in one.

/// The name of the frame that holds the time. RFC 8216, section 3.4.
const OWNER: &[u8] = b"com.apple.streaming.transportStreamTimestamp\0";

/// How many bytes the tag takes that starts here.
pub(crate) fn size(data: &[u8]) -> Option<usize> {
    let &[b'I', b'D', b'3', 2..=4, _, flags, a, b, c, d] = data.first_chunk::<10>()? else {
        return None;
    };
    if [a, b, c, d].iter().any(|byte| byte & 0x80 != 0) {
        return None;
    }
    let size = [a, b, c, d]
        .iter()
        .fold(0, |sum, &byte| sum << 7 | usize::from(byte));
    // The newest version can repeat its header at the end.
    let footer = if flags & 0x10 == 0 { 0 } else { 10 };
    Some(10 + size + footer)
}

/// The time in a tag, in ticks of a transport stream.
pub(super) fn time(tag: &[u8]) -> Option<u64> {
    // The name is long enough to find it without the frames before it.
    let at = tag.windows(OWNER.len()).position(|name| name == OWNER)?;
    let stated = &tag[at + OWNER.len()..];
    // A tag can keep a zero behind each 255, so that nobody takes it for sound.
    let kept = tag.get(5)? & 0x80 != 0;
    let mut bytes = Vec::new();
    for (at, &byte) in stated.iter().take(16).enumerate() {
        if !(kept && byte == 0 && at > 0 && stated[at - 1] == 255) {
            bytes.push(byte);
        }
    }
    let ticks = u64::from_be_bytes(*bytes.first_chunk()?);
    Some(ticks & ((1 << 33) - 1))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A tag with a time, as recorders put it in front of a segment.
    pub fn tag(ticks: u64) -> Vec<u8> {
        let body = [OWNER, &ticks.to_be_bytes()].concat();
        let mut tag = b"ID3\x04\0\0\0\0\0\0PRIV\0\0\0\0\0\0".to_vec();
        tag[9] = body.len() as u8 + 10;
        tag[17] = body.len() as u8;
        tag.extend(body);
        tag
    }

    #[test]
    fn reads_the_time_of_a_tag() {
        let plain = tag(0x1_ffff_0012);
        assert_eq!(plain.len(), 73);
        assert_eq!(
            (size(&plain), time(&plain)),
            (Some(73), Some(0x1_ffff_0012))
        );
        // The upper bits say nothing.
        assert_eq!(time(&tag(0xffff_fffe_0000_0001)), Some(1));
        let mut kept = tag(0);
        kept[5] = 0x80;
        let end = kept.len() - 4;
        kept.splice(end.., [255, 0, 255, 0, 0, 7]);
        assert_eq!(time(&kept), Some(0xffff_0007));
    }

    #[test]
    fn a_damaged_tag_has_no_time_and_no_size() {
        let plain = tag(7);
        for end in 0..plain.len() {
            assert_eq!(time(&plain[..end]), None);
        }
        for (at, byte) in [(0, b'J'), (3, 1), (3, 9), (6, 0x80), (9, 0xff)] {
            let mut bad = plain.clone();
            bad[at] = byte;
            assert_eq!(size(&bad), None);
        }
        assert_eq!(size(&plain[..9]), None);
        let mut large = plain;
        large[5] = 0x10;
        large[6..10].fill(0x7f);
        assert_eq!(size(&large), Some((1 << 28) - 1 + 20));
    }
}
