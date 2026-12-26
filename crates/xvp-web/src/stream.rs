//! Translate browser events and millisecond timer readings into portable
//! stream commands. Only the host opens sockets, timers and media elements.

use crate::time;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use xvp_core::{
    history::History,
    stream::{Command, Session, State},
    time::Time,
};

fn instant(milliseconds: f64) -> Duration {
    time(milliseconds / 1000.0)
}

/// Delay in milliseconds before another attempt at the same media resource.
#[wasm_bindgen]
pub fn request_delay(status: Option<u16>, retries: u32) -> Option<u32> {
    xvp_core::recovery::request_delay(status, retries).map(|d| d.as_millis() as u32)
}

/// Beginning of the replayable portion of one local live buffer.
#[wasm_bindgen]
pub fn replay_start(seconds: Option<u32>, position: f64, start: f64, end: f64) -> Option<f64> {
    let [position, start, end] = [position, start, end].map(Time::from_seconds);
    let start = History::new(seconds)?.start(position?, start?, end?)?;
    Some(start.as_seconds())
}

/// The next operation for the browser adapter.
#[wasm_bindgen]
pub enum StreamAction {
    /// Update the controls only.
    None,
    /// Resume the active renderer.
    Play,
    /// Pause and retain the current connection.
    Pause,
    /// Cancel pending work and close the connection.
    Disconnect,
    /// Start a replacement connection.
    Open,
    /// Set a timer using the last backoff value.
    Wait,
    /// Report the original error.
    Fail,
    /// Report that the retry budget ran out.
    Exhausted,
}

/// Milliseconds a file may take to open or to show a picture after a seek.
#[wasm_bindgen]
pub fn load_deadline_ms() -> u32 {
    xvp_core::recovery::LOAD_DEADLINE.as_millis() as u32
}

/// Lifecycle and retry budget for one streaming source.
#[wasm_bindgen]
#[derive(Default)]
pub struct StreamSession {
    session: Session,
    delay_ms: u32,
    catch_up: xvp_core::live_rate::LiveRate,
}

impl StreamSession {
    fn action(&mut self, command: Command) -> StreamAction {
        match command {
            Command::None => StreamAction::None,
            Command::Play => StreamAction::Play,
            Command::Pause => StreamAction::Pause,
            Command::Disconnect => StreamAction::Disconnect,
            Command::Open => StreamAction::Open,
            Command::Fail => StreamAction::Fail,
            Command::Exhausted => StreamAction::Exhausted,
            Command::Wait(delay) => {
                self.delay_ms = delay.as_millis() as u32;
                StreamAction::Wait
            }
        }
    }
}

