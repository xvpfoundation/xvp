//! Describe a track of pictures to the system.

use super::{
    bits::Bits,
    decodes, descriptor,
    system::{self, Constant, Description, Dictionary, Family, Owned, code, data, number, text},
};
use std::ops::Range;
use system::*;
use xvp_core::{file::Track, transmux::av1_colors};

/// How to get from the bytes of a packet to the ones that the decoder reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// They are the same.
    Plain,
    /// Start codes separate the units of a picture, and the decoder wants their lengths.
    Marked,
    /// The file leaves out the length and the name of a ProRes frame.
    Bare,
}

/// A track of pictures, as the system knows it.
pub struct Picture {
    /// What the decoder needs to know.
    pub description: Owned<Description>,
    /// What to do with each packet.
    pub form: Form,
    known: Option<Known>,
}

impl Picture {
    /// Describe a track. The first packet has what the track leaves out. None if the
    /// system has no name for the codec, or if something is missing.
    pub fn new(track: &Track, packet: &[u8]) -> Option<Self> {
        let mut form = Form::Plain;
        let config = &track.config[..];
        decodes::prepare();
        let (codec, mut atom) = match track.codec {
            "h264" => (b"avc1", Some((b"avcC", config.to_vec()))),
            // The name without a promise about where the parameters are. Apple's decoders
            // only know this one, and find them in the description or in the pictures.
            "hevc" if track.dolby => (b"dvh1", Some((b"hvcC", config.to_vec()))),
            "hevc" => (b"hvc1", Some((b"hvcC", config.to_vec()))),
            "av1" if track.dolby => (b"dav1", Some((b"av1C", config.to_vec()))),
            "av1" => (b"av01", Some((b"av1C", config.to_vec()))),
            "vp9" => {
                let known = record(track, b"vpcC").map(<[u8]>::to_vec);
                (b"vp09", Some((b"vpcC", known.or_else(|| vp9(packet))?)))
            }
            "mpeg4" => {
                let config = if config.is_empty() {
                    head(packet)
                } else {
                    config
                };
                let esds = [&[0; 4], &descriptor::stream(0x20, 4, config)[..]].concat();
                (b"mp4v", Some((b"esds", esds)))
            }
            "mjpeg" => (b"jpeg", None),
            "mpeg1video" => (b"mp1v", None),
            "mpeg2video" => (b"mp2v", None),
            "prores" => {
                if packet.get(4..8) != Some(b"icpf") {
                    form = Form::Bare;
                }
                (config.first_chunk()?, None)
            }
            _ => return None,
        };
        let mut size = (track.width, track.height);
        // The system cannot count that far, and a file that says so is damaged.
        if i32::try_from(size.0.max(size.1)).is_err() {
            return None;
        }
        let mut extensions = Owned::<Dictionary>::empty()?;
        let mut atoms = Owned::<Dictionary>::empty()?;
        let color = track.color.or_else(|| colors(atom.as_ref()?));
        let mut dolby = dolby(track);
        let mut known = None;
        if let Some(family) = Family::of(track.codec) {
            let sets = Sets::read(family, config, packet);
            if sets.known.marked {
                form = Form::Marked;
            }
            // The system reads the parameters itself. It finds colors, the shape of a
            // sample and fields there, which a container often leaves out. It would also
            // scale the pictures if the container had another size.
            if let Some(base) = sets.describe() {
                extensions = base.extensions()?;
                if !sets.recorded {
                    atom = None;
                    atoms = extensions
                        .inner(kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms)?;
                }
                size = base.size();
            } else if !sets.recorded && !sets.known.moved {
                return None;
            }
            // Without its layer, the system refuses what is ordinary HDR otherwise.
            dolby = dolby.filter(|_| track.dolby || sets.enhanced);
            known = Some(sets.known);
        }
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        if let Some((name, body)) = atom {
            put(&mut atoms, name, &body)?;
        }
        if let Some((name, body)) = dolby {
            put(&mut atoms, name, body)?;
        }
        extensions.set(
            &kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms,
            &atoms,
        );
        look(track, color, &mut extensions)?;
        Some(Self {
            description: Owned::<Description>::picture(code(codec), size, &extensions)?,
            form,
            known,
        })
    }

