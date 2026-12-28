//! What a track is, in terms that every format shares.

use super::transport;
use crate::display::Orientation;
use crate::transmux::{
    AvcLayout, av1_colors, avc_signal, hevc_held, hevc_transfer, marked_units, read_latm,
};

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Moving pictures.
    Video,
    /// Sound.
    Audio,
    /// Captions or subtitles.
    Text,
    /// Time codes, camera data and the like.
    Other,
}

/// How to get from the bytes in a file to the bytes that a decoder wants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Packing {
    /// They are the same.
    #[default]
    Plain,
    /// Every sample begins with these bytes, so the file leaves them out.
    Prefix(Vec<u8>),
    /// Every sample is a zlib stream of its own.
    Zlib,
    /// This many lines precede the text of a caption.
    Lines(u8),
    /// They are scattered over packets that begin at this distance from each other, with
    /// packets of other tracks in between. See [`unpack`](Self::unpack).
    Transport(u8),
    /// A frame of LATM is around them. See [`unpack`](Self::unpack).
    Latm,
}

impl Packing {
    /// Whether a host has to [`unpack`](Self::unpack) every sample before anybody can use it.
    /// Only the readers for hosts without another one give out such tracks.
    pub fn needs_unpacking(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::Latm)
    }

    /// Get what a decoder wants out of all parts of a sample, for tracks of broadcasts. None
    /// if the track has another packing, or if there is nothing in them.
    pub fn unpack<'a>(&self, parts: impl IntoIterator<Item = &'a [u8]>) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        for part in parts {
            match *self {
                // A part that lies in one packet has only what counts.
                Self::Transport(step) if part.len() > transport::PACKET => {
                    transport::unpack(step.into(), part, &mut bytes);
                }
                _ => bytes.extend_from_slice(part),
            }
        }
        match self {
            Self::Transport(_) => Some(bytes),
            Self::Latm => Some(read_latm(&bytes)?.1),
            _ => None,
        }
    }
}

/// A track description. Codec names follow FFmpeg, as elsewhere in XVP.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// What the track holds.
    pub kind: Kind,
    /// Codec name, empty for [`Kind::Other`].
    pub codec: &'static str,
    /// The language as the file names it, by ISO 639-2 or BCP 47. Empty when unknown.
    pub language: String,
    /// Name the author gave the track.
    pub title: String,
    /// Whether the author enabled the track.
    pub enabled: bool,
    /// Whether these captions only translate what the film leaves foreign.
    pub forced: bool,
    /// Whether this sound describes the pictures.
    pub description: bool,
    /// The track includes cues for people who cannot hear the sound.
    pub hearing_impaired: bool,
    /// The track is a commentary on the film.
    pub commentary: bool,
    /// Ticks per second of the track clock.
    pub scale: u32,
    /// How many ticks the file rounds its times to.
    pub grain: u32,
    /// Coded width in samples.
    pub width: u32,
    /// Coded height in samples.
    pub height: u32,
    /// Counterclockwise turn in degrees that puts the picture upright.
    pub rotation: i32,
    /// Whether left and right change places before that turn. A movie with such a track is
    /// only for a host with the decoders of a device.
    pub mirrored: bool,
    /// Width and height of one sample, or zeros if only the pictures can tell.
    pub aspect: (u32, u32),
    /// Pictures per second, or 0 when unknown. The average if it varies.
    pub rate: f64,
    /// Bits per second on average, or 0 when unknown.
    pub bitrate: u32,
    /// Codec profile, or -99 when the codec configuration states it instead.
    pub profile: i32,
    /// Codec level, or -99 when the codec configuration states it instead.
    pub level: i32,
    /// H.273 primaries, transfer, matrix and range, when the file states them.
    pub color: Option<[u16; 4]>,
    /// Whether the pictures use the color space only Dolby decoders know.
    pub dolby: bool,
    /// Sound samples per second.
    pub sample_rate: u32,
    /// Sound channels.
    pub channels: u32,
    /// Decoder configuration, in the form that WebCodecs expects.
    pub config: Vec<u8>,
    /// What else describes the decoder or its output, by the name of the MP4 box that
    /// has it, and without the header of the box. From MP4: `vpcC`, `dvcC`, `dvvC`,
    /// `mdcv`, `clli`, `colr`, `pasp`, `clap`, `dac3`, `dec3`, `dOps`, `dfLa`, `alac`,
    /// `chan` and `chnl`. From Matroska: `vpcC`, `dvcC`, `dvvC`, `dvwC`, `mdcv`, `clli` and
    /// `alac`. From AVI: `vpcC`. From FLV: `vpcC`, `mdcv` and `clli`. From WAV and AIFF, and
    /// wherever FLAC is: `chan`. From broadcasts: `dvcC`, `dvvC`, `dvwC`, `mdcv` and `clli`.
    pub records: Vec<([u8; 4], Vec<u8>)>,
    /// How each sample is stored.
    pub packing: Packing,
}

