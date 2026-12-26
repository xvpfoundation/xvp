//! A track and its packets, in the form that the decoders of the device take.

use std::{borrow::Cow, ffi::CStr};
use xvp_core::file::{Kind, Packing, Track};

/// What separates the units of a picture.
const START: [u8; 4] = [0, 0, 0, 1];

/// The value of a name in a `MediaFormat`.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A whole number.
    Number(i32),
    /// A number with decimals.
    Real(f32),
    /// Some bytes.
    Bytes(Vec<u8>),
}

/// The MIME types by which devices know a codec, the usual one first. Empty if no device
/// has a name for it.
pub fn mimes(codec: &str, dolby: bool) -> &'static [&'static CStr] {
    match codec {
        "hevc" | "h264" | "av1" if dolby => &[c"video/dolby-vision"],
        "h264" => &[c"video/avc"],
        "hevc" => &[c"video/hevc"],
        "av1" => &[c"video/av01"],
        "vp9" => &[c"video/x-vnd.on2.vp9"],
        "vp8" => &[c"video/x-vnd.on2.vp8"],
        "h263" => &[c"video/3gpp"],
        "mpeg2video" => &[c"video/mpeg2"],
        "mpeg4" => &[c"video/mp4v-es"],
        "aac" => &[c"audio/mp4a-latm"],
        "opus" => &[c"audio/opus"],
        "vorbis" => &[c"audio/vorbis"],
        "flac" => &[c"audio/flac"],
        "alac" => &[c"audio/alac"],
        "mp3" => &[c"audio/mpeg"],
        "mp2" => &[c"audio/mpeg-l2"],
        "mp1" => &[c"audio/mpeg-l1"],
        "ac3" => &[c"audio/ac3"],
        "eac3" => &[c"audio/eac3"],
        "ac4" => &[c"audio/ac4"],
        "dts" => &[c"audio/vnd.dts"],
        // Android 13 gave it a name of its own.
        "truehd" | "mlp" => &[c"audio/vnd.dolby.mlp", c"audio/true-hd"],
        "amr_nb" => &[c"audio/3gpp"],
        "amr_wb" => &[c"audio/amr-wb"],
        _ => &[],
    }
}

/// The body of a box in the description of a track.
fn record<'a>(track: &'a Track, name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut all = track.records.iter();
    all.find(|(found, _)| found == name)
        .map(|(_, body)| &body[..])
}

/// The places of the channels as a WAV file has them, one bit for each, if the file states
/// them. QuickTime has many other ways to do that.
pub fn speakers(track: &Track) -> Option<u32> {
    const BITS: [u8; 4] = [0, 1, 0, 0];
    let layout = record(track, b"chan")?.strip_prefix(&[0; 4])?;
    let (speakers, _) = layout.strip_prefix(&BITS)?.split_first_chunk()?;
    Some(u32::from_be_bytes(*speakers))
}

/// The colors of a track: the primaries, the transfer, the matrix, and whether the samples
/// use their full range. Pictures of VP9 say less about that than the ones of other codecs.
pub fn colors(track: &Track) -> Option<[u16; 4]> {
    track.color.or_else(|| match record(track, b"vpcC")? {
        &[_, _, _, _, _, _, shape, primaries, transfer, matrix, ..] => {
            Some([primaries, transfer, matrix, shape & 1].map(u16::from))
        }
        _ => None,
    })
}

/// What a decoder has to know before the first packet, and how it wants the packets.
///
/// All packets here are the ones that [`unpacked`] gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// Everything but the MIME type, by the names that a `MediaFormat` has for it.
    pub values: Vec<(&'static CStr, Value)>,
    form: Form,
}

/// How to get from the bytes of a packet to the ones that the decoder reads.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    /// They are the same, with these behind each packet.
    Plain(&'static [u8]),
    /// They are the same, but some messages must not be read.
    Hushed,
    /// They are units, as H.264 and HEVC have them.
    Units {
        codec: Codec,
        /// How many bytes state the length of a unit. None if there are start codes
        /// already.
        width: Option<usize>,
        /// The parameters that the container has, with start codes.
        sets: Vec<u8>,
    },
}

/// The codecs that need parameters in front of their pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    Avc,
    Hevc,
}

