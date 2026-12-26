//! The player that Apple platforms and Android share: what to load, what to hand to the
//! decoders and when, without a call to any platform.
//!
//! Hosts supply monotonic time and execute the returned effect after each transition.
//! A new source gets a fresh handle. Releasing it invalidates every late callback.

mod latest;
pub mod playback;
pub mod render;
pub use latest::Latest;

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;
use xvp_core::controls::SeekTarget;
use xvp_core::live_rate::LiveRate;
use xvp_core::quality::{Event, Quality};
use xvp_core::recovery::{Health, Progress};
use xvp_core::stream::{Command, Session, State};
use xvp_core::sync::{Correction, Follower, Sample};

/// A full queue with a frozen renderer needs a new output, not a network
/// reconnect. Give the replacement one chance until playback is stable.
#[derive(Default)]
struct Playback {
    backups: u8,
    session: Session,
    quality: Option<Box<Quality>>,
    follower: Follower,
    live_rate: LiveRate,
    output: Option<Progress>,
    replaced: bool,
}

struct Registry {
    next: u64,
    sessions: BTreeMap<u64, Playback>,
}

// The lock covers a single state transition. No foreign calls, media data
// or asynchronous work ever enter this critical section.
static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    next: 1,
    sessions: BTreeMap::new(),
});

/// Snapshot and next action returned by one transition. Keep the field
/// order and widths synchronized with the public Apple bridge header.
#[repr(C)]
pub struct Transition {
    /// Transport state code.
    pub state: u32,
    /// Host operation code, including renderer replacement.
    pub action: u32,
    /// Backoff before the next permitted live attempt.
    pub delay_ms: u32,
    /// Deadline for opening this connection.
    pub timeout_ms: u32,
    /// Number of replacement connections started.
    pub attempts: u32,
    /// One while the user wants playback.
    pub requested: u32,
    /// One for live media.
    pub live: u32,
}

impl Transition {
    fn snapshot(session: &Session, command: Command) -> Self {
        let state = match session.state() {
            State::Loading => 0,
            State::Paused => 1,
            State::Buffering => 2,
            State::Playing => 3,
            State::Reconnecting => 4,
            State::Ended => 5,
            State::Error => 6,
        };
        let (action, delay_ms) = match command {
            Command::None => (0, 0),
            Command::Play => (1, 0),
            Command::Pause => (2, 0),
            Command::Disconnect => (3, 0),
            Command::Wait(delay) => (4, delay.as_millis() as u32),
            Command::Open => (5, 0),
            Command::Fail => (6, 0),
            Command::Exhausted => (7, 0),
        };
        Self {
            state,
            action,
            delay_ms,
            timeout_ms: session.open_timeout().as_millis() as u32,
            attempts: session.attempts(),
            requested: session.requested().into(),
            live: session.live().into(),
        }
    }

    fn invalid() -> Self {
        Self {
            state: 6,
            action: 6,
            ..Self::snapshot(&Session::default(), Command::Fail)
        }
    }
}

/// Run code that C, Swift or the Java runtime called into. `None` reports a
/// panic that was stopped here.
///
/// A panic that unwinds out of an `extern` function aborts the process, which
/// would take the host app down with one player. Every exported function and
/// every callback handed to a C library runs its body through this function
/// and returns a failure value instead.
///
/// State the body was changing may be left half-updated. Each registry sits
/// behind a mutex that later callers recover, and every later call checks the
/// handle it was given, so the affected player reports an error and the others
/// carry on.
pub fn contain<T>(body: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)).ok()
}

/// Resolve user navigation without touching the decoder or session registry.
pub fn target(kind: u32, value: f64, position: f64, start: f64, end: f64) -> f64 {
    let target = match kind {
        0 => SeekTarget::Time(value),
        1 => SeekTarget::Offset {
            from: position,
            seconds: value,
        },
        2 => SeekTarget::Fraction(value),
        _ => return f64::NAN,
    };
    contain(|| target.resolve(start, end))
        .flatten()
        .unwrap_or(f64::NAN)
}

/// Allocate one opaque session ID. Zero signals exhaustion.
pub fn create() -> u64 {
    create_with_backups(0)
}

/// Reserve up to two host-approved alternatives on the same retry budget.
pub fn create_with_backups(backups: u8) -> u64 {
    if backups > 2 {
        return 0;
    }
    contain(|| {
        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        let id = registry.next;
        let Some(next) = id.checked_add(1) else {
            return 0;
        };
        registry.next = next;
        registry.sessions.insert(
            id,
            Playback {
                backups,
                ..Default::default()
            },
        );
        id
    })
    .unwrap_or(0)
}

