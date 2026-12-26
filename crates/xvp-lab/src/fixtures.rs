//! Generate the local Playback Lab catalogue. Only publish fixtures whose
//! encoded tracks match the declared expectations.

use crate::{Result, matrix, probe};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const REFERENCE: &str = "mp4-h264-aac.mp4";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    pub group: &'static str,
    pub video: &'static str,
    pub audio: &'static str,
    pub expect: &'static str,
    pub stamped: bool,
    pub protocol: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<u8>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub properties: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub audio_properties: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_audio: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<&'static str>,
}

impl Default for Case {
    fn default() -> Self {
        Self {
            group: "Edge cases",
            video: "h264",
            audio: "aac",
            expect: "probe",
            stamped: true,
            protocol: "file",
            rotation: None,
            channels: None,
            properties: Value::Null,
            audio_properties: Value::Null,
            extra_audio: Vec::new(),
            subtitles: Vec::new(),
        }
    }
}

impl Case {
    fn properties(properties: Value) -> Self {
        Self {
            properties,
            ..Self::default()
        }
    }

    fn audio(audio: &'static str) -> Self {
        Self {
            group: "Audio",
            video: "none",
            audio,
            stamped: false,
            expect: "play",
            channels: Some(2),
            ..Self::default()
        }
    }

    fn control(expect: &'static str) -> Self {
        Self {
            group: "Controls",
            expect,
            stamped: expect != "reject",
            ..Self::default()
        }
    }
}

pub struct Corpus<'a> {
    dir: &'a Path,
    pub sample: &'a str,
    pub stamp: String,
    cases: Vec<Value>,
    ids: HashSet<String>,
}

pub fn generate(dir: &Path) -> Result<()> {
    let source = fs::canonicalize("samples/night-signal.mp4")?;
    let source = source.to_str().ok_or("Non-UTF-8 sample path")?;
    // Refuse to overwrite an existing directory, including a previous cache.
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("work"))?;
    // Give each codec the same six-second input. Omit the film's second
    // mix, subtitles and chapters so only dedicated track tests add them.
    let sample = "work/source.mp4";
    probe::encode(
        dir,
        &[
            "-i",
            source,
            "-t",
            "6",
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-vf",
            "scale=1280:720",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-threads",
            "3",
            "-b:v",
            "1800k",
            "-g",
            "48",
            "-sc_threshold",
            "0",
            "-c:a",
            "copy",
            sample,
        ],
    )?;
    let mut corpus = Corpus {
        dir,
        sample,
        stamp: stamp(),
        cases: Vec::new(),
        ids: HashSet::new(),
    };
    matrix::generate(&mut corpus)?;
    corpus.tracks()?;
    corpus.audio_files()?;
    corpus.format_probes()?;
    corpus.containers()?;
    corpus.pictures()?;
    corpus.streams()?;
    fs::remove_dir_all(dir.join("work"))?;
    let catalogue = json!({"cases":corpus.cases,"combinations":matrix::combinations()});
    fs::write(dir.join("fixtures.json"), serde_json::to_vec(&catalogue)?)?;
    Ok(())
}

// Five little-endian bits encode time in 250 ms units. Relative coordinates
// let the same sampler read downscaled and anamorphic pictures.
fn stamp() -> String {
    const BOX: &str = "drawbox=y=0:h=ih/10:t=fill";
    let mut filter = format!("{BOX}:x=0:w=iw/4:color=black");
    for bit in 0..5 {
        let divisor = 1 << bit;
        filter.push_str(&format!(
            ",{BOX}:x=iw*{bit}/20:w=iw/20:color=white:enable='mod(floor(t*4/{divisor}),2)'"
        ));
    }
    filter
}