const UNKNOWN: i32 = -99;

/// More records than any codec has.
const MAX_RECORDS: usize = 32;

impl Track {
    /// A track of which nothing is known yet.
    pub fn new(kind: Kind, scale: u32) -> Self {
        Self {
            kind,
            codec: "",
            language: String::new(),
            title: String::new(),
            enabled: true,
            forced: false,
            description: false,
            hearing_impaired: false,
            commentary: false,
            scale,
            grain: 1,
            width: 0,
            height: 0,
            rotation: 0,
            mirrored: false,
            aspect: (0, 0),
            rate: 0.,
            bitrate: 0,
            profile: UNKNOWN,
            level: UNKNOWN,
            color: None,
            dolby: false,
            sample_rate: 0,
            channels: 0,
            config: Vec::new(),
            records: Vec::new(),
            packing: Packing::Plain,
        }
    }

    /// By how much the time of a sample can be off, in microseconds. A file can count
    /// more coarsely than the clock on which this reader states its times.
    pub fn rounding(&self) -> f64 {
        1e6 * f64::from(self.grain) / f64::from(self.scale)
    }

    /// Convert ticks of this track to seconds.
    pub fn seconds(&self, ticks: i64) -> f64 {
        ticks as f64 / f64::from(self.scale)
    }

    /// How many channels a listener hears. Some sound is coded as one channel, with notes
    /// that make two of it.
    pub fn heard(&self) -> u32 {
        let stereo = || Aac::read(&self.config).is_some_and(|sound| sound.stereo);
        if self.codec == "aac" && self.channels == 1 && stereo() {
            2
        } else {
            self.channels
        }
    }

    /// How the coded picture gets upright.
    pub fn orientation(&self) -> Orientation {
        Orientation::new(self.rotation, self.mirrored)
    }

