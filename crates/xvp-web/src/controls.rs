//! Turn the actions that a host binds to keys and gestures into transport commands.
//! The SDK checks focus and modifier keys first, so text fields keep their behavior.

use crate::time;
use wasm_bindgen::prelude::*;
use xvp_core::controls::{Command, Input, Volume};
use xvp_core::directional::Direction;
use xvp_core::speakers::Speakers;

/// What the SDK does for an action.
#[wasm_bindgen]
pub enum Shortcut {
    /// Leave the event to the browser.
    Ignore,
    /// Toggle play or pause.
    Toggle,
    /// Read the requested position and seek.
    Seek,
    /// Apply the updated volume to the current output.
    Volume,
}

/// Control state shared across source changes.
#[wasm_bindgen]
#[derive(Default)]
pub struct Controls {
    volume: Volume,
    target: f64,
}

#[wasm_bindgen]
impl Controls {
    /// Initialize once with the host's volume setting.
    #[wasm_bindgen(constructor)]
    pub fn new(volume: f64) -> Self {
        let mut state = Self::default();
        state.volume.set(volume);
        state
    }

    /// Follow a change that the host made.
    pub fn set_volume(&mut self, value: f64) {
        self.volume.set(value);
    }

    /// The level after a volume action.
    pub fn volume(&self) -> f64 {
        self.volume.level()
    }

    /// Position requested by the last seek action.
    pub fn target(&self) -> f64 {
        self.target
    }

    /// Apply the action of a key or gesture. Only seeks and volume steps repeat.
    pub fn action(&mut self, action: &str, repeat: bool, position: f64, live: bool) -> Shortcut {
        let input = match action {
            "forward" => Input::Forward,
            "backward" => Input::Backward,
            "louder" => Input::Louder,
            "quieter" => Input::Quieter,
            "toggle" if !repeat => Input::Toggle,
            "mute" if !repeat => Input::Mute,
            _ => return Shortcut::Ignore,
        };
        match self.volume.apply(input, time(position), live) {
            Some(Command::Seek(target)) => {
                self.target = target.as_secs_f64();
                Shortcut::Seek
            }
            Some(Command::Volume(_)) => Shortcut::Volume,
            Some(Command::Toggle) => Shortcut::Toggle,
            None => Shortcut::Ignore,
        }
    }
}

/// Classify a primary pointer displacement in CSS pixels.
#[wasm_bindgen]
pub fn swipe_direction(dx: f64, dy: f64, seconds: f64) -> Option<String> {
    Some(
        match Direction::swipe(dx, dy, seconds)? {
            Direction::Left => "left",
            Direction::Right => "right",
            Direction::Up => "up",
            Direction::Down => "down",
        }
        .into(),
    )
}

/// Index of a visible control in the requested direction.
#[wasm_bindgen]
pub fn focus_neighbor(code: &str, index: usize, layout: &[f64]) -> Option<usize> {
    let dir = match code {
        "ArrowLeft" => Direction::Left,
        "ArrowRight" => Direction::Right,
        "ArrowUp" => Direction::Up,
        "ArrowDown" => Direction::Down,
        _ => return None,
    };
    let (rects, tail) = layout.as_chunks::<4>();
    if !tail.is_empty() {
        return None;
    }
    dir.neighbor(index, rects)
}

/// Build the metadata line once per decoder plan.
#[wasm_bindgen]
pub fn track_label(
    width: u32,
    height: u32,
    fps: f64,
    video: &str,
    audio: Option<String>,
) -> String {
    let mut fields = vec![format!("{width} × {height}")];
    if fps.is_finite() && fps > 0.0 {
        let hundredths = (fps * 100.0).round() as u64;
        let rate = format!("{}.{:02}", hundredths / 100, hundredths % 100);
        let short = rate.trim_end_matches('0').trim_end_matches('.');
        fields.push(format!("{short} fps"));
    }
    let codec = match video {
        "h264" => "H.264".into(),
        "h263" => "H.263".into(),
        "h261" => "H.261".into(),
        other => other.to_ascii_uppercase(),
    };
    fields.push(codec);
    if let Some(name) = audio {
        fields.push(name.to_ascii_uppercase());
    }
    fields.join("  ·  ")
}