/// The bytes of a packet as they were before the file made them shorter. None if no decoder
/// takes them.
pub fn unpacked<'a>(track: &Track, bytes: &'a [u8]) -> Option<Cow<'a, [u8]>> {
    match &track.packing {
        // The player has already put together what lies in many small packets of a broadcast.
        Packing::Plain | Packing::Transport(_) | Packing::Latm => Some(bytes.into()),
        Packing::Prefix(prefix) => Some([prefix, bytes].concat().into()),
        Packing::Zlib | Packing::Lines(_) => None,
    }
}

/// Where the bytes are that a decoder needs before the first packet.
const PARTS: [&CStr; 3] = [c"csd-0", c"csd-1", c"csd-2"];

impl Setup {
    /// Describe a track for a device with this version of Android. The first packet has what
    /// the track leaves out. None if no device has a name for the codec, or if something is
    /// missing.
    pub fn new(track: &Track, packet: &[u8], level: i32) -> Option<Self> {
        if mimes(track.codec, track.dolby).is_empty() {
            return None;
        }
        let config = &track.config[..];
        let mut form = Form::Plain(&[]);
        let mut parts = Vec::new();
        match track.codec {
            "h264" | "hevc" => {
                let codec = if track.codec == "h264" {
                    Codec::Avc
                } else {
                    Codec::Hevc
                };
                let (width, sets) = codec.sets(config, packet);
                parts = codec.parts(&sets);
                form = Form::Units {
                    codec,
                    width,
                    sets: marked(&sets),
                };
            }
            // The pictures of these say everything. Some decoders fail if they are told
            // more.
            "av1" => {
                let is_deep = config.get(2).is_some_and(|byte| byte & 0x40 != 0);
                if is_deep && level < 37 {
                    form = Form::Hushed;
                }
            }
            "mpeg4" => {
                let head = if config.is_empty() {
                    head(packet)
                } else {
                    config
                };
                parts.push(head.to_vec());
            }
            "aac" => {
                if config.is_empty() {
                    return None;
                }
                parts.push(config.to_vec());
            }
            "opus" => parts = opus(config)?,
            "vorbis" => {
                parts = vorbis(config)?;
                // The decoder wants to know how many samples are in the page of the file.
                // This says that nobody knows.
                form = Form::Plain(&[0xff; 4]);
            }
            "flac" => {
                // The only block that a decoder needs, and it is also the last one.
                let head = (config.len() == 34).then(|| [b"fLaC\x80\0\0\x22", config].concat());
                parts.push(head?);
            }
            "alac" => parts.push(alac(track)?),
            _ => (),
        }
        parts.retain(|part| !part.is_empty());
        let parts = parts.into_iter().map(Value::Bytes);
        let mut values: Vec<_> = PARTS.into_iter().zip(parts).collect();
        // Somebody waits for it. Some devices refuse a speed without this.
        values.push((c"priority", Value::Number(0)));
        match track.kind {
            Kind::Video => picture(track, &mut values),
            Kind::Audio => sound(track, &mut values)?,
            Kind::Text | Kind::Other => return None,
        }
        Some(Self { values, form })
    }

    /// Make room for pictures of this size, which can follow while the decoder runs.
    pub fn expect(&mut self, track: &Track, (width, height): (u32, u32)) {
        let input = largest(track.codec, width, height);
        let more = [
            (c"max-width", width),
            (c"max-height", height),
            (c"max-input-size", input),
        ];
        for (name, value) in more {
            self.at_least(name, value);
        }
    }

    /// Set a number, unless it is higher already.
    pub fn at_least(&mut self, name: &'static CStr, value: u32) {
        let value = i32::try_from(value).unwrap_or(i32::MAX);
        let mut known = self.values.iter_mut();
        match known.find(|(known, _)| *known == name) {
            Some((_, Value::Number(known))) => *known = value.max(*known),
            _ => self.values.push((name, Value::Number(value))),
        }
    }

    /// What the decoder needs before the first packet. It can have lost that if it was made
    /// to forget everything before it gave something out.
    pub fn parts(&self) -> impl Iterator<Item = &[u8]> {
        self.values.iter().filter_map(|(name, value)| match value {
            // Units have their parameters in front of the first picture anyway.
            Value::Bytes(bytes) if PARTS.contains(name) && !self.has_units() => Some(&bytes[..]),
            _ => None,
        })
    }

