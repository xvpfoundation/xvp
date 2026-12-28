//! What this device decodes.
//!
//! The system has no list of the pictures that it decodes, but it tells whether it has a
//! decoder for a description. So a small description is made up for each kind of
//! pictures that a MIME type can name, and each kind is tried only once. Nobody waits for
//! the kinds that every device plays.

use super::{
    bits::Writer,
    descriptor,
    picture::put,
    sound::samples,
    system::{self, Description, Dictionary, Family, Owned, code},
};
use std::sync::{LazyLock, Mutex, Once, PoisonError};

/// Whether the system decodes everything that a MIME type names. For one codec, its name
/// alone is enough, as a MIME type or FFmpeg spells it.
pub fn decodes(mime: &str) -> bool {
    let codecs = match mime.split_once("codecs=") {
        // There is no reader for segments of WebM.
        Some((kind, _)) if kind.contains("/webm") => return false,
        Some((_, codecs)) => codecs.trim_matches(['"', ' ']),
        // Nobody can tell before the first segment is here.
        None if matches!(mime, "video/mp4" | "audio/mp4") => return true,
        None => mime,
    };
    codecs.split(',').all(|codec| plays(codec.trim()))
}

/// Ask for the usual codecs once, before anybody has to wait for it. The first answer of
/// the system takes as long as a small download.
pub fn ask_ahead() {
    static ASKED: Once = Once::new();
    ASKED.call_once(|| {
        // A trial also gets the system ready for the pictures that everybody plays.
        let ask = || {
            for codec in ["avc1.640028", "hvc1.2.4.L153"] {
                Pictures::named(codec).map(Pictures::has_decoder);
            }
            plays("mp4a.40.2")
        };
        // Without the thread, whoever needs an answer waits for it.
        let asked = std::thread::Builder::new().name("XVP codecs".into());
        drop(asked.spawn(ask));
    });
}

fn plays(codec: &str) -> bool {
    if let Some(sound) = sound(codec) {
        static KNOWN: LazyLock<Vec<u32>> = LazyLock::new(system::sounds);
        return KNOWN.contains(&code(sound));
    }
    samples(codec).is_some() || Pictures::named(codec).is_some_and(Pictures::plays)
}

/// What the system calls a codec of sound.
fn sound(codec: &str) -> Option<&'static [u8; 4]> {
    Some(match codec {
        "aac" | "mp4a.40.2" | "mp4a.40.02" | "mp4a.67" => b"aac ",
        "mp4a.40.5" | "mp4a.40.05" => b"aach",
        "mp4a.40.29" => b"aacp",
        "mp4a.40.39" => b"aace",
        "ac3" | "ac-3" | "mp4a.a5" | "mp4a.A5" => b"ac-3",
        "eac3" | "ec-3" | "mp4a.a6" | "mp4a.A6" => b"ec-3",
        "mp3" | "mp4a.40.34" | "mp4a.69" | "mp4a.6B" | "mp4a.6b" => b".mp3",
        "mp2" => b".mp2",
        "mp1" => b".mp1",
        "alac" => b"alac",
        "flac" | "fLaC" => b"flac",
        "opus" | "Opus" => b"opus",
        "vorbis" => b"vorb",
        _ => return None,
    })
}

/// How many colors a picture has for its brightness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Chroma {
    None,
    Quarter,
    Half,
    Full,
}

/// Pictures that a decoder takes or refuses together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    chroma: Chroma,
    /// Bits per sample.
    depth: u8,
    /// The largest pictures that a level is meant for.
    size: (u16, u16),
}

const HD: (u16, u16) = (1920, 1088);
const UHD: (u16, u16) = (4096, 2176);
const HUGE: (u16, u16) = (8192, 4320);

