//! What the names of codecs in MIME types stand for on Android.

/// A codec by the names that Android has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    /// The name that a [`Track`](xvp_core::file::Track) has for it.
    pub codec: &'static str,
    /// Any of these profiles is right, as the numbers of a `CodecProfileLevel`. Zero if it
    /// does not matter.
    pub profiles: i32,
    /// At least this level, by its number there. Zero if it does not matter.
    pub level: i32,
    /// Whether only decoders know its colors that Dolby has made.
    pub dolby: bool,
}

impl Named {
    /// Find the codec of a name, as a MIME type or FFmpeg spells it.
    pub fn find(name: &str) -> Option<Self> {
        let mut parts = name.split('.');
        let first = parts.next()?;
        let parts: Vec<_> = parts.collect();
        match first {
            "avc1" | "avc3" => avc(&parts),
            "hvc1" | "hev1" => hevc(&parts),
            "vp09" => vp9(&parts),
            "av01" => av1(&parts),
            "dvh1" | "dvhe" => dolby(&parts),
            "mp4a" => mp4a(&parts),
            "mp4v" => mp4v(&parts),
            "mjpeg" => jpeg(&parts),
            _ if parts.is_empty() => plain(first).map(any),
            _ => None,
        }
    }
}

/// A codec of which every kind is right.
const fn any(codec: &'static str) -> Named {
    Named {
        codec,
        profiles: 0,
        level: 0,
        dolby: false,
    }
}

/// Codecs that have no more than a name.
fn plain(name: &str) -> Option<&'static str> {
    const SAME: &[&str] = &[
        "h264",
        "hevc",
        "vp9",
        "av1",
        "vp8",
        "h263",
        "mpeg4",
        "mpeg1video",
        "mpeg2video",
        "aac",
        "ac3",
        "eac3",
        "ac4",
        "mp3",
        "mp2",
        "mp1",
        "adpcm_ima_qt",
        "adpcm_ima_wav",
        "adpcm_ms",
        "alac",
        "flac",
        "opus",
        "vorbis",
        "dts",
        "truehd",
        "amr_nb",
        "amr_wb",
        "pcm_u8",
        "pcm_s8",
        "pcm_s16le",
        "pcm_s24le",
        "pcm_s32le",
        "pcm_s16be",
        "pcm_s24be",
        "pcm_s32be",
        "pcm_f32le",
        "pcm_f32be",
        "pcm_f64le",
        "pcm_f64be",
        "pcm_alaw",
        "pcm_mulaw",
    ];
    Some(match name {
        "ac-3" => "ac3",
        "ec-3" => "eac3",
        "ac-4" => "ac4",
        "fLaC" => "flac",
        "Opus" => "opus",
        "vp08" => "vp8",
        "samr" => "amr_nb",
        "sawb" => "amr_wb",
        "dtsc" | "dtsh" | "dtse" => "dts",
        "mlpa" => "truehd",
        _ => SAME.iter().find(|same| **same == name)?,
    })
}

fn avc(parts: &[&str]) -> Option<Named> {
    let (profile, limits, level) = match *parts {
        // Three numbers of two digits each.
        [name] if name.len() == 6 => {
            let name = u32::from_str_radix(name, 16).ok()?;
            ((name >> 16) as u8, (name >> 8) as u8, name as u8)
        }
        // Before there was a standard.
        [profile, level] => (profile.parse().ok()?, 0, level.parse().ok()?),
        _ => return None,
    };
    const BASELINE: i32 = 0x1 | 0x1_0000;
    const HIGH: i32 = 0x8;
    let profiles = match profile {
        // Every other decoder can do that too.
        66 => BASELINE | 0x2 | HIGH,
        77 => 0x2 | HIGH,
        88 => 0x4,
        // With both limits, it is the constrained kind.
        100 if limits & 0xc == 0xc => HIGH | 0x8_0000,
        100 => HIGH,
        110 => 0x10,
        122 => 0x20,
        244 => 0x40,
        _ => return None,
    };
    const LEVELS: [u8; 20] = [
        10, 9, 11, 12, 13, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52, 60, 61, 62,
    ];
    // Between 1 and 1.1 there is a level with a number of its own.
    let is_between = level == 11 && limits & 0x10 != 0 && matches!(profile, 66 | 77 | 88);
    Some(Named {
        profiles,
        level: number(&LEVELS, if is_between { 9 } else { level })?,
        ..any("h264")
    })
}

