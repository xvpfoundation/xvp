//! Run native tools with bounded execution time. Use a file for probe
//! output so a full pipe cannot deadlock a child while the host waits.

use crate::Result;
use serde::Deserialize;
use serde_json::Value;
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const ENCODE_TIMEOUT: Duration = Duration::from_secs(120);
const INSPECT_TIMEOUT: Duration = Duration::from_secs(15);
const FIELDS: &str = concat!(
    "format=duration:stream=codec_type,codec_name,width,height,channels,pix_fmt,",
    "sample_rate,channel_layout,time_base,start_pts,",
    "color_transfer,sample_aspect_ratio,field_order:stream_disposition=attached_pic:stream_tags=language:stream_side_data=rotation"
);

fn run(command: &mut Command, timeout: Duration) -> Result<()> {
    let mut child = command.stdin(Stdio::null()).spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            return Err(format!("{command:?} exited with {status}").into());
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            child.wait()?;
            return Err(format!("{command:?} timed out after {timeout:?}").into());
        }
        thread::sleep(Duration::from_millis(5));
    }
}

pub fn encode(dir: &Path, args: &[&str]) -> Result<()> {
    run(
        Command::new("ffmpeg")
            .current_dir(dir)
            .stdout(Stdio::null())
            .args(["-nostdin", "-v", "error", "-y"])
            .args(args),
        ENCODE_TIMEOUT,
    )
}

#[derive(Deserialize)]
struct Report {
    streams: Vec<Value>,
    format: Format,
}

#[derive(Deserialize)]
struct Format {
    duration: String,
}

impl Report {
    fn tracks(&self, kind: &str) -> impl Iterator<Item = &Value> {
        self.streams.iter().filter(move |s| s["codec_type"] == kind)
    }

    fn codecs(&self, kind: &str) -> Vec<&str> {
        self.tracks(kind)
            .map(|s| s["codec_name"].as_str().unwrap_or_default())
            .collect()
    }

    fn check(&self, expected: &Value) -> Result<f64> {
        let duration = self.format.duration.parse::<f64>()?;
        if !duration.is_finite() || duration <= 0. {
            return Err("missing or nonpositive duration".into());
        }
        let picture = self
            .tracks("video")
            .find(|s| s["disposition"]["attached_pic"] != 1);
        if expected["video"] == "none" {
            if picture.is_some() || expected["audio"] == "none" {
                return Err("expected audio without moving video".into());
            }
        } else {
            let video = picture.ok_or("missing video")?;
            check("video codec", &video["codec_name"], &expected["video"])?;
            if let Some(properties) = expected["properties"].as_object() {
                for (key, value) in properties {
                    check(key, &video[key], value)?;
                }
            }
            if let Some(angle) = expected.get("rotation") {
                check("rotation", &video["side_data_list"][0]["rotation"], angle)?;
            }
        }
        let mut audio = Vec::new();
        if let Some(name) = expected["audio"].as_str().filter(|name| *name != "none") {
            audio.push(name);
        }
        audio.extend(names(&expected["extraAudio"]));
        for (kind, required) in [
            ("audio", audio),
            ("subtitle", names(&expected["subtitles"]).collect()),
        ] {
            let actual = self.codecs(kind);
            if actual != required {
                return Err(format!("{kind} tracks {actual:?}, expected {required:?}").into());
            }
        }
        if let Some(channels) = expected.get("channels") {
            let track = self.tracks("audio").next().ok_or("missing audio")?;
            check("channel count", &track["channels"], channels)?;
        }
        if let Some(properties) = expected["audioProperties"].as_object() {
            let track = self.tracks("audio").next().ok_or("missing audio")?;
            for (key, value) in properties {
                check(key, &track[key], value)?;
            }
        }
        Ok(duration)
    }
}

fn names(items: &Value) -> impl Iterator<Item = &str> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn check(field: &str, actual: &Value, expected: &Value) -> Result<()> {
    if actual != expected {
        return Err(format!("{field} was {actual}, expected {expected}").into());
    }
    Ok(())
}

pub fn verify(dir: &Path, file: &str, expected: &Value) -> Result<(Vec<Value>, f64)> {
    let output = dir.join("work/probe.json");
    run(
        Command::new("ffprobe")
            .current_dir(dir)
            .stdout(File::create(&output)?)
            .args(["-v", "error", "-show_entries", FIELDS, "-of", "json", file]),
        INSPECT_TIMEOUT,
    )?;
    let report: Report = serde_json::from_slice(&fs::read(output)?)?;
    let duration = report
        .check(expected)
        .map_err(|error| format!("{file} failed inspection: {error}"))?;
    Ok((report.streams, duration))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cover_art_is_not_a_video_track() {
        let mut report = Report {
            format: Format {
                duration: "6".into(),
            },
            streams: vec![
                json!({"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}}),
                json!({"codec_type":"audio","codec_name":"mp3"}),
            ],
        };
        let expected = json!({"video":"none","audio":"mp3"});
        assert_eq!(report.check(&expected).unwrap(), 6.);
        report.streams[0]["disposition"]["attached_pic"] = json!(0);
        assert!(report.check(&expected).is_err());
    }

    #[test]
    fn inspect_actual_track_order_and_required_properties() {
        let report = Report {
            format: Format {
                duration: "6.02".into(),
            },
            streams: vec![
                json!({"codec_type":"video","codec_name":"h264","width":480}),
                json!({"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"44100"}),
                json!({"codec_type":"audio","codec_name":"opus","channels":1}),
            ],
        };
        let mut case =
            json!({"video":"h264","audio":"aac","channels":2,"properties":{"width":480}});
        assert!(report.check(&case).is_err());
        case["extraAudio"] = json!(["opus"]);
        assert_eq!(report.check(&case).unwrap(), 6.02);
        case["audioProperties"] = json!({"sample_rate":"48000"});
        assert!(report.check(&case).is_err());
        case["audioProperties"]["sample_rate"] = json!("44100");
        assert_eq!(report.check(&case).unwrap(), 6.02);
        case["properties"]["width"] = json!(640);
        assert!(report.check(&case).is_err());
    }
}
