//! Own browser references in the portable presentation queue. Pixels and
//! samples stay in their original browser allocations.

use crate::{Transport, time};
use wasm_bindgen::prelude::*;
use xvp_core::output::{Output, Presentation, QueueError};
use xvp_core::pacing::Refresh;

#[wasm_bindgen]
extern "C" {
    /// Browser video frame.
    #[derive(Clone)]
    #[wasm_bindgen(typescript_type = "VideoFrame")]
    pub type Frame;
    #[wasm_bindgen(method, catch, js_name = close)]
    fn release(this: &Frame) -> Result<(), JsValue>;

    /// Web Audio buffer.
    #[wasm_bindgen(typescript_type = "AudioBuffer")]
    pub type Audio;

    /// Scheduled Web Audio node.
    #[wasm_bindgen(typescript_type = "{ stop(): void }")]
    pub type Node;
    #[wasm_bindgen(method, catch, js_name = stop)]
    fn cancel(this: &Node) -> Result<(), JsValue>;

    /// Synchronous browser output operations.
    #[wasm_bindgen(
        typescript_type = "{ draw(frame: VideoFrame): void; schedule(buffer: AudioBuffer, when: number, trim: number): { stop(): void } }"
    )]
    pub type Surface;
    #[wasm_bindgen(method, catch, js_name = draw)]
    fn paint(this: &Surface, frame: &Frame) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch, js_name = schedule)]
    fn start(this: &Surface, buffer: &Audio, when: f64, trim: f64) -> Result<Node, JsValue>;
}

/// Sole owner of a queued frame, including after early returns and seeks.
pub struct Picture(Frame);

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = self.0.release();
    }
}

/// A scheduled sound is cancelled if a seek, pause or rate change drops it.
pub struct Sound(Node);

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.0.cancel();
    }
}

impl Output for Surface {
    type Picture = Picture;
    type Audio = Audio;
    type Scheduled = Sound;
    type Error = JsValue;

    fn draw(&self, picture: &Picture) -> Result<(), JsValue> {
        self.paint(&picture.0)
    }

    fn schedule(&self, buffer: &Audio, when: f64, trim: f64) -> Result<Sound, JsValue> {
        self.start(buffer, when, trim).map(Sound)
    }
}

fn describe(error: QueueError) -> JsError {
    JsError::new(match error {
        QueueError::InvalidTime => "Invalid media timestamp.",
        QueueError::Discontinuity => "The broadcast timeline changed.",
        QueueError::VideoOverflow => "Video decoder exceeded its queue limit.",
        QueueError::AudioOverflow => "Audio is too far ahead of video.",
    })
}

/// The decoded output owned by one seek. Free it before replacing the readers.
#[wasm_bindgen]
pub struct OutputQueue(Presentation<Surface>);

#[wasm_bindgen]
impl OutputQueue {
    /// Omit the origin for an unseekable broadcast.
    #[wasm_bindgen(constructor)]
    pub fn new(epoch: u32, target: f64, origin: Option<f64>) -> Self {
        Self(Presentation::new(epoch, target, origin))
    }

    /// Absolute file timestamp in seconds.
    pub fn start(&self) -> f64 {
        self.0.start()
    }

    /// Identify a stable rate on decoded pictures in this epoch.
    pub fn content_fps(&self) -> Option<f32> {
        self.0.content_rate()
    }

    /// Return a candidate from the modes known to a native host.
    pub fn matching_rate(&self, speed: f64, modes: &[f64]) -> Option<f64> {
        xvp_core::pacing::matching_rate(self.0.content_rate()?, speed, modes)
    }

    /// Supply the original audio track time base before decoding the file.
    pub fn set_audio_tick(&mut self, micros: f64) {
        self.0.set_audio_tick(micros);
    }

    /// Configure file audio delay and return the absolute seek time for audio.
    pub fn audio_start(&mut self, delay: f64) -> f64 {
        self.0.set_audio_delay(delay);
        self.0.audio_start()
    }

    /// One external audio clock per finite seek.
    pub fn external_audio(&mut self, origin: f64) -> Result<(), JsError> {
        if !self.0.set_audio_origin(origin) {
            return Err(JsError::new("Invalid external audio origin."));
        }
        Ok(())
    }

    /// Previous presentation timestamp or a target immediately before the current picture.
    pub fn previous_frame(&self) -> Option<f64> {
        self.0.previous_frame()
    }

    /// Move the paused file clock to the next queued presentation timestamp.
    pub fn step(&mut self, clock: &mut Transport) -> bool {
        self.0.step(&mut clock.playback)
    }

    /// Catch up through decoded media before the first synchronized draw.
    pub fn align_join(&mut self, clock: &mut Transport, elapsed: f64) -> bool {
        self.0.align_join(&mut clock.playback, time(elapsed))
    }

    /// Whether the video reader should request more packets.
    pub fn video_room(&self) -> bool {
        self.0.video_room()
    }

    /// Whether the pending join can accept both parts of a video refill.
    pub fn join_refill_room(&self) -> bool {
        self.0.join_refill_room()
    }

