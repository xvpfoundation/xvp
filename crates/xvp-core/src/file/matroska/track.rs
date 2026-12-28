//! Turn the entry of a track into the terms that every format shares.

use super::ebml::{Elements, float, text, uint};
use super::id;
use crate::file::Host;
use crate::file::flac;
use crate::file::track::{Kind, Packing, Track, ratio};
use crate::file::wave;
use crate::transmux::avc_signal;

/// What reading a track takes besides its description.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// How blocks name the track.
    pub number: u64,
    /// How tags name it, or 0.
    pub uid: u64,
    /// How long one frame lasts, in nanoseconds. Zero if unknown.
    pub frame: u64,
    /// What the encoder put in front of the first sample, in nanoseconds.
    pub delay: i64,
    /// How much of the sound a decoder has to see before it is right.
    pub settle: i64,
}

/// Read one entry. Nothing means that no player can do anything with the track,
/// and an error that this reader should decline the file. A `host` that is alone gets a
/// sound without a name rather than an error.
pub fn read(body: &[u8], scale: u64, host: Host) -> Result<Option<(Entry, Track)>, ()> {
    let Host {
        alone, equipped, ..
    } = host;
    let find = |name| {
        Elements(body)
            .find(|&(id, _)| id == name)
            .map(|(_, body)| body)
    };
    let number = |name, usual| find(name).map_or(usual, uint);
    let kind = match number(id::TRACK_TYPE, 0) {
        1 => Kind::Video,
        2 => Kind::Audio,
        17 => Kind::Text,
        33 => Kind::Other,
        _ => return Ok(None),
    };
    let Some(codec) = find(id::CODEC_ID).map(text) else {
        return Ok(None);
    };
    let mut entry = Entry {
        number: number(id::TRACK_NUMBER, 0),
        uid: number(id::TRACK_UID, 0),
        frame: number(id::DEFAULT_DURATION, 0),
        delay: number(id::CODEC_DELAY, 0).try_into().map_err(drop)?,
        settle: number(id::SEEK_PRE_ROLL, 0).try_into().map_err(drop)?,
    };
    // Times are in nanoseconds, however coarse the file is.
    let mut track = Track::new(kind, 1_000_000_000);
    track.grain = scale.try_into().map_err(drop)?;
    track.enabled = number(id::FLAG_ENABLED, 1) != 0 && number(id::FLAG_DEFAULT, 1) != 0;
    track.forced = number(id::FLAG_FORCED, 0) != 0;
    track.hearing_impaired = number(id::FLAG_HEARING_IMPAIRED, 0) != 0;
    track.commentary = number(id::FLAG_COMMENTARY, 0) != 0;
    track.description = number(id::FLAG_VISUAL_IMPAIRED, 0) != 0;
    track.title = find(id::NAME).map(text).unwrap_or_default();
    // With the newer tag of BCP 47, the older code does not count.
    let language = find(id::LANGUAGE_TAG).or_else(|| find(id::LANGUAGE));
    track.language = language.map_or_else(|| "eng".to_owned(), text);
    if track.language == "und" {
        track.language.clear();
    }
    let mut private = find(id::CODEC_PRIVATE).unwrap_or_default().to_vec();
    if let Some(encodings) = find(id::CONTENT_ENCODINGS) {
        track.packing = packing(encodings, &mut private).ok_or(())?;
    }
    match kind {
        Kind::Video => {
            if entry.frame > 0 {
                track.rate = 1e9 / entry.frame as f64;
            }
            let mappings = Elements(body).filter(|&(name, _)| name == id::BLOCK_ADDITION_MAPPING);
            for (_, mapping) in mappings {
                let find = |name| Elements(mapping).find(|&(id, _)| id == name);
                let kind = find(id::BLOCK_ADD_ID_TYPE).map_or(0, |(_, body)| uint(body));
                // The four letters dvcC, dvvC or dvwC.
                if let Some((_, record)) = find(id::BLOCK_ADD_ID_EXTRA_DATA)
                    && matches!(kind, 0x6476_6343 | 0x6476_7643 | 0x6476_7743)
                {
                    track.describe_dolby(record).ok_or(())?;
                    track.record((kind as u32).to_be_bytes(), record);
                }
            }
            let video = find(id::VIDEO).ok_or(())?;
            shape(&mut track, video).ok_or(())?;
            picture(&mut track, &codec, private, video).ok_or(())?;
        }
        Kind::Audio => {
            let audio = find(id::AUDIO).unwrap_or_default();
            if sound(&mut track, &codec, private, audio, equipped).is_none() {
                if !alone {
                    return Err(());
                }
                track.codec = "";
                track.config.clear();
            }
            if entry.frame == 0 {
                entry.frame = usual_frame(&track);
            }
        }
        // A subtitle that nobody knows is one that cannot be chosen.
        Kind::Text => caption(&mut track, &codec, private),
        Kind::Other => {}
    }
    Ok(Some((entry, track)))
}

