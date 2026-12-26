//! WASM bindings for playback, adaptive streams, media I/O and controls.
//! [`Transport`] uses seconds from the audio context. [`stream::StreamSession`] uses
//! milliseconds from the browser's monotonic clock and timer APIs.

pub mod breaks;
pub mod captions;
pub mod controls;
pub mod decode;
pub mod demux;
pub mod engine;
pub mod extract;
mod fragment;
pub mod media;
pub mod movie;
pub mod navigation;
pub mod output;
pub mod playlist;
pub mod quality;
pub mod source;
pub mod stream;
pub mod stream_audio;
pub mod sync;

use std::time::Duration;
use wasm_bindgen::prelude::*;
use xvp_core::playback::{Phase, Playback};
use xvp_core::recovery::Reopen;

fn time(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds)
        .unwrap_or_default()
        .min(Duration::from_secs(u32::MAX.into()))
}

// Submitting the first block at currentTime can miss a render quantum.
// The next scheduled block still starts on time and overlaps the first.
const SUBMISSION_LEAD: Duration = Duration::from_millis(10);

/// Owns the media timeline for a single source. Release it when closing the source.
#[wasm_bindgen]
pub struct Transport {
    playback: Playback,
    can_restart_reader: bool,
    reopen: Option<Reopen>,
}

#[wasm_bindgen]
impl Transport {
    /// Create a paused timeline with a duration in seconds.
    #[wasm_bindgen(constructor)]
    pub fn new(duration: Option<f64>) -> Transport {
        Self {
            playback: Playback::new(duration.map(time)),
            can_restart_reader: duration.is_some(),
            reopen: duration.map(|_| Reopen::default()),
        }
    }

    /// A managed file renders on a separate AudioContext thread. Reserve a
    /// short submission interval only for that output, keeping the general
    /// transport synchronous for same-clock hosts and offline consumers.
    pub fn web_audio_file(duration: f64, video: bool) -> Transport {
        let mut transport = if video {
            Self::new(Some(duration))
        } else {
            Self::audio_file(duration)
        };
        transport.playback = transport.playback.with_start_lead(SUBMISSION_LEAD);
        transport
    }

    /// A preloaded program prioritizes sample continuity. Budget for a
    /// delayed first submission without slowing interactive file playback.
    pub fn web_audio_sequence(duration: f64) -> Transport {
        let mut transport = Self::audio_file(duration);
        transport.playback = transport
            .playback
            .with_start_lead(Duration::from_millis(50));
        transport
    }

    /// A live station primes on audio alone.
    pub fn radio() -> Transport {
        Self {
            playback: Playback::radio(),
            ..Self::new(None)
        }
    }

    /// Prime and pace an audio file without waiting for a video track.
    pub fn audio_file(duration: f64) -> Transport {
        Self {
            playback: Playback::audio_file(time(duration)),
            can_restart_reader: true,
            reopen: Some(Reopen::default()),
        }
    }

    /// Both file readers share one restart. A seek or track change must not
    /// replenish it. Live sources use the independent connection budget.
    pub fn restart_reader(&mut self) -> bool {
        std::mem::take(&mut self.can_restart_reader)
    }

    /// A file reader lost its source after its own request retries. Returns
    /// the wait in milliseconds before opening new readers at the playhead.
    /// Nothing means the failure is permanent or the budget is spent. The
    /// decoder plan is unaffected. Live sources use the connection budget.
    pub fn reader_failed(&mut self, now_ms: f64, status: Option<u16>) -> Option<u32> {
        let now = Duration::from_millis(now_ms.max(0.0) as u64);
        let delay = self.reopen.as_mut()?.plan(now, status)?;
        Some(delay.as_millis() as u32)
    }

    /// Consume one planned replacement when the backoff timer fires.
    pub fn reopen_readers(&mut self, now_ms: f64) -> bool {
        let now = Duration::from_millis(now_ms.max(0.0) as u64);
        self.reopen
            .as_mut()
            .is_some_and(|budget| budget.started(now))
    }

