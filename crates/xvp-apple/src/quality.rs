//! Export only relative times, fixed observations and counters. Never accept
//! media values, host strings, errors or identifiers as diagnostic payloads.
use std::ffi::{CString, c_char};
use std::time::Duration;
use xvp_core::quality::Event;
use xvp_native::contain;

// XVPObservation values in XVPBridge.h. Keep the public trace vocabulary
// consistent with the Web quality meter.
const EVENTS: &[(Event, &str)] = &[
    (Event::Open, "open"),
    (Event::Ready, "ready"),
    (Event::Play, "play"),
    (Event::Playing, "playing"),
    (Event::Paused, "paused"),
    (Event::Seek, "seek"),
    (Event::Switch, "switch"),
    (Event::Buffering, "buffering"),
    (Event::Reconnecting, "reconnecting"),
    (Event::Ended, "ended"),
    (Event::Error, "error"),
];

/// Record a source-relative event. Unknown codes are ignored.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_observe(id: u64, elapsed_ms: u64, event: u32) {
    if let Some(&(kind, _)) = EVENTS.get(event as usize) {
        xvp_native::observe(id, Duration::from_millis(elapsed_ms), kind);
    }
}

fn report(id: u64, elapsed_ms: u64) -> Option<CString> {
    let q = xvp_native::quality(id)?;
    let events = q
        .trace()
        .map(|(time, kind)| {
            let (_, name) = EVENTS.iter().find(|(event, _)| event == kind)?;
            Some((time.as_millis(), *name))
        })
        .collect::<Option<Vec<_>>>()?;
    let payload = serde_json::json!({
        "version": 1,
        "readyMs": q.ready().map(|d| d.as_millis()),
        "startupMs": q.startup().map(|d| d.as_millis()),
        "stalls": q.stalls(),
        "stalledMs": q.stalled(Duration::from_millis(elapsed_ms)).as_millis(),
        "seeks": q.seeks(),
        "discarded": q.discarded(),
        "events": events,
    });
    CString::new(serde_json::to_vec(&payload).ok()?).ok()
}

/// Materialize the JSON only on explicit request. Caller owns the result.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_report(id: u64, elapsed_ms: u64) -> *mut c_char {
    contain(|| report(id, elapsed_ms))
        .flatten()
        .map_or(std::ptr::null_mut(), CString::into_raw)
}
