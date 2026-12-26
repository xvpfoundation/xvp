//! H.264 as a transport stream carries it. Keep the original escaped parameter sets and
//! SEI, including color and caption data. Only the syntax needed to recognize pictures
//! is decoded.
//!
//! Unless the caller feeds its own decoders, everything beyond a tidy subset is declined.

use super::bits::Bits;
use super::pictures::{Codec, Half, Headers, Number, Picture, Place, ROOM};
use super::{Ratio, Video};

/// How many picture parameter sets to keep. A recorder uses one or two.
const MAX_SETS: usize = 16;

/// If it is `FREE`, the caller feeds its own decoders.
pub(super) struct Avc<const FREE: bool> {
    headers: Headers<Sequence>,
    /// The last slice of the current picture.
    picture: Option<Slice>,
    /// What came with it: that decoding can start here, a sequence header, and a slice that
    /// needs other pictures.
    recovers: bool,
    begins: bool,
    predicted: bool,
}

struct Slice {
    /// Its first block.
    first: u32,
    key: bool,
    /// The number of its picture.
    frame: u32,
    half: Option<Half>,
}

impl Slice {
    fn precedes(&self, next: &Self) -> bool {
        next.first > self.first && (next.key, next.frame) == (self.key, self.frame)
    }
}

impl<const FREE: bool> Codec for Avc<FREE> {
    const FREE: bool = FREE;
    type Sequence = Sequence;

    fn place(unit: &[u8]) -> Place {
        let [header, rest @ ..] = unit else {
            return Place::Anywhere;
        };
        match header & 31 {
            // The number of the first block is zero, which is a single bit.
            1 | 5 if rest.first().is_some_and(|byte| byte & 0x80 != 0) => Place::First,
            1..=5 => Place::Further,
            6..=9 | 14..=18 => Place::Front,
            _ => Place::Anywhere,
        }
    }

    fn learn(&mut self, unit: &[u8]) -> bool {
        if let Some(kind @ (7 | 8)) = unit.first().map(|header| header & 31) {
            // One that nobody can read is as good as none.
            let _ = self.parameter(kind, unit);
        }
        self.headers.is_complete()
    }

    fn unit(&mut self, nal: &[u8], first: bool) -> Option<bool> {
        let Some(&header) = nal.first() else {
            return FREE.then_some(false);
        };
        let kind = header & 31;
        // Nothing but padding may follow the last slice.
        let late = self.picture.is_some() && !matches!(kind, 1 | 5 | 10..=12);
        if header & 0x80 != 0 || (late && !FREE) {
            return None;
        }
        Some(match kind {
            7 | 8 if header & 0x60 != 0 || FREE => {
                let read = self.parameter(kind, nal);
                if !FREE {
                    read?;
                }
                self.begins |= kind == 7;
                false
            }
            9 if first && header == 9 && nal.len() == 2 && nal[1] & 31 == 16 => true,
            6 if header == 6 && nal.len() >= 3 && (FREE || nal.last() == Some(&0x80)) => {
                self.recovers |= FREE && recovers(nal);
                true
            }
            1 | 5 => {
                let slice = match self.slice(nal, kind == 5) {
                    Some(slice) => slice,
                    // Its start was lost.
                    None if FREE => return Some(false),
                    None => return None,
                };
                match self.picture {
                    None if slice.first == 0 || FREE => self.picture = Some(slice),
                    // The others follow in order, or this is the next picture.
                    Some(ref mut last) if last.precedes(&slice) => *last = slice,
                    Some(_) if FREE => {}
                    _ => return None,
                }
                true
            }
            // The end of a sequence, and bytes that keep the bit rate up.
            10..=12 => false,
            // What only some decoders know, but no picture in parts.
            _ if FREE && !matches!(kind, 2..=4) => false,
            _ => return None,
        })
    }

    fn picture(&mut self) -> Option<Picture> {
        let slice = self.picture.take()?;
        let [recovers, begins, predicted] =
            [&mut self.recovers, &mut self.begins, &mut self.predicted].map(std::mem::take);
        // Some recorders say only with their headers that a decoder can start.
        let key = slice.key || recovers || (FREE && begins && !predicted);
        Some(Picture {
            key,
            part: self.headers.parts.len().checked_sub(1)?,
            half: slice.half,
        })
    }

    fn duration(&self) -> Option<u32> {
        self.headers.parts.last()?.about.duration
    }

    fn headers(&mut self) -> &mut Headers<Sequence> {
        &mut self.headers
    }

    fn describe(self) -> Option<Vec<Video>> {
        let parts = self.headers.parts.into_iter();
        let tracks = parts.map(|part| {
            Some(Video {
                name: *b"avc1",
                width: part.about.width,
                height: part.about.height,
                aspect: part.about.aspect,
                boxes: vec![(
                    *b"avcC",
                    record(&part.about, &part.sequence, &part.pictures)?,
                )],
                samples: Vec::new(),
            })
        });
        tracks.collect()
    }
}

impl<const FREE: bool> Avc<FREE> {
    pub fn new() -> Self {
        let mut headers = Headers::new();
        // Nothing is above a sequence here.
        headers.video(0, &[]);
        Self {
            headers,
            picture: None,
            recovers: false,
            begins: false,
            predicted: false,
        }
    }

