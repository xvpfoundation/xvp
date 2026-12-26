//! Container compatibility and encoder settings. Private streams accepted by
//! a muxer are deliberately excluded from the interoperability matrix.

use crate::Result;
use crate::fixtures::{Case, Corpus};
use serde_json::{Value, json};

const VIDEO: &[(&str, &str)] = &[
    // Match the high HLS rendition’s two-second keyframes even across scene changes.
    ("h264", "libx264 -preset veryfast -crf 20 -sc_threshold 0"),
    (
        "hevc",
        "libx265 -preset ultrafast -x265-params pools=2:log-level=error",
    ),
    ("vp9", "libvpx-vp9 -speed 5 -row-mt 1 -b:v 400k"),
    ("av1", "libsvtav1 -preset 12 -crf 36"),
    ("vp8", "libvpx -speed 5 -b:v 400k"),
    ("mpeg2video", "mpeg2video -b:v 1M"),
];

const AUDIO: &[(&str, &str)] = &[
    ("aac", "aac"),
    ("opus", "libopus"),
    ("mp3", "libmp3lame"),
    ("flac", "flac"),
    ("ac3", "ac3"),
    ("eac3", "eac3"),
    ("vorbis", "vorbis -strict -2"),
    ("dts", "dca -strict -2"),
    ("pcm_s16le", "pcm_s16le"),
];

const BASELINE: &[&str] = &[
    "mp4-h264-aac",
    "mp4-h264-none",
    "mkv-h264-aac",
    "webm-vp9-opus",
];

struct Container {
    name: &'static str,
    video: &'static [&'static str],
    audio: &'static [&'static str],
}

const MATRIX: &[Container] = &[
    Container {
        name: "mp4",
        video: &["h264", "hevc", "vp9", "av1"],
        audio: &["aac", "opus", "mp3", "flac", "ac3", "eac3", "none"],
    },
    Container {
        name: "mkv",
        video: &["h264", "hevc", "vp9", "av1", "vp8", "mpeg2video"],
        audio: &[
            "aac",
            "opus",
            "mp3",
            "flac",
            "ac3",
            "eac3",
            "vorbis",
            "dts",
            "pcm_s16le",
            "none",
        ],
    },
    Container {
        name: "webm",
        video: &["vp8", "vp9", "av1"],
        audio: &["opus", "vorbis", "none"],
    },
    Container {
        name: "mov",
        video: &["h264", "hevc"],
        audio: &["aac", "pcm_s16le", "none"],
    },
    Container {
        name: "ts",
        video: &["h264", "hevc", "mpeg2video"],
        audio: &["aac", "mp3", "ac3", "eac3", "none"],
    },
];

pub fn combinations() -> Value {
    MATRIX
        .iter()
        .map(|c| (c.name.to_owned(), json!([c.video, c.audio])))
        .collect()
}

// Encode each elementary stream once. Remux the same data across containers
// so failures can be isolated to demuxing, timestamps or decoder selection.
pub fn generate(corpus: &mut Corpus) -> Result<()> {
    let filter = format!("scale=480:270,{}", corpus.stamp);
    for &(codec, options) in VIDEO {
        let mut args = vec![
            "-i",
            corpus.sample,
            "-t",
            "6",
            "-an",
            "-vf",
            &filter,
            "-c:v",
        ];
        args.extend(options.split_ascii_whitespace());
        args.extend(["-g", "48", "-threads", "3"]);
        corpus.encode(args, &format!("work/{codec}.mkv"))?;
    }
    for &(codec, options) in AUDIO {
        let mut args = vec![
            "-i",
            corpus.sample,
            "-t",
            "6",
            "-vn",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-c:a",
        ];
        args.extend(options.split_ascii_whitespace());
        corpus.encode(args, &format!("work/{codec}.mka"))?;
    }
    for container in MATRIX {
        for &video in container.video {
            for &audio in container.audio {
                let name = container.name;
                let id = format!("{name}-{video}-{audio}");
                let file = format!("{id}.{name}");
                let picture = format!("work/{video}.mkv");
                let sound = format!("work/{audio}.mka");
                let mut args = vec!["-i", picture.as_str()];
                if audio != "none" {
                    args.extend(["-i", &sound]);
                }
                args.extend(["-c", "copy"]);
                if matches!(name, "mp4" | "mov") && video == "hevc" {
                    args.extend(["-tag:v", "hvc1"]);
                }
                corpus.encode(args, &file)?;
                corpus.add(
                    &file,
                    Case {
                        group: "Matrix",
                        video,
                        audio,
                        expect: if BASELINE.contains(&id.as_str()) {
                            "play"
                        } else {
                            "probe"
                        },
                        ..Case::default()
                    },
                )?;
            }
        }
    }
    extended(corpus)
}

fn encoder(codec: &str) -> &str {
    match codec {
        "h264" => "libx264",
        "mp3" => "libmp3lame",
        "msmpeg4v3" => "msmpeg4",
        "flv1" => "flv",
        "prores" => "prores_ks",
        other => other,
    }
}