    /// The brightness that the pictures are made for, by the names that HLS has: `SDR`,
    /// `HLG` or `PQ`. None if the file does not say.
    pub fn video_range(&self) -> Option<&'static str> {
        // Only a Dolby decoder knows these colors, which reach as far as PQ does.
        if self.dolby {
            return Some("PQ");
        }
        // Some are reserved, and one stands for unknown.
        let known = |transfer: &u16| !matches!(transfer, 0 | 2 | 3);
        let stated = self.color.map(|color| color[1]).filter(known);
        match stated.or_else(|| self.coded_transfer().filter(known))? {
            16 => Some("PQ"),
            18 => Some("HLG"),
            _ => Some("SDR"),
        }
    }

    /// The H.273 transfer that the pictures themselves state, by the configuration of the
    /// decoder. Many writers put it nowhere else.
    fn coded_transfer(&self) -> Option<u16> {
        match self.codec {
            "h264" => u16::try_from(avc_signal(&self.config)?.transfer).ok(),
            "hevc" => hevc_transfer(&self.config).map(u16::from),
            "av1" => Some(av1_colors(&self.config)?[1]),
            "vp9" => {
                let (_, record) = self.records.iter().find(|(name, _)| name == b"vpcC")?;
                record.get(8).copied().map(u16::from)
            }
            _ => None,
        }
    }

    /// Note how many bytes the samples have together, and how long they last in seconds.
    pub(super) fn weigh(&mut self, bytes: u64, seconds: f64) {
        if seconds > 0. {
            // More than fits is cut to what does.
            self.bitrate = (bytes as f64 * 8. / seconds).round() as u32;
        }
    }

    /// How many pictures at most come before one in the file and are presented after it.
    /// None if the description of the track does not say.
    pub fn held(&self) -> Option<u32> {
        match self.codec {
            "h264" => AvcLayout::read(&self.config)?.held,
            "hevc" => hevc_held(&self.config),
            // Pictures that come early are parts of others here, or there are none.
            "vp8" | "vp9" | "av1" | "mjpeg" | "prores" | "theora" => Some(0),
            "flv1" | "vp6f" | "vp6a" | "flashsv" | "flashsv2" => Some(0),
            _ => None,
        }
    }

    /// Whether a decoder can take this picture after it began with a later one that the
    /// file stores first. In HEVC such a picture can refer to others in front of both.
    /// Most decoders leave it out by themselves, but the one in Safari fails.
    pub fn decodable(&self, picture: &[u8]) -> bool {
        if self.codec != "hevc" {
            return true;
        }
        // Random access skipped leading pictures, by their name in the standard.
        let judge = |first: u8| match first >> 1 & 63 {
            8 | 9 => Some(false),
            0..32 => Some(true),
            _ => None,
        };
        if self.config.starts_with(&[0, 0, 0, 1]) {
            let mut units = marked_units(picture);
            return units
                .find_map(|(_, unit)| judge(*unit.first()?))
                .unwrap_or(true);
        }
        let width = self
            .config
            .get(21)
            .map_or(4, |byte| usize::from(byte & 3) + 1);
        let mut rest = picture;
        while let Some(length) = rest.split_off(..width) {
            let length = length
                .iter()
                .fold(0, |sum, &byte| sum << 8 | usize::from(byte));
            let Some(&first) = rest.split_off(..length).and_then(<[u8]>::first) else {
                break;
            };
            if let Some(answer) = judge(first) {
                return answer;
            }
        }
        true
    }

    /// Keep a box that describes the decoder.
    pub(super) fn record(&mut self, name: [u8; 4], body: &[u8]) {
        if self.records.len() < MAX_RECORDS {
            self.records.push((name, body.to_vec()));
        }
    }

    /// Take the profile and the level from an `avcC` record.
    pub(super) fn describe_avc(&mut self, config: &[u8]) -> Option<()> {
        self.profile = (*config.get(1)?).into();
        self.level = (*config.get(3)?).into();
        Some(())
    }

    /// Take the profile and the level from an `hvcC` record.
    pub(super) fn describe_hevc(&mut self, config: &[u8]) -> Option<()> {
        self.profile = (config.get(1)? & 31).into();
        self.level = (*config.get(12)?).into();
        Some(())
    }

    /// Read a Dolby Vision record.
    pub(super) fn describe_dolby(&mut self, record: &[u8]) -> Option<()> {
        let profile = record.get(2)? >> 1;
        self.dolby = profile == 5 || (profile == 10 && record.get(4)? >> 4 == 0);
        Some(())
    }

    /// Take everything about the sound from an MPEG-4 audio configuration.
    pub(super) fn describe_aac(&mut self, config: &[u8]) -> Option<()> {
        // Channels stated elsewhere, or a layout of a newer codec.
        const USUAL: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 8];
        let sound = Aac::read(config)?;
        let channels = *USUAL.get(sound.layout as usize).filter(|&&n| n > 0)?;
        (self.profile, self.sample_rate) = (sound.kind - 1, sound.rate);
        self.channels = channels;
        Some(())
    }

    /// The same if the configuration spells out where each channel belongs, or has a number
    /// for a layout that only newer decoders know.
    pub(super) fn describe_layout(&mut self, config: &[u8]) -> Option<()> {
        let sound = Aac::read(config)?;
        let channels = match sound.layout {
            0 => sound.spelled(config).filter(|&channels| channels > 0)?,
            11 => 7,
            12 | 14 => 8,
            _ => return None,
        };
        (self.profile, self.sample_rate) = (sound.kind - 1, sound.rate);
        self.channels = channels;
        Some(())
    }

    /// The rate that AAC counts its frames in: the one without the upper band, which
    /// doubles it.
    pub(super) fn core_rate(&self) -> u32 {
        Aac::read(&self.config).map_or(self.sample_rate, |sound| sound.core)
    }
}

/// The shape of a sample in lowest terms.
pub(super) fn ratio(mut width: u32, mut height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (1, 1);
    }
    let (w, h) = (width, height);
    while height > 0 {
        (width, height) = (height, width % height);
    }
    (w / width, h / width)
}

