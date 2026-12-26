//! H.265 as a transport stream carries it, for decoders that the caller feeds itself.
//! Only the syntax needed to recognize pictures and to describe them is decoded.

use super::avc::{aspect, messages};
use super::bits::Bits;
use super::pictures::{Codec, Headers, Number, Part, Picture, Place, units};
use super::{Ratio, Video};

/// The longest header to keep. Tables for the scaling make up most of it.
const MAX_HEADER: usize = 4096;

pub(super) struct Hevc {
    headers: Headers<Sequence>,
    /// Whether decoding can start at the current picture, once a slice of it came.
    picture: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sequence {
    /// Profile, tier and level as the description of a track holds them.
    profile: [u8; 12],
    layers: u8,
    /// Whether the layers can be switched at every picture.
    nested: bool,
    chroma: u8,
    /// Bits in a sample of brightness and of color, less eight.
    depth: [u8; 2],
    width: u16,
    height: u16,
    aspect: Option<Ratio>,
    /// H.273 primaries, transfer and matrix, and whether samples use the full range. None if
    /// nothing is stated.
    color: Option<[u8; 4]>,
    duration: Option<u32>,
    held: Option<u32>,
    /// Whether each color is coded like a picture of its own.
    planes: bool,
    /// Bits of the lower part of a picture's number.
    low_bits: Option<u32>,
}

/// How many pictures a decoder has to hold back at most to put them in order, by an
/// `hvcC` record or Annex B data. None if it does not say.
pub(crate) fn held(config: &[u8]) -> Option<u32> {
    stated(config)?.held
}

/// Width and height of the pictures, by an `hvcC` record.
pub(crate) fn size(config: &[u8]) -> Option<(u32, u32)> {
    let sequence = stated(config)?;
    Some((sequence.width.into(), sequence.height.into()))
}

/// The H.273 transfer of the pictures, by an `hvcC` record. None if it does not say.
pub(crate) fn transfer(config: &[u8]) -> Option<u8> {
    Some(stated(config)?.color?[1])
}

/// The first sequence header, in an `hvcC` record or Annex B data.
fn stated(config: &[u8]) -> Option<Sequence> {
    if config.starts_with(&[0, 0]) {
        let mut units = units(config).map(|(_, unit)| unit);
        let unit = units.find(|unit| kind(unit) == Some(33))?;
        return Some(sequence(&mut Bits::new(unit.get(2..)?))?.2);
    }
    let (&lists, mut rest) = config.get(22..)?.split_first()?;
    for _ in 0..lists {
        let (&[kind, high, low], after) = rest.split_first_chunk()?;
        rest = after;
        for _ in 0..u16::from_be_bytes([high, low]) {
            let (size, after) = rest.split_first_chunk()?;
            let (unit, after) = after.split_at_checked(u16::from_be_bytes(*size).into())?;
            rest = after;
            if kind & 63 == 33 {
                return Some(sequence(&mut Bits::new(unit.get(2..)?))?.2);
            }
        }
    }
    None
}

/// The kind of a unit, unless it belongs to another view or a finer layer.
fn kind(unit: &[u8]) -> Option<u8> {
    let &[a, b, ..] = unit else {
        return None;
    };
    (a & 0x81 == 0 && b >> 3 == 0).then_some(a >> 1)
}

impl Codec for Hevc {
    const FREE: bool = true;
    type Sequence = Sequence;

    fn place(unit: &[u8]) -> Place {
        match kind(unit) {
            // A flag says so, right behind the header.
            Some(0..=9 | 16..=21) if unit.get(2).is_some_and(|byte| byte & 0x80 != 0) => {
                Place::First
            }
            Some(0..=9 | 16..=21) => Place::Further,
            Some(32..=35 | 39 | 41..=44 | 48..=55) => Place::Front,
            _ => Place::Anywhere,
        }
    }

    fn learn(&mut self, unit: &[u8]) -> bool {
        if kind(unit) == Some(39) {
            self.remark(unit);
        }
        // One that nobody can read is as good as none.
        let _ = self.parameter(unit);
        self.headers.is_complete()
    }

