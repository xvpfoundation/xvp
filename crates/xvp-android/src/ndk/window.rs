//! Where pictures go.

use super::later::later;
use crate::canvas::{Canvas, Format};
use std::{
    ffi::c_void,
    ptr::{NonNull, null_mut},
};

/// The queue of pictures behind a `Surface`.
#[repr(C)]
pub struct ANativeWindow([u8; 0]);

/// An `ANativeWindow_Buffer`.
#[repr(C)]
struct Buffer {
    width: i32,
    height: i32,
    stride: i32,
    format: i32,
    bits: *mut c_void,
    reserved: [u32; 6],
}

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut c_void, surface: *mut c_void) -> *mut ANativeWindow;
    fn ANativeWindow_toSurface(env: *mut c_void, window: *mut ANativeWindow) -> *mut c_void;
    fn ANativeWindow_acquire(window: *mut ANativeWindow);
    fn ANativeWindow_release(window: *mut ANativeWindow);
    fn ANativeWindow_setBuffersGeometry(
        window: *mut ANativeWindow,
        width: i32,
        height: i32,
        format: i32,
    ) -> i32;
    fn ANativeWindow_lock(
        window: *mut ANativeWindow,
        buffer: *mut Buffer,
        dirty: *mut c_void,
    ) -> i32;
    fn ANativeWindow_unlockAndPost(window: *mut ANativeWindow) -> i32;
}

#[link(name = "nativewindow")]
unsafe extern "C" {
    fn ANativeWindow_setBuffersTransform(window: *mut ANativeWindow, transform: i32) -> i32;
}

later! { Later from c"libnativewindow.so" {
    fn ANativeWindow_setFrameRate(*mut ANativeWindow, f32, i8) -> i32;
    fn ANativeWindow_setFrameRateWithChangeStrategy(*mut ANativeWindow, f32, i8, i8) -> i32;
    fn ANativeWindow_setBuffersDataSpace(*mut ANativeWindow, i32) -> i32;
}}

/// A place for pictures. Copies stand for the same one.
#[derive(Debug)]
pub struct Window(NonNull<ANativeWindow>);

// SAFETY: The references are counted atomically, and the queue behind it has a lock.
unsafe impl Send for Window {}
// SAFETY: As above.
unsafe impl Sync for Window {}

impl Window {
    /// The queue of a `Surface`. None if it was released.
    ///
    /// # Safety
    /// `env` is the JNI environment of this thread, and `surface` a reference to a
    /// `Surface` that is valid in it.
    pub unsafe fn new(env: *mut c_void, surface: *mut c_void) -> Option<Self> {
        // SAFETY: The caller vouches for both. The result comes with a reference.
        NonNull::new(unsafe { ANativeWindow_fromSurface(env, surface) }).map(Self)
    }

    /// A `Surface` with this queue, as a new reference for this thread. Null if there is no
    /// memory for it.
    ///
    /// # Safety
    /// `env` is the JNI environment of this thread.
    pub unsafe fn surface(&self, env: *mut c_void) -> *mut c_void {
        // SAFETY: The caller vouches for the environment, and the window exists.
        unsafe { ANativeWindow_toSurface(env, self.raw()) }
    }

    /// The pointer, as long as this reference exists.
    pub(super) fn raw(&self) -> *mut ANativeWindow {
        self.0.as_ptr()
    }

    /// Say how many pictures a second will come, so that the display can choose a rate
    /// that fits. Zero takes it back. `always` allows a change that blanks the screen for
    /// a moment, as TVs need for films.
    pub fn set_rate(&self, rate: f32, always: bool) {
        const FIXED: i8 = 1;
        let later = Later::get();
        let compatibility = if rate > 0. { FIXED } else { 0 };
        if let Some(set) = later.ANativeWindow_setFrameRateWithChangeStrategy {
            // SAFETY: The window exists, and all numbers are allowed.
            unsafe { set(self.raw(), rate, compatibility, i8::from(always)) };
        } else if let Some(set) = later.ANativeWindow_setFrameRate {
            // SAFETY: As above.
            unsafe { set(self.raw(), rate, compatibility) };
        }
    }

    /// Say what the colors of the next painted pictures mean, by the number of a
    /// `DataSpace`. False if this version of Android cannot.
    pub fn set_colors(&self, space: i32) -> bool {
        let set = Later::get().ANativeWindow_setBuffersDataSpace;
        // SAFETY: The window exists, and an unknown number is refused.
        set.is_some_and(|set| unsafe { set(self.raw(), space) } == 0)
    }

    /// Paint a picture of this size and show it at the next refresh. `paint` gets the canvas
    /// for it, and its bytes. The numbers of [`turn`](crate::canvas::turn) turn it. Returns
    /// the canvas, or none if there is no place for the picture.
    pub fn paint(
        &self,
        size: (usize, usize),
        format: Format,
        turn: i32,
        paint: impl FnOnce(Canvas, &mut [u8]),
    ) -> Option<Canvas> {
        let width = i32::try_from(size.0).ok()?;
        let height = i32::try_from(size.1).ok()?;
        let mut buffer = Buffer {
            width: 0,
            height: 0,
            stride: 0,
            format: 0,
            bits: null_mut(),
            reserved: [0; 6],
        };
        // SAFETY: The window exists, and unknown sizes and formats are refused.
        let set = unsafe {
            ANativeWindow_setBuffersTransform(self.raw(), turn);
            ANativeWindow_setBuffersGeometry(self.raw(), width, height, format as i32)
        };
        // SAFETY: The function fills in the buffer, and no part of it is reused.
        if set != 0 || unsafe { ANativeWindow_lock(self.raw(), &raw mut buffer, null_mut()) } != 0 {
            return None;
        }
        let fits = buffer.width >= width && buffer.height >= height;
        let canvas =
            (fits && buffer.format == format as i32 && !buffer.bits.is_null()).then(|| {
                let sides = [buffer.width, buffer.stride, buffer.height];
                let [width, stride, lines] = sides.map(|side| usize::try_from(side).unwrap_or(0));
                let canvas = Canvas::new(format, width, stride, lines);
                // SAFETY: Between `lock` and `unlockAndPost` the buffer belongs to this
                // thread. It has as many bytes as its format says for this stride, and if there
                // is none, for the shortest one that is allowed.
                let bytes =
                    unsafe { std::slice::from_raw_parts_mut(buffer.bits.cast(), canvas.len()) };
                paint(canvas, bytes);
                canvas
            });
        // SAFETY: This thread locked it.
        let is_shown = unsafe { ANativeWindow_unlockAndPost(self.raw()) == 0 };
        canvas.filter(|_| is_shown)
    }
}

impl Clone for Window {
    fn clone(&self) -> Self {
        // SAFETY: This reference keeps the window alive, and the new one is released later.
        unsafe { ANativeWindow_acquire(self.raw()) };
        Self(self.0)
    }
}

impl PartialEq for Window {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: Each `Window` owns one reference.
        unsafe { ANativeWindow_release(self.raw()) };
    }
}
