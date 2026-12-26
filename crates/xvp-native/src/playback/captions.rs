//! Captions that the picture carries.

use std::{borrow::Cow, sync::Arc};
use xvp_core::captions::carried::Carried;

pub(super) type Captions = Carried<Arc<Vec<u8>>>;

pub(super) fn reader() -> Captions {
    Carried::new(|bytes, limit| {
        let fits = bytes.len() <= limit;
        Cow::Borrowed(if fits { bytes } else { &[] })
    })
}

#[cfg(test)]
mod tests;