/// Release a session. Releasing an expired ID has no effect.
pub fn release(id: u64) {
    contain(|| {
        REGISTRY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .remove(&id);
    });
}

/// Record only fixed events and elapsed time. The transport handle owns
/// the trace across decoder and connection replacement. Hosts without
/// reporting pay no per-session allocation for this feature.
pub fn observe(id: u64, elapsed: Duration, event: Event) {
    contain(|| {
        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(playback) = registry.sessions.get_mut(&id) {
            playback
                .quality
                .get_or_insert_with(Box::default)
                .record(elapsed, event);
        }
    });
}

/// Copy a bounded snapshot so the host can serialize outside the registry lock.
pub fn quality(id: u64) -> Option<Quality> {
    contain(|| {
        let registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        registry.sessions.get(&id)?.quality.as_deref().cloned()
    })
    .flatten()
}

/// Sample a live edge in milliseconds. A missing player or zero buffer
/// requests normal speed. The caller retains ownership of user rate changes.
pub fn live_rate(id: u64, now: u64, target: u64, behind: u64, buffered: u64) -> f64 {
    contain(|| {
        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        let playback = registry.sessions.get_mut(&id)?;
        Some(playback.live_rate.sample(
            Duration::from_millis(now),
            Duration::from_millis(target),
            Duration::from_millis(behind),
            Duration::from_millis(buffered),
        ))
    })
    .flatten()
    .unwrap_or(1.0)
}

/// Start a new leader epoch on an existing source.
pub fn reset_follower(id: u64) {
    contain(|| {
        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(playback) = registry.sessions.get_mut(&id) {
            playback.follower = Follower::default();
        }
    });
}

/// Validate a host-authenticated sample against a finite local timeline.
/// An expired source cannot consume a sequence number on a new one.
pub fn synchronize(
    id: u64,
    sample: Sample,
    age: f64,
    duration: f64,
    position: f64,
    now: f64,
) -> Option<Correction> {
    contain(|| {
        let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        registry
            .sessions
            .get_mut(&id)?
            .follower
            .accept(sample, age, duration, position, now)
    })
    .flatten()
}

/// Milliseconds into a finite presentation where the connection opened by
/// the last `Open` action must start. Zero for a live or expired session, and
/// once output has advanced again.
pub fn resume(id: u64) -> u64 {
    contain(|| {
        let registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        let position = registry.sessions.get(&id).and_then(|p| p.session.resume());
        position.map_or(0, |position| position.as_millis() as u64)
    })
    .unwrap_or(0)
}

/// Host source index. Pending timers do not change the active endpoint.
pub fn endpoint(id: u64) -> u8 {
    contain(|| {
        let registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        registry
            .sessions
            .get(&id)
            .map_or(0, |p| p.session.endpoint())
    })
    .unwrap_or(0)
}

/// Whether a request that got this HTTP status can never succeed.
pub fn permanent(status: u16) -> bool {
    contain(|| xvp_core::recovery::permanent(Some(status))).unwrap_or(false)
}

/// Process a host event. Both clock arguments are in milliseconds.
/// A host reports explicit play intent (3) separately from output progress
/// (5), even when the intent originated in native controls outside the SDK.
///
/// Event 8 reports a lost source, with its HTTP status if there was one.
/// Event 15 reports media the decoder rejected. Event 16 reports that a live
/// broadcast acquired a finite duration. The seek event 11 carries the target
/// as its position.
///
/// Event 17 follows 2 for a live source without a window, which joins again at now
/// after a longer pause. Event 18 reports that the device has no network, and 19 that
/// it has one again. An action to open can come while a source is connected.
///
/// A session whose transition panicked is removed. The host sees a failed
/// session and every later event for it reports the same.
pub fn step(id: u64, event: u32, now_ms: u64, position_ms: u64, status: u16) -> Transition {
    contain(|| advance(id, event, now_ms, position_ms, status)).unwrap_or_else(|| {
        release(id);
        Transition::invalid()
    })
}

