//! WASM bindings for adaptive streams, media I/O and controls. Every page loads them, so what
//! only files need is in `xvp-web-files`. [`stream::StreamSession`] uses milliseconds from the
//! browser's monotonic clock and timer APIs.

pub mod breaks;
pub mod captions;
pub mod controls;
pub mod decode;
pub mod engine;
mod fragment;
pub mod media;
pub mod movie;
pub mod navigation;
pub mod playlist;
pub mod quality;
pub mod source;
pub mod stream;
pub mod stream_audio;
pub mod sync;

use std::time::Duration;
#[cfg(feature = "lab")]
use wasm_bindgen::prelude::*;

fn time(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds)
        .unwrap_or_default()
        .min(Duration::from_secs(u32::MAX.into()))
}

/// What the engine decides in a random session of its simulator, as one number.
#[cfg(feature = "lab")]
#[wasm_bindgen]
pub fn decisions(number: u32) -> String {
    format!("{:016x}", xvp_core::engine::decisions(number.into()))
}
