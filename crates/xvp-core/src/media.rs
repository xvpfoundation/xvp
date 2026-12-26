//! Shared policy for finite sources. A host reports the decoders it can use
//! for each track. Failing a decoder permanently removes it from this file's
//! plan, even when the host reopens the readers for a seek.

use std::time::Duration;

/// Available implementations for one encoded track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Candidates {
    /// The platform accepted the encoded track configuration.
    pub platform: bool,
    /// XVP has a decoder of its own for the codec.
    pub own: bool,
    /// A software decoder is available or can be tried on demand.
    pub software: bool,
}

/// The implementation currently selected for one track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoder {
    /// Use the host's media API.
    Platform,
    /// Use the decoder that XVP brings along.
    Own,
    /// Decode in the software worker.
    Software,
    /// No implementation is left for this track.
    Unavailable,
}

impl Candidates {
    /// Prefer the host, which may have hardware acceleration.
    pub fn selected(self) -> Decoder {
        match self {
            Self { platform: true, .. } => Decoder::Platform,
            Self { own: true, .. } => Decoder::Own,
            Self { software: true, .. } => Decoder::Software,
            _ => Decoder::Unavailable,
        }
    }

    /// Retire the current choice. The caller can continue without sound
    /// after exhausting audio candidates, but must have a video decoder.
    pub fn reject(&mut self) -> Decoder {
        match self.selected() {
            Decoder::Platform => self.platform = false,
            Decoder::Own => self.own = false,
            Decoder::Software => self.software = false,
            Decoder::Unavailable => {}
        }
        self.selected()
    }

    /// Whether nothing would be left without the current choice.
    pub fn last(mut self) -> bool {
        self.selected() != Decoder::Unavailable && self.reject() == Decoder::Unavailable
    }
}

/// How a track goes on after its last decoder failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renewal {
    /// Start a new one where the output of the failed one ends.
    Again,
    /// The same with a decoder in hardware, if the host has such a choice.
    Hardware,
    /// Leave out this much behind the last output. The new decoder begins with the
    /// first independent sample after it.
    Behind(Duration),
}

/// Renew the last decoder of a track.
///
/// The media is often fine when a decoder fails: a system takes it back from an
/// application in the background, or its process ends. Two of them can also differ in
/// what they accept. Only a place where every new one fails is damaged, and playback
/// goes on behind it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Renewals {
    // Failures in a row without any output in between.
    failures: usize,
}

impl Renewals {
    /// Longer and longer parts to leave out. A damaged group of pictures can last many
    /// seconds, but a decoder that cannot read the track at all should not try for long.
    const PARTS: [Duration; 5] = [
        Duration::from_millis(100),
        Duration::from_millis(500),
        Duration::from_secs(2),
        Duration::from_secs(8),
        Duration::from_secs(30),
    ];

    /// The decoder failed. `returned` says whether it has output anything since the last
    /// failure. Nothing means that no further one would help.
    pub fn fail(&mut self, returned: bool) -> Option<Renewal> {
        if returned {
            self.failures = 0;
        }
        self.failures += 1;
        match self.failures {
            1 => Some(Renewal::Again),
            2 => Some(Renewal::Hardware),
            n => Self::PARTS.get(n - 3).copied().map(Renewal::Behind),
        }
    }
}

/// Whether a video without color information follows the standards for
/// standard definition. Other players draw the line at the same size.
pub fn is_standard_definition(width: u32, height: u32) -> bool {
    width < 1280 && height <= 576
}

/// A format that needs measured timing instead of a bitrate estimate.
pub fn raw_stream(format: &str) -> bool {
    matches!(
        format,
        "h264" | "hevc" | "m4v" | "mpegvideo" | "loas" | "truehd" | "amr"
    )
}

/// Electronic Arts containers wrap plain MPEG pictures, so a reader that does
/// not know them finds only a raw video stream and loses the sound. The file
/// extension tells the two apart. The same goes for PVA recordings, which
/// resemble an MPEG program stream, and for the files of some cameras.
pub fn misread_container(format: &str, extension: &str) -> bool {
    match extension {
        "mpc" | "wve" | "uv" | "uv2" | "tgq" | "tgv" | "mad" | "cmv" | "dct" => {
            matches!(format, "mpegvideo" | "mp3" | "m4v" | "h264")
        }
        "pva" => format == "mpeg",
        "bin" => matches!(format, "h264" | "hevc"),
        _ => false,
    }
}