fn advance(id: u64, event: u32, now_ms: u64, position_ms: u64, status: u16) -> Transition {
    let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(playback) = registry.sessions.get_mut(&id) else {
        return Transition::invalid();
    };
    let now = Duration::from_millis(now_ms);
    let position = Duration::from_millis(position_ms);
    let session = &mut playback.session;
    // Pause, seek, underflow and connection changes break the observation window.
    if !matches!(event, 0 | 5 | 12 | 16..=19) {
        playback.output = None;
    }
    let action = match event {
        0 => Command::None,
        1 | 2 => session.loaded_as(now, event == 2),
        3 if !session.requested() => session.toggle(now),
        4 if session.requested() => session.toggle(now),
        3 | 4 => Command::None,
        5 => {
            session.playing(now, position);
            Command::None
        }
        6 => {
            session.waiting();
            Command::None
        }
        7 => session.ended(now),
        8 if playback.backups > 0 => session.interrupted_with_backup(
            now,
            (status != 0).then_some(status),
            position,
            false,
            playback.backups,
        ),
        8 => session.interrupted(now, (status != 0).then_some(status), position),
        9 => session.retry(now),
        10 if session.stalled(now, position) => {
            if playback.backups > 0 {
                session.interrupted_with_backup(now, None, position, true, playback.backups)
            } else {
                session.interrupted(now, None, position)
            }
        }
        10 => Command::None,
        11 => {
            session.repositioned();
            session.relocate(position);
            Command::None
        }
        12 | 13 if session.ready() && (event == 13 || session.requested()) => {
            if event == 12 {
                // Keep the live backoff informed of healthy playback. With
                // samples queued, only the output monitor may initiate recovery.
                session.stalled(now, position);
                let progress = playback
                    .output
                    .get_or_insert_with(|| Progress::new(now, position));
                match progress.observe(now, position) {
                    Health::Healthy => {
                        playback.replaced = false;
                        return Transition::snapshot(session, Command::None);
                    }
                    Health::Pending => return Transition::snapshot(session, Command::None),
                    Health::Stalled => {}
                }
            }
            playback.output = None;
            if !playback.replaced {
                playback.replaced = true;
                session.waiting();
                let mut reset = Transition::snapshot(session, Command::None);
                reset.action = 8; // XVPActionResetOutput
                return reset;
            }
            session.interrupted(now, None, position)
        }
        12 | 13 => Command::None,
        14 => {
            session.fallback();
            Command::None
        }
        15 => session.rejected(now, position, None),
        16 => {
            session.finish_broadcast();
            Command::None
        }
        17 => {
            session.joined_broadcast(now);
            Command::None
        }
        18 | 19 => session.network(now, event == 18),
        _ => return Transition::invalid(),
    };
    Transition::snapshot(session, action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternatives_are_scoped_to_one_session_and_share_the_budget() {
        assert_eq!(create_with_backups(3), 0);
        let id = create_with_backups(2);
        let other = create();
        assert_eq!(step(other, 8, 0, 0, 503).action, 6);
        for i in 0..2 {
            let at = u64::from(i) * 3000;
            let wait = step(id, 8, at, 0, 503);
            assert_eq!(wait.action, 4);
            assert_eq!(wait.delay_ms, 1000 << i);
            assert_eq!(endpoint(id), i);
            let retry = step(id, 9, at + u64::from(wait.delay_ms), 0, 0);
            assert_eq!(retry.action, 5);
            assert_eq!(retry.attempts, u32::from(i) + 1);
            assert_eq!(endpoint(id), i + 1);
            assert_eq!(endpoint(other), 0);
        }
        assert_eq!(step(id, 8, 7000, 0, 503).action, 6);
        release(id);
        release(other);
        assert_eq!(endpoint(id), 0);
        for code in [0, 401, 403, 404, 429] {
            let id = create_with_backups(1);
            assert_eq!(step(id, 8, 1, 0, code).action, 6);
            assert_eq!(endpoint(id), 0);
            release(id);
        }
    }

    #[test]
    fn live_delay_cannot_cross_sessions_or_a_buffer_gap() {
        let id = create();
        let other = create();
        let sample = |id, time| live_rate(id, time, 3000, 5500, 4000);
        assert_eq!(sample(id, 0), 1.0);
        assert_eq!(sample(id, 1000), 1.05);
        assert_eq!(sample(other, 1000), 1.0);
        assert_eq!(live_rate(id, 1100, 3000, 5500, 0), 1.0);
        assert_eq!(sample(id, 1200), 1.0);
        release(other);
        assert_eq!(sample(other, 3000), 1.0);
        release(id);
    }

    #[test]
    fn quality_survives_reconnection_and_expires_with_its_source() {
        let id = playing();
        let other = create();
        assert!(quality(id).is_none());
        let mark = |ms, event| observe(id, Duration::from_millis(ms), event);
        mark(0, Event::Open);
        mark(2, Event::Playing);
        let prior = quality(id).unwrap();
        step(id, 8, 3, 10, 0);
        mark(3, Event::Reconnecting);
        step(id, 9, 1000, 0, 0);
        mark(1000, Event::Buffering);
        mark(1200, Event::Playing);
        let latest = quality(id).unwrap();
        assert_eq!(prior.stalls(), 0);
        assert_eq!(latest.stalls(), 1);
        assert_eq!(
            latest.stalled(Duration::from_secs(2)),
            Duration::from_millis(1197)
        );
        release(id);
        mark(1300, Event::Error);
        assert!(quality(id).is_none());
        assert!(quality(other).is_none());
        release(other);
    }

    #[test]
    fn synchronization_is_scoped_to_the_session_and_leader() {
        let id = create();
        let other = create();
        let receive = |id| {
            synchronize(
                id,
                Sample {
                    sequence: 1,
                    duration: 10.,
                    position: 2.,
                    rate: 1.,
                    playing: true,
                },
                0.25,
                10.,
                0.,
                1.,
            )
        };
        assert_eq!(receive(id).unwrap().target, Some(2.25));
        assert!(receive(id).is_none());
        assert!(receive(other).is_some());
        reset_follower(id);
        assert!(receive(id).is_some());
        release(id);
        reset_follower(id);
        assert!(receive(id).is_none());
        assert!(receive(other).is_none());
        release(other);
    }

    /// Open a finite source and start playback.
    fn playing() -> u64 {
        let id = create();
        step(id, 1, 0, 0, 0);
        step(id, 3, 0, 0, 0);
        assert_eq!(step(id, 5, 0, 0, 0).state, 3);
        id
    }

    #[test]
    fn event_playlist_becoming_finite_preserves_intent_and_ends_without_retry() {
        for requested in [false, true] {
            let id = create();
            step(id, 2, 0, 0, 0);
            if requested {
                step(id, 3, 0, 0, 0);
                step(id, 5, 1, 0, 0);
            }
            let before = step(id, 0, 2, 0, 0);
            assert_eq!(before.live, 1);
            let finite = step(id, 16, 3, 0, 0);
            assert_eq!(
                (finite.state, finite.requested),
                (before.state, before.requested)
            );
            assert_eq!((finite.action, finite.live), (0, 0));
            let end = step(id, 7, 4, 0, 0);
            assert_eq!((end.state, end.attempts, end.action), (5, 0, 0));
            release(id);
        }
    }

    #[test]
    fn a_broadcast_finalized_during_buffering_resumes_at_the_finite_position() {
        let id = create();
        step(id, 2, 0, 0, 0);
        step(id, 3, 0, 0, 0);
        step(id, 5, 1, 0, 0);
        let waiting = step(id, 6, 2, 8_000, 0);
        let finite = step(id, 16, 3, 8_000, 0);
        assert_eq!(
            (finite.live, finite.state, finite.requested),
            (0, waiting.state, 1)
        );
        let lost = step(id, 8, 4, 8_000, 503);
        assert_eq!((lost.action, resume(id)), (4, 8_000));
        release(id);
    }

    #[test]
    fn a_retired_broadcast_cannot_end_the_live_session() {
        let id = create();
        step(id, 2, 0, 0, 0);
        step(id, 3, 0, 0, 0);
        step(id, 5, 1, 0, 0);
        let wait = step(id, 8, 2, 0, 503);
        let stale = step(id, 16, 3, 0, 0);
        assert_eq!((stale.state, stale.live), (wait.state, 1));
        step(id, 4, 4, 0, 0);
        assert_eq!(step(id, 16, 5, 0, 0).live, 1);
        release(id);
    }

    #[test]
    fn a_broadcast_outlasts_the_network_and_a_long_pause() {
        let id = create();
        let step = |event, at| step(id, event, at, 0, 0);
        for event in [2, 17, 3, 5] {
            step(event, 0);
        }
        // A minute without a network. Every attempt fails.
        step(18, 1_000);
        for n in 0..10 {
            let lost = step(8, 2_000 + n * 15_000);
            assert_eq!((lost.state, lost.action, lost.delay_ms), (4, 4, 15_000));
            assert_eq!(step(9, 17_000 + n * 15_000).action, 5);
        }
        step(8, 160_000);
        assert_eq!(step(19, 161_000).action, 5);
        assert_eq!(step(9, 175_000).action, 0);
        assert_eq!(step(2, 176_000).action, 1);
        step(17, 176_000);
        // A pause of a second and one of a minute.
        assert_eq!(step(4, 180_000).action, 2);
        assert_eq!(step(3, 181_000).action, 1);
        assert_eq!(step(4, 190_000).action, 2);
        assert_eq!(step(3, 250_000).action, 5);
        release(id);
    }

    #[test]
    fn retired_reader_cannot_change_a_finite_source_to_live() {
        let id = playing();
        step(id, 8, 1_000, 95_000, 503);
        let stale = step(id, 2, 1_100, 0, 0);
        assert_eq!((stale.state, stale.action, stale.live), (4, 0, 0));
        assert_eq!(resume(id), 95_000);
        release(id);
    }

    #[test]
    fn late_playing_neither_undoes_pause_nor_charges_a_retry() {
        let id = playing();
        assert_eq!(step(id, 4, 0, 0, 0).action, 2);
        for event in [5, 8, 5, 9] {
            let change = step(id, event, 1000, 100, 0);
            assert_eq!((change.state, change.requested, change.attempts), (1, 0, 0));
        }
        let play = step(id, 3, 2000, 100, 0);
        assert_eq!((play.action, play.attempts), (5, 1));
        release(id);
    }

    #[test]
    fn a_panic_stops_at_the_boundary_and_the_registry_keeps_working() {
        let other = playing();
        assert_eq!(contain(|| 7), Some(7));
        // Panic while holding the registry lock, as a failed transition would.
        let stopped = contain(|| {
            let _registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
            panic!("contained by the test");
        });
        assert_eq!(stopped, None::<()>);
        assert!(REGISTRY.is_poisoned());
        // Sessions that were not involved carry on, and new ones can start.
        assert_eq!(step(other, 0, 0, 0, 0).state, 3);
        assert_ne!(create(), 0);
        release(other);
        assert_eq!(step(other, 0, 0, 0, 0).state, 6);
    }

    #[test]
    fn a_finite_source_reopens_at_the_playhead() {
        let id = playing();
        assert_eq!(resume(id), 0);
        let lost = step(id, 8, 1_000, 95_000, 503);
        assert_eq!((lost.state, lost.action, lost.delay_ms), (4, 4, 1_000));
        assert_eq!(resume(id), 95_000);
        // A seek while disconnected moves the resume point.
        step(id, 11, 1_500, 30_000, 0);
        assert_eq!(step(id, 9, 2_000, 30_000, 0).action, 5);
        assert_eq!(resume(id), 30_000);
        assert_eq!(step(id, 1, 2_500, 30_000, 0).action, 1);
        step(id, 5, 2_600, 30_100, 0);
        assert_eq!(resume(id), 0);
        release(id);
        assert_eq!(resume(id), 0);
    }

    #[test]
    fn denied_media_ends_a_finite_session_and_broken_media_is_passed() {
        for status in [403, 410] {
            let id = playing();
            let failed = step(id, 8, 1_000, 5_000, status);
            assert_eq!((failed.state, failed.action), (6, 6));
            release(id);
        }
        // A film goes on at the broken place, and then behind it.
        let id = playing();
        for (now, place) in [(1_000, 5_000), (3_000, 7_000)] {
            let broken = step(id, 15, now, 5_000, 0);
            assert_eq!((broken.state, broken.action), (4, 4));
            assert_eq!(resume(id), place);
            step(id, 9, now + 1_000, 5_000, 0);
            step(id, 1, now + 1_100, place, 0);
            step(id, 5, now + 1_200, place, 0);
        }
        release(id);
        // What never played is no film.
        let id = create();
        assert_eq!(step(id, 15, 1_000, 0, 0).action, 6);
        release(id);
        // A broadcast continues with newer media on a new connection.
        let id = create();
        step(id, 2, 0, 0, 0);
        step(id, 3, 0, 0, 0);
        step(id, 5, 0, 0, 0);
        assert_eq!(step(id, 15, 1_000, 0, 0).action, 4);
        release(id);
        assert!(permanent(404) && !permanent(503));
    }
}