/// The kinds of pictures that a MIME type tells apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pictures {
    Avc(u8, Shape),
    Hevc(Shape),
    Vp9(u8, Shape),
    /// The main profile, which is all that a decoder in hardware knows.
    Av1,
    /// These have no name of their own in a trial, so the device answers for all of
    /// them.
    Device([u8; 4]),
    /// Whether they are the simple kind, without pictures between two others.
    Mpeg4(bool),
    /// What needs no configuration.
    Bare([u8; 4]),
}

impl Pictures {
    fn named(codec: &str) -> Option<Self> {
        let mut parts = codec.split('.');
        let name = parts.next()?;
        let parts: Vec<_> = parts.collect();
        match name {
            "avc1" | "avc3" => Self::avc(&parts),
            "hvc1" | "hev1" => Self::hevc(&parts),
            "vp09" => Self::vp9(&parts),
            "av01" => Self::av1(&parts),
            // Profile 5 has colors of its own. The others are HEVC for everybody, and
            // look right without Dolby Vision.
            "dvh1" | "dvhe" => match *parts.first()? {
                "05" => Some(Self::Device(*b"dvh1")),
                "04" | "07" | "08" => Self::hevc(&["2", "4", "L153"]),
                _ => None,
            },
            "dav1" => Some(Self::Device(*b"dav1")),
            "mp4v" => match *parts.first()? {
                "20" => {
                    let level: u8 = parts.get(1)?.parse().ok()?;
                    Some(Self::Mpeg4(matches!(level, 1..=9)))
                }
                "60" | "61" => Some(Self::Bare(*b"mp2v")),
                "6A" | "6a" => Some(Self::Bare(*b"mp1v")),
                _ => None,
            },
            "h264" => Self::avc(&["640033"]),
            "hevc" => Self::hevc(&["1", "6", "L153"]),
            "vp9" => Self::vp9(&["00", "50", "08"]),
            "av1" => Self::av1(&["0", "08M", "08"]),
            // Not every file says which kind it is.
            "mpeg4" => Some(Self::Mpeg4(false)),
            "mpeg2video" => Some(Self::Bare(*b"mp2v")),
            "mpeg1video" => Some(Self::Bare(*b"mp1v")),
            // With the coding and the sampling: the decoder only takes the first kind of
            // coding, with a single sample for each color in a block.
            "mjpeg" => matches!(
                parts[..],
                [] | ["C0", "11"] | ["C0", "11" | "21" | "22" | "41", "11", "11"]
            )
            .then_some(Self::Bare(*b"jpeg")),
            "prores" => Some(Self::Bare(*b"ap4h")),
            "apco" | "apcs" | "apcn" | "apch" | "ap4h" | "ap4x" => {
                Some(Self::Bare(name.as_bytes().try_into().ok()?))
            }
            _ => None,
        }
    }

    fn avc(parts: &[&str]) -> Option<Self> {
        let (profile, level) = match *parts {
            // Three numbers of two digits each: profile, constraints and level.
            [name] if name.len() == 6 => {
                let name = u32::from_str_radix(name, 16).ok()?;
                ((name >> 16) as u8, name as u8)
            }
            // Before there was a standard.
            [profile, level] => (profile.parse().ok()?, level.parse().ok()?),
            _ => return None,
        };
        let (chroma, depth) = match profile {
            66 | 77 | 100 => (Chroma::Quarter, 8),
            110 => (Chroma::Quarter, 10),
            122 => (Chroma::Half, 10),
            244 => (Chroma::Full, 10),
            _ => return None,
        };
        let size = match level {
            0..50 => HD,
            50..60 => UHD,
            _ => HUGE,
        };
        Some(Self::Avc(
            profile,
            Shape {
                chroma,
                depth,
                size,
            },
        ))
    }