fn hevc(parts: &[&str]) -> Option<Named> {
    let [profile, _, tier, ..] = parts else {
        return None;
    };
    const HDR: i32 = 0x1000 | 0x2000;
    let profiles = match *profile {
        "1" => 0x1 | 0x2 | HDR,
        "2" => 0x2 | HDR,
        _ => return None,
    };
    const LEVELS: [u8; 13] = [30, 60, 63, 90, 93, 120, 123, 150, 153, 156, 180, 183, 186];
    let (tier, level) = tier.split_at_checked(1)?;
    let at = level.parse().ok().and_then(|level| place(&LEVELS, level))?;
    let first = match tier {
        "L" => 1,
        "H" => 2,
        _ => return None,
    };
    Some(Named {
        profiles,
        level: first << (2 * at),
        ..any("hevc")
    })
}

fn vp9(parts: &[&str]) -> Option<Named> {
    let [profile, level, depth, ..] = parts else {
        return None;
    };
    // The name has to say it, although the profile says it as well.
    depth.parse::<u8>().ok()?;
    let profiles = match *profile {
        "00" => 0x1,
        "01" => 0x2,
        "02" => 0x4 | 0x1000 | 0x4000,
        "03" => 0x8 | 0x2000 | 0x8000,
        _ => return None,
    };
    const LEVELS: [u8; 14] = [10, 11, 20, 21, 30, 31, 40, 41, 50, 51, 52, 60, 61, 62];
    Some(Named {
        profiles,
        level: number(&LEVELS, level.parse().ok()?)?,
        ..any("vp9")
    })
}

fn av1(parts: &[&str]) -> Option<Named> {
    let ["0", tier, depth, ..] = parts else {
        // Nobody has decoders for the others.
        return None;
    };
    let profiles = match *depth {
        "08" => 0x1 | 0x2,
        "10" => 0x2 | 0x1000 | 0x2000,
        _ => return None,
    };
    let level: u32 = tier.strip_suffix(['M', 'H'])?.parse().ok()?;
    Some(Named {
        profiles,
        // 31 stands for no limit at all.
        level: 1 << level.min(23),
        ..any("av1")
    })
}

fn dolby(parts: &[&str]) -> Option<Named> {
    match *parts {
        ["05", level] => Some(Named {
            profiles: 1 << 5,
            level: 1 << (level.parse::<u32>().ok()?.clamp(1, 13) - 1),
            dolby: true,
            ..any("hevc")
        }),
        // These are HEVC for everybody, and look right without Dolby Vision.
        ["04" | "07" | "08", ..] => hevc(&["2", "4", "L153"]),
        _ => None,
    }
}

/// Sound with the numbers of MPEG-4.
fn mp4a(parts: &[&str]) -> Option<Named> {
    Some(match *parts {
        ["40", kind] => match kind.parse::<u32>().ok()? {
            34 => any("mp3"),
            // Whoever knows the first one knows the other two, or plays them with less.
            2 | 5 | 29 => any("aac"),
            kind @ (1 | 3..=6 | 17 | 20 | 23 | 39 | 42) => Named {
                profiles: profile_of_sound(kind),
                ..any("aac")
            },
            _ => return None,
        },
        ["66" | "67" | "68"] => any("aac"),
        ["69" | "6B" | "6b"] => any("mp3"),
        ["a5" | "A5"] => any("ac3"),
        ["a6" | "A6"] => any("eac3"),
        ["a9" | "A9"] => any("dts"),
        ["ad" | "AD"] => any("opus"),
        ["dd" | "DD"] => any("vorbis"),
        _ => return None,
    })
}

/// The profiles of AAC are numbers and not bits, so they cannot be mixed. This makes them
/// different from all others.
pub const fn profile_of_sound(kind: u32) -> i32 {
    1 << (kind % 31)
}

fn mp4v(parts: &[&str]) -> Option<Named> {
    Some(match *parts {
        ["20", ..] => any("mpeg4"),
        ["60" | "61" | "62" | "63" | "64" | "65", ..] => any("mpeg2video"),
        _ => return None,
    })
}

