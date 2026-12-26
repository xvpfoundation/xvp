//! Recheck a published corpus without regenerating it or starting a browser.
//! These checks are independent of the player's decoder and seek logic.

use crate::{Result, matrix};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Deserialize)]
struct Entry {
    id: String,
    path: String,
    group: String,
}

#[derive(Deserialize)]
struct Catalogue {
    cases: Vec<Entry>,
    combinations: BTreeMap<String, (Vec<String>, Vec<String>)>,
}

fn asset_name(name: &str) -> Result<&str> {
    if name.is_empty()
        || name.starts_with(['.', '-'])
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
    {
        return Err(format!("Invalid local asset name {name:?}").into());
    }
    Ok(name)
}

fn check_file(dir: &Path, name: &str) -> Result<()> {
    let path = dir.join(asset_name(name)?);
    let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(format!("Expected a nonempty regular file at {}", path.display()).into());
    }
    Ok(())
}

impl Catalogue {
    fn index(&self, dir: &Path) -> Result<BTreeMap<&str, &str>> {
        let mut files = BTreeMap::new();
        let mut paths = HashSet::new();
        for entry in &self.cases {
            let name = entry
                .path
                .strip_prefix("/media/")
                .ok_or("Expected a /media/ path")?;
            if files.insert(entry.id.as_str(), name).is_some() || !paths.insert(name) {
                return Err(format!("Duplicate case or file for {}", entry.id).into());
            }
            check_file(dir, name)?;
        }
        Ok(files)
    }

    fn check_matrix(&self, files: &BTreeMap<&str, &str>) -> Result<()> {
        if serde_json::to_value(&self.combinations)? != matrix::combinations() {
            return Err("The cache was built with a different codec matrix".into());
        }
        let mut count = 0;
        for (container, (video, audio)) in &self.combinations {
            for picture in video {
                for sound in audio {
                    let id = format!("{container}-{picture}-{sound}");
                    let name = format!("{id}.{container}");
                    if files.get(id.as_str()).copied() != Some(name.as_str()) {
                        return Err(format!("Missing or misrouted matrix case {id}").into());
                    }
                    count += 1;
                }
            }
        }
        if self
            .cases
            .iter()
            .filter(|case| case.group == "Matrix")
            .count()
            != count
        {
            return Err("Unexpected number of matrix cases".into());
        }
        Ok(())
    }
}

// These local VOD playlists use bare segment names and a single optional
// initialization map. Reject external references without following them.
fn check_hls(dir: &Path, name: &str) -> Result<()> {
    check_file(dir, name)?;
    let playlist = fs::read_to_string(dir.join(name))?;
    let mut segments = 0;
    for line in playlist.lines() {
        if let Some(map) = line.strip_prefix("#EXT-X-MAP:URI=") {
            let init = map
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or("Malformed initialization map")?;
            check_file(dir, init)?;
        } else if !line.is_empty() && !line.starts_with('#') {
            check_file(dir, line)?;
            segments += 1;
        }
    }
    if segments == 0 || !playlist.trim_end().ends_with("#EXT-X-ENDLIST") {
        return Err(format!("Incomplete VOD playlist {name}").into());
    }
    Ok(())
}

pub fn verify(dir: &Path) -> Result<()> {
    check_file(dir, "index.json")?;
    let catalogue: Catalogue = serde_json::from_slice(&fs::read(dir.join("index.json"))?)?;
    let files = catalogue.index(dir)?;
    catalogue.check_matrix(&files)?;
    for name in ["low.m3u8", "high.m3u8", "fragmented.m3u8"] {
        check_hls(dir, name)?;
    }
    for id in [
        "mp4-h264-aac",
        "mkv-hevc-aac",
        "webm-vp9-opus",
        "mp4-av1-none",
        "qcif-h261",
        "custom-h263p",
        "sorenson",
        "dvd-lpcm",
        "cineform",
        "avid",
        "kona",
        "graphics",
        "magic",
        "utvideo",
        "dvr",
        "archive",
        "bluray-lpcm",
        "pts-wrap",
    ] {
        let file = files
            .get(id)
            .ok_or_else(|| format!("Missing timecode case {id}"))?;
        for ms in [100, 1350, 3350, 5600] {
            check_timecode(dir, file, ms, (ms / 250) as u8)?;
        }
    }
    let frozen = files
        .get("frozen-picture")
        .ok_or("Missing freeze control")?;
    check_timecode(dir, frozen, 4200, 0)?;
    println!(
        "Verified {} catalogue entries, HLS segments and picture timecodes",
        files.len()
    );
    Ok(())
}

fn check_timecode(dir: &Path, file: &str, ms: u32, expected: u8) -> Result<()> {
    // Decode from the start before selecting the timecode. An input seek
    // can land on the next keyframe in formats without an index (VOB).
    // This verifies the source pixels independently of the player's seek.
    let output = Command::new("ffmpeg")
        .current_dir(dir)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-i",
            file,
            "-ss",
            &format!("{ms}ms"),
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-vf",
            "scale=100:50",
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "Could not sample {file} at {ms} ms: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let actual = read_stamp(&output.stdout)?;
    if actual != expected {
        return Err(format!("{file} at {ms} ms has timecode {actual}, expected {expected}").into());
    }
    Ok(())
}

fn read_stamp(pixels: &[u8]) -> Result<u8> {
    if pixels.len() != 100 * 50 {
        return Err("Expected one 100 × 50 grayscale frame".into());
    }
    // Sample the centre of each five-pixel square in the first row.
    let mut value = 0;
    for bit in 0..5 {
        if pixels[202 + 5 * bit] > 128 {
            value |= 1 << bit;
        }
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_accept_local_file_names() {
        for name in [
            "",
            "..",
            "/tmp/x",
            "../x",
            r"..\x",
            "file:abc",
            "https://example.org/a",
            "-i",
            "a%2fb",
        ] {
            assert!(asset_name(name).is_err(), "{name}");
        }
        assert!(asset_name("mkv-h264-pcm_s16le.mkv").is_ok());
    }

    #[test]
    fn reject_partial_frames_and_read_bits_in_source_order() {
        let mut pixels = [0; 5000];
        assert!(read_stamp(&pixels[..4999]).is_err());
        assert_eq!(read_stamp(&pixels).unwrap(), 0);
        pixels[202] = 255;
        pixels[217] = 240;
        pixels[222] = 127;
        assert_eq!(read_stamp(&pixels).unwrap(), 9);
    }
}
