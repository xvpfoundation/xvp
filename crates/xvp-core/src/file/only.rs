//! What a library can leave out.

use std::ops::{Deref, DerefMut};

/// A part of a reader that only a host without another one uses, see
/// [`Host::is_only`](super::Host::is_only). Without the feature `files` there can be none of
/// these. The compiler knows that, so it leaves out all code that works on them.
pub struct Only<T> {
    part: Box<T>,
    #[cfg(not(feature = "files"))]
    _none: std::convert::Infallible,
}

impl<T> Only<T> {
    #[cfg_attr(not(feature = "files"), expect(unreachable_code))]
    pub fn new(part: T) -> Self {
        Self {
            part: Box::new(part),
            #[cfg(not(feature = "files"))]
            _none: unreachable!("no host is the only one"),
        }
    }
}

impl<T> Deref for Only<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.part
    }
}

impl<T> DerefMut for Only<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.part
    }
}
