//! Describe a track by its codec, its configuration and its first packet.
//!
//! The old form says how sound is stored in every tag, but not always right. Frames that
//! tell it themselves count more, and so do the headers of pictures.

use super::notes::Notes;
use super::picture;
use super::sound::Form;
use super::tag::{
    AAC, AC3, ADPCM, ALAW, AV1, AVC, EAC3, FLAC, HEVC, MILLI, MP3, MULAW, NELLYMOSER,
    NELLYMOSER_8K, NELLYMOSER_16K, OPUS, PCM, PCM_LITTLE, SCREEN, SCREEN_2, SORENSON, SPEEX, Tag,
    VP6, VP6_ALPHA, VP8, VP9,
};
use crate::file::avi::{Frames, frame};
use crate::file::matroska::{describe_vp9, vp9, vp9_profile};
use crate::file::track::{Kind, Track, ratio};
use crate::transmux::{AvcLayout, avc_signal};

/// The name of a codec, as FFmpeg spells it.
pub fn name(kind: Kind, codec: u32) -> Option<&'static str> {
    Some(match (kind, codec) {
        (Kind::Video, AVC) => "h264",
        (Kind::Video, HEVC) => "hevc",
        (Kind::Video, AV1) => "av1",
        (Kind::Video, VP9) => "vp9",
        (Kind::Video, VP8) => "vp8",
        (Kind::Video, SORENSON) => "flv1",
        (Kind::Video, VP6) => "vp6f",
        (Kind::Video, VP6_ALPHA) => "vp6a",
        (Kind::Video, SCREEN) => "flashsv",
        (Kind::Video, SCREEN_2) => "flashsv2",
        (Kind::Audio, AAC) => "aac",
        (Kind::Audio, MP3) => "mp3",
        (Kind::Audio, OPUS) => "opus",
        (Kind::Audio, FLAC) => "flac",
        (Kind::Audio, AC3) => "ac3",
        (Kind::Audio, EAC3) => "eac3",
        (Kind::Audio, PCM | PCM_LITTLE) => "pcm_s16le",
        (Kind::Audio, ALAW) => "pcm_alaw",
        (Kind::Audio, MULAW) => "pcm_mulaw",
        (Kind::Audio, ADPCM) => "adpcm_swf",
        (Kind::Audio, NELLYMOSER | NELLYMOSER_8K | NELLYMOSER_16K) => "nellymoser",
        (Kind::Audio, SPEEX) => "speex",
        _ => return None,
    })
}

/// A track with one name and nothing else, for a sound that nobody knows.
pub fn unknown(tag: &Tag) -> Track {
    let mut track = Track::new(tag.kind, 1_000 * MILLI as u32);
    track.grain = MILLI as u32;
    // The others are for people who choose them.
    track.enabled = tag.track == 0;
    track
}

/// Describe pictures by their configuration and the start of the first one. None if they
/// do not tell enough.
pub fn pictures(tag: &Tag, config: &[u8], first: &[u8], notes: &Notes) -> Option<Track> {
    let mut track = unknown(tag);
    track.codec = name(Kind::Video, tag.codec)?;
    track.config = match tag.codec {
        AVC | HEVC | AV1 => config.to_vec(),
        VP6 | VP6_ALPHA => vec![tag.cut],
        _ => Vec::new(),
    };
    let mut size = picture::size(tag.codec, &track.config, first);
    match tag.codec {
        AVC => {
            track.describe_avc(config)?;
            size = AvcLayout::read(config).map(|layout| layout.size);
            if let Some((width, height)) = avc_signal(config).and_then(|signal| signal.aspect) {
                track.aspect = ratio(width, height);
            }
        }
        HEVC => track.describe_hevc(config)?,
        AV1 => {
            let &[0x81, state, _, _] = config.first_chunk()? else {
                return None;
            };
            track.profile = (state >> 5).into();
            track.level = (state & 31).into();
        }
        // The record is a box of MP4 with its version.
        VP9 => match config.first_chunk() {
            Some(record @ &[1, _, _, _, profile, level, _, _, _, _, _, _]) => {
                (track.profile, track.level) = (profile.into(), level.into());
                track.record(*b"vpcC", record);
            }
            _ => {
                vp9_profile(first)?;
                vp9(&mut track, &[], None, None);
                describe_vp9(&mut track, first);
            }
        },
        _ => {}
    }
    (track.width, track.height) = size.unwrap_or(notes.size);
    (track.width > 0 && track.height > 0).then_some(track)
}