    /// The number of the picture with this slice, by the headers of the last one. None if the
    /// pictures come in the order in which they are shown, or do not say.
    pub fn number(&self, slice: &[u8]) -> Option<Number> {
        let layout = Layout::of(&self.headers.parts.last()?.sequence)?;
        let first = slice.first()?;
        Some(Number {
            low: layout.low(slice)?,
            bits: layout.low_bits?,
            fresh: first & 31 == 5,
            needed: first & 0x60 != 0,
        })
    }

    /// Forget what came with a picture that nobody could read.
    pub fn clear(&mut self) {
        self.picture = None;
        (self.recovers, self.begins, self.predicted) = (false, false, false);
    }

    fn parameter(&mut self, kind: u8, nal: &[u8]) -> Option<()> {
        if kind == 7 && self.headers.knows(nal) {
            return Some(());
        }
        if nal.len() > 512 {
            return None;
        }
        let mut bits = Bits::new(&nal[1..]);
        if kind == 7 {
            let sequence = sequence::<FREE>(&mut bits)?;
            if !FREE && (self.headers.first().is_some() || !bits.trailing()) {
                return None;
            }
            self.headers.sequence(sequence.id, 0, nal, sequence);
            return Some(());
        }
        let (id, of) = if FREE {
            (bits.ue(255)?, bits.ue(31)?)
        } else {
            let sequence = self.headers.first()?;
            let id = picture(&mut bits, sequence)?;
            // One that changes within a segment needs a second configuration.
            if let Some(known) = self.headers.of_picture(id) {
                return (known == nal).then_some(());
            }
            (bits.trailing().then_some(id)?, sequence.id)
        };
        let most = if FREE { ROOM } else { MAX_SETS };
        if self.headers.count() == most && self.headers.of_picture(id).is_none() {
            return None;
        }
        self.headers.picture(id, of, nal);
        Some(())
    }

    fn slice(&mut self, nal: &[u8], key: bool) -> Option<Slice> {
        let mut bits = Bits::new(&nal[1..]);
        let first = bits.ue(u32::MAX)?;
        let kind = bits.ue(9)? % 5;
        let id = bits.ue(255)?;
        if FREE {
            self.headers.need(id);
        }
        let seq = self.headers.activate(id)?;
        self.predicted |= !matches!(kind, 2 | 4);
        if seq.planes {
            bits.take(2)?;
        }
        let frame = bits.take(seq.frame_bits)?;
        let halved = seq.fields && bits.flag()?;
        if FREE {
            let half = Half {
                bottom: halved && bits.flag()?,
                frame,
                needed: nal[0] & 0x60 != 0,
            };
            let half = halved.then_some(half);
            return Some(Slice {
                first,
                key,
                frame,
                half,
            });
        }
        if kind > 2
            || (key && (kind != 2 || frame != 0 || nal[0] & 0x60 == 0))
            || (seq.profile == 66 && kind == 1)
            || halved
        {
            return None;
        }
        if key {
            bits.ue(65535)?; // idr_pic_id
        }
        bits.take(seq.poc_bits)?;
        (bits.pos + 8 < bits.data.len() * 8).then_some(Slice {
            first,
            key,
            frame,
            half: None,
        })
    }
}

/// Whether the messages of a unit say that a decoder can start with its picture.
fn recovers(unit: &[u8]) -> bool {
    let mut found = false;
    messages(&unit[1..], |kind, _| found |= kind == 6);
    found
}

