//! Strict single-program MPEG-TS subset (ITU-T H.222.0, clauses 2.4.3–2.4.4).
//! Keep timestamps in their original 90 kHz domain. Elementary framing and
//! timeline validation belong to the AVC and ADTS readers.
//!
//! A host without another demuxer is `alone`: then whatever says nothing about the
//! pictures and the sound is passed over instead of declined. If it also feeds its own
//! decoders, tables can take several packets, tracks can be missing, and lost packets
//! are the decoder's business.

use super::{Accepts, Past, Rest};

pub(super) mod cut;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pes {
    pub pts: u64,
    pub dts: u64,
    /// How many of these the header states. The other one is the same, or both say nothing.
    pub times: u8,
    pub bytes: Vec<u8>,
}

/// How a stream frames its sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Sound {
    #[default]
    Adts,
    Latm,
    Mpeg,
    Dolby,
}

pub(super) struct Program {
    pub video: Option<Vec<Pes>>,
    pub audio: Option<Vec<Pes>>,
    pub tables: Tables,
    /// Whether the first packet of sound began in the segment before.
    pub resumed: bool,
    /// Where the last packet of sound ends, for the segment that has the rest of it.
    pub end: Option<End>,
}

impl Program {
    /// All packets that have a time.
    pub fn packets(&mut self) -> impl Iterator<Item = &mut Pes> {
        let packets = self.video.iter_mut().chain(&mut self.audio).flatten();
        packets.filter(|packet| packet.times > 0)
    }
}

/// The last packet of a track in a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct End {
    /// The number of its stream.
    id: u16,
    sound: Sound,
    counter: u8,
    /// Bytes that are still to come, if it says how long it is.
    left: Option<usize>,
}

impl End {
    /// Whether nothing of it is missing.
    pub fn is_whole(&self) -> bool {
        self.left == Some(0)
    }
}

const PACKET: usize = 188;
const NULL: u16 = 0x1fff;
const MAX_PES: usize = 4096; // per track, including very small packets

// Return the payload and whether adaptation padding closes this packet.
// Support PCR and the random-access and priority flags. A discontinuity,
// splice, private extension or malformed stuffing requires general demux.
pub(super) fn payload(packet: &[u8; PACKET]) -> Option<(&[u8], bool)> {
    let control = (packet[3] >> 4) & 3;
    if control == 1 {
        return Some((&packet[4..], false));
    }
    let (field, bytes) = packet[5..].split_at_checked(packet[4] as usize)?;
    if control == 0 || (control == 2) != bytes.is_empty() {
        return None;
    }
    let Some((&flags, mut padding)) = field.split_first() else {
        return Some((bytes, true));
    };
    if flags & !0x70 != 0 {
        return None;
    }
    if flags & 0x10 != 0 {
        let (pcr, rest) = padding.split_first_chunk::<6>()?;
        if pcr[4] & 0x7e != 0x7e || u16::from_be_bytes([pcr[4] & 1, pcr[5]]) >= 300 {
            return None;
        }
        padding = rest;
    }
    padding
        .iter()
        .all(|&b| b == 0xff)
        .then_some((bytes, flags == 0 || !padding.is_empty()))
}

/// The payload alone, and whether the packet starts a new count.
pub(crate) fn loose(packet: &[u8; PACKET]) -> Option<(&[u8], bool)> {
    let control = (packet[3] >> 4) & 3;
    if control == 1 {
        return Some((&packet[4..], false));
    }
    let (field, bytes) = packet[5..].split_at_checked(packet[4] as usize)?;
    let afresh = field.first().is_some_and(|flags| flags & 0x80 != 0);
    let bytes = if control == 3 { bytes } else { &[] };
    (control > 0).then_some((bytes, afresh))
}

fn crc(section: &[u8]) -> u32 {
    let mut value = u32::MAX;
    for &byte in section {
        value ^= u32::from(byte) << 24;
        for _ in 0..8 {
            value = (value << 1) ^ if value >> 31 != 0 { 0x04c11db7 } else { 0 };
        }
    }
    value
}

// One complete, current table in one packet. The pointer must be zero and
// no second section may follow. Repetitions must be byte-for-byte identical.
fn section<'a>(bytes: &'a [u8], id: u8, previous: &mut Option<&'a [u8]>) -> Option<&'a [u8]> {
    let [0, kind, flags, size, ..] = bytes else {
        return None;
    };
    let expected = if id == 0x42 { 0xf0 } else { 0xb0 };
    if *kind != id || *flags != expected || *size < 9 {
        return None;
    }
    let (table, stuffing) = bytes[1..].split_at_checked(3 + usize::from(*size))?;
    if table[5] & 0xc1 != 0xc1 || table[6..8] != [0, 0] || stuffing.iter().any(|&b| b != 0xff) {
        return None;
    }
    match previous {
        Some(old) if *old != table => return None,
        None if crc(table) != 0 => return None,
        _ => *previous = Some(table),
    }
    Some(&table[..table.len() - 4])
}

fn pid(high: u8, low: u8) -> Option<u16> {
    let id = u16::from_be_bytes([high & 31, low]);
    (high & 0xe0 == 0xe0 && (0x20..NULL).contains(&id)).then_some(id)
}