/// The start of an MPEG-4 audio configuration.
struct Aac {
    /// The number of the codec, which is one more than the profile.
    kind: i32,
    /// The rate of what one hears.
    rate: u32,
    /// The rate without the upper band.
    core: u32,
    /// The number of a usual layout, or 0 for one that follows.
    layout: u32,
    /// Whether one channel comes with what makes two of it.
    stereo: bool,
    /// Where the rest begins, in bits.
    rest: usize,
}

impl Aac {
    fn read(config: &[u8]) -> Option<Self> {
        const RATES: [u32; 13] = [
            96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
            8_000, 7_350,
        ];
        let mut at = 0;
        let object = |at: &mut usize| match bits(config, at, 5)? {
            31 => Some(32 + bits(config, at, 6)?),
            n => Some(n),
        };
        let rate = |at: &mut usize| match bits(config, at, 4)? {
            15 => bits(config, at, 24),
            n => RATES.get(n as usize).copied(),
        };
        let mut kind = object(&mut at)?;
        let core = rate(&mut at)?;
        let mut hertz = core;
        let layout = bits(config, &mut at, 4)?;
        let mut rest = at;
        let mut stereo = kind == 29;
        if matches!(kind, 5 | 29) {
            // The upper band is stated up front, with the rate it reaches.
            hertz = rate(&mut at)?;
            kind = object(&mut at)?;
            rest = at;
        } else {
            // Older players skip a statement at the end.
            while at + 15 < config.len() * 8 {
                let mut here = at;
                if bits(config, &mut here, 11)? == 0x2b7 {
                    if object(&mut here)? == 5 && bits(config, &mut here, 1)? == 1 {
                        hertz = rate(&mut here)?;
                        stereo = bits(config, &mut here, 12) == Some(0x548 << 1 | 1);
                    }
                    break;
                }
                at += 1;
            }
        }
        (kind > 0).then_some(Self {
            kind: kind as i32,
            rate: hertz,
            core,
            layout,
            stereo,
            rest,
        })
    }

    /// The channels of a layout that is spelled out.
    fn spelled(&self, config: &[u8]) -> Option<u32> {
        // The others continue differently.
        if !matches!(self.kind, 1..=4) {
            return None;
        }
        let mut at = self.rest;
        let mut take = |n| bits(config, &mut at, n);
        // The length of a frame, and what it depends on.
        take(1)?;
        if take(1)? == 1 {
            take(14)?;
        }
        take(1)?;
        // Its own number, and codec and rate again.
        take(10)?;
        let speakers = take(4)? + take(4)? + take(4)?;
        let bass = take(2)?;
        take(7)?;
        // How to mix it down.
        for size in [4, 4, 3] {
            if take(1)? == 1 {
                take(size)?;
            }
        }
        // Each is one channel or a pair.
        (0..speakers).try_fold(bass, |sum, _| Some(sum + 1 + (take(5)? >> 4)))
    }
}