impl Corpus<'_> {
    pub fn encode<'a>(&self, mut args: Vec<&'a str>, file: &'a str) -> Result<()> {
        args.push(file);
        probe::encode(self.dir, &args)
    }

    pub fn add(&mut self, file: &str, case: Case) -> Result<()> {
        let (id, container) = file.rsplit_once('.').ok_or("Missing file extension")?;
        self.record(id, file, container, case)
    }

    fn record(&mut self, id: &str, file: &str, container: &str, case: Case) -> Result<()> {
        if !self.ids.insert(id.to_owned()) {
            return Err(format!("Duplicate fixture {id}").into());
        }
        if fs::metadata(self.dir.join(file))?.len() == 0 {
            return Err(format!("Empty fixture {file}").into());
        }
        let mut item = serde_json::to_value(&case)?;
        item["id"] = json!(id);
        item["path"] = json!(format!("/media/{file}"));
        item["container"] = json!(container);
        if case.expect != "reject" && case.protocol == "file" {
            let (streams, duration) = probe::verify(self.dir, file, &item)?;
            item["streams"] = Value::Array(streams);
            item["duration"] = json!(duration);
        }
        self.cases.push(item);
        Ok(())
    }

    fn remux(&mut self, file: &str, options: &[&str], case: Case) -> Result<()> {
        let mut args = vec!["-i", REFERENCE];
        args.extend_from_slice(options);
        self.encode(args, file)?;
        self.add(file, case)
    }

    fn tracks(&mut self) -> Result<()> {
        self.remux(
            "fragmented.mp4",
            &["-c", "copy", "-movflags", "+frag_keyframe+empty_moov"],
            Case::default(),
        )?;
        self.encode(
            vec!["-display_rotation", "90", "-i", REFERENCE, "-c", "copy"],
            "rotated.mp4",
        )?;
        self.add(
            "rotated.mp4",
            Case {
                stamped: false,
                rotation: Some(90),
                ..Case::default()
            },
        )?;
        self.remux(
            "surround.mp4",
            &["-c:v", "copy", "-ac", "6", "-c:a", "aac"],
            Case {
                channels: Some(6),
                ..Case::default()
            },
        )?;
        self.remux(
            "mono-44100.mp4",
            &["-c:v", "copy", "-ac", "1", "-ar", "44100", "-c:a", "aac"],
            Case {
                channels: Some(1),
                ..Case::default()
            },
        )?;
        self.remux(
            "audio-delay.mkv",
            &[
                "-itsoffset",
                "0.65",
                "-i",
                REFERENCE,
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-c",
                "copy",
            ],
            Case::default(),
        )?;
        self.remux(
            "nonzero-start.mkv",
            &["-c", "copy", "-output_ts_offset", "12"],
            Case::default(),
        )?;
        self.remux(
            "audio-tracks.mkv",
            &[
                "-i",
                "work/opus.mka",
                "-map",
                "0",
                "-map",
                "1:a",
                "-c",
                "copy",
                "-metadata:s:a:0",
                "language=eng",
                "-metadata:s:a:1",
                "language=ara",
            ],
            Case {
                extra_audio: vec!["opus"],
                ..Case::default()
            },
        )?;
        fs::write(
            self.dir.join("captions.srt"),
            "1
00:00:00,100 --> 00:00:02,600
Night Signal

2
00:00:03,000 --> 00:00:05,900
مرحبا بالعالم
",
        )?;
        for (codec, container) in [
            ("subrip", "mkv"),
            ("ass", "mkv"),
            ("webvtt", "mkv"),
            ("mov_text", "mp4"),
        ] {
            self.remux(
                &format!("captions-{codec}.{container}"),
                &[
                    "-i",
                    "captions.srt",
                    "-map",
                    "0",
                    "-map",
                    "1",
                    "-c",
                    "copy",
                    "-c:s",
                    codec,
                ],
                Case {
                    subtitles: vec![codec],
                    ..Case::default()
                },
            )?;
        }
        self.encode(vec!["-i", "captions.srt"], "captions.vtt")
    }

    fn picture(&mut self, id: &str, filter: &str, options: &[&str], case: Case) -> Result<()> {
        let file = format!("{id}.mp4");
        let mut args = vec![
            "-i",
            self.sample,
            "-t",
            "6",
            "-vf",
            filter,
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-threads",
            "4",
            "-g",
            "48",
            "-c:a",
            "copy",
        ];
        args.extend_from_slice(options);
        self.encode(args, &file)?;
        self.add(&file, case)
    }

    fn pictures(&mut self) -> Result<()> {
        let small = format!("scale=480:270,{}", self.stamp);
        self.picture("long-gop", &small, &["-g", "240"], Case::default())?;
        self.picture(
            "variable-fps",
            &format!("{small},select='if(lt(t,3),not(mod(n,3)),1)'"),
            &["-fps_mode", "vfr"],
            Case::default(),
        )?;
        self.picture(
            "anamorphic",
            &format!("{small},setsar=4/3"),
            &[],
            Case::properties(json!({"sample_aspect_ratio":"4:3"})),
        )?;
        self.picture(
            "interlaced",
            &format!("scale=480:272,{},tinterlace=interleave_top", self.stamp),
            &["-flags", "+ildct+ilme", "-top", "1"],
            Case::properties(json!({"field_order":"tt"})),
        )?;
        self.picture(
            "1080p60",
            &format!("fps=60,scale=1920:1080,{}", self.stamp),
            &[],
            Case::properties(json!({"width":1920,"height":1080})),
        )?;
        self.picture(
            "uhd",
            &format!("scale=3840:2160,{}", self.stamp),
            &[],
            Case::properties(json!({"width":3840,"height":2160})),
        )?;
        for transfer in ["smpte2084", "arib-std-b67"] {
            let filter = format!(
                "{small},format=yuv420p10le,setparams=color_primaries=bt2020:colorspace=bt2020nc:color_trc={transfer}"
            );
            let params = format!(
                "pools=2:log-level=error:colorprim=bt2020:colormatrix=bt2020nc:transfer={transfer}"
            );
            self.picture(
                transfer,
                &filter,
                &[
                    "-c:v",
                    "libx265",
                    "-x265-params",
                    &params,
                    "-tag:v",
                    "hvc1",
                    "-color_primaries",
                    "bt2020",
                    "-color_trc",
                    transfer,
                    "-colorspace",
                    "bt2020nc",
                ],
                Case {
                    video: "hevc",
                    properties: json!({"color_transfer":transfer,"pix_fmt":"yuv420p10le"}),
                    ..Case::default()
                },
            )?;
        }
        self.controls(&small)?;
        self.picture(
            "odd-size",
            &format!("scale=481:271,format=yuv444p,{}", self.stamp),
            &[],
            Case::properties(json!({"width":481,"height":271})),
        )?;
        self.picture(
            "portrait",
            &format!("scale=270:480,setsar=1,{}", self.stamp),
            &[],
            Case::default(),
        )?;
        self.picture("one-fps", &format!("fps=1,{small}"), &[], Case::default())?;
        self.picture("b-frames", &small, &["-bf", "8"], Case::default())?;
        self.corrupt_files()
    }

    fn controls(&mut self, small: &str) -> Result<()> {
        self.picture(
            "frozen-picture",
            &format!("{small},trim=end_frame=1,tpad=stop_mode=clone:stop_duration=6"),
            &[],
            Case::control("freeze"),
        )?;
        self.remux(
            "muted-track.mp4",
            &["-c:v", "copy", "-af", "volume=0", "-c:a", "aac"],
            Case::control("mute"),
        )?;
        self.remux(
            "audio-ends-first.mkv",
            &[
                "-i",
                "work/aac.mka",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-c:v",
                "copy",
                "-af",
                "atrim=end=1.5",
                "-c:a",
                "aac",
            ],
            Case::default(),
        )?;
        Ok(())
    }

    fn audio_files(&mut self) -> Result<()> {
        for (file, codec, encoder) in [
            ("audio-only.mp4", "aac", "copy"),
            ("audio-alac.m4a", "alac", "alac"),
            ("audio-mp3.mp3", "mp3", "libmp3lame"),
            ("audio-flac.flac", "flac", "flac"),
            ("audio-opus.opus", "opus", "libopus"),
            ("audio-vorbis.ogg", "vorbis", "vorbis -strict -2"),
            ("audio-pcm.wav", "pcm_s16le", "pcm_s16le"),
            ("audio-aiff.aiff", "pcm_s16be", "pcm_s16be"),
            ("audio-wavpack.wv", "wavpack", "wavpack -frame_size 4096"),
            ("audio-tta.tta", "tta", "tta"),
            ("audio-au.au", "pcm_s16be", "pcm_s16be"),
            ("audio-caf.caf", "pcm_s16le", "pcm_s16le"),
            ("audio-wave64.w64", "pcm_s24le", "pcm_s24le"),
            ("audio-adts.aac", "aac", "copy"),
        ] {
            let mut args = vec!["-vn", "-c:a"];
            args.extend(encoder.split_whitespace());
            self.remux(file, &args, Case::audio(codec))?;
        }
        self.remux(
            "audio-cover.mp3",
            &[
                "-map",
                "0:a:0",
                "-map",
                "0:v:0",
                "-c:a",
                "libmp3lame",
                "-c:v",
                "mjpeg",
                "-vf",
                "select=not(n)",
                "-disposition:v",
                "attached_pic",
            ],
            Case::audio("mp3"),
        )?;
        Ok(())
    }

    // Keep these probes outside the Cartesian matrix. The container, packet
    // framing, time base and audio layout are part of each test.
    fn format_probes(&mut self) -> Result<()> {
        for (file, codec, rate, channels) in [
            ("audio-g722.wav", "adpcm_g722", "16000", 1),
            ("audio-ima-wav.wav", "adpcm_ima_wav", "11025", 1),
            ("audio-ima-qt.aiff", "adpcm_ima_qt", "44100", 2),
            ("audio-f64be.au", "pcm_f64be", "32000", 2),
            ("audio-f64le.wav", "pcm_f64le", "96000", 4),
        ] {
            let mut properties = json!({"sample_rate": rate});
            if channels == 4 {
                properties["channel_layout"] = json!("4.0");
            }
            self.remux(
                file,
                &[
                    "-vn",
                    "-c:a",
                    codec,
                    "-ar",
                    rate,
                    "-ac",
                    &channels.to_string(),
                ],
                Case {
                    expect: "probe",
                    channels: Some(channels),
                    audio_properties: properties,
                    ..Case::audio(codec)
                },
            )?;
        }

        for (file, encoder, audio, width, height, options) in [
            (
                "qcif-h261.avi",
                "h261",
                "pcm_mulaw",
                176,
                144,
                "-ar 8000 -ac 1",
            ),
            (
                "custom-h263p.avi",
                "h263p",
                "pcm_alaw",
                216,
                156,
                "-ar 8000 -ac 1",
            ),
            (
                "sorenson.mov",
                "svq1",
                "pcm_s8",
                256,
                144,
                "-pix_fmt yuv410p",
            ),
            ("dvr.wtv", "mpeg2video", "ac3", 352, 288, "-b:a 192k"),
            (
                "archive.gxf",
                "mpeg2video",
                "pcm_s16le",
                720,
                576,
                "-r 25 -flags +ildct+ilme -b:v 3M -ac 1",
            ),
            ("cineform.mov", "cfhd", "pcm_s16le", 256, 144, ""),
            ("avid.mov", "avrp", "pcm_s16le", 256, 144, ""),
            ("kona.mov", "r10k", "pcm_s16le", 256, 144, ""),
            ("graphics.mov", "smc", "pcm_s16le", 256, 144, ""),
            ("magic.avi", "magicyuv", "pcm_s16le", 256, 144, ""),
            ("utvideo.avi", "utvideo", "pcm_s16le", 256, 144, ""),
            (
                "dvd-lpcm.vob",
                "mpeg2video",
                "pcm_dvd",
                352,
                288,
                "-r 25 -f vob",
            ),
            (
                "bluray-lpcm.ts",
                "mpeg2video",
                "pcm_bluray",
                352,
                288,
                "-r 25 -mpegts_m2ts_mode 1",
            ),
            // MPEG-TS uses a 33-bit PTS at 90 kHz. Starting at 95,441 s
            // puts the wrap between the initial picture and the 3.25 s seek.
            (
                "pts-wrap.ts",
                "libx264",
                "aac",
                256,
                144,
                "-output_ts_offset 95441 -mpegts_copyts 1",
            ),
        ] {
            let filter = format!("scale={width}:{height},{}", self.stamp);
            let mut args = vec![
                "-i",
                self.sample,
                "-t",
                "6",
                "-vf",
                &filter,
                "-c:v",
                encoder,
                "-threads",
                "2",
                "-g",
                "24",
                "-c:a",
                audio,
            ];
            args.extend(options.split_ascii_whitespace());
            self.encode(args, file)?;
            let mut properties = json!({"width":width, "height":height});
            let video = match encoder {
                "h263p" => "h263",
                "svq1" => {
                    properties["pix_fmt"] = json!("yuv410p");
                    "svq1"
                }
                "libx264" => {
                    properties["time_base"] = json!("1/90000");
                    properties["start_pts"] = json!(95_441_i64 * 90_000 - (1_i64 << 33));
                    "h264"
                }
                _ => encoder,
            };
            let phone_audio = matches!(audio, "pcm_mulaw" | "pcm_alaw");
            self.add(file, Case {
                video,
                audio,
                properties,
                channels: Some(if phone_audio || file.ends_with(".gxf") { 1 } else { 2 }),
                audio_properties: json!({"sample_rate": if phone_audio { "8000" } else { "48000" }}),
                ..Case::default()
            })?;
        }
        Ok(())
    }

    fn containers(&mut self) -> Result<()> {
        self.remux(
            "pal.dv",
            &[
                "-vf",
                "scale=720:576,fps=25",
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "dvvideo",
                "-c:a",
                "pcm_s16le",
                "-ar",
                "48000",
                "-t",
                "6",
            ],
            Case {
                video: "dvvideo",
                audio: "pcm_s16le",
                ..Case::default()
            },
        )?;
        for codec in ["rv10", "rv20"] {
            self.remux(
                &format!("{codec}.rm"),
                &[
                    "-vf",
                    "scale=256:144",
                    "-c:v",
                    codec,
                    "-g",
                    "24",
                    "-c:a",
                    "ac3",
                    "-t",
                    "6",
                ],
                Case {
                    video: codec,
                    audio: "ac3",
                    ..Case::default()
                },
            )?;
        }
        // IVF counts frames in its own time base. Matroska's millisecond
        // timestamps would turn a six-second clip into a 144 ms file.

        for codec in ["av1", "vp9"] {
            let file = format!("ivf-{codec}.ivf");
            self.encode(
                vec![
                    "-i",
                    &format!("work/{codec}.mkv"),
                    "-c:v",
                    "copy",
                    "-r",
                    "24",
                ],
                &file,
            )?;
            self.add(
                &file,
                Case {
                    video: codec,
                    audio: "none",
                    ..Case::default()
                },
            )?;
        }
        Ok(())
    }

    fn corrupt_files(&mut self) -> Result<()> {
        let bytes = fs::read(self.dir.join(REFERENCE))?;
        fs::write(self.dir.join("truncated.mp4"), &bytes[..bytes.len() / 2])?;
        fs::write(self.dir.join("garbage.mp4"), [0xff; 4096])?;
        for file in ["truncated.mp4", "garbage.mp4"] {
            self.add(
                file,
                Case {
                    video: "—",
                    audio: "—",
                    ..Case::control("reject")
                },
            )?;
        }
        Ok(())
    }

    fn streams(&mut self) -> Result<()> {
        for file in ["low.m3u8", "fragmented.m3u8", "high.m3u8"] {
            let mut args = if file == "high.m3u8" {
                vec!["-i", self.sample, "-t", "6"]
            } else {
                vec!["-i", REFERENCE]
            };
            args.extend(["-c", "copy", "-hls_time", "2", "-hls_playlist_type", "vod"]);
            if file == "fragmented.m3u8" {
                args.extend(["-hls_segment_type", "fmp4"]);
            }
            self.encode(args, file)?;
            probe::verify(self.dir, file, &json!({"video":"h264","audio":"aac"}))?;
        }
        fs::write(
            self.dir.join("adaptive.m3u8"),
            "#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=480x270
low.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720
high.m3u8
",
        )?;
        self.encode(
            vec![
                "-i",
                REFERENCE,
                "-c",
                "copy",
                "-f",
                "dash",
                "-seg_duration",
                "2",
            ],
            "vod.mpd",
        )?;
        // Independent initialization objects, aligned IDRs and a continuous AAC
        // timeline exercise mid-period adaptation, including resolution changes.
        self.encode(
            vec![
                "-i",
                REFERENCE,
                "-map",
                "0:v",
                "-map",
                "0:v",
                "-map",
                "0:a",
                "-map",
                "0:a",
                "-c:v",
                "libx264",
                "-r",
                "24",
                "-g",
                "48",
                "-sc_threshold",
                "0",
                "-filter:v:0",
                "scale=256:144",
                "-b:v:0",
                "120k",
                "-b:v:1",
                "600k",
                "-c:a",
                "copy",
                "-metadata:s:a:0",
                "language=eng",
                "-metadata:s:a:1",
                "language=fra",
                "-f",
                "dash",
                "-seg_duration",
                "2",
                "-adaptation_sets",
                "id=0,streams=v id=1,streams=2 id=2,streams=3",
                "-init_seg_name",
                "abr-$RepresentationID$-init.m4s",
                "-media_seg_name",
                "abr-$RepresentationID$-$Number$.m4s",
            ],
            "ladder.mpd",
        )?;
        fs::write(
            self.dir.join("channels.m3u"),
            "#EXTM3U
#EXTINF:-1,Night Signal
adaptive.m3u8
#EXTINF:-1,Live
/live.m3u8
",
        )?;
        for (id, file, container, protocol, stamped) in [
            ("hls-ts", "low.m3u8", "HLS", "hls", true),
            ("hls-fmp4", "fragmented.m3u8", "HLS", "hls", true),
            ("hls-adaptive", "adaptive.m3u8", "HLS", "hls", false),
            ("dash", "vod.mpd", "DASH", "auto", true),
            ("playlist", "channels.m3u", "M3U", "auto", false),
        ] {
            self.record(
                id,
                file,
                container,
                Case {
                    group: "Streaming",
                    protocol,
                    stamped,
                    expect: "play",
                    ..Case::default()
                },
            )?;
        }
        Ok(())
    }
}
