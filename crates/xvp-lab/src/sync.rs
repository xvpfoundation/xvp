//! Measure audio and picture marker onsets on the same browser audio clock.
//! This observes the player output before hardware and display latency.
use crate::{Result, probe};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub fn generate(dir: &Path, seconds: usize) -> Result<()> {
    if !(6..=7200).contains(&seconds) {
        return Err("Choose a sync duration from 6 to 7200 seconds".into());
    }
    marker_clip(dir, seconds, "320x180")
}

pub fn generate_hd(dir: &Path) -> Result<()> {
    marker_clip(dir, 12, "1920x1080")
}

fn marker_clip(dir: &Path, seconds: usize, size: &str) -> Result<()> {
    std::fs::create_dir(dir)?;
    // Five frames and 160 ms of 1 kHz audio, starting halfway through each
    // second. Exact 10 ms source blocks avoid rounding at audio boundaries.
    probe::encode(
        dir,
        &[
            "-f",
            "lavfi",
            "-i",
            &format!(
                "color=black:s={size}:r=30,drawbox=c=white:t=fill:enable='between(mod(n,30),15,19)'"
            ),
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:sample_rate=48000:samples_per_frame=480,volume='between(mod(n,100),50,65)':eval=frame",
            "-t",
            &seconds.to_string(),
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "30",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
            "sync.mp4",
        ],
    )
}

#[derive(Deserialize)]
pub struct Markers {
    audio: Vec<f64>,
    // Older harness versions only recorded onset times.
    widths: Option<Vec<f64>>,
    video: Vec<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pairs: usize,
    median_ms: f64,
    p95_error_ms: f64,
    max_error_ms: f64,
    worst_pair: usize,
    drift_ms: f64,
    pub passed: bool,
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    (sorted[(sorted.len() - 1) / 2] + sorted[sorted.len() / 2]) / 2.
}

pub fn evaluate(markers: Markers, seconds: usize, delay: i32) -> Result<Summary> {
    if !(6..=7200).contains(&seconds) || !(-200..=200).contains(&delay) {
        return Err("Invalid sync duration or delay".into());
    }
    for (name, times) in [("audio", &markers.audio), ("video", &markers.video)] {
        if times.iter().any(|t| !t.is_finite() || *t < 0.) {
            return Err(format!("Invalid {name} marker clock").into());
        }
        // A missing pulse followed by a double onset can restore the total
        // count and leave both the median and p95 unchanged. At half a
        // period of error a pulse can no longer be paired unambiguously.
        for (index, pair) in times.windows(2).enumerate() {
            let interval = pair[1] - pair[0];
            if (interval - 1000.).abs() >= 500. {
                return Err(format!(
                    "Irregular {name} interval after marker {} at {:.1} ms: {interval:.1} ms. Expected {seconds} markers, received {}",
                    index + 1, pair[0], times.len()
                ).into());
            }
        }
        if times.len() != seconds {
            return Err(format!(
                "Expected {seconds} {name} markers, received {}",
                times.len()
            )
            .into());
        }
    }
    if let Some(widths) = &markers.widths {
        if widths.len() != seconds {
            return Err(
                format!("Expected {seconds} tone lengths, received {}", widths.len()).into(),
            );
        }
        // The reference sine lasts 160 ms. Allow two 10 ms source blocks of
        // tolerance for codec edges but reject truncated or merged pulses.
        for (index, width) in widths.iter().enumerate() {
            if !(140.0..=180.0).contains(width) {
                return Err(format!(
                    "Tone {} lasted {width:.2} ms, expected 140–180 ms",
                    index + 1
                )
                .into());
            }
        }
    }
    let offsets: Vec<_> = markers
        .audio
        .iter()
        .zip(markers.video)
        .map(|(sound, picture)| sound - picture)
        .collect();
    let window = (seconds / 4).max(3);
    let drift_ms = median(&offsets[seconds - window..]) - median(&offsets[..window]);
    let mut errors: Vec<_> = offsets
        .iter()
        .map(|t| (t - f64::from(delay)).abs())
        .collect();
    let (index, &max_error_ms) = errors
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .expect("at least six marker pairs");
    let p95_error_ms = *errors
        .select_nth_unstable_by(seconds - 1 - seconds / 20, f64::total_cmp)
        .1;
    Ok(Summary {
        pairs: seconds,
        median_ms: median(&offsets),
        p95_error_ms,
        max_error_ms,
        worst_pair: index + 1,
        drift_ms,
        passed: p95_error_ms <= 80. && drift_ms.abs() <= 40.,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(offset: f64, slope: f64) -> Markers {
        let video: Vec<_> = (0..60).map(|i| f64::from(i) * 1000. + 500.).collect();
        let audio = video.iter().map(|t| t + offset + t * slope).collect();
        Markers {
            audio,
            widths: None,
            video,
        }
    }

    #[test]
    fn correct_onsets_do_not_excuse_cut_or_merged_tones() {
        for width in [0., 38.625, 139.99, 180.01, 320., f64::NAN] {
            let mut m = sample(0., 0.);
            let mut lengths = vec![160.; 60];
            lengths[2] = width;
            m.widths = Some(lengths);
            assert!(evaluate(m, 60, 0).is_err());
        }
        let mut m = sample(0., 0.);
        m.widths = Some(vec![160.; 59]);
        assert!(evaluate(m, 60, 0).is_err());
        let mut m = sample(0., 0.);
        m.widths = Some(vec![159.94; 60]);
        assert!(evaluate(m, 60, 0).unwrap().passed);
    }

    #[test]
    fn distinguishes_constant_user_delay_from_accumulating_drift() {
        let stable = evaluate(sample(200., 0.), 60, 200).unwrap();
        assert!(stable.passed);
        assert_eq!(stable.median_ms, 200.);
        assert!(!evaluate(sample(200., 0.), 60, 0).unwrap().passed);
        let drift = evaluate(sample(0., 0.001), 60, 0).unwrap();
        assert_eq!(drift.drift_ms, 45.);
        assert!(!drift.passed);
    }

    #[test]
    fn locates_an_isolated_error_before_selecting_the_percentile() {
        let mut partial = sample(10., 0.);
        partial.audio[31] += 90.;
        let summary = evaluate(partial, 60, 10).unwrap();
        assert_eq!(summary.p95_error_ms, 0.);
        assert_eq!(summary.max_error_ms, 90.);
        assert_eq!(summary.worst_pair, 32);
    }

    #[test]
    fn extra_and_missing_onsets_cannot_cancel_out() {
        let mut partial = sample(0., 0.);
        partial.audio[13] = partial.audio[12] + 81.;
        let message = evaluate(partial, 60, 0).unwrap_err().to_string();
        assert!(message.contains("audio interval after marker 13"));
        assert!(message.contains("81.0 ms"));
        let mut gap = sample(0., 0.);
        gap.video.remove(10);
        let message = evaluate(gap, 60, 0).unwrap_err().to_string();
        assert!(message.contains("video interval after marker 10"));
        assert!(message.contains("2000.0 ms"));
    }

    #[test]
    fn missing_and_repeated_markers_cannot_disappear_in_the_median() {
        let mut partial = sample(0., 0.);
        partial.audio.pop();
        assert!(evaluate(partial, 60, 0).is_err());
        let mut duplicate = sample(0., 0.);
        duplicate.video[1] = duplicate.video[0];
        assert!(evaluate(duplicate, 60, 0).is_err());
    }
}