// How frames are stored. Files name the encodings in the order of encoding. More
// than one, encryption and rare compressions are for the general demuxer.
fn packing(encodings: &[u8], private: &mut Vec<u8>) -> Option<Packing> {
    let mut all = Elements(encodings).filter(|&(name, _)| name == id::CONTENT_ENCODING);
    let Some((_, encoding)) = all.next() else {
        return Some(Packing::Plain);
    };
    if all.next().is_some() {
        return None;
    }
    let find = |body, name| {
        Elements(body)
            .find(|&(id, _)| id == name)
            .map(|(_, body)| body)
    };
    if find(encoding, id::CONTENT_ENCODING_TYPE).map_or(0, uint) != 0 {
        return None;
    }
    let scope = find(encoding, id::CONTENT_ENCODING_SCOPE).map_or(1, uint);
    let compression = find(encoding, id::CONTENT_COMPRESSION).unwrap_or_default();
    let settings = find(compression, id::CONTENT_COMP_SETTINGS).unwrap_or_default();
    let algorithm = find(compression, id::CONTENT_COMP_ALGO).map_or(0, uint);
    if scope & 2 != 0 && !private.is_empty() {
        // Only what needs no decompression is worth it for a few bytes.
        if algorithm != 3 {
            return None;
        }
        private.splice(..0, settings.iter().copied());
    }
    match (scope & 1, algorithm) {
        (0, _) => Some(Packing::Plain),
        (_, 0) => Some(Packing::Zlib),
        (_, 3) => Some(Packing::Prefix(settings.to_vec())),
        _ => None,
    }
}

fn shape(track: &mut Track, video: &[u8]) -> Option<()> {
    let number = |name, usual| {
        let mut all = Elements(video);
        all.find(|&(id, _)| id == name)
            .map_or(usual, |(_, body)| uint(body))
    };
    // One eye beside the other, or cut edges.
    if number(id::STEREO_MODE, 0) != 0 || id::PIXEL_CROPS.iter().any(|&side| number(side, 0) != 0) {
        return None;
    }
    let (width, height) = (number(id::PIXEL_WIDTH, 0), number(id::PIXEL_HEIGHT, 0));
    track.width = width.try_into().ok().filter(|&width| width > 0)?;
    track.height = height.try_into().ok().filter(|&height| height > 0)?;
    let (across, down) = (number(id::DISPLAY_WIDTH, 0), number(id::DISPLAY_HEIGHT, 0));
    // Whatever the unit, the two make a shape, unless it is unknown.
    if across > 0 && down > 0 && number(id::DISPLAY_UNIT, 0) != 4 {
        track.aspect = fraction(across.checked_mul(height)?, down.checked_mul(width)?)?;
    }
    for (name, body) in Elements(video) {
        match name {
            id::COLOUR => {
                let part = |name, usual| {
                    let mut all = Elements(body);
                    let found = all.find(|&(id, _)| id == name);
                    found.map_or(Some(usual), |(_, body)| uint(body).try_into().ok())
                };
                let color = [
                    part(id::PRIMARIES, 2)?,
                    part(id::TRANSFER_CHARACTERISTICS, 2)?,
                    part(id::MATRIX_COEFFICIENTS, 2)?,
                    // 1 is limited here, and 2 is full.
                    u16::from(part(id::RANGE, 0)? == 2),
                ];
                track.color = (color != [2, 2, 2, 0]).then_some(color);
                brightness(track, body);
            }
            id::PROJECTION => {
                let part = |name| Elements(body).find(|&(id, _)| id == name);
                if part(id::PROJECTION_TYPE).map_or(0, |(_, body)| uint(body)) != 0 {
                    return None; // A sphere.
                }
                let turn = |name| part(name).map_or(0., |(_, body)| float(body)).round();
                let roll = turn(id::PROJECTION_POSE_ROLL);
                if roll % 90. != 0. {
                    return None;
                }
                track.rotation = (roll as i32).rem_euclid(360);
                // The back of a flat picture is its mirror image. FFmpeg writes it so.
                let back = turn(id::PROJECTION_POSE_YAW).abs() == 180.;
                track.mirrored = back && turn(id::PROJECTION_POSE_PITCH) == 0.;
            }
            _ => {}
        }
    }
    Some(())
}