    fn unit(&mut self, unit: &[u8], first: bool) -> Option<bool> {
        Some(match kind(unit) {
            Some(32..=34) => {
                let _ = self.parameter(unit);
                false
            }
            Some(kind @ (0..=9 | 16..=21)) => {
                let key = kind >= 16;
                let read = self.slice(unit, key).is_some();
                if read {
                    self.picture.get_or_insert(key);
                }
                read
            }
            Some(35) => first,
            Some(39) => {
                self.remark(unit);
                true
            }
            // The end of a sequence, messages behind a picture, and what Dolby Vision adds.
            Some(36 | 40 | 62) => true,
            _ => false,
        })
    }

    fn picture(&mut self) -> Option<Picture> {
        Some(Picture {
            key: self.picture.take()?,
            part: self.headers.parts.len().checked_sub(1)?,
            half: None,
        })
    }

    fn duration(&self) -> Option<u32> {
        self.headers.parts.last()?.about.duration
    }

    fn headers(&mut self) -> &mut Headers<Sequence> {
        &mut self.headers
    }

    fn describe(self) -> Option<Vec<Video>> {
        let tracks = self.headers.parts.iter().map(|part| {
            let about = &part.about;
            let mut boxes = vec![(*b"hvcC", record(part)?)];
            if let Some([primaries, transfer, matrix, full]) = about.color {
                let mut color = b"nclx".to_vec();
                color.extend([0, primaries, 0, transfer, 0, matrix, full << 7]);
                boxes.push((*b"colr", color));
            }
            for name in [b"mdcv", b"clli"] {
                let remarks = self.headers.remarks().iter();
                boxes.extend(remarks.filter(|(known, _)| known == name).cloned());
            }
            Some(Video {
                name: *b"hvc1",
                width: about.width,
                height: about.height,
                aspect: about.aspect,
                boxes,
                samples: Vec::new(),
            })
        });
        tracks.collect()
    }
}

impl Hevc {
    pub fn new() -> Self {
        Self {
            headers: Headers::new(),
            picture: None,
        }
    }

    fn parameter(&mut self, unit: &[u8]) -> Option<()> {
        if unit.len() > MAX_HEADER {
            return None;
        }
        match kind(unit)? {
            32 => self.headers.video((unit.get(2)? >> 4).into(), unit),
            33 if !self.headers.knows(unit) => {
                let (id, of, sequence) = sequence(&mut Bits::new(&unit[2..]))?;
                self.headers.sequence(id, of, unit, sequence);
            }
            34 => {
                let mut bits = Bits::new(&unit[2..]);
                self.headers.picture(bits.ue(63)?, bits.ue(15)?, unit);
            }
            _ => {}
        }
        Some(())
    }

    // Keep what the messages say about the screen on which the film was made, and about
    // how bright it gets.
    fn remark(&mut self, unit: &[u8]) {
        messages(&unit[2..], |kind, body| match (kind, body.len()) {
            (137, 24) => self.headers.remark(*b"mdcv", body),
            (144, 4) => self.headers.remark(*b"clli", body),
            _ => {}
        });
    }

    /// The number of the picture with this slice, by the headers of the last one. Clause
    /// 7.3.6.1 of H.265.
    pub fn number(&self, unit: &[u8]) -> Option<Number> {
        let kind = kind(unit)?;
        let (&[_, layer], slice) = unit.split_first_chunk()?;
        let part = self.headers.parts.last()?;
        let bits = part.about.low_bits?;
        let mut b = Bits::new(slice);
        b.flag()?;
        if kind >= 16 {
            b.flag()?;
        }
        let id = b.ue(63)?;
        let mut pictures = part.pictures.iter();
        let (_, header) = pictures.find(|(known, _)| *known == id)?;
        let mut picture = Bits::new(header.get(2..)?);
        picture.ue(63)?;
        picture.ue(15)?;
        picture.flag()?;
        let stated = picture.flag()?;
        b.take(picture.take(3)?)?;
        b.ue(2)?;
        b.take(u32::from(stated) + 2 * u32::from(part.about.planes))?;
        let fresh = matches!(kind, 19 | 20);
        Some(Number {
            low: if fresh { 0 } else { b.take(bits)? },
            bits,
            fresh,
            // The even kinds of the first ones are for pictures that nobody needs, and some
            // others belong to one that comes before them.
            needed: layer & 7 == 1 && !matches!(kind, 0..16 if kind % 2 == 0 || kind > 5),
        })
    }

