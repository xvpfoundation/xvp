//! Where a player gets a [`Reader`] from.

use super::Reader;
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

/// A reader that hangs keeps its thread. There are no more of them than this at once, and
/// then a file has to do without one.
const THREADS: usize = 8;

type Make = dyn Fn() -> Option<Box<dyn Reader>> + Send + Sync;
/// Tells the thread of a player that something happened. Any thread may call it.
pub(super) type Ring = Arc<dyn Fn() + Send + Sync>;

/// Readers of somebody else for the files that those of the core do not understand.
///
/// Each file gets one of its own, on a thread that the player starts for it. Several players
/// can share them.
#[derive(Clone)]
pub struct Readers {
    make: Arc<Make>,
    ring: Ring,
    threads: Arc<AtomicUsize>,
}

/// A thread counts for as long as it has one of these.
pub(super) struct Thread(Arc<AtomicUsize>);

impl Drop for Thread {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Readers {
    /// `make` gives a new reader, or nothing if there is none. It may not take long.
    ///
    /// `ring` is called on other threads when a reader found something. Then
    /// [`Player::deadline`](super::Player::deadline) has come, so look at it again. It may
    /// not call the player.
    pub fn new(
        make: impl Fn() -> Option<Box<dyn Reader>> + Send + Sync + 'static,
        ring: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            make: Arc::new(make),
            ring: Arc::new(ring),
            threads: Arc::default(),
        }
    }

    /// A reader, unless too many of them hang.
    pub(super) fn make(&self) -> Option<Box<dyn Reader>> {
        if self.threads.load(Ordering::Relaxed) >= THREADS {
            return None;
        }
        crate::contain(|| (self.make)()).flatten()
    }

    pub(super) fn ring(&self) -> Ring {
        Arc::clone(&self.ring)
    }

    /// What a thread has while it lives.
    pub(super) fn thread(&self) -> Thread {
        self.threads.fetch_add(1, Ordering::Relaxed);
        Thread(Arc::clone(&self.threads))
    }
}

impl fmt::Debug for Readers {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str("Readers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::film::tests::tape::{Count, Deck, Faults};

    #[test]
    fn a_file_gets_a_reader_unless_too_many_threads_hang() {
        let count = Count::default();
        let make = move || Some(Deck::boxed(Faults::default(), &count));
        let readers = Readers::new(make, || ());
        // Those who share them are no threads.
        let others = vec![readers.clone(); 2 * THREADS];
        let mut threads: Vec<_> = others[..THREADS].iter().map(Readers::thread).collect();
        assert!(readers.make().is_none());
        threads.pop();
        assert!(readers.make().is_some());
        // Nobody else goes down with whoever makes them.
        let broken = Readers::new(|| panic!("no reader at all"), || ());
        assert!(broken.make().is_none());
    }
}
