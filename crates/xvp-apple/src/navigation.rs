//! Finite navigation. The host owns persistence. Keep no user labels or media IDs.
use std::ffi::{CString, c_char};
use xvp_core::navigation::{Bookmarks, Kind, Marker, Markers};
use xvp_native::contain;

/// Relative deadline, or -1 for an invalid picture or speed.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_reverse_deadline(
    last: f64,
    at: f64,
    position: f64,
    speed: f64,
) -> f64 {
    xvp_core::reverse::deadline(last, at, position, speed).unwrap_or(-1.)
}

/// Repeat modes are off (0), one (1), all (2). A negative result means stop.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_queue_destination(
    count: isize,
    current: isize,
    direction: i32,
    mode: i32,
) -> isize {
    let repeat = match mode {
        0 => "off",
        1 => "one",
        2 => "all",
        _ => return -1,
    };
    if count <= 0 || current < 0 {
        return -1;
    }
    xvp_core::navigation::queue_destination(count as usize, current as usize, direction, repeat)
        .map_or(-1, |index| index as isize)
}

/// Negative means stale or invalid. A completed title resumes at zero.
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_saved_position(duration: f64, saved: f64, position: f64) -> f64 {
    xvp_core::navigation::resume(duration, saved, position).unwrap_or(-1.)
}

// The private JSON bridge uses IEEE 754 bit patterns for exact identity at
// repeated saves and marker boundaries. Persistent archives use seconds.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    bits: u64,
    label: String,
}

fn sorted(duration: f64, bytes: &[u8]) -> Option<CString> {
    let points: Vec<Point> = serde_json::from_slice(bytes).ok()?;
    // One extra entry permits a rename in a full list.
    if points.len() > 65 || !duration.is_finite() || duration <= 0. {
        return None;
    }
    let mut list = Bookmarks::default();
    for p in points {
        list.add(duration, f64::from_bits(p.bits), &p.label).ok()?;
    }
    let values: Vec<_> = list
        .entries()
        .iter()
        .map(|p| serde_json::json!({"bits":p.position.to_bits(),"label":p.label}))
        .collect();
    CString::new(serde_json::to_vec(&values).ok()?).ok()
}

/// # Safety
/// The caller lends size readable bytes for this call and frees a non-null
/// result with xvp_apple_v1_free_link.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_bookmarks(
    duration: f64,
    data: *const u8,
    size: usize,
) -> *mut c_char {
    if data.is_null() || size > 65536 {
        return std::ptr::null_mut();
    }
    // SAFETY: Swift supplies contiguous Data for this synchronous call.
    let bytes = unsafe { std::slice::from_raw_parts(data, size) };
    contain(|| sorted(duration, bytes))
        .flatten()
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// The caller lends count consecutive triples of start, end and kind.
/// Returns the active index, -1 outside any interval or -2 for invalid input.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_marker(
    duration: f64,
    position: f64,
    data: *const f64,
    count: usize,
) -> i32 {
    if !duration.is_finite()
        || duration <= 0.
        || !(0.0..=duration).contains(&position)
        || count > 32
        || (count > 0 && data.is_null())
    {
        return -2;
    }
    if count == 0 {
        return -1;
    }
    // SAFETY: Swift supplies aligned contiguous triples. The count is bounded.
    let triples = unsafe { std::slice::from_raw_parts(data, count * 3) };
    contain(|| {
        let mut markers = Markers::default();
        for triple in triples.as_chunks::<3>().0 {
            let kind = match triple[2] {
                0. => Kind::Intro,
                1. => Kind::Credits,
                _ => return -2,
            };
            if markers
                .push(
                    duration,
                    Marker {
                        start: triple[0],
                        end: triple[1],
                        kind,
                    },
                )
                .is_err()
            {
                return -2;
            }
        }
        markers.active(position).map_or(-1, |i| i as i32)
    })
    .unwrap_or(-2)
}
