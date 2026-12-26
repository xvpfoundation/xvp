//! What FFmpeg says about a track, in the terms of our own readers, and the way back.
//!
//! A decoder of the device wants to have what our readers give it, so a track looks the same
//! whoever found it. The decoders of FFmpeg want to know more, such as how many bytes of the
//! sound belong together. That travels in a record of the track, [`Needs::NAME`].

use super::{file::Found, table};
use crate::track::alac;
use xvp_core::{
    display::Orientation,
    file::{Kind, Track},
};

/// What a decoder of FFmpeg has to know besides the track. The numbers are the ones of
/// FFmpeg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    /// The letters that the file has for the codec, with the first one in the lowest byte.
    pub tag: u32,
    pub profile: i32,
    pub level: i32,
    pub block: i32,
    pub frame: i32,
    pub coded_bits: i32,
    pub raw_bits: i32,
    pub bit_rate: i64,
    pub speakers: u64,
    /// The configuration, if it is another one than that of the track.
    pub config: Option<Vec<u8>>,
}

/// The same number as in FFmpeg.
const UNKNOWN: i32 = -99;

impl Default for Needs {
    fn default() -> Self {
        Self {
            tag: 0,
            profile: UNKNOWN,
            level: UNKNOWN,
            block: 0,
            frame: 0,
            coded_bits: 0,
            raw_bits: 0,
            bit_rate: 0,
            speakers: 0,
            config: None,
        }
    }
}

impl Needs {
    /// The name of the record.
    pub const NAME: [u8; 4] = *b"ffmp";

    /// What the decoders need for a track, whoever found it.
    pub fn of(track: &Track) -> Self {
        let mut records = track.records.iter();
        let record = records.find(|(name, _)| *name == Self::NAME);
        if let Some(needs) = record.and_then(|(_, record)| Self::read(record)) {
            return needs;
        }
        // One of our readers found it.
        let mut needs = Self {
            profile: track.profile,
            level: track.level,
            ..Self::default()
        };
        match (track.codec, &track.config[..]) {
            // Here the configuration only has the name of the kind.
            ("prores", &[a, b, c, d]) => {
                needs.tag = u32::from_le_bytes([a, b, c, d]);
                needs.config = Some(Vec::new());
            }
            // This is the start of the first picture, and it comes again with that one.
            ("mjpeg", _) => needs.config = Some(Vec::new()),
            // FFmpeg wants to have the whole box.
            ("alac", _) => {
                let cookie = alac(track).filter(|cookie| cookie.len() == 24);
                needs.config =
                    cookie.map(|cookie| [&b"\0\0\0\x24alac\0\0\0\0"[..], &cookie].concat());
            }
            _ => {}
        }
        needs
    }

    fn write(&self) -> Vec<u8> {
        let small = [
            self.tag.cast_signed(),
            self.profile,
            self.level,
            self.block,
            self.frame,
            self.coded_bits,
            self.raw_bits,
            self.config.is_some().into(),
        ];
        let mut record: Vec<u8> = small.into_iter().flat_map(i32::to_le_bytes).collect();
        record.extend(self.bit_rate.to_le_bytes());
        record.extend(self.speakers.to_le_bytes());
        record.extend(self.config.iter().flatten());
        record
    }

    fn read(record: &[u8]) -> Option<Self> {
        let (small, rest) = record.split_first_chunk::<32>()?;
        let (small, _) = small.as_chunks();
        let small: Vec<_> = small.iter().map(|four| i32::from_le_bytes(*four)).collect();
        let &[
            tag,
            profile,
            level,
            block,
            frame,
            coded_bits,
            raw_bits,
            has_config,
        ] = &small[..]
        else {
            return None;
        };
        let (bit_rate, rest) = rest.split_first_chunk()?;
        let (speakers, config) = rest.split_first_chunk()?;
        Some(Self {
            tag: tag.cast_unsigned(),
            profile,
            level,
            block,
            frame,
            coded_bits,
            raw_bits,
            bit_rate: i64::from_le_bytes(*bit_rate),
            speakers: u64::from_le_bytes(*speakers),
            config: (has_config != 0).then(|| config.to_vec()),
        })
    }
}

