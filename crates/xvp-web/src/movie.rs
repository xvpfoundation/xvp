//! Inspect only top-level boxes the demuxer already read. Never search the
//! payload for a four-character tag or issue speculative range requests.
use wasm_bindgen::prelude::*;
use xvp_core::mp4_timing;

/// Incrementally verify the presentation end from sparse file reads.
#[wasm_bindgen]
pub struct MovieProbe(Option<mp4_timing::MovieProbe>);

fn position(value: f64) -> Option<u64> {
    (value.fract() == 0. && (0.0..=9_007_199_254_740_991.).contains(&value)).then_some(value as u64)
}

#[wasm_bindgen]
impl MovieProbe {
    /// File size in bytes. Invalid or incomplete inputs keep the old estimate.
    #[wasm_bindgen(constructor)]
    pub fn new(size: f64) -> Self {
        Self(position(size).map(mp4_timing::MovieProbe::new))
    }

    /// Offer a bounded read already made for demuxing, at its absolute offset.
    pub fn observe(&mut self, offset: f64, data: &[u8]) {
        let Some(offset) = position(offset) else {
            self.0 = None;
            return;
        };
        if let Some(probe) = &mut self.0 {
            probe.observe(offset, data);
        }
    }

    /// Correct only a complete, verified, unfragmented movie.
    pub fn end(&self, estimate: f64) -> Option<f64> {
        self.0.as_ref()?.end(estimate)
    }
}