// Whether a stream is neither pictures nor sound: tables, timed metadata, ad markers
// and private data that does not name a codec.
fn silent(kind: u8, mut descriptors: &[u8]) -> bool {
    while let [tag, size, rest @ ..] = descriptors {
        let Some((data, rest)) = rest.split_at_checked(usize::from(*size)) else {
            return false;
        };
        let codec = match tag {
            0x05 => !matches!(data.get(..4), Some(b"ID3 " | b"KLVA" | b"CUEI")),
            // AC-3, Enhanced AC-3, DTS, AAC and whatever an extension names.
            0x6a | 0x7a | 0x7b | 0x7c | 0x7f => true,
            _ => false,
        };
        if codec {
            return false;
        }
        descriptors = rest;
    }
    matches!(kind, 0x05 | 0x06 | 0x0b..=0x0d | 0x15 | 0x16 | 0x86)
}

fn encrypted(mut descriptors: &[u8]) -> bool {
    while let [tag, size, rest @ ..] = descriptors {
        if *tag == 9 {
            return true;
        }
        descriptors = rest.get(usize::from(*size)..).unwrap_or_default();
    }
    false
}

#[derive(Clone, Copy)]
enum Codec {
    Avc,
    Hevc,
    Sound(Sound),
    Ac3,
    Eac3,
}

// What a stream holds, if somebody here can read it and the caller accepts it.
fn codec<const FREE: bool>(kind: u8, mut descriptors: &[u8], accepts: Accepts) -> Option<Codec> {
    let codec = match kind {
        0x1b => Codec::Avc,
        0x0f => Codec::Sound(Sound::Adts),
        _ if !FREE => return None,
        0x24 => Codec::Hevc,
        0x11 => Codec::Sound(Sound::Latm),
        0x03 | 0x04 => Codec::Sound(Sound::Mpeg),
        0x81 => Codec::Ac3,
        0x87 => Codec::Eac3,
        // Private data. In Europe a descriptor stands for the codec, elsewhere its name.
        0x06 => loop {
            let [tag, size, rest @ ..] = descriptors else {
                return None;
            };
            let (data, rest) = rest.split_at_checked(usize::from(*size))?;
            match (tag, data.get(..4)) {
                (0x6a, _) | (0x05, Some(b"AC-3")) => break Codec::Ac3,
                (0x7a, _) | (0x05, Some(b"EAC3")) => break Codec::Eac3,
                (0x05, Some(b"HEVC")) => break Codec::Hevc,
                _ => descriptors = rest,
            }
        },
        _ => return None,
    };
    let taken = match codec {
        Codec::Avc | Codec::Sound(Sound::Adts | Sound::Latm) => true,
        Codec::Hevc => accepts.hevc,
        Codec::Ac3 => accepts.ac3,
        Codec::Eac3 => accepts.eac3,
        Codec::Sound(Sound::Mpeg) => accepts.mp3,
        Codec::Sound(Sound::Dolby) => accepts.ac3 || accepts.eac3,
    };
    taken.then_some(codec)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Streams {
    video: Option<u16>,
    audio: Option<u16>,
    hevc: bool,
    sound: Sound,
}

/// What the tables say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tables {
    program: u16,
    /// The number of the stream with the table of the streams.
    map: u16,
    streams: Streams,
}

impl Tables {
    /// Whether the pictures are H.265 instead of H.264.
    pub fn hevc(&self) -> bool {
        self.streams.hevc
    }

    pub fn sound(&self) -> Sound {
        self.streams.sound
    }

    /// Whether there are pictures, and sound.
    pub fn tracks(&self) -> [bool; 2] {
        [self.streams.video.is_some(), self.streams.audio.is_some()]
    }
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            program: 0,
            map: NULL,
            streams: Streams::default(),
        }
    }
}

fn streams<const FREE: bool>(
    table: &[u8],
    program: u16,
    map: u16,
    alone: bool,
    accepts: Accepts,
) -> Option<Streams> {
    let ([_, _, _, hi, lo, _, _, _, ph, pl, high, size], rest) = table.split_first_chunk::<12>()?;
    let size = usize::from(high & 15) << 8 | usize::from(*size);
    let (about, mut rest) = rest.split_at_checked(size)?;
    if u16::from_be_bytes([*hi, *lo]) != program
        || (high & 0xf0 != 0xf0 && !FREE)
        || encrypted(about)
        || (!alone && size > 0)
    {
        return None;
    }
    // Nobody here follows the clock of the sender.
    let pcr = pid(*ph, *pl);
    if pcr.is_none() && !FREE {
        return None;
    }
    let mut streams = Streams::default();
    let mut other = false;
    while !rest.is_empty() {
        let ([kind, hi, lo, high, size], data) = rest.split_first_chunk::<5>()?;
        if *high < 0xf0 && !FREE {
            return None;
        }
        // Some recorders leave out the ones around a number.
        let id = if FREE {
            pid(*hi | 0xe0, *lo)?
        } else {
            pid(*hi, *lo)?
        };
        let size = usize::from(high & 15) << 8 | usize::from(*size);
        let (descriptors, tail) = data.split_at_checked(size)?;
        rest = tail;
        let codec = codec::<FREE>(*kind, descriptors, accepts);
        // Only ISO 639 language labels are needed here. In particular never
        // discard conditional-access signaling or silently lose extra tracks.
        let tidy = match codec {
            Some(Codec::Avc) => descriptors.is_empty(),
            _ => labels(descriptors),
        };
        if encrypted(descriptors) || !(tidy || alone) {
            return None;
        }
        match codec {
            Some(kind @ (Codec::Avc | Codec::Hevc)) if streams.video.is_none() => {
                streams.video = Some(id);
                streams.hevc = matches!(kind, Codec::Hevc);
            }
            Some(kind @ (Codec::Sound(_) | Codec::Ac3 | Codec::Eac3))
                if streams.audio.is_none() =>
            {
                streams.audio = Some(id);
                streams.sound = match kind {
                    Codec::Sound(sound) => sound,
                    _ => Sound::Dolby,
                };
            }
            // Without another demuxer the first track of each kind is enough.
            Some(_) if alone => {}
            _ if alone => other |= !silent(*kind, descriptors),
            _ => return None,
        }
    }
    let both = [streams.video, streams.audio];
    // Do not play a film without its sound if that is in a codec nobody knows here.
    if both[0] == both[1] || (other && both.contains(&None)) {
        return None;
    }
    (!both.contains(&Some(map)) && (alone || both.contains(&pcr))).then_some(streams)
}