    /// Whether this description is wrong for a key picture. Live streams can change the
    /// size of their pictures with parameters that are only in the pictures.
    pub fn is_outdated(&self, packet: &[u8], fresh: bool) -> bool {
        self.known.as_ref().is_some_and(|known| {
            let main = known.units(packet).find(|unit| known.family.is_main(unit));
            main.map_or(fresh && known.moved, |main| {
                known.main.iter().all(|known| known != main)
            })
        })
    }

    /// Whether no other picture refers to this one, as far as it says so itself.
    pub fn is_spare(&self, packet: &[u8]) -> bool {
        let known = self.known.as_ref();
        known.is_some_and(|known| known.is_spare(packet))
    }
}

/// Another box of the track.
fn record<'a>(track: &'a Track, name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut all = track.records.iter();
    all.find(|(found, _)| found == name)
        .map(|(_, body)| &body[..])
}

/// Add a box with the configuration.
pub fn put(atoms: &mut Owned<Dictionary>, name: &[u8; 4], body: &[u8]) -> Option<()> {
    atoms.set(&text(std::str::from_utf8(name).ok()?)?, &data(body)?);
    Some(())
}

/// The record of Dolby Vision, for a decoder that can do something with it.
fn dolby(track: &Track) -> Option<(&[u8; 4], &[u8])> {
    let (name, body) = [b"dvcC", b"dvvC"]
        .into_iter()
        .find_map(|name| Some((name, record(track, name)?)))?;
    let profile = body.get(2)? >> 1;
    // Without Dolby Vision, the pictures of the others are ordinary HDR. Profile 7 has
    // a second layer that no decoder of Apple reads, so it plays as that.
    (track.dolby || matches!(profile, 8 | 10)).then_some((name, body))
}

/// What the pictures look like. The container is right if it differs from the pictures,
/// since a color can be corrected there without encoding again.
fn look(track: &Track, color: Option<[u16; 4]>, extensions: &mut Owned<Dictionary>) -> Option<()> {
    if let Some([primaries, transfer, matrix, full]) = color {
        let names = [
            (
                kCMFormatDescriptionExtension_ColorPrimaries,
                system::primaries(primaries),
            ),
            (
                kCMFormatDescriptionExtension_TransferFunction,
                system::transfer(transfer),
            ),
            (
                kCMFormatDescriptionExtension_YCbCrMatrix,
                system::matrix(matrix),
            ),
        ];
        for (name, value) in names {
            if let Some(value) = value {
                extensions.set(&name, &value);
            }
        }
        // Older boxes cannot tell, and then this is zero.
        if full != 0 {
            extensions.set(
                &kCMFormatDescriptionExtension_FullRangeVideo,
                &kCFBooleanTrue,
            );
        }
    }
    // Both boxes have the form that the system wants.
    for (name, box_name, size) in [
        (
            kCMFormatDescriptionExtension_MasteringDisplayColorVolume,
            b"mdcv",
            24,
        ),
        (
            kCMFormatDescriptionExtension_ContentLightLevelInfo,
            b"clli",
            4,
        ),
    ] {
        if let Some(body) = record(track, box_name).and_then(|body| body.get(..size)) {
            extensions.set(&name, &data(body)?);
        }
    }
    let (across, down) = track.aspect;
    // Readers call samples square if the file says nothing. The pictures can know better.
    let stated = across != down || record(track, b"pasp").is_some();
    if stated && across > 0 && down > 0 {
        numbers(
            extensions,
            kCMFormatDescriptionExtension_PixelAspectRatio,
            &[
                (
                    kCMFormatDescriptionKey_PixelAspectRatioHorizontalSpacing,
                    across.into(),
                ),
                (
                    kCMFormatDescriptionKey_PixelAspectRatioVerticalSpacing,
                    down.into(),
                ),
            ],
        )?;
    }
    if let Some([width, height, x, y]) = record(track, b"clap").and_then(aperture) {
        numbers(
            extensions,
            kCMFormatDescriptionExtension_CleanAperture,
            &[
                (kCMFormatDescriptionKey_CleanApertureWidth, width),
                (kCMFormatDescriptionKey_CleanApertureHeight, height),
                (kCMFormatDescriptionKey_CleanApertureHorizontalOffset, x),
                (kCMFormatDescriptionKey_CleanApertureVerticalOffset, y),
            ],
        )?;
    }
    Some(())
}

