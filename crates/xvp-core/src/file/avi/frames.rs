//! Find the frames in a row of sound that is cut at any place.
//!
//! An AVI file with a constant bitrate counts the bytes of its sound and cuts them
//! wherever a picture has to follow, or every half second. Decoders want whole frames.
//! Each frame begins with a few fixed bits and says how long it is. Those bits can also
//! occur within a frame, so a place that nothing vouches for only counts if another
//! frame of the same kind follows.

use super::index::Chunk;
use crate::file::window::{Need, Window};

/// As much as it takes to know a frame.
const HEAD: usize = 8;

/// The kinds of sound that consist of such frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// MPEG audio, of any layer: ISO/IEC 11172-3 and 13818-3.
    Mpeg,
    /// AC-3 and Enhanced AC-3: ETSI TS 102 366.
    Dolby,
    /// AAC with a head on each frame, called ADTS: ISO/IEC 13818-7.
    Aac,
}

/// One frame of sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub codec: &'static str,
    /// Length in bytes.
    pub size: u32,
    /// How many samples each channel has.
    pub samples: u32,
    /// How many of them make a second.
    pub rate: u32,
    pub channels: u32,
    /// How much comes before what a decoder wants.
    pub head: u32,
    /// The configuration that stands for the head.
    pub config: Option<[u8; 2]>,
    /// Whether it only adds channels to the frame before it.
    pub extra: bool,
    /// The bits that all frames of a stream share.
    pub alike: u32,
}

/// Read the head of a frame. None if no frame begins here.
pub fn read(kind: Kind, data: &[u8]) -> Option<Frame> {
    let data = data.first_chunk::<HEAD>()?;
    match kind {
        Kind::Mpeg => mpeg(data),
        Kind::Dolby if data[5] >> 3 > 10 => enhanced(data),
        Kind::Dolby => dolby(data),
        Kind::Aac => aac(data),
    }
}