/// The marker in front of a picture tells how it is coded. The others leave nothing out, or
/// have codes that no camera uses.
fn jpeg(parts: &[&str]) -> Option<Named> {
    let is_known = matches!(*parts, [] | ["C0" | "C1" | "C2", ..]);
    is_known.then_some(any("mjpeg"))
}

fn place(levels: &[u8], level: u8) -> Option<usize> {
    levels.iter().position(|known| *known == level)
}

/// The number of a level, if each one has a bit of its own.
fn number(levels: &[u8], level: u8) -> Option<i32> {
    place(levels, level).map(|at| 1 << at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str) -> (&'static str, i32, i32) {
        let named = Named::find(name).unwrap_or_else(|| panic!("{name} is unknown"));
        (named.codec, named.profiles, named.level)
    }

    #[test]
    fn names_have_the_numbers_of_android() {
        // From `MediaCodecInfo.CodecProfileLevel`.
        assert_eq!(found("avc1.640028"), ("h264", 0x8, 0x800));
        assert_eq!(found("avc1.64001F"), ("h264", 0x8, 0x200));
        assert_eq!(found("avc1.640c29"), ("h264", 0x8_0008, 0x1000));
        assert_eq!(found("avc3.42E01E"), ("h264", 0x1_000b, 0x100));
        assert_eq!(found("avc1.4d4033"), ("h264", 0xa, 0x8000));
        assert_eq!(found("avc1.66.30"), ("h264", 0x1_000b, 0x100));
        assert_eq!(found("avc1.42900b"), ("h264", 0x1_000b, 0x2));
        assert_eq!(found("hvc1.1.6.L93.B0"), ("hevc", 0x3003, 0x100));
        assert_eq!(found("hvc1.2.4.L153.B0"), ("hevc", 0x3002, 0x1_0000));
        assert_eq!(found("hev1.2.4.H183.B0"), ("hevc", 0x3002, 0x80_0000));
        assert_eq!(found("vp09.00.10.08"), ("vp9", 0x1, 0x1));
        assert_eq!(
            found("vp09.02.51.10.01.09.16.09.00"),
            ("vp9", 0x5004, 0x200)
        );
        assert_eq!(found("av01.0.08M.08"), ("av1", 0x3, 0x100));
        assert_eq!(found("av01.0.13H.10.0.110"), ("av1", 0x3002, 0x2000));
        assert_eq!(found("dvh1.05.06"), ("hevc", 0x20, 0x20));
        assert!(Named::find("dvh1.05.06").is_some_and(|named| named.dolby));
        assert_eq!(found("dvh1.08.06"), found("hvc1.2.4.L153"));
        assert_eq!(found("mp4a.40.2"), ("aac", 0, 0));
        assert_eq!(found("mp4a.40.02"), ("aac", 0, 0));
        assert_eq!(found("mp4a.40.42").0, "aac");
        assert_ne!(found("mp4a.40.42").1, found("mp4a.40.39").1);
        assert_eq!(found("mp4a.40.34").0, "mp3");
        assert_eq!(found("ac-3").0, "ac3");
        assert_eq!(found("mp4a.a6").0, "eac3");
        assert_eq!(found("mp4v.20.9").0, "mpeg4");
        assert_eq!(found("fLaC").0, "flac");
        assert_eq!(found("pcm_s24le").0, "pcm_s24le");
    }

    #[test]
    fn nonsense_has_no_name() {
        for name in [
            "",
            "nonsense",
            "avc1",
            "avc1.",
            "avc1.zzzzzz",
            "avc1.640028.1.2",
            "avc1.6400ff",
            "hvc1.1",
            "hvc1.1.6.L",
            "hvc1.1.6.Lä",
            "hvc1.1.6.X93",
            "hvc1.4.10.L120",
            "vp09.00.10",
            "vp09.09.10.08",
            "vp09.00.10.300",
            "av01.2.08M.12",
            "av01.0.08.08",
            "dvh1",
            "dvh1.05",
            "mp4a",
            "mp4a.40",
            "mp4a.40.99",
            "mp4v",
            "ac-3.1",
            "wvtt",
            "stpp",
            "pcm_dvd",
        ] {
            assert_eq!(Named::find(name), None, "{name}");
        }
    }
}
