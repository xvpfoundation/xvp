//! Navigation state is owned by a single source, including output switches.
use wasm_bindgen::prelude::*;
use xvp_core::navigation::{Bookmarks, Kind, Marker, Markers};

/// Ordered intro and credit intervals for one presentation.
#[wasm_bindgen]
#[derive(Default)]
pub struct SkipMarkers(Markers);

#[wasm_bindgen]
impl SkipMarkers {
    /// Create an empty marker list.
    #[wasm_bindgen(constructor)]
    pub fn new() -> SkipMarkers {
        Self::default()
    }

    /// Append an interval in seconds within the given duration, rejecting overlaps.
    pub fn push(
        &mut self,
        duration: f64,
        start: f64,
        end: f64,
        credits: bool,
    ) -> Result<(), JsValue> {
        let kind = if credits { Kind::Credits } else { Kind::Intro };
        Ok(self.0.push(duration, Marker { start, end, kind })?)
    }

    /// Index of the interval containing the current media position.
    pub fn active(&self, seconds: f64) -> Option<usize> {
        self.0.active(seconds)
    }
}

/// Viewer bookmarks for one media item in playback order.
#[wasm_bindgen]
#[derive(Default)]
pub struct SavedPoints(Bookmarks);

#[wasm_bindgen]
impl SavedPoints {
    /// Create an empty set of saved positions.
    #[wasm_bindgen(constructor)]
    pub fn new() -> SavedPoints {
        Self::default()
    }

    /// Insert or rename a bookmark and return its index after sorting.
    pub fn add(&mut self, duration: f64, position: f64, label: &str) -> Result<usize, JsValue> {
        Ok(self.0.add(duration, position, label)?)
    }

    /// Delete by current index and report whether an entry existed.
    pub fn remove(&mut self, index: usize) -> bool {
        self.0.remove(index)
    }

    /// Read a saved media position in seconds by current index.
    pub fn position(&self, index: usize) -> Option<f64> {
        self.0.entries().get(index).map(|p| p.position)
    }

    /// Copy the viewer label at the current index, when present.
    pub fn label(&self, index: usize) -> Option<String> {
        self.0.entries().get(index).map(|p| p.label.clone())
    }
}

/// Validate a saved position against the saved and current media durations in seconds.
#[wasm_bindgen]
pub fn resume_position(duration: f64, saved: f64, position: f64) -> Option<f64> {
    xvp_core::navigation::resume(duration, saved, position)
}