// Encode these directly. Indexes, codec tags and bitstream layout can
// change on an intermediate remux.
fn extended(corpus: &mut Corpus) -> Result<()> {
    for &(container, video, audio, options, size) in EXTENDED {
        let file = format!("{container}-{video}-{audio}.{container}");
        let filter = format!("scale={size},{}", corpus.stamp);
        let codec = if container == "y4m" {
            "wrapped_avframe"
        } else {
            encoder(video)
        };
        let mut args = vec![
            "-i",
            corpus.sample,
            "-t",
            "6",
            "-vf",
            &filter,
            "-c:v",
            codec,
            "-threads",
            "2",
            "-g",
            "24",
        ];
        if audio == "none" {
            args.push("-an");
        } else {
            args.extend(["-c:a", encoder(audio)]);
        }
        args.extend(options.split_ascii_whitespace());
        corpus.encode(args, &file)?;
        corpus.add(
            &file,
            Case {
                group: "Extended",
                video,
                audio,
                expect: "play",
                ..Case::default()
            },
        )?;
    }
    Ok(())
}

// Container, video, audio, extra encoder arguments, dimensions.
#[rustfmt::skip]
const EXTENDED: &[(&str,&str,&str,&str,&str)] = &[
    ("avi", "mpeg4", "mp3", "-vtag XVID", "256:144"),
    ("avi", "mpeg4", "ac3", "-vtag DIVX", "256:144"),
    ("avi", "msmpeg4v2", "adpcm_ms", "", "256:144"),
    ("avi", "msmpeg4v3", "mp3", "", "256:144"),
    ("avi", "mjpeg", "pcm_s16le", "-pix_fmt yuvj422p", "256:144"),
    ("avi", "huffyuv", "pcm_s16le", "-pix_fmt yuv422p", "256:144"),
    ("avi", "ffvhuff", "pcm_f32le", "", "256:144"),
    ("avi", "msvideo1", "adpcm_ima_wav", "", "256:144"),
    ("avi", "cinepak", "pcm_u8", "", "256:144"),
    ("avi", "rawvideo", "pcm_alaw", "-pix_fmt bgr24", "256:144"),
    ("avi", "h264", "mp3", "", "256:144"),
    ("wmv", "wmv2", "wmav2", "", "256:144"),
    ("wmv", "wmv1", "wmav1", "", "256:144"),
    ("asf", "msmpeg4v3", "wmav2", "", "256:144"),
    ("flv", "flv1", "mp3", "-ar 44100", "256:144"),
    ("flv", "flv1", "adpcm_swf", "-ar 44100", "256:144"),
    ("flv", "flv1", "nellymoser", "-ar 22050 -ac 1", "256:144"),
    ("flv", "h264", "aac", "", "256:144"),
    ("mpg", "mpeg2video", "mp2", "-bf 2", "256:144"),
    ("mpg", "mpeg1video", "mp2", "-bf 2", "256:144"),
    ("vob", "mpeg2video", "ac3", "-f vob", "256:144"),
    ("mov", "prores", "pcm_s16le", "-pix_fmt yuv422p10le -profile:v 2", "256:144"),
    ("mov", "prores", "pcm_s24be", "-pix_fmt yuv444p10le -profile:v 4", "256:144"),
    ("mov", "qtrle", "adpcm_ima_qt", "", "256:144"),
    ("mov", "rpza", "pcm_s16be", "", "256:144"),
    ("mov", "v210", "pcm_s24le", "", "256:144"),
    ("mov", "r210", "pcm_f32be", "", "256:144"),
    ("mov", "mjpeg", "pcm_mulaw", "", "256:144"),
    ("mov", "h264", "alac", "", "256:144"),
    ("mov", "dnxhd", "pcm_s16le", "-profile:v dnxhr_lb -pix_fmt yuv422p", "320:192"),
    ("mkv", "ffv1", "flac", "-level 3 -pix_fmt yuv444p10le", "256:144"),
    ("mkv", "mpeg4", "wavpack", "", "256:144"),
    ("mkv", "mpeg4", "truehd", "-strict -2", "256:144"),
    ("mkv", "mpeg4", "tta", "", "256:144"),
    ("mp4", "mpeg4", "aac", "", "256:144"),
    ("3gp", "h263", "aac", "", "176:144"),
    ("mxf", "mpeg2video", "pcm_s16le", "-r 25 -pix_fmt yuv422p -b:v 3M", "720:576"),
    ("nut", "ffv1", "pcm_s32le", "", "256:144"),
    ("y4m", "rawvideo", "none", "", "256:144"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_combination_has_encoders_and_a_unique_id() {
        let mut ids = HashSet::new();
        for container in MATRIX {
            for &video in container.video {
                assert!(VIDEO.iter().any(|&(name, _)| name == video));
                for &audio in container.audio {
                    assert!(audio == "none" || AUDIO.iter().any(|&(name, _)| name == audio));
                    assert!(ids.insert(format!("{}-{video}-{audio}", container.name)));
                }
            }
        }
        assert_eq!(ids.len(), 118);
        assert!(BASELINE.iter().all(|id| ids.contains(*id)));
        for &(name, video, audio, _, _) in EXTENDED {
            assert!(ids.insert(format!("{name}-{video}-{audio}")));
        }
        assert_eq!(ids.len(), 157);
    }
}
