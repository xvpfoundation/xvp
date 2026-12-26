//! Makes media out of the bytes that a sender without an end sends.

use crate::playback::{
    Format, Lane, Packet, Piece, index,
    source::Outbox,
    unpack::{Formats, Placement, Trouble, Unpacked, packets, unpack},
};
use std::sync::Arc;
use xvp_core::{
    file::frames::{Passing, Run},
    fragment::Header,
    icy,
    time::{Time, Timescale},
    transmux::{Cut, Cutter, Past},
};

/// What a packet of a transport stream begins with, and its length.
const SYNC: u8 = 0x47;
const PACKET: usize = 188;
/// So many packets show that it is one.
const PROOF: usize = 4;
/// Give up when so many bytes make no sense. A frame of sound is much shorter than a part
/// of a transport stream.
const STRANGE: usize = 64 * 1024;
const STRANGE_STREAM: usize = 4 * 1024 * 1024;
/// Give up after so many parts that nobody here can read, if there was never another one.
const UNREAD: usize = 12;

/// Media that follows each other, in decoding order for each output. Its times are those of
/// the sender.
#[derive(Default)]
pub struct Batch {
    pub packets: [Vec<Packet>; 2],
    /// Whether the times mean something. If not, they begin at zero in every batch.
    pub timed: bool,
}

/// What comes out, in order.
pub enum Item {
    Media(Batch),
    /// The name of what plays from here on. It can be empty.
    Song(String),
}

enum Parser {
    /// Nobody knows yet what this is.
    Unknown(Vec<u8>),
    Frames(Box<Passing>, Option<Arc<Format>>),
    Stream(Box<Stream>),
}

/// See the [module](self).
pub struct Intake {
    parser: Parser,
    icy: Option<icy::Reader>,
}

impl Intake {
    pub fn new() -> Self {
        Self {
            parser: Parser::Unknown(Vec::new()),
            icy: None,
        }
    }

    /// Another connection begins. A station can say how many bytes of sound lie between two
    /// notes about the song. What decodes the media stays the same, if the sender does.
    pub fn connect(&mut self, interval: Option<u32>) {
        let interval = interval.and_then(|interval| usize::try_from(interval).ok());
        self.icy = interval.and_then(icy::Reader::new);
        match &mut self.parser {
            Parser::Unknown(bytes) => bytes.clear(),
            Parser::Frames(frames, _) => frames.cut(),
            Parser::Stream(stream) => drop(stream.cutter.finish()),
        }
    }

    /// Whether these bytes will never make sense. Late, every transport stream has said what
    /// is in it.
    pub fn is_lost(&self, late: bool) -> bool {
        match &self.parser {
            Parser::Unknown(_) => false,
            Parser::Frames(frames, _) => frames.strange() > STRANGE,
            Parser::Stream(stream) => {
                stream.cutter.strange() > STRANGE_STREAM
                    || stream.unread > UNREAD
                    || late && !stream.has_parts
            }
        }
    }

    /// Take in the next bytes.
    pub fn push(&mut self, mut bytes: &[u8], out: &mut Outbox) -> Vec<Item> {
        let mut items = Vec::new();
        while !bytes.is_empty() {
            let Some(icy) = &mut self.icy else {
                self.parse(bytes);
                break;
            };
            let (sound, rest) = bytes.split_at(icy.audio(bytes.len()));
            let (note, rest) = rest.split_at(icy.needed().min(rest.len()));
            if !note.is_empty() {
                icy.accept(note);
            }
            let title = icy.take_title();
            bytes = rest;
            self.parse(sound);
            if let Some(title) = title {
                self.take(&mut items, out);
                items.push(Item::Song(title));
            }
        }
        self.take(&mut items, out);
        items
    }

    /// The sender has said everything. This is the rest.
    pub fn finish(&mut self, out: &mut Outbox) -> Vec<Item> {
        let mut items = Vec::new();
        if let Parser::Stream(stream) = &mut self.parser
            && let Some(cut) = stream.cutter.finish()
        {
            items.extend(stream.read(cut, out).into_iter().map(Item::Media));
        }
        items
    }

