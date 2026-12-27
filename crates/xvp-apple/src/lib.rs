//! Rust transport and native media processing for the Apple Swift package.
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod broadcast;
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod caption_text;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod download;
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod equalizer;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod library;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod media;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod memory;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod navigation;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod pages;
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod paint;
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod picture;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod player;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod quality;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod reading;
#[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
pub mod sample;
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod sequence;
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
mod timing;

pub use xvp_native::Transition;
use xvp_native::contain;

/// Reader failure code for a lost or timed-out transport. Positive codes are
/// HTTP statuses. Other negative codes describe the media or the request.
pub(crate) const NETWORK: i32 = -2;

/// Affine video framing transform in the Apple bridge coordinate system.
#[repr(C)]
#[derive(Default)]
pub struct Viewport {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    x: f64,
    y: f64,
}

/// All zeroes means invalid framing. Valid transforms are invertible.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_viewport(
    turns: i32,
    mirror: i32,
    zoom: f64,
    x: f64,
    y: f64,
) -> Viewport {
    xvp_core::display::viewport(turns, mirror != 0, zoom, x, y)
        .map(|[a, b, c, d, x, y]| Viewport { a, b, c, d, x, y })
        .unwrap_or_default()
}

/// How a viewer enlarged a picture, as the last three parameters of `xvp_apple_v1_viewport`.
#[repr(C)]
pub struct Framing {
    zoom: f64,
    x: f64,
    y: f64,
}

/// What a viewer does to a picture. All but the zoom are shares of the viewport.
#[repr(C)]
pub struct FramingChange {
    zoom: f64,
    point_x: f64,
    point_y: f64,
    by_x: f64,
    by_y: f64,
    width: f64,
    height: f64,
}

/// Enlarge around a point, and move by a distance after that.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_reframe(old: Framing, change: FramingChange) -> Framing {
    let xvp_core::framing::Framing { zoom, x, y } = xvp_core::framing::Framing {
        zoom: old.zoom,
        x: old.x,
        y: old.y,
    }
    .change(
        change.zoom,
        [change.point_x, change.point_y],
        [change.by_x, change.by_y],
        [change.width, change.height],
    );
    Framing { zoom, x, y }
}

/// A measured text box in the overlay coordinate system.
#[repr(C)]
pub struct CaptionBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    direction: i32,
}

fn place(width: f64, height: f64, boxes: &mut [CaptionBox]) -> Option<()> {
    use xvp_core::captions::{Direction, layout::CueBox};
    if ![width, height].iter().all(|n| n.is_finite() && *n > 0.) {
        return None;
    }
    let mut placed = Vec::with_capacity(boxes.len());
    for b in boxes.iter() {
        let direction = match b.direction {
            -1 => Direction::Left,
            0 => Direction::Horizontal,
            1 => Direction::Right,
            _ => return None,
        };
        if ![b.x, b.y, b.width, b.height].iter().all(|n| n.is_finite())
            || b.width < 0.
            || b.height < 0.
        {
            return None;
        }
        let cue = CueBox {
            origin: [b.x, b.y],
            size: [b.width, b.height],
        };
        placed.push(cue.place([width, height], direction, &placed));
    }
    for (b, cue) in boxes.iter_mut().zip(placed) {
        [b.x, b.y] = cue.origin;
    }
    Some(())
}

/// # Safety
/// Caller exclusively lends count initialized measured boxes until return.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_place_captions(
    width: f64,
    height: f64,
    boxes: *mut CaptionBox,
    count: usize,
) -> i32 {
    if boxes.is_null() || !(1..=8).contains(&count) {
        return 0;
    }
    // SAFETY: bounded exclusive array supplied by the synchronous Swift caller.
    let boxes = unsafe { std::slice::from_raw_parts_mut(boxes, count) };
    i32::from(contain(|| place(width, height, boxes)).flatten().is_some())
}