/// A track as our own readers describe it.
pub fn track(found: Found) -> Track {
    let (about, format) = (&found.about, &found.about.format);
    let kind = match about.kind {
        table::VIDEO => Kind::Video,
        table::AUDIO => Kind::Audio,
        table::TEXT => Kind::Text,
        _ => Kind::Other,
    };
    let positive = |number: i32| u32::try_from(number).ok().filter(|number| *number > 0);
    let pair = |[one, two]: [i32; 2]| Some((positive(one)?, positive(two)?));
    let (grain, scale) = pair(about.tick).unwrap_or((1, 1_000_000));
    let mut track = Track::new(kind, scale);
    track.grain = grain;
    track.language = found.language;
    track.title = found.title;
    track.enabled = about.flags & table::DEFAULT != 0;
    track.forced = about.flags & table::FORCED != 0;
    track.description = about.flags & table::DESCRIPTION != 0;
    if kind == Kind::Other {
        return track;
    }
    track.codec = found.codec;
    track.profile = format.profile;
    track.level = format.level;
    if kind == Kind::Text {
        track.config = found.config;
        // Those of a DVD are pictures on a screen of this size.
        track.width = positive(format.width).unwrap_or(0);
        track.height = positive(format.height).unwrap_or(0);
        return track;
    }
    if kind == Kind::Video {
        track.width = positive(format.width).unwrap_or(0);
        track.height = positive(format.height).unwrap_or(0);
        let orientation = orientation(about.matrix);
        track.rotation = orientation.rotation();
        track.mirrored = orientation.mirrored;
        track.aspect = pair(about.aspect).unwrap_or((0, 0));
        let rate = pair(about.rate).map_or(0., |(count, time)| f64::from(count) / f64::from(time));
        // Some formats only know how fine their clock is.
        track.rate = if rate <= 300. { rate } else { 0. };
        track.color = colors(format.colors);
        dolby(&mut track, about.dolby);
    } else {
        track.sample_rate = positive(format.sample_rate).unwrap_or(0);
        track.channels = positive(format.channels).unwrap_or(0);
    }
    let config = shared(track.codec, format.tag, &found.config);
    let needs = Needs {
        tag: format.tag,
        profile: format.profile,
        level: format.level,
        block: format.block,
        frame: format.frame,
        coded_bits: format.coded_bits,
        raw_bits: format.raw_bits,
        bit_rate: format.bit_rate,
        speakers: format.speakers,
        config: (config != found.config).then_some(found.config),
    };
    track.config = config;
    track.records.push((Needs::NAME, needs.write()));
    track
}

/// The configuration as our own readers have it, and as the decoders of a device want it.
fn shared(codec: &str, tag: u32, config: &[u8]) -> Vec<u8> {
    match codec {
        // Only its first block counts, and that without a head.
        "flac" => {
            let block = config.strip_prefix(b"fLaC\0\0\0\x22");
            let block = block.or_else(|| config.strip_prefix(b"fLaC\x80\0\0\x22"));
            let block = block.unwrap_or(config);
            block.get(..34).unwrap_or_default().to_vec()
        }
        "alac" => {
            let cookie = config.strip_prefix(b"\0\0\0\x24alac\0\0\0\0");
            cookie.unwrap_or(config).to_vec()
        }
        "prores" => tag.to_le_bytes().to_vec(),
        // Without a box around it, it is a part of the first picture, and comes with it.
        "av1" if config.first() != Some(&0x81) => Vec::new(),
        // Their packets say everything.
        "mjpeg" | "mp1" | "mp2" | "mp3" | "ac3" | "eac3" => Vec::new(),
        _ => config.to_vec(),
    }
}

/// The nearest quarter turn, if the matrix says nearly one.
fn orientation(matrix: [i32; 4]) -> Orientation {
    let most = matrix.map(i32::unsigned_abs).into_iter().max().unwrap_or(0);
    // Less than a degree away. Whoever writes an angle as numbers has to round.
    let matrix = matrix.map(|one| {
        if one.unsigned_abs() < most / 57 {
            0
        } else {
            one
        }
    });
    Orientation::of_matrix(matrix).unwrap_or_default()
}

/// The colors, if the file says anything about them.
fn colors([primaries, transfer, matrix, full]: [i32; 4]) -> Option<[u16; 4]> {
    // By H.273, one of them says that nobody knows, and the other one is not used.
    let is_known = |number: i32| number != 2 && number != 0;
    let known = [primaries, transfer, matrix];
    if full == 0 && !known.into_iter().any(is_known) {
        return None;
    }
    let number = |number: i32| u16::try_from(number).unwrap_or(2);
    Some([primaries, transfer, matrix, full].map(number))
}