    fn hevc(parts: &[&str]) -> Option<Self> {
        let [profile, _, level, limits @ ..] = parts else {
            return None;
        };
        let (chroma, depth) = match *profile {
            "1" => (Chroma::Quarter, 8),
            "2" => (Chroma::Quarter, 10),
            // The kinds of this profile only differ in what they promise not to use.
            "4" => {
                let limit = |at: usize| match limits.get(at) {
                    Some(byte) => u8::from_str_radix(byte, 16).ok(),
                    None => Some(0),
                };
                let (first, second) = (limit(0)?, limit(1)?);
                let depth = match first >> 1 & 7 {
                    bits if bits & 1 == 1 => 8,
                    bits if bits & 2 == 2 => 10,
                    4 => 12,
                    _ => return None,
                };
                let chroma = match (second >> 6, first & 1) {
                    (bits, _) if bits & 1 == 1 => Chroma::None,
                    (2, _) => Chroma::Quarter,
                    (_, 1) => Chroma::Half,
                    _ => Chroma::Full,
                };
                (chroma, depth)
            }
            _ => return None,
        };
        // Thirty times the level, after the tier.
        let size = match level.get(1..)?.parse::<u8>().ok()? {
            0..150 => HD,
            150..180 => UHD,
            _ => HUGE,
        };
        Some(Self::Hevc(Shape {
            chroma,
            depth,
            size,
        }))
    }

    fn vp9(parts: &[&str]) -> Option<Self> {
        let [profile, level, depth, rest @ ..] = parts else {
            return None;
        };
        let profile = profile.parse().ok()?;
        let depth = depth.parse().ok()?;
        let chroma = match (profile, rest.first()) {
            (0 | 2, _) => Chroma::Quarter,
            (1 | 3, Some(&"02")) => Chroma::Half,
            (1 | 3, _) => Chroma::Full,
            _ => return None,
        };
        let size = match level.parse::<u8>().ok()? {
            0..50 => HD,
            50..60 => UHD,
            _ => HUGE,
        };
        Some(Self::Vp9(
            profile,
            Shape {
                chroma,
                depth,
                size,
            },
        ))
    }

    fn av1(parts: &[&str]) -> Option<Self> {
        let [profile, _, depth, ..] = parts else {
            return None;
        };
        let main = *profile == "0" && matches!(*depth, "08" | "10");
        main.then_some(Self::Av1)
    }

    fn plays(self) -> bool {
        self.is_common() || self.has_decoder()
    }

    /// Whether every device with a system that the SDK supports plays them. If one does not
    /// after all, the output says so.
    fn is_common(self) -> bool {
        match self {
            Self::Avc(profile, shape) => profile <= 100 && shape.size == HD,
            Self::Hevc(shape) => {
                shape.chroma == Chroma::Quarter && shape.depth <= 10 && shape.size == HD
            }
            _ => false,
        }
    }

    /// The first answer for each kind takes a while.
    fn has_decoder(self) -> bool {
        static KNOWN: Mutex<Vec<(Pictures, bool)>> = Mutex::new(Vec::new());
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, answer)) = known.iter().find(|(pictures, _)| *pictures == self) {
            return *answer;
        }
        let answer = match self {
            // A virtual Mac has the word of its host, but not the decoder.
            Self::Av1 => {
                prepare();
                system::has_hardware(code(b"av01"))
                    && self
                        .description()
                        .is_some_and(|it| !system::lacks_decoder(&it))
            }
            Self::Device(codec) => system::has_hardware(code(&codec)),
            _ => self
                .description()
                .is_some_and(|it| system::has_decoder(&it)),
        };
        known.push((self, answer));
        answer
    }

    /// What such a track would have.
    fn description(self) -> Option<Owned<Description>> {
        let (codec, name, body, (width, height)) = match self {
            Self::Avc(profile, shape) => {
                return Owned::<Description>::parameters(
                    Family::Avc,
                    &[&avc(profile, shape), &AVC_PICTURE],
                    4,
                );
            }
            Self::Hevc(shape) => {
                let [stream, sequence] = hevc(shape);
                return Owned::<Description>::parameters(
                    Family::Hevc,
                    &[&stream, &sequence, &HEVC_PICTURE],
                    4,
                );
            }
            Self::Vp9(profile, shape) => {
                prepare();
                let chroma = match shape.chroma {
                    Chroma::Half => 2,
                    Chroma::Full => 3,
                    _ => 1,
                };
                let bits = shape.depth << 4 | chroma << 1;
                (
                    b"vp09",
                    b"vpcC",
                    vec![1, 0, 0, 0, profile, 0, bits, 2, 2, 2, 0, 0],
                    shape.size,
                )
            }
            Self::Av1 => (b"av01", b"av1C", AV1.to_vec(), (1920, 1080)),
            Self::Mpeg4(simple) => {
                let stream = descriptor::stream(0x20, 4, MPEG4[usize::from(!simple)]);
                (
                    b"mp4v",
                    b"esds",
                    [&[0; 4], &stream[..]].concat(),
                    (320, 180),
                )
            }
            Self::Bare(codec) | Self::Device(codec) => {
                return Owned::<Description>::picture(
                    code(&codec),
                    (1920, 1080),
                    &Owned::<Dictionary>::empty()?,
                );
            }
        };
        let mut atoms = Owned::<Dictionary>::empty()?;
        put(&mut atoms, name, &body)?;
        let mut extensions = Owned::<Dictionary>::empty()?;
        extensions.set(
            &system::kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms,
            &atoms,
        );
        Owned::<Description>::picture(code(codec), (width.into(), height.into()), &extensions)
    }
}

