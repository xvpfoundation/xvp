//! The newest request for a worker thread.

use std::sync::{Condvar, Mutex, MutexGuard};

/// A one-place mailbox from a host to its worker. A request the worker has not
/// taken yet is replaced by the next one, so a worker that was busy serves
/// only the newest. A person dragging a seek bar sends requests far faster
/// than a decoder can serve them, and only the last position matters.
///
/// Either side can close the mailbox. A closed mailbox refuses requests, which
/// tells the host that the worker is gone.
pub struct Latest<T> {
    state: Mutex<State<T>>,
    arrived: Condvar,
}

struct State<T> {
    request: Option<T>,
    closed: bool,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                request: None,
                closed: false,
            }),
            arrived: Condvar::new(),
        }
    }
}

impl<T> Latest<T> {
    // The state is two plain fields that are valid after every statement, so
    // a lock poisoned by a panic elsewhere is safe to keep using.
    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Leave a request, replacing one the worker has not taken. Returns false
    /// when the mailbox is closed.
    pub fn put(&self, request: T) -> bool {
        let replaced = {
            let mut state = self.state();
            if state.closed {
                return false;
            }
            state.request.replace(request)
        };
        self.arrived.notify_one();
        // The replaced request may own a channel. Release it outside the lock.
        drop(replaced);
        true
    }

    /// Wait for a request. Returns `None` once the mailbox is closed.
    pub fn take(&self) -> Option<T> {
        let mut state = self.state();
        loop {
            if state.closed {
                return None;
            }
            if let Some(request) = state.request.take() {
                return Some(request);
            }
            state = self.arrived.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Wait briefly without consuming the next request. A worker can
    /// release cached resources on idle or shutdown before blocking again.
    pub fn pending_within(&self, duration: std::time::Duration) -> bool {
        let (state, _) = self
            .arrived
            .wait_timeout_while(self.state(), duration, |s| !s.closed && s.request.is_none())
            .unwrap_or_else(|e| e.into_inner());
        !state.closed && state.request.is_some()
    }

    /// A request that arrived since the last one was taken, without waiting.
    pub fn newer(&self) -> Option<T> {
        self.newer_if(|_| true)
    }

    /// Take only a request the worker can serve immediately. A mismatch
    /// stays pending. The predicate runs under the mailbox lock.
    pub fn newer_if(&self, matches: impl FnOnce(&T) -> bool) -> Option<T> {
        let mut state = self.state();
        if state.closed {
            return None;
        }
        state.request.take_if(|candidate| matches(candidate))
    }

    /// Refuse further requests, drop a waiting one and wake the worker.
    pub fn close(&self) {
        let waiting = {
            let mut state = self.state();
            state.closed = true;
            state.request.take()
        };
        self.arrived.notify_all();
        drop(waiting);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_cache_miss_preserves_the_latest_request() {
        let mailbox = Latest::default();
        assert!(mailbox.put(3));
        assert_eq!(mailbox.newer_if(|v| *v == 4), None);
        assert_eq!(mailbox.newer_if(|v| *v == 3), Some(3));
        assert_eq!(mailbox.newer(), None);
        assert!(mailbox.put(4));
        assert_eq!(mailbox.newer_if(|v| *v == 3), None);
        assert!(mailbox.put(5));
        assert_eq!(mailbox.newer(), Some(5));
    }

    #[test]
    fn idle_check_does_not_consume_or_reopen_the_mailbox() {
        let mailbox = Latest::default();
        let limit = std::time::Duration::from_millis(1);
        assert!(!mailbox.pending_within(limit));
        assert!(mailbox.put(1));
        assert!(mailbox.pending_within(limit));
        assert!(mailbox.put(2));
        assert_eq!(mailbox.take(), Some(2));
        mailbox.close();
        assert!(!mailbox.pending_within(limit));
    }

    #[test]
    fn a_busy_worker_serves_only_the_newest_request() {
        let mailbox = Latest::default();
        for position in 1..=100 {
            assert!(mailbox.put(position));
        }
        assert_eq!(mailbox.newer(), Some(100));
        assert_eq!(mailbox.newer(), None);
    }

    #[test]
    fn a_waiting_worker_wakes_for_a_request_and_for_closing() {
        let mailbox = Arc::new(Latest::default());
        let worker = {
            let mailbox = mailbox.clone();
            std::thread::spawn(move || (mailbox.take(), mailbox.take()))
        };
        assert!(mailbox.put(7));
        while mailbox.state().request.is_some() {
            std::thread::yield_now();
        }
        mailbox.close();
        assert_eq!(worker.join().ok(), Some((Some(7), None)));
    }

    #[test]
    fn a_closed_mailbox_refuses_requests_and_releases_the_waiting_one() {
        let mailbox = Latest::default();
        let request = Arc::new(());
        assert!(mailbox.put(request.clone()));
        mailbox.close();
        assert_eq!(Arc::strong_count(&request), 1);
        assert!(!mailbox.put(request.clone()));
        assert_eq!(Arc::strong_count(&request), 1);
        assert!(mailbox.newer().is_none());
        assert!(mailbox.take().is_none());
    }
}
