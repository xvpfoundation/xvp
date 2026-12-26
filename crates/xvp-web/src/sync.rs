//! Numeric adapter for the shared follower clock.
use wasm_bindgen::prelude::*;
use xvp_core::sync::{Follower, Sample};

/// Follower history for a single source and leader epoch.
#[wasm_bindgen]
#[derive(Default)]
pub struct SyncClock(Follower);

#[wasm_bindgen]
impl SyncClock {
    /// Start with no accepted sequence numbers or recent seeks.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Return drift, optional target (negative for no seek) and play intent.
    pub fn accept(&mut self, sequence: u32, playing: bool, times: &[f64]) -> Option<Vec<f64>> {
        let &[
            duration,
            position,
            rate,
            age,
            local_duration,
            local_position,
            now,
        ] = times
        else {
            return None;
        };
        let correction = self.0.accept(
            Sample {
                sequence,
                duration,
                position,
                rate,
                playing,
            },
            age,
            local_duration,
            local_position,
            now,
        )?;
        Some(vec![
            correction.drift,
            correction.target.unwrap_or(-1.),
            f64::from(correction.playing),
        ])
    }
}
