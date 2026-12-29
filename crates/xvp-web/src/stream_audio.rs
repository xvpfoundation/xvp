//! Schedule decoded audio against a media element's clock on WebKit.
//! Retain buffered PCM for local seeks until the corresponding MSE eviction.

use std::collections::VecDeque;
use wasm_bindgen::prelude::*;

/// How much sound waits for its picture or a step back: about two minutes of six channels.
const BUDGET: u32 = 128 * 1024 * 1024;

struct Block {
    start: f64,
    end: f64,
    skip: f64,
    bytes: u32,
    buffer: JsValue,
}

/// One stream's bounded Web Audio replay window, measured in media seconds.
#[wasm_bindgen]
#[derive(Default)]
pub struct StreamAudio {
    blocks: VecDeque<Block>,
    committed: usize,
    bytes: u32,
    next: usize,
    anchor: Option<f64>,
    correction: Option<f64>,
    stalled: bool,
    when: f64,
    trim: f64,
    from: f64,
    skip: f64,
}

#[wasm_bindgen]
impl StreamAudio {
    /// Start with an empty replay window.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stage a block under the replay limits without making partial audio audible.
    pub fn stage(&mut self, start: f64, duration: f64, bytes: u32, buffer: JsValue) -> bool {
        self.push_block(start, duration, bytes, buffer, None)
    }

    /// A recovered LL-HLS parent contains the same AAC samples as its
    /// already committed prefix. Schedule only samples beyond that edge.
    pub fn stage_tail(&mut self, start: f64, duration: f64, bytes: u32, buffer: JsValue) -> bool {
        let edge = self.committed.checked_sub(1).map(|i| self.blocks[i].end);
        self.push_block(start, duration, bytes, buffer, edge)
    }

    fn push_block(
        &mut self,
        start: f64,
        duration: f64,
        bytes: u32,
        buffer: JsValue,
        edge: Option<f64>,
    ) -> bool {
        if !start.is_finite() || !(0.0..=10.).contains(&duration) || duration == 0. {
            return false;
        }
        let skip = edge.map_or(0., |end| (end - start).max(0.));
        if skip > 0. && duration - skip <= 0.000_001 {
            return true;
        }
        if bytes > BUDGET - self.bytes || self.blocks.len() >= 8192 {
            return false;
        }
        self.bytes += bytes;
        self.blocks.push_back(Block {
            start: start + skip,
            end: start + duration,
            skip,
            bytes,
            buffer,
        });
        true
    }

    /// Publish all blocks of a drained fragment. Return whether it carried audio.
    pub fn commit(&mut self) -> bool {
        let added = self.committed < self.blocks.len();
        self.committed = self.blocks.len();
        added
    }

    /// A cancelled transfer never reaches the corresponding media buffer.
    pub fn rollback(&mut self) {
        for block in self.blocks.drain(self.committed..) {
            self.bytes -= block.bytes;
        }
    }

    /// Evict samples along with the media element's old buffered range.
    pub fn remove_before(&mut self, end: f64) {
        while self.blocks.front().is_some_and(|b| b.end <= end) {
            if let Some(b) = self.blocks.pop_front() {
                self.bytes -= b.bytes;
            }
            self.committed = self.committed.saturating_sub(1);
            self.next = self.next.saturating_sub(1);
        }
    }

    /// Only sound the media element has accepted can follow an in-place seek.
    pub fn covers(&self, position: f64) -> bool {
        self.blocks
            .iter()
            .take(self.committed)
            .any(|block| block.start <= position && position < block.end)
    }

    /// Recompute the scheduling anchor on resume, rate change or seek.
    /// Allow one correction at a stationary position. WebKit can stop
    /// without a waiting event, even as the audio clock keeps running.
    pub fn reset(&mut self, correction: Option<f64>) {
        self.stalled = correction.is_some() && self.correction == correction;
        self.correction = correction;
        self.next = 0;
        self.anchor = None;
    }

    /// Whether the element's clock left the one the scheduled sound follows.
    pub fn drifted(&self, position: f64, now: f64, rate: f64) -> bool {
        self.anchor
            .is_some_and(|a| (a - (now - position / rate)).abs() > 0.05)
    }

    /// Return one due block and cache its Web Audio start time and trim.
    /// Hold a stable anchor across animation frames to avoid rounding gaps.
    pub fn due(&mut self, position: f64, now: f64, rate: f64) -> Option<JsValue> {
        if !rate.is_finite() || rate <= 0. {
            return None;
        }
        if self.stalled {
            if self.correction == Some(position) {
                return None;
            }
            self.stalled = false;
            self.correction = None;
        }
        let anchor = now - position / rate;
        if self.anchor.is_none_or(|a| (a - anchor).abs() > 0.05) {
            self.anchor = Some(anchor);
        }
        while self.next < self.committed {
            let block = &self.blocks[self.next];
            if block.start > position + rate * 0.4 {
                return None;
            }
            self.next += 1;
            let (start, skip) = (block.start, block.skip);
            let buffer = block.buffer.clone();
            if self.place(start, block.end - block.start, now, rate) {
                self.from = start;
                self.skip = skip;
                self.trim += skip;
                return Some(buffer);
            }
        }
        None
    }

    /// Find the Web Audio start time and trim for `duration` seconds of sound
    /// at a media time. Return false when all of it is already late.
    pub fn place(&mut self, start: f64, duration: f64, now: f64, rate: f64) -> bool {
        let Some(anchor) = self.anchor else {
            return false;
        };
        let intended = anchor + start / rate;
        self.when = now.max(intended);
        self.trim = (self.when - intended) * rate;
        // A packet timestamp rounded to microseconds can leave less than a sample.
        duration - self.trim > 0.000_001
    }