    // Find the headers of a slice.
    fn slice(&mut self, unit: &[u8], key: bool) -> Option<()> {
        let mut bits = Bits::new(&unit[2..]);
        bits.flag()?;
        if key {
            bits.flag()?; // no_output_of_prior_pics_flag
        }
        let id = bits.ue(63)?;
        self.headers.need(id);
        self.headers.activate(id)?;
        Some(())
    }
}

// The description of a track. Clause 8.3.2.1 of ISO 14496-15.
fn record(part: &Part<Sequence>) -> Option<Vec<u8>> {
    let about = &part.about;
    let [luma, chroma] = about.depth;
    let mut out = vec![1];
    out.extend(about.profile);
    // Nothing about slices that can be decoded side by side, or about a frame rate.
    out.extend([0xf0, 0, 0xfc, 0xfc | about.chroma]);
    out.extend([0xf8 | luma, 0xf8 | chroma, 0, 0]);
    out.push(about.layers << 3 | u8::from(about.nested) << 2 | 3);
    out.push(3);
    let pictures = part.pictures.iter().map(|(_, bytes)| bytes);
    let sets = [vec![&part.video], vec![&part.sequence], pictures.collect()];
    for (kind, sets) in (32..).zip(sets) {
        out.extend([0x80 | kind, 0, sets.len() as u8]);
        for set in sets {
            out.extend(u16::try_from(set.len()).ok()?.to_be_bytes());
            out.extend(set);
        }
    }
    Some(out)
}

// The number of a sequence header, of the one above it, and what it says. Clause
// 7.3.2.2 of H.265.
fn sequence(b: &mut Bits) -> Option<(u32, u32, Sequence)> {
    let of = b.take(4)?;
    let finer = b.take(3).filter(|&finer| finer < 7)?;
    let nested = b.flag()?;
    let mut profile = [0; 12];
    for byte in &mut profile {
        *byte = b.take(8)? as u8;
    }
    layers(b, finer)?;
    let id = b.ue(15)?;
    let chroma = b.ue(3)?;
    let planes = chroma == 3 && b.flag()?;
    let (mut width, mut height) = (b.ue(16384)?, b.ue(16384)?);
    if b.flag()? {
        // Edges are cut off in steps of a color sample.
        let across = if matches!(chroma, 1 | 2) { 2 } else { 1 };
        let down = if chroma == 1 { 2 } else { 1 };
        width = width.checked_sub(across * (b.ue(16384)? + b.ue(16384)?))?;
        height = height.checked_sub(down * (b.ue(16384)? + b.ue(16384)?))?;
    }
    if width == 0 || height == 0 {
        return None;
    }
    let depth = [b.ue(7)? as u8, b.ue(7)? as u8];
    let mut sequence = Sequence {
        profile,
        layers: finer as u8 + 1,
        nested,
        chroma: chroma as u8,
        depth,
        width: width as u16,
        height: height as u16,
        aspect: None,
        color: None,
        duration: None,
        held: None,
        planes,
        low_bits: None,
    };
    // The pictures can be decoded without the rest.
    let _ = shown(b, finer, &mut sequence);
    Some((id, of, sequence))
}

// Skip what the finer layers say about their profiles. Clause 7.3.3 of H.265.
fn layers(b: &mut Bits, finer: u32) -> Option<()> {
    if finer == 0 {
        return Some(());
    }
    let stated = b.take(16)?;
    for layer in 0..finer {
        let bits = stated >> (14 - 2 * layer) & 3;
        if bits & 2 != 0 {
            b.take(32)?;
            b.take(32)?;
            b.take(24)?;
        }
        if bits & 1 != 0 {
            b.take(8)?;
        }
    }
    Some(())
}

// Read on to how the pictures are shown.
fn shown(b: &mut Bits, finer: u32, sequence: &mut Sequence) -> Option<()> {
    let low_bits = b.ue(12)? + 4;
    sequence.low_bits = Some(low_bits);
    let first = if b.flag()? { 0 } else { finer };
    for _ in first..=finer {
        b.ue(u32::MAX)?;
        sequence.held = Some(b.ue(u32::MAX)?);
        b.ue(u32::MAX)?;
    }
    for _ in 0..6 {
        b.ue(32)?;
    }
    if b.flag()? && b.flag()? {
        scaling_lists(b)?;
    }
    b.take(2)?;
    if b.flag()? {
        b.take(8)?;
        b.ue(3)?;
        b.ue(3)?;
        b.flag()?;
    }
    let count = b.ue(64)?;
    let mut references = 0;
    for index in 0..count {
        references = reference_set(b, index, references)?;
    }
    if b.flag()? {
        for _ in 0..b.ue(32)? {
            b.take(low_bits + 1)?;
        }
    }
    b.take(2)?;
    if !b.flag()? {
        return Some(());
    }
    sequence.aspect = aspect(b)?;
    if b.flag()? {
        b.flag()?;
    }
    if b.flag()? {
        b.take(3)?;
        let full = b.flag()?;
        let mut color = [2, 2, 2, full.into()];
        if b.flag()? {
            for code in &mut color[..3] {
                *code = b.take(8)? as u8;
            }
        }
        sequence.color = Some(color).filter(|color| *color != [2, 2, 2, 0]);
    }
    if b.flag()? {
        b.ue(5)?;
        b.ue(5)?;
    }
    b.take(3)?;
    if b.flag()? {
        for _ in 0..4 {
            b.ue(16384)?;
        }
    }
    if b.flag()? {
        let tick = u64::from(b.take(32)?);
        let scale = u64::from(b.take(32)?);
        let duration = (90_000 * tick + scale / 2).checked_div(scale)?;
        sequence.duration = u32::try_from(duration).ok().filter(|&ticks| ticks > 0);
    }
    Some(())
}

// Clause 7.3.4 of H.265.
fn scaling_lists(b: &mut Bits) -> Option<()> {
    for size in 0..4 {
        for _ in 0..if size == 3 { 2 } else { 6 } {
            if !b.flag()? {
                b.ue(6)?;
                continue;
            }
            if size > 1 {
                b.offset()?;
            }
            for _ in 0..if size == 0 { 16 } else { 64 } {
                b.offset()?;
            }
        }
    }
    Some(())
}

// How many pictures a set refers to, which the next one builds on. Clause 7.3.7 of
// H.265.
fn reference_set(b: &mut Bits, index: u32, before: u32) -> Option<u32> {
    if index > 0 && b.flag()? {
        b.flag()?;
        b.ue(32767)?;
        let mut count = 0;
        for _ in 0..=before {
            // Used by the current picture, or kept for a later one.
            count += u32::from(b.flag()? || b.flag()?);
        }
        return Some(count);
    }
    let count = b.ue(16)? + b.ue(16)?;
    for _ in 0..count {
        b.ue(32767)?;
        b.flag()?;
    }
    Some(count)
}

#[cfg(test)]
mod tests {
    use super::super::pictures::parse;
    use super::super::ts::Pes;
    use super::*;