/// A table that can run on into the next packets, up to its last whole section.
#[derive(Clone, Debug)]
pub(crate) struct Table {
    id: u8,
    bytes: Vec<u8>,
}

impl Table {
    /// One with this number.
    pub fn new(id: u8) -> Self {
        Self {
            id,
            bytes: Vec::new(),
        }
    }

    /// The valid sections that end in a packet, without their checksums. `start` says that
    /// one begins in it.
    pub fn push(&mut self, bytes: &[u8], start: bool) -> Vec<Vec<u8>> {
        let mut sections = Vec::new();
        let mut fresh = bytes;
        if start {
            // The first byte says how much still belongs to the section before.
            let parts = bytes.split_first().and_then(|(&size, rest)| {
                let (last, fresh) = rest.split_at_checked(size.into())?;
                Some((last, fresh))
            });
            let Some((last, rest)) = parts else {
                return sections;
            };
            if !self.bytes.is_empty() {
                self.bytes.extend_from_slice(last);
                self.take(&mut sections);
                self.bytes.clear();
            }
            fresh = rest;
        } else if self.bytes.is_empty() {
            return sections;
        }
        self.bytes.extend_from_slice(fresh);
        self.take(&mut sections);
        sections
    }

    fn take(&mut self, sections: &mut Vec<Vec<u8>>) {
        while let [kind, high, low, ..] = self.bytes[..] {
            let size = 3 + (usize::from(high & 15) << 8 | usize::from(low));
            // Nothing but ones fill up the last packet.
            if kind == 0xff {
                self.bytes.clear();
            }
            if self.bytes.len() < size {
                return;
            }
            let rest = self.bytes.split_off(size);
            let mut section = std::mem::replace(&mut self.bytes, rest);
            // One that is not in use yet says so.
            if kind == self.id && size >= 12 && section[5] & 1 == 1 && crc(&section) == 0 {
                section.truncate(size - 4);
                sections.push(section);
            }
        }
    }
}

fn labels(descriptors: &[u8]) -> bool {
    match descriptors {
        [] => true,
        [0x0a, n, labels @ ..] => *n > 0 && *n % 4 == 0 && labels.len() == usize::from(*n),
        _ => false,
    }
}

/// A time in ticks of 90 kHz, on a clock of 33 bits. Some recorders get the marks around it
/// wrong. Then there is no prefix to check.
pub(crate) fn timestamp(bytes: &[u8], prefix: Option<u8>) -> Option<u64> {
    let &[a, b, c, d, e, ..] = bytes else {
        return None;
    };
    if prefix.is_some_and(|prefix| a >> 4 != prefix || a & c & e & 1 == 0) {
        return None;
    }
    Some(
        (u64::from(a & 14) << 29)
            | (u64::from(u16::from_be_bytes([b, c]) >> 1) << 15)
            | u64::from(u16::from_be_bytes([d, e]) >> 1),
    )
}

#[derive(Default)]
struct Track<'a, const FREE: bool> {
    samples: Vec<Pes>,
    remaining: Option<usize>,
    padded: bool,
    alone: bool,
    /// The payload of the packet before. A sender may repeat each packet once.
    last: &'a [u8],
}