/// Whether the main software module decodes this FFmpeg audio codec. A player
/// that starts with a platform video decoder uses this to find the module for
/// the sound without loading either one first.
pub fn bundled_audio(codec: &str) -> bool {
    matches!(
        codec,
        "aac"
            | "aac_latm"
            | "ac3"
            | "eac3"
            | "dts"
            | "mp1"
            | "mp2"
            | "mp3"
            | "flac"
            | "alac"
            | "vorbis"
            | "opus"
            | "mlp"
            | "truehd"
            | "wavpack"
            | "tta"
            | "ape"
            | "wmav1"
            | "wmav2"
            | "wmapro"
            | "wmalossless"
            | "wmavoice"
            | "cook"
            | "ra_144"
            | "ra_288"
            | "atrac3"
            | "atrac3p"
            | "nellymoser"
            | "amr_nb"
            | "amr_wb"
            | "gsm"
            | "gsm_ms"
            | "speex"
            | "adpcm_ms"
            | "adpcm_ima_wav"
            | "adpcm_ima_qt"
            | "adpcm_swf"
            | "adpcm_g722"
            | "pcm_u8"
            | "pcm_s8"
            | "pcm_s16le"
            | "pcm_s16be"
            | "pcm_s24le"
            | "pcm_s24be"
            | "pcm_s32le"
            | "pcm_s32be"
            | "pcm_f32le"
            | "pcm_f32be"
            | "pcm_f64le"
            | "pcm_f64be"
            | "pcm_alaw"
            | "pcm_mulaw"
            | "pcm_dvd"
            | "pcm_bluray"
    )
}

/// A header-only reader cannot infer the first video timestamp from every
/// compressed stream. Re-probe a positive Matroska origin with decoders to
/// distinguish an offset file from a file whose audio starts late. Raw
/// elementary streams need the full reader to establish frame timing.
pub fn needs_decoders(format: &str, origin: f64, width: u32, height: u32) -> bool {
    width == 0
        || height == 0
        || format == "mpegts"
        || raw_stream(format)
        || (origin > 0.0 && format.split(',').any(|name| name == "matroska"))
}

/// Elementary streams may lack presentation timestamps and H.264 in AVI
/// can carry only decode timestamps. Decode these in presentation order.
pub fn packet_timestamps_usable(format: &str, codec: &str) -> bool {
    !(raw_stream(format) || (format == "avi" && codec == "h264"))
}

/// A bounded scan for a finite elementary stream with no reported duration.
#[derive(Debug)]
pub struct RawTimeline {
    packet_limit: u32,
}

impl RawTimeline {
    /// Stop the scan if another packet exists beyond this limit.
    pub const MAX_PACKETS: u32 = 120_000;

    /// Each nonempty packet must account for at least one source byte.
    pub fn new(format: &str, size: u64) -> Option<Self> {
        if !raw_stream(format) || !(1..=16 * 1024 * 1024).contains(&size) {
            return None;
        }
        Some(Self {
            packet_limit: Self::MAX_PACKETS.min(size as u32),
        })
    }

    /// Return seconds after clean EOF. The reader must reject any packet
    /// missing a positive duration before adding its ticks to the sum.
    pub fn finish(
        &self,
        packets: u32,
        ticks: u64,
        time_base_num: i32,
        time_base_den: i32,
    ) -> Option<f64> {
        if !(1..=self.packet_limit).contains(&packets)
            || ticks < u64::from(packets)
            || time_base_num <= 0
            || time_base_den <= 0
        {
            return None;
        }
        let numerator = ticks.checked_mul(time_base_num as u64)?;
        let denominator = time_base_den as u64;
        // Check the 15 minute ceiling exactly before converting to seconds.
        if numerator > 15 * 60 * denominator {
            return None;
        }
        Some(numerator as f64 / denominator as f64)
    }
}

