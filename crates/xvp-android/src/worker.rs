//! Opens and closes what takes long, one thing after the other.
//!
//! A decoder takes a tenth of a second to open, and some take as long to close. The threads
//! that show and play must not wait for that. In a row, the next decoder is only opened once
//! the one before is gone, because many devices have only one.
//!
//! The thread comes when there is something to do, and leaves when there was nothing for a
//! while. So a film that plays has none, however many of these there are.

use crate::bell::lock;
use std::{
    collections::VecDeque,
    ffi::CStr,
    fmt,
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::Duration,
};
use xvp_native::contain;

/// How long the thread stays for the next thing.
const LINGER: Duration = Duration::from_secs(3);

type Job = Box<dyn FnOnce() + Send>;

/// Prepares the thread with this name, runs the work, and tidies up.
pub type Around = fn(&CStr, &dyn Fn());

/// Where to leave something to do.
#[derive(Clone)]
pub struct Tray(Arc<Shared>);

struct Shared {
    name: &'static CStr,
    around: Around,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    /// Whether there is a thread.
    is_manned: bool,
    /// Whether it leaves as soon as there is nothing to do.
    is_over: bool,
}

impl fmt::Debug for Tray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Tray").field(&self.0.name).finish()
    }
}

impl Tray {
    /// An empty one, for a thread with this name.
    pub fn new(name: &'static CStr, around: Around) -> Self {
        Self(Arc::new(Shared {
            name,
            around,
            state: Mutex::default(),
            changed: Condvar::new(),
        }))
    }

    /// Do this after everything that is in the tray already. The thread has the priority of
    /// the one that calls this first.
    pub fn put(&self, job: impl FnOnce() + Send + 'static) {
        let shared = &self.0;
        let mut state = lock(&shared.state);
        state.jobs.push_back(Box::new(job));
        if std::mem::replace(&mut state.is_manned, true) {
            shared.changed.notify_all();
            return;
        }
        drop(state);
        let name = shared.name.to_string_lossy().into_owned();
        let work = {
            let shared = shared.clone();
            move || (shared.around)(shared.name, &|| shared.empty(LINGER))
        };
        if thread::Builder::new().name(name).spawn(work).is_err() {
            // Without a thread, whoever has something to do does it alone.
            shared.empty(Duration::ZERO);
        }
    }

    /// Wait until everything is done, and the thread is gone.
    pub fn finish(&self) {
        let shared = &self.0;
        let mut state = lock(&shared.state);
        state.is_over = true;
        shared.changed.notify_all();
        while state.is_manned {
            let result = shared.changed.wait(state);
            state = result.unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Shared {
    /// Do one thing after the other, until nothing new came for some time.
    fn empty(&self, linger: Duration) {
        let mut state = lock(&self.state);
        loop {
            if let Some(job) = state.jobs.pop_front() {
                // The lock is open while the job runs. One that breaks does not take the
                // others with it.
                drop(state);
                contain(job);
                state = lock(&self.state);
                continue;
            }
            let mut is_late = state.is_over || linger.is_zero();
            if !is_late {
                let result = self.changed.wait_timeout(state, linger);
                let (after, timeout) = result.unwrap_or_else(PoisonError::into_inner);
                (state, is_late) = (after, timeout.timed_out());
            }
            if is_late && state.jobs.is_empty() {
                state.is_manned = false;
                self.changed.notify_all();
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn tray() -> Tray {
        Tray::new(c"worker", |_, work| work())
    }

    #[test]
    fn one_thing_is_done_after_the_other() {
        let (told, heard) = mpsc::channel();
        let tray = tray();
        for number in 0..20 {
            let told = told.clone();
            tray.put(move || {
                if number == 3 {
                    thread::sleep(Duration::from_millis(20));
                }
                told.send(number).unwrap();
            });
        }
        tray.finish();
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), Vec::from_iter(0..20));
        assert!(!lock(&tray.0.state).is_manned);
        // Whoever comes late is served as well.
        tray.put(move || told.send(20).unwrap());
        tray.finish();
        assert_eq!(heard.try_recv(), Ok(20));
    }

    #[test]
    fn a_job_can_leave_another_one() {
        let (told, heard) = mpsc::channel();
        let tray = tray();
        tray.put({
            let tray = tray.clone();
            move || tray.put(move || told.send(1).unwrap())
        });
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(1));
    }

    #[test]
    fn a_job_that_breaks_leaves_the_others_alone() {
        let (told, heard) = mpsc::channel();
        let tray = tray();
        tray.put(|| std::panic::resume_unwind(Box::new(())));
        tray.put(move || told.send(1).unwrap());
        tray.finish();
        assert_eq!(heard.try_recv(), Ok(1));
    }

    #[test]
    fn a_thread_that_leaves_comes_again() {
        let (told, heard) = mpsc::channel();
        let tray = tray();
        for number in 0..50 {
            let told = told.clone();
            tray.put(move || told.send((number, thread::current().id())).unwrap());
            if number % 10 == 9 {
                tray.finish();
                lock(&tray.0.state).is_over = false;
            }
        }
        tray.finish();
        let mut heard: Vec<_> = heard.try_iter().collect();
        assert!(heard.is_sorted_by_key(|(number, _)| *number));
        assert_eq!(heard.len(), 50);
        heard.dedup_by_key(|(_, thread)| *thread);
        assert!(heard.len() >= 5);
    }
}
