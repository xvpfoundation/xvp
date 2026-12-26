//! MPEG transport stream, ISO/IEC 13818-1: what broadcasts send, and what cameras and discs
//! store.
//!
//! The file is a row of packets of 188 bytes, and each belongs to one stream. Tables among
//! them say which streams there are. Cameras and discs put four bytes in front of every
//! packet, in files that end with `.m2ts` or `.mts`, and some receivers leave 16 bytes
//! behind each that correct errors.
//!
//! A picture is scattered over hundreds of packets, with the sound in between. So its sample
//! is the whole stretch of the file from its first packet to its last one, and
//! [`Packing::Transport`](super::Packing::Transport) takes the picture out of that.

mod packet;
mod tables;
#[cfg(test)]
pub mod tests;

use super::Kind;
use super::multiplex::{Found, Piece, Stream};
use super::window::{Need, Window};
use crate::transmux::loose;
pub use packet::PACKET;
use packet::{SYNC, Strand, begins, is_broken, is_scrambled, pid};
use tables::{Entry, Program, Tables};

/// The distance from one packet to the next: alone, with a time in front, and with bytes
/// that correct errors behind.
const STEPS: [usize; 3] = [PACKET, 192, 204];
/// So many packets at the right distance are no accident.
const ENOUGH: usize = 8;
/// The same behind damage, when the distance is known.
const AGAIN: usize = 5;
/// The longest piece of something else at the start of a file.
const MAX_GARBAGE: usize = 64 * 1024;
/// How much to look through at once behind damage.
const SEARCH: usize = 16 * 1024;
/// Packets that only fill up the rate.
const NULL: u16 = 0x1fff;

/// Where the packets are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    at: usize,
    step: usize,
}

/// Find the packets at the start of a file, of which these are the first bytes. `whole` if
/// there are no others.
fn grid(bytes: &[u8], whole: bool) -> Option<Grid> {
    (0..bytes.len().min(MAX_GARBAGE)).find_map(|at| {
        // Most bytes are no start, so this has to be quick.
        bytes.get(at).filter(|&&byte| byte == SYNC)?;
        let step = STEPS.into_iter().find(|&step| {
            let count = row(bytes, at, step, ENOUGH);
            count >= ENOUGH || (whole && count >= 3 && at + count * step + PACKET > bytes.len())
        })?;
        Some(Grid { at, step })
    })
}

/// How many packets in a row begin at a distance, from a place on.
fn row(bytes: &[u8], at: usize, step: usize, most: usize) -> usize {
    let starts = bytes.get(at..).unwrap_or_default().iter().step_by(step);
    starts.take(most).take_while(|&&byte| byte == SYNC).count()
}

/// Goes through the packets of a file.
#[derive(Clone, Debug)]
pub struct Walk {
    step: usize,
    /// Where the next packet begins.
    at: u64,
    /// Whether that is only a guess.
    lost: bool,
    /// See [`hole`](Self::hole).
    hole: Option<u64>,
    /// Counts the times that the packets were out of step.
    run: u32,
    tables: Tables,
    /// By number, whether there was a packet with it. Nobody needs that once there is a program.
    seen: Vec<bool>,
    /// How somebody asked for the program last, if nothing new came since then.
    asked: Option<bool>,
    program: Option<u16>,
    entries: Vec<Entry>,
    /// The ones that carry the entries, by the number of their packets, and which entry the
    /// last header of each was for.
    strands: Vec<(u16, Strand, Option<usize>)>,
}

impl Walk {
    /// Start with the first bytes of a file. None if it is no transport stream.
    pub fn new(bytes: &[u8], size: u64) -> Option<Self> {
        let Grid { at, step } = grid(bytes, bytes.len() as u64 == size)?;
        Some(Self {
            step,
            at: at as u64,
            lost: false,
            hole: None,
            run: 0,
            tables: Tables::new(),
            seen: Vec::new(),
            asked: None,
            program: None,
            entries: Vec::new(),
            strands: Vec::new(),
        })
    }

    /// The distance from one packet to the next.
    pub fn step(&self) -> usize {
        self.step
    }

    /// How far it got in the file.
    pub fn at(&self) -> u64 {
        self.at
    }

