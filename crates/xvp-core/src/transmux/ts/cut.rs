//! Cuts a transport stream that never ends into parts that can be converted, as somebody
//! does who makes a playlist out of a broadcast.
//!
//! A part ends where a packet of its leading track begins: the pictures, or the sound if
//! there are none. Nothing here changes a time. A clock that wraps around goes on as if it
//! had not. Where it jumps, or bytes are missing, the next part is [`Cut::apart`].

use super::{Accepts, NULL, PACKET, Streams, Table, loose, pid, streams, timestamp};

/// How long a part is, in ticks. It can be longer if the packets are.
const LENGTH: u64 = 90_000 * 2 / 5;
/// The same for somebody who waits for the first one.
const SHORT: u64 = 90_000 / 10;
/// A clock that goes on by more than this between two packets has jumped, and so has one
/// that goes back by more than the other.
const JUMP: u64 = 90_000;
const BACK: u64 = 45_000;
const WRAP: u64 = 1 << 33;
/// So many packets in a row show where they begin.
const PROOF: usize = 4;
/// The longest part. Nothing that makes sense is as long.
const MOST: usize = 16 * 1024 * 1024;

/// One part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// Whole packets.
    pub bytes: Vec<u8>,
    /// Whether it does not go on where the one before it ended.
    pub apart: bool,
}

/// What a packet is to the part that it comes after.
enum Place {
    Inside,
    /// Another part begins with it, and with this time if it has one.
    Next {
        began: Option<u64>,
        apart: bool,
    },
}

/// Cuts a transport stream that never ends into parts of a moment, each of which can be
/// converted. It takes the bytes as they come.
pub struct Cutter {
    length: u64,
    bytes: Vec<u8>,
    /// How much of it was looked at.
    seen: usize,
    /// Whether the next bytes are known to be a packet.
    found: bool,
    programs: Table,
    maps: Table,
    program: u16,
    map: u16,
    streams: Option<Streams>,
    /// When this part began, and the last packet of the leading track.
    began: Option<u64>,
    last: Option<u64>,
    apart: bool,
    strange: usize,
}

impl Default for Cutter {
    fn default() -> Self {
        Self {
            length: LENGTH,
            bytes: Vec::new(),
            seen: 0,
            found: false,
            programs: Table::new(0),
            maps: Table::new(2),
            program: 0,
            map: NULL,
            streams: None,
            began: None,
            last: None,
            apart: true,
            strange: 0,
        }
    }
}

impl Cutter {
    /// Cuts shorter parts, which take more work and come sooner.
    pub fn short() -> Self {
        Self {
            length: SHORT,
            ..Self::default()
        }
    }

    /// Take in the next bytes.
    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        self.strange += bytes.len();
    }

    /// How many bytes came since the last part.
    pub fn strange(&self) -> usize {
        self.strange
    }

    /// The next part that is complete. Ask again until there is none.
    pub fn take(&mut self) -> Option<Cut> {
        loop {
            if !self.found && !self.find() {
                return None;
            }
            let packet = *self.bytes.get(self.seen..)?.first_chunk::<PACKET>()?;
            if packet[0] != 0x47 {
                let cut = self.cut();
                if cut.is_none() {
                    self.bytes.drain(..self.seen);
                    self.seen = 0;
                }
                (self.found, self.apart) = (false, true);
                if cut.is_some() {
                    return cut;
                }
                continue;
            }
            let mut cut = None;
            if let Place::Next { began, apart } = self.look(&packet) {
                cut = self.cut();
                self.began = began;
                self.apart |= apart;
            } else if self.bytes.len() > MOST {
                cut = self.cut();
                self.apart = true;
            }
            self.seen += PACKET;
            if cut.is_some() {
                return cut;
            }
        }
    }

    /// Nothing follows. This is what is left.
    pub fn finish(&mut self) -> Option<Cut> {
        let cut = self.cut();
        self.bytes.clear();
        (self.seen, self.found, self.apart) = (0, false, true);
        self.last = None;
        cut
    }

    /// End the part before the packet that comes next, if there is something in it.
    fn cut(&mut self) -> Option<Cut> {
        self.began.take()?;
        let rest = self.bytes.split_off(self.seen);
        let bytes = std::mem::replace(&mut self.bytes, rest);
        (self.seen, self.strange) = (0, self.bytes.len());
        let apart = std::mem::take(&mut self.apart);
        Some(Cut { bytes, apart })
    }

    /// Look for the next place where packets follow each other, and drop what is before it.
    fn find(&mut self) -> bool {
        let proof = |data: &[u8]| (0..PROOF).all(|at| data[at * PACKET] == 0x47);
        let needed = (PROOF - 1) * PACKET + 1;
        let at = self.bytes.windows(needed).position(proof);
        let end = self.bytes.len().saturating_sub(needed - 1);
        self.bytes.drain(..at.unwrap_or(end));
        self.found = at.is_some();
        self.found
    }

    /// Take in what the next packet says.
    fn look(&mut self, packet: &[u8; PACKET]) -> Place {
        let start = packet[1] & 0x40 != 0;
        let id = u16::from_be_bytes([packet[1] & 31, packet[2]]);
        if packet[1] & 0x80 != 0 || packet[3] & 0xc0 != 0 {
            return Place::Inside;
        }
        let Some((bytes, _)) = loose(packet).filter(|(bytes, _)| !bytes.is_empty()) else {
            return Place::Inside;
        };
        if id == 0 {
            for table in self.programs.push(bytes, start) {
                // Number zero names the table of the network.
                let mut all = table[8..].as_chunks::<4>().0.iter();
                if let Some(&[hi, lo, ph, pl]) = all.find(|p| p[..2] != [0, 0]) {
                    self.program = u16::from_be_bytes([hi, lo]);
                    self.map = pid(ph | 0xe0, pl).unwrap_or(NULL);
                }
            }
            return Place::Inside;
        }
        if id == self.map {
            let before = self.streams;
            for table in self.maps.push(bytes, start) {
                if table[3..5] == self.program.to_be_bytes() {
                    self.streams = streams::<true>(&table, self.program, id, true, Accepts::ALL);
                }
            }
            if self.streams == before {
                return Place::Inside;
            }
            return Place::Next {
                began: None,
                apart: false,
            };
        }
        let leads = self.leading() == Some(id) && start;
        let Some(time) = time(bytes).filter(|_| leads) else {
            return Place::Inside;
        };
        let since = |before: u64| time.wrapping_sub(before) % WRAP;
        let last = self.last.replace(time).map(since);
        let apart = last.is_some_and(|since| since > JUMP && since < WRAP - BACK);
        let length = self.began.map(since);
        let is_long = length.is_some_and(|length| (self.length..WRAP / 2).contains(&length));
        if apart || is_long {
            return Place::Next {
                began: Some(time),
                apart,
            };
        }
        self.began.get_or_insert(time);
        Place::Inside
    }

    fn leading(&self) -> Option<u16> {
        let streams = self.streams?;
        streams.video.or(streams.audio)
    }
}

/// When a packet of pictures or sound is decoded, if one begins here and says so.
fn time(bytes: &[u8]) -> Option<u64> {
    let &[0, 0, 1, _, _, _, flags, mode, _, ref header @ ..] = bytes else {
        return None;
    };
    match (flags & 0xc0, mode & 0xc0) {
        (0x80, 0x80) => timestamp(header, None),
        (0x80, 0xc0) => timestamp(header.get(5..)?, None),
        _ => None,
    }
}