    // Written by x265: Main 10 at 320x180 with samples of 4:3, in the colors of BT.2020 with
    // the brightness of SMPTE 2084, at 25 pictures a second.
    const VPS: &[u8] = b"\x40\x01\x0c\x01\xff\xff\x02\x20\x00\x00\x03\x00\x90\x00\x00\x03\x00\x00\x03\x00\x3c\x95\x98\x09";
    const SPS: &[u8] = b"\x42\x01\x01\x02\x20\x00\x00\x03\x00\x90\x00\x00\x03\x00\x00\x03\x00\x3c\xa0\x0a\x08\x0b\x9f\x6d\x96\x56\x69\x24\xca\xf0\xe6\xa1\x22\x01\x20\x80\x00\x00\x03\x00\x80\x00\x00\x0c\x84";
    const PPS: &[u8] = b"\x44\x01\xc1\x72\xb4\x62\x40";
    const AUD: &[u8] = b"\x46\x01\x50";
    const LIGHT: &[u8] = b"\x4e\x01\x90\x04\x03\xe8\x01\x90\x80";
    const SCREEN: &[u8] = b"\x4e\x01\x89\x18\x33\xc2\x86\xc4\x1d\x4c\x0b\xb8\x84\xd0\x3e\x80\x3d\x13\x40\x42\x00\x98\x96\x80\x00\x00\x03\x00\x32\x80";
    // The same without colors, and as 8 bits in square samples.
    const PLAIN: &[u8] = b"\x42\x01\x01\x01\x60\x00\x00\x03\x00\x90\x00\x00\x03\x00\x00\x03\x00\x3c\xa0\x0a\x08\x0b\x9f\x79\x65\x66\x92\x4c\xaf\x01\x68\x08\x00\x00\x03\x00\x08\x00\x00\x03\x00\xc8\x40";