    /// Whether every committed block has been returned by `due`.
    #[wasm_bindgen(getter)]
    pub fn drained(&self) -> bool {
        self.next >= self.committed
    }

    /// Media time of the block returned by `due`.
    #[wasm_bindgen(getter)]
    pub fn from(&self) -> f64 {
        self.from
    }

    /// Seconds at its beginning that an earlier block already covers.
    #[wasm_bindgen(getter)]
    pub fn skip(&self) -> f64 {
        self.skip
    }

    /// AudioContext time for the block returned by `due`.
    #[wasm_bindgen(getter)]
    pub fn when(&self) -> f64 {
        self.when
    }
    /// Seconds to skip within that block.
    #[wasm_bindgen(getter)]
    pub fn trim(&self) -> f64 {
        self.trim
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounded_aac_preroll_does_not_schedule_a_fraction_of_a_sample() {
        let mut audio = StreamAudio::new();
        assert!(audio.stage(-0.021333, 1024. / 48000., 4096, JsValue::NULL));
        assert!(audio.commit());
        assert!(audio.due(0., 0., 1.).is_none());
    }

    #[test]
    fn a_stalled_clock_resumes_at_the_next_sample_or_explicit_seek() {
        let mut audio = StreamAudio::new();
        assert!(audio.stage(2., 1., 100, JsValue::NULL));
        assert!(audio.commit());
        audio.reset(Some(2.));
        assert!(audio.due(2., 10., 1.).is_some());
        audio.reset(Some(2.));
        assert!(audio.due(2., 10.1, 1.).is_none());
        assert!(audio.due(2., 11., 1.).is_none());
        assert!(audio.due(2.25, 12., 1.).is_some());
        assert_eq!(audio.trim(), 0.25);
        audio.reset(Some(2.25));
        audio.reset(Some(2.25));
        audio.reset(None);
        assert!(audio.due(2.25, 13., 1.).is_some());
    }

    #[test]
    fn late_start_rate_change_seek_and_eviction() {
        let mut audio = StreamAudio::new();
        assert!(!audio.stage(f64::NAN, 1., 100, JsValue::NULL));
        assert!(audio.stage(2., 1., 100, JsValue::NULL));
        assert!(audio.stage(3., 1., 100, JsValue::NULL));
        assert!(audio.commit());
        assert!(audio.due(0., 8., 1.).is_none());
        assert!(audio.drifted(2.5, 9., 2.));
        assert!(audio.due(2.5, 9., 2.).is_some());
        assert!(!audio.drifted(2.5, 9., 2.));
        assert_eq!(audio.trim(), 0.5);
        assert!(audio.due(2.5, 9., 2.).is_some());
        assert_eq!(audio.when(), 9.25);
        audio.reset(None);
        audio.remove_before(3.);
        assert_eq!(audio.bytes, 100);
        assert!(audio.due(2., 10., 1.).is_none());
        assert!(audio.due(3., 11., 1.).is_some());
    }

    #[test]
    fn recovered_parent_commits_only_unheard_samples_and_rolls_back() {
        let mut audio = StreamAudio::new();
        assert!(audio.stage(0., 1., 100, JsValue::NULL));
        assert!(audio.commit());
        assert!(audio.stage_tail(0., 1., 100, JsValue::NULL));
        assert!(!audio.commit());
        assert_eq!(audio.bytes, 100);
        assert!(audio.stage_tail(0.75, 0.5, 50, JsValue::NULL));
        audio.rollback();
        assert_eq!(audio.bytes, 100);
        assert!(audio.stage_tail(0.75, 0.5, 50, JsValue::NULL));
        assert!(audio.commit());
        assert!(audio.due(0.75, 10., 1.).is_some());
        assert!(audio.due(0.75, 10., 1.).is_some());
        assert_eq!(audio.when(), 10.25);
        assert_eq!(audio.trim(), 0.25);
        // Processed sound takes the same place on the clock, unless it is late.
        assert_eq!((audio.from(), audio.skip()), (1., 0.25));
        assert!(audio.drained());
        assert!(audio.place(1., 0.25, 10.375, 1.));
        assert_eq!((audio.when(), audio.trim()), (10.375, 0.125));
        assert!(!audio.place(1., 0.25, 10.5, 1.));
        assert!(audio.due(1., 10.25, 1.).is_none());
        audio.reset(None);
        assert!(audio.due(1.125, 17., 1.).is_some());
        assert_eq!(audio.trim(), 0.375);
    }

    #[test]
    fn cancelled_fragment_stays_inaudible_and_releases_capacity_after_eviction() {
        let mut audio = StreamAudio::new();
        assert!(audio.stage(0., 1., 100, JsValue::NULL));
        assert!(audio.commit());
        assert!(audio.stage(1., 1., 200, JsValue::NULL));
        assert!(audio.due(0., 0., 1.).is_some());
        audio.remove_before(1.);
        assert!(audio.due(1., 1., 1.).is_none());
        audio.rollback();
        assert_eq!(audio.bytes, 0);
        assert!(!audio.commit());
        assert!(audio.stage(2., 1., BUDGET, JsValue::NULL));
        assert!(!audio.stage(3., 1., 1, JsValue::NULL));
        assert!(audio.commit());
        assert!(audio.due(1., 1., 1.).is_none());
        assert!(audio.due(2., 2., 1.).is_some());
    }
}
