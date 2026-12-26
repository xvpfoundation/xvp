//! The engine's own decisions for the simulations of How video playback works.
//! `reader.js` holds this file as WebAssembly, in base64. To renew it after a change in
//! `xvp-core`, build it as the only file of a `cdylib` crate that depends on `xvp-core`, for
//! `wasm32-unknown-unknown` with `opt-level = "z"`, `lto`, `panic = "abort"` and `strip`.

use std::time::Duration;
use xvp_core::media::Candidates;
use xvp_core::stream::{Command, Session, State};
use xvp_core::{FrameAction, Timeline};

const NEVER: Duration = Duration::from_secs(1 << 20);

fn ms(value: i32) -> Duration {
    Duration::from_millis(value.max(0) as u64)
}

/// 0 for the browser, 1 for XVP's own decoder, 2 for FFmpeg and 3 for none.
#[unsafe(no_mangle)]
pub extern "C" fn select_decoder(platform: i32, own: i32, software: i32) -> i32 {
    Candidates {
        platform: platform != 0,
        own: own != 0,
        software: software != 0,
    }
    .selected() as i32
}

/// 0 to wait, 1 to show the frame and 2 to skip it. Times are in milliseconds, and `next`
/// is negative for the last frame of the queue. An `old` frame is from before a seek.
#[unsafe(no_mangle)]
pub extern "C" fn decide(clock: i32, frame: i32, next: i32, old: i32) -> i32 {
    let mut timeline = Timeline::new(NEVER);
    let before = timeline.seek(Duration::ZERO);
    let epoch = timeline.seek(ms(clock));
    let next = (next >= 0).then(|| ms(next));
    let from = if old != 0 { before } else { epoch };
    match timeline.frame(from, Duration::ZERO, Duration::ZERO, ms(frame), next) {
        FrameAction::Hold => 0,
        FrameAction::Present => 1,
        FrameAction::Discard => 2,
    }
}

/// What follows when the signal is lost at 25 seconds and returns three seconds later.
/// 0 to stay paused, 1 to join the broadcast and 2 to resume the recording. The viewer may
/// `pause` meanwhile and play again after it.
#[unsafe(no_mangle)]
pub extern "C" fn recover(live: i32, pause: i32, resume: i32) -> i32 {
    let (lost, back) = (Duration::from_secs(25), Duration::from_secs(28));
    let mut session = Session::default();
    session.loaded_as(Duration::ZERO, live != 0);
    session.toggle(Duration::ZERO);
    session.playing(Duration::ZERO, Duration::ZERO);
    session.interrupted(lost, None, lost);
    if pause != 0 {
        session.toggle(lost);
    }
    let mut opened = session.retry(back) == Command::Open;
    if pause != 0 && resume != 0 {
        opened |= session.toggle(back) == Command::Open;
    }
    if !opened || session.state() == State::Paused {
        0
    } else if session.resume() == Some(lost) {
        2
    } else {
        1
    }
}