/// Go through the messages that come with a picture. Clause 7.3.2.3 of H.264, which
/// H.265 took over.
pub(super) fn messages(unit: &[u8], mut each: impl FnMut(u32, &[u8])) {
    let mut bytes = Vec::with_capacity(unit.len());
    let mut zeros = 0;
    for &byte in unit {
        // It only keeps two zeros from looking like a start code.
        if zeros < 2 || byte != 3 {
            bytes.push(byte);
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    let mut rest = &bytes[..];
    // Bytes of 255 add up with the one behind them.
    let number = |rest: &mut &[u8]| {
        let mut sum = 0;
        loop {
            let byte = *rest.split_off_first()?;
            sum += u32::from(byte);
            if byte < 255 {
                return Some(sum);
            }
        }
    };
    // The last byte only ends the unit.
    while rest.len() > 1 {
        let (Some(kind), Some(size)) = (number(&mut rest), number(&mut rest)) else {
            return;
        };
        let Some(body) = rest.split_off(..size as usize) else {
            return;
        };
        each(kind, body);
    }
}

fn record(sequence: &Sequence, sps: &[u8], pictures: &[(u32, Vec<u8>)]) -> Option<Vec<u8>> {
    let mut out = vec![1, *sps.get(1)?, *sps.get(2)?, *sps.get(3)?, 0xff, 0xe1];
    out.extend_from_slice(&u16::try_from(sps.len()).ok()?.to_be_bytes());
    out.extend_from_slice(sps);
    out.push(pictures.len() as u8);
    for (_, pps) in pictures {
        out.extend_from_slice(&u16::try_from(pps.len()).ok()?.to_be_bytes());
        out.extend_from_slice(pps);
    }
    if is_high(sequence.profile) {
        // No SPS extensions.
        let [luma, chroma] = sequence.depth;
        let format = 0xfc | sequence.chroma;
        out.extend_from_slice(&[format, 0xf8 | luma, 0xf8 | chroma, 0]);
    }
    Some(out)
}

/// Whether the headers of a profile say how colors are stored.
fn is_high(profile: u32) -> bool {
    !matches!(profile, 66 | 77 | 88)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sequence {
    profile: u32,
    id: u32,
    frame_bits: u32,
    poc_bits: u32,
    /// How colors are stored: 1 for one sample in each block of four.
    chroma: u8,
    /// Whether the colors are coded like three pictures.
    planes: bool,
    /// Bits in a sample of brightness and of color, less eight.
    depth: [u8; 2],
    /// Whether a picture can be coded as two halves, with every other line in each.
    fields: bool,
    width: u16,
    height: u16,
    aspect: Option<Ratio>,
    duration: Option<u32>,
}

fn sequence<const FREE: bool>(b: &mut Bits) -> Option<Sequence> {
    let profile = b.take(8)?;
    let known = matches!(profile, 66 | 77 | 100 | 110);
    if !(known || FREE) || (b.take(8)? & 3 != 0 && !FREE) || b.take(8)? == 0 {
        return None;
    }
    let id = b.ue(31)?;
    let (mut chroma, mut planes, mut depth) = (1, false, [0; 2]);
    if is_high(profile) {
        chroma = b.ue(3)? as u8;
        planes = chroma == 3 && b.flag()?;
        let most = match profile {
            _ if FREE => 6,
            110 => 2,
            _ => 0,
        };
        depth = [b.ue(most)? as u8, b.ue(most)? as u8];
        // qpprime_y_zero_transform_bypass_flag
        if (b.flag()? || chroma != 1) && !FREE {
            return None;
        }
        if b.flag()? {
            scaling_lists(b, if chroma == 3 { 12 } else { 8 })?;
        }
    }
    let frame_bits = b.ue(12)? + 4;
    let poc_bits = match b.ue(2)? {
        0 => b.ue(12)? + 4,
        2 => 0,
        _ if FREE => {
            b.flag()?;
            b.offset()?;
            b.offset()?;
            for _ in 0..b.ue(255)? {
                b.offset()?;
            }
            0
        }
        _ => return None,
    };
    b.ue(16)?;
    b.flag()?;
    let mut width = (b.ue(511)? + 1) * 16;
    let mut height = (b.ue(511)? + 1) * 16;
    let fields = !b.flag()?; // frame_mbs_only_flag
    let lines = if fields { 2 } else { 1 };
    height *= lines;
    if fields {
        b.flag()?;
    }
    b.flag()?;
    if b.flag()? {
        // The 4:2:0 crop unit is two pixels along each axis, in each half.
        let across = if matches!(chroma, 1 | 2) { 2 } else { 1 };
        let down = if chroma == 1 { 2 } else { 1 };
        width = width.checked_sub(across * (b.ue(4096)? + b.ue(4096)?))?;
        height = height.checked_sub(down * lines * (b.ue(4096)? + b.ue(4096)?))?;
    }
    if width == 0 || height == 0 {
        return None;
    }
    let (aspect, duration) = if b.flag()? {
        // Old recorders get this part wrong, and no picture depends on it.
        vui(b).or(FREE.then_some((None, None)))?
    } else {
        (None, None)
    };
    Some(Sequence {
        profile,
        id,
        frame_bits,
        poc_bits,
        chroma,
        planes,
        depth,
        fields,
        width: width as u16,
        height: height as u16,
        aspect,
        duration,
    })
}

/// The shape of a sample and how long a picture lasts, each when stated.
fn vui(b: &mut Bits) -> Option<(Option<Ratio>, Option<u32>)> {
    let aspect = aspect(b)?;
    if b.flag()? {
        b.flag()?;
    }
    if b.flag()? {
        b.take(4)?;
        if b.flag()? {
            b.take(24)?;
        }
    }
    if b.flag()? {
        b.ue(5)?;
        b.ue(5)?;
    }
    let mut duration = None;
    if b.flag()? {
        let tick = u64::from(b.take(32)?);
        let scale = u64::from(b.take(32)?);
        if tick == 0 || scale == 0 {
            return None;
        }
        b.flag()?;
        duration = u32::try_from((180_000 * tick + scale / 2) / scale).ok();
    }
    // How a receiver buffers the units, and the pictures alone.
    let buffered = [buffering(b)?, buffering(b)?];
    if buffered.contains(&true) {
        b.flag()?;
    }
    b.flag()?;
    if b.flag()? {
        b.flag()?;
        for _ in 0..6 {
            b.ue(16)?;
        }
    }
    Some((aspect, duration))
}

/// Width and height of one sample, when the header states them.
pub(super) fn aspect(b: &mut Bits) -> Option<Option<Ratio>> {
    // Table E-1 of H.264. 255 states the ratio in full.
    const RATIOS: [(u8, u8); 16] = [
        (1, 1),
        (12, 11),
        (10, 11),
        (16, 11),
        (40, 33),
        (24, 11),
        (20, 11),
        (32, 11),
        (80, 33),
        (18, 11),
        (15, 11),
        (64, 33),
        (160, 99),
        (4, 3),
        (3, 2),
        (2, 1),
    ];
    if !b.flag()? {
        return Some(None);
    }
    Some(match b.take(8)? {
        0 => None,
        255 => Some((b.take(16)?, b.take(16)?)).filter(|&(w, h)| w > 0 && h > 0),
        n => RATIOS
            .get(n as usize - 1)
            .map(|&(w, h)| (w.into(), h.into())),
    })
}

fn buffering(b: &mut Bits) -> Option<bool> {
    let stated = b.flag()?;
    if stated {
        let count = b.ue(31)? + 1;
        b.take(8)?;
        for _ in 0..count {
            b.ue(u32::MAX)?;
            b.ue(u32::MAX)?;
            b.flag()?;
        }
        b.take(20)?;
    }
    Some(stated)
}

/// How a sequence header asks for its pictures to be shown. The color fields
/// hold H.273 code points and are 2 when the header leaves them open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    /// Color primaries.
    pub primaries: u32,
    /// Transfer characteristics.
    pub transfer: u32,
    /// Matrix coefficients.
    pub matrix: u32,
    /// Whether samples use the full range.
    pub full: bool,
    /// Width and height of one sample, when stated.
    pub aspect: Option<(u32, u32)>,
}

impl Signal {
    const OPEN: Self = Self {
        primaries: 2,
        transfer: 2,
        matrix: 2,
        full: false,
        aspect: None,
    };
}

/// Read the display information of a sequence header. None if unreadable.
///
/// Accepts an `avcC` record or Annex B data, and any profile.
pub fn signal(config: &[u8]) -> Option<Signal> {
    Some(header(config)?.0)
}

/// What a sequence header says about its pictures and their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// Width and height in samples.
    pub size: (u32, u32),
    /// How many pictures a decoder has to hold back at most to put them in order. None
    /// if the header does not say.
    pub held: Option<u32>,
    /// Bits of the lower part of a picture's number, if slices state it.
    pub low_bits: Option<u32>,
    frame_bits: u32,
    planes: bool,
    fields: bool,
}

impl Layout {
    /// Read them from the data that [`signal`] takes.
    pub fn read(config: &[u8]) -> Option<Self> {
        Some(header(config)?.1)
    }

    /// Read them from a sequence header alone, without a start code.
    pub fn of(unit: &[u8]) -> Option<Self> {
        Some(describe(unit)?.1)
    }

    /// The lower part of a picture's number, from the start of one of its slices.
    /// Clause 7.3.3 of H.264.
    pub fn low(&self, slice: &[u8]) -> Option<u32> {
        let (&kind, rest) = slice.split_first()?;
        let mut b = Bits::new(rest);
        b.offset()?; // first macroblock
        b.ue(9)?;
        b.ue(255)?;
        if self.planes {
            b.take(2)?;
        }
        b.take(self.frame_bits)?;
        if self.fields && b.flag()? {
            b.flag()?;
        }
        if kind & 31 == 5 {
            b.ue(65535)?;
        }
        b.take(self.low_bits?)
    }
}

fn header(config: &[u8]) -> Option<(Signal, Layout)> {
    let unit = if config.first() == Some(&1) {
        let size = usize::from(u16::from_be_bytes([*config.get(6)?, *config.get(7)?]));
        config.get(8..8 + size)?
    } else {
        let start = config
            .windows(4)
            .position(|w| w[..3] == [0, 0, 1] && w[3] & 31 == 7)?;
        &config[start + 3..]
    };
    describe(unit)
}

fn describe(unit: &[u8]) -> Option<(Signal, Layout)> {
    let mut b = Bits::new(unit);
    b.take(8)?;
    let profile = b.take(8)?;
    b.take(16)?;
    b.ue(31)?;
    let (mut planes, mut chroma) = (false, 1);
    if !matches!(profile, 66 | 77 | 88) {
        chroma = b.ue(3)?;
        if chroma == 3 {
            planes = b.flag()?;
        }
        b.ue(6)?;
        b.ue(6)?;
        b.flag()?;
        if b.flag()? {
            scaling_lists(&mut b, if chroma == 3 { 12 } else { 8 })?;
        }
    }
    let frame_bits = b.ue(12)? + 4;
    let order = b.ue(2)?;
    let mut low_bits = None;
    match order {
        0 => low_bits = Some(b.ue(12)? + 4),
        1 => {
            b.flag()?;
            b.offset()?;
            b.offset()?;
            for _ in 0..b.ue(255)? {
                b.offset()?;
            }
        }
        _ => {}
    }
    b.ue(16)?;
    b.flag()?;
    let mut width = 16 * (b.ue(4096)? + 1);
    let mut height = 16 * (b.ue(4096)? + 1);
    let fields = !b.flag()?;
    if fields {
        height *= 2;
        b.flag()?;
    }
    b.flag()?;
    if b.flag()? {
        // Edges are cut off in steps of a color sample, and of a line in both fields.
        let across = if matches!(chroma, 1 | 2) { 2 } else { 1 };
        let down = if chroma == 1 { 2 } else { 1 } << u32::from(fields);
        width = width.checked_sub(across * (b.ue(16384)? + b.ue(16384)?))?;
        height = height.checked_sub(down * (b.ue(16384)? + b.ue(16384)?))?;
    }
    let mut signal = Signal::OPEN;
    let mut layout = Layout {
        size: (width, height),
        // Pictures of the simplest profile, and those without numbers of their own,
        // come in the order in which they are shown.
        held: (profile == 66 || order == 2).then_some(0),
        low_bits,
        frame_bits,
        planes,
        fields,
    };
    if !b.flag()? {
        return Some((signal, layout));
    }
    signal.aspect = aspect(&mut b)?;
    if b.flag()? {
        b.flag()?;
    }
    if b.flag()? {
        b.take(3)?;
        signal.full = b.flag()?;
        if b.flag()? {
            signal.primaries = b.take(8)?;
            signal.transfer = b.take(8)?;
            signal.matrix = b.take(8)?;
        }
    }
    layout.held = layout.held.or_else(|| held(&mut b));
    Some((signal, layout))
}

// The rest of the display information, up to how many pictures wait for others.
// Clause E.1.1 of H.264.
fn held(b: &mut Bits) -> Option<u32> {
    if b.flag()? {
        b.ue(5)?;
        b.ue(5)?;
    }
    if b.flag()? {
        b.take(32)?;
        b.take(32)?;
        b.flag()?;
    }
    let mut buffers = false;
    for _ in 0..2 {
        if b.flag()? {
            buffers = true;
            let count = b.ue(31)? + 1;
            b.take(8)?;
            for _ in 0..count {
                b.offset()?;
                b.offset()?;
                b.flag()?;
            }
            b.take(20)?;
        }
    }
    if buffers {
        b.flag()?;
    }
    b.flag()?;
    if !b.flag()? {
        return None;
    }
    b.flag()?;
    for _ in 0..4 {
        b.ue(16)?;
    }
    b.ue(16)
}

fn scaling_lists(b: &mut Bits, count: usize) -> Option<()> {
    for list in 0..count {
        if b.flag()? {
            scaling_list(b, if list < 6 { 16 } else { 64 })?;
        }
    }
    Some(())
}

fn scaling_list(b: &mut Bits, size: usize) -> Option<()> {
    let (mut last, mut next) = (8, 8);
    for _ in 0..size {
        if next != 0 {
            next = (last + b.offset()?).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

fn picture(b: &mut Bits, sequence: &Sequence) -> Option<u32> {
    let id = b.ue(255)?;
    if b.ue(31)? != sequence.id || (b.flag()? && sequence.profile == 66) {
        return None;
    }
    b.flag()?; // Slices say more about the order, behind what is read here.
    b.ue(0)?; // No slice groups.
    b.ue(31)?;
    b.ue(31)?;
    b.flag()?;
    if b.take(2)? == 3 {
        return None;
    }
    // Both initial QP offsets range from -26 to 25. Signed Exp-Golomb
    // maps -26 to code number 52, skipping code number 51 (+26).
    if b.ue(52)? == 51 || b.ue(52)? == 51 {
        return None;
    }
    b.ue(24)?;
    b.take(2)?;
    // redundant_pic_cnt_present_flag
    if b.flag()? {
        return None;
    }
    if !b.trailing() {
        if sequence.profile < 100 {
            return None;
        }
        let large = b.flag()?;
        // pic_scaling_matrix_present_flag
        if b.flag()? {
            scaling_lists(b, if large { 8 } else { 6 })?;
        }
        b.ue(24)?;
    }
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::super::pictures::{self, start};
    use super::super::ts::Pes;
    use super::*;

    // Progressive High profile, coded 480x272, displayed 480x270 at 24 fps.
    const SPS: &[u8] = b"\x67\x64\x00\x15\xac\xd9\x41\xe0\x8f\xea\x6a\x02\x02\x02\x80\x00\x00\x03\x00\x80\x00\x00\x18\x07\x8b\x16\xcb";
    const PPS: &[u8] = b"\x68\xef\x86\xf2\xc0";
    const IDR: &[u8] = b"\x65\x88\x84\x00\x33\xff\xdc\xfe\x0b";
    const P: &[u8] = b"\x41\x9a\x21\x18\x86\x7f\xfe\xa9\x5c";
    const B: &[u8] = b"\x01\x9e\x61\x74\x44\xff\x75\xc6\xf0";
    const AUD: &[u8] = b"\x09\xf0";

    fn packet(dts: u64, pts: u64, nals: &[&[u8]]) -> Pes {
        let mut bytes = Vec::new();
        for nal in nals {
            bytes.extend_from_slice(&[0, 0, 0, 1]);
            bytes.extend_from_slice(nal);
        }
        let times = 2;
        Pes {
            pts,
            dts,
            times,
            bytes,
        }
    }

    /// What a browser gets: one track.
    fn parse(packets: Vec<Pes>, alone: bool) -> Option<Video> {
        let mut tracks = pictures::parse(packets, Avc::<false>::new(), None, alone)?.videos;
        assert_eq!(tracks.len(), 1);
        tracks.pop()
    }

    fn avcc(video: &Video) -> &[u8] {
        let [(name, record)] = &video.boxes[..] else {
            panic!()
        };
        assert_eq!((&video.name, name), (b"avc1", b"avcC"));
        record
    }

    fn key() -> Pes {
        packet(0, 7500, &[SPS, PPS, IDR])
    }

    #[test]
    fn reads_the_colors_of_a_sequence_header() {
        // This header has timing information and no color description.
        let open = b"\x67\x64\x00\x1e\xac\xd9\x40\xa0\x2f\xf9\x70\x11\x00\x00\x03\x00\x01\x00\x00\x03\x00\x3c\x0f\x16\x2d\x96";
        let annex_b = [&[0, 0, 0, 1][..], open].concat();
        assert_eq!(
            signal(&annex_b),
            Some(Signal {
                aspect: Some((1, 1)),
                ..Signal::OPEN
            })
        );
        let mut record = vec![1, 100, 0, 30, 255, 225, 0, open.len() as u8];
        record.extend_from_slice(open);
        assert_eq!(signal(&record), signal(&annex_b));
        assert_eq!(signal(&record[..20]), None);
        assert_eq!(signal(&[]), None);
        // x264 at 1280x720 with the BT.709 matrix and nothing else stated.
        let tagged = b"\x00\x00\x00\x01\x67\x64\x00\x1f\xac\xd9\x40\x50\x05\xbb\x01\x6a\x04\x04\x02\x80\x00\x00\x03\x00\x80\x00\x00\x19\x07\x8c\x18\xcb";
        let tagged = signal(tagged).unwrap();
        assert_eq!(
            (tagged.primaries, tagged.transfer, tagged.matrix),
            (2, 2, 1)
        );
        assert!(!tagged.full);
    }

    #[test]
    fn a_sequence_header_says_how_many_pictures_wait() {
        // x264 with three pictures between others, at 1920x1080 of 1088 lines.
        let film = b"\x00\x00\x01\x67\x64\x00\x28\xac\xd9\x40\x78\x02\x27\xe5\xc0\x44\x00\x00\x03\x00\x04\x00\x00\x03\x00\xc8\x3c\x60\xc6\x58";
        let layout = Layout::read(film).unwrap();
        assert_eq!(layout.size, (1920, 1080));
        assert_eq!((layout.held, layout.low_bits), (Some(2), Some(6)));
        // Cut before the last part, where that number is.
        assert_eq!(Layout::read(&film[..24]).unwrap().held, None);
        // The simplest profile has no such pictures, and this one does not say.
        let simple = b"\x00\x00\x01\x67\x42\xc0\x0b\xd9\x02\x8d\xf9\x30\x11\x00\x00\x03\x00\x01\x00\x00\x03\x00\x32\x0f\x14\x2a\x48";
        let layout = Layout::read(simple).unwrap();
        assert_eq!((layout.size, layout.held), ((160, 90), Some(0)));
    }

    #[test]
    fn a_slice_tells_the_number_of_its_picture() {
        let config = [&[0, 0, 1], SPS].concat();
        let layout = Layout::read(&config).unwrap();
        let numbers = [IDR, P, B].map(|slice| layout.low(slice));
        assert_eq!(numbers, [Some(0), Some(2), Some(2)]);
        assert_eq!(layout.low(&P[..2]), None);
        assert_eq!(layout.low(&[]), None);
    }

    #[test]
    fn keeps_escaped_configuration_sei_and_reordered_presentation_times() {
        let sei = b"\x06\x04\x08\xb5\x00\x31GA94\x03\x80";
        let mut first = packet(0, 7500, &[sei, SPS, PPS, IDR]);
        first.bytes.remove(0); // Three-byte prefix followed by four-byte prefixes.
        let second = packet(3690, 15000, &[AUD, P]);
        let storage = second.bytes.as_ptr();
        let video = parse(vec![first, second, packet(7470, 11250, &[B])], false).unwrap();
        assert_eq!((video.width, video.height), (480, 270));
        assert_eq!(&avcc(&video)[..8], &[1, 100, 0, 21, 255, 225, 0, 27]);
        assert_eq!(&avcc(&video)[8..35], SPS);
        assert_eq!(&avcc(&video)[35..38], &[1, 0, 5]);
        assert_eq!(&avcc(&video)[38..43], PPS);
        assert_eq!(&avcc(&video)[43..], &[0xfd, 0xf8, 0xf8, 0]);
        let frames = video.samples;
        assert_eq!(frames.len(), 3);
        assert!(frames[0].key && !frames[1].key && !frames[2].key);
        assert_eq!(&frames[0].bytes[..4], &[0, 0, 0, 12]);
        assert_eq!(&frames[0].bytes[4..16], sei);
        assert_eq!(&frames[0].bytes[16..20], &[0, 0, 0, 9]);
        assert_eq!(&frames[0].bytes[20..], IDR);
        assert_eq!(frames[1].bytes.as_ptr(), storage);
        assert_eq!(&frames[1].bytes[..10], &[0, 0, 0, 2, 9, 240, 0, 0, 0, 9]);
        assert_eq!(&frames[1].bytes[10..], P);
        assert_eq!((frames[1].dts, frames[1].pts), (3690, 15000));
        assert_eq!((frames[2].dts, frames[2].pts), (7470, 11250));
        assert_eq!(frames[0].duration, 3690);
        assert_eq!(frames[1].duration, 3780);
        assert_eq!(frames[2].duration, 3750);
    }

    #[test]
    fn baseline_and_main_have_no_high_profile_extension() {
        let baseline = b"\x67\x42\xc0\x0b\xd9\x02\x8d\xf9\x30\x11\x00\x00\x03\x00\x01\x00\x00\x03\x00\x32\x0f\x14\x2a\x48";
        let main = b"\x67\x4d\x40\x0b\xec\xa1\x46\xfc\x98\x08\x80\x00\x00\x03\x00\x80\x00\x00\x19\x07\x8a\x14\xcb";
        for (sps, pps) in [
            (baseline.as_slice(), b"\x68\xcb\x83\xcb\x20"),
            (main.as_slice(), b"\x68\xeb\xe3\xcb\x20"),
        ] {
            let first = || packet(0, 0, &[sps, pps, IDR]);
            let v = parse(vec![first(), packet(3600, 3600, &[P])], false).unwrap();
            assert_eq!((v.width, v.height), (160, 90));
            assert_eq!(v.aspect, Some((1, 1)));
            assert!(avcc(&v).ends_with(pps));
            assert_eq!(
                parse(vec![first(), packet(3600, 3600, &[B])], false).is_some(),
                sps == main
            );
        }
    }

    #[test]
    fn keeps_the_shape_of_samples_that_are_not_square() {
        // x264 made 426x240 of 1280x720, so each sample is a little wide.
        let sps = b"\x67\x42\xc0\x15\xda\x06\xc7\xf9\x3f\xfc\x0a\x00\x09\xfc\x40\x00\x00\x03\x00\x40\x00\x00\x0c\x83\xc5\x8b\xa8";
        let pps = b"\x68\xce\x0f\xc8";
        let packets = vec![packet(0, 0, &[sps, pps, IDR]), packet(3600, 3600, &[P])];
        let video = parse(packets, false).unwrap();
        assert_eq!((video.width, video.height), (426, 240));
        assert_eq!(video.aspect, Some((640, 639)));
        let config = [&[0, 0, 0, 1][..], sps].concat();
        assert_eq!(signal(&config).unwrap().aspect, video.aspect);
    }

    #[test]
    fn declines_bad_configuration_ambiguous_frames_and_discontinuous_clocks() {
        let next = || packet(3750, 11250, &[P]);
        for n in 0..SPS.len() {
            assert!(parse(vec![packet(0, 0, &[&SPS[..n], PPS, IDR]), next()], false).is_none());
        }
        // The first four PPS bytes also form a valid PPS without its
        // optional High-profile extension (bit 30 becomes rbsp_stop_one_bit).
        for n in 0..4 {
            assert!(parse(vec![packet(0, 0, &[SPS, &PPS[..n], IDR]), next()], false).is_none());
        }
        for first in [
            packet(0, 0, &[IDR]),
            packet(0, 0, &[SPS, PPS, P]),
            packet(0, 0, &[SPS, PPS, IDR, P]),
            packet(0, 0, &[SPS, PPS, &IDR[..2]]),
            packet(0, 0, &[SPS, PPS, &[0xe5, 0x88, 0x84, 0, 0x33]]),
        ] {
            assert!(parse(vec![first, next()], false).is_none());
        }
        assert!(parse(vec![key()], false).is_none());
        for pts in [3750, 7500, 5400000] {
            assert!(parse(vec![key(), packet(3750, pts, &[P])], false).is_none());
        }
        assert!(parse(vec![key(), next(), packet(3750, 15000, &[P])], false).is_none());
        assert!(parse(vec![key(), next(), packet(90000, 97500, &[P])], false).is_none());
        let mut changed = SPS.to_vec();
        changed[3] += 1;
        assert!(
            parse(
                vec![key(), packet(3750, 11250, &[&changed, PPS, IDR])],
                false
            )
            .is_none()
        );
        assert!(parse(vec![key(), packet(3750, 11250, &[SPS, PPS, IDR])], false).is_some());
    }

    #[test]
    fn reads_what_encoders_put_into_their_headers() {
        // All of them written by x264 at level 2.1.
        let plain = b"\x67\x42\xc0\x15\xda\x07\x82\x3f\xac\x04\x40\x00\x00\x03\x00\x40\x00\x00\x0c\x83\xc5\x8b\xa8";
        let buffered = b"\x67\x42\xc0\x15\xda\x07\x82\x3f\xac\x04\x40\x00\x00\x03\x00\x40\x00\x00\x0c\xb9\x20\x00\xc3\x50\x01\x86\xb9\x28\x80\x1e\x2c\x5d\x40";
        let wide = b"\x67\x42\xc0\x15\xda\x07\x82\x3f\xac\x38\x40\x00\x00\x03\x00\x40\x00\x00\x0c\x83\xc5\x8b\xa8";
        let ten_bits = b"\x67\x6e\x00\x15\xa6\xcb\x40\xf0\x47\xf5\x80\x88\x00\x00\x03\x00\x08\x00\x00\x03\x01\x90\x78\xb1\x75";
        let scaled = b"\x67\x64\x00\x15\xac\xb4\x0f\x04\x7f\x58\x08\x80\x00\x00\x03\x00\x80\x00\x00\x19\x07\x8b\x17\x50";
        let halves = b"\x67\x64\x00\x15\xac\xd9\x41\xe1\x2d\x80\x88\x00\x00\x03\x00\x08\x00\x00\x03\x01\x90\xf8\xa1\x4c\xb0";
        let pps: &[u8] = b"\x68\xce\x0f\xc8";
        let key: &[u8] = b"\x65\x88\x84\x3a\x0c\x60\x01\x41\x01";
        let eight: &[u8] = &[0xfd, 0xf8, 0xf8, 0];
        for (sps, pps, key, size, aspect, end) in [
            (&plain[..], pps, key, (480, 270), None, pps),
            (buffered, b"\x68\xce\x3c\x80", key, (480, 270), None, &[]),
            (wide, pps, key, (480, 270), Some((4, 3)), pps),
            (ten_bits, pps, key, (480, 270), None, &[0xfd, 0xfa, 0xfa, 0]),
            (
                scaled,
                b"\x68\xce\x0f\xc4\x0c",
                key,
                (480, 270),
                None,
                eight,
            ),
            (
                halves,
                b"\x68\xfe\x8f\xcb",
                b"\x65\x88\x82\x0b\x0d\xff\xcc\xd4\x46",
                (480, 288),
                None,
                eight,
            ),
        ] {
            let next = packet(3600, 3600, &[key]);
            let video = parse(vec![packet(0, 0, &[sps, pps, key]), next], false).unwrap();
            assert_eq!((video.width, video.height), size);
            assert_eq!(video.aspect.filter(|(w, h)| w != h), aspect);
            assert!(avcc(&video).ends_with(end), "{:x?}", avcc(&video));
            assert_eq!(video.samples[1].duration, 3600);
            for n in 0..sps.len() {
                let first = packet(0, 0, &[&sps[..n], pps, key]);
                let next = packet(3600, 3600, &[key]);
                assert!(parse(vec![first, next], true).is_none());
            }
        }
    }

    #[test]
    fn a_picture_can_have_several_slices_and_parameter_sets() {
        // The slices of one picture by x264, and what a constant bit rate adds.
        let sps: &[u8] = b"\x67\x42\xc0\x15\xda\x07\x82\x3f\xac\x04\x40\x00\x00\x03\x00\x40\x00\x00\x0c\x83\xc5\x8b\xa8";
        let pps: &[u8] = b"\x68\xce\x0f\xc8";
        let slices: [&[u8]; 3] = [
            b"\x65\x88\x84\x3a\x0c\x60\x01\x41\x01",
            b"\x65\x03\xc8\x88\x43\xa1\x18\xa0\x01",
            b"\x65\x00\x87\x88\x84\x3a\x11\x8a\x01",
        ];
        let filler: &[u8] = b"\x0c\xff\xff\x80";
        let second: &[u8] = b"\x68\x53\x83\xf2"; // The same with number 1.
        let [a, b, c] = slices;
        let film = |nals: &[&[u8]]| {
            let next = packet(3600, 3600, slices.as_slice());
            parse(vec![packet(0, 0, nals), next], false)
        };
        let video = film(&[sps, pps, a, b, c, filler]).unwrap();
        assert_eq!(video.samples[0].bytes.len(), 3 * (4 + 9));
        assert_eq!(video.samples[0].bytes[13..26][..4], [0, 0, 0, 9]);
        assert_eq!(video.samples[0].bytes, video.samples[1].bytes);
        let video = film(&[sps, pps, second, a, b, c]).unwrap();
        let [record @ .., _, _, _, _, _, _] = avcc(&video) else {
            panic!()
        };
        assert_eq!(record[8 + sps.len()], 2);
        assert!(avcc(&video).ends_with(&[&[0, 4], second].concat()));
        // Slices of another picture, or of one that lacks its start.
        for nals in [
            &[sps, pps, b, c][..],
            &[sps, pps, a, a],
            &[sps, pps, a, c, b],
            &[sps, pps, a, P],
            &[sps, pps, a, sps, b],
            &[sps, second, a],
        ] {
            assert!(film(nals).is_none());
        }
        // The first block, a predicted slice, the set, the number of the picture in
        // four bits, and more than enough behind it.
        let slice = |first: &str, frame: &str| {
            let bits = format!("{first}00110{}{frame}{}", 1, "10".repeat(20));
            let bytes = bits.as_bytes().as_chunks::<8>().0.iter().map(|byte| {
                let bit = |sum, bit: &u8| sum << 1 | (bit - b'0');
                byte.iter().fold(0, bit)
            });
            std::iter::once(0x41).chain(bytes).collect::<Vec<u8>>()
        };
        let film = |frame| {
            let nals = [slice("1", "0001"), slice("00100", frame)];
            let next = packet(3600, 3600, &[&nals[0], &nals[1]]);
            parse(vec![packet(0, 0, &[sps, pps, a, b, c]), next], false)
        };
        assert!(film("0001").is_some());
        assert!(film("0010").is_none());
    }

    #[test]
    fn without_another_demuxer_pictures_come_when_they_like() {
        let film = |times: &[u64], alone| {
            let key = std::iter::once(packet(times[0], times[0], &[SPS, PPS, IDR]));
            let others = times[1..].iter().map(|&t| packet(t, t, &[P]));
            let video = parse(key.chain(others).collect(), alone)?;
            Some(video.samples.iter().map(|s| s.duration).collect::<Vec<_>>())
        };
        let times = [0, 3750, 90_000, 91_500];
        assert_eq!(film(&times, false), None);
        let durations = [3750, 86_250, 1500, 30_500];
        assert_eq!(film(&times, true).unwrap(), durations);
        // The last segment of a film can have one picture left. It takes as long as
        // its header says.
        assert_eq!(film(&[7], false), None);
        assert_eq!(film(&[7], true).unwrap(), [3750]);
        for times in [[0, 0], [5, 4]] {
            assert_eq!(film(&times, true), None);
        }
    }

    #[test]
    fn scalar_prefix_scan_matches_every_short_zero_and_one_pattern() {
        for mut pattern in 0..3u32.pow(8) {
            let data: [u8; 8] = std::array::from_fn(|_| {
                let b = (pattern % 3) as u8;
                pattern /= 3;
                b
            });
            assert_eq!(
                start(&data),
                data.windows(3).position(|w| w == [0, 0, 1]).map(|i| i + 3)
            );
        }
    }
}
