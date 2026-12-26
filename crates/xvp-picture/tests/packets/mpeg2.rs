//! Take an MPEG-1 or MPEG-2 stream without a container apart.

/// The packets of a stream. Each has a picture or one of its two fields, and what comes in
/// front of it.
pub fn packets(stream: &[u8]) -> Vec<&[u8]> {
    let mut packets = Vec::new();
    let (mut from, mut picture) = (0, false);
    for (at, bytes) in stream.windows(4).enumerate() {
        if bytes[..3] != [0, 0, 1] {
            continue;
        }
        match bytes[3] {
            // The next picture begins, or what comes in front of it.
            0x00 | 0xb3 | 0xb8 if picture => {
                packets.push(&stream[from..at]);
                (from, picture) = (at, bytes[3] == 0);
            }
            0x00 => picture = true,
            _ => {}
        }
    }
    packets.push(&stream[from..]);
    packets
}