    fn parse(&mut self, bytes: &[u8]) {
        match &mut self.parser {
            Parser::Unknown(first) => {
                first.extend_from_slice(bytes);
                if first.len() <= PROOF * PACKET {
                    return;
                }
                let first = std::mem::take(first);
                let leads = |from: usize| (0..PROOF).all(|at| first[from + at * PACKET] == SYNC);
                self.parser = if (0..PACKET).any(leads) {
                    Parser::Stream(Box::default())
                } else {
                    Parser::Frames(Box::default(), None)
                };
                self.parse(&first);
            }
            Parser::Frames(frames, _) => frames.push(bytes),
            Parser::Stream(stream) => stream.cutter.push(bytes),
        }
    }

    /// Take out what is complete.
    fn take(&mut self, items: &mut Vec<Item>, out: &mut Outbox) {
        match &mut self.parser {
            Parser::Unknown(_) => (),
            Parser::Frames(frames, format) => {
                while let Some(mut run) = frames.take() {
                    if let Some(track) = run.track.take() {
                        *format = Some(out.format(track));
                    }
                    let batch = format.as_ref().and_then(|format| sound(run, format));
                    items.extend(batch.map(Item::Media));
                }
            }
            Parser::Stream(stream) => {
                while let Some(cut) = stream.cutter.take() {
                    items.extend(stream.read(cut, out).into_iter().map(Item::Media));
                }
            }
        }
    }
}

/// Packets out of frames that follow each other.
fn sound(run: Run, format: &Arc<Format>) -> Option<Batch> {
    let rate = Timescale::new(run.rate)?;
    let whole = Arc::new(run.bytes);
    let mut samples = 0_u64;
    let units = run.units.iter();
    let packets = units.map(|unit| {
        let at = rate.time(samples);
        samples += u64::from(unit.samples);
        Packet {
            format: Arc::clone(format),
            data: Piece {
                whole: Arc::clone(&whole),
                offset: unit.offset,
                size: unit.size,
            },
            decode: at,
            present: at,
            duration: rate.time(samples) - at,
            key: true,
            shown: true,
            fresh: false,
            at_once: false,
        }
    });
    Some(Batch {
        packets: [Vec::new(), packets.collect()],
        ..Batch::default()
    })
}

/// Reads a transport stream part by part.
#[derive(Default)]
struct Stream {
    cutter: Cutter,
    past: Past,
    formats: Formats,
    has_parts: bool,
    /// How many parts nobody could read before the first one.
    unread: usize,
    read: bool,
}

impl Stream {
    fn read(&mut self, cut: Cut, out: &mut Outbox) -> Option<Batch> {
        self.has_parts = true;
        if cut.apart {
            self.past = self.past.apart();
        }
        let unpacked = match unpack(cut.bytes, None, &self.past) {
            Ok(unpacked) => unpacked,
            Err(trouble) => {
                // The first pictures wait for their headers.
                self.unread += usize::from(!self.read && !matches!(trouble, Trouble::Headless(_)));
                self.past = self.past.apart();
                return None;
            }
        };
        let Unpacked {
            bytes, more, past, ..
        } = unpacked;
        self.past = past.unwrap_or_default();
        let mut batch = Batch {
            timed: true,
            ..Batch::default()
        };
        for bytes in std::iter::once(bytes).chain(more) {
            let Some(header) = Header::read(&bytes) else {
                continue;
            };
            let Some(samples) = header.samples(&bytes) else {
                continue;
            };
            let setup = self.formats.setup(header, out);
            let media = Arc::new(bytes);
            for lane in Lane::ALL {
                let place = Placement {
                    quality: 0,
                    recording: 0,
                    shift: Time::ZERO,
                    from: -Time::MAX,
                    last: false,
                };
                let mut packets = packets(lane, &setup, &media, &samples, place, &mut None);
                packets.iter_mut().for_each(|packet| packet.fresh = false);
                batch.packets[index(lane)].append(&mut packets);
            }
        }
        self.read = true;
        Some(batch)
    }
}