#[test]
fn placement_is_atomic_and_uses_measured_line_height() {
    let line = || CaptionBox {
        x: 20.,
        y: 100.,
        width: 100.,
        height: 18.,
        direction: 0,
    };
    let mut boxes = [line(), line()];
    boxes[1].y = f64::NAN;
    assert!(place(150., 100., &mut boxes).is_none());
    assert_eq!(boxes[0].y, 100.);
    boxes[1] = line();
    assert!(place(150., 100., &mut boxes).is_some());
    assert_eq!((boxes[0].y, boxes[1].y), (82., 64.));
}

/// Keep the newest prefix after reserving space for one download.
///
/// # Safety
/// For a nonzero count, sizes must point to count initialized u32 values
/// borrowed for the duration of this call.
#[cfg(any(test, target_os = "ios", target_os = "macos", target_os = "tvos"))]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_offline_retain(
    budget: u64,
    capacity: usize,
    incoming: u64,
    sizes: *const u32,
    count: usize,
) -> i32 {
    if count > xvp_core::offline::MAX_ENTRIES || (count != 0 && sizes.is_null()) {
        return -1;
    }
    let entries = if count == 0 {
        &[]
    } else {
        // SAFETY: Swift borrows a contiguous UInt32 array until return.
        unsafe { std::slice::from_raw_parts(sizes, count) }
    };
    xvp_core::offline::retain(budget, capacity, incoming, entries).map_or(-1, |n| n as i32)
}

/// Resolve user navigation without touching the decoder or session registry.
// SAFETY: Unique versioned symbol. All argument bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_target(
    kind: u32,
    value: f64,
    position: f64,
    start: f64,
    end: f64,
) -> f64 {
    xvp_native::target(kind, value, position, start, end)
}

/// Whether to hold the output clock, from the seconds remaining on the two
/// renderer queues. The rule is [`xvp_core::underrun::hold`].
// SAFETY: Unique versioned symbol. All argument bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_buffering(video: f64, audio: f64, held: u32) -> u32 {
    contain(|| u32::from(xvp_core::underrun::hold(video, audio, held != 0))).unwrap_or(0)
}

/// Maximum live picture lead in seconds, zero for normal backpressure.
// SAFETY: Unique versioned symbol. All argument bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_live_reserve(outstanding: u32, bytes: u64, duration: f64) -> f64 {
    xvp_core::underrun::live_reserve(outstanding, bytes, duration)
}

/// Check the incremental surface budget and timestamp for one more picture.
// SAFETY: Unique versioned symbol. All argument bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_picture_reserve(
    count: u32,
    used: u64,
    outstanding: u32,
    held: u64,
    bytes: u64,
    duration: f64,
    lead: f64,
) -> u32 {
    u32::from(
        xvp_core::underrun::picture_reserve(count, used, bytes, duration, lead)
            && xvp_core::underrun::retained_pictures_fit(outstanding, held, bytes),
    )
}

/// Remaining retry delay, including any bounded wait for an available path.
// SAFETY: Unique versioned symbol. All argument bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_handoff_wait(
    backoff_ms: u32,
    elapsed_ms: u64,
    unavailable: u32,
) -> u32 {
    xvp_core::recovery::handoff_wait_ms(backoff_ms, elapsed_ms, unavailable != 0)
}

/// Allocate one opaque session ID. Zero signals exhaustion.
// SAFETY: The xvp_apple_v1_ prefix is reserved for this ABI in the linked app.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_create() -> u64 {
    xvp_native::create()
}

/// Reserve at most two host-approved live sources after the primary.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_create_with_backups(backups: u8) -> u64 {
    xvp_native::create_with_backups(backups)
}

/// Index to use when the host receives the next open action.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_endpoint(id: u64) -> u8 {
    xvp_native::endpoint(id)
}

/// Release a session. Releasing an expired ID has no effect.
// SAFETY: Unique versioned C symbol, as above.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_release(id: u64) {
    xvp_native::release(id)
}

