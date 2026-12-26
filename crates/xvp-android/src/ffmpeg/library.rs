//! Finds the library and loads it.
#![expect(unsafe_code, reason = "loads the add-on")]

use super::table::{self, Table};
use std::ffi::{CStr, CString, c_char};

/// The add-on. It stays loaded from the moment when somebody has it.
#[derive(Clone, Copy)]
pub struct Library(pub(super) &'static Table);

/// Why the add-on cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    /// The app does not have it.
    Absent,
    /// It is there, but something is wrong with it.
    Misfit(String),
}

/// What a decoder makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Pictures.
    Video,
    /// Sound.
    Audio,
}

impl Library {
    /// Load a library by its name or by its path.
    #[cfg(unix)]
    pub fn load(name: &CStr) -> Result<Self, Missing> {
        use std::ffi::{c_int, c_void};

        unsafe extern "C" {
            fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
            fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
            fn dlerror() -> *const c_char;
        }
        /// Look for every function at once, so that none can be missing later. All systems
        /// with 64 bits have this number for it.
        const NOW: c_int = 2;

        // SAFETY: The name ends with a zero. Only the add-on of this SDK has that name, and
        // nothing in it runs by itself.
        let library = unsafe { dlopen(name.as_ptr(), NOW) };
        if library.is_null() {
            // SAFETY: It is a text of the system or null, and good until the next call of
            // these functions on this thread.
            let why = unsafe { text(dlerror()) }.unwrap_or_default();
            let name = name.to_string_lossy();
            // Each system says it in its own way, and Android does it as in the first one.
            let is_absent = why.contains(&format!("library \"{name}\" not found"))
                || why.to_lowercase().contains("no such file")
                || why.is_empty();
            return Err(if is_absent {
                Missing::Absent
            } else {
                Missing::Misfit(why)
            });
        }
        // SAFETY: The library is open and is never closed. The name ends with a zero.
        let entry = unsafe { dlsym(library, c"xvp_ffmpeg".as_ptr()) };
        if entry.is_null() {
            return Err(Missing::Misfit("it has no xvp_ffmpeg".to_owned()));
        }
        // SAFETY: That is the type of the function in the header, whatever its version is.
        let entry = unsafe { std::mem::transmute::<*mut c_void, table::Entry>(entry) };
        // SAFETY: It takes any number. The table is a constant of the library, and if there
        // is one, it is the one that this side knows.
        let table = unsafe { entry(table::VERSION).as_ref() };
        let version = table::VERSION;
        table.map(Self).ok_or_else(|| {
            Missing::Misfit(format!(
                "it is from another version of XVP, and this one needs {version}"
            ))
        })
    }

    /// There is no add-on for this system.
    #[cfg(not(unix))]
    pub fn load(_name: &CStr) -> Result<Self, Missing> {
        Err(Missing::Absent)
    }

    /// The version of FFmpeg.
    pub fn version(self) -> String {
        // SAFETY: It takes nothing and returns a constant.
        unsafe { text((self.0.version)()) }.unwrap_or_default()
    }

    /// What the decoder for a codec makes, if there is one.
    pub fn decodes(self, codec: &str) -> Option<Kind> {
        let name = CString::new(codec).ok()?;
        // SAFETY: The name ends with a zero.
        match unsafe { (self.0.decodes)(name.as_ptr()) } {
            1 => Some(Kind::Video),
            2 => Some(Kind::Audio),
            _ => None,
        }
    }

    /// Whether there is a reader for a format.
    pub fn reads(self, format: &str) -> bool {
        // SAFETY: The name ends with a zero.
        CString::new(format).is_ok_and(|name| unsafe { (self.0.reads)(name.as_ptr()) } != 0)
    }
}

/// A copy of a text, as far as it makes sense.
///
/// # Safety
/// It is null, or it ends with a zero.
pub unsafe fn text(text: *const c_char) -> Option<String> {
    /// Longer than any name or tag that somebody reads.
    const MANY: usize = 4096;
    if text.is_null() {
        return None;
    }
    // SAFETY: The caller vouches for it.
    let bytes = unsafe { CStr::from_ptr(text) }.to_bytes();
    let end = bytes.len().min(MANY);
    Some(String::from_utf8_lossy(&bytes[..end]).trim().to_owned())
}
