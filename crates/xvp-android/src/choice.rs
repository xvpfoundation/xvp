//! Which decoder gets a track.
//!
//! A device has several for the common codecs, and none of them is right for everything.
//! So this makes a list: the best one first, and whoever breaks leaves its place to the
//! next. The last ones are our own, which need nobody. Behind them comes FFmpeg, if the app
//! has it.

use crate::{
    ffmpeg,
    names::{Named, profile_of_sound},
    samples::Coding,
    track::mimes,
    wire::device::{Decoder, Device},
};
use std::{ffi::CStr, iter::once_with};
use xvp_core::{
    file::{Kind, Track},
    order::sort_by_key,
};
use xvp_native::playback::mime;

/// Somebody who can decode a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice<'a> {
    /// A decoder of the device.
    Device(&'a Decoder),
    /// One that this library brings, or none at all for sound without compression.
    Own,
    /// One of the add-on.
    Ffmpeg,
}

/// What the add-on can do. An app without it has nobody who says yes here.
#[derive(Clone, Copy)]
struct Help {
    /// Whether it decodes a codec, by FFmpeg's name for it.
    decodes: fn(&str) -> bool,
    /// Whether it reads a format, by FFmpeg's name for it.
    reads: fn(&str) -> bool,
}

/// Asking it loads the add-on, so everybody else is asked before.
const HELP: Help = Help {
    decodes: ffmpeg::decodes,
    reads: ffmpeg::reads,
};

/// What it could do in an app that lacks it, as far as anybody knows that.
const ABSENT: Help = Help {
    decodes: ffmpeg::absent::decodes,
    reads: |_| false,
};

/// Whether the app lacks the add-on, and that would most likely play what nobody here does.
/// `missing` has the MIME types of all tracks that nobody decodes. If there are none, no reader
/// knows the file, and then its first bytes tell.
pub fn needs_ffmpeg(missing: &[String], head: &[u8]) -> bool {
    would_help(missing, head) && ffmpeg::library().is_none()
}

fn would_help(missing: &[String], head: &[u8]) -> bool {
    if missing.is_empty() {
        return ffmpeg::absent::plays(head);
    }
    // A film without its sound is better than none, so its pictures decide.
    let is_picture = |mime: &&String| mime.starts_with("video/");
    let has_pictures = missing.iter().any(|mime| is_picture(&mime));
    let mut wanted = missing
        .iter()
        .filter(|mime| !has_pictures || is_picture(mime));
    wanted.any(|mime| {
        let mut codecs = codecs(mime).unwrap_or_default().split(',').map(str::trim);
        codecs.all(|codec| has(&Device::default(), codec, ABSENT))
    })
}

impl Choice<'_> {
    /// What the application hears about it.
    pub fn name(&self) -> &str {
        match self {
            Self::Device(decoder) => &decoder.name,
            Self::Own => "xvp",
            Self::Ffmpeg => "ffmpeg",
        }
    }
}

/// Codecs that this library decodes by itself.
fn is_own(codec: &str) -> bool {
    matches!(
        codec,
        "ac3" | "eac3" | "mjpeg" | "mpeg1video" | "mpeg2video"
    ) || is_better(codec)
        || Coding::of_track(codec).is_some()
}

/// Codecs that it decodes better than a device.
fn is_better(codec: &str) -> bool {
    match codec {
        // Those give out its pictures in the wrong order, and know only the simplest kind of it.
        "mpeg4" => true,
        // This is all of the sound, sooner than another process would even have answered.
        "adpcm_ima_qt" | "adpcm_ima_wav" | "adpcm_ms" | "alac" | "flac" | "mp1" | "mp2" => true,
        _ => false,
    }
}

/// What a decoder calls the codec of a track.
pub fn type_of(decoder: &Decoder, track: &Track) -> Option<&'static CStr> {
    let known = mimes(track.codec, track.dolby).iter().copied();
    known
        .into_iter()
        .find(|mime| mime.to_bytes() == decoder.mime.as_bytes())
}

