//! Captions that the picture carries.

use crate::captions::CaptionTimeline;
use js_sys::Uint8Array;
use std::{borrow::Cow, cell::RefCell, rc::Rc};
use wasm_bindgen::prelude::*;
use xvp_core::{captions::carried::Carried, engine::Inside};

pub(super) type Captions = Rc<RefCell<Carried<Uint8Array>>>;

/// A segment comes into the memory of the module only if it is read.
pub(super) fn reader() -> Captions {
    Rc::new(RefCell::new(Carried::new(|bytes, limit| {
        let fits = bytes.length() as usize <= limit;
        Cow::Owned(if fits { bytes.to_vec() } else { Vec::new() })
    })))
}

/// One service to choose. A paused viewer can change languages without another
/// download.
#[wasm_bindgen]
pub struct BroadcastText {
    pub(super) captions: Captions,
    pub(super) inside: Inside,
}

#[wasm_bindgen]
impl BroadcastText {
    /// The name of the service in the source. Languages and menus can change.
    pub fn instream_id(&self) -> String {
        self.inside.service.instream_id()
    }

    /// Everything known so far. Build it again after the video changes.
    pub fn snapshot(&self) -> CaptionTimeline {
        CaptionTimeline::from_cues(self.captions.borrow().cues(self.inside))
    }
}