/// Check bounded user-supplied rows before the adapter wires a mixer.
#[wasm_bindgen]
pub fn valid_stereo(channels: usize, left: &[f64], right: &[f64]) -> bool {
    xvp_core::mix::valid_stereo(channels, left, right)
}

/// Check serialized mono objects before creating any Web Audio nodes.
#[wasm_bindgen]
pub fn valid_scene(channels: usize, records: &[f64]) -> bool {
    let (objects, remainder) = records.as_chunks::<5>();
    remainder.is_empty() && xvp_core::mix::valid_scene(channels, objects)
}

/// Samples as 5.1 if a browser would drop some of their channels. `places` has one bit
/// for each channel, or is zero if nobody knows where the channels play.
#[wasm_bindgen]
pub fn mix_speakers(
    samples: &[f32],
    channels: usize,
    places: f64,
    codec: &str,
) -> Option<Vec<f32>> {
    let stated = Speakers::stated(places as u64, channels);
    let speakers = stated.or_else(|| Speakers::usual(codec, channels))?;
    speakers.mix(samples)
}

/// Apply digital headroom to a measured track gain.
#[wasm_bindgen]
pub fn track_gain(db: f64, peak: f64) -> Option<f64> {
    xvp_core::mix::track_gain(db, peak)
}

/// Stereo center emphasis expressed as the contribution of the opposite ear.
#[wasm_bindgen]
pub fn dialogue_crossfeed(db: f64) -> Option<f64> {
    xvp_core::mix::dialogue_crossfeed(db)
}

/// One linked detector per decoded file segment.
#[wasm_bindgen]
pub struct LinkedCompressor(xvp_core::mix::Compressor);

#[wasm_bindgen]
impl LinkedCompressor {
    /// Validate the requested compression curve and release time.
    #[wasm_bindgen(constructor)]
    pub fn new(threshold_db: f64, ratio: f64, release_ms: f64) -> Result<Self, JsError> {
        xvp_core::mix::Compressor::new(threshold_db, ratio, release_ms)
            .map(Self)
            .ok_or_else(|| JsError::new("Invalid dynamic range settings."))
    }

    /// Apply a common gain in place to every plane.
    pub fn process(&mut self, pcm: &mut [f32], channels: usize, rate: u32) -> bool {
        self.0.process(pcm, channels, rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_omits_unknown_rates() {
        assert_eq!(
            track_label(480, 270, f64::NAN, "h264", None),
            "480 × 270  ·  H.264"
        );
        assert_eq!(
            track_label(480, 270, 23.976, "vp9", Some("opus".into())),
            "480 × 270  ·  23.98 fps  ·  VP9  ·  OPUS"
        );
    }

    #[test]
    fn repeated_actions_do_not_toggle_pause() {
        let mut state = Controls::new(0.5);
        assert!(matches!(
            state.action("toggle", true, 0., false),
            Shortcut::Ignore
        ));
        assert!(matches!(
            state.action("forward", true, 1., false),
            Shortcut::Seek
        ));
        assert_eq!(state.target(), 6.0);
    }
}

/// Optional pitch processing for one continuous run of decoded PCM.
#[wasm_bindgen]
pub struct PitchShift(xvp_core::pitch::Pitch);

#[wasm_bindgen]
impl PitchShift {
    /// Set pitch in semitones relative to the original recording.
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32, channels: usize, semitones: f64, speed: f64) -> Result<Self, JsError> {
        xvp_core::pitch::Pitch::new(rate, channels, semitones, speed)
            .map(Self)
            .ok_or_else(|| JsError::new("Unsupported pitch configuration."))
    }

    /// Supply planar samples. An empty final block drains all remaining audio.
    pub fn process(&mut self, data: &[f32], end: bool) -> Result<Vec<f32>, JsError> {
        self.0
            .process(data, end)
            .ok_or_else(|| JsError::new("Invalid pitch input."))
    }
}
