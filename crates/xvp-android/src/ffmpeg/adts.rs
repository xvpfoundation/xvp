//! AAC with a header in front of every frame, as broadcasts have it. Decoders of a device
//! want to have the frames without it, and the configuration before the first one.

/// What the header of a frame says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// The configuration, in the form of MPEG-4.
    pub config: [u8; 2],
    /// Where the frame begins behind it, and where it ends.
    start: usize,
    end: usize,
}

impl Head {
    /// Read the header. None if there is none, or if it is for more than one frame.
    pub fn read(packet: &[u8]) -> Option<Self> {
        let &[0xff, second, third, fourth, fifth, sixth, seventh, ..] = packet else {
            return None;
        };
        if second & 0xf6 != 0xf0 || seventh & 3 != 0 {
            return None;
        }
        // Without a checksum, it is two bytes shorter.
        let start = if second & 1 == 1 { 7 } else { 9 };
        let [fourth, fifth, sixth] = [fourth, fifth, sixth].map(usize::from);
        let end = (fourth & 3) << 11 | fifth << 3 | sixth >> 5;
        let (profile, rate) = (third >> 6, third >> 2 & 15);
        let channels = (third & 1) << 2 | (fourth >> 6) as u8;
        // The layout can also be in the frames, and only FFmpeg looks there.
        if rate > 12 || channels == 0 || end <= start {
            return None;
        }
        let config = u16::from(profile + 1) << 11 | u16::from(rate) << 7 | u16::from(channels) << 3;
        Some(Self {
            config: config.to_be_bytes(),
            start,
            end,
        })
    }

    /// The frame without its header, as much of it as there is.
    pub fn strip(self, packet: &mut Vec<u8>) {
        packet.truncate(self.end);
        packet.drain(..self.start.min(packet.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two channels of AAC-LC with 44,100 samples a second, and three bytes in a frame.
    const FRAME: [u8; 12] = [0xff, 0xf1, 0x50, 0x80, 1, 0x5f, 0xfc, 1, 2, 3, 9, 9];

    #[test]
    fn a_frame_loses_its_header() {
        let head = Head::read(&FRAME).unwrap();
        assert_eq!(head.config, [0x12, 0x10]);
        let mut packet = FRAME.to_vec();
        head.strip(&mut packet);
        assert_eq!(packet, [1, 2, 3]);
        // The rest did not come.
        let mut packet = FRAME[..8].to_vec();
        head.strip(&mut packet);
        assert_eq!(packet, [1]);
    }

    #[test]
    fn a_header_that_says_something_else_is_none() {
        assert_eq!(Head::read(&FRAME[..6]), None);
        assert_eq!(Head::read(&[0; 12]), None);
        for (at, byte) in [(1, 0xe1), (2, 0x7c), (3, 0), (5, 0), (6, 0xfd)] {
            let mut frame = FRAME;
            frame[at] = byte;
            frame[4] = if at == 5 { 0 } else { frame[4] };
            assert_eq!(Head::read(&frame), None, "{at}");
        }
    }
}
