//! The functions of the NDK that playback needs, declared by hand.
//!
//! Generated bindings would declare thousands of functions, and could not call the ones
//! that only newer versions of Android have. Nothing outside this folder and `jni` is
//! unsafe: what these types let others do is always allowed.
#![expect(unsafe_code, reason = "calls the system")]

mod codec;
mod display;
mod format;
mod later;
mod looper;
mod window;

pub use codec::{Codec, Error, Event, Flags, Info, Shape};
pub use display::Display;
pub use format::Format;
pub use looper::Caller;
pub use window::Window;

use std::{
    ffi::{c_int, c_long},
    time::Duration,
};
use xvp_native::render::Instant;

/// A `timespec`.
#[repr(C)]
struct Moment {
    seconds: c_long,
    nanos: c_long,
}

unsafe extern "C" {
    fn clock_gettime(clock: c_int, moment: *mut Moment) -> c_int;
    fn sysconf(name: c_int) -> c_long;
}

fn read(clock: c_int) -> i64 {
    let mut moment = Moment {
        seconds: 0,
        nanos: 0,
    };
    // SAFETY: The function writes one `timespec`, and these clocks always exist.
    unsafe { clock_gettime(clock, &raw mut moment) };
    #[allow(clippy::useless_conversion, reason = "smaller with 32 bits")]
    let (seconds, nanos) = (i64::from(moment.seconds), i64::from(moment.nanos));
    seconds * 1_000_000_000 + nanos
}

/// The clock that decoders, sound devices and displays use. It stops while the device
/// sleeps.
pub fn now() -> Instant {
    const MONOTONIC: c_int = 1;
    Instant::from_nanos(read(MONOTONIC))
}

/// A clock for deadlines of the network, which goes on while the device sleeps.
pub fn uptime() -> Duration {
    const BOOTTIME: c_int = 7;
    Duration::from_nanos(read(BOOTTIME).max(0).cast_unsigned())
}

/// How many bytes of memory this device has, or zero if it does not say that.
pub fn memory() -> u64 {
    const PAGE_SIZE: c_int = 0x0028;
    const PHYS_PAGES: c_int = 0x0062;
    let ask = |name| {
        // SAFETY: The function takes any number, and answers -1 to those that it does not know.
        let answer = unsafe { sysconf(name) };
        u64::try_from(answer).unwrap_or(0)
    };
    ask(PAGE_SIZE).saturating_mul(ask(PHYS_PAGES))
}