// What the pictures were made for, as the boxes `mdcv` and `clli` of MP4 have it.
fn brightness(track: &mut Track, colour: &[u8]) {
    let find = |body, name| {
        let mut all = Elements(body);
        all.find(|&(id, _)| id == name).map(|(_, body)| body)
    };
    if let Some(screen) = find(colour, id::MASTERING_METADATA) {
        // In steps of 0.00002, and of 0.0001 candelas on a square meter.
        let step = |name, scale: f64, most: f64| {
            let count = (float(find(screen, name)?) * scale).round();
            (0. ..=most).contains(&count).then_some(count)
        };
        let places = id::CHROMATICITIES.map(|name| step(name, 5e4, 5e4));
        let lights = id::LUMINANCES.map(|name| step(name, 1e4, u32::MAX.into()));
        let places: Option<Vec<_>> = places.into_iter().collect();
        if let (Some(places), [Some(most), Some(least)]) = (places, lights) {
            let mut record: Vec<_> = (places.iter())
                .flat_map(|&place| (place as u16).to_be_bytes())
                .collect();
            record.extend((most as u32).to_be_bytes());
            record.extend((least as u32).to_be_bytes());
            track.record(*b"mdcv", &record);
        }
    }
    let light = [id::MAX_CLL, id::MAX_FALL].map(|name| find(colour, name).map_or(0, uint));
    if light != [0, 0] {
        // Zero stands for one that nobody knows.
        let light = light.map(|light| u16::try_from(light).unwrap_or(0).to_be_bytes());
        track.record(*b"clli", light.as_flattened());
    }
}

// The same shape of a pixel in numbers that fit.
fn fraction(mut width: u64, mut height: u64) -> Option<(u32, u32)> {
    // The page of a file can be a pixel short of the shape that it means.
    if width.abs_diff(height) * 500 < width {
        return Some((1, 1));
    }
    while width > u32::MAX.into() || height > u32::MAX.into() {
        (width, height) = (width / 2, height / 2);
    }
    let (width, height) = ratio(width as u32, height as u32);
    (width > 0 && height > 0).then_some((width, height))
}