impl<'a, const FREE: bool> Track<'a, FREE> {
    // The complete PES header must fit in the first transport packet.
    fn begin(&mut self, bytes: &'a [u8], stream: u8) -> Option<&'a [u8]> {
        let &[0, 0, 1, id, hi, lo, flags, mode, size, ..] = bytes else {
            return None;
        };
        // Sound has 32 numbers and pictures have 16. Most use the first. Private data and
        // newer codecs share one each.
        let all = if stream == 0xc0 { 0xe0 } else { 0xf0 };
        let known = id & all == stream || (FREE && matches!(id, 0xbd | 0xfd));
        let cut = self.remaining.is_some_and(|n| n != 0)
            || self.samples.last().is_some_and(|p| p.bytes.is_empty());
        if !known || flags & 0xf0 != 0x80 || self.samples.len() >= MAX_PES || (cut && !FREE) {
            return None;
        }
        let (header, data) = bytes[9..].split_at_checked(usize::from(size))?;
        let mode = if self.alone { mode & 0xc0 } else { mode };
        let mark = |prefix| (!FREE).then_some(prefix);
        let (pts, dts, times) = match mode {
            0x80 => {
                let pts = timestamp(header, mark(2))?;
                (pts, pts, 1)
            }
            0xc0 => {
                let pts = timestamp(header, mark(3))?;
                (pts, timestamp(header.get(5..)?, mark(1))?, 2)
            }
            _ if FREE => (0, 0, 0),
            _ => return None,
        };
        if !self.alone && header[5 * usize::from(times)..].iter().any(|&b| b != 0xff) {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([hi, lo]));
        // The size of large pictures does not fit. Some recorders state one anyway.
        let endless = (length == 0 && (stream == 0xe0 || FREE)) || (stream == 0xe0 && FREE);
        self.remaining = if endless {
            None
        } else {
            Some(length.checked_sub(3 + header.len())?)
        };
        let expected = self.remaining.filter(|_| !FREE);
        self.samples.push(Pes {
            pts,
            dts,
            times,
            bytes: Vec::with_capacity(expected.unwrap_or(data.len())),
        });
        Some(data)
    }

    fn push(&mut self, bytes: &'a [u8], stream: u8, start: bool, padded: bool) -> Option<()> {
        let mut data = if start {
            self.begin(bytes, stream)?
        } else {
            bytes
        };
        self.last = bytes;
        if let Some(left) = &mut self.remaining {
            if FREE {
                data = &data[..data.len().min(*left)];
            }
            *left = left.checked_sub(data.len())?;
        }
        match self.samples.last_mut() {
            Some(sample) => sample.bytes.extend_from_slice(data),
            // The end of a packet from the segment before.
            None if FREE => {}
            None => return None,
        }
        self.padded = padded;
        Some(())
    }

    fn finish(self) -> Option<Vec<Pes>> {
        // Video PES may omit their size. Without the next start indicator,
        // require evidence that the muxer deliberately stopped short of a full
        // transport payload. An exact boundary is ambiguous after truncation.
        let padded = self.padded || self.alone;
        let complete = FREE || self.remaining.map_or(padded, |left| left == 0);
        (complete && !self.samples.last()?.bytes.is_empty()).then_some(self.samples)
    }
}

/// Take the packets of the tracks apart. If it is `FREE`, the caller feeds its own
/// decoders, and only then it counts what they accept, and what came before. That is a
/// constant, so that a browser does not download what it never uses.
pub(super) fn demux<const FREE: bool>(
    data: &[u8],
    alone: bool,
    accepts: Accepts,
    past: &Past,
) -> Option<Program> {
    let (packets, tail) = data.as_chunks::<PACKET>();
    // Half a packet means that more is missing. Anything else only fills up the file.
    if !tail.is_empty() && !(FREE && tail[0] != 0x47) {
        return None;
    }
    let mut counters = [u8::MAX; 8192];
    let (mut pat, mut pmt, mut sdt) = (None, None, None);
    let (mut programs, mut maps) = (Table::new(0), Table::new(2));
    let known = past.tables.filter(|_| FREE).unwrap_or_default();
    let (mut program, mut map, mut current) = (known.program, known.map, known.streams);
    let mut rest = past.sound.as_ref().filter(|_| FREE);
    let mut resumed = false;
    let track = || Track {
        alone,
        ..Track::<FREE>::default()
    };
    let (mut video, mut audio) = (track(), track());
    for packet in packets {
        let start = packet[1] & 0x40 != 0;
        let id = u16::from_be_bytes([packet[1] & 31, packet[2]]);
        let (v, a) = (current.video, current.audio);
        let of = |track: Option<u16>| track == Some(id);
        let other = id != 0 && id != map && !of(v) && !of(a);
        if packet[0] != 0x47 {
            return None;
        }
        if packet[1] & 0x80 != 0 || packet[3] & 0xc0 != 0 {
            // The sender lost this one, or it is not for everybody.
            if FREE && (other || packet[1] & 0x80 != 0) {
                continue;
            }
            return None;
        }
        if alone && other {
            continue;
        }
        let (bytes, padded, afresh) = if alone {
            match loose(packet) {
                Some((bytes, afresh)) => (bytes, false, afresh),
                None if FREE => continue,
                None => return None,
            }
        } else {
            let (bytes, padded) = payload(packet)?;
            (bytes, padded, false)
        };
        if id == NULL {
            continue;
        }
        let last = &mut counters[usize::from(id)];
        let counter = packet[3] & 15;
        let again = *last == counter && !bytes.is_empty();
        let lost =
            *last != u8::MAX && !afresh && (*last + u8::from(!bytes.is_empty())) & 15 != counter;
        if lost && !FREE {
            return None;
        }
        *last = counter;
        if bytes.is_empty() {
            if !FREE && (start || !(of(v) || of(a))) {
                return None;
            }
        } else if FREE && id == 0 {
            for table in programs.push(bytes, start) {
                // Number zero names the table of the network.
                let mut all = table[8..].as_chunks::<4>().0.iter();
                if let Some(&[hi, lo, ph, pl]) = all.find(|p| p[..2] != [0, 0]) {
                    program = u16::from_be_bytes([hi, lo]);
                    map = pid(ph | 0xe0, pl)?;
                }
            }
        } else if FREE && id == map {
            for table in maps.push(bytes, start) {
                // Several programs can share the stream of their tables.
                if table[3..5] != program.to_be_bytes() {
                    continue;
                }
                let new = streams::<FREE>(&table, program, map, alone, accepts)?;
                let turns = (new.hevc != current.hevc && !video.samples.is_empty())
                    || (new.sound != current.sound && !audio.samples.is_empty());
                if turns {
                    return None;
                }
                current = new;
            }
        } else if start && id == 0 {
            let table = section(bytes, 0, &mut pat)?;
            let (all, _) = table.get(8..)?.as_chunks::<4>();
            // Number zero names the table of the network.
            let mut programs = all.iter().filter(|p| !alone || p[..2] != [0, 0]);
            let &[hi, lo, ph, pl] = programs.next()?;
            program = u16::from_be_bytes([hi, lo]);
            if program == 0 || (!alone && table.len() != 12) {
                return None;
            }
            map = pid(ph, pl)?;
        } else if start && id == map {
            let table = section(bytes, 2, &mut pmt)?;
            current = streams::<FREE>(table, program, map, alone, accepts)?;
        } else if start && id == 0x11 {
            section(bytes, 0x42, &mut sdt)?;
        } else if of(v) || of(a) {
            let (track, stream) = if of(v) {
                (&mut video, 0xe0)
            } else {
                (&mut audio, 0xc0)
            };
            // Nothing may be missing between two segments.
            if of(a)
                && let Some(Rest { end, packet }) = rest.take()
                && (end.id, end.sound) == (id, current.sound)
                && (end.counter + 1) & 15 == counter
            {
                track.samples.push(packet.clone());
                track.remaining = end.left;
                resumed = true;
            }
            if !(FREE && again && track.last == bytes) {
                track.push(bytes, stream, start, padded)?;
            }
        } else {
            return None;
        }
    }
    let (v, a) = (current.video, current.audio);
    if v == a {
        return None; // No table at all.
    }
    let end = a
        .filter(|_| FREE && !audio.samples.is_empty())
        .map(|id| End {
            id,
            sound: current.sound,
            counter: counters[usize::from(id)],
            left: audio.remaining,
        });
    // The next segment has a track that is missing here, and the output needs both.
    let tracks = |id: Option<u16>, track: Track<FREE>| match id {
        Some(_) if FREE => Some(track.finish()),
        Some(_) => track.finish().map(Some),
        None => Some(None),
    };
    Some(Program {
        video: tracks(v, video)?,
        audio: tracks(a, audio)?,
        tables: Tables {
            program,
            map,
            streams: current,
        },
        resumed,
        end,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn demux(data: &[u8], alone: bool) -> Option<Program> {
        super::demux::<false>(data, alone, Accepts::default(), &Past::default())
    }

    // Raw 33-bit PTS and DTS near wrap, no explicit video length.
    const VIDEO: &[u8] = &[
        0, 0, 1, 0xe0, 0, 0, 0x80, 0xc0, 10, 0x3f, 0xff, 0xff, 0xff, 0xff, 0x1f, 0xff, 0xff, 0xfe,
        1, 0, 0, 1, 0x65, 0xac,
    ];
    const AUDIO: &[u8] = &[
        0, 0, 1, 0xc0, 0, 15, 0x80, 0x80, 5, 0x21, 0, 9, 3, 0xf9, 0xff, 0xf1, 0x4c, 0x80, 0, 0xff,
        0xfc,
    ];

    fn packet(id: u16, count: u8, data: &[u8]) -> [u8; PACKET] {
        let [hi, lo] = id.to_be_bytes();
        let mut bytes = [0xff; PACKET];
        bytes[..4].copy_from_slice(&[0x47, 0x40 | hi, lo, 0x10 | count]);
        let offset = PACKET - data.len();
        if offset > 4 {
            bytes[3] |= 0x20;
            bytes[4] = (offset - 5) as u8;
            bytes[5] = 0;
        }
        bytes[offset..].copy_from_slice(data);
        bytes
    }

    fn fixture() -> [[u8; PACKET]; 4] {
        // Known MPEG-2 CRCs provide an independent check of both tables.
        let pat = [
            0, 0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xf0, 0, 0x2a, 0xb1, 4, 0xb2,
        ];
        let pmt = [
            0, 2, 0xb0, 23, 0, 1, 0xc1, 0, 0, 0xe1, 0, 0xf0, 0, 0x1b, 0xe1, 0, 0xf0, 0, 0x0f, 0xe1,
            1, 0xf0, 0, 0x2f, 0x44, 0xb9, 0x9b,
        ];
        [
            packet(0, 5, &pat),
            packet(4096, 9, &pmt),
            packet(256, 15, VIDEO),
            packet(257, 3, AUDIO),
        ]
    }

    #[test]
    fn reassembles_interleaved_payloads_and_raw_clocks() {
        let [pat, pmt, picture, sound] = fixture();
        let mut repeated = pat;
        repeated[3] += 1;
        let mut again = pmt;
        again[3] += 1;
        let mut extra = packet(256, 0, &[44, 55]);
        extra[1] &= !0x40;
        let mut idle = packet(256, 15, &[]);
        idle[1] &= !0x40;
        idle[3] = 0x2f;
        let packets = [pat, pmt, picture, repeated, again, idle, sound, extra];
        let program = demux(packets.as_flattened(), false).unwrap();
        let (video, audio) = (program.video.unwrap(), program.audio.unwrap());
        assert_eq!((video.len(), audio.len()), (1, 1));
        let v = &video[0];
        let a = &audio[0];
        assert_eq!((v.pts, v.dts), ((1_u64 << 33) - 1, (1_u64 << 33) - 256));
        assert_eq!((a.pts, a.dts), (131580, 131580));
        assert_eq!(v.bytes, [0, 0, 1, 0x65, 0xac, 44, 55]);
        assert_eq!(a.bytes, AUDIO[14..]);
        for cc in [1, 15] {
            extra[3] = 0x30 | cc;
            assert!(demux([pat, pmt, picture, sound, extra].as_flattened(), false).is_none());
        }
    }

    #[test]
    fn rejects_damaged_transport_tables_and_timing() {
        let packets = fixture();
        let all = packets.as_flattened();
        for end in 0..all.len() {
            assert!(demux(&all[..end], false).is_none());
        }
        let v = PACKET - VIDEO.len();
        let a = PACKET - AUDIO.len();
        for (index, offset, mask) in [
            (0, 0, 1),
            (0, PACKET - 1, 1),
            (1, PACKET - 1, 1), // sync, PAT/PMT CRC
            (2, 1, 0x80),
            (2, 1, 0x40),
            (2, 3, 0x40),
            (2, 3, 0x30), // TEI, missing start, scrambling, reserved
            (2, 4, 0x40),
            (2, 5, 0x80),
            (2, 6, 1), // adaptation, discontinuity, stuffing
            (2, v + 2, 1),
            (2, v + 6, 0x10),
            (2, v + 7, 0x40),
            (2, v + 8, 1),
            (2, v + 9, 0x10),
            (2, v + 11, 1),
            (2, v + 13, 1),
            (2, v + 14, 1),
            (2, v + 16, 1),
            (2, v + 18, 1),
            (3, a + 3, 0x20),
            (3, a + 5, 1),
            (3, a + 5, 16),
            (3, a + 5, 15),
            (3, a + 9, 0x10),
        ] {
            let mut damaged = packets;
            damaged[index][offset] ^= mask;
            assert!(
                demux(damaged.as_flattened(), false).is_none(),
                "{index} {offset} {mask}"
            );
        }
    }

    #[test]
    fn map_must_be_unambiguous_even_with_a_valid_checksum() {
        let [pat, pmt, v, a] = fixture();
        for (offset, value) in [(4, 2), (15, 1), (17, 1), (18, 0x81), (18, 0x1b), (20, 0)] {
            let mut changed = pmt;
            let section = &mut changed[PACKET - 26..];
            section[offset] = value;
            let sum = crc(&section[..22]);
            section[22..].copy_from_slice(&sum.to_be_bytes());
            assert!(demux([pat, changed, v, a].as_flattened(), false).is_none());
        }
        let mut extra = pmt[PACKET - 27..PACKET - 4].to_vec();
        extra[3] += 5;
        extra.extend_from_slice(&[0x06, 0xe1, 2, 0xf0, 0]);
        extra.extend_from_slice(&crc(&extra[1..]).to_be_bytes());
        assert!(demux([pat, packet(4096, 9, &extra), v, a].as_flattened(), false).is_none());
    }

    #[test]
    fn limits_sample_count_even_for_tiny_payloads() {
        let [pat, pmt, _, a] = fixture();
        let mut packets = vec![pat, pmt, a];
        packets.extend((0..MAX_PES).map(|i| packet(256, (i & 15) as u8, VIDEO)));
        assert!(demux(packets.as_flattened(), false).is_some());
        packets.push(packet(256, 0, VIDEO));
        assert!(demux(packets.as_flattened(), false).is_none());
    }

    #[test]
    fn implicit_video_end_requires_padding_but_explicit_size_is_exact() {
        let [pat, pmt, _, a] = fixture();
        let mut full = [1; 184];
        full[..VIDEO.len()].copy_from_slice(VIDEO);
        let check = |data: &[u8]| demux([pat, pmt, a, packet(256, 1, data)].as_flattened(), false);
        assert!(check(&full).is_none());
        assert!(check(&full[0..183]).is_some());
        full[5] = 178;
        assert!(check(&full).is_some());
        assert!(check(&full[..183]).is_none());
    }

    /// A table of streams, each with its descriptors.
    fn map(about: &[u8], streams: &[(u8, u16, &[u8])]) -> [u8; PACKET] {
        let mut table = vec![0, 2, 0xb0, 0, 0, 1, 0xc1, 0, 0, 0xe1, 0];
        table.extend([0xf0, about.len() as u8]);
        table.extend(about);
        for (kind, id, descriptors) in streams {
            let [hi, lo] = id.to_be_bytes();
            table.extend([*kind, 0xe0 | hi, lo, 0xf0, descriptors.len() as u8]);
            table.extend(*descriptors);
        }
        table[3] = table.len() as u8;
        let sum = crc(&table[1..]);
        table.extend(sum.to_be_bytes());
        packet(4096, 9, &table)
    }

    /// A stream of nothing but sound, with these frames in packets of their own.
    pub(in super::super) fn song(kind: u8, frames: &[impl AsRef<[u8]>]) -> Vec<u8> {
        let [pat, ..] = fixture();
        let mut all = vec![pat, map(&[], &[(kind, 257, &[])])];
        for (count, frame) in frames.iter().enumerate() {
            let (head, frame) = (&AUDIO[..14], frame.as_ref());
            let mut bytes = [head, frame].concat();
            bytes[5] = (8 + frame.len()) as u8;
            // Only the first one says when it plays.
            if count > 0 {
                bytes[7] = 0;
            }
            all.push(packet(257, count as u8 & 15, &bytes));
        }
        all.as_flattened().to_vec()
    }

    #[test]
    fn one_of_both_tracks_is_enough() {
        let [pat, _, v, a] = fixture();
        let count = |packets: &[[u8; PACKET]]| {
            let program = demux(packets.as_flattened(), false)?;
            Some((program.video.is_some(), program.audio.is_some()))
        };
        let (film, song) = (map(&[], &[(0x1b, 256, &[])]), map(&[], &[(0x0f, 256, &[])]));
        assert_eq!(count(&[pat, film, v]), Some((true, false)));
        let mut sound = a;
        sound[2] = 0; // Its number is 256 here.
        assert_eq!(count(&[pat, song, sound]), Some((false, true)));
        // A track that the table names is part of every segment.
        let [_, both, ..] = fixture();
        assert_eq!(count(&[pat, both, v]), None);
        assert_eq!(count(&[pat, both, a]), None);
        assert_eq!(count(&[pat]), None);
    }

    #[test]
    fn without_another_demuxer_the_rest_is_passed_over() {
        let [pat, _, v, a] = fixture();
        let (film, sound) = ((0x1b, 256, &[][..]), (0x0f, 257, &[][..]));
        let read = |map, alone| {
            let tag = packet(258, 0, b"\0\0\x01\xbd\0\x05ID3\x04\0");
            demux([pat, map, tag, v, a].as_flattened(), alone)
        };
        let open = |about: &[u8], streams: &[(u8, u16, &[u8])]| {
            assert!(read(map(about, streams), false).is_none());
            read(map(about, streams), true).map(|p| (p.video.is_some(), p.audio.is_some()))
        };
        let both = Some((true, true));
        let named: &[u8] = b"\x05\x04ID3 ";
        assert_eq!(open(&[], &[film, sound, (0x15, 258, named)]), both);
        assert_eq!(open(b"\x25\x02\xff\xff", &[film, sound]), both);
        assert_eq!(
            open(&[], &[film, sound, (0x86, 258, b"\x05\x04CUEI")]),
            both
        );
        assert_eq!(open(&[], &[film, sound, (0x0f, 258, &[])]), both);
        assert_eq!(open(&[], &[film, sound, (0x81, 258, &[])]), both);
        assert_eq!(open(&[], &[film, (0x06, 258, &[])]), Some((true, false)));
        // Not if that is the only sound or the only pictures.
        for other in [
            (0x81, 258, &[][..]),
            (0x03, 258, &[]),
            (0x06, 258, b"\x6a\x01\0"),
            (0x06, 258, b"\x05\x04AC-3"),
        ] {
            assert_eq!(open(&[], &[film, other]), None);
        }
        assert_eq!(open(&[], &[(0x24, 258, &[]), sound]), None);
        // A key that nobody has here.
        let locked: &[u8] = &[9, 4, 0, 1, 0xe1, 3];
        assert_eq!(open(locked, &[film, sound]), None);
        assert_eq!(open(&[], &[(0x1b, 256, locked), sound]), None);
    }

    #[test]
    fn without_another_demuxer_a_count_can_start_over() {
        let [pat, pmt, v, a] = fixture();
        let mut more = packet(256, 7, &[44, 55]);
        more[1] &= !0x40;
        let film = |more| demux([pat, pmt, v, a, more].as_flattened(), true);
        assert!(film(more).is_none());
        more[5] = 0x80;
        assert_eq!(film(more).unwrap().video.unwrap()[0].bytes.len(), 7);
    }

    /// What someone with decoders gets.
    fn free(packets: &[[u8; PACKET]]) -> Option<Program> {
        super::demux::<true>(packets.as_flattened(), true, Accepts::ALL, &Past::default())
    }

    /// The same packet as one of a packet before it, without a start.
    fn further(id: u16, count: u8, data: &[u8]) -> [u8; PACKET] {
        let mut next = packet(id, count, data);
        next[1] &= !0x40;
        next
    }

    #[test]
    fn finds_every_codec_by_its_number_or_its_name() {
        let [pat, _, _, a] = fixture();
        let open = |kind, descriptors: &[u8], accepts| {
            let map = map(&[], &[(kind, 257, descriptors)]);
            let film = [pat, map, a];
            let found = super::demux::<true>(film.as_flattened(), true, accepts, &Past::default())?;
            let (hevc, sound) = (found.tables.hevc(), found.tables.sound());
            Some((found.video.is_some(), hevc, sound))
        };
        let sound = |sound| Some((false, false, sound));
        for (kind, descriptors, expected) in [
            (0x0f, &[][..], sound(Sound::Adts)),
            (0x11, &[], sound(Sound::Latm)),
            (0x03, &[], sound(Sound::Mpeg)),
            (0x04, &[], sound(Sound::Mpeg)),
            (0x81, &[], sound(Sound::Dolby)),
            (0x87, &[], sound(Sound::Dolby)),
            (0x06, b"\x0a\x04eng\0\x6a\x01\0", sound(Sound::Dolby)),
            (0x06, b"\x7a\x01\0", sound(Sound::Dolby)),
            (0x06, b"\x05\x04AC-3", sound(Sound::Dolby)),
            (0x06, b"\x05\x04EAC3", sound(Sound::Dolby)),
            // Cut short, nothing, and another name.
            (0x06, b"\x05\x04AC", None),
            (0x06, b"\x05", None),
            (0x06, b"\x05\x04DTS1", None),
            (0x82, &[], None),
        ] {
            assert_eq!(open(kind, descriptors, Accepts::ALL), expected, "{kind}");
            // Everybody can play these two.
            let known = matches!(kind, 0x0f | 0x11).then_some(expected).flatten();
            assert_eq!(open(kind, descriptors, Accepts::default()), known, "{kind}");
        }
    }

    #[test]
    fn pictures_in_h265_are_for_those_who_accept_them() {
        let [pat, _, v, a] = fixture();
        for (kind, name) in [(0x24, &[][..]), (0x06, b"\x05\x04HEVC")] {
            let film = [pat, map(&[], &[(kind, 256, name), (0x0f, 257, &[])]), v, a];
            assert!(free(&film).unwrap().tables.hevc());
            let device = Accepts {
                hevc: false,
                ..Accepts::ALL
            };
            let found = super::demux::<true>(film.as_flattened(), true, device, &Past::default());
            assert!(found.is_none());
            assert!(demux(film.as_flattened(), true).is_none());
        }
    }

    #[test]
    fn a_table_can_take_several_packets() {
        let [pat, _, v, a] = fixture();
        let label = [&[0x0a, 0xe0][..], &[7; 0xe0]].concat();
        let mut table = vec![2, 0xb0, 0, 0, 1, 0xc1, 0, 0, 0xe1, 0, 0xf0, 0];
        for (kind, id) in [(0x1b, 0), (0x0f, 1)] {
            table.extend([kind, 0xe1, id, 0xf0, label.len() as u8]);
            table.extend(&label);
        }
        let size = table.len() + 1;
        table[1] |= (size >> 8) as u8;
        table[2] = size as u8;
        table.extend(crc(&table).to_be_bytes());
        // The rest of a table from before, and then the start of this one.
        let first = [&[3, 9, 9, 9], &table[..180]].concat();
        let parts = [
            packet(4096, 1, &first),
            further(4096, 2, &table[180..364]),
            further(4096, 3, &table[364..]),
        ];
        let program = free(&[pat, parts[0], parts[1], parts[2], v, a]).unwrap();
        assert!(program.video.is_some() && program.audio.is_some());
        assert!(free(&[pat, parts[0], parts[2], v, a]).is_none());
        // A damaged copy is passed over, and what is not in use yet too.
        let (good, mut bad) = (fixture()[1], fixture()[1]);
        bad[PACKET - 9] ^= 1;
        assert!(free(&[pat, bad, good, v, a]).is_some());
        assert!(free(&[pat, bad, v, a]).is_none());
    }

    #[test]
    fn lost_and_repeated_packets_leave_the_rest() {
        let [pat, pmt, v, a] = fixture();
        let film = |more: &[[u8; PACKET]]| {
            let all = [&[pat, pmt, v, a], more].concat();
            free(&all)?.video.map(|video| video[0].bytes.len())
        };
        let next = further(256, 0, &[44, 55]);
        assert_eq!(film(&[]), Some(5));
        assert_eq!(film(&[next]), Some(7));
        // The same one twice, and one with other bytes under the same number.
        assert_eq!(film(&[next, next]), Some(7));
        assert_eq!(film(&[next, further(256, 0, &[1, 2])]), Some(9));
        // Some between them are missing, or one says itself that it is damaged.
        assert_eq!(film(&[further(256, 9, &[44, 55])]), Some(7));
        let mut damaged = next;
        damaged[1] |= 0x80;
        assert_eq!(film(&[damaged]), Some(5));
        let mut locked = next;
        locked[3] |= 0x80;
        assert_eq!(film(&[locked]), None);
        // The end of a picture from the segment before.
        let program = free(&[pat, pmt, further(256, 14, &[1, 2]), v, a]).unwrap();
        assert_eq!(program.video.unwrap()[0].bytes.len(), 5);
    }

    #[test]
    fn a_track_can_be_missing_for_someone_with_decoders() {
        let [pat, pmt, v, a] = fixture();
        let count = |packets: &[[u8; PACKET]]| {
            let program = free(packets)?;
            Some((program.video.is_some(), program.audio.is_some()))
        };
        assert_eq!(count(&[pat, pmt, v]), Some((true, false)));
        assert_eq!(count(&[pat, pmt, a]), Some((false, true)));
        assert_eq!(count(&[pat, v, a]), None);
        assert_eq!(count(&[]), None);
        // Zeros at the end of a file, but not half a packet.
        let film = [pat, pmt, v, a];
        let film = film.as_flattened();
        let open = |tail: &[u8]| {
            let film = [film, tail].concat();
            super::demux::<true>(&film, true, Accepts::ALL, &Past::default())
        };
        assert!(open(&[0; 100]).is_some());
        assert!(open(&pat[..100]).is_none());
    }

    #[test]
    fn packets_can_come_without_a_time() {
        let [pat, pmt, v, a] = fixture();
        let mut more = AUDIO.to_vec();
        // No time, and still some bytes in front of the sound.
        more[7] = 0;
        let mut program = free(&[pat, pmt, v, a, packet(257, 4, &more)]).unwrap();
        assert_eq!(program.packets().count(), 2);
        let audio = program.audio.unwrap();
        assert_eq!(audio[0].bytes, audio[1].bytes);
        assert_eq!(
            audio.iter().map(|pes| pes.times).collect::<Vec<_>>(),
            [1, 0]
        );
        // Private data has another number, and wrong marks do not change a time.
        let mut other = AUDIO.to_vec();
        (other[3], other[9]) = (0xbd, 0x10);
        let program = free(&[pat, pmt, v, packet(257, 3, &other)]).unwrap();
        assert_eq!(program.audio.unwrap()[0].pts, 131_580);
        // More than the packet said it would hold.
        let mut long = AUDIO.to_vec();
        long[5] -= 2;
        let program = free(&[pat, pmt, v, packet(257, 3, &long)]).unwrap();
        assert_eq!(program.audio.unwrap()[0].bytes, AUDIO[14..AUDIO.len() - 2]);
    }
}
