//! One stream of a transport stream, packet by packet.
//!
//! The reader goes through the packets to find out where a picture lies, and whoever wants
//! its bytes goes through the same ones again. So this is what both use, or they would not
//! find the same picture.

use crate::file::multiplex::pes::{self, Head, Reading};
use crate::transmux::loose;

/// The length of a packet, without what some files put around it.
pub const PACKET: usize = 188;
/// Its first byte.
pub const SYNC: u8 = 0x47;
/// No header of pictures or sound is longer.
const MAX_HEAD: usize = 9 + 255;

/// The number of the stream that a packet belongs to.
pub fn pid(packet: &[u8; PACKET]) -> u16 {
    u16::from_be_bytes([packet[1] & 31, packet[2]])
}

/// Whether something new begins in a packet.
pub fn begins(packet: &[u8; PACKET]) -> bool {
    packet[1] & 0x40 != 0
}

/// Whether only subscribers can read a packet.
pub fn is_scrambled(packet: &[u8; PACKET]) -> bool {
    packet[3] & 0xc0 != 0
}

/// Whether the receiver found an error in a packet that it could not correct.
pub fn is_broken(packet: &[u8; PACKET]) -> bool {
    packet[1] & 0x80 != 0
}

/// A scrambled packet counts as much as so many clear ones, because some senders scramble only
/// a few.
const WEIGHT: u32 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Nothing counts until the next header.
    #[default]
    Closed,
    /// The same, because only subscribers can read what the last one is for.
    Locked,
    /// A header goes on in the next packet.
    Heading,
    Open,
}

/// What a packet has for its stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Content<'a> {
    /// The header in front of it, if one ends here. It can say that the content is
    /// scrambled. Then nothing else comes until the next one.
    pub head: Option<Head>,
    /// It lies at the end of the packet.
    pub data: &'a [u8],
    /// Whether nothing of the header lies in packets before this one.
    pub whole: bool,
}

/// See the [module](self).
#[derive(Clone, Debug, Default)]
pub struct Strand {
    state: State,
    /// The number of the last packet, which counts to 15, and what was in it.
    last: Option<(u8, Vec<u8>)>,
    /// What came of a header so far.
    head: Vec<u8>,
    torn: bool,
    /// Goes up with a packet that only subscribers can read, and down with every other one.
    locked: u32,
}

impl Strand {
    /// One that begins in the middle of a picture.
    pub fn open() -> Self {
        Self {
            state: State::Open,
            ..Self::default()
        }
    }

    /// Whether only subscribers can read some of the last packets. A single one is damage.
    pub fn is_locked(&self) -> bool {
        self.locked > 3 * WEIGHT
    }

    // There is a limit, so that a stream that becomes clear counts as clear soon.
    fn lock(&mut self) {
        self.locked = (self.locked + WEIGHT).min(8 * WEIGHT);
    }

    /// Whether packets were missing since the last call.
    pub fn torn(&mut self) -> bool {
        std::mem::take(&mut self.torn)
    }

