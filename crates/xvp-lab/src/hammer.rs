//! Replay identical, deliberately out-of-order notifications through the
//! portable session and the native handle API. No device or wall time needed.
use crate::Result;
use serde::Serialize;
use std::{collections::VecDeque, time::Duration};
use xvp_core::stream::{Command, Session, State};

#[derive(Debug, Clone, Copy)]
enum Event {
    Ready,
    Play,
    Pause,
    Playing,
    Waiting,
    Ended,
    Lost(u16),
    Retry,
    Tick,
    Seek,
    Rejected,
}

// The host bindings have a fixed wire format. Keep this table independent
// of their implementation so the lab also catches accidental renumbering.
impl Event {
    fn native(self, live: bool) -> (u32, u16) {
        let code = match self {
            Self::Ready if live => 2,
            Self::Ready => 1,
            Self::Play => 3,
            Self::Pause => 4,
            Self::Playing => 5,
            Self::Waiting => 6,
            Self::Ended => 7,
            Self::Lost(status) => return (8, status),
            Self::Retry => 9,
            Self::Tick => 10,
            Self::Seek => 11,
            Self::Rejected => 15,
        };
        (code, 0)
    }

    fn apply(self, session: &mut Session, now: Duration, position: Duration) -> Command {
        match self {
            Self::Ready => return session.loaded(now),
            Self::Play if !session.requested() => return session.toggle(now),
            Self::Pause if session.requested() => return session.toggle(now),
            Self::Playing => {
                session.playing(now, position);
            }
            Self::Waiting => session.waiting(),
            Self::Ended => return session.ended(now),
            Self::Lost(status) => return session.interrupted(now, Some(status), position),
            Self::Retry => return session.retry(now),
            Self::Tick if session.stalled(now, position) => {
                return session.interrupted(now, None, position);
            }
            Self::Seek => {
                session.repositioned();
                session.relocate(position);
            }
            Self::Rejected => return session.rejected(now, position, None),
            Self::Play | Self::Pause | Self::Tick => {}
        }
        Command::None
    }
}

fn wire_state(state: State) -> u32 {
    match state {
        State::Loading => 0,
        State::Paused => 1,
        State::Buffering => 2,
        State::Playing => 3,
        State::Reconnecting => 4,
        State::Ended => 5,
        State::Error => 6,
    }
}

fn effect(command: Command) -> (u32, u32) {
    match command {
        Command::None => (0, 0),
        Command::Play => (1, 0),
        Command::Pause => (2, 0),
        Command::Disconnect => (3, 0),
        Command::Wait(delay) => (4, delay.as_millis() as u32),
        Command::Open => (5, 0),
        Command::Fail => (6, 0),
        Command::Exhausted => (7, 0),
    }
}

// Stable on 32- and 64-bit hosts. A single input word determines one event.
fn next(seed: &mut u64) -> u32 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    (*seed >> 32) as u32
}

struct Handle(u64);
impl Drop for Handle {
    fn drop(&mut self) {
        xvp_native::release(self.0);
    }
}

#[derive(Default, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    seed: u64,
    steps: u32,
    sessions: u32,
    live_sessions: u32,
    seeks: u32,
    waits: u32,
    reopens: u32,
    terminal_callbacks: u32,
    late_callbacks: u32,
}