/// Clause 2.4.2.3 of ISO/IEC 11172-3, and its extension to lower rates.
fn mpeg(data: &[u8; HEAD]) -> Option<Frame> {
    // By layer, for the usual rates and then for the lower ones.
    const SPEEDS: [[u32; 14]; 5] = [
        [
            32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ],
        [
            32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ],
        [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
        [
            32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ],
        [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    let head = u32::from_be_bytes(*data.first_chunk()?);
    if head >> 21 != 0x7ff {
        return None;
    }
    // Half of the usual rates, or a quarter.
    let lower = match head >> 19 & 3 {
        3 => 0,
        2 => 1,
        0 => 2,
        _ => return None,
    };
    let layer = 4 - (head >> 17 & 3);
    let speeds = match (layer, lower) {
        (4, _) => return None,
        (_, 0) => SPEEDS[layer as usize - 1],
        (1, _) => SPEEDS[3],
        _ => SPEEDS[4],
    };
    let speed = *speeds.get((head >> 12 & 15).checked_sub(1)? as usize)? * 1000;
    let rate = *[44_100, 48_000, 32_000].get(head as usize >> 10 & 3)? >> lower;
    let padding = head >> 9 & 1;
    let (samples, size) = match layer {
        1 => (384, (12 * speed / rate + padding) * 4),
        3 if lower > 0 => (576, 72 * speed / rate + padding),
        _ => (1152, 144 * speed / rate + padding),
    };
    let mono = head >> 6 & 3 == 3;
    Some(Frame {
        codec: ["mp1", "mp2", "mp3"][layer as usize - 1],
        size,
        samples,
        rate,
        channels: if mono { 1 } else { 2 },
        head: 0,
        config: None,
        extra: false,
        alike: head & 0xfffe_0c00 | u32::from(mono),
    })
}

/// How many channels a mode of AC-3 has, with one for low effects.
fn channels(mode: u8, low: u8) -> u32 {
    [2, 1, 2, 3, 3, 4, 4, 5][usize::from(mode & 7)] + u32::from(low & 1)
}

/// Clauses 4.3.1 and 4.3.2 of ETSI TS 102 366.
fn dolby(data: &[u8; HEAD]) -> Option<Frame> {
    const SPEEDS: [u32; 19] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
    ];
    let [0x0b, 0x77, _, _, code, version, mode, next] = *data else {
        return None;
    };
    let speed = *SPEEDS.get(usize::from(code & 63) / 2)?;
    let (rate, words) = match code >> 6 {
        0 => (48_000, 2 * speed),
        // This rate does not come out even, so frames of two sizes take turns.
        1 => (44_100, speed * 96_000 / 44_100 + u32::from(code & 1)),
        2 => (32_000, 3 * speed),
        _ => return None,
    };
    // Versions above 8 halve the rate.
    let slower = (version >> 3).saturating_sub(8);
    if slower > 2 {
        return None;
    }
    // How loud center and surround channels are comes before the one for low effects.
    let layout = mode >> 5;
    let mut skip = 3;
    skip += if layout & 1 == 1 && layout != 1 { 2 } else { 0 };
    skip += if layout & 4 == 4 { 2 } else { 0 };
    skip += if layout == 2 { 2 } else { 0 };
    let low = (u16::from_be_bytes([mode, next]) >> (15 - skip)) as u8 & 1;
    Some(Frame {
        codec: "ac3",
        size: 2 * words,
        samples: 1536,
        rate: rate >> slower,
        channels: channels(layout, low),
        head: 0,
        config: None,
        extra: false,
        alike: u32::from_be_bytes([0, code >> 6, version >> 3, layout << 1 | low]),
    })
}

/// Clause E.1.2.2 of ETSI TS 102 366.
fn enhanced(data: &[u8; HEAD]) -> Option<Frame> {
    let [0x0b, 0x77, high, low, mode, version, ..] = *data else {
        return None;
    };
    if high >> 6 == 3 || version >> 3 > 16 {
        return None;
    }
    let (rate, blocks) = match mode >> 6 {
        0 => (48_000, mode >> 4 & 3),
        1 => (44_100, mode >> 4 & 3),
        2 => (32_000, mode >> 4 & 3),
        // The rates that are half as high, which always have six blocks.
        _ => (
            *[24_000, 22_050, 16_000].get(usize::from(mode >> 4 & 3))?,
            3,
        ),
    };
    let extra = high >> 6 == 1;
    Some(Frame {
        codec: "eac3",
        size: 2 * (u32::from(high & 7) << 8 | u32::from(low)) + 2,
        samples: [256, 512, 768, 1536][usize::from(blocks)],
        rate,
        channels: channels(mode >> 1, mode),
        head: 0,
        config: None,
        extra,
        // Extra frames can have other channels than the ones they belong to.
        alike: rate,
    })
}

/// Clause 6.2 of ISO/IEC 13818-7. A decoder gets the sound without this head.
fn aac(data: &[u8; HEAD]) -> Option<Frame> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let bits = u64::from_be_bytes(*data);
    let field = |from: u32, count: u32| (bits >> (64 - from - count)) as u32 & ((1 << count) - 1);
    // More than one block of sound in a frame has no form without a head.
    if field(0, 12) != 0xfff || field(13, 2) != 0 || field(54, 2) != 0 {
        return None;
    }
    let (profile, rate, layout) = (field(16, 2), field(18, 4), field(23, 3));
    let channels = *[0, 1, 2, 3, 4, 5, 6, 8].get(layout as usize)?;
    let head = if field(15, 1) == 1 { 7 } else { 9 };
    let size = field(30, 13);
    if size <= head || channels == 0 {
        return None;
    }
    let config = (profile + 1) << 11 | rate << 7 | layout << 3;
    Some(Frame {
        codec: "aac",
        size,
        samples: 1024,
        rate: *RATES.get(rate as usize)?,
        channels,
        head,
        config: Some((config as u16).to_be_bytes()),
        extra: false,
        alike: field(12, 16),
    })
}

/// A place in a stream whose chunks count as one row of bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub chunk: usize,
    /// Bytes from the start of the chunk.
    pub within: u32,
    /// Bytes from the start of the stream.
    pub before: u64,
}

impl Place {
    /// From where to where so many bytes go, counted from the start of the stream.
    pub fn reach(&self, size: u32) -> (u64, u64) {
        (self.before, self.before + u64::from(size))
    }

    /// The place so many bytes further on. None if the stream ends before it.
    pub fn after(mut self, chunks: &[Chunk], count: u64) -> Option<Self> {
        let mut left = count;
        self.before = self.before.checked_add(count)?;
        while let Some(chunk) = chunks.get(self.chunk) {
            let rest = chunk.size - self.within;
            if left < rest.into() {
                self.within += left as u32;
                return Some(self);
            }
            left -= u64::from(rest);
            self.chunk += 1;
            self.within = 0;
        }
        (left == 0).then_some(self)
    }
}

