//! Lines for the log of the device. They hold no address, header or token.
#![expect(unsafe_code, reason = "calls the system")]

use std::{
    cell::RefCell,
    ffi::{CString, c_char, c_int},
};

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// How much somebody should care.
#[derive(Clone, Copy, Debug)]
pub enum Level {
    /// Only when looking for a mistake.
    Debug = 3,
    /// Something did not work, and playback goes on.
    Warning = 5,
    /// Something is broken.
    Error = 6,
}

/// Write a line.
pub fn write(level: Level, text: impl Into<String>) {
    // A zero would end the text.
    let text = text.into().replace('\0', " ");
    let Ok(text) = CString::new(text) else {
        return;
    };
    // SAFETY: Both texts end with a zero, and the function copies them.
    unsafe { __android_log_write(level as c_int, c"XVP".as_ptr(), text.as_ptr()) };
}

thread_local! {
    static BREAK: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Write what broke to the log, before `contain` catches it.
pub fn catch_breaks() {
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        write(Level::Error, format!("Please report this: {text}"));
        BREAK.set(text);
    }));
}

/// What broke last on this thread.
pub fn last_break() -> String {
    BREAK.take()
}
