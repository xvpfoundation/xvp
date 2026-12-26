//! Captions that the segments of the picture carry.

use super::{
    Cue,
    broadcast::{Broadcast, Group, Interval},
};
use crate::{
    engine::{Inside, Quality, Subtitle},
    time::Time,
};
use std::{borrow::Cow, collections::HashMap};

const MAX_SETUP: usize = 2 * 1024 * 1024;
const MAX_SEGMENT: usize = 16 * 1024 * 1024;

/// Where a segment of the picture was given to the output.
#[derive(Clone, Copy)]
pub struct Given {
    /// The setup that decodes it, unless it brings its own.
    pub setup: Option<u32>,
    /// Changes where the times of the media begin again.
    pub recording: u64,
    /// What places the times of the media on the timeline.
    pub shift: Time,
    /// The stretch of the timeline that it covers.
    pub span: (Time, Time),
}

/// A segment that was asked for, and its bytes once they are here.
struct Wanted<B> {
    quality: usize,
    bytes: Option<B>,
}

/// Lends the bytes, or none of them if there are more than this.
pub type Lend<B> = for<'a> fn(&'a B, usize) -> Cow<'a, [u8]>;

/// Reads captions from the segments that the output takes. A segment arrives and
/// is given in any order. The platform keeps the bytes in its own way.
pub struct Carried<B> {
    lend: Lend<B>,
    state: Broadcast,
    /// The services of every group, once a stream has any.
    groups: Vec<Group>,
    /// The group of every quality of the picture.
    qualities: Vec<Option<usize>>,
    setups: HashMap<u32, B>,
    setup: Option<u32>,
    /// Segments that were asked for.
    here: HashMap<u32, Wanted<B>>,
    given: HashMap<u32, Given>,
}

impl<B: Clone> Carried<B> {
    /// Nothing is known, and no media is kept until there are services.
    pub fn new(lend: Lend<B>) -> Self {
        Self {
            lend,
            state: Broadcast::default(),
            groups: Vec::new(),
            qualities: Vec::new(),
            setups: HashMap::new(),
            setup: None,
            here: HashMap::new(),
            given: HashMap::new(),
        }
    }

    /// The qualities of the picture, which can differ in their services.
    pub fn announce(&mut self, qualities: &[Quality]) {
        self.qualities = qualities.iter().map(|quality| quality.captions).collect();
    }

    /// Prepare to read these services.
    pub fn list(&mut self, subtitles: &[Subtitle]) {
        let inside = || subtitles.iter().filter_map(|subtitle| subtitle.inside);
        let count = inside().map(|inside| inside.group + 1).max().unwrap_or(0);
        self.groups = (0..count)
            .map(|group| {
                let services = inside().filter(|inside| inside.group == group);
                Group::new(group + 1, services.map(|inside| inside.service))
            })
            .collect();
    }

    /// Everything known so far of one service.
    pub fn cues(&self, Inside { group, service }: Inside) -> Vec<Cue> {
        self.state.cues(group + 1, service)
    }

    /// A setup arrived.
    pub fn setup(&mut self, id: u32, bytes: &B) {
        if !self.groups.is_empty() {
            self.setups.insert(id, bytes.clone());
        }
    }

    /// A segment was asked for.
    pub fn expect(&mut self, id: u32, quality: usize) {
        if !self.groups.is_empty() {
            let bytes = None;
            self.here.insert(id, Wanted { quality, bytes });
        }
    }

    /// The output let go of a segment or a setup, or it does not come.
    pub fn forget(&mut self, id: u32) {
        self.setups.remove(&id);
        self.here.remove(&id);
        self.given.remove(&id);
    }

    /// A segment arrived. True if there may be new captions.
    pub fn arrived(&mut self, id: u32, bytes: &B) -> bool {
        let Some(wanted) = self.here.get_mut(&id) else {
            return false;
        };
        wanted.bytes = Some(bytes.clone());
        self.decode(id)
    }

    /// The output got a segment. True if there may be new captions.
    pub fn give(&mut self, id: u32, given: Given) -> bool {
        self.here.contains_key(&id) && {
            self.given.insert(id, given);
            self.decode(id)
        }
    }

    fn decode(&mut self, id: u32) -> bool {
        let (Some(&given), Some(wanted)) = (self.given.get(&id), self.here.get_mut(&id)) else {
            return false;
        };
        let (Some(bytes), quality) = (wanted.bytes.take(), wanted.quality) else {
            return false;
        };
        self.here.remove(&id);
        self.given.remove(&id);
        let group = self.qualities.get(quality).copied().flatten();
        let group = group.and_then(|group| self.groups.get(group).copied());
        let group = group.unwrap_or_default();
        if given.setup != self.setup
            && let Some(setup) = given.setup.and_then(|id| self.setups.get(&id))
        {
            self.state.init(&(self.lend)(setup, MAX_SETUP));
        }
        self.setup = given.setup;
        let (start, end) = given.span;
        let interval = Interval {
            group,
            epoch: given.recording,
            start: start.as_seconds(),
            end: end.as_seconds(),
            offset: given.shift.as_seconds(),
            gap: false,
        };
        // Without captions it still ends those before.
        let data = if group.enabled() {
            (self.lend)(&bytes, MAX_SEGMENT)
        } else {
            Cow::default()
        };
        self.state.append(interval, &data, given.setup.is_none());
        true
    }

    /// The output is empty again. True if there were captions.
    pub fn flush(&mut self) -> bool {
        self.given.clear();
        self.state.seek();
        self.setup = None;
        !self.groups.is_empty()
    }
}