/// Ask for the decoders that applications only get if they want them. They count for
/// the whole process.
pub fn prepare() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for codec in [b"vp09", b"av01"] {
            system::register(code(codec));
        }
    });
}

/// The record of a stream in AV1 with 1920 by 1080 pictures of eight bits.
const AV1: [u8; 18] = [
    0x81, 8, 0x0c, 0, 0x0a, 0x0c, 2, 0, 0, 0x42, 0x95, 0x5d, 0xfe, 0x1b, 0x80, 0x5f, 0, 8,
];

/// How to read a picture in H.264: the plainest way there is.
const AVC_PICTURE: [u8; 4] = [0x68, 0xce, 0x38, 0x80];
/// The same in HEVC.
const HEVC_PICTURE: [u8; 6] = [0x44, 1, 0xc1, 0x73, 0xc0, 0x89];

/// The parameters of a sequence in H.264.
fn avc(profile: u8, shape: Shape) -> Vec<u8> {
    let mut out = Writer::default();
    for byte in [0x67, profile, 0, 62] {
        out.put(byte.into(), 8);
    }
    out.count(0);
    if profile >= 100 {
        format(&mut out, shape.chroma);
        depth(&mut out, shape.depth);
        out.put(0, 2); // Neither lossless nor with matrices of its own.
    }
    out.count(0);
    out.count(2); // Pictures are shown in the order of decoding.
    out.count(1); // Each can refer to one other.
    out.put(0, 1);
    out.count(u32::from(shape.size.0) / 16 - 1);
    out.count(u32::from(shape.size.1) / 16 - 1);
    // Whole pictures, and nothing about how to cut or show them.
    out.put(0b11001, 5);
    escape(&out.bytes)
}

/// The parameters of a stream and of a sequence in HEVC.
fn hevc(shape: Shape) -> [Vec<u8>; 2] {
    let mut stream = Writer::default();
    stream.put(0x4001, 16);
    stream.put(0x0c01, 16); // One layer, and any picture can be left out.
    stream.put(0xffff, 16);
    promise(&mut stream, shape);
    stream.put(1, 1);
    for buffers in [0, 0, 0] {
        stream.count(buffers);
    }
    stream.put(0, 6);
    stream.count(0);
    stream.put(0b001, 3);

    let mut sequence = Writer::default();
    sequence.put(0x4201, 16);
    sequence.put(1, 8);
    promise(&mut sequence, shape);
    sequence.count(0);
    format(&mut sequence, shape.chroma);
    sequence.count(shape.size.0.into());
    sequence.count(shape.size.1.into());
    sequence.put(0, 1);
    depth(&mut sequence, shape.depth);
    sequence.count(4);
    sequence.put(1, 1);
    for buffers in [0, 0, 0] {
        sequence.count(buffers);
    }
    // Blocks from 8 to 64 samples, and transforms from 4 to 32.
    for size in [0, 3, 0, 3, 0, 0] {
        sequence.count(size);
    }
    sequence.put(0, 4);
    sequence.count(0);
    // No other tools, and nothing about how to show it.
    sequence.put(0b000001, 6);
    [stream, sequence].map(|out| escape(&out.bytes))
}