    fn has_units(&self) -> bool {
        matches!(self.form, Form::Units { .. })
    }

    /// Whether a key picture brings other parameters than the ones that are known. A stream
    /// can change the size of its pictures this way, without a word before.
    pub fn is_outdated(&self, packet: &[u8]) -> bool {
        let Form::Units { codec, width, sets } = &self.form else {
            return false;
        };
        let mut own = codec.in_front(packet, *width);
        own.any(|unit| codec.is_main(unit) && !marks(sets).any(|known| known == unit))
    }

    /// Everything that the decoder gets for a packet, in pieces.
    fn pieces<'a>(&'a self, packet: &'a [u8], begins: bool) -> impl Iterator<Item = &'a [u8]> {
        let (width, sets, behind): (_, &[u8], &[u8]) = match &self.form {
            Form::Plain(behind) => (None, &[], behind),
            Form::Hushed => (None, &[], &[]),
            // The parameters of the container count where the pictures have none. The
            // decoder could still know others, from later pictures.
            Form::Units { codec, width, sets } => {
                let is_told = begins && !codec.is_in(packet, *width);
                (*width, if is_told { sets } else { &[] }, &[])
            }
        };
        let units = width.map(|width| {
            lengths(packet, width)
                .filter(|unit| !unit.is_empty())
                .flat_map(|unit| [&START[..], unit])
        });
        let whole = width.is_none().then_some(packet);
        let body = units.into_iter().flatten().chain(whole);
        [sets].into_iter().chain(body).chain([behind])
    }

    /// How many bytes [`Self::write`] needs.
    pub fn size(&self, packet: &[u8], begins: bool) -> usize {
        self.pieces(packet, begins).map(<[u8]>::len).sum()
    }

    /// Write a packet the way the decoder reads it, and tell how long it is. `begins` if the
    /// decoder knows nothing yet, or was made to forget everything. None if the packet does
    /// not fit.
    pub fn write(&self, packet: &[u8], begins: bool, out: &mut [u8]) -> Option<usize> {
        let mut size = 0;
        for piece in self.pieces(packet, begins) {
            let end = size + piece.len();
            out.get_mut(size..end)?.copy_from_slice(piece);
            size = end;
        }
        if self.form == Form::Hushed {
            hush(&mut out[..size]);
        }
        Some(size)
    }
}

