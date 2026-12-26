//! Translate clock readings and fixed event names at the browser boundary.
use std::time::Duration;
use wasm_bindgen::prelude::*;
use xvp_core::quality::{Event, Quality};

const EVENTS: &[(&str, Event)] = &[
    ("open", Event::Open),
    ("ready", Event::Ready),
    ("play", Event::Play),
    ("playing", Event::Playing),
    ("paused", Event::Paused),
    ("seek", Event::Seek),
    ("switch", Event::Switch),
    ("buffering", Event::Buffering),
    ("reconnecting", Event::Reconnecting),
    ("ended", Event::Ended),
    ("error", Event::Error),
    ("closed", Event::Closed),
];

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Owned by a single source, including its seeks and output replacements.
#[wasm_bindgen]
#[derive(Default)]
pub struct QualityMeter(Quality);

#[wasm_bindgen]
impl QualityMeter {
    /// Create an empty, source-local event history.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Observe a transition in elapsed milliseconds from the same clock origin.
    pub fn record(&mut self, now_ms: f64, kind: &str) -> Result<(), JsError> {
        let (_, event) = EVENTS
            .iter()
            .find(|(name, _)| *name == kind)
            .ok_or_else(|| JsError::new("Invalid playback event."))?;
        self.0.record(crate::time(now_ms / 1000.0), *event);
        Ok(())
    }

    /// Elapsed time through the first ready state.
    pub fn ready_ms(&self) -> Option<f64> {
        self.0.ready().map(millis)
    }

    /// Elapsed time from requesting play through playback starting.
    pub fn startup_ms(&self) -> Option<f64> {
        self.0.startup().map(millis)
    }

    /// Number of evicted events, including superseded seeks.
    pub fn discarded(&self) -> f64 {
        self.0.discarded() as f64
    }

    /// Number of seeks since opening the source.
    pub fn seeks(&self) -> f64 {
        self.0.seeks() as f64
    }

    /// Count of interruptions to established playback.
    pub fn stalls(&self) -> f64 {
        self.0.stalls() as f64
    }

    /// Cumulative interrupted time, including any current wait.
    pub fn stalled_ms(&self, now_ms: f64) -> f64 {
        millis(self.0.stalled(crate::time(now_ms / 1000.0)))
    }

    /// Time that it has played, including the current run.
    pub fn played_ms(&self, now_ms: f64) -> f64 {
        millis(self.0.played(crate::time(now_ms / 1000.0)))
    }

    /// Copy only when the host requests a snapshot.
    pub fn events(&self) -> js_sys::Array {
        self.0
            .trace()
            .map(|(at, event)| {
                let (name, _) = EVENTS.iter().find(|(_, value)| value == event).unwrap();
                js_sys::Array::of2(&millis(*at).into(), &JsValue::from_str(name))
            })
            .collect()
    }
}