/// The profile and the level in HEVC.
fn promise(out: &mut Writer, shape: Shape) {
    let (profile, compatible) = match (shape.chroma, shape.depth) {
        (Chroma::Quarter, 8) => (1, 0b011),
        (Chroma::Quarter, 10) => (2, 0b001),
        _ => (4, 0),
    };
    out.put(profile, 8);
    out.put(compatible << 29 | 1 << (31 - profile), 32);
    out.put(0b1001, 4);
    if profile == 4 {
        for most in [12, 10, 8] {
            out.put((shape.depth <= most).into(), 1);
        }
        out.put((shape.chroma != Chroma::Full).into(), 1);
        out.put((shape.chroma < Chroma::Half).into(), 1);
        out.put((shape.chroma == Chroma::None).into(), 1);
        out.put(0b001, 3);
    } else {
        out.put(0, 9);
    }
    out.put(0, 32);
    out.put(0, 3);
    out.put(186, 8);
}

fn format(out: &mut Writer, chroma: Chroma) {
    out.count(chroma as u32);
    if chroma == Chroma::Full {
        out.put(0, 1);
    }
}

// The one of brightness and the one of colors.
fn depth(out: &mut Writer, depth: u8) {
    out.count(u32::from(depth) - 8);
    out.count(u32::from(depth) - 8);
}

/// Nothing in a unit may look like a start code, so a three comes in between.
fn escape(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    for &byte in bytes {
        if byte <= 3 && out.ends_with(&[0, 0]) {
            out.push(3);
        }
        out.push(byte);
    }
    out
}