/// All that can decode a track, the best one first. With `software`, the ones of the device
/// that run on the processor go in front.
pub fn choices<'a>(
    device: &'a Device,
    track: &Track,
    software: bool,
) -> impl Iterator<Item = Choice<'a>> + use<'a> {
    choices_with(device, track, software, HELP)
}

fn choices_with<'a>(
    device: &'a Device,
    track: &Track,
    software: bool,
    help: Help,
) -> impl Iterator<Item = Choice<'a>> + use<'a> {
    let wanted = mime(track);
    let wanted = wanted.as_deref().and_then(codecs);
    let wanted = wanted.and_then(Named::find);
    let known = mimes(track.codec, track.dolby);
    let mut found: Vec<_> = known
        .iter()
        .flat_map(|mime| {
            let all = device.decoders.iter();
            all.filter(|decoder| mime.to_bytes() == decoder.mime.as_bytes())
        })
        .filter(|decoder| is_usable(decoder))
        .collect();
    let is_picture = track.kind == Kind::Video;
    // The order of the device counts where these say the same.
    sort_by_key(&mut found, |decoder| {
        // Files often state a level that is too high, and then everybody says no. So
        // nobody is left out for that.
        let fits = wanted.is_none_or(|wanted| can(decoder, wanted));
        let fits = fits && (!is_picture || has_size(decoder, track));
        let is_right = !is_picture || decoder.is_software == software;
        let reasons = [is_last(device, decoder), !fits, !is_right];
        let add = |rank, reason| rank << 1 | u64::from(reason);
        reasons.into_iter().fold(0, add)
    });
    let mut choices: Vec<_> = found.into_iter().map(Choice::Device).collect();
    if is_better(track.codec) {
        choices.insert(0, Choice::Own);
    } else if is_own(track.codec) || track.codec == "mp3" {
        // What is called MP3 can be the second layer, which no decoder of a device takes.
        choices.push(Choice::Own);
    }
    let (codec, dolby) = (track.codec, track.dolby);
    if track.mirrored {
        // The decoders of a device can turn pictures and not mirror them. Whoever paints
        // them can do both.
        let paints = |choice: &Choice<'_>| !matches!(choice, Choice::Device(_));
        let mut own: Vec<_> = choices.extract_if(.., |choice| paints(choice)).collect();
        own.extend(can_help(help, codec, dolby).then_some(Choice::Ffmpeg));
        choices.splice(..0, own);
    }
    // Nobody looks for the add-on before everybody else has failed.
    let is_there = choices.contains(&Choice::Ffmpeg);
    let last = once_with(move || !is_there && can_help(help, codec, dolby));
    let last = last.filter(|helps| *helps).map(|_| Choice::Ffmpeg);
    choices.into_iter().chain(last)
}

/// Whether the add-on decodes a codec. It does not know the colors that Dolby has made.
fn can_help(help: Help, codec: &str, dolby: bool) -> bool {
    !dolby && (help.decodes)(codec)
}

/// Whether somebody here decodes everything that a MIME type names.
pub fn plays(device: &Device, mime: &str) -> bool {
    plays_with(device, mime, HELP)
}

fn plays_with(device: &Device, mime: &str, help: Help) -> bool {
    // There is no reader for segments of WebM.
    if mime.contains("/webm") {
        return false;
    }
    // Without names, nobody can tell before the first segment is here.
    let Some(codecs) = codecs(mime) else {
        return true;
    };
    codecs.split(',').all(|codec| {
        let codec = codec.trim();
        is_text(codec) || has(device, codec, help)
    })
}

/// Whether somebody here plays a whole file or stream with a MIME type.
pub fn plays_file(device: &Device, mime: &str) -> bool {
    plays_file_with(device, mime, HELP)
}