fn picture(track: &mut Track, codec: &str, private: Vec<u8>, video: &[u8]) -> Option<()> {
    track.codec = match codec {
        "V_MPEG4/ISO/AVC" => "h264",
        "V_MPEGH/ISO/HEVC" => "hevc",
        "V_MPEGI/ISO/VVC" => "vvc",
        "V_AV1" => "av1",
        "V_VP8" => "vp8",
        "V_VP9" => "vp9",
        "V_MPEG1" => "mpeg1video",
        "V_MPEG2" => "mpeg2video",
        "V_MPEG4/ISO/SP" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/AP" => "mpeg4",
        "V_MPEG4/MS/V3" => "msmpeg4v3",
        "V_THEORA" => "theora",
        "V_PRORES" => "prores",
        "V_MJPEG" => "mjpeg",
        "V_FFV1" => "ffv1",
        "V_DIRAC" => "dirac",
        "V_MS/VFW/FOURCC" => {
            // A BITMAPINFOHEADER. What follows it belongs to the codec.
            let name: [u8; 4] = private.get(16..20)?.try_into().ok()?;
            track.config = private.get(40..)?.to_vec();
            track.codec = match &name.map(|letter| letter.to_ascii_uppercase()) {
                b"XVID" | b"DIVX" | b"DX50" | b"MP4V" | b"FMP4" => "mpeg4",
                b"DIV3" | b"MP43" => "msmpeg4v3",
                b"MJPG" => "mjpeg",
                b"WMV1" => "wmv1",
                b"WMV2" => "wmv2",
                b"WMV3" => "wmv3",
                b"WVC1" => "vc1",
                b"FFV1" => "ffv1",
                _ => return None,
            };
            return Some(());
        }
        _ => return None,
    };
    match track.codec {
        "h264" => {
            track.describe_avc(&private)?;
            if let Some(signal) = avc_signal(&private)
                && track.aspect == (0, 0)
                && let Some((width, height)) = signal.aspect
            {
                track.aspect = ratio(width, height);
            }
        }
        "hevc" => track.describe_hevc(&private)?,
        "av1" => {
            // Old files leave it out.
            if let Some(&[0x81, state, ..]) = private.first_chunk::<4>() {
                track.profile = (state >> 5).into();
                track.level = (state & 31).into();
            } else {
                return None;
            }
        }
        "vp9" => {
            // Features by number, each with its length. The first frame tells too.
            let mut rest = &private[..];
            let (mut depth, mut chroma) = (None, None);
            while let [name, length, tail @ ..] = rest {
                let (value, tail) = tail.split_at_checked((*length).into())?;
                match (name, value) {
                    (1, &[profile]) => track.profile = profile.into(),
                    (2, &[level]) => track.level = level.into(),
                    (3, &[bits]) => depth = Some(bits),
                    (4, &[format]) => chroma = Some(format),
                    _ => {}
                }
                rest = tail;
            }
            vp9(track, video, depth, chroma);
            return Some(());
        }
        _ => {}
    }
    track.config = private;
    Some(())
}