    /// Where a hole in the file begins, if it is in one. There are packets everywhere else.
    pub fn hole(&self) -> Option<u64> {
        self.hole
    }

    /// The streams of the program, once that is known. They keep their numbers.
    pub fn streams(&self) -> impl Iterator<Item = &Stream> {
        self.entries.iter().map(|entry| &entry.stream)
    }

    /// Whether some of the program is only for subscribers here. A receiver can take a moment
    /// to open what it records, so only the last packets count.
    pub fn is_scrambled(&self) -> bool {
        let mut strands = self.strands.iter();
        strands.any(|(_, strand, _)| strand.is_locked())
    }

    /// Go on at another place in the file.
    pub fn jump(&mut self, at: u64) {
        (self.at, self.lost, self.hole) = (at, true, None);
        self.run += 1;
        for (_, strand, entry) in &mut self.strands {
            (*strand, *entry) = (Strand::default(), None);
        }
    }

    /// Look at the next packet.
    pub fn next<'a>(&mut self, window: &'a Window) -> Result<Found<'a>, Need> {
        let bytes = window.view(self.at, PACKET)?;
        let Some(packet) = bytes.first_chunk::<PACKET>() else {
            return Ok(Found::End);
        };
        if self.lost || packet[0] != SYNC {
            return self.search(window);
        }
        let at = self.at;
        self.at += self.step as u64;
        Ok(self.packet(packet, at).map_or(Found::Nothing, Found::Piece))
    }

    // Get back in step.
    fn search<'a>(&mut self, window: &'a Window) -> Result<Found<'a>, Need> {
        let reach = SEARCH + AGAIN * self.step;
        let bytes = window.view(self.at, reach)?;
        let last = bytes.len() < reach;
        let start = (0..bytes.len().min(SEARCH)).find(|&at| {
            let count = row(bytes, at, self.step, AGAIN);
            let rest = bytes.len() - at;
            // Close to the end of the file there are fewer.
            count >= AGAIN || (last && count > 0 && count * self.step + PACKET > rest)
        });
        if !std::mem::replace(&mut self.lost, start.is_none()) {
            self.run += 1;
        }
        let hole = self.hole.unwrap_or(self.at);
        self.hole = start.is_none().then_some(hole);
        self.at += start.unwrap_or(SEARCH) as u64;
        Ok(if start.is_none() && last {
            Found::End
        } else {
            Found::Nothing
        })
    }

    fn packet<'a>(&mut self, packet: &'a [u8; PACKET], at: u64) -> Option<Piece<'a>> {
        let pid = pid(packet);
        if pid == NULL {
            return None;
        }
        if self.program.is_none() {
            self.seen.resize(1 << 13, false);
            let seen = self.seen.get_mut(usize::from(pid));
            if seen.is_some_and(|seen| !std::mem::replace(seen, true)) {
                self.asked = None;
            }
        }
        if self.tables.has(pid) {
            self.table(packet, pid);
            return None;
        }
        let strand = self.strands.iter_mut().find(|(known, ..)| *known == pid)?;
        let (_, strand, open) = strand;
        let content = strand.push(packet)?;
        if let Some(head) = content.head {
            if head.scrambled {
                return None;
            }
            let mut entries = self.entries.iter();
            *open = entries.position(|entry| {
                let other = entry
                    .part
                    .is_none_or(|part| part == (head.part == Some(CORE)));
                entry.pid == pid && other
            });
        }
        let stream = (*open)?;
        Some(Piece {
            stream,
            at: at + (PACKET - content.data.len()) as u64,
            data: content.data,
            stamp: content.head.map(|head| head.stamp),
            rest: content.head.and_then(|head| head.rest),
            packet: content.whole.then_some(at),
            run: Some(self.run),
            torn: strand.torn(),
        })
    }

    fn table(&mut self, packet: &[u8; PACKET], pid: u16) {
        if is_broken(packet) || is_scrambled(packet) {
            return;
        }
        let Some((data, _)) = loose(packet) else {
            return;
        };
        if self.tables.push(pid, data, begins(packet)) {
            self.asked = None;
            if self.program.is_some() {
                self.renew();
            }
        }
    }

    /// Choose the program to play, if the tables came. `hurry` says not to wait for all of
    /// them. The first one with pictures and sound counts, as far as these are in the file.
    pub fn settle(&mut self, hurry: bool) -> bool {
        // There can be thousands of streams, and somebody asks after every packet.
        if self.asked.replace(hurry) == Some(hurry) {
            return false;
        }
        let programs = &self.tables.programs;
        let score = |program: &Program| {
            let seen = |pid: u16| self.seen.get(usize::from(pid)) == Some(&true);
            let has = |kind| program.has(kind, seen);
            4 * u8::from(has(Kind::Video)) + 2 * u8::from(has(Kind::Audio))
        };
        let whole = programs.iter().all(|program| program.entries.is_some());
        let mut best = None;
        for program in programs {
            let score = score(program);
            if best.is_none_or(|(_, most)| score > most) {
                best = Some((program, score));
            }
        }
        let Some((program, score)) = best else {
            return false;
        };
        let sure = whole && (programs.len() == 1 || score == 6);
        if !sure && !(hurry && score > 0) {
            return false;
        }
        self.entries = program.entries.clone().unwrap_or_default();
        self.program = Some(program.number);
        self.seen.clear();
        for entry in &self.entries {
            if self.strands.iter().all(|(pid, ..)| *pid != entry.pid) {
                self.strands.push((entry.pid, Strand::default(), None));
            }
        }
        true
    }

    // The tables changed. A sender can give a stream another number, and somebody can join
    // two films.
    fn renew(&mut self) {
        let programs = &self.tables.programs;
        let same = |program: &&Program| Some(program.number) == self.program;
        let Some(program) = programs.iter().find(same).or(programs.first()) else {
            return;
        };
        let Some(entries) = &program.entries else {
            return;
        };
        self.program = Some(program.number);
        let mut fresh = entries.clone();
        let codec = |entry: &Entry| (entry.stream.track.codec, entry.stream.form, entry.part);
        let language = |entry: &Entry| entry.stream.track.language.clone();
        let mut moved = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
            let same = |new: &Entry| new.pid == entry.pid && codec(new) == codec(entry);
            match fresh.iter().position(same) {
                Some(at) => drop(fresh.remove(at)),
                None => moved.push(index),
            }
        }
        for index in moved {
            let Some(entry) = self.entries.get_mut(index) else {
                continue;
            };
            let same = |new: &Entry| codec(new) == codec(entry);
            let close = |new: &Entry| same(new) && language(new) == language(entry);
            let at = fresh.iter().position(close);
            let Some(at) = at.or_else(|| fresh.iter().position(same)) else {
                // What has its number now is something else.
                if entries.iter().any(|new| new.pid == entry.pid) {
                    entry.pid = NULL;
                }
                continue;
            };
            entry.pid = fresh.remove(at).pid;
            self.run += 1;
            if self.strands.iter().all(|(pid, ..)| *pid != entry.pid) {
                self.strands.push((entry.pid, Strand::default(), None));
            }
        }
        let entries = &self.entries;
        self.strands
            .retain(|(pid, ..)| entries.iter().any(|entry| entry.pid == *pid));
    }
}

/// The number that the headers give to sound for older decoders, if it shares a stream.
const CORE: u8 = 0x76;

/// Take the bytes of one stream out of a stretch of packets, which begins with a packet of
/// that stream and ends with the last byte to take.
pub fn unpack(step: usize, stretch: &[u8], out: &mut Vec<u8>) {
    let mut strand = Strand::open();
    let mut own = None;
    for bytes in stretch.chunks(step.max(PACKET)) {
        let mut packet = [0xff; PACKET];
        let size = bytes.len().min(PACKET);
        let (Some(room), Some(bytes)) = (packet.get_mut(..size), bytes.get(..size)) else {
            continue;
        };
        room.copy_from_slice(bytes);
        let number = pid(&packet);
        if packet[0] != SYNC || *own.get_or_insert(number) != number {
            continue;
        }
        if let Some(content) = strand.push(&packet) {
            // The last one can end early.
            let end = size.saturating_sub(PACKET - content.data.len());
            out.extend_from_slice(content.data.get(..end).unwrap_or(content.data));
        }
    }
}
