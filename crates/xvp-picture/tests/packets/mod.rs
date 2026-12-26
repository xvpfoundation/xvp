//! Take a stream without a container apart.

/// The packets of a stream. Each ends after a picture.
pub fn packets(stream: &[u8]) -> Vec<&[u8]> {
    let mut packets = Vec::new();
    let (mut from, mut picture) = (0, false);
    for (at, bytes) in stream.windows(4).enumerate() {
        if bytes[..3] == [0, 0, 1] {
            if picture {
                packets.push(&stream[from..at]);
                from = at;
            }
            picture = bytes[3] == 0xb6;
        }
    }
    packets.push(&stream[from..]);
    packets
}