#[wasm_bindgen]
impl StreamSession {
    /// Start with a new retry budget.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// The current status for the player controls.
    #[wasm_bindgen(
        unchecked_return_type = "'loading' | 'paused' | 'playing' | 'buffering' | 'ended' | 'reconnecting' | 'error'"
    )]
    pub fn state(&self) -> String {
        match self.session.state() {
            State::Loading => "loading",
            State::Paused => "paused",
            State::Buffering => "buffering",
            State::Playing => "playing",
            State::Reconnecting => "reconnecting",
            State::Ended => "ended",
            State::Error => "error",
        }
        .into()
    }

    /// Accept changes in manifest type.
    pub fn set_live(&mut self, live: bool) {
        self.session.set_live(live)
    }

    /// Optional live following. Media times are seconds. The observation
    /// clock uses milliseconds and is independent of the playback rate.
    pub fn live_rate(&mut self, now_ms: f64, target: f64, behind: f64, buffered: f64) -> f64 {
        self.catch_up
            .sample(instant(now_ms), time(target), time(behind), time(buffered))
    }

    /// Whether a live edge is available.
    pub fn live(&self) -> bool {
        self.session.live()
    }

    /// Whether the controls may issue commands.
    pub fn ready(&self) -> bool {
        self.session.ready()
    }

    /// Whether the user wants playback.
    pub fn requested(&self) -> bool {
        self.session.requested()
    }

    /// Number of network restarts so far.
    pub fn attempts(&self) -> u32 {
        self.session.attempts()
    }

    /// Deadline in milliseconds for the next open.
    pub fn timeout_ms(&self) -> u32 {
        self.session.open_timeout().as_millis() as u32
    }

    /// Timer duration for the most recent wait command.
    pub fn delay_ms(&self) -> u32 {
        self.delay_ms
    }

    /// A picture is available from the active connection.
    pub fn loaded(&mut self, now_ms: f64) -> StreamAction {
        let command = self.session.loaded(instant(now_ms));
        self.action(command)
    }

    /// Switch the current connection to software decoding.
    pub fn fallback(&mut self) {
        self.session.fallback()
    }

    /// Apply a play or pause request.
    pub fn toggle(&mut self, now_ms: f64) -> StreamAction {
        let command = self.session.toggle(instant(now_ms));
        self.action(command)
    }

    /// Record the start of playback. A true result starts stall monitoring.
    pub fn playing(&mut self, now_ms: f64, position: f64) -> bool {
        self.session.playing(instant(now_ms), time(position))
    }

    /// The renderer is waiting for data.
    pub fn waiting(&mut self) {
        self.session.waiting()
    }

    /// Observe the playhead in media seconds on the independent timer clock.
    pub fn stalled(&mut self, now_ms: f64, position: f64) -> bool {
        self.session.stalled(instant(now_ms), time(position))
    }

    /// A finite stream can be scrubbed away from its final frame.
    pub fn repositioned(&mut self) {
        self.session.repositioned();
    }

    /// Handle a clean end of presentation.
    pub fn ended(&mut self, now_ms: f64) -> StreamAction {
        let command = self.session.ended(instant(now_ms));
        self.action(command)
    }

    /// Handle a failure, preserving HTTP status when the host can supply it.
    /// `position` is the playhead in seconds, where an on-demand stream resumes.
    pub fn interrupted(&mut self, now_ms: f64, status: Option<u16>, position: f64) -> StreamAction {
        let command = self
            .session
            .interrupted(instant(now_ms), status, crate::time(position));
        self.action(command)
    }

    /// Index into a bounded host-provided list of equivalent streams.
    pub fn endpoint(&self) -> u8 {
        self.session.endpoint()
    }

    /// Share the stream retry budget between authorized alternate URLs. A source is
    /// `silent` if a deadline of the host ran out.
    pub fn interrupted_with_backup(
        &mut self,
        now_ms: f64,
        status: Option<u16>,
        position: f64,
        silent: bool,
        backups: u8,
    ) -> StreamAction {
        let command = self.session.interrupted_with_backup(
            instant(now_ms),
            status,
            crate::time(position),
            silent,
            backups,
        );
        self.action(command)
    }

    /// The decoder rejected the media at this position of a film with this end.
    pub fn rejected(&mut self, now_ms: f64, position: f64, end: Option<f64>) -> StreamAction {
        let (position, end) = (crate::time(position), end.map(crate::time));
        let command = self.session.rejected(instant(now_ms), position, end);
        self.action(command)
    }

    /// The browser refused a segment and closed the output.
    pub fn refused(&mut self, position: f64) -> StreamAction {
        let command = self.session.refused(crate::time(position));
        self.action(command)
    }

    /// Seconds where a replacement on-demand connection must start.
    pub fn resume(&self) -> Option<f64> {
        self.session.resume().map(|position| position.as_secs_f64())
    }

    /// A seek while disconnected moves the point where playback resumes.
    pub fn relocate(&mut self, position: f64) {
        self.session.relocate(crate::time(position));
    }

    /// A paused viewer goes to a position after the connection was given up. That is a
    /// reason to open the source again.
    pub fn revisit(&mut self, position: f64) -> StreamAction {
        let command = self.session.revisit(crate::time(position));
        self.action(command)
    }

    /// Recheck the budget and user intent when the retry timer fires.
    pub fn retry(&mut self, now_ms: f64) -> StreamAction {
        let command = self.session.retry(instant(now_ms));
        self.action(command)
    }
}

/// Boundary parser for a single ICY radio connection.
#[wasm_bindgen]
pub struct RadioBlocks(xvp_core::icy::Reader);

#[wasm_bindgen]
impl RadioBlocks {
    /// Validate the icy-metaint response header in bytes.
    #[wasm_bindgen(constructor)]
    pub fn new(interval: usize) -> Result<RadioBlocks, JsError> {
        xvp_core::icy::Reader::new(interval)
            .map(Self)
            .ok_or_else(|| JsError::new("Invalid ICY interval."))
    }
    /// Number of leading bytes that can go to the audio buffer.
    pub fn audio(&mut self, available: usize) -> usize {
        self.0.audio(available)
    }
    /// Maximum metadata prefix to copy out of the network stream.
    pub fn needed(&self) -> usize {
        self.0.needed()
    }
    /// Append the next metadata prefix and return a completed title once.
    pub fn accept(&mut self, part: &[u8]) -> Result<Option<String>, JsError> {
        if !self.0.accept(part) {
            return Err(JsError::new("Invalid ICY block."));
        }
        Ok(self.0.take_title())
    }
}

/// Sample-counted MP3 framing for a single live connection.
#[wasm_bindgen]
#[derive(Default)]
pub struct RadioFrames(xvp_core::icy::Frames);

#[wasm_bindgen]
impl RadioFrames {
    /// Start unlocked at position zero.
    #[wasm_bindgen(constructor)]
    pub fn new() -> RadioFrames {
        Self::default()
    }
    /// Positive frame size, negative leading noise, zero for more data.
    pub fn scan(&mut self, data: &[u8]) -> Result<i32, JsError> {
        use xvp_core::icy::Scan;
        match self.0.scan(data) {
            Scan::Frame(n) => Ok(n as i32),
            Scan::Skip(n) => Ok(-(n as i32)),
            Scan::More => Ok(0),
            Scan::Invalid => Err(JsError::new("Invalid MPEG-1 Layer III station.")),
        }
    }
    /// Current media time in seconds.
    pub fn position(&self) -> f64 {
        self.0.position()
    }
    /// Number of channels.
    pub fn channels(&self) -> u8 {
        self.0.channels()
    }
    /// Samples per second.
    pub fn rate(&self) -> u32 {
        self.0.rate()
    }
}