/// The headers of MPEG-4 video of 320 by 180 samples: the simple profile, and the
/// advanced one with pictures between two others.
const MPEG4: [&[u8]; 2] = [
    &[
        0, 0, 1, 0xb0, 1, 0, 0, 1, 0xb5, 0x89, 0x13, 0, 0, 1, 0, 0, 0, 1, 0x20, 0, 0xc4, 0x8d,
        0x88, 0, 0xc5, 0x0a, 4, 0x16, 0x94, 0x43,
    ],
    &[
        0, 0, 1, 0xb0, 0xf1, 0, 0, 1, 0xb5, 0xa9, 0x13, 0, 0, 1, 0, 0, 0, 1, 0x20, 8, 0xd4, 0x8d,
        8, 0, 0xc5, 0x0a, 4, 0x16, 0x94, 0x10, 0x3f,
    ],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_apple_device_plays_the_common_formats() {
        for mime in [
            "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
            "video/mp4; codecs=\"hvc1.1.6.L120.90,ec-3\"",
            "audio/mp4; codecs=\"mp4a.40.29\"",
            "avc1.66.30",
            "avc3.42E01E",
            "hev1.2.4.L153.B0",
            "h264",
            "hevc",
            "aac",
            "mp4a.40.5",
            "ac-3",
            "mp3",
            "alac",
            "fLaC",
            "Opus",
            "pcm_s24le",
            "pcm_alaw",
            "pcm_f64be",
            "video/mp4",
        ] {
            assert!(decodes(mime), "{mime}");
        }
    }

    #[test]
    fn the_system_has_what_is_promised_without_asking() {
        for (codec, is_common) in [
            ("avc1.42E01E", true),
            ("avc1.4D401F", true),
            ("avc1.64002A", true),
            ("hvc1.1.6.L120.90", true),
            ("hvc1.2.4.L123.B0", true),
            // Not every device decodes these.
            ("avc1.640033", false),
            ("avc1.6E0028", false),
            ("hvc1.2.4.L153.B0", false),
            ("hvc1.4.10.L60.9D.08", false),
            ("vp09.00.40.08", false),
            ("av01.0.08M.08", false),
        ] {
            let pictures = Pictures::named(codec).expect("a codec");
            assert_eq!(pictures.is_common(), is_common, "{codec}");
            assert!(!is_common || pictures.has_decoder(), "{codec}");
        }
    }

    #[test]
    fn what_no_apple_device_plays_is_refused() {
        for mime in [
            "",
            "nonsense",
            "text/plain",
            "video/mp4; codecs=\"avc1.64001F, dtsc\"",
            "video/mp4; codecs=\"\"",
            "video/mp4; codecs=\"avc1.64001F,\"",
            "video/webm; codecs=\"vp09.00.10.08\"",
            "pcm_dvd",
            "dts",
            "truehd",
            "ac-4",
            "vp8",
            "av01.2.08M.12",
            "avc1",
            "avc1.",
            "avc1.zzzzzz",
            "avc1.640028.1.2",
            "hvc1.1",
            "hvc1.1.6.L",
            "hvc1.1.6.Lä",
            "hvc1.4.10.L120.zz",
            "vp09.00.10",
            "vp09.9.10.08",
            "vp09.00.10.300",
            "dvh1",
            "mp4v.20",
            "mjpeg.C2.22.11.11",
            "mjpeg.C0.22.12.12",
            "mjpeg.C0.R.G.B",
        ] {
            assert!(!decodes(mime), "{mime}");
        }
    }

    #[test]
    fn a_name_tells_the_shape_of_the_pictures() {
        let shape = |codec| match Pictures::named(codec) {
            Some(Pictures::Avc(_, shape) | Pictures::Hevc(shape) | Pictures::Vp9(_, shape)) => {
                Some((shape.chroma, shape.depth, shape.size))
            }
            _ => None,
        };
        use Chroma::{Full, Half, None as Gray, Quarter};
        for (codec, expected) in [
            ("avc1.64001F", (Quarter, 8, HD)),
            ("avc1.6E0033", (Quarter, 10, UHD)),
            ("avc1.7A003E", (Half, 10, HUGE)),
            ("hvc1.2.4.H183.B0", (Quarter, 10, HUGE)),
            // As x265 has them for clips of each kind.
            ("hvc1.4.10.L60.99.88", (Quarter, 12, HD)),
            ("hvc1.4.10.L60.9D.08", (Half, 10, HD)),
            ("hvc1.4.10.L60.9E.08", (Full, 8, HD)),
            ("hvc1.4.10.L60.98.08", (Full, 12, HD)),
            ("hvc1.4.10.L60.9F.C8", (Gray, 8, HD)),
            ("vp09.02.51.10", (Quarter, 10, UHD)),
            ("vp09.03.10.12.02", (Half, 12, HD)),
        ] {
            assert_eq!(shape(codec), Some(expected), "{codec}");
        }
    }

    #[test]
    fn the_system_understands_the_parameters_that_are_made_up() {
        for chroma in [Chroma::None, Chroma::Quarter, Chroma::Half, Chroma::Full] {
            for depth in [8, 10, 12] {
                for size in [HD, UHD, HUGE] {
                    let shape = Shape {
                        chroma,
                        depth,
                        size,
                    };
                    let mut all = vec![Pictures::Hevc(shape)];
                    if depth < 12 {
                        all.push(Pictures::Avc(244, shape));
                    }
                    for pictures in all {
                        let made = pictures.description().map(|made| made.size());
                        let expected = (size.0.into(), size.1.into());
                        assert_eq!(made, Some(expected), "{pictures:?}");
                    }
                }
            }
        }
    }
}