/// What pictures look like.
fn picture(track: &Track, values: &mut Vec<(&'static CStr, Value)>) {
    let mut number = |name, value: u32| {
        values.push((name, Value::Number(value.try_into().unwrap_or(i32::MAX))));
    };
    // A decoder finds the size in the pictures, but does not start without one.
    let (width, height) = match (track.width, track.height) {
        (0, _) | (_, 0) => (1280, 720),
        size => size,
    };
    number(c"width", width);
    number(c"height", height);
    number(c"max-input-size", largest(track.codec, width, height));
    let turn = (-track.rotation).rem_euclid(360).cast_unsigned();
    if turn != 0 {
        number(c"rotation-degrees", turn);
    }
    if let Some([primaries, transfer, _, full]) = colors(track) {
        let standard = match primaries {
            1 => Some(1),
            5 => Some(2),
            6 | 7 => Some(4),
            9 => Some(6),
            _ => None,
        };
        let transfer = match transfer {
            1 | 6 | 14 | 15 => Some(3),
            16 => Some(6),
            18 => Some(7),
            _ => None,
        };
        if let (Some(standard), Some(transfer)) = (standard, transfer) {
            number(c"color-standard", standard);
            number(c"color-transfer", transfer);
            number(c"color-range", if full == 0 { 2 } else { 1 });
        }
    }
    if track.dolby
        && let Some(&[_, _, first, second, ..]) =
            record(track, b"dvcC").or_else(|| record(track, b"dvvC"))
    {
        // Seven bits for the profile, then six for the level.
        number(c"profile", 1 << (first >> 1).min(30));
        let level = (first & 1) << 5 | second >> 3;
        number(c"level", 1 << (level.clamp(1, 31) - 1));
    }
    if let Some(info) = brightness(record(track, b"mdcv"), record(track, b"clli")) {
        values.push((c"hdr-static-info", Value::Bytes(info)));
    }
    if track.rate > 0. {
        values.push((c"frame-rate", Value::Real(track.rate as f32)));
    }
}

/// How large a packet gets, at most. The device makes several buffers of this size, so more
/// would cost memory.
fn largest(codec: &str, width: u32, height: u32) -> u32 {
    let pixels = match codec {
        // Whole blocks of 16 by 16.
        "h264" => u64::from(width.div_ceil(16)) * u64::from(height.div_ceil(16)) * 256,
        _ => u64::from(width) * u64::from(height),
    };
    // Half as many bytes as the picture has without compression, or a quarter.
    let size = pixels * 3 / if codec == "vp9" { 8 } else { 4 };
    let least = if codec == "hevc" { 2 << 20 } else { 64 << 10 };
    u32::try_from(size).unwrap_or(u32::MAX).max(least)
}

/// How bright the display was on which a film was made, and how bright the film is. The
/// boxes of a file have it in another order and with other units.
fn brightness(display: Option<&[u8]>, light: Option<&[u8]>) -> Option<Vec<u8>> {
    let numbers = |bytes: &[u8]| -> Vec<u16> {
        let (pairs, _) = bytes.as_chunks::<2>();
        pairs.iter().map(|&pair| u16::from_be_bytes(pair)).collect()
    };
    let light = light.and_then(|body| Some(numbers(body.get(..4)?)));
    let display = display.and_then(|body| body.get(..24));
    if display.is_none() && light.is_none() {
        return None;
    }
    let mut info = vec![0];
    let mut put = |value: u16| info.extend(value.to_le_bytes());
    if let Some(display) = display {
        let colors = numbers(&display[..16]);
        // Green, blue and red become red, green and blue. White stays the last.
        for at in [4, 5, 0, 1, 2, 3, 6, 7] {
            put(colors[at]);
        }
        // Both count ten thousandths. The brightest is told in whole numbers.
        let level = |at: usize| {
            let bytes = display[at..].first_chunk();
            bytes.map_or(0, |&bytes| u32::from_be_bytes(bytes))
        };
        let brightest = level(16).saturating_add(5_000) / 10_000;
        for level in [brightest, level(20)] {
            put(u16::try_from(level).unwrap_or(u16::MAX));
        }
    } else {
        (0..10).for_each(|_| put(0));
    }
    let light = light.unwrap_or_else(|| vec![0; 2]);
    light.into_iter().for_each(put);
    Some(info)
}

/// What sound is like. None if nobody says how much of it there is in a second.
fn sound(track: &Track, values: &mut Vec<(&'static CStr, Value)>) -> Option<()> {
    let number = |value: u32| Value::Number(value.try_into().unwrap_or(i32::MAX));
    let (rate, channels) = match (track.codec, track.sample_rate, track.channels) {
        // These have only one kind.
        ("amr_nb", ..) => (8_000, 1),
        ("amr_wb", ..) => (16_000, 1),
        (_, 0, _) | (_, _, 0) => return None,
        (_, rate, channels) => (rate, channels),
    };
    values.push((c"sample-rate", number(rate)));
    values.push((c"channel-count", number(channels)));
    // All channels that there are. A decoder would mix them down to two otherwise, and the
    // system could not make anything of them.
    values.push((c"max-output-channel-count", Value::Number(99)));
    if let ("flac", Some(head)) = (track.codec, track.config.first_chunk::<34>()) {
        // Five bits across two bytes, less by one.
        let depth = ((head[12] & 1) << 4 | head[13] >> 4) + 1;
        if depth > 16 {
            const FLOAT: i32 = 4;
            values.push((c"pcm-encoding", Value::Number(FLOAT)));
        }
        // The largest packet, if the file knows it. Otherwise it is not larger than its
        // samples are without compression.
        let packet = u32::from_be_bytes([0, head[7], head[8], head[9]]);
        let frames = u32::from(u16::from_be_bytes([head[2], head[3]]));
        let all = frames * channels.min(8) * u32::from(depth).div_ceil(8) + 64;
        values.push((
            c"max-input-size",
            number(if packet == 0 { all } else { packet }),
        ));
    }
    Some(())
}

impl Codec {
    /// How many bytes state the length of a unit, and the parameters in the record of the
    /// container. If it has none, they are in the first picture.
    fn sets<'a>(self, config: &'a [u8], packet: &'a [u8]) -> (Option<usize>, Vec<&'a [u8]>) {
        let is_marked = matches!(config, [] | [0, 0, 1, ..] | [0, 0, 0, 1, ..]);
        let (width, mut sets) = match self {
            _ if is_marked => (None, marks(config).collect()),
            Self::Avc => avc(config),
            Self::Hevc => hevc(config),
        };
        sets.retain(|unit| self.wants(unit));
        // The picture knows better than the container if it has any of its own.
        let own: Vec<_> = self
            .in_front(packet, width)
            .filter(|unit| self.wants(unit))
            .collect();
        let is_other = |unit: &&[u8]| self.is_main(unit) && !sets.contains(unit);
        if own.iter().any(is_other) {
            sets = own;
        }
        // More than any stream has.
        sets.truncate(64);
        (width, sets)
    }

    /// The parameters in the parts that the decoder wants them in.
    fn parts(self, sets: &[&[u8]]) -> Vec<Vec<u8>> {
        match self {
            Self::Avc => [7, 8]
                .map(|kind| {
                    let sets = sets.iter().filter(|unit| self.kind(unit) == kind);
                    marked(&sets.copied().collect::<Vec<_>>())
                })
                .into(),
            Self::Hevc => vec![marked(sets)],
        }
    }

    fn kind(self, unit: &[u8]) -> u8 {
        match (self, unit) {
            (Self::Avc, [first, _, ..]) => first & 31,
            (Self::Hevc, [first, _, _, ..]) => first >> 1 & 63,
            _ => 0,
        }
    }

    /// Whether it is the one with the size of the pictures.
    fn is_main(self, unit: &[u8]) -> bool {
        self.kind(unit)
            == match self {
                Self::Avc => 7,
                Self::Hevc => 33,
            }
    }

    /// Whether it says how to decode the pictures. In HEVC, a message can also say how
    /// bright they are. All other messages are about a single picture.
    fn wants(self, unit: &[u8]) -> bool {
        match self {
            Self::Avc => matches!(self.kind(unit), 7 | 8),
            Self::Hevc => match self.kind(unit) {
                32..=34 => true,
                39 => matches!(unit, [_, _, 137 | 144, ..]),
                _ => false,
            },
        }
    }

    /// The units in front of the first part of a picture. Its own parameters are there.
    fn in_front(self, packet: &[u8], width: Option<usize>) -> impl Iterator<Item = &[u8]> {
        units(packet, width).take_while(move |unit| match self {
            Self::Avc => !matches!(self.kind(unit), 1..=5),
            Self::Hevc => self.kind(unit) >= 32,
        })
    }

    /// Whether a picture comes with its own parameters.
    fn is_in(self, packet: &[u8], width: Option<usize>) -> bool {
        self.in_front(packet, width).any(|unit| self.is_main(unit))
    }
}

/// Units with a start code in front of each.
fn marked(units: &[&[u8]]) -> Vec<u8> {
    let marked: Vec<_> = units.iter().flat_map(|unit| [&START[..], unit]).collect();
    marked.concat()
}

/// The units of a picture.
fn units(packet: &[u8], width: Option<usize>) -> impl Iterator<Item = &[u8]> {
    let marks = width.is_none().then(|| marks(packet));
    let lengths = width.map(|width| lengths(packet, width));
    let marks = marks.into_iter().flatten();
    marks.chain(lengths.into_iter().flatten())
}

/// The units of a picture that states their lengths. A damaged one ends with the packet.
fn lengths(mut rest: &[u8], width: usize) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let size = rest.split_off(..width)?;
        let size = size
            .iter()
            .fold(0, |sum, &byte| sum << 8 | usize::from(byte));
        rest.split_off(..size.min(rest.len()))
    })
}