    /// File-level restarts, excluding individual range requests.
    pub fn reader_retries(&self) -> u32 {
        self.reopen.as_ref().map_or(0, Reopen::attempts)
    }

    /// Read the playhead in media seconds at the given audio clock reading.
    pub fn position(&self, now: f64) -> f64 {
        self.playback.position(time(now)).as_secs_f64()
    }

    /// Absolute AudioContext time at the file or loop boundary.
    pub fn audio_stop(&self, now: f64) -> Option<f64> {
        self.playback.audio_stop(time(now))
    }

    /// Override the output latency for the current file.
    pub fn calibrate(&mut self, seconds: Option<f64>) -> bool {
        self.playback.calibrate(seconds)
    }

    /// Toggle intent. True asks the browser to reopen the readers at zero.
    pub fn toggle(&mut self, now: f64) -> bool {
        self.playback.toggle(time(now))
    }

    /// Whether the user wants playback to continue.
    pub fn requested(&self) -> bool {
        self.playback.requested()
    }

    /// Keep animating during startup or while playback is requested.
    pub fn needs_tick(&self) -> bool {
        self.playback.needs_tick()
    }

    /// State name for the browser controls.
    #[wasm_bindgen(
        unchecked_return_type = "'loading' | 'paused' | 'playing' | 'buffering' | 'ended' | 'error'"
    )]
    pub fn state(&self) -> String {
        match self.playback.phase() {
            Phase::Loading => "loading",
            Phase::Paused => "paused",
            Phase::Playing => "playing",
            Phase::Buffering => "buffering",
            Phase::Ended => "ended",
            Phase::Empty => "error",
        }
        .into()
    }

    /// Return whether the requested speed was applied.
    pub fn rate(&mut self, now: f64, rate: f64) -> bool {
        self.playback.set_rate(time(now), rate)
    }

    /// Refresh cadence observed on animation callbacks, in Hz.
    pub fn refresh_hz(&self) -> Option<f64> {
        self.playback.refresh_rate()
    }

    /// Pause at the target and return the epoch for newly decoded frames.
    pub fn seek(&mut self, target: f64) -> u32 {
        self.playback.seek(time(target))
    }
}

/// What the engine decides in a random session of its simulator, as one number.
#[cfg(feature = "lab")]
#[wasm_bindgen]
pub fn decisions(number: u32) -> String {
    format!("{:016x}", xvp_core::engine::decisions(number.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_reader_restart_survives_seeks_without_affecting_play_intent() {
        for mut clock in [Transport::new(Some(60.)), Transport::audio_file(60.)] {
            clock.toggle(0.);
            assert!(clock.restart_reader());
            clock.seek(12.);
            assert!(!clock.restart_reader());
            assert!(clock.requested());
        }
        assert!(!Transport::new(None).restart_reader());
    }

    #[test]
    fn cancelled_reader_deadlines_do_not_consume_the_file_budget() {
        let mut clock = Transport::new(Some(60.));
        for n in 1..=8 {
            assert_eq!(clock.reader_failed(f64::from(n * 100), None), Some(1000));
            clock.seek(f64::from(n));
        }
        assert!(!clock.requested());
        assert_eq!(clock.position(1.), 8.);
        assert_eq!(clock.reader_retries(), 0);
        assert!(clock.reopen_readers(1100.));
        assert!(!clock.reopen_readers(1100.));
        assert_eq!(clock.reader_retries(), 1);
    }

    #[test]
    fn a_lost_file_source_reopens_with_backoff_and_a_denial_is_final() {
        let mut clock = Transport::new(Some(60.));
        assert_eq!(clock.reader_failed(0., None), Some(1000));
        assert!(clock.reopen_readers(1000.));
        assert_eq!(clock.reader_failed(2000., Some(503)), Some(2000));
        assert!(clock.reopen_readers(4000.));
        assert_eq!(clock.reader_failed(5000., Some(404)), None);
        assert!(!clock.reopen_readers(6000.));
        // A broadcast reconnects through its session instead.
        assert_eq!(Transport::new(None).reader_failed(0., None), None);
    }
}