    /// The start of a slice of the first header, whole or a further one.
    fn slice(kind: u8, first: bool) -> [u8; 5] {
        let start = match (first, kind >= 16) {
            (true, true) => 0b1010_0000,
            (true, false) => 0b1100_0000,
            (false, true) => 0b0010_0000,
            (false, false) => 0b0100_0000,
        };
        [kind << 1, 1, start, 0x5a, 0x77]
    }

    fn packet(pts: u64, units: &[&[u8]]) -> Pes {
        let units = units.iter().map(|unit| [&[0, 0, 0, 1], *unit].concat());
        Pes {
            pts,
            dts: pts,
            times: 1,
            bytes: units.collect::<Vec<_>>().concat(),
        }
    }

    fn open(packets: Vec<Pes>) -> Option<Vec<Video>> {
        let read = parse(packets, Hevc::new(), None, true)?;
        (!read.videos.is_empty()).then_some(read.videos)
    }

    #[test]
    fn a_segment_builds_on_the_headers_of_earlier_ones() {
        let (key, other) = (slice(21, true), slice(1, true));
        let read = |units: &[&[u8]], earlier| {
            parse(vec![packet(0, units)], Hevc::new(), earlier, true).unwrap()
        };
        let first = read(&[AUD, VPS, SPS, PPS, SCREEN, LIGHT, &key], None);
        let boxes = first.videos[0].boxes.clone();
        for units in [&[AUD, &key[..]][..], &[AUD, SPS, PPS, &key], &[&other]] {
            let next = read(units, Some(first.sets.clone()));
            assert_eq!(next.videos[0].boxes, boxes);
            assert_eq!(next.sets, first.sets);
            // Nobody knows them here.
            assert!(read(units, None).videos.is_empty());
        }
        // Another film was made for another screen.
        let mut bright = LIGHT.to_vec();
        bright[4] = 7;
        let next = read(&[VPS, SPS, PPS, &bright, &key], Some(first.sets));
        assert_eq!(next.videos[0].boxes[2], boxes[2]);
        assert_eq!(next.videos[0].boxes[3].1[0], 7);
    }

    fn sample(units: &[&[u8]]) -> Vec<u8> {
        let units = units
            .iter()
            .map(|unit| [&[0, 0, 0, unit.len() as u8], *unit].concat());
        units.collect::<Vec<_>>().concat()
    }

    #[test]
    fn describes_a_film_with_a_high_range() {
        let first = [slice(19, true), slice(19, false)];
        let units = [AUD, VPS, SPS, PPS, LIGHT, SCREEN, &first[0], &first[1]];
        let packets = vec![packet(0, &units), packet(3600, &[AUD, &slice(1, true)])];
        let [video] = &open(packets).unwrap()[..] else {
            panic!()
        };
        assert_eq!(
            (&video.name, video.width, video.height),
            (b"hvc1", 320, 180)
        );
        assert_eq!(video.aspect, Some((4, 3)));
        let boxes: Vec<_> = video.boxes.iter().map(|(name, _)| name).collect();
        assert_eq!(boxes, [b"hvcC", b"colr", b"mdcv", b"clli"]);
        let record = &video.boxes[0].1;
        // Main 10 at level 2, with the marks for a film in whole pictures.
        assert_eq!(record[..13], [1, 2, 0x20, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 60]);
        assert_eq!(
            record[13..23],
            [0xf0, 0, 0xfc, 0xfd, 0xfa, 0xfa, 0, 0, 15, 3]
        );
        let sets = [(0xa0, VPS), (0xa1, SPS), (0xa2, PPS)]
            .map(|(kind, set)| [&[kind, 0, 1, 0, set.len() as u8], set].concat());
        assert_eq!(record[23..], sets.concat());
        assert_eq!(video.boxes[1].1, b"nclx\0\x09\0\x10\0\x09\0");
        // The fields lie in the order of the box already, and nothing protects its zeros.
        assert_eq!(video.boxes[2].1.len(), 24);
        assert_eq!(video.boxes[2].1[16..], [0, 0x98, 0x96, 0x80, 0, 0, 0, 0x32]);
        assert_eq!(video.boxes[3].1, [3, 0xe8, 1, 0x90]);
        assert_eq!(
            video.samples[0].bytes,
            sample(&[AUD, LIGHT, SCREEN, &first[0], &first[1]])
        );
        assert_eq!(video.samples[1].duration, 3600);
    }