fn plays_file_with(device: &Device, mime: &str, help: Help) -> bool {
    let name = mime.split(';').next().unwrap_or_default().trim();
    let known = FILES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name));
    let codec = known.map(|(_, codec)| *codec).or_else(|| {
        let mut more = MORE.iter();
        let (_, format, codec) = more.find(|(known, ..)| known.eq_ignore_ascii_case(name))?;
        (help.reads)(format).then_some(*codec)
    });
    let Some(codec) = codec else {
        return false;
    };
    let mut codecs = codecs(mime).unwrap_or(codec).split(',').map(str::trim);
    codecs.all(|codec| codec.is_empty() || is_text(codec) || has(device, codec, help))
}

/// The files and streams that somebody here reads, and what is in them if the name says it.
const FILES: &[(&str, &str)] = &[
    ("application/dash+xml", ""),
    ("application/mp4", ""),
    ("application/ogg", ""),
    ("application/vnd.apple.mpegurl", ""),
    ("application/vnd.ms-sstr+xml", ""),
    ("application/webm", ""),
    ("application/x-mpegurl", ""),
    ("audio/3gpp", ""),
    ("audio/3gpp2", ""),
    ("audio/aac", "aac"),
    ("audio/aac-adts", "aac"),
    ("audio/aacp", "aac"),
    ("audio/ac3", "ac3"),
    ("audio/aiff", ""),
    ("audio/amr", "amr_nb"),
    ("audio/amr-wb", "amr_wb"),
    ("audio/eac3", "eac3"),
    ("audio/flac", "flac"),
    ("audio/m4a", ""),
    ("audio/matroska", ""),
    ("audio/mp3", "mp3"),
    ("audio/mp4", ""),
    ("audio/mpeg", "mp3"),
    ("audio/mpegurl", ""),
    ("audio/ogg", ""),
    ("audio/opus", "opus"),
    ("audio/vnd.wave", ""),
    ("audio/vorbis", "vorbis"),
    ("audio/wav", ""),
    ("audio/wave", ""),
    ("audio/webm", ""),
    ("audio/x-aac", "aac"),
    ("audio/x-ac3", "ac3"),
    ("audio/x-aifc", ""),
    ("audio/x-aiff", ""),
    ("audio/x-flac", "flac"),
    ("audio/x-hx-aac-adts", "aac"),
    ("audio/x-m4a", ""),
    ("audio/x-matroska", ""),
    ("audio/x-mp3", "mp3"),
    ("audio/x-mpeg", "mp3"),
    ("audio/x-mpegurl", ""),
    ("audio/x-ogg", ""),
    ("audio/x-pn-wav", ""),
    ("audio/x-wav", ""),
    ("video/3gpp", ""),
    ("video/3gpp2", ""),
    ("video/avi", ""),
    ("video/flv", ""),
    ("video/m4v", ""),
    ("video/matroska", ""),
    ("video/mp2p", ""),
    ("video/mp2t", ""),
    ("video/mp2ts", ""),
    ("video/mp4", ""),
    ("video/mpeg", ""),
    ("video/msvideo", ""),
    ("video/ogg", ""),
    ("video/quicktime", ""),
    ("video/vnd.avi", ""),
    ("video/vnd.dlna.mpeg-tts", ""),
    ("video/webm", ""),
    ("video/x-flv", ""),
    ("video/x-m4v", ""),
    ("video/x-matroska", ""),
    ("video/x-mpeg", ""),
    ("video/x-ms-vob", ""),
    ("video/x-msvideo", ""),
];