/// The box that MP4 has for Dolby Vision.
fn dolby(track: &mut Track, [major, minor, profile, level, layers, base]: [i32; 6]) {
    if major == 0 || !matches!(track.codec, "hevc" | "av1" | "h264") {
        return;
    }
    let byte = |number: i32| (number & 0xff) as u8;
    let mut record = vec![0; 24];
    record[0] = byte(major);
    record[1] = byte(minor);
    record[2] = byte(profile << 1 | level >> 5 & 1);
    record[3] = byte((level & 31) << 3 | layers & 7);
    record[4] = byte(base << 4);
    track.dolby = profile == 5 || (profile == 10 && base == 0);
    let name = if profile > 7 { *b"dvvC" } else { *b"dvcC" };
    track.records.push((name, record));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::tests::{film, song};

    #[test]
    fn a_track_brings_what_only_ffmpeg_needs() {
        let needs = Needs {
            tag: 0x161,
            profile: 2,
            level: UNKNOWN,
            block: 2230,
            frame: 2048,
            coded_bits: 16,
            raw_bits: 0,
            bit_rate: 192_000,
            speakers: 3,
            config: None,
        };
        let mut track = song("wmav2", &[1, 2, 3]);
        track.records.push((Needs::NAME, needs.write()));
        assert_eq!(Needs::of(&track), needs);
        let other = Needs {
            config: Some(vec![4, 5]),
            ..needs
        };
        track.records = vec![(*b"chan", vec![1]), (Needs::NAME, other.write())];
        assert_eq!(Needs::of(&track), other);
        // An empty one is not the same as none.
        let empty = Needs {
            config: Some(Vec::new()),
            ..Needs::default()
        };
        assert_eq!(Needs::read(&empty.write()), Some(empty.clone()));
        for size in 0..48 {
            assert_eq!(Needs::read(&empty.write()[..size]), None, "{size}");
        }
    }

    #[test]
    fn tracks_of_our_own_readers_have_what_ffmpeg_needs_somewhere_else() {
        let needs = Needs::of(&film("prores", b"ap4h"));
        assert_eq!(needs.tag, u32::from_le_bytes(*b"ap4h"));
        assert_eq!(needs.config, Some(Vec::new()));
        let needs = Needs::of(&film("mjpeg", &[0xff, 0xc0]));
        assert_eq!(needs.config, Some(Vec::new()));
        // Matroska has the bare cookie of ALAC, and MP4 a box with a version in front.
        let mut boxed = song("alac", &[]);
        boxed.records = vec![(*b"alac", [&[0; 4][..], &[7; 24]].concat())];
        for track in [song("alac", &[7; 24]), boxed] {
            let config = Needs::of(&track).config.unwrap();
            assert_eq!((config.len(), &config[..8]), (36, &b"\0\0\0\x24alac"[..]));
            assert_eq!(shared("alac", 0, &config), [7; 24]);
        }
        assert_eq!(Needs::of(&film("h264", &[1, 100])).config, None);
    }

    #[test]
    fn a_decoder_of_the_device_finds_the_configuration_that_it_knows() {
        let info = [9; 34];
        assert_eq!(shared("flac", 0, &info), info);
        let whole = [&b"fLaC\0\0\0\x22"[..], &info, &[4, 0, 0, 1, 1]].concat();
        assert_eq!(shared("flac", 0, &whole), info);
        assert_eq!(shared("flac", 0, &[1, 2]), []);
        let tag = u32::from_le_bytes(*b"apcn");
        assert_eq!(shared("prores", tag, &[1]), b"apcn");
        assert_eq!(shared("av1", 0, &[0x81, 5, 12, 0]), [0x81, 5, 12, 0]);
        assert_eq!(shared("av1", 0, &[10, 11, 0]), []);
        assert_eq!(shared("aac", 0, &[0x12, 0x10]), [0x12, 0x10]);
    }

    #[test]
    fn only_colors_that_somebody_stated_count() {
        assert_eq!(colors([2, 2, 2, 0]), None);
        assert_eq!(colors([0, 0, 0, 0]), None);
        assert_eq!(colors([2, 2, 2, 1]), Some([2, 2, 2, 1]));
        assert_eq!(colors([9, 16, 9, 0]), Some([9, 16, 9, 0]));
    }

    #[test]
    fn a_matrix_says_how_a_picture_gets_upright() {
        const ONE: i32 = 1 << 16;
        let turned = |matrix: [i32; 4]| {
            let Orientation { turns, mirrored } = orientation(matrix);
            (turns, mirrored)
        };
        assert_eq!(turned([0; 4]), (0, false));
        assert_eq!(turned([ONE, 0, 0, ONE]), (0, false));
        assert_eq!(turned([12, ONE, -ONE, 12]), (1, false));
        assert_eq!(turned([-ONE, 0, 0, ONE]), (0, true));
        assert_eq!(turned([0, ONE, ONE, 0]), (3, true));
        // An eighth of a turn, and nothing that anybody could show.
        assert_eq!(turned([ONE, ONE, -ONE, ONE]), (0, false));
        assert_eq!(turned([i32::MIN; 4]), (0, false));
    }
}