pub fn run(seed: u64, steps: u32) -> Result<Summary> {
    if !(1..=10_000_000).contains(&steps) {
        return Err("Use 1 to 10000000 steps".into());
    }
    let mut random = seed;
    let mut counts = Summary {
        seed,
        steps,
        ..Default::default()
    };
    let mut step = 0;
    while step < steps {
        let live = next(&mut random) & 1 == 1;
        counts.sessions += 1;
        counts.live_sessions += u32::from(live);
        let handle = Handle(xvp_native::create());
        let mut session = Session::default();
        session.set_live(live);
        let mut now_ms = 0;
        let mut position_ms = 0;
        let mut starts = VecDeque::new();
        let mut trace = Vec::new();
        let mut waiting = false;
        for index in 0..64 {
            step += 1;
            let word = next(&mut random);
            // Include simultaneous callbacks, stalled clocks and the retry
            // budget's exact ten-minute boundary.
            now_ms += [0, 1, 16, 500, 1000, 4999, 5000, 600_000][(word >> 8 & 7) as usize];
            let event = match index {
                0 => Event::Ready,
                1 => Event::Play,
                2 => Event::Playing,
                _ => match word % 32 {
                    0..=3 => Event::Ready,
                    4..=6 => Event::Play,
                    7..=9 => Event::Pause,
                    10..=14 => Event::Playing,
                    15..=16 => Event::Waiting,
                    17 => Event::Ended,
                    18..=19 => Event::Lost(503),
                    20 => Event::Lost(403),
                    21..=24 => Event::Retry,
                    25..=27 => Event::Tick,
                    28..=30 => Event::Seek,
                    _ => Event::Rejected,
                },
            };
            if matches!(event, Event::Seek) {
                counts.seeks += 1;
                position_ms = u64::from(word >> 12);
            } else if session.state() == State::Playing && word & 0x800 != 0 {
                position_ms += 500;
            }
            trace.push((event, now_ms, position_ms));
            let (code, status) = event.native(live);
            let result = xvp_native::step(handle.0, code, now_ms, position_ms, status);
            let before = session.state();
            let requested = session.requested();
            let command = event.apply(
                &mut session,
                Duration::from_millis(now_ms),
                Duration::from_millis(position_ms),
            );
            let expected = session.resume().map_or(0, |t| t.as_millis() as u64);
            let fail = |reason: &str| -> Box<dyn std::error::Error> {
                format!(
                    "{reason}. Replay with xvp-lab hammer {seed} {step}.\n\
                     Live={live}, (event, time ms, position ms) {trace:?}\n\
                     Core {:?} {command:?}, native state={} action={} intent={} attempts={}",
                    session.state(),
                    result.state,
                    result.action,
                    result.requested,
                    result.attempts
                )
                .into()
            };
            if result.state != wire_state(session.state())
                || (result.action, result.delay_ms) != effect(command)
                || result.requested != u32::from(session.requested())
                || result.live != u32::from(live)
                || result.attempts != session.attempts()
                || result.timeout_ms != session.open_timeout().as_millis() as u32
                || xvp_native::resume(handle.0) != expected
            {
                return Err(fail("Native transition diverged"));
            }
            // Independent checks catch defects shared by both entry points.
            if before == State::Error {
                counts.terminal_callbacks += 1;
                if session.state() != State::Error || session.requested() || session.ready() {
                    return Err(fail("A terminal source restarted"));
                }
            }
            if waiting
                && matches!(event, Event::Ready | Event::Playing | Event::Ended)
                && (session.state() != before || command != Command::None)
            {
                return Err(fail("A retired connection changed the session"));
            }
            if !requested && !matches!(event, Event::Play) && session.requested() {
                return Err(fail("An observation requested playback"));
            }
            match command {
                Command::Wait(_) => {
                    counts.waits += 1;
                    waiting = true;
                }
                Command::Disconnect => waiting = true,
                Command::Fail | Command::Exhausted => waiting = false,
                Command::Open => {
                    counts.reopens += 1;
                    // A minute of playback gives the budget back, and what the viewer
                    // asks for is free.
                    starts.retain(|start| now_ms - *start < 60_000);
                    if !matches!(event, Event::Play) {
                        starts.push_back(now_ms);
                    }
                    if !waiting || !session.requested() || starts.len() > 5 {
                        return Err(fail("Invalid replacement connection"));
                    }
                    waiting = false;
                }
                _ => {}
            }
            if step == steps || (before == State::Error && word & 0x1000 != 0) {
                break;
            }
        }
        let expired = handle.0;
        drop(handle);
        let late = xvp_native::step(expired, 5, now_ms, position_ms, 0);
        if (late.state, late.action, late.requested) != (6, 6, 0)
            || xvp_native::resume(expired) != 0
        {
            return Err("A released handle accepted a callback".into());
        }
        counts.late_callbacks += 1;
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeatable_across_seeks_outages_terminal_events_and_handle_replacement() {
        let summary = run(42, 10000).unwrap();
        assert_eq!(summary, run(42, 10000).unwrap());
        assert!(summary.live_sessions > 0 && summary.live_sessions < summary.sessions);
        assert!(summary.reopens > 0 && summary.seeks > 0 && summary.terminal_callbacks > 0);
        assert_eq!(summary.sessions, summary.late_callbacks);
    }

    #[test]
    fn a_replay_can_end_on_the_first_event() {
        assert_eq!(run(0, 1).unwrap().sessions, 1);
        assert!(run(0, 0).is_err());
        assert!(run(u64::MAX, 10_000_001).is_err());
    }
}
