//! When the display shows the next picture, for all players.
//!
//! The system tells this only to a thread that sleeps in a loop of its own, and never frees
//! what it needs for that. So one thread does it for the whole app, and it is the one where
//! Kotlin hears of the device anyway. It has something to do twice a second while something
//! plays, and nothing at all otherwise.

use crate::{
    bell::lock,
    catalog,
    ndk::{Caller, Display},
};
use std::{
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use xvp_native::render::Instant;

/// The refreshes drift by less than a millisecond in this time.
const FRESH: Duration = Duration::from_millis(500);

static LAST: Mutex<Option<(Instant, Duration)>> = Mutex::new(None);
static IS_ASKED: AtomicBool = AtomicBool::new(false);
static CALLER: OnceLock<Caller> = OnceLock::new();

/// A refresh that was or will be, and the time from one to the next.
pub fn last() -> Option<(Instant, Duration)> {
    *lock(&LAST)
}

/// Whether that was so long ago that somebody should ask again.
pub fn is_old(now: Instant) -> bool {
    last().is_none_or(|(at, _)| now > at + FRESH)
}

/// Find out anew. The answer comes a refresh later, and a few of them the first time.
pub fn ask() {
    if !IS_ASKED.swap(true, Ordering::SeqCst)
        && let Some(caller) = CALLER.get()
    {
        caller.call();
    }
}

/// Answer from now on, on this thread. Kotlin calls this once. Without it, the renderer
/// guesses.
pub fn watch() {
    let Some(display) = Display::new(learn) else {
        return;
    };
    let caller = Caller::new(move || display.ask());
    // Somebody can have asked before.
    if let Some(caller) = caller.map(|caller| CALLER.get_or_init(|| caller))
        && IS_ASKED.load(Ordering::SeqCst)
    {
        caller.call();
    }
}

fn learn(at: Instant, period: Duration) {
    // Before Android 13 this is the moment when apps begin to draw, and that is a bit later
    // than the refresh itself.
    let late = catalog::device().filter(|device| device.level < 33);
    let late = late.map_or(0, |device| device.offset);
    *lock(&LAST) = Some((at.shifted(-late), period));
    IS_ASKED.store(false, Ordering::SeqCst);
}
