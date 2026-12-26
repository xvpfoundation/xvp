//! What files are and which of them belong together. Swift lists the folders and sends names.
use std::ffi::{CString, c_char};
use xvp_core::library::{self, Kind};
use xvp_native::contain;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
enum Question {
    /// Places in the list, in the order in which people expect the names.
    Order { names: Vec<String> },
    /// The places of the films or the songs next to a file.
    Neighbors { file: String, names: Vec<String> },
    /// The places of the subtitles that belong to a film. The names below are from a folder for
    /// subtitles, and their places come after the others.
    Subtitles {
        film: String,
        names: Vec<String>,
        below: Vec<String>,
    },
    /// The language of a file of subtitles.
    Language { film: String, file: String },
}

fn answer(bytes: &[u8]) -> Option<CString> {
    let value = match serde_json::from_slice(bytes).ok()? {
        Question::Order { names } => serde_json::json!(library::order(&names)),
        Question::Neighbors { file, names } => {
            serde_json::json!(library::neighbors(&file, &names))
        }
        Question::Subtitles { film, names, below } => {
            serde_json::json!(library::subtitles(&film, &names, &below))
        }
        Question::Language { film, file } => {
            serde_json::json!([library::language(&film, &file)])
        }
    };
    CString::new(value.to_string()).ok()
}

/// # Safety
/// The caller lends size readable bytes for as long as the result is in use.
#[allow(unsafe_code)]
unsafe fn text<'a>(data: *const u8, size: usize) -> Option<&'a str> {
    if data.is_null() {
        return None;
    }
    // SAFETY: Swift supplies contiguous UTF-8 for a synchronous call.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, size) }).ok()
}

/// # Safety
/// The caller lends size readable bytes for this call and frees a non-null result with
/// xvp_apple_v1_free_link.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_library(data: *const u8, size: usize) -> *mut c_char {
    // SAFETY: The caller promises the same.
    let Some(question) = (unsafe { text(data, size) }) else {
        return std::ptr::null_mut();
    };
    contain(|| answer(question.as_bytes()))
        .flatten()
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// 1 if people keep the subtitles of a film in a folder with this name, or 0.
///
/// # Safety
/// The caller lends size readable bytes for this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_holds_subtitles(folder: *const u8, size: usize) -> i32 {
    // SAFETY: The caller promises the same.
    i32::from(unsafe { text(folder, size) }.is_some_and(library::holds_subtitles))
}

/// Video (1), audio (2), subtitles (3), a playlist (4), or 0 for anything else.
///
/// # Safety
/// The caller lends size readable bytes for this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_file_kind(name: *const u8, size: usize) -> i32 {
    // SAFETY: The caller promises the same.
    match unsafe { text(name, size) }.and_then(Kind::of) {
        None => 0,
        Some(Kind::Video) => 1,
        Some(Kind::Audio) => 2,
        Some(Kind::Subtitles) => 3,
        Some(Kind::Playlist) => 4,
    }
}

/// 1 if the second file is a later episode of the first one's series, or 0.
///
/// # Safety
/// The caller lends the given number of readable bytes at both places for this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_file_follows(
    file: *const u8,
    file_size: usize,
    next: *const u8,
    next_size: usize,
) -> i32 {
    // SAFETY: The caller promises the same.
    let (file, next) = unsafe { (text(file, file_size), text(next, next_size)) };
    let follows = file
        .zip(next)
        .and_then(|(file, next)| contain(|| library::follows(file, next)));
    i32::from(follows == Some(true))
}

/// The name of a codec, for people. Free it with xvp_apple_v1_free_link.
///
/// # Safety
/// The caller lends size readable bytes for this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_codec_name(code: *const u8, size: usize) -> *mut c_char {
    // SAFETY: The caller promises the same.
    unsafe { text(code, size) }
        .and_then(|code| CString::new(xvp_core::names::codec(code)).ok())
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Seconds of a position that somebody typed, or -1.
///
/// # Safety
/// The caller lends size readable bytes for this call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvp_apple_v1_typed_position(typed: *const u8, size: usize) -> f64 {
    // SAFETY: The caller promises the same.
    unsafe { text(typed, size) }
        .and_then(xvp_core::navigation::typed_position)
        .unwrap_or(-1.)
}

/// 1 if a viewer wants to go on at this position another day, or 0. Sound alone (1) has to be
/// longer than a film (0).
#[expect(unsafe_code, reason = "versioned C symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn xvp_apple_v1_worth_resuming(duration: f64, position: f64, is_sound: i32) -> i32 {
    i32::from(xvp_core::navigation::is_worth_resuming(
        duration,
        position,
        is_sound != 0,
    ))
}

#[cfg(test)]
mod tests {
    use super::answer;

    fn ask(question: &str) -> Option<String> {
        Some(answer(question.as_bytes())?.into_string().unwrap())
    }

    #[test]
    fn questions_get_places_in_the_list_that_was_sent() {
        let order = r#"{"order":{"names":["b10.mkv","b2.mkv","a.mkv"]}}"#;
        assert_eq!(ask(order).as_deref(), Some("[2,1,0]"));
        let near = r#"{"neighbors":{"file":"b.mkv","names":["b.mkv","b.srt","a.mp4"]}}"#;
        assert_eq!(ask(near).as_deref(), Some("[2,0]"));
        let text = r#"{"subtitles":{"film":"b.mkv","names":["b.mkv","b.en.srt","c.srt"],"below":["en.srt"]}}"#;
        assert_eq!(ask(text).as_deref(), Some("[1,3]"));
        let language = r#"{"language":{"film":"b.mkv","file":"b.en.srt"}}"#;
        assert_eq!(ask(language).as_deref(), Some(r#"["en"]"#));
        let none = r#"{"language":{"film":"b.mkv","file":"b.srt"}}"#;
        assert_eq!(ask(none).as_deref(), Some("[null]"));
        assert_eq!(ask("{}"), None);
    }
}
