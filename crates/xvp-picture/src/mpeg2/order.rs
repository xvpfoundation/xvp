//! Which picture is shown when.
//!
//! A packet brings one time, and most often a picture. But a picture that others need comes
//! before them and is shown after them, and the two fields of a picture can come in two
//! packets. Some files give the times in the order of the packets and some in the order of
//! the pictures. Taking the earliest time that is left is right for both.

use super::{Fields, Shown};
use crate::Picture;
use std::collections::VecDeque;
use std::sync::Arc;

/// A picture that only needs a time.
pub(super) struct Ready {
    pub picture: Arc<Picture>,
    pub damaged: bool,
    pub fields: Fields,
}

/// Pictures on their way out.
#[derive(Default)]
pub(super) struct Order {
    /// Times of packets whose picture is not out yet.
    times: Vec<i64>,
    /// A picture that is shown after those that need it.
    waiting: Option<Ready>,
    out: VecDeque<Shown>,
}

impl Order {
    /// A packet begins.
    pub fn begin(&mut self, time: i64) {
        self.times.push(time);
    }

    /// The packet is over. Only a picture that still waits keeps a time, and one that still
    /// lacks its second field. A packet without a picture would make all that follow late.
    pub fn end(&mut self, time: i64, is_open: bool) {
        let wanted = usize::from(self.waiting.is_some()) + usize::from(is_open);
        if self.times.len() > wanted
            && let Some(at) = self.times.iter().position(|&own| own == time)
        {
            self.times.swap_remove(at);
        }
    }

    /// The next picture.
    pub fn next(&mut self) -> Option<Shown> {
        self.out.pop_front()
    }

    /// Take the earliest time that no picture has yet. Without a picture for it, the one
    /// before stays for longer.
    pub fn skip(&mut self) -> Option<i64> {
        let times = self.times.iter().enumerate();
        let (at, _) = times.min_by_key(|(_, time)| **time)?;
        Some(self.times.swap_remove(at))
    }

    /// Show a picture now.
    pub fn show(&mut self, ready: Ready) {
        if let Some(time) = self.skip() {
            self.out.push_back(Shown {
                time,
                picture: ready.picture,
                damaged: ready.damaged,
                fields: ready.fields,
            });
        }
    }

    /// Show a picture once the next one of its kind comes.
    pub fn wait(&mut self, ready: Ready) {
        self.release();
        self.waiting = Some(ready);
    }

    /// Nothing is left that has to be shown before the one that waits.
    pub fn release(&mut self) {
        if let Some(ready) = self.waiting.take() {
            self.show(ready);
        }
    }

    /// There are no more packets.
    pub fn finish(&mut self) {
        self.release();
        self.times.clear();
    }
}
