//! Reach a thread that sleeps in a loop of the system.

use std::{
    ffi::{c_int, c_void},
    io::{PipeReader, PipeWriter, Read, Write, pipe},
    os::fd::AsRawFd,
};
use xvp_native::contain;

#[repr(C)]
struct ALooper([u8; 0]);

type OnEvent = unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int;

#[link(name = "android")]
unsafe extern "C" {
    fn ALooper_forThread() -> *mut ALooper;
    fn ALooper_addFd(
        looper: *mut ALooper,
        file: c_int,
        name: c_int,
        events: c_int,
        callback: OnEvent,
        data: *mut c_void,
    ) -> c_int;
}

/// Runs something on the thread that made it, for any other one.
pub struct Caller(PipeWriter);

/// What the loop has of a [`Caller`].
struct Called {
    calls: PipeReader,
    act: Box<dyn Fn()>,
}

impl Caller {
    /// Let the loop of this thread run `act` for each call from now on. None if the thread
    /// has no loop.
    pub fn new(act: impl Fn() + 'static) -> Option<Self> {
        const CALLBACK: c_int = -2;
        const INPUT: c_int = 1;
        let (calls, caller) = pipe().ok()?;
        let file = calls.as_raw_fd();
        // SAFETY: It has no conditions, and gives null if there is none.
        let looper = unsafe { ALooper_forThread() };
        if looper.is_null() {
            return None;
        }
        let act = Box::new(act);
        let called: *mut Called = Box::into_raw(Box::new(Called { calls, act }));
        // SAFETY: The loop is the one of this thread. The file and what the callback gets are
        // never freed, so the loop can keep them.
        let is_there =
            unsafe { ALooper_addFd(looper, file, CALLBACK, INPUT, on_call, called.cast()) == 1 };
        is_there.then_some(Self(caller))
    }

    /// Run it soon.
    pub fn call(&self) {
        // The pipe is only full if the thread has thousands of calls before it.
        drop((&self.0).write(&[0]));
    }
}

unsafe extern "C" fn on_call(_file: c_int, _events: c_int, data: *mut c_void) -> c_int {
    contain(|| {
        // SAFETY: It is the pointer from `new`, which lives for ever. Only this thread uses it.
        let called = unsafe { &*data.cast_const().cast::<Called>() };
        if (&called.calls).read(&mut [0; 1]).is_ok() {
            (called.act)();
        }
    });
    1 // stay
}