// The next `count` bits, up to 24.
pub(super) fn bits(data: &[u8], at: &mut usize, count: usize) -> Option<u32> {
    let mut value = 0;
    for i in *at..*at + count {
        value = value << 1 | u32::from(data.get(i / 8)? >> (7 - i % 8) & 1);
    }
    *at += count;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hevc_pictures_before_the_first_one_can_need_others() {
        let mut track = Track::new(Kind::Video, 1000);
        track.codec = "hevc";
        track.config = vec![0; 23];
        track.config[21] = 3;
        // An access unit delimiter and then one slice of a type.
        let picture = |kind: u8| [0, 0, 0, 3, 70, 1, 80, 0, 0, 0, 3, kind << 1, 1, 0];
        for kind in [0, 1, 6, 7, 19, 21] {
            assert!(track.decodable(&picture(kind)), "type {kind}");
        }
        assert!(!track.decodable(&picture(8)));
        assert!(!track.decodable(&picture(9)));
        // Damage is for the decoder to report.
        assert!(track.decodable(&[]));
        assert!(track.decodable(&[0, 0, 0, 200, 16]));
        track.config[21] = 1;
        assert!(!track.decodable(&[0, 3, 16, 1, 0]));
        // With start codes in place of lengths.
        track.config = vec![0, 0, 0, 1, 64, 1];
        let picture = |kind: u8| [0, 0, 0, 1, 70, 1, 80, 0, 0, 1, kind << 1, 1, 9];
        assert!(track.decodable(&picture(7)) && track.decodable(&[]));
        assert!(!track.decodable(&picture(8)));
        // The same bytes are an ordinary picture in H.264.
        track.codec = "h264";
        assert!(track.decodable(&picture(8)));
    }

    #[test]
    fn colors_tell_the_range_if_the_file_names_them() {
        let mut track = Track::new(Kind::Video, 1000);
        assert_eq!(track.video_range(), None);
        for (transfer, range) in [
            (1, Some("SDR")),
            (2, None),
            (13, Some("SDR")),
            (16, Some("PQ")),
            (18, Some("HLG")),
        ] {
            track.color = Some([9, transfer, 9, 0]);
            assert_eq!(track.video_range(), range, "{transfer}");
        }
        track.color = None;
        track.dolby = true;
        assert_eq!(track.video_range(), Some("PQ"));
    }

    #[test]
    fn a_file_can_leave_the_colors_to_the_pictures() {
        // Written by x265 and SVT-AV1, for HDR10.
        const HEVC: &[u8] = b"\x01\x02\x20\0\0\0\x90\0\0\0\0\0\x3c\xf0\0\xfc\xfd\xfa\xfa\0\0\x0f\x01\xa1\0\x01\0\x2d\x42\x01\x01\x02\x20\0\0\x03\0\x90\0\0\x03\0\0\x03\0\x3c\xa0\x0a\x08\x0b\x9f\x6d\x96\x56\x69\x24\xca\xf0\xe6\xa1\x22\x01\x20\x80\0\0\x03\0\x80\0\0\x0c\x84";
        const AV1: &[u8] =
            b"\x81\0\x4c\0\x0a\x0e\x02\0\0\x05\x19\xbf\xc7\0\xbe\x14\x24\x40\x24\x10";
        let mut track = Track::new(Kind::Video, 1000);
        for (codec, config) in [("hevc", HEVC), ("av1", AV1)] {
            (track.codec, track.config) = (codec, config.to_vec());
            track.color = None;
            assert_eq!(track.video_range(), Some("PQ"), "{codec}");
            // The file has them, but not this one.
            track.color = Some([9, 2, 9, 0]);
            assert_eq!(track.video_range(), Some("PQ"), "{codec}");
            // It is right if both speak.
            track.color = Some([9, 18, 9, 0]);
            assert_eq!(track.video_range(), Some("HLG"), "{codec}");
            // Damage says nothing.
            track.color = None;
            for size in 0..config.len() {
                track.config = config[..size].to_vec();
                assert!(matches!(track.video_range(), None | Some("PQ")));
            }
            track.config = config[..12].to_vec();
            assert_eq!(track.video_range(), None);
        }
        track.codec = "vp9";
        assert_eq!(track.video_range(), None);
        track.record(*b"vpcC", &[1, 0, 0, 0, 2, 51, 0xa2, 9, 18, 9, 0, 0]);
        assert_eq!(track.video_range(), Some("HLG"));
    }

    #[test]
    fn one_channel_with_notes_is_heard_as_two() {
        let mut track = Track::new(Kind::Audio, 1000);
        track.codec = "aac";
        for (config, channels, heard) in [
            // Without an upper band, with one, and with the notes as well, behind the rest
            // or in front of it.
            (&[0x13, 0x88][..], 1, 1),
            (&[0x13, 0x88, 0x56, 0xe5, 0xa0], 1, 1),
            (&[0x13, 0x88, 0x56, 0xe5, 0xa5, 0x48, 0x80], 1, 2),
            (&[0xeb, 0x8a, 0x08, 0], 1, 2),
            (&[0x13, 0x90, 0x56, 0xe5, 0xa0], 2, 2),
        ] {
            track.describe_aac(config).unwrap();
            track.config = config.to_vec();
            assert_eq!((track.channels, track.heard()), (channels, heard));
        }
        (track.codec, track.channels) = ("ac3", 6);
        assert_eq!(track.heard(), 6);
    }

    #[test]
    fn a_track_weighs_its_bits_by_the_second() {
        let mut track = Track::new(Kind::Audio, 1000);
        track.weigh(1000, 0.);
        assert_eq!(track.bitrate, 0);
        track.weigh(96_000, 4.);
        assert_eq!(track.bitrate, 192_000);
        track.weigh(u64::MAX, 1.);
        assert_eq!(track.bitrate, u32::MAX);
    }

    #[test]
    fn a_track_tells_how_many_pictures_wait_for_others() {
        // Written by x264 and x265, with four pictures or fewer between two others.
        const AVC: &[u8] = b"\x01\x64\0\x0a\xff\xe1\0\x19\x67\x64\0\x0a\xac\xd9\x42\x0b\xf9\x70\x11\0\0\x03\0\x01\0\0\x03\0\x30\x0f\x12\x25\x96\x01\0\x06\x68\xeb\xe3\xcb\x22\xc0\xfd\xf8\xf8\0";
        const HEVC: &[u8] = b"\x01\x01\x60\0\0\0\x90\0\0\0\0\0\x1e\xf0\0\xfc\xfd\xf8\xf8\0\0\x0f\x02\xa0\0\x01\0\x18\x40\x01\x0c\x01\xff\xff\x01\x60\0\0\x03\0\x90\0\0\x03\0\0\x03\0\x1e\x95\x98\x09\xa1\0\x01\0\x29\x42\x01\x01\x01\x60\0\0\x03\0\x90\0\0\x03\0\0\x03\0\x1e\xa0\x10\x20\x49\x65\x95\x9a\x49\x32\xbc\x05\xa0\x20\0\0\x03\0\x20\0\0\x03\x03\x01";
        let mut track = Track::new(Kind::Video, 1000);
        for (codec, config, held) in [
            ("h264", AVC, Some(2)),
            ("hevc", HEVC, Some(2)),
            ("vp9", b"", Some(0)),
            ("mpeg4", b"", None),
        ] {
            (track.codec, track.config) = (codec, config.to_vec());
            assert_eq!(track.held(), held, "{codec}");
            // Damage says nothing.
            for size in 0..config.len() {
                track.config = config[..size].to_vec();
                let known = track.held();
                assert!(known.is_none() || known == held, "{codec} {size}");
            }
        }
        // The header itself, behind a start code.
        let at = HEVC
            .windows(2)
            .position(|pair| pair == b"\x42\x01")
            .unwrap();
        track.codec = "hevc";
        track.config = [&[0, 0, 0, 1], &HEVC[at..]].concat();
        assert_eq!(track.held(), Some(2));
    }

    #[test]
    fn a_host_unpacks_what_broadcasts_store() {
        use crate::file::transport::{PACKET, tests::stretch};
        let packing = Packing::Transport(188);
        assert!(packing.needs_unpacking() && Packing::Latm.needs_unpacking());
        let picture: Vec<u8> = (0..500).map(|at| at as u8).collect();
        let (bytes, first) = stretch(&picture);
        assert!(bytes.len() > 3 * PACKET);
        assert_eq!(packing.unpack([&bytes[..]]), Some(picture.clone()));
        // Whatever fits into one packet comes without it, and a sample can have both.
        let parts = [&bytes[..], &picture[..PACKET]];
        let both = [&picture[..], &picture[..PACKET]].concat();
        assert_eq!(packing.unpack(parts), Some(both));
        assert_eq!(
            packing.unpack([&bytes[first..first + 9]]),
            Some(picture[..9].to_vec())
        );
        // A frame in the framing of broadcasts with one byte for the decoder, in two parts.
        let frame = b"\x56\xe0\x0c\x20\x00\x11\x90\x1f\xe0\x08\x42\x86\xcb\x0e\x5a";
        assert_eq!(
            Packing::Latm.unpack([&frame[..5], &frame[5..]]),
            Some(vec![8])
        );
        assert_eq!(Packing::Latm.unpack([&frame[..5]]), None);
        // The others are for whoever reads them.
        for packing in [
            Packing::Plain,
            Packing::Zlib,
            Packing::Lines(1),
            Packing::Prefix(vec![1]),
        ] {
            assert!(!packing.needs_unpacking());
            assert_eq!(packing.unpack([&picture[..]]), None);
        }
    }
}