/// The first bytes from a place on, even if a cut goes through them.
#[derive(Clone, Copy)]
struct Look {
    from: Place,
    bytes: [u8; HEAD],
    count: usize,
    /// Where the next one lies.
    to: Place,
}

impl Look {
    fn new(from: Place) -> Self {
        Self {
            from,
            bytes: [0; HEAD],
            count: 0,
            to: from,
        }
    }

    fn see(&mut self, window: &Window, chunks: &[Chunk]) -> Result<&[u8], Need> {
        while self.count < HEAD
            && let Some(chunk) = chunks.get(self.to.chunk)
        {
            let room = &mut self.bytes[self.count..];
            let rest = room.len().min((chunk.size - self.to.within) as usize);
            let view = window.view(chunk.at + u64::from(self.to.within), rest)?;
            room[..view.len()].copy_from_slice(view);
            self.count += view.len();
            match self.to.after(chunks, view.len() as u64) {
                Some(to) if !view.is_empty() || to != self.to => self.to = to,
                _ => break,
            }
        }
        Ok(&self.bytes[..self.count])
    }

    // Go one byte further.
    fn slip(&mut self, chunks: &[Chunk]) {
        match self.from.after(chunks, 1) {
            Some(from) if self.count > 0 => {
                self.from = from;
                self.bytes.copy_within(1.., 0);
                self.count -= 1;
            }
            _ => self.count = 0,
        }
    }
}

/// Cuts a stream into frames, from any place on.
#[derive(Clone, Copy)]
pub struct Cutter {
    kind: Kind,
    /// What the frames of the stream share, once one is known.
    alike: Option<u32>,
    here: Look,
    /// Where the next frame should begin.
    next: Option<Look>,
    /// What the frames after this one add to it.
    extra: u32,
    /// Whether the last frame ended here.
    sure: bool,
}

impl Cutter {
    pub fn new(kind: Kind, alike: Option<u32>, from: Place) -> Self {
        Self {
            kind,
            alike,
            here: Look::new(from),
            next: None,
            extra: 0,
            sure: false,
        }
    }

    /// How far it looked, in bytes from the start of the stream.
    pub fn at(&self) -> u64 {
        self.here.from.before
    }

    /// The bits that a later cutter of the same stream can rely on.
    pub fn alike(&self) -> Option<u32> {
        self.alike
    }

    /// The next frame and its place. Nothing at the end of the stream. A frame that is
    /// not all there is no use to any decoder, so the last one can be missing.
    pub fn next(
        &mut self,
        window: &Window,
        chunks: &[Chunk],
    ) -> Result<Option<(Place, Frame)>, Need> {
        loop {
            let head = self.here.see(window, chunks)?;
            if head.is_empty() {
                return Ok(None);
            }
            let known = |frame: &Frame| self.alike.is_none_or(|alike| alike == frame.alike);
            let frame = read(self.kind, head).filter(|frame| !frame.extra && known(frame));
            let end = frame.and_then(|frame| {
                let size = u64::from(frame.size) + u64::from(self.extra);
                Some((frame, self.here.from.after(chunks, size)?))
            });
            let Some((frame, end)) = end else {
                self.slip(chunks);
                continue;
            };
            let next = self.next.get_or_insert(Look::new(end));
            let head = next.see(window, chunks)?;
            let follower = read(self.kind, head).filter(|next| next.alike == frame.alike);
            if let Some(more) = follower.filter(|next| next.extra) {
                self.extra += more.size;
                self.next = None;
                // Something that never ends is no frame.
                if self.extra > 1 << 16 {
                    self.slip(chunks);
                }
                continue;
            }
            let good = follower.is_some() || head.is_empty();
            if !good && !self.sure {
                self.slip(chunks);
                continue;
            }
            let place = self.here.from;
            let size = frame.size + self.extra;
            self.here = *next;
            (self.next, self.extra) = (None, 0);
            (self.sure, self.alike) = (good, Some(frame.alike));
            return Ok(Some((place, Frame { size, ..frame })));
        }
    }

    fn slip(&mut self, chunks: &[Chunk]) {
        self.here.slip(chunks);
        (self.next, self.extra, self.sure) = (None, 0, false);
    }
}
