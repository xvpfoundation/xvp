//! Who uses a window.
//!
//! A window takes pictures from one decoder at a time, and Android takes the window away as
//! soon as the app says that nobody uses it any more. So whoever gives pictures to a window
//! has a seat there, and others can wait until it is free. All players of the app count,
//! because a list can pass its window from one of them to the next.

use crate::{bell::lock, ndk::Window};
use std::{
    sync::{Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Which windows are used, and the number of the player that does.
static SEATS: Mutex<Vec<(Window, i64)>> = Mutex::new(Vec::new());
static LEFT: Condvar = Condvar::new();

/// Wait until nobody uses this window, or only not this player, but not longer than this.
/// Then do something before anybody else can.
fn free<T>(
    window: &Window,
    player: Option<i64>,
    most: Duration,
    then: impl FnOnce(&mut Vec<(Window, i64)>) -> T,
) -> Option<T> {
    let start = Instant::now();
    let is_used = |(used, by): &(Window, i64)| used == window && player.is_none_or(|it| it == *by);
    let mut seats = lock(&SEATS);
    while seats.iter().any(is_used) {
        let left = most.checked_sub(start.elapsed())?;
        let result = LEFT.wait_timeout(seats, left);
        seats = result.unwrap_or_else(PoisonError::into_inner).0;
    }
    Some(then(&mut seats))
}

/// Wait until nobody uses this window, but not longer than this. False if somebody still
/// does. If only one player matters, others can have it.
pub fn is_free(window: &Window, player: Option<i64>, most: Duration) -> bool {
    free(window, player, most, |_| ()).is_some()
}

/// The right of a player to use a window. Give it back after the decoder has let go of the
/// window.
#[derive(Debug)]
pub struct Seat(Window);

impl Seat {
    /// Take it, once the one before has left. None if that takes longer than this.
    pub fn take(window: &Window, player: i64, most: Duration) -> Option<Self> {
        free(window, None, most, |seats| {
            seats.push((window.clone(), player));
            Self(window.clone())
        })
    }

    /// The window.
    pub fn window(&self) -> &Window {
        &self.0
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut seats = lock(&SEATS);
        if let Some(at) = seats.iter().position(|(window, _)| *window == self.0) {
            seats.swap_remove(at);
        }
        LEFT.notify_all();
    }
}
