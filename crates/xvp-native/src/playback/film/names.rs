//! What the tracks of a file are called.

use xvp_core::{
    adaptive::{Shape, hls::Formats},
    captions::pictures::are_pictures,
    engine::{Making, Quality, Subtitle},
    file::{Kind, Packing, Track},
    media::video_codec,
};

/// The MIME type of a picture or sound track, for a platform to say whether it decodes
/// that. None for something that no platform can.
pub fn mime(track: &Track) -> Option<String> {
    let kind = match track.kind {
        Kind::Video => "video",
        Kind::Audio => "audio",
        Kind::Text | Kind::Other => return None,
    };
    let plain = matches!(track.packing, Packing::Plain | Packing::Prefix(_));
    let plain = plain || track.packing.needs_unpacking();
    if track.codec.is_empty() || !plain {
        return None;
    }
    Some(format!("{kind}/mp4; codecs=\"{}\"", codec(track)))
}

/// The codec as MIME types spell it, or as FFmpeg does if they have no name for it.
fn codec(track: &Track) -> String {
    let record = |name: &[u8; 4]| {
        let mut records = track.records.iter();
        records.find(|(known, _)| known == name).map(|(_, r)| &**r)
    };
    let known = match track.codec {
        "hevc" if track.dolby => match record(b"dvcC").or(record(b"dvvC")) {
            Some([_, _, high, low, ..]) => {
                let level = (high & 1) << 5 | low >> 3;
                Some(format!("dvh1.{:02}.{level:02}", high >> 1))
            }
            _ => None,
        },
        "vp9" => match record(b"vpcC") {
            Some([_, _, _, _, profile, level, shape, ..]) => {
                let (depth, chroma) = (shape >> 4, shape >> 1 & 7);
                Some(format!(
                    "vp09.{profile:02}.{level:02}.{depth:02}.{chroma:02}"
                ))
            }
            _ => None,
        },
        "aac" if track.profile >= 0 => Some(format!("mp4a.40.{}", track.profile + 1)),
        "aac" => Some("mp4a.40.2".to_owned()),
        "ac3" => Some("ac-3".to_owned()),
        "eac3" => Some("ec-3".to_owned()),
        "mpeg4" => level(&track.config).map(|level| format!("mp4v.20.{level}")),
        // Each kind has four letters of its own.
        "prores" => {
            let name = std::str::from_utf8(&track.config).ok();
            name.filter(|name| name.starts_with("ap"))
                .map(str::to_owned)
        }
        "mjpeg" => jpeg(&track.config),
        _ => None,
    };
    // Headers with start codes have the profile and the level at another place than a record,
    // so take what the reader found there.
    let config = match track.config[..] {
        [0, 0, 1, ..] | [0, 0, 0, 1, ..] => &[],
        ref config => config,
    };
    let picture = || video_codec(track.codec, track.profile, track.level, config);
    let known = known.or_else(picture);
    known.unwrap_or_else(|| track.codec.to_owned())
}

/// The profile and the level of MPEG-4 video as one number, if its headers state them.
fn level(config: &[u8]) -> Option<u8> {
    let mut parts = config.windows(5);
    parts.find_map(|part| match *part {
        [0, 0, 1, 0xb0, level] => Some(level),
        _ => None,
    })
}

/// FFmpeg's name for Motion JPEG with what the header of a picture says: the marker of the
/// coding, and for each component how often it occurs across and down. Many decoders only
/// take a few of these.
fn jpeg(header: &[u8]) -> Option<String> {
    let &[_, coding, _, _, _, _, _, _, _, _, ref parts @ ..] = header else {
        return None;
    };
    let mut name = format!("mjpeg.{coding:02X}");
    for [id, often, _] in parts.as_chunks::<3>().0 {
        // Red, green and blue go by their letters.
        match id {
            b'R' | b'G' | b'B' => name.push_str(&format!(".{}", char::from(*id))),
            _ => name.push_str(&format!(".{often:02X}")),
        }
    }
    Some(name)
}