/// The colors in a configuration, for files without the box for them.
fn colors((name, body): &(&[u8; 4], Vec<u8>)) -> Option<[u16; 4]> {
    match (*name, &body[..]) {
        (b"av1C", config) => av1_colors(config),
        (b"vpcC", [_, _, _, _, _, _, shape, primaries, transfer, matrix, ..]) => {
            Some([*primaries, *transfer, *matrix, shape & 1].map(u16::from))
        }
        _ => None,
    }
}

fn numbers(
    extensions: &mut Owned<Dictionary>,
    name: Constant,
    values: &[(Constant, f64)],
) -> Option<()> {
    let mut inner = Owned::<Dictionary>::empty()?;
    for &(name, value) in values {
        inner.set(&name, &number(value)?);
    }
    extensions.set(&name, &inner);
    Some(())
}

/// Width, height and the distance of the middle, each as a fraction. None if it is empty.
fn aperture(clap: &[u8]) -> Option<[f64; 4]> {
    let mut values = [0.; 4];
    for (value, parts) in values.iter_mut().zip(clap.as_chunks::<8>().0) {
        let [a, b, c, d, rest @ ..] = *parts;
        let (over, under) = (i32::from_be_bytes([a, b, c, d]), u32::from_be_bytes(rest));
        if under == 0 {
            return None;
        }
        *value = f64::from(over) / f64::from(under);
    }
    (clap.len() >= 32 && values[0] > 0. && values[1] > 0.).then_some(values)
}

/// The headers of MPEG-4 video in front of the first picture.
fn head(packet: &[u8]) -> &[u8] {
    let picture = packet
        .windows(4)
        .position(|bytes| matches!(bytes, [0, 0, 1, 0xb3 | 0xb6]));
    &packet[..picture.unwrap_or(0)]
}

/// The configuration of VP9 from the header of an independent picture, for files that do
/// not have it.
fn vp9(packet: &[u8]) -> Option<Vec<u8>> {
    let mut bits = Bits::new(packet);
    if bits.take(2)? != 2 {
        return None;
    }
    let profile = bits.take(1)? | bits.take(1)? << 1;
    if profile == 3 {
        bits.at += 1;
    }
    // It is not a repetition, but an independent picture.
    if bits.take(2)? != 0 {
        return None;
    }
    bits.at += 2;
    if bits.take(24)? != 0x49_83_42 {
        return None;
    }
    let depth = if profile < 2 {
        8
    } else {
        10 + 2 * bits.take(1)?
    };
    const RGB: u32 = 7;
    let (full, chroma) = if bits.take(3)? == RGB {
        (1, 3)
    } else {
        let full = bits.take(1)?;
        // Colors for each column, and for each line.
        let chroma = match profile & 1 {
            0 => 1,
            _ => match bits.take(2)? {
                0b00 => 3,
                0b10 => 2,
                _ => return None,
            },
        };
        (full, chroma)
    };
    let shape = (depth << 4 | chroma << 1 | full) as u8;
    // No level, and no colors that a player must know.
    Some(vec![1, 0, 0, 0, profile as u8, 0, shape, 2, 2, 2, 0, 0])
}

