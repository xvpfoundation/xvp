//! Verify RPZA preroll independently of the MOV sync-sample flags.

use wasm_bindgen::prelude::*;

/// Tracks which 4×4 blocks have been overwritten since a seek.
#[wasm_bindgen]
pub struct RpzaHistory(xvp_core::rpza::RpzaHistory);

#[wasm_bindgen]
impl RpzaHistory {
    /// Begin a single seek attempt. Dimensions must match the decoder.
    pub fn create(width: u32, height: u32) -> Option<Self> {
        xvp_core::rpza::RpzaHistory::create(width, height).map(Self)
    }

    /// Return 1 for complete coverage, 0 for pending or -1 on invalid input.
    pub fn observe(&mut self, data: &[u8]) -> i32 {
        self.0.observe(data)
    }
}
