//! One opt-in challenge per worker. Only the request thread waits. The UI
//! sees an HTTP status, never a URL supplied by an untrusted manifest.
use std::{
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Renewal {
    requested: AtomicBool,
    pending: Mutex<Option<(bool, SyncSender<()>)>>,
    header: OnceLock<String>,
}

impl Renewal {
    #[cfg(test)]
    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    pub fn header(&self) -> Option<&str> {
        self.header.get().map(String::as_str)
    }

    pub fn request(&self, cancelled: &AtomicBool, timeout: Duration) -> bool {
        if self.requested.swap(true, Ordering::AcqRel) {
            return false;
        }
        let (send, receive) = sync_channel(1);
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some((false, send));
        let end = Instant::now() + timeout;
        while !cancelled.load(Ordering::Acquire) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match receive.recv_timeout(left.min(Duration::from_millis(25))) {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                _ => return self.header().is_some(),
            }
        }
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        false
    }

    pub fn poll(&self) -> bool {
        let mut slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_mut()
            .is_some_and(|(sent, _)| !std::mem::replace(sent, true))
    }

    pub fn answer(&self, token: &[u8]) -> bool {
        let mut slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*slot, Some((true, _))) {
            return false;
        }
        let Some((_, send)) = slot.take() else {
            return false;
        };
        if !xvp_core::source::valid_bearer(token) {
            return false;
        }
        let Ok(value) = std::str::from_utf8(token) else {
            return false;
        };
        self.header.set(format!("Bearer {value}")).is_ok() && send.try_send(()).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn one_answer_without_late_or_duplicate_delivery() {
        for token in [b"new-token".as_slice(), b"", b"bad\r\n"] {
            let renewal = Renewal::default();
            let cancelled = AtomicBool::new(false);
            thread::scope(|scope| {
                assert!(!renewal.answer(token));
                let task = scope.spawn(|| renewal.request(&cancelled, Duration::from_secs(2)));
                let deadline = Instant::now() + Duration::from_secs(1);
                while !renewal.poll() {
                    assert!(Instant::now() < deadline);
                    thread::yield_now();
                }
                assert!(!renewal.poll());
                let valid = token == b"new-token";
                assert_eq!(renewal.answer(token), valid);
                assert_eq!(task.join().unwrap(), valid);
                assert_eq!(renewal.header(), valid.then_some("Bearer new-token"));
                assert!(!renewal.answer(b"other"));
                assert!(!renewal.request(&cancelled, Duration::ZERO));
            });
        }
    }

    #[test]
    fn expired_or_cancelled_requests_cannot_publish() {
        for cancelled in [false, true] {
            let renewal = Renewal::default();
            assert!(!renewal.request(&AtomicBool::new(cancelled), Duration::from_millis(10)));
            assert!(!renewal.poll());
            assert!(!renewal.answer(b"late"));
            assert!(renewal.header().is_none());
        }
    }
}