/// The units between start codes. Zeros behind one are not a part of it.
fn marks(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let find = move |from: usize| {
        let rest = bytes.get(from..)?;
        let at = rest.windows(3).position(|three| three == [0, 0, 1])?;
        Some(from + at)
    };
    let mut next = find(0);
    std::iter::from_fn(move || {
        loop {
            let start = next? + 3;
            next = find(start);
            let unit = &bytes[start..next.unwrap_or(bytes.len())];
            if let Some(last) = unit.iter().rposition(|&byte| byte != 0) {
                return Some(&unit[..=last]);
            }
        }
    })
}

/// Bytes with a length of two bytes in front.
fn short<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let size = rest.split_off(..2)?;
    rest.split_off(..usize::from(u16::from_be_bytes([size[0], size[1]])))
}

/// Length size and parameters of an `avcC` record.
fn avc(config: &[u8]) -> (Option<usize>, Vec<&[u8]>) {
    let mut units = Vec::new();
    let width = config.get(4).map_or(4, |byte| usize::from(byte & 3) + 1);
    let mut rest = config.get(5..).unwrap_or_default();
    for mask in [31, 255] {
        let Some(&count) = rest.split_off_first() else {
            break;
        };
        for _ in 0..count & mask {
            let Some(unit) = short(&mut rest) else {
                break;
            };
            units.push(unit);
        }
    }
    (Some(width), units)
}