/// The files that only the add-on reads, FFmpeg's name for their format, and what is in them
/// if the name says it.
const MORE: &[(&str, &str, &str)] = &[
    ("application/mxf", "mxf", ""),
    ("application/vnd.ms-asf", "asf", ""),
    ("application/vnd.rn-realmedia", "rm", ""),
    ("application/vnd.rn-realmedia-vbr", "rm", ""),
    ("audio/ape", "ape", "ape"),
    ("audio/basic", "au", ""),
    ("audio/vnd.dts", "dts", "dts"),
    ("audio/vnd.dts.hd", "dts", "dts"),
    ("audio/x-ape", "ape", "ape"),
    ("audio/x-caf", "caf", ""),
    ("audio/x-ms-wma", "asf", ""),
    ("audio/x-musepack", "mpc8", "musepack8"),
    ("audio/x-pn-realaudio", "rm", ""),
    ("audio/x-tak", "tak", "tak"),
    ("audio/x-tta", "tta", "tta"),
    ("audio/x-wavpack", "wv", "wavpack"),
    ("video/dv", "dv", "dvvideo"),
    ("video/x-dv", "dv", "dvvideo"),
    ("video/x-ms-asf", "asf", ""),
    ("video/x-ms-wm", "asf", ""),
    ("video/x-ms-wmv", "asf", ""),
    ("video/x-pn-realvideo", "rm", ""),
];

/// The names of the codecs in a MIME type.
fn codecs(mime: &str) -> Option<&str> {
    let (_, codecs) = mime.split_once("codecs=")?;
    Some(codecs.trim_matches(['"', ' ']))
}

/// Subtitles need no decoder.
fn is_text(codec: &str) -> bool {
    let name = codec.split('.').next();
    matches!(name, Some("stpp" | "wvtt" | "tx3g" | "c608" | "c708"))
}

/// Whether somebody decodes what has this name in a MIME type.
fn has(device: &Device, name: &str, help: Help) -> bool {
    let Some(named) = Named::find(name) else {
        return can_help(help, family(name), false);
    };
    let known = mimes(named.codec, named.dolby);
    let mut decoders = device.decoders.iter();
    let is_here = is_own(named.codec)
        || decoders.any(|decoder| {
            let is_known = known
                .iter()
                .any(|mime| mime.to_bytes() == decoder.mime.as_bytes());
            is_known && is_usable(decoder) && can(decoder, named)
        });
    is_here || can_help(help, named.codec, named.dolby)
}

/// What FFmpeg calls a codec if Android has no word for this kind of it. Most of them have
/// the name of FFmpeg already.
fn family(name: &str) -> &str {
    let first = name.split('.').next().unwrap_or(name);
    match first {
        "avc1" | "avc3" => "h264",
        "hvc1" | "hev1" => "hevc",
        "vp09" => "vp9",
        "av01" => "av1",
        "mp4a" => "aac",
        "ap4h" | "ap4x" | "apch" | "apcn" | "apcs" | "apco" => "prores",
        "dtsl" => "dts",
        "vvc1" | "vvi1" => "vvc",
        _ => first,
    }
}

/// Whether anybody could use it like this. Some names only say that a decoder exists for
/// protected films, or for pictures that never pass through the app.
fn is_usable(decoder: &Decoder) -> bool {
    !decoder.name.ends_with(".secure") && !decoder.name.ends_with(".tunneled")
}

/// Whether a decoder says that it can do this.
fn can(decoder: &Decoder, named: Named) -> bool {
    if named.profiles == 0 || decoder.profiles.is_empty() {
        return true;
    }
    decoder.profiles.iter().any(|&(profile, level)| {
        let profile = match named.codec {
            "aac" => profile_of_sound(profile.cast_unsigned()),
            _ => profile,
        };
        profile & named.profiles != 0 && level >= named.level
    })
}

/// Whether the pictures are small enough, also if they stand upright.
fn has_size(decoder: &Decoder, track: &Track) -> bool {
    let (width, height) = decoder.size;
    let fits = |w: u32, h: u32| w <= width && h <= height;
    (width, height) == (0, 0) || fits(track.width, track.height) || fits(track.height, track.width)
}

/// Decoders that say more than they can.
fn is_last(device: &Device, decoder: &Decoder) -> bool {
    decoder.name == "OMX.qti.audio.decoder.flac" && device.level < 32
}

