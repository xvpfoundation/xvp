//! Converts a segment of a transport stream while it arrives, for a viewer who waits.
//!
//! These parts are only a beginning. Once all of the segment is here, it is converted as a
//! whole. That counts, and it goes on where the last part ended. So a part that makes no
//! sense is no trouble: nothing comes after it until everything is here.

use super::{
    Lane,
    source::Outbox,
    unpack::{Formats, Past, Setup, unpack},
};
use std::sync::Arc;
use xvp_core::{
    fragment::Header,
    time::Time,
    transmux::{Cut, Cutter},
};

/// A part that starts so much before the last one does not go on where that ended. Its clock
/// began anew, which only shows in a part that has both.
const BACK: Time = Time::from_millis(1_000);

/// The parts of one segment.
pub(super) struct Parts {
    cutter: Cutter,
    /// How many bytes of the segment the cutter has.
    read: usize,
    past: Past,
    /// When the first part starts, and the last one.
    start: Option<Time>,
    last: Option<Time>,
    /// What decodes the last part that had all tracks. Before there is one, nobody knows
    /// which of them starts first.
    setup: Option<Setup>,
    ready: Vec<(Setup, Arc<Vec<u8>>)>,
    /// Whether the rest has to wait for all of the segment.
    over: bool,
}

impl Parts {
    /// The parts of a segment behind this past.
    pub fn new(past: Past) -> Self {
        Self {
            cutter: Cutter::short(),
            read: 0,
            past,
            start: None,
            last: None,
            setup: None,
            ready: Vec::new(),
            over: false,
        }
    }

    /// Take in what is here of the segment by now.
    pub fn read(&mut self, here: &[u8], formats: &mut Formats, out: &mut Outbox) {
        if self.over {
            return;
        }
        self.cutter.push(here.get(self.read..).unwrap_or_default());
        self.read = here.len();
        while !self.over
            && let Some(cut) = self.cutter.take()
        {
            self.over = self.convert(cut, formats, out).is_none();
        }
    }

    fn convert(&mut self, cut: Cut, formats: &mut Formats, out: &mut Outbox) -> Option<()> {
        if cut.apart && self.start.is_some() {
            return None;
        }
        let unpacked = unpack(cut.bytes, None, &self.past).ok()?;
        let origin = unpacked.origin?;
        if self.last.is_some_and(|last| origin + BACK < last) {
            return None;
        }
        self.past = unpacked.past?;
        for bytes in std::iter::once(unpacked.bytes).chain(unpacked.more) {
            let setup = formats.setup(Header::read(&bytes)?, out);
            let lanes = [Lane::Picture, Lane::Sound];
            if lanes.map(|lane| setup.has(lane)) == self.past.tracks() {
                self.setup = Some(setup.clone());
            }
            self.ready.push((setup, Arc::new(bytes)));
        }
        self.start = Some(self.start.map_or(origin, |start| start.min(origin)));
        self.last = Some(origin);
        Some(())
    }

    /// What decodes the segment, once its beginning is here.
    pub fn setup(&self) -> Option<&Setup> {
        self.setup.as_ref()
    }

    /// When the segment starts, once that is certain.
    pub fn start(&self) -> Option<Time> {
        self.start.filter(|_| self.setup.is_some())
    }

    /// The parts that nobody took yet.
    pub fn take(&mut self) -> Vec<(Setup, Arc<Vec<u8>>)> {
        std::mem::take(&mut self.ready)
    }
}
