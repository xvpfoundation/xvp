//! The packets of a row of JPEG pictures.

/// One for each picture, as programs that read such a row make them.
pub fn pictures(stream: &[u8]) -> Vec<&[u8]> {
    let mut packets = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(place) = stream[at..].iter().position(|byte| *byte == 0xff) {
        at += place;
        match stream.get(at + 1..at + 4) {
            Some([0xd8, ..]) if at > from => {
                packets.push(&stream[from..at]);
                from = at;
                at += 2;
            }
            // Notes can hold a small picture.
            Some(&[0xc0..=0xcf | 0xdb..=0xfe, high, low]) => {
                at += 2 + usize::from(u16::from_be_bytes([high, low]));
            }
            Some([0xff, ..]) => at += 1,
            Some(_) => at += 2,
            None => break,
        }
        at = at.min(stream.len());
    }
    packets.push(&stream[from..]);
    packets
}
