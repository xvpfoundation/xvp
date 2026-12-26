//! What the device can decode, for all players.
//!
//! Kotlin asks the system for this once, on a thread of its own, because it takes as long as
//! a small download. Whoever needs it before that has to wait.

use crate::{bell::lock, choice, wire::device::Device};
use std::{
    sync::{Condvar, Mutex, OnceLock, PoisonError},
    time::Duration,
};

static DEVICE: OnceLock<Device> = OnceLock::new();
static IS_HERE: Mutex<()> = Mutex::new(());
static ARRIVED: Condvar = Condvar::new();

/// Remember what Kotlin has found out. False if the message is damaged.
pub fn learn(message: &[u8]) -> bool {
    let Some(device) = Device::read(message) else {
        return false;
    };
    let _here = lock(&IS_HERE);
    // Only the first one counts, since others can use it already.
    let _ = DEVICE.set(device);
    ARRIVED.notify_all();
    true
}

/// The device, if it is known already.
pub fn device() -> Option<&'static Device> {
    DEVICE.get()
}

/// The device, as soon as it is known. None if that takes too long.
pub fn wait() -> Option<&'static Device> {
    const PATIENCE: Duration = Duration::from_secs(5);
    let here = lock(&IS_HERE);
    let result = ARRIVED.wait_timeout_while(here, PATIENCE, |()| DEVICE.get().is_none());
    drop(result.unwrap_or_else(PoisonError::into_inner));
    device()
}

/// Whether a decoder can go from one window to another while it runs.
pub fn can_move() -> bool {
    device().is_none_or(choice::can_move)
}