/// Describe sound by its configuration and the first tag with some, and tell how long the
/// sound of a tag lasts. None if they do not tell enough.
pub fn sound(tag: &Tag, config: &[u8], first: &[u8], notes: &Notes) -> Option<(Track, Form)> {
    let mut track = unknown(tag);
    track.codec = name(Kind::Audio, tag.codec)?;
    // Two bits for the rate, one for the depth and one for the channels.
    track.sample_rate = 44_100 >> (3 - (tag.form >> 2 & 3));
    track.channels = u32::from(tag.form & 1) + 1;
    let wide = tag.form & 2 != 0;
    let form = match tag.codec {
        AAC => {
            if track.describe_aac(config).is_none() {
                track.describe_layout(config)?;
            }
            track.config = config.to_vec();
            Form::Packets {
                samples: 1024,
                rate: track.core_rate(),
            }
        }
        MP3 | AC3 | EAC3 => {
            let kind = if tag.codec == MP3 {
                Frames::Mpeg
            } else {
                Frames::Dolby
            };
            let frame = frame(kind, first)?;
            track.codec = frame.codec;
            (track.sample_rate, track.channels) = (frame.rate, frame.channels);
            Form::Frames(kind)
        }
        OPUS => {
            let head = config
                .get(..19)
                .filter(|head| head.starts_with(b"OpusHead"))?;
            track.channels = (*head.get(9)?).into();
            track.sample_rate = 48_000;
            track.config = config.to_vec();
            Form::Opus
        }
        FLAC => {
            // Alone, as the first block of a file, or with the name of the format too.
            let info = config.strip_prefix(b"fLaC").unwrap_or(config);
            let info = match *info {
                [0 | 0x80, 0, 0, 34, ref info @ ..] => info,
                _ => info,
            };
            track.config = info.get(..34)?.to_vec();
            let packed = u32::from_be_bytes(*info.get(10..)?.first_chunk()?);
            (track.sample_rate, track.channels) = (packed >> 12, (packed >> 9 & 7) + 1);
            Form::Flac {
                rate: track.sample_rate,
            }
        }
        PCM | PCM_LITTLE | ALAW | MULAW => {
            let bytes = match tag.codec {
                PCM | PCM_LITTLE if wide => 2,
                _ => 1,
            };
            if matches!(tag.codec, ALAW | MULAW) {
                track.sample_rate = 8_000;
            } else if !wide {
                track.codec = "pcm_u8";
            } else if tag.codec == PCM && notes.ffmpeg {
                // This number leaves the order to the machine, which was a small one. Only
                // FFmpeg always writes the high byte first, and takes the other number
                // for what is not.
                track.codec = "pcm_s16be";
            }
            Form::Blocks {
                size: track.channels * bytes,
                samples: 1,
                rate: track.sample_rate,
            }
        }
        NELLYMOSER | NELLYMOSER_8K | NELLYMOSER_16K => {
            if tag.codec != NELLYMOSER {
                track.sample_rate = if tag.codec == NELLYMOSER_8K {
                    8_000
                } else {
                    16_000
                };
                track.channels = 1;
            }
            Form::Blocks {
                size: 64 * track.channels,
                samples: 256,
                rate: track.sample_rate,
            }
        }
        SPEEX => {
            (track.sample_rate, track.channels) = (16_000, 1);
            Form::Unknown
        }
        _ => Form::Unknown,
    };
    (track.sample_rate > 0 && track.channels > 0).then_some((track, form))
}

/// How the sound of a tag is stored, if no configuration and no frame tells. Then all
/// tags of a track say the same.
pub fn stated(tag: &Tag) -> Option<u8> {
    let plain = matches!(
        tag.codec,
        PCM | PCM_LITTLE | ALAW | MULAW | ADPCM | NELLYMOSER
    );
    (tag.kind == Kind::Audio && plain).then_some(tag.form)
}
