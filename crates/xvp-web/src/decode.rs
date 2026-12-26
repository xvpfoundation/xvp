//! Decisions for the codec worker's demuxer and decoder loop. The worker
//! reports damage and broadcast packets. The shared policy answers.

use wasm_bindgen::prelude::*;
use xvp_core::decode::{self, Damage, Join};

mod rpza;
pub use rpza::RpzaHistory;

/// Damage budget for one codec worker.
#[wasm_bindgen]
#[derive(Default)]
pub struct DamageBudget(Damage);

#[wasm_bindgen]
impl DamageBudget {
    /// Start with no recorded damage.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one output. Isolated damage never accumulates.
    pub fn decoded(&mut self) {
        self.0.decoded();
    }

    /// Record one damaged packet or frame. A false result means the source
    /// has stopped decoding and the worker must report a failure.
    pub fn skip(&mut self) -> bool {
        self.0.skip()
    }
}

/// Start of one broadcast connection: the scans that look for the picture
/// format and the gate that holds packets until the first key picture.
#[wasm_bindgen]
pub struct BroadcastStart {
    pass: u32,
    join: Join,
}

#[wasm_bindgen]
impl BroadcastStart {
    /// Begin with the short first scan.
    #[wasm_bindgen(constructor)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            pass: 0,
            join: Join::new(true),
        }
    }

    /// Bytes of the connection's prefix the worker keeps for a longer scan.
    pub fn retain() -> u32 {
        decode::SCAN_BYTES
    }

    /// Byte budget of the current scan.
    pub fn bytes(&self) -> u32 {
        decode::broadcast_scan(self.pass).map_or(0, |scan| scan.bytes)
    }

    /// Media-time budget of the current scan, in microseconds.
    pub fn micros(&self) -> f64 {
        decode::broadcast_scan(self.pass).map_or(0.0, |scan| scan.duration.as_micros() as f64)
    }

    /// Move to the next, longer scan. A false result ends the search.
    pub fn widen(&mut self) -> bool {
        let next = self.pass.saturating_add(1);
        if decode::broadcast_scan(next).is_none() {
            return false;
        }
        self.pass = next;
        true
    }

    /// Report one demuxed packet. `seconds` is its decode time, or NaN when
    /// the stream supplies none. Returns whether the worker may use it.
    pub fn admit(&mut self, video: bool, key: bool, seconds: f64) -> bool {
        self.join.admit(video, key, Some(seconds))
    }
}
