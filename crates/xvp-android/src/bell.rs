//! Wakes a thread that has nothing to do.

use std::{
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Lock something. If a thread broke while it had the lock, the others go on with what is
/// there.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One thread sleeps until somebody rings.
#[derive(Debug, Default)]
pub struct Bell {
    has_rung: Mutex<bool>,
    changed: Condvar,
}

impl Bell {
    /// Wake the thread. If it is awake, it will not sleep the next time.
    pub fn ring(&self) {
        let mut has_rung = lock(&self.has_rung);
        if !std::mem::replace(&mut *has_rung, true) {
            self.changed.notify_one();
        }
    }

    /// Sleep until somebody rings, but not longer than this.
    pub fn sleep(&self, most: Option<Duration>) {
        let mut has_rung = lock(&self.has_rung);
        // Nothing says whether it was really the bell, so whoever wakes up has to look
        // around anyway.
        if !*has_rung {
            has_rung = match most {
                Some(most) => {
                    let result = self.changed.wait_timeout(has_rung, most);
                    result.unwrap_or_else(PoisonError::into_inner).0
                }
                None => {
                    let result = self.changed.wait(has_rung);
                    result.unwrap_or_else(PoisonError::into_inner)
                }
            };
        }
        *has_rung = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, thread, time::Instant};

    #[test]
    fn a_bell_that_rang_before_ends_the_next_sleep() {
        let bell = Bell::default();
        bell.ring();
        bell.ring();
        bell.sleep(None);
        let start = Instant::now();
        bell.sleep(Some(Duration::from_millis(20)));
        assert!(start.elapsed() >= Duration::from_millis(15));
    }

    #[test]
    fn a_bell_wakes_another_thread() {
        let bell = Arc::new(Bell::default());
        let sleeper = thread::spawn({
            let bell = bell.clone();
            move || bell.sleep(None)
        });
        thread::sleep(Duration::from_millis(10));
        bell.ring();
        sleeper.join().unwrap();
    }
}