/// What tells the parameters of a track from other ones.
struct Known {
    family: Family,
    /// How many bytes state the length of a unit in a packet.
    width: usize,
    /// How many layers of time the pictures have in HEVC, or zero if nobody says so.
    layers: u8,
    /// Whether packets have start codes in place of lengths.
    marked: bool,
    /// The parameters with the size of the pictures.
    main: Vec<Vec<u8>>,
    /// Whether they took the place of others in the record of the container, which count
    /// again for whoever goes back.
    moved: bool,
}

impl Known {
    /// The units of a picture.
    fn units<'a>(&self, packet: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
        let marks = self.marked.then(|| marks(packet).map(|unit| &packet[unit]));
        let lengths = (!self.marked).then(|| lengths(packet, self.width));
        let marks = marks.into_iter().flatten();
        marks.chain(lengths.into_iter().flatten())
    }

    fn is_spare(&self, packet: &[u8]) -> bool {
        let family = self.family;
        let mut parts = self.units(packet).filter(|unit| family.is_picture(unit));
        let is_spare = |unit: &[u8]| match family {
            Family::Avc => unit[0] >> 5 & 3 == 0,
            // The kind only speaks of its own layer, and higher ones can refer to it all the
            // same. The number of a layer begins at one here.
            Family::Hevc => {
                let kind = family.kind(unit);
                kind < 15 && kind.is_multiple_of(2) && unit[1] & 7 == self.layers
            }
        };
        parts.next().is_some_and(is_spare) && parts.all(is_spare)
    }
}

/// The parameters of H.264 and HEVC.
struct Sets<'a> {
    known: Known,
    units: Vec<&'a [u8]>,
    /// Whether the ones in the record of the container count.
    recorded: bool,
    /// Whether the pictures have the layer of Dolby Vision.
    enhanced: bool,
}

/// More of them than any stream has.
const MOST: usize = 64;

impl<'a> Sets<'a> {
    fn read(family: Family, config: &'a [u8], packet: &'a [u8]) -> Self {
        let marked = matches!(config, [] | [0, 0, 1, ..] | [0, 0, 0, 1, ..]);
        let (width, mut units) = match family {
            _ if marked => (4, marks(config).map(|unit| &config[unit]).collect()),
            Family::Avc => avc(config),
            Family::Hevc => hevc(config),
        };
        let mut known = Known {
            family,
            width,
            layers: match config.get(21) {
                Some(byte) if !marked => byte >> 3 & 7,
                _ => 0,
            },
            marked,
            main: Vec::new(),
            moved: false,
        };
        units.retain(|unit| family.wants(unit));
        let mut found: Vec<_> = known.units(packet).collect();
        let enhanced = family == Family::Hevc && found.iter().any(|unit| family.kind(unit) == 62);
        found.retain(|unit| family.wants(unit));
        found.truncate(MOST);
        // Some streams have them only in the pictures, or change them there.
        let main = |units: &[&'a [u8]]| units.iter().copied().find(|unit| family.is_main(unit));
        let there = !marked && main(&units).is_some();
        let recorded = there && main(&found).is_none_or(|main| units.contains(&main));
        known.moved = there && !recorded;
        if recorded {
            found.retain(|unit| !family.is_set(unit));
        }
        let kinds: Vec<_> = found.iter().map(|unit| family.kind(unit)).collect();
        units.retain(|unit| !family.is_set(unit) || !kinds.contains(&family.kind(unit)));
        units.truncate(MOST);
        units.extend(found);
        let main = units.iter().filter(|unit| family.is_main(unit));
        known.main = main.map(|unit| unit.to_vec()).collect();
        Self {
            known,
            units,
            recorded,
            enhanced,
        }
    }

    fn describe(&self) -> Option<Owned<Description>> {
        let Known { family, width, .. } = self.known;
        let made = Owned::<Description>::parameters(family, &self.units, width);
        made.or_else(|| {
            // A damaged message does not cost the rest.
            let sets = self.units.iter().copied();
            let sets: Vec<_> = sets.filter(|unit| family.is_set(unit)).collect();
            Owned::<Description>::parameters(family, &sets, width)
        })
    }
}

impl Family {
    fn of(codec: &str) -> Option<Self> {
        match codec {
            "h264" => Some(Self::Avc),
            "hevc" => Some(Self::Hevc),
            _ => None,
        }
    }

