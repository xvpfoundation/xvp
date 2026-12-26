//! What a decoder is told, and what it tells.

use std::{
    ffi::{CStr, c_char, c_void},
    ptr::{NonNull, null_mut},
};

#[repr(C)]
pub struct AMediaFormat([u8; 0]);

#[link(name = "mediandk")]
unsafe extern "C" {
    fn AMediaFormat_new() -> *mut AMediaFormat;
    fn AMediaFormat_delete(format: *mut AMediaFormat) -> i32;
    fn AMediaFormat_toString(format: *mut AMediaFormat) -> *const c_char;
    fn AMediaFormat_setInt32(format: *mut AMediaFormat, name: *const c_char, value: i32);
    fn AMediaFormat_setFloat(format: *mut AMediaFormat, name: *const c_char, value: f32);
    fn AMediaFormat_setString(format: *mut AMediaFormat, name: *const c_char, value: *const c_char);
    fn AMediaFormat_setBuffer(
        format: *mut AMediaFormat,
        name: *const c_char,
        data: *const c_void,
        size: usize,
    );
    fn AMediaFormat_getInt32(
        format: *mut AMediaFormat,
        name: *const c_char,
        value: *mut i32,
    ) -> bool;
    fn AMediaFormat_getBuffer(
        format: *mut AMediaFormat,
        name: *const c_char,
        data: *mut *mut c_void,
        size: *mut usize,
    ) -> bool;
}

/// Names with values.
pub struct Format(NonNull<AMediaFormat>);

// SAFETY: It is an ordinary object without ties to a thread.
unsafe impl Send for Format {}

impl Format {
    /// Nothing yet.
    pub fn new() -> Self {
        // SAFETY: It has no conditions, and only fails if there is no memory.
        let format = unsafe { AMediaFormat_new() };
        Self(NonNull::new(format).expect("no memory for a format"))
    }

    /// Take over a format.
    ///
    /// # Safety
    /// `format` is null or a format that nobody else uses or deletes.
    pub(super) unsafe fn from_raw(format: *mut AMediaFormat) -> Option<Self> {
        NonNull::new(format).map(Self)
    }

    /// The pointer, as long as this exists.
    pub(super) fn raw(&self) -> *mut AMediaFormat {
        self.0.as_ptr()
    }

    /// Set a whole number.
    pub fn set(&mut self, name: &CStr, value: i32) {
        // SAFETY: The format exists, and the function copies the name.
        unsafe { AMediaFormat_setInt32(self.raw(), name.as_ptr(), value) };
    }

    /// Set a number with decimals.
    pub fn set_real(&mut self, name: &CStr, value: f32) {
        // SAFETY: As above.
        unsafe { AMediaFormat_setFloat(self.raw(), name.as_ptr(), value) };
    }

    /// Set a text.
    pub fn set_text(&mut self, name: &CStr, value: &CStr) {
        // SAFETY: As above, and the function copies the text.
        unsafe { AMediaFormat_setString(self.raw(), name.as_ptr(), value.as_ptr()) };
    }

    /// Set some bytes.
    pub fn set_bytes(&mut self, name: &CStr, value: &[u8]) {
        let (data, size) = (value.as_ptr().cast(), value.len());
        // SAFETY: As above, and the function copies the bytes.
        unsafe { AMediaFormat_setBuffer(self.raw(), name.as_ptr(), data, size) };
    }

    /// A whole number, if there is one with this name.
    pub fn get(&self, name: &CStr) -> Option<i32> {
        let mut value = 0;
        // SAFETY: The format exists, and the function writes one number.
        let found = unsafe { AMediaFormat_getInt32(self.raw(), name.as_ptr(), &raw mut value) };
        found.then_some(value)
    }

    /// The bytes with this name.
    pub fn bytes(&self, name: &CStr) -> Option<&[u8]> {
        let (mut data, mut size) = (null_mut(), 0);
        // SAFETY: The format exists, and the function writes a pointer and a number.
        let found = unsafe {
            AMediaFormat_getBuffer(self.raw(), name.as_ptr(), &raw mut data, &raw mut size)
        };
        if !found || data.is_null() {
            return None;
        }
        // SAFETY: The bytes belong to the format and stay as they are until it is changed,
        // which needs an exclusive reference.
        Some(unsafe { std::slice::from_raw_parts(data.cast(), size) })
    }

    /// Everything as a text, for a log.
    pub fn describe(&self) -> String {
        // SAFETY: The format exists. The text belongs to it until the next call, and only
        // one can run since the format is not shared between threads.
        let text = unsafe { AMediaFormat_toString(self.raw()) };
        if text.is_null() {
            return String::new();
        }
        // SAFETY: It ends with a zero.
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    }
}

impl Default for Format {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Format {
    fn drop(&mut self) {
        // SAFETY: Nobody else deletes it.
        unsafe { AMediaFormat_delete(self.raw()) };
    }
}