    /// Whether the audio reader should request more packets.
    pub fn audio_room(&self) -> bool {
        self.0.audio_room()
    }

    /// Mark the video decoder as flushed.
    pub fn finish_video(&mut self) {
        self.0.finish_video();
    }

    /// Mark the audio decoder as flushed.
    pub fn finish_audio(&mut self) {
        self.0.finish_audio();
    }

    /// Pairs of buffered start and end times in media seconds. At most one
    /// pair per retained audio clip, or one pair for video alone.
    pub fn buffered(&self, clock: &Transport, now: f64) -> Vec<f64> {
        let mut bounds = Vec::new();
        self.0.buffered(&clock.playback, time(now), |range| {
            bounds.extend([range.start, range.end]);
        });
        bounds
    }

    /// Take ownership of a picture and optional preceding timestamp in microseconds.
    pub fn picture(
        &mut self,
        timestamp: f64,
        frame: Frame,
        previous: Option<f64>,
    ) -> Result<(), JsError> {
        self.0
            .picture_with_previous(timestamp, Picture(frame), previous)
            .map_err(describe)
    }

    /// Read the target timestamp before fetching any packets.
    pub fn index_picture(&mut self, cursor: &crate::demux::MediaCursor) {
        if let Some(time) = cursor.seek_picture(self.0.start()) {
            self.0.indexed_picture(time);
        }
    }

    /// Borrow the picture covering the target until the queue is freed.
    pub fn preview(&self) -> Option<Frame> {
        self.0.preview().map(|picture| picture.0.clone())
    }

    /// Retain the decoded buffer without copying the samples into Rust.
    pub fn sound(&mut self, timestamp: f64, duration: f64, buffer: Audio) -> Result<(), JsError> {
        self.0.sound(timestamp, duration, buffer).map_err(describe)
    }

    /// Set or clear the section endpoint in media seconds.
    pub fn set_audio_end(&mut self, clock: &mut Transport, end: Option<f64>) {
        self.0.set_audio_end(&mut clock.playback, end.map(time));
    }

    /// Cancel audio scheduled at the old playback rate or clock position.
    pub fn silence(&mut self) {
        self.0.silence();
    }

    /// Forget queued audio so that the caller can supply it again, processed
    /// for another speed.
    pub fn clear_sound(&mut self) {
        self.0.clear_sound();
    }

    /// Seconds of media from the first queued clip to the last.
    pub fn sound_span(&self) -> f64 {
        self.0.sound_span()
    }

    /// Present at most one frame and schedule nearby clips. Return the number
    /// of pictures discarded during this refresh.
    ///
    /// `now` is the audio clock in seconds and `ready` whether it is running.
    /// When an animation frame drives the refresh, `display` is its timestamp
    /// and `wall` the same clock read together with `now`, both in
    /// milliseconds, and `latency` is the audio output delay in seconds.
    /// Omit all three for a timer tick.
    #[allow(clippy::too_many_arguments)]
    pub fn refresh(
        &mut self,
        clock: &mut Transport,
        now: f64,
        ready: bool,
        surface: &Surface,
        display: Option<f64>,
        wall: Option<f64>,
        latency: Option<f64>,
    ) -> Result<u32, JsValue> {
        let display = display.zip(wall).map(|(display, wall)| Refresh {
            display: time(display / 1000.),
            wall: time(wall / 1000.),
            latency: latency.unwrap_or_default(),
        });
        self.0
            .refresh(&mut clock.playback, time(now), ready, display, surface)?;
        Ok(self.0.take_dropped())
    }
}

/// Film timestamp and field decisions for a managed file seek.
#[wasm_bindgen]
pub struct FilmCadence(xvp_core::telecine::Cadence);

#[wasm_bindgen]
impl FilmCadence {
    /// Create a 2:3 decoder plan for a known input rate.
    #[wasm_bindgen(constructor)]
    pub fn new(fps: f64, origin: f64, target: f64) -> Result<Self, JsError> {
        xvp_core::telecine::Cadence::new(fps, origin, target)
            .map(Self)
            .ok_or_else(|| JsError::new("Expected a 30 or 30000/1001 fps file."))
    }
    /// Absolute reader start time in seconds.
    pub fn start(&self) -> f64 {
        self.0.start()
    }
    /// Decide how to process the current pair of fields.
    pub fn accept(&mut self, timestamp: f64) -> Result<String, JsError> {
        use xvp_core::telecine::FieldAction;
        Ok(match self
            .0
            .accept(timestamp)
            .ok_or_else(|| JsError::new("Unexpected 2:3 frame timestamp."))?
        {
            FieldAction::Skip => "skip",
            FieldAction::Picture => "picture",
            FieldAction::Retain => "retain",
            FieldAction::Weave => "weave",
        }
        .into())
    }
    /// Absolute film frame timestamp in microseconds.
    pub fn timestamp(&self) -> f64 {
        self.0.timestamp()
    }
    /// Confirm the stream ended with a complete group.
    pub fn complete(&self) -> bool {
        self.0.complete()
    }
}