/// Process a host event. Both clock arguments are in milliseconds.
/// A device play event can originate from native controls, outside the SDK.
// SAFETY: Unique versioned C symbol. All input bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_step(
    id: u64,
    event: u32,
    now_ms: u64,
    position_ms: u64,
    status: u16,
) -> Transition {
    xvp_native::step(id, event, now_ms, position_ms, status)
}

/// Result of a single synchronization observation. A negative target
/// keeps the local media clock unchanged.
#[repr(C)]
pub struct SyncDecision {
    drift: f64,
    target: f64,
    accepted: u32,
    playing: u32,
}

/// Return the normal-speed live correction. All times are milliseconds.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_live_rate(
    id: u64,
    now: u64,
    target: u64,
    behind: u64,
    buffered: u64,
) -> f64 {
    xvp_native::live_rate(id, now, target, behind, buffered)
}

/// Begin following an authenticated source on this player session.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_follow(id: u64) {
    xvp_native::reset_follower(id);
}

/// All times are seconds. The host never supplies a URL or identity here.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_sync(
    id: u64,
    sequence: u32,
    length: f64,
    remote: f64,
    rate: f64,
    playing: u32,
    age: f64,
    duration: f64,
    position: f64,
    now: f64,
) -> SyncDecision {
    let sample = xvp_core::sync::Sample {
        sequence,
        duration: length,
        position: remote,
        rate,
        playing: playing != 0,
    };
    if playing <= 1
        && let Some(change) = xvp_native::synchronize(id, sample, age, duration, position, now)
    {
        SyncDecision {
            drift: change.drift,
            target: change.target.unwrap_or(-1.),
            accepted: 1,
            playing: change.playing.into(),
        }
    } else {
        SyncDecision {
            drift: 0.,
            target: -1.,
            accepted: 0,
            playing: 0,
        }
    }
}

/// Milliseconds into a finite presentation where the connection opened by
/// the last `Open` action must start. Zero for live media.
// SAFETY: Unique versioned C symbol. All input bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_resume(id: u64) -> u64 {
    xvp_native::resume(id)
}