fn sound(
    track: &mut Track,
    codec: &str,
    mut private: Vec<u8>,
    audio: &[u8],
    equipped: bool,
) -> Option<()> {
    let find = |name| {
        Elements(audio)
            .find(|&(id, _)| id == name)
            .map(|(_, body)| body)
    };
    let rate = find(id::SAMPLING_FREQUENCY).map_or(8000., float);
    let output = find(id::OUTPUT_SAMPLING_FREQUENCY).map_or(0., float);
    let hertz = if output > 0. { output } else { rate };
    if !(1. ..=1e6).contains(&hertz) {
        return None;
    }
    track.sample_rate = hertz.round() as u32;
    track.channels = find(id::CHANNELS).map_or(1, uint).try_into().ok()?;
    if !(1..=64).contains(&track.channels) {
        return None;
    }
    let depth = find(id::BIT_DEPTH).map_or(0, uint);
    let mut tag = None;
    let name = match codec {
        "A_MS/ACM" => {
            // A WAVEFORMATEX, and then what belongs to the codec.
            tag = Some(u16::from_le_bytes(*private.first_chunk()?));
            private.drain(..private.len().min(18));
            ""
        }
        name => name,
    };
    let aac = name.strip_prefix("A_AAC").is_some_and(|rest| {
        rest.is_empty() || rest.starts_with("/MPEG2/") || rest.starts_with("/MPEG4/")
    });
    track.codec = match (name, tag, depth) {
        _ if aac => "aac",
        ("A_OPUS", ..) => "opus",
        ("A_VORBIS", ..) => "vorbis",
        ("A_FLAC", ..) => "flac",
        ("A_AC3" | "A_AC3/BSID9" | "A_AC3/BSID10", ..) | (_, Some(0x2000), _) => "ac3",
        ("A_EAC3", ..) => "eac3",
        ("A_MPEG/L3", ..) | (_, Some(0x55), _) => "mp3",
        ("A_MPEG/L2", ..) | (_, Some(0x50), _) => "mp2",
        ("A_MPEG/L1", ..) => "mp1",
        (_, Some(tag @ (wave::IMA | wave::MICROSOFT)), _) if equipped => wave::adpcm(tag),
        ("A_DTS" | "A_DTS/EXPRESS" | "A_DTS/LOSSLESS", ..) | (_, Some(0x2001), _) => "dts",
        ("A_TRUEHD", ..) => "truehd",
        ("A_MLP", ..) => "mlp",
        ("A_ALAC", ..) => "alac",
        ("A_TTA1", ..) => "tta",
        ("A_WAVPACK4", ..) => "wavpack",
        ("A_PCM/INT/LIT" | "A_PCM/INT/BIG", _, 8) => "pcm_u8",
        ("A_PCM/INT/LIT", _, 16) => "pcm_s16le",
        ("A_PCM/INT/LIT", _, 24) => "pcm_s24le",
        ("A_PCM/INT/LIT", _, 32) => "pcm_s32le",
        ("A_PCM/INT/BIG", _, 16) => "pcm_s16be",
        ("A_PCM/INT/BIG", _, 24) => "pcm_s24be",
        ("A_PCM/INT/BIG", _, 32) => "pcm_s32be",
        ("A_PCM/FLOAT/IEEE", _, 32) => "pcm_f32le",
        ("A_PCM/FLOAT/IEEE", _, 64) => "pcm_f64le",
        _ => return None,
    };
    match track.codec {
        "aac" => {
            if private.is_empty() {
                private = synthesize(name, rate, output, track.channels)?;
            }
            if track.describe_aac(&private).is_none() {
                // The decoder of a browser may not know what the layout is.
                equipped.then_some(())?;
                track.describe_layout(&private)?;
            }
        }
        "opus" => {
            if private.len() < 19 || !private.starts_with(b"OpusHead") {
                return None;
            }
            track.channels = private[9].into();
            track.sample_rate = 48_000;
        }
        "vorbis" if private.is_empty() => return None,
        "flac" => {
            // The name of the native format, and its first metadata block.
            let block = private.strip_prefix(b"fLaC")?.get(..38)?;
            if block[0] & 127 != 0 || block[1..4] != [0, 0, 34] {
                return None;
            }
            flac::place(track, private.get(42..).unwrap_or_default());
            private = block[4..].to_vec();
        }
        "alac" => track.record(*b"alac", &[&[0; 4], &private[..]].concat()),
        "mp1" | "mp2" | "mp3" | "ac3" | "eac3" => private.clear(),
        _ => {}
    }
    track.config = private;
    (track.channels > 0).then_some(())
}

// Old files put the configuration of AAC into the name of the codec.
fn synthesize(name: &str, rate: f64, output: f64, channels: u32) -> Option<Vec<u8>> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let index = |hertz: f64| {
        let index = RATES
            .iter()
            .position(|&rate| f64::from(rate) == hertz.round());
        index.map(|index| index as u64)
    };
    let kind = match name.split('/').nth(2) {
        Some("MAIN") => 1,
        Some("LC") | None => 2,
        Some("SSR") => 3,
        Some("LTP") => 4,
        _ => return None,
    };
    let layout = u64::from(if channels == 8 { 7 } else { channels });
    let mut bits = kind << 11 | index(rate)? << 7 | layout << 3;
    if name.ends_with("/SBR") {
        // The upper band, as older players skip it.
        let output = if output > 0. { output } else { rate * 2. };
        bits = bits << 24 | 0x2b7 << 13 | 5 << 8 | 1 << 7 | index(output)? << 3;
        return Some(bits.to_be_bytes()[3..].to_vec());
    }
    (layout < 8).then(|| (bits as u16).to_be_bytes().to_vec())
}

// Most sound has frames of one length, which a file can leave out.
fn usual_frame(track: &Track) -> u64 {
    let samples = match track.codec {
        "aac" => return 1024 * 1_000_000_000 / u64::from(track.core_rate().max(1)),
        "mp3" if track.sample_rate < 32_000 => 576,
        "mp2" | "mp3" => 1152,
        "mp1" => 384,
        "ac3" => 1536,
        _ => return 0,
    };
    samples * 1_000_000_000 / u64::from(track.sample_rate.max(1))
}

