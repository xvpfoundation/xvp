//! Pull-based raw output. The host owns the frame and sample storage.
use wasm_bindgen::prelude::*;
use xvp_core::extract::{Interval, Selection};

/// Validated extraction bounds shared by the picture and PCM readers.
#[wasm_bindgen]
pub struct DecodeInterval(Interval);

#[wasm_bindgen]
impl DecodeInterval {
    /// Select a half-open interval of up to five minutes. All times are seconds.
    #[wasm_bindgen(constructor)]
    pub fn new(
        origin: f64,
        start: f64,
        end: f64,
        duration: f64,
    ) -> Result<DecodeInterval, JsError> {
        Interval::new(origin, start, end, duration)
            .map(Self)
            .ok_or_else(|| JsError::new("Choose an interval of up to 300 seconds inside the file."))
    }

    /// Absolute source time at which to start decoding, in seconds.
    pub fn seek_time(&self) -> f64 {
        self.0.seek_time()
    }

    /// Empty for preroll, absent at EOF. Otherwise position, offset and count.
    pub fn select(
        &self,
        micros: f64,
        rate: Option<u32>,
        length: usize,
    ) -> Result<Option<Vec<f64>>, JsError> {
        let decision = match rate {
            Some(rate) => self.0.select(micros, rate, length),
            None => self.0.picture(micros),
        };
        Ok(
            match decision.ok_or_else(|| JsError::new("Invalid decoder output."))? {
                Selection::Earlier => Some(Vec::new()),
                Selection::Finished => None,
                Selection::Include {
                    position,
                    first,
                    count,
                } => Some(vec![position, first as f64, count as f64]),
            },
        )
    }
}

/// Bounded, on-demand audio inspection for one file and seek.
#[wasm_bindgen]
pub struct SilenceScan(xvp_core::silence::SilentLead);

#[wasm_bindgen]
impl SilenceScan {
    /// Set a threshold in dBFS and a minimum quiet interval in seconds.
    #[wasm_bindgen(constructor)]
    pub fn new(
        origin: f64,
        start: f64,
        duration: f64,
        db: f64,
        minimum: f64,
    ) -> Result<SilenceScan, JsError> {
        xvp_core::silence::SilentLead::new(origin, start, duration, db, minimum)
            .map(Self)
            .ok_or_else(|| JsError::new("Invalid silence scan options or position."))
    }
    /// Inspect one planar PCM block. Stop decoding when this returns true.
    pub fn push(&mut self, micros: f64, rate: u32, channels: usize, samples: &[f32]) -> bool {
        self.0.push(micros, rate, channels, samples)
    }
    /// Media time in seconds just before the detected sound, if safe to skip.
    pub fn target(&self) -> Option<f64> {
        self.0.target()
    }
}

use xvp_core::reverse::{Clock, Decision, Window};

/// Retained frame budget for one forward decode pass during reverse playback.
#[wasm_bindgen]
pub struct ReverseWindow(Window);

#[wasm_bindgen]
impl ReverseWindow {
    /// Open a window up to the exclusive media end. Both arguments are seconds.
    #[wasm_bindgen(constructor)]
    pub fn new(origin: f64, end: f64) -> Result<ReverseWindow, JsError> {
        Window::new(origin, end)
            .map(Self)
            .ok_or_else(|| JsError::new("Invalid reverse interval."))
    }
    /// Absolute decoder seek time in seconds for the current pass.
    pub fn seek_time(&self) -> f64 {
        self.0.seek_time()
    }
    /// Exclusive media end in seconds for the preceding window, once populated.
    pub fn edge(&self) -> Option<f64> {
        self.0.edge()
    }
    /// Nonnegative retirement count, -1 for preroll, absent at the boundary.
    pub fn push(&mut self, timestamp: f64, bytes: usize) -> Result<Option<i32>, JsError> {
        match self.0.push(timestamp, bytes) {
            Some(Decision::Keep(count)) => Ok(Some(count as i32)),
            Some(Decision::Ignore) => Ok(Some(-1)),
            Some(Decision::Stop) => Ok(None),
            None => Err(JsError::new("Invalid reverse picture size or order.")),
        }
    }
}

/// Pace descending picture timestamps against a local monotonic clock.
#[wasm_bindgen]
#[derive(Default)]
pub struct ReverseClock(Clock);
#[wasm_bindgen]
impl ReverseClock {
    /// Start a new sequence with no previous presentation time.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }
    /// Test whether the picture is due at the requested speed and record it if due.
    pub fn due(&mut self, position: f64, now: f64, speed: f64) -> bool {
        self.0.due(position, now, speed)
    }
}

/// Bounded mixer for preloaded audio intervals.
#[wasm_bindgen]
pub struct AudioSequence(xvp_core::sequence::Sequence);

#[wasm_bindgen]
impl AudioSequence {
    /// Select mono or stereo floating point audio with a single sample rate.
    #[wasm_bindgen(constructor)]
    pub fn new(rate: u32, channels: usize, fade: f64) -> Result<AudioSequence, JsError> {
        xvp_core::sequence::Sequence::new(rate, channels, fade)
            .map(Self)
            .ok_or_else(|| JsError::new("Invalid sample rate, channel count or overlap."))
    }
    /// Begin an interval. Returns the frame offset in the joined output.
    pub fn begin(&mut self, start: f64, end: f64) -> Result<usize, JsError> {
        self.0
            .begin(start, end)
            .ok_or_else(|| JsError::new("Invalid audio sequence boundary, overlap or size."))
    }
    /// Return all completed interleaved samples as WAVE payload bytes.
    pub fn push(&mut self, time: f64, left: &[f32], right: &[f32]) -> Result<Vec<u8>, JsError> {
        self.0
            .push(time, left, right)
            .ok_or_else(|| JsError::new("Inconsistent PCM in audio sequence."))
    }
    /// Consume the mixer. Prefix the last payload with the 56-byte header.
    pub fn finish(self) -> Result<Vec<u8>, JsError> {
        let (mut header, tail) = self
            .0
            .finish()
            .ok_or_else(|| JsError::new("Incomplete audio sequence."))?;
        header.extend(tail);
        Ok(header)
    }
}