/// Policy for reading a whole file once because it declares no duration.
/// Game and archival formats often leave it out of their headers.
#[derive(Debug)]
pub struct FileScan;

impl FileScan {
    /// Stop counting after this many packets.
    pub const MAX_PACKETS: u32 = 2_000_000;
    const MAX_BYTES: u64 = 256 * 1024 * 1024;
    const MAX_SECONDS: f64 = 24.0 * 3600.0;

    /// A scan reads every byte, so larger files are refused instead.
    pub fn allowed(size: u64) -> bool {
        (1..=Self::MAX_BYTES).contains(&size)
    }

    /// Seconds between the first packet's start and the last packet's end.
    pub fn span(start: f64, end: f64) -> Option<f64> {
        let seconds = end - start;
        (start.is_finite() && seconds > 0.0 && seconds <= Self::MAX_SECONDS).then_some(seconds)
    }
}

/// Convert the reported duration to a span relative to the first timestamp.
/// Matroska can report the segment endpoint after a positive timestamp shift.
pub fn duration(format: &str, reported: f64, origin: f64) -> Option<f64> {
    if !reported.is_finite() || reported <= 0.0 || !origin.is_finite() {
        return None;
    }
    let endpoint =
        format.split(',').any(|name| name == "matroska") && origin > 0.0 && origin < reported;
    Some(if endpoint {
        reported - origin
    } else {
        reported
    })
}

/// Validate the decoded picture size before the host allocates frame storage.
pub fn valid_picture(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 4096 * 2304
}

/// Fit an existing display surface into a bounded snapshot. This does
/// not change the allocation limit for a decoded picture or a full export.
pub fn snapshot_size(width: u32, height: u32, limit: u32) -> Option<[u32; 2]> {
    let edge = width.max(height);
    if width == 0 || height == 0 || !(1..=2048).contains(&limit) {
        return None;
    }
    // A native video element may already own a UHD-2 picture. Permit
    // drawing it directly into a small target without a full-size canvas.
    if !valid_picture(width, height)
        && (edge > 8192 || u64::from(width) * u64::from(height) > 8192 * 4320)
    {
        return None;
    }
    let fit = |n: u32| {
        let rounded = u64::from(n) * u64::from(limit.min(edge)) + u64::from(edge / 2);
        (rounded / u64::from(edge)).max(1) as u32
    };
    Some([fit(width), fit(height)])
}

// AVC and HEVC configuration records carry the original profile, constraints,
// compatibility flags and level. An Annex B stream carries them in-band.
fn avc(extra: &[u8], profile: i32, level: i32) -> Option<String> {
    let (profile, constraints, level) = match extra {
        [1, p, c, l, ..] => (*p, *c, *l),
        [] if profile > 0 && level > 0 => (profile as u8, 0, level.try_into().ok()?),
        _ => return None,
    };
    Some(format!("avc1.{profile:02X}{constraints:02X}{level:02X}"))
}

fn hevc(extra: &[u8], profile: i32, level: i32) -> Option<String> {
    if extra.is_empty() && profile > 0 && level > 0 {
        return Some(format!("hev1.{profile}.0.L{level}"));
    }
    let [1, flags, a, b, c, d, constraints @ ..] = extra else {
        return None;
    };
    let level = *constraints.get(6)?;
    let space = ["", "A", "B", "C"][usize::from(flags >> 6)];
    let tier = if flags & 32 != 0 { 'H' } else { 'L' };
    let compat = u32::from_be_bytes([*a, *b, *c, *d]).reverse_bits();
    let mut name = format!("hvc1.{space}{}.{compat:X}.{tier}{level}", flags & 31);
    let bytes = &constraints[..6];
    if let Some(last) = bytes.iter().rposition(|b| *b != 0) {
        use std::fmt::Write;
        for byte in &bytes[..=last] {
            write!(name, ".{byte:02X}").ok()?;
        }
    }
    Some(name)
}

