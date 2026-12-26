//! An optional, longer decode workload outside the short compatibility matrix.
use crate::{Result, probe};
use serde_json::json;
use std::{fs, path::Path};

pub fn generate(dir: &Path) -> Result<()> {
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("work"))?;
    // Generate 300 distinct source frames. Repeat only the compressed video
    // so AAC priming never creates a discontinuity at a loop boundary.
    probe::encode(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=3840x2160:rate=60:duration=5",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "ultrafast",
            "-g",
            "60",
            "-b:v",
            "12M",
            "-maxrate",
            "16M",
            "-bufsize",
            "24M",
            "-pix_fmt",
            "yuv420p",
            "work/motion.mp4",
        ],
    )?;
    probe::encode(
        dir,
        &[
            "-stream_loop",
            "25",
            "-i",
            "work/motion.mp4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=130",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-movflags",
            "+faststart",
            "work/long.mp4",
        ],
    )?;
    let (_, duration) = probe::verify(
        dir,
        "work/long.mp4",
        &json!({
            "video": "h264", "audio": "aac", "channels": 2,
            "properties": {"width": 3840, "height": 2160, "pix_fmt": "yuv420p"}
        }),
    )?;
    if (duration - 130.).abs() > 0.05 {
        return Err("Unexpected sustained clip duration".into());
    }
    fs::rename(dir.join("work/long.mp4"), dir.join("4k60.mp4"))?;
    Ok(())
}