fn caption(track: &mut Track, codec: &str, private: Vec<u8>) {
    (track.codec, track.packing) = match (codec, std::mem::take(&mut track.packing)) {
        ("S_TEXT/UTF8" | "S_TEXT/ASCII", packing) => ("subrip", packing),
        ("S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA", packing) => ("ass", packing),
        ("S_TEXT/WEBVTT", packing) => ("webvtt", packing),
        // WebM puts an identifier and the settings of a cue before its text.
        ("D_WEBVTT/SUBTITLES" | "D_WEBVTT/CAPTIONS", Packing::Plain) => {
            ("webvtt", Packing::Lines(2))
        }
        ("S_HDMV/PGS", packing) => ("hdmv_pgs_subtitle", packing),
        ("S_VOBSUB", packing) => ("dvd_subtitle", packing),
        ("S_DVBSUB", packing) => ("dvb_subtitle", packing),
        ("S_HDMV/TEXTST", packing) => ("hdmv_text_subtitle", packing),
        (_, packing) => ("", packing),
    };
    track.config = private;
}

/// Describe VP9 as the box `vpcC` of MP4 does, from the settings of a track of `video`. The
/// first frame can correct it.
pub fn vp9(track: &mut Track, video: &[u8], depth: Option<u8>, chroma: Option<u8>) {
    let colour = Elements(video).find(|&(id, _)| id == id::COLOUR);
    let part = |name| {
        let mut all = Elements(colour.map_or(&[], |(_, body)| body));
        all.find(|&(id, _)| id == name).map(|(_, body)| uint(body))
    };
    let profile = track.profile.clamp(0, 3) as u8;
    let depth = depth.or_else(|| part(id::BITS_PER_CHANNEL)?.try_into().ok());
    let depth = depth.filter(|depth| [8, 10, 12].contains(depth));
    let depth = depth.unwrap_or(if profile < 2 { 8 } else { 10 });
    // Colors for each fourth pixel, between two rows or beside it, then for half of the
    // pixels, and for all of them.
    let chroma = chroma.filter(|&chroma| chroma <= 3).unwrap_or_else(|| {
        let sites = [id::CHROMA_SITING_HORZ, id::CHROMA_SITING_VERT].map(part);
        let coarse = [id::CHROMA_SUBSAMPLING_HORZ, id::CHROMA_SUBSAMPLING_VERT].map(part);
        match coarse {
            [Some(1), Some(0)] => 2,
            [Some(0), Some(0)] => 3,
            [None, None] if profile & 1 == 1 => 3,
            _ if sites == [Some(1), Some(2)] => 0,
            _ => 1,
        }
    });
    let level = u8::try_from(track.level).unwrap_or(0);
    let color = track.color.unwrap_or([2, 2, 2, 0]);
    let [primaries, transfer, matrix, full] = color.map(|part| u8::try_from(part).unwrap_or(2));
    let look = depth << 4 | chroma << 1 | full;
    let record = [
        1, 0, 0, 0, profile, level, look, primaries, transfer, matrix, 0, 0,
    ];
    track.record(*b"vpcC", &record);
}

// The record that the function above made.
fn vp9_record(track: &mut Track) -> Option<&mut [u8; 12]> {
    let (_, record) = (track.records.iter_mut()).find(|(name, _)| name == b"vpcC")?;
    record.first_chunk_mut()
}

/// How much of a frame of VP9 [`describe_vp9`] wants to see.
pub const VP9_HEAD: usize = 6;