/// A track of pictures or sound, for a viewer to choose. What the file does not say stays
/// unknown. The size is the one of the upright picture.
pub fn quality(track: &Track) -> Quality {
    let picture = track.kind == Kind::Video;
    // What has no name for its codec still is one or the other.
    let kind = if picture { "video/mp4" } else { "audio/mp4" };
    let size = track.orientation().turned((track.width, track.height));
    let size = Some(size).filter(|&(width, height)| picture && width > 0 && height > 0);
    let label = match size {
        Some((width, height)) if track.title.is_empty() => format!("{width}x{height}"),
        _ => track.title.clone(),
    };
    Quality {
        mime: mime(track).unwrap_or_else(|| kind.to_owned()),
        label,
        language: track.language.clone(),
        description: track.description,
        bandwidth: track.bitrate.into(),
        formats: Formats {
            video_range: track.video_range().filter(|_| picture),
            ..Formats::default()
        },
        shape: Shape {
            size,
            pace: (picture && track.rate > 0.).then_some((track.rate * 1000.).round() as u32),
            channels: Some(track.heard()).filter(|&channels| !picture && channels > 0),
        },
        ..Quality::default()
    }
}

/// A track of subtitles, for a viewer to choose. None if nobody here can read it.
pub fn subtitle(track: &Track) -> Option<Subtitle> {
    let is_text = matches!(
        track.codec,
        "mov_text" | "subrip" | "webvtt" | "ass" | "ssa" | "text" | "eia_608"
    ) || (track.codec == "dvb_teletext" && track.config.len() == 2);
    let wanted = track.kind == Kind::Text && (is_text || are_pictures(track.codec));
    wanted.then(|| Subtitle {
        label: track.title.clone(),
        language: track.language.clone(),
        codec: track.codec,
        forced: track.forced,
        making: Making::default(),
        captions: track.hearing_impaired || track.codec == "eia_608",
        inside: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{Lane, testing::format};

    fn track(codec: &'static str, tell: impl Fn(&mut Track)) -> Track {
        let sound = matches!(codec, "aac" | "ac3" | "eac3" | "flac" | "truehd");
        let lane = if sound { Lane::Sound } else { Lane::Picture };
        let mut track = format(1, lane).track.clone();
        track.codec = codec;
        tell(&mut track);
        track
    }

    #[test]
    fn a_codec_goes_by_the_name_that_platforms_know() {
        let name = |codec, tell: fn(&mut Track)| mime(&track(codec, tell));
        let plain = |_: &mut Track| ();
        let video = |name: &str| Some(format!("video/mp4; codecs=\"{name}\""));
        let audio = |name: &str| Some(format!("audio/mp4; codecs=\"{name}\""));
        assert_eq!(
            name("h264", |t| t.config = vec![1, 100, 0, 31]),
            video("avc1.64001F")
        );
        // A damaged configuration leaves the decision to the decoder.
        assert_eq!(name("h264", |t| t.config = vec![7]), video("h264"));
        // Not every file has a record.
        let marked = |t: &mut Track| {
            t.config = vec![0, 0, 0, 1, 0x67, 77, 0x40, 30];
            (t.profile, t.level) = (77, 30);
        };
        assert_eq!(name("h264", marked), video("avc1.4D001E"));
        let marked = |t: &mut Track| {
            t.config = vec![0, 0, 1, 0x40, 1, 12, 1];
            (t.profile, t.level) = (2, 120);
        };
        assert_eq!(name("hevc", marked), video("hev1.2.0.L120"));
        assert_eq!(name("prores", plain), video("prores"));
        assert_eq!(
            name("prores", |t| t.config = b"ap4h".to_vec()),
            video("ap4h")
        );
        assert_eq!(name("mpeg4", plain), video("mpeg4"));
        assert_eq!(
            name("mpeg4", |t| t.config = vec![0, 0, 1, 0xb0, 245, 0, 0, 1]),
            video("mp4v.20.245")
        );
        assert_eq!(name("mjpeg", plain), video("mjpeg"));
        assert_eq!(
            name("mjpeg", |t| {
                t.config = vec![255, 0xc0, 0, 17, 8, 0, 8, 0, 8, 3];
                t.config.extend([1, 0x21, 0, 2, 0x11, 1, 3, 0x11, 1]);
            }),
            video("mjpeg.C0.21.11.11")
        );
        assert_eq!(
            name("mjpeg", |t| {
                t.config = vec![255, 0xc2, 0, 17, 8, 0, 8, 0, 8, 3];
                t.config.extend(b"R\x11\0G\x11\0B\x11\0");
            }),
            video("mjpeg.C2.R.G.B")
        );
        assert_eq!(
            name("vp9", |t| t
                .records
                .push((*b"vpcC", vec![1, 0, 0, 0, 2, 51, 0xa2, 9, 0, 0]))),
            video("vp09.02.51.10.01")
        );
        assert_eq!(
            name("hevc", |t| {
                t.dolby = true;
                t.records.push((*b"dvcC", vec![1, 0, 10, 0x31, 0]));
            }),
            video("dvh1.05.06")
        );
        assert_eq!(name("aac", plain), audio("mp4a.40.2"));
        assert_eq!(name("aac", |t| t.profile = 41), audio("mp4a.40.42"));
        assert_eq!(name("ac3", plain), audio("ac-3"));
        assert_eq!(name("truehd", plain), audio("truehd"));
        assert_eq!(name("", plain), None);
        assert_eq!(name("h264", |t| t.packing = Packing::Zlib), None);
        // The player itself takes these apart.
        let scattered = |t: &mut Track| t.packing = Packing::Transport(188);
        assert_eq!(name("mpeg2video", scattered), video("mpeg2video"));
        assert_eq!(name("subrip", |t| t.kind = Kind::Text), None);
    }

    #[test]
    fn only_a_teletext_subtitle_page_is_offered() {
        let mut text = track("dvb_teletext", |t| t.kind = Kind::Text);
        text.config.clear();
        assert!(subtitle(&text).is_none());
        text.config = vec![0, 0x88];
        assert_eq!(subtitle(&text).unwrap().codec, "dvb_teletext");
    }

    #[test]
    fn a_subtitle_keeps_the_caption_flag_of_the_file() {
        for marked in [false, true] {
            let text = track("subrip", |t| {
                t.kind = Kind::Text;
                t.hearing_impaired = marked;
            });
            assert_eq!(subtitle(&text).unwrap().captions, marked);
        }
    }

    #[test]
    fn a_track_tells_all_that_its_file_knows() {
        let film = quality(&track("hevc", |t| {
            (t.width, t.height, t.rotation) = (3840, 2160, -90);
            (t.rate, t.bitrate) = (30_000. / 1001., 45_000_000);
            t.color = Some([9, 18, 9, 0]);
        }));
        // As the viewer sees it, not as the camera wrote it.
        assert_eq!(film.label, "2160x3840");
        assert_eq!(film.shape.size, Some((2160, 3840)));
        assert_eq!(film.shape.frame_rate(), Some(29.97));
        assert_eq!(film.shape.channels, None);
        assert_eq!(film.bandwidth, 45_000_000);
        assert_eq!(film.formats.video_range, Some("HLG"));

        let sound = quality(&track("aac", |t| {
            (t.channels, t.bitrate) = (6, 384_000);
            t.title = "Surround".to_owned();
        }));
        assert_eq!((&*sound.label, sound.bandwidth), ("Surround", 384_000));
        assert_eq!(sound.shape.channels, Some(6));
        assert_eq!((sound.shape.size, sound.shape.pace), (None, None));
        assert_eq!(sound.formats.video_range, None);

        let unknown = quality(&track("h264", |t| (t.width, t.height) = (0, 0)));
        assert_eq!((&*unknown.label, unknown.bandwidth), ("", 0));
        assert_eq!(unknown.shape, Shape::default());
        assert_eq!(unknown.formats, Formats::default());
    }
}