/// The name of a video codec in a MIME type, from the codec, its profile and level, and
/// its configuration. None if the configuration is missing or damaged.
pub fn video_codec(name: &str, profile: i32, level: i32, extra: &[u8]) -> Option<String> {
    match name {
        "h264" => avc(extra, profile, level),
        "hevc" => hevc(extra, profile, level),
        "vp8" => Some("vp8".into()),
        "vp9" => {
            let profile = if (0..=3).contains(&profile) {
                profile
            } else {
                0
            };
            let depth = if profile >= 2 { 10 } else { 8 };
            Some(format!("vp09.{profile:02}.10.{depth:02}"))
        }
        "av1" => {
            let [0x81, seq, flags, ..] = extra else {
                return None;
            };
            let tier = if flags & 128 != 0 { 'H' } else { 'M' };
            let depth = match flags & 0x60 {
                0 => 8,
                0x40 => 10,
                0x60 => 12,
                _ => return None,
            };
            Some(format!(
                "av01.{}.{:02}{tier}.{depth:02}",
                seq >> 5,
                seq & 31
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_bounds_do_not_expand_the_decoder_budget() {
        assert!(!valid_picture(7680, 4320));
        assert_eq!(snapshot_size(7680, 4320, 320), Some([320, 180]));
        assert_eq!(snapshot_size(4320, 7680, 2048), Some([1152, 2048]));
        assert_eq!(snapshot_size(5, 3, 10), Some([5, 3]));
        assert_eq!(snapshot_size(1, 960, 1), Some([1, 1]));
        assert_eq!(snapshot_size(8192, 4321, 2048), None);
        assert_eq!(snapshot_size(u32::MAX, 1, 1), None);
        assert_eq!(snapshot_size(0, 5, 1), None);
        assert_eq!(snapshot_size(5, 5, 0), None);
        assert_eq!(snapshot_size(5, 5, 2049), None);
    }

    #[test]
    fn ambiguous_timestamps_require_decoder_help() {
        assert!(needs_decoders("matroska,webm", 0.65, 480, 270));
        assert!(!needs_decoders("matroska,webm", 0.0, 480, 270));
        assert!(!packet_timestamps_usable("avi", "h264"));
        assert!(packet_timestamps_usable("mov", "h264"));
    }

    #[test]
    fn only_known_elementary_streams_allow_a_bounded_scan() {
        const LIMIT: u64 = 16 * 1024 * 1024;
        for format in ["h264", "hevc", "m4v", "mpegvideo", "loas", "truehd", "amr"] {
            assert!(needs_decoders(format, 0.0, 480, 270));
            assert!(!packet_timestamps_usable(format, "h264"));
            assert!(RawTimeline::new(format, 1).is_some());
            assert!(RawTimeline::new(format, LIMIT).is_some());
            for size in [0, LIMIT + 1, u64::MAX] {
                assert!(RawTimeline::new(format, size).is_none());
            }
        }
        for format in ["", "mov", "mpegts", "aac", "h264,mov", "HEVC"] {
            assert!(RawTimeline::new(format, 4096).is_none());
        }
    }

    #[test]
    fn raw_duration_uses_packet_ticks_and_exact_limits() {
        let scan = RawTimeline::new("loas", 1_000_000).unwrap();
        assert_eq!(scan.finish(165, 165 * 2048, 1, 48_000), Some(7.04));
        assert_eq!(scan.finish(120_000, 120_000, 3, 400), Some(900.0));
        assert_eq!(scan.finish(120_001, 120_001, 1, 1000), None);
        assert_eq!(scan.finish(1, 900 * 90_000 + 1, 1, 90_000), None);
        assert_eq!(scan.finish(1, u64::MAX, 2, i32::MAX), None);
        assert_eq!(scan.finish(1, u64::MAX, 1, i32::MAX), None);
    }

    #[test]
    fn only_a_raw_stream_under_a_game_extension_is_misread() {
        assert!(misread_container("mpegvideo", "mpc"));
        assert!(misread_container("mpeg", "pva"));
        assert!(misread_container("hevc", "bin"));
        for (format, extension) in [
            ("mpegvideo", "m2v"),
            ("mpegvideo", ""),
            ("mpc8", "mpc"),
            ("mpeg", "mpc"),
            ("mpegts", "pva"),
            ("hevc", "hevc"),
        ] {
            assert!(!misread_container(format, extension));
        }
    }

    #[test]
    fn profile_records_preserve_bit_depth_and_compatibility() {
        let hvcc = [1, 2, 0x60, 0, 0, 0, 0xb0, 0, 0, 0, 0, 0, 120];
        for len in 0..hvcc.len() {
            assert_eq!(video_codec("hevc", -1, -1, &hvcc[..len]), None);
        }
        assert_eq!(
            video_codec("hevc", 0, 0, &hvcc).as_deref(),
            Some("hvc1.2.6.L120.B0")
        );
        assert_eq!(
            video_codec("h264", 0, 0, &[1, 100, 0, 40]).as_deref(),
            Some("avc1.640028")
        );
        assert_eq!(
            video_codec("av1", 0, 0, &[0x81, 8, 64, 0]).as_deref(),
            Some("av01.0.08M.10")
        );
    }

    #[test]
    fn a_codec_without_a_record_has_a_name_or_none() {
        let name = |codec, profile, level| video_codec(codec, profile, level, &[]);
        assert_eq!(name("h264", 100, 40).as_deref(), Some("avc1.640028"));
        assert_eq!(name("hevc", 1, 93).as_deref(), Some("hev1.1.0.L93"));
        for (profile, level) in [(-99, -99), (100, 0), (0, 40), (100, 256)] {
            assert_eq!(name("h264", profile, level), None);
        }
        assert_eq!(name("vp9", -99, -99).as_deref(), Some("vp09.00.10.08"));
        assert_eq!(name("vp9", 2, 0).as_deref(), Some("vp09.02.10.10"));
        assert_eq!(name("vp8", 0, 0).as_deref(), Some("vp8"));
        assert_eq!(name("av1", 0, 0), None);
        assert_eq!(name("theora", 0, 0), None);
        // Twelve bits need a mark that ten bits have as well.
        assert_eq!(video_codec("av1", 0, 0, &[0x81, 0x48, 0x20]), None);
        let high = video_codec("av1", 0, 0, &[0x81, 0x48, 0xe0]);
        assert_eq!(high.as_deref(), Some("av01.2.08H.12"));
    }

    // The list must follow the build. Compare it with the configured decoders.
    #[test]
    fn bundled_audio_matches_the_codec_build() {
        let configured = [
            include_str!("../../../codecs/configure.sh"),
            include_str!("../../../script/build-codecs.sh")
                .split("build_module extra")
                .next()
                .unwrap(),
        ]
        .concat();
        let decoders: Vec<_> = configured
            .split_whitespace()
            .filter_map(|word| word.strip_prefix("--enable-decoder="))
            .flat_map(|list| list.split(','))
            .collect();
        for codec in [
            "aac",
            "aac_latm",
            "ac3",
            "eac3",
            "dca",
            "mp3float",
            "flac",
            "alac",
            "vorbis",
            "opus",
            "truehd",
            "ape",
            "amrnb",
            "speex",
            "adpcm_g722",
            "pcm_s16le",
            "wmapro",
            "cook",
        ] {
            assert!(decoders.contains(&codec), "{codec}");
            let name = match codec {
                "dca" => "dts",
                "mp3float" => "mp3",
                "amrnb" => "amr_nb",
                _ => codec,
            };
            assert!(bundled_audio(name), "{name}");
        }
        for codec in decoders
            .iter()
            .filter(|c| c.starts_with("pcm_") || c.starts_with("adpcm_"))
        {
            assert!(bundled_audio(codec), "{codec}");
        }
        for codec in [
            "tak",
            "musepack8",
            "shorten",
            "adpcm_g726",
            "dsd_lsbf",
            "h264",
            "",
        ] {
            assert!(!bundled_audio(codec), "{codec}");
        }
    }

    #[test]
    fn a_file_scan_is_bounded_and_needs_a_positive_span() {
        assert!(FileScan::allowed(1) && FileScan::allowed(256 << 20));
        assert!(!FileScan::allowed(0) && !FileScan::allowed((256 << 20) + 1));
        assert_eq!(FileScan::span(0.5, 2.0), Some(1.5));
        assert_eq!(FileScan::span(-0.5, 0.5), Some(1.0));
        assert_eq!(FileScan::span(0.0, 86_400.0), Some(86_400.0));
        for (start, end) in [
            (0.0, 0.0),
            (2.0, 1.0),
            (0.0, 86_401.0),
            (f64::NAN, 1.0),
            (f64::NEG_INFINITY, 1.0),
            (0.0, f64::INFINITY),
            (0.0, f64::NAN),
        ] {
            assert_eq!(FileScan::span(start, end), None);
        }
    }

    #[test]
    fn raw_duration_requires_consistent_evidence() {
        let scan = RawTimeline::new("truehd", 5_000).unwrap();
        for (packets, ticks) in [(0, 0), (0, 1), (1, 0), (2, 1), (5_001, 5_001)] {
            assert_eq!(scan.finish(packets, ticks, 1, 48_000), None);
        }
        for (num, den) in [(0, 1), (1, 0), (-1, 1), (1, -1), (-1, -1)] {
            assert_eq!(scan.finish(1, 1, num, den), None);
        }
    }

    #[test]
    fn fallback_is_finite_for_every_capability_combination() {
        for bits in 0..8 {
            let [platform, own, software] = [1, 2, 4].map(|bit| bits & bit != 0);
            let mut candidates = Candidates {
                platform,
                own,
                software,
            };
            let order = [
                (platform, Decoder::Platform),
                (own, Decoder::Own),
                (software, Decoder::Software),
            ];
            for (_, decoder) in order.into_iter().filter(|(there, _)| *there) {
                assert_eq!(candidates.selected(), decoder);
                candidates.reject();
            }
            assert_eq!(candidates.selected(), Decoder::Unavailable);
            assert_eq!(candidates.reject(), Decoder::Unavailable);
            assert!(!candidates.last());
        }
    }

    #[test]
    fn a_decoder_is_the_last_one_without_any_other() {
        let all = Candidates {
            platform: true,
            own: false,
            software: true,
        };
        assert!(!all.last());
        assert!(
            Candidates {
                software: false,
                ..all
            }
            .last()
        );
        assert!(
            Candidates {
                platform: false,
                ..all
            }
            .last()
        );
    }

    #[test]
    fn a_lost_decoder_comes_back_at_the_same_place_every_time() {
        let mut renewals = Renewals::default();
        for _ in 0..1000 {
            assert_eq!(renewals.fail(true), Some(Renewal::Again));
        }
    }

    #[test]
    fn a_damaged_place_is_left_out_but_not_the_whole_film() {
        let mut renewals = Renewals::default();
        assert_eq!(renewals.fail(false), Some(Renewal::Again));
        assert_eq!(renewals.fail(false), Some(Renewal::Hardware));
        let mut parts = Vec::new();
        while let Some(renewal) = renewals.fail(false) {
            let Renewal::Behind(part) = renewal else {
                panic!("tried {renewal:?} twice");
            };
            parts.push(part);
        }
        assert!(parts.is_sorted() && parts.len() < 8);
        assert!(parts[0] <= Duration::from_millis(100));
        // Encoders put an independent picture every ten seconds or so.
        assert!(parts.last() > Some(&Duration::from_secs(10)));
        assert_eq!(renewals.fail(false), None);
        // A decoder that works again starts the count afresh.
        assert_eq!(renewals.fail(true), Some(Renewal::Again));
    }

    #[test]
    fn duration_depends_on_container_and_origin() {
        assert_eq!(duration("matroska,webm", 18.0, 12.0), Some(6.0));
        assert_eq!(duration("matroska,webm", 6.0, -0.02), Some(6.0));
        assert_eq!(duration("mpegts", 6.0, 1.4), Some(6.0));
        assert_eq!(duration("mov", f64::INFINITY, 0.0), None);
        assert_eq!(duration("mov", 0.0, 0.0), None);
    }

    #[test]
    fn picture_budget_resists_overflow() {
        assert!(valid_picture(4096, 2304));
        assert!(!valid_picture(4096, 2305));
        assert!(!valid_picture(u32::MAX, u32::MAX));
        assert!(!valid_picture(0, 1));
    }
}