    #[test]
    fn a_decoder_can_start_with_some_kinds_of_pictures() {
        let start = packet(0, &[VPS, PLAIN, PPS, &slice(19, true)]);
        let mut packets = vec![start];
        // A clean start, two that broke with what was before, pictures that belong to one
        // of them, and others.
        let kinds = [21, 16, 17, 20, 9, 8, 7, 1, 0];
        for (at, kind) in (1..).zip(kinds) {
            packets.push(packet(at * 3600, &[&slice(kind, true)]));
        }
        let [video] = &open(packets).unwrap()[..] else {
            panic!()
        };
        let keys: Vec<_> = video.samples.iter().map(|sample| sample.key).collect();
        assert_eq!(keys[..5], [true; 5]);
        assert_eq!(keys[5..], [false; 5]);
        assert_eq!((video.aspect, video.boxes.len()), (Some((1, 1)), 1));
        assert_eq!(video.boxes[0].1[1], 1);
    }

    #[test]
    fn slices_belong_to_the_picture_before_them() {
        let (first, more) = (slice(1, true), slice(1, false));
        let (key, further) = (slice(20, true), slice(20, false));
        // The next two pictures start in the middle of a packet.
        let packets = vec![
            packet(
                0,
                &[VPS, PLAIN, PPS, &key, &further, &first, &more, &more, AUD],
            ),
            packet(7200, &[AUD, &first]),
        ];
        let [video] = &open(packets).unwrap()[..] else {
            panic!()
        };
        let samples = video.samples.iter();
        let samples: Vec<_> = samples.map(|s| (s.pts, s.key, &s.bytes[..])).collect();
        assert_eq!(
            samples,
            [
                (0, true, &sample(&[&key, &further])[..]),
                (3600, false, &sample(&[&first, &more, &more])),
                (7200, false, &sample(&[AUD, &first])),
            ]
        );
    }

    #[test]
    fn other_layers_and_damaged_headers_are_left_out() {
        let key = slice(19, true);
        // Another view of the picture, a finer layer, and a unit without a header.
        let units: [&[u8]; 6] = [VPS, PLAIN, PPS, &key, &[0x03, 1, 0xc0], &[2, 9, 0xc0]];
        let [video] = &open(vec![packet(0, &units)]).unwrap()[..] else {
            panic!()
        };
        assert_eq!(video.samples[0].bytes, sample(&[&key]));
        // A header that ends too early describes nothing.
        for end in 0..16 {
            assert!(open(vec![packet(0, &[VPS, &SPS[..end], PPS, &key])]).is_none());
        }
        for end in 16..SPS.len() {
            let _ = open(vec![packet(0, &[VPS, &SPS[..end], PPS, &key])]);
        }
        for units in [
            &[SPS, PPS, &key][..],
            &[VPS, PPS, &key],
            &[VPS, SPS, &key],
            &[VPS, SPS, PPS],
        ] {
            assert!(open(vec![packet(0, units)]).is_none());
        }
        for (at, byte) in (0..SPS.len()).flat_map(|at| [(at, 0), (at, 0xff), (at, 0x55)]) {
            let mut bad = SPS.to_vec();
            bad[at] = byte;
            let _ = open(vec![packet(0, &[VPS, &bad, PPS, &key])]);
        }
    }
}
