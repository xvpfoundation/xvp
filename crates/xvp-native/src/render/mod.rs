//! Decodes, shows and plays what a [`Player`](crate::playback::Player) hands out, and keeps
//! the clock.
//!
//! Some systems do that by themselves. For the others, this decides which picture goes to
//! which refresh of the display, which samples go to the sound device, where playback is,
//! and what to do when a decoder or a device fails. It has no threads and touches no
//! device, so that a test can play a film in no time.

mod clock;
mod director;
mod grid;
mod intake;
mod lane;
mod pace;
mod pictures;
mod post;
mod projector;
mod ran;
mod sound;
mod speaker;
mod strain;
mod tape;
#[cfg(test)]
mod testing;

pub use clock::{Clock, Instant, Line};
pub use director::{Director, Errand, Heard, Moment};
pub use intake::Join;
pub use lane::{Complaint, Decoder, Fault, Made, Message, Trouble, Wish};
pub use pictures::Counts;
pub use post::{Mail, Post};
pub use projector::{Picture, Projector, Report};
pub use speaker::{Ask, Cue, Device, Latency, Need, Samples, Speaker, Word};
pub use tape::{Depth, Shape};

use std::time::Duration;
use xvp_core::time::Time;

/// The time that a decoder gets for a packet, in microseconds. Decoders want to see times
/// above zero, and packets can come before that. So they all begin eleven days later.
fn stamp(present: Time) -> i64 {
    ORIGIN + (present.as_seconds() * 1e6).round() as i64
}

const ORIGIN: i64 = 1_000_000_000_000;

/// So much media goes by at a speed in the time that this takes at the usual one.
fn scaled(time: Time, rate: f64) -> Time {
    Time::from_units((time.units() as f64 * rate) as i64)
}

/// How long it takes to play this much at a speed.
fn lasting(time: Time, rate: f64) -> Duration {
    Duration::try_from_secs_f64(time.as_seconds() / rate).unwrap_or_default()
}