/// Take what the first frame of a VP9 track states, if the file does not.
pub fn describe_vp9(track: &mut Track, frame: &[u8]) {
    let profile = vp9_profile(frame).unwrap_or(0);
    track.profile = profile;
    let Some(record) = vp9_record(track) else {
        return;
    };
    record[4] = profile as u8;
    let (mut depth, mut chroma) = (record[6] >> 4, record[6] >> 1 & 7);
    // More bits and finer colors have profiles of their own.
    if profile >= 2 {
        depth = depth.max(10);
    }
    if profile & 1 == 1 && chroma < 2 {
        chroma = 3;
    }
    if let Some(&[a, b, c, d, e, f]) = frame.first_chunk::<VP9_HEAD>() {
        let bits = u64::from_be_bytes([a, b, c, d, e, f, 0, 0]);
        // The highest profile has a bit more in front of the rest.
        let bits = if profile == 3 { bits << 1 } else { bits };
        let bit = |at: u32| (bits >> (63 - at) & 1) as u8;
        // Only a key picture has this name in it, and tells about its colors.
        if bit(4) == 0 && bit(5) == 0 && bits >> 32 & 0xff_ffff == 0x49_8342 {
            let at = if profile >= 2 { 33 } else { 32 };
            if profile >= 2 {
                depth = 10 + 2 * bit(32);
            }
            let red_green_blue = bits >> (61 - at) & 7 == 7;
            if profile & 1 == 1 {
                let halves = !red_green_blue && [bit(at + 4), bit(at + 5)] == [1, 0];
                chroma = if halves { 2 } else { 3 };
            }
        }
    }
    record[6] = depth << 4 | chroma << 1 | record[6] & 1;
}

/// Fill in the level of VP9 once the rate of the pictures is known: the lowest one that
/// allows as many.
pub fn level_vp9(track: &mut Track) {
    /// Pixels in a second and in a picture that a level allows.
    const LEVELS: [(u8, f64, u64); 14] = [
        (10, 829_440., 36_864),
        (11, 2_764_800., 73_728),
        (20, 4_608_000., 122_880),
        (21, 9_216_000., 245_760),
        (30, 20_736_000., 552_960),
        (31, 36_864_000., 983_040),
        (40, 83_558_400., 2_228_224),
        (41, 160_432_128., 2_228_224),
        (50, 311_951_360., 8_912_896),
        (51, 588_251_136., 8_912_896),
        (52, 1_176_502_272., 8_912_896),
        (60, 1_176_502_272., 35_651_584),
        (61, 2_353_004_544., 35_651_584),
        (62, 4_706_009_088., 35_651_584),
    ];
    let size = u64::from(track.width) * u64::from(track.height);
    let speed = size as f64 * track.rate;
    if let Some(record) = vp9_record(track)
        && record[5] == 0
    {
        let mut levels = LEVELS.iter();
        let level = levels.find(|&&(_, second, picture)| speed <= second && size <= picture);
        record[5] = level.map_or(62, |&(level, ..)| level);
    }
}

/// The profile that the first frame of a VP9 track states.
pub fn vp9_profile(frame: &[u8]) -> Option<i32> {
    let &first = frame.first()?;
    // Two bits of marker, and then the profile with its lower bit first.
    (first >> 6 == 2).then(|| (first >> 5 & 1 | first >> 3 & 2).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_aac_configuration_follows_from_the_name() {
        let config = synthesize("A_AAC/MPEG4/LC", 48_000., 0., 2);
        assert_eq!(config, Some(vec![0x11, 0x90]));
        let config = synthesize("A_AAC/MPEG4/LC/SBR", 24_000., 48_000., 2).unwrap();
        let mut track = Track::new(Kind::Audio, 1);
        track.describe_aac(&config).unwrap();
        assert_eq!((track.sample_rate, track.channels), (48_000, 2));
        assert_eq!(synthesize("A_AAC/MPEG4/LC", 47_000., 0., 2), None);
    }

    #[test]
    fn vp9_profiles_have_their_lower_bit_first() {
        assert_eq!(vp9_profile(&[0b1000_0010]), Some(0));
        assert_eq!(vp9_profile(&[0b1010_0010]), Some(1));
        assert_eq!(vp9_profile(&[0b1001_0010]), Some(2));
        assert_eq!(vp9_profile(&[0b0010_0010]), None);
        assert_eq!(vp9_profile(&[]), None);
    }

    #[test]
    fn an_almost_square_pixel_is_square() {
        assert_eq!(fraction(1920 * 1080, 1080 * 1920), Some((1, 1)));
        assert_eq!(fraction(854 * 480, 480 * 853), Some((1, 1)));
        assert_eq!(fraction(1024 * 576, 576 * 720), Some((64, 45)));
    }
}