/// The session event for a reader failure code. A lost transport or an HTTP
/// error is an interruption (8). Anything else rejects the media (15).
// SAFETY: Unique versioned C symbol. All input bit patterns are valid.
#[expect(unsafe_code, reason = "C export name")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_failure(code: i32) -> u32 {
    contain(|| {
        if code == NETWORK || (100..=599).contains(&code) {
            8
        } else {
            15
        }
    })
    .unwrap_or(15)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_failures_are_interruptions_only_for_the_network() {
        for code in [NETWORK, 404, 500, 503] {
            assert_eq!(xvp_apple_v1_failure(code), 8);
        }
        for code in [-1, -3, -4, -6, -8, -9, -21, 0, 7] {
            assert_eq!(xvp_apple_v1_failure(code), 15);
        }
    }
    #[test]
    fn the_clock_hold_is_the_core_rule() {
        assert_eq!(xvp_apple_v1_buffering(0.03, 0.03, 0), 1);
        assert_eq!(xvp_apple_v1_buffering(0.21, 0.24, 1), 0);
        assert_eq!(xvp_apple_v1_buffering(0.2, -2., 0), 0);
    }

    #[cfg(any(target_os = "ios", target_os = "macos", target_os = "tvos"))]
    #[test]
    #[allow(unsafe_code)]
    fn swift_asks_what_an_address_is_and_how_to_call_it() {
        use std::ffi::{CStr, CString};
        let broadcast = |address: &str| {
            let address = CString::new(address).unwrap();
            // SAFETY: The text ends with a zero and outlives the call.
            unsafe { media::xvp_apple_v1_is_broadcast(address.as_ptr()) }
        };
        assert_eq!(broadcast("http://example.com/live/1.ts?token=a.mp4"), 1);
        assert_eq!(broadcast("file:///films/a%20b.TS"), 1);
        assert_eq!(broadcast("http://example.com/film.mp4?next=1.ts"), 0);
        assert_eq!(broadcast("nothing"), 0);
        let title = |path: &str| {
            let path = CString::new(path).unwrap();
            // SAFETY: The text outlives the call, and the title is returned once.
            unsafe {
                let title = media::xvp_apple_v1_title(path.as_ptr(), 0);
                (!title.is_null()).then(|| {
                    let text = CStr::from_ptr(title).to_str().unwrap().to_owned();
                    media::xvp_apple_v1_free_link(title);
                    text
                })
            }
        };
        assert_eq!(title("/films/Bä r.mp4").as_deref(), Some("Bä r"));
        assert_eq!(title("/live/me/summer/index.m3u8"), None);
    }

    #[test]
    fn frozen_output_requires_continuously_queued_media_and_has_a_retry_limit() {
        let id = xvp_apple_v1_create();
        let step = |event, ms| xvp_apple_v1_step(id, event, ms, 50, 0).action;
        step(1, 0);
        step(3, 0);
        assert_eq!(step(12, 0), 0);
        step(4, 100);
        assert_eq!(step(12, 6000), 0);
        step(3, 6000);
        step(12, 6100);
        step(10, 10100); // queue empty
        assert_eq!(step(12, 12100), 0);
        step(11, 14000); // seek
        assert_eq!(step(12, 17000), 0);
        assert_eq!(step(12, 22000), 8);
        step(1, 23000);
        assert_eq!(step(12, 23000), 0);
        // A second freeze reopens the source at the playhead within the budget.
        assert_eq!(step(12, 28000), 4);
        assert_eq!(xvp_apple_v1_resume(id), 50);
        xvp_apple_v1_release(id);
    }

    #[test]
    fn independent_sessions_and_late_events() {
        let a = xvp_apple_v1_create();
        let b = xvp_apple_v1_create();
        assert_ne!(a, b);
        let step = |id, event| xvp_apple_v1_step(id, event, 0, 0, 0);
        assert_eq!(step(a, 1).state, 1);
        assert_eq!(step(a, 3).action, 1);
        assert_eq!(step(a, 3).action, 0);
        assert_eq!(step(a, 5).state, 3);
        assert_eq!(step(b, 0).state, 0);
        assert_eq!(step(a, 7).state, 5);
        assert_eq!(step(a, 11).state, 1);
        xvp_apple_v1_release(a);
        xvp_apple_v1_release(a);
        assert_eq!(step(a, 3).action, 6);
        xvp_apple_v1_release(b);
    }
    #[test]
    fn healthy_queued_playback_restores_live_backoff_and_output_recovery() {
        let id = xvp_apple_v1_create();
        let step = |event, ms| xvp_apple_v1_step(id, event, ms, ms, 0);
        step(2, 0);
        step(3, 0);
        step(5, 0);
        assert_eq!(step(8, 100).delay_ms, 1000);
        step(9, 1100);
        step(2, 1200);
        step(5, 1300);
        assert_eq!(step(13, 1400).action, 8);
        step(2, 1500);
        step(5, 1600);
        for second in 2..=13 {
            assert_eq!(step(12, second * 1000).action, 0);
        }
        assert_eq!(step(13, 13100).action, 8);
        assert_eq!(step(8, 13200).delay_ms, 1000);
        xvp_apple_v1_release(id);
    }

    #[test]
    fn native_controls_stall_recovery_and_access_denial() {
        let id = xvp_apple_v1_create();
        let step = |event, ms| xvp_apple_v1_step(id, event, ms, 0, 0);
        step(2, 0);
        step(3, 0);
        assert_eq!(step(5, 0).requested, 1);
        let wait = step(10, 5100);
        assert_eq!((wait.action, wait.delay_ms), (4, 1000));
        assert_eq!(step(4, 5200).action, 3);
        assert_eq!(step(9, 6100).attempts, 0);
        assert_eq!(step(3, 7000).action, 5);
        assert_eq!(step(2, 8000).action, 1);
        assert_eq!(xvp_apple_v1_step(id, 8, 9000, 0, 403).action, 6);
        xvp_apple_v1_release(id);
    }
}