    /// Take in the next packet of the stream. None if it has nothing.
    pub fn push<'a>(&mut self, packet: &'a [u8; PACKET]) -> Option<Content<'a>> {
        if is_broken(packet) {
            return None;
        }
        if is_scrambled(packet) {
            self.lock();
            return None;
        }
        // Packets without content do not count.
        let (data, afresh) = loose(packet).filter(|(data, _)| !data.is_empty())?;
        let count = packet[3] & 15;
        let (last, content) = self.last.get_or_insert_with(|| (count, Vec::new()));
        if *last == count {
            // A sender may repeat each packet once. Some never count at all.
            if !afresh && content == data {
                return None;
            }
        } else if (*last + 1) & 15 != count && !afresh {
            self.torn = true;
            if self.state == State::Heading {
                self.state = State::Closed;
            }
        }
        *last = count;
        content.clear();
        content.extend_from_slice(data);
        if begins(packet) {
            self.head.clear();
            self.state = State::Heading;
        }
        let content = match self.state {
            State::Closed | State::Locked => None,
            State::Open => Some(Content {
                head: None,
                data,
                whole: true,
            }),
            State::Heading => self.header(data),
        };
        if self.state == State::Locked {
            self.lock();
        } else if content.is_some() {
            self.locked = self.locked.saturating_sub(1);
        }
        content
    }

    fn header<'a>(&mut self, data: &'a [u8]) -> Option<Content<'a>> {
        let before = self.head.len();
        let reading = if before == 0 {
            pes::read(data, false)
        } else {
            self.head.extend_from_slice(data);
            pes::read(&self.head, false)
        };
        let known = match reading {
            Reading::Cut if before + data.len() < MAX_HEAD => {
                if before == 0 {
                    self.head.extend_from_slice(data);
                }
                return None;
            }
            Reading::Whole(head) => Some(head),
            _ => None,
        };
        self.head.clear();
        self.state = match known {
            Some(head) if head.scrambled => State::Locked,
            Some(_) => State::Open,
            None => State::Closed,
        };
        let head = known?;
        Some(Content {
            head: Some(head),
            data: data.get(head.size.saturating_sub(before)..)?,
            whole: before == 0,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::file::multiplex::pes::tests::packet as pes;

    /// A packet of a stream with a number and some content. If that is short, the packet
    /// is filled up in front of it.
    pub fn packet(pid: u16, begins: bool, count: u8, data: &[u8]) -> [u8; PACKET] {
        let mut packet = [0xff; PACKET];
        let [high, low] = pid.to_be_bytes();
        packet[..3].copy_from_slice(&[SYNC, high | u8::from(begins) << 6, low]);
        let room = 184 - data.len();
        packet[3] = if room > 0 { 0x30 } else { 0x10 } | count & 15;
        if room > 0 {
            packet[4] = room as u8 - 1;
        }
        if room > 1 {
            packet[5] = 0;
        }
        packet[PACKET - data.len()..].copy_from_slice(data);
        packet
    }

    fn data(strand: &mut Strand, packet: &[u8; PACKET]) -> Option<Vec<u8>> {
        strand.push(packet).map(|content| content.data.to_vec())
    }

    #[test]
    fn a_stream_begins_with_a_header() {
        let mut strand = Strand::default();
        assert_eq!(data(&mut strand, &packet(9, false, 0, b"lost")), None);
        let first = packet(9, true, 1, &pes(0xe0, Some(90_000), None, b"one"));
        let content = strand.push(&first).unwrap();
        assert_eq!((content.data, content.whole), (&b"one"[..], true));
        assert_eq!(content.head.unwrap().stamp.present, Some(90_000));
        assert_eq!(
            data(&mut strand, &packet(9, false, 2, b"two")).unwrap(),
            b"two"
        );
        assert!(!strand.torn());
        // Padding and tables are neither pictures nor sound.
        let padding = packet(9, true, 3, &[0, 0, 1, 0xbe, 0, 4, 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(data(&mut strand, &padding), None);
        assert_eq!(data(&mut strand, &packet(9, false, 4, b"more")), None);
    }

    #[test]
    fn scrambled_content_ends_with_the_next_header() {
        let mut strand = Strand::default();
        let mut secret = pes(0xe0, Some(90_000), None, b"secret");
        secret[6] |= 0x20;
        let secret = packet(9, true, 0, &secret);
        assert!(strand.push(&secret).unwrap().head.unwrap().scrambled);
        assert_eq!(data(&mut strand, &packet(9, false, 1, b"more")), None);
        let clear = packet(9, true, 2, &pes(0xe0, None, None, b"clear"));
        assert_eq!(data(&mut strand, &clear).unwrap(), b"clear");
    }

    #[test]
    fn a_header_can_run_on_into_the_next_packet() {
        let whole = pes(0xc0, Some(1), Some(1), b"sound");
        for cut in 1..whole.len() - 5 {
            let mut strand = Strand::default();
            assert_eq!(data(&mut strand, &packet(9, true, 0, &whole[..cut])), None);
            let rest = packet(9, false, 1, &whole[cut..]);
            let content = strand.push(&rest).unwrap();
            assert_eq!(
                (content.data, content.whole),
                (&b"sound"[..], false),
                "{cut}"
            );
            // The rest of it is lost.
            let mut strand = Strand::default();
            strand.push(&packet(9, true, 0, &whole[..cut]));
            assert_eq!(data(&mut strand, &packet(9, false, 2, &whole[cut..])), None);
            assert!(strand.torn());
        }
    }

    #[test]
    fn a_repeated_packet_counts_once() {
        let mut strand = Strand::open();
        let first = packet(9, false, 15, b"one");
        assert!(strand.push(&first).is_some());
        assert!(strand.push(&first).is_none());
        // The next one follows, although the count starts again.
        assert!(strand.push(&packet(9, false, 0, b"one")).is_some());
        assert!(!strand.torn());
        // A sender that does not count at all.
        assert!(strand.push(&packet(9, false, 0, b"two")).is_some());
        assert!(!strand.torn());
        assert!(strand.push(&packet(9, false, 2, b"three")).is_some());
        assert!(strand.torn() && !strand.torn());
    }

    #[test]
    fn a_sender_can_say_that_it_counts_afresh() {
        let mut strand = Strand::open();
        strand.push(&packet(9, false, 3, b"one"));
        let mut next = packet(9, false, 9, b"two");
        next[5] = 0x80;
        assert_eq!(data(&mut strand, &next).unwrap(), b"two");
        assert!(!strand.torn());
    }

    #[test]
    fn what_nobody_can_read_is_left_out() {
        let mut strand = Strand::open();
        for (at, bit) in [(1, 0x80), (3, 0x80), (3, 0x40)] {
            let mut packet = packet(9, false, 1, b"secret");
            packet[at] |= bit;
            assert_eq!(data(&mut strand, &packet), None);
        }
        // There is nothing but a clock in this one.
        let mut empty = packet(9, false, 1, b"");
        empty[3] = 0x21;
        assert_eq!(data(&mut strand, &empty), None);
    }
}