/// Whether a decoder shows its pictures somewhere else while it runs. On these devices, it
/// crashes, hangs, or shows nothing.
pub fn can_move(device: &Device) -> bool {
    let [_, model, name] = &device.names;
    let names: &[&str] = match device.level {
        ..=26 => &[
            "aquaman",
            "dangal",
            "dangaluhd",
            "dangalfhd",
            "magnolia",
            "machuca",
            "once",
            "oneday",
            "hweml",
            "oneplus5t",
            "whyred",
            "mido",
            "santoni",
        ],
        27 => &[
            "aquaman",
            "dangal",
            "dangaluhd",
            "dangalfhd",
            "magnolia",
            "machuca",
            "once",
            "oneday",
            "hweml",
        ],
        28 => &[
            "aquaman",
            "dangal",
            "dangaluhd",
            "dangalfhd",
            "magnolia",
            "machuca",
            "once",
            "oneday",
        ],
        _ => &[],
    };
    // Sticks for a television.
    const MODELS: &[&str] = &[
        "afta",
        "aftn",
        "aftr",
        "afteu011",
        "afteu014",
        "afteuff014",
        "aftjmst12",
        "aftkmst12",
        "aftso001",
    ];
    !names.contains(&&**name) && !MODELS.contains(&&**model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoder(name: &str, mime: &str, profiles: &[(i32, i32)]) -> Decoder {
        Decoder {
            name: name.to_owned(),
            mime: mime.to_owned(),
            is_software: name.starts_with("c2.android"),
            is_adaptive: true,
            size: if mime.starts_with("video") {
                (1920, 1088)
            } else {
                (0, 0)
            },
            profiles: profiles.to_vec(),
        }
    }

    /// A phone with a chip for two codecs.
    fn phone() -> Device {
        let decoders = [
            decoder(
                "c2.android.aac.decoder",
                "audio/mp4a-latm",
                &[(2, 0), (42, 0)],
            ),
            decoder("c2.android.opus.decoder", "audio/opus", &[]),
            decoder("c2.android.avc.decoder", "video/avc", &[(0x8, 0x1_0000)]),
            decoder("c2.chip.avc.decoder", "video/avc", &[(0x8, 0x800)]),
            decoder("c2.chip.avc.decoder.secure", "video/avc", &[(0x8, 0x800)]),
            decoder(
                "c2.chip.hevc.decoder",
                "video/hevc",
                &[(0x1, 0x1000), (0x2, 0x1000)],
            ),
        ];
        Device {
            level: 34,
            decoders: decoders.into(),
            ..Device::default()
        }
    }

    fn film(codec: &'static str, level: i32, size: (u32, u32)) -> Track {
        let mut track = crate::track::tests::film(codec, &[]);
        (track.profile, track.level) = (100, level);
        (track.width, track.height) = size;
        track
    }

    /// An app without the add-on.
    const ALONE: Help = Help {
        decodes: |_| false,
        reads: |_| false,
    };
    /// One that has it.
    const HELPED: Help = Help {
        decodes: |codec| ["h264", "av1", "hevc", "dts", "prores", "wmv2"].contains(&codec),
        reads: |format| format == "asf",
    };

    /// The names of all that can decode a track.
    fn names(device: &Device, track: &Track, software: bool, help: Help) -> String {
        let choices = choices_with(device, track, software, help);
        let names: Vec<_> = choices.map(|choice| choice.name().to_owned()).collect();
        names.join(" ")
    }

    #[test]
    fn the_chip_decodes_what_it_can() {
        let phone = phone();
        let of = |track: &Track, software| names(&phone, track, software, ALONE);
        let chip = "c2.chip.avc.decoder c2.android.avc.decoder";
        let software = "c2.android.avc.decoder c2.chip.avc.decoder";
        assert_eq!(of(&film("h264", 40, (1920, 1080)), false), chip);
        assert_eq!(of(&film("h264", 40, (1080, 1920)), false), chip);
        assert_eq!(of(&film("h264", 40, (1920, 1080)), true), software);
        // The chip says that this level is too much. If nobody else can do it, it tries.
        assert_eq!(of(&film("h264", 51, (1920, 1080)), false), software);
        assert_eq!(of(&film("h264", 62, (1920, 1080)), false), chip);
        assert_eq!(of(&film("vp9", 0, (640, 360)), false), "");
    }

    #[test]
    fn a_mirrored_film_goes_to_somebody_who_can_mirror_it() {
        let device = phone();
        let film = |codec| Track {
            mirrored: true,
            ..film(codec, 40, (1920, 1080))
        };
        let plain = names(&device, &film("h264"), false, ALONE);
        assert!(!plain.contains("ffmpeg"), "{plain}");
        let helped = names(&device, &film("h264"), false, HELPED);
        assert_eq!(helped, format!("ffmpeg {plain}"));
        // Our own decoder goes before the chip, too.
        let own = names(&device, &film("mpeg2video"), false, ALONE);
        assert!(own.starts_with("xvp"), "{own}");
    }

    #[test]
    fn a_mime_type_says_whether_the_device_plays_it() {
        let phone = phone();
        for mime in [
            "video/mp4",
            "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
            "video/mp4; codecs=\"avc1.42E01E,mp4a.40.29,wvtt\"",
            "video/mp4; codecs=\"hvc1.2.4.L120.B0\"",
            "video/mp4; codecs=\"avc1.640033\"",
            "audio/mp4; codecs=\"ec-3\"",
            "audio/mp4; codecs=\"mp4a.40.42\"",
            "audio/mp4; codecs=\"pcm_s24be\"",
        ] {
            assert!(plays_with(&phone, mime, ALONE), "{mime}");
        }
        for mime in [
            "video/mp4; codecs=\"\"",
            "video/mp4; codecs=\"avc1.64001F,\"",
            "video/mp4; codecs=\"hvc1.2.4.L153.B0\"",
            "video/mp4; codecs=\"avc1.64001F, dtsc\"",
            "video/mp4; codecs=\"av01.0.08M.08\"",
            "video/webm; codecs=\"vp09.00.10.08\"",
            "audio/mp4; codecs=\"mp4a.40.39\"",
        ] {
            assert!(!plays_with(&phone, mime, ALONE), "{mime}");
        }
    }

    #[test]
    fn a_file_can_have_a_type_of_its_own() {
        let mut phone = phone();
        for mime in [
            "video/x-matroska",
            "Video/WebM",
            "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"",
            "application/x-mpegURL",
            "audio/eac3",
        ] {
            assert!(plays_file_with(&phone, mime, ALONE), "{mime}");
        }
        for mime in [
            "",
            "text/html",
            "image/jpeg",
            "audio/mpeg",
            "video/webm; codecs=\"av01.0.08M.08\"",
        ] {
            assert!(!plays_file_with(&phone, mime, ALONE), "{mime}");
        }
        let names = ["audio/mpeg", "video/av01"];
        let decoders = names.map(|mime| decoder("c2.chip.decoder", mime, &[]));
        phone.decoders.extend(decoders);
        for mime in ["audio/mpeg", "video/webm; codecs=\"av01.0.08M.08\""] {
            assert!(plays_file_with(&phone, mime, ALONE), "{mime}");
        }
        assert!(FILES.iter().all(|(_, codec)| {
            let is_known = |codec| Named::find(codec).is_some();
            codec.is_empty() || is_known(codec)
        }));
    }

    #[test]
    fn every_file_of_the_engine_has_its_types() {
        let mut phone = phone();
        let names = [
            "audio/3gpp",
            "audio/amr-wb",
            "audio/flac",
            "audio/mpeg",
            "audio/opus",
            "audio/vorbis",
        ];
        let decoders = names.map(|mime| decoder("c2.chip.decoder", mime, &[]));
        phone.decoders.extend(decoders);
        // What Android calls them, and what servers and browsers do.
        for (format, types) in [
            (
                "MP4",
                "video/mp4 audio/mp4 application/mp4 audio/x-m4a video/x-m4v",
            ),
            ("MOV", "video/quicktime"),
            ("3GP", "video/3gpp video/3gpp2 audio/3gpp"),
            (
                "Matroska",
                "video/x-matroska audio/x-matroska video/webm audio/webm",
            ),
            ("AVI", "video/avi video/x-msvideo"),
            ("WAV", "audio/wav audio/x-wav audio/wave audio/vnd.wave"),
            ("AIFF", "audio/aiff audio/x-aiff"),
            ("FLAC", "audio/flac audio/x-flac"),
            ("Ogg", "application/ogg audio/ogg video/ogg audio/opus"),
            ("FLV", "video/x-flv video/flv"),
            ("a transport stream", "video/mp2t video/mp2ts"),
            ("a program stream", "video/mpeg video/mp2p"),
            ("MP3", "audio/mpeg audio/mp3"),
            ("AAC", "audio/aac audio/aac-adts audio/aacp"),
            ("AC-3", "audio/ac3 audio/eac3"),
            ("AMR", "audio/amr audio/amr-wb"),
        ] {
            for mime in types.split(' ') {
                assert!(plays_file(&phone, mime), "{format}: {mime}");
            }
        }
        for mime in [
            "video/x-ms-asf",
            "video/x-ms-wmv",
            "audio/x-ms-wma",
            "application/mxf",
            "application/vnd.rn-realmedia",
            "audio/x-caf",
            "audio/basic",
            "audio/midi",
            "text/plain",
        ] {
            assert!(!plays_file(&phone, mime), "{mime}");
        }
        assert!(
            FILES.is_sorted(),
            "nobody finds a type twice in a sorted list"
        );
    }

    #[test]
    fn our_own_decoders_come_last() {
        let mut phone = phone();
        let track = crate::track::tests::song("ac3", &[]);
        assert_eq!(names(&phone, &track, false, ALONE), "xvp");
        let vendor = decoder("c2.chip.ac3.decoder", "audio/ac3", &[]);
        phone.decoders.push(vendor);
        let names = names(&phone, &track, false, ALONE);
        assert_eq!(names, "c2.chip.ac3.decoder xvp");
    }

    #[test]
    fn old_films_get_our_own_decoder_first() {
        let mut phone = phone();
        let vendor = decoder("c2.chip.mpeg4.decoder", "video/mp4v-es", &[]);
        phone.decoders.push(vendor);
        let film = film("mpeg4", 0, (640, 480));
        let names = names(&phone, &film, false, ALONE);
        assert_eq!(names, "xvp c2.chip.mpeg4.decoder");
    }

    #[test]
    fn exact_sound_needs_no_device() {
        let mut phone = phone();
        let vendor = decoder("c2.chip.flac.decoder", "audio/flac", &[]);
        phone.decoders.push(vendor);
        let track = crate::track::tests::song("flac", &[]);
        let names = names(&phone, &track, false, ALONE);
        assert_eq!(names, "xvp c2.chip.flac.decoder");
        for name in ["mp2", "alac", "adpcm_ms", "mpeg1video", "mjpeg.C0.22.11.11"] {
            let mime = format!("video/mp4; codecs=\"{name}\"");
            assert!(plays_with(&phone, &mime, ALONE), "{name}");
        }
        let without_loss = "video/mp4; codecs=\"mjpeg.C3.11\"";
        assert!(!plays_with(&phone, without_loss, ALONE));
    }

    #[test]
    fn the_add_on_comes_behind_everybody_else() {
        let phone = phone();
        let of = |codec, software| {
            let film = film(codec, 40, (1920, 1080));
            names(&phone, &film, software, HELPED)
        };
        let chip = "c2.chip.avc.decoder c2.android.avc.decoder ffmpeg";
        let software = "c2.android.avc.decoder c2.chip.avc.decoder ffmpeg";
        assert_eq!(of("h264", false), chip);
        assert_eq!(of("h264", true), software);
        // On an old phone, nobody else has this one.
        assert_eq!(of("av1", false), "ffmpeg");
        assert_eq!(of("vp9", false), "");
        // It would get the colors wrong.
        let mut film = film("hevc", 0, (1920, 1080));
        film.dolby = true;
        assert_eq!(names(&phone, &film, false, HELPED), "");
    }

    #[test]
    fn nobody_looks_for_the_add_on_while_others_can_play_something() {
        const BROKEN: Help = Help {
            decodes: |codec| panic!("Somebody asked for {codec}"),
            reads: |format| panic!("Somebody asked for {format}"),
        };
        let phone = phone();
        let film = film("h264", 40, (1920, 1080));
        assert_eq!(
            choices_with(&phone, &film, false, BROKEN).take(2).count(),
            2
        );
        let mime = "video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"";
        assert!(plays_with(&phone, mime, BROKEN));
        assert!(plays_file_with(&phone, mime, BROKEN));
        assert!(!plays_file_with(&phone, "text/html", BROKEN));
    }

    #[test]
    fn a_failure_says_whether_the_add_on_would_help() {
        let would = |missing: &[&str], head: &[u8]| {
            let missing: Vec<_> = missing.iter().map(|mime| (*mime).to_owned()).collect();
            would_help(&missing, head)
        };
        let prores = "video/mp4; codecs=\"apcn\"";
        let dts = "audio/mp4; codecs=\"dts\"";
        for missing in [
            &[prores][..],
            &[prores, dts],
            &[dts],
            &["video/mp4; codecs=\"vvc1.1.L93\""],
            &["video/mp4; codecs=\"avc1.F4001F\", mp4a.40.2\""],
            // One of several is enough.
            &["video/mp4; codecs=\"dirac\"", prores],
        ] {
            assert!(would(missing, b""), "{missing:?}");
        }
        for missing in [
            &["video/mp4; codecs=\"dvh1.05.06\""][..],
            &["video/mp4; codecs=\"dirac\"", dts],
            &["audio/mp4; codecs=\"ac-4.02.01.03\""],
            &["video/mp4; codecs=\"\""],
            &["video/mp4"],
        ] {
            assert!(!would(missing, b".RMF"), "{missing:?}");
        }
        assert!(would(&[], b".RMF\0\0"));
        assert!(!would(&[], b"<!DOCTYPE html>"));
    }

    #[test]
    fn a_track_called_mp3_can_be_the_second_layer() {
        let mut phone = phone();
        let track = crate::track::tests::song("mp3", &[]);
        let vendor = decoder("c2.chip.mp3.decoder", "audio/mpeg", &[]);
        phone.decoders.push(vendor);
        let all = names(&phone, &track, false, ALONE);
        assert_eq!(all, "c2.chip.mp3.decoder xvp");
    }

    #[test]
    fn the_add_on_plays_what_nobody_else_knows() {
        let phone = phone();
        let films = [
            "av01.0.08M.08",
            "ap4h",
            "wmv2",
            "dtsc",
            // These are kinds of a codec that no phone decodes.
            "avc1.F4001F",
            "hvc1.4.10.L120.B0",
        ];
        for codec in films {
            let mime = format!("video/mp4; codecs=\"{codec}, mp4a.40.2\"");
            assert!(plays_with(&phone, &mime, HELPED), "{codec}");
            assert!(!plays_with(&phone, &mime, ALONE), "{codec}");
        }
        for mime in [
            "video/mp4; codecs=\"\"",
            "video/mp4; codecs=\"dvh1.05.06\"",
            "video/mp4; codecs=\"vp09.00.10.08\"",
        ] {
            assert!(!plays_with(&phone, mime, HELPED), "{mime}");
        }
        for mime in ["video/x-ms-wmv", "Audio/X-MS-WMA"] {
            assert!(plays_file_with(&phone, mime, HELPED), "{mime}");
            assert!(!plays_file_with(&phone, mime, ALONE), "{mime}");
        }
        assert!(!plays_file_with(&phone, "application/mxf", HELPED));
    }
}
