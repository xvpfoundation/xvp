//! What the packet reader measures, and the sizes of pictures.

use wasm_bindgen::prelude::*;
use xvp_core::media;

/// One transfer table per decoded HDR stream, owned by its worker.
#[wasm_bindgen]
pub struct SdrMapper(xvp_core::hdr::Mapper);

#[wasm_bindgen]
impl SdrMapper {
    /// Select only the PQ and HLG transfer identifiers from H.273.
    #[wasm_bindgen(constructor)]
    pub fn new(transfer: u32) -> Result<Self, JsError> {
        use xvp_core::hdr::{Mapper, Transfer};
        Ok(Self(Mapper::new(match transfer {
            16 => Transfer::Pq,
            18 => Transfer::Hlg,
            _ => return Err(JsError::new("Expected PQ or HLG.")),
        })))
    }

    /// Convert one padded 4:2:0 ten-bit image to full-range sRGB.
    pub fn rgba(&self, width: usize, height: usize, bytes: &[u8]) -> Result<Vec<u8>, JsError> {
        self.0
            .map(width, height, bytes)
            .ok_or_else(|| JsError::new("Invalid HDR picture size."))
    }
}

fn positive_integer(value: f64) -> Option<u64> {
    (value.fract() == 0.0 && (1.0..=9_007_199_254_740_991.0).contains(&value))
        .then_some(value as u64)
}

/// Validate a complete packet-duration scan of a raw elementary stream.
#[wasm_bindgen]
pub struct RawTimeline(media::RawTimeline);

#[wasm_bindgen]
impl RawTimeline {
    /// Only these formats can replace a missing or bitrate-derived duration.
    pub fn applies(format: &str) -> bool {
        media::raw_stream(format)
    }

    /// Begin only when the reader has no reliable duration and the file is small.
    pub fn create(format: &str, size: f64) -> Option<Self> {
        media::RawTimeline::new(format, positive_integer(size)?).map(Self)
    }

    /// Maximum number of packets the reader may scan.
    pub fn max_packets() -> u32 {
        media::RawTimeline::MAX_PACKETS
    }

    /// Supply the sum of positive packet durations only after clean EOF.
    pub fn finish(
        &self,
        packets: u32,
        ticks: f64,
        time_base_num: i32,
        time_base_den: i32,
    ) -> Option<f64> {
        self.0.finish(
            packets,
            positive_integer(ticks)?,
            time_base_num,
            time_base_den,
        )
    }
}

/// Policy for measuring a file that declares no duration.
#[wasm_bindgen]
pub struct FileScan;

#[wasm_bindgen]
impl FileScan {
    /// Whether a file of this size may be read to its end.
    pub fn allowed(size: f64) -> bool {
        positive_integer(size).is_some_and(media::FileScan::allowed)
    }

    /// Maximum number of packets the reader may scan.
    pub fn max_packets() -> u32 {
        media::FileScan::MAX_PACKETS
    }

    /// Duration in seconds, if the scan found a plausible one.
    pub fn span(start: f64, end: f64) -> Option<f64> {
        media::FileScan::span(start, end)
    }
}

/// Check dimensions before allocating the first frame.
#[wasm_bindgen]
pub fn valid_picture(width: u32, height: u32) -> bool {
    media::valid_picture(width, height)
}

/// Scale a pre-existing picture into a bounded PNG export canvas.
#[wasm_bindgen]
pub fn snapshot_size(width: u32, height: u32, limit: u32) -> Option<Vec<u32>> {
    media::snapshot_size(width, height, limit).map(Vec::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_timeline_rejects_inexact_browser_numbers() {
        let scan = RawTimeline::create("truehd", 3_793_626.0).unwrap();
        assert_eq!(RawTimeline::max_packets(), 120_000);
        assert_eq!(scan.finish(19_407, 776_280.0, 1, 48_000), Some(16.1725));
        for value in [
            f64::NAN,
            f64::INFINITY,
            -1.0,
            0.0,
            1.5,
            9_007_199_254_740_992.0,
        ] {
            assert!(RawTimeline::create("loas", value).is_none());
            assert_eq!(scan.finish(1, value, 1, 48_000), None);
        }
    }
}