/// The same of an `hvcC` record.
fn hevc(config: &[u8]) -> (Option<usize>, Vec<&[u8]>) {
    let mut units = Vec::new();
    let width = config.get(21).map_or(4, |byte| usize::from(byte & 3) + 1);
    let mut rest = config.get(23..).unwrap_or_default();
    while let Some([_, high, low]) = rest.split_off(..3) {
        for _ in 0..u16::from_be_bytes([*high, *low]) {
            let Some(unit) = short(&mut rest) else {
                break;
            };
            units.push(unit);
        }
    }
    (Some(width), units)
}

/// Pictures of AV1 can carry messages in the form of ITU-T T.35. Before Android 17, some
/// decoders take each of them for the brightness of a scene, and show wrong colors or fail.
/// Give the others a number that nobody reads.
fn hush(mut rest: &mut [u8]) {
    const MESSAGE: u8 = 5;
    const T35: u8 = 4;
    const PRIVATE: u8 = 31;
    // The United States, Samsung, and its fourth application.
    const BRIGHTNESS: [u8; 6] = [0xb5, 0, 0x3c, 0, 1, 4];
    while let Some(&mut head) = rest.split_off_first_mut() {
        if head & 4 != 0 && rest.split_off_first_mut().is_none() {
            return;
        }
        let size = if head & 2 == 0 {
            rest.len()
        } else {
            let mut size = 0;
            for shift in (0..56).step_by(7) {
                let Some(&mut byte) = rest.split_off_first_mut() else {
                    return;
                };
                size |= usize::from(byte & 127) << shift;
                if byte < 128 {
                    break;
                }
            }
            size
        };
        let Some(body) = rest.split_off_mut(..size) else {
            return;
        };
        if head >> 3 & 15 == MESSAGE
            && let [kind, message @ ..] = body
            && *kind == T35
            && !message.starts_with(&BRIGHTNESS)
        {
            *kind = PRIVATE;
        }
    }
}

/// The headers of MPEG-4 video in front of the first picture.
fn head(packet: &[u8]) -> &[u8] {
    let picture = packet
        .windows(4)
        .position(|bytes| matches!(bytes, [0, 0, 1, 0xb3 | 0xb6]));
    &packet[..picture.unwrap_or(0)]
}

/// The header of Opus, and how much to leave out at the start and after a seek. The
/// packets say that themselves, so it is nothing, or the decoder would cut again.
fn opus(config: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut head = config.to_vec();
    if !head.starts_with(b"OpusHead") {
        return None;
    }
    head.get_mut(10..12)?.fill(0);
    Some(vec![head, vec![0; 8], vec![0; 8]])
}

/// The first and the third of the three headers of Vorbis. The second one has comments.
fn vorbis(config: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut rest = config;
    if *rest.split_off_first()? != 2 {
        return None;
    }
    let mut size = || {
        let mut sum = 0;
        loop {
            let &byte = rest.split_off_first()?;
            sum += usize::from(byte);
            if byte < 255 {
                return Some(sum);
            }
        }
    };
    let (first, second) = (size()?, size()?);
    let head = rest.split_off(..first)?;
    rest.split_off(..second)?;
    Some(vec![head.to_vec(), rest.to_vec()])
}

/// The configuration of ALAC. In MP4 it is a full box, with a version in front.
pub fn alac(track: &Track) -> Option<Vec<u8>> {
    if !track.config.is_empty() {
        return Some(track.config.clone());
    }
    let (_, body) = track.records.iter().find(|(name, _)| name == b"alac")?;
    Some(body.get(4..)?.to_vec())
}

#[cfg(test)]
pub(crate) mod tests;