    fn kind(self, unit: &[u8]) -> u8 {
        match (self, unit) {
            (Self::Avc, [first, _, ..]) => first & 31,
            (Self::Hevc, [first, _, _, ..]) => first >> 1 & 63,
            _ => 0,
        }
    }

    /// Whether it is a part of a picture.
    fn is_picture(self, unit: &[u8]) -> bool {
        match self {
            Self::Avc => matches!(self.kind(unit), 1..=5),
            Self::Hevc => unit.len() > 2 && self.kind(unit) < 32,
        }
    }

    fn is_set(self, unit: &[u8]) -> bool {
        match self {
            Self::Avc => matches!(self.kind(unit), 7 | 8),
            Self::Hevc => matches!(self.kind(unit), 32..=34),
        }
    }

    /// Whether it is the one with the size of the pictures.
    fn is_main(self, unit: &[u8]) -> bool {
        match self {
            Self::Avc => self.kind(unit) == 7,
            Self::Hevc => self.kind(unit) == 33,
        }
    }

    /// Whether it says how to decode or how to show the pictures: a set, or for HEVC
    /// messages, which can be about the brightness of the display and of the pictures.
    fn wants(self, unit: &[u8]) -> bool {
        self.is_set(unit) || (self == Self::Hevc && self.kind(unit) == 39)
    }
}

// Bytes with a length of two bytes in front.
fn short<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let size = rest.split_off(..2)?;
    rest.split_off(..usize::from(u16::from_be_bytes([size[0], size[1]])))
}

// Length size and parameters of an `avcC` record.
fn avc(config: &[u8]) -> (usize, Vec<&[u8]>) {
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
    (width, units)
}

// The same of an `hvcC` record.
fn hevc(config: &[u8]) -> (usize, Vec<&[u8]>) {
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
    (width, units)
}

/// The units of a picture that states their lengths.
fn lengths(mut rest: &[u8], width: usize) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let size = rest.split_off(..width)?;
        let size = size
            .iter()
            .fold(0, |sum, &byte| sum << 8 | usize::from(byte));
        rest.split_off(..size)
    })
}

/// Where the units of a picture lie between start codes. Zeros behind a unit are not a
/// part of it.
pub fn marks(bytes: &[u8]) -> impl Iterator<Item = Range<usize>> {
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
                return Some(start..start + last + 1);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_says_whether_another_one_refers_to_it() {
        let is_spare = |family, layers, units: &[[u8; 3]]| {
            let known = Known {
                family,
                width: 4,
                layers,
                marked: false,
                main: Vec::new(),
                moved: false,
            };
            let sized = units.iter().map(|unit| [&[0, 0, 0, 3], &unit[..]].concat());
            known.is_spare(&sized.collect::<Vec<_>>().concat())
        };
        // Whatever the message in front of a picture says about itself.
        assert!(is_spare(Family::Avc, 0, &[[0x06, 5, 1], [0x01, 1, 1]]));
        assert!(!is_spare(Family::Avc, 0, &[[0x06, 5, 1], [0x41, 1, 1]]));
        assert!(!is_spare(Family::Avc, 0, &[[0x01, 1, 1], [0x21, 1, 1]]));
        assert!(!is_spare(Family::Avc, 0, &[[0x65, 1, 1]]));
        assert!(!is_spare(Family::Avc, 0, &[[0x06, 5, 1]]));
        // Only the even kinds are spare, and only in the highest layer.
        for (kind, layer, layers, expected) in [
            (0, 1, 1, true),
            (1, 1, 1, false),
            (8, 1, 1, true),
            (9, 1, 1, false),
            (0, 1, 2, false),
            (2, 2, 2, true),
            (0, 1, 0, false),
            (20, 1, 1, false),
        ] {
            let unit = [[kind << 1, layer, 1]];
            assert_eq!(is_spare(Family::Hevc, layers, &unit), expected, "{kind}");
        }
    }
}
