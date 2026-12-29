//! Caption memories belong to a sequence of pictures, not to the current
//! menu choice. Keep changes from all advertised services so a paused switch
//! or a seek within already appended video needs no extra source requests.

use super::{Cue, cea_video, cea608, cea708};
use crate::order::within;
use std::collections::VecDeque;

/// A closed-caption service carried in the video elementary stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// Line 21 channel, CC1 through CC4.
    Analog(u8),
    /// DTVCC service, SERVICE1 through SERVICE63.
    Digital(u8),
}

impl Service {
    /// Parse the INSTREAM-ID of an HLS closed-caption rendition.
    pub fn parse(id: &str) -> Option<Self> {
        fn number(s: &str, max: u8) -> Option<u8> {
            if s.starts_with('0') || !s.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            s.parse().ok().filter(|n| (1..=max).contains(n))
        }
        if let Some(cc) = id.strip_prefix("CC") {
            Some(Self::Analog(number(cc, 4)?))
        } else {
            Some(Self::Digital(number(id.strip_prefix("SERVICE")?, 63)?))
        }
    }

    /// HLS INSTREAM-ID, independent of the localized language and label.
    pub fn instream_id(self) -> String {
        match self {
            Self::Analog(channel) => format!("CC{channel}"),
            Self::Digital(service) => format!("SERVICE{service}"),
        }
    }

    /// The matching codec name for the subtitle menu.
    pub fn codec(self) -> &'static str {
        match self {
            Self::Analog(_) => "cea608",
            Self::Digital(_) => "cea708",
        }
    }
}

/// One rendition group's advertised channel and service masks.
#[derive(Clone, Copy, Default)]
pub struct Group {
    id: usize,
    analog: u8,
    digital: u64,
}

impl Group {
    /// A unique nonzero index within this master playlist.
    pub fn new(id: usize, services: impl Iterator<Item = Service>) -> Self {
        let mut group = Self {
            id,
            ..Self::default()
        };
        for service in services {
            match service {
                Service::Analog(n @ 1..=4) => group.analog |= 1 << n,
                Service::Digital(n @ 1..=63) => group.digital |= 1 << n,
                _ => {}
            }
        }
        group
    }

    /// Whether this rendition can have caption data.
    pub fn enabled(self) -> bool {
        self.analog != 0 || self.digital != 0
    }
}

/// Clock information for a successfully appended piece of video.
pub struct Interval {
    /// Caption identities can change across variants.
    pub group: Group,
    /// HLS discontinuity sequence.
    pub epoch: u64,
    /// First second of the interval on the presentation clock.
    pub start: f64,
    /// End of the interval on the presentation clock.
    pub end: f64,
    /// SourceBuffer timestamp offset in seconds.
    pub offset: f64,
    /// Missing media breaks the continuity of the display memories.
    pub gap: bool,
}

struct Change {
    time: f64,
    target: Option<(usize, Service)>,
    text: String,
    rows: Vec<cea608::Rows>,
}

#[derive(Default)]
struct Screens {
    analog: cea608::Decoder,
    digital: cea708::Decoder,
}

/// Decode A/53 triplets from pictures already in presentation order.
/// Consume preroll without publishing it, then take the latest display
/// of each changed service when a picture actually reaches the queue.
#[derive(Default)]
pub struct FrameCaptions {
    screens: Screens,
    analog: u8,
    digital: u64,
    published: bool,
}

impl FrameCaptions {
    /// Each input block holds complete cc_data triplets, including the
    /// valid bit, type and parity. One DTVCC packet may span several frames.
    pub fn push(&mut self, data: &[u8]) {
        if data.len() > 3 * 256 || !data.len().is_multiple_of(3) {
            *self = Self::default();
            return;
        }
        for &[header, a, b] in data.as_chunks::<3>().0 {
            if header & 0xfc != 0xfc {
                continue;
            }
            let kind = header & 3;
            if kind < 2 {
                let channel = self.screens.analog.push(kind, a, b);
                if channel != 0 {
                    self.analog |= 1 << channel;
                }
            } else {
                self.digital |= self.screens.digital.push(kind, a, b);
            }
        }
    }

    /// True at a new decoder boundary, where previous services must clear.
    /// Empty strings explicitly erase a single service.
    pub fn take(&mut self, mut change: impl FnMut(Service, String)) -> bool {
        while self.analog != 0 {
            let n = self.analog.trailing_zeros() as u8;
            self.analog &= self.analog - 1;
            change(Service::Analog(n), self.screens.analog.text(n));
        }
        while self.digital != 0 {
            let n = self.digital.trailing_zeros() as u8;
            self.digital &= self.digital - 1;
            change(Service::Digital(n), self.screens.digital.text(n));
        }
        !std::mem::replace(&mut self.published, true)
    }
}

// A caption may remain on screen for many silent segments. Keep the recent
// control bytes, including incomplete DTVCC packets and hidden 608 text, so
// revisiting those segments does not require fetching more video.
struct Preroll {
    key: (usize, u64),
    start: f64,
    end: f64,
    gap: bool,
    units: Vec<[u8; 3]>,
}

// Playback runs on across a shorter hole. Sound and picture of a transport stream
// start a little apart in every segment, so its segments never meet exactly.
const ALIGNED: f64 = 0.1;
const MAX_PREROLL_UNITS: usize = 8192;
const MAX_PREROLL_SEGMENTS: usize = 128;

/// A bounded, presentation-ordered history shared by every menu choice.
/// A missing change is different from an explicit erase. A reset terminates
/// all visible cues, including those from services absent in the next group.
#[derive(Default)]
pub struct Broadcast {
    video: cea_video::Reader,
    screens: Option<Box<Screens>>,
    history: VecDeque<Change>,
    bytes: usize,
    active: Option<(usize, u64)>,
    edge: f64,
    recent: VecDeque<Preroll>,
    seeking: bool,
}

impl Broadcast {
    /// Replace the initialization section for a mapped MP4 rendition.
    pub fn init(&mut self, data: &[u8]) {
        self.video.init(data);
    }

    /// Drop the old presentation and keep only bounded decoder input for
    /// a possible return to a previously visited part of this source.
    pub fn seek(&mut self) {
        *self = Self {
            recent: std::mem::take(&mut self.recent),
            seeking: true,
            ..Self::default()
        };
    }

    fn preroll(&self, key: (usize, u64), start: f64) -> Vec<(f64, [u8; 3])> {
        let mut edge = start;
        let mut result = Vec::new();
        // Walk from the latest contiguous predecessor. Never replay across
        // a missing interval, even if an older screen is still in memory.
        while let Some(prev) = self
            .recent
            .iter()
            .rev()
            .find(|p| p.key == key && p.start < edge && (p.end - edge).abs() < ALIGNED)
        {
            result.extend(prev.units.iter().rev().map(|&unit| (start, unit)));
            edge = prev.start;
            if prev.gap {
                break;
            }
        }
        result.reverse();
        result
    }

    fn record(
        &mut self,
        time: f64,
        target: Option<(usize, Service)>,
        text: String,
        rows: Vec<cea608::Rows>,
    ) {
        self.bytes += text.len() + size_of_val(rows.as_slice());
        self.history.push_back(Change {
            time,
            target,
            text,
            rows,
        });
        while self.history.len() > 8192 || self.bytes > super::MAX_BYTES {
            let Some(old) = self.history.pop_front() else {
                break;
            };
            self.bytes -= old.text.len() + size_of_val(old.rows.as_slice());
        }
    }

    fn reset(&mut self, at: f64) {
        if self.active.take().is_some() {
            self.record(at, None, String::new(), Vec::new());
        }
        self.screens = None;
    }

    /// Consume clear MP4 media on its original clock. A conversion from
    /// transport stream carries its own initialization section. Malformed
    /// or missing caption metadata never rejects an audio/video append.
    pub fn append(&mut self, interval: Interval, data: &[u8], self_contained: bool) {
        let packets = if interval.group.enabled() && !data.is_empty() {
            if self_contained {
                self.init(data);
            }
            self.video.read(data)
        } else {
            None
        };
        self.apply(interval, packets);
    }

    fn apply(&mut self, span: Interval, packets: Option<Vec<(f64, [u8; 3])>>) {
        let Interval {
            group,
            epoch,
            start,
            end,
            offset,
            gap,
        } = span;
        let seeking = std::mem::take(&mut self.seeking);
        if ![start, end, offset].iter().all(|x| x.is_finite()) || end <= start {
            self.reset(self.edge);
            return;
        }
        let key = (group.id, epoch);
        if gap || self.active != Some(key) || (start - self.edge).abs() >= ALIGNED {
            self.reset(start.min(self.edge));
        }
        self.edge = end;
        self.recent.retain(|p| {
            (p.start < start && p.end < start + ALIGNED) || (p.end > end && p.start > end - ALIGNED)
        });
        let Some(packets) = packets else {
            self.reset(start);
            return;
        };
        self.active = Some(key);
        let prior = if seeking && !gap {
            self.preroll(key, start)
        } else {
            Vec::new()
        };
        // An adversarial stream must not force a full caption grid snapshot
        // per byte or expand a small number of control packets without limit.
        let mut changes = 1024usize;
        let mut budget = super::MAX_BYTES;
        let mut units = Vec::new();
        let batches = packets
            .chunk_by(|a, b| a.0 == b.0)
            .map(|p| (p[0].0 + offset, p, packets.len() <= MAX_PREROLL_UNITS));
        let restored = (!prior.is_empty()).then_some((start, prior.as_slice(), false));
        for (time, batch, remember) in restored.into_iter().chain(batches) {
            if !time.is_finite() || time < start - 0.5 || time > end + 0.5 {
                continue;
            }
            let time = within(time, start, end);
            if remember {
                units.extend(batch.iter().map(|p| p.1));
            }
            let screens = self.screens.get_or_insert_with(Default::default);
            let (mut cc, mut dtv) = (0u8, 0u64);
            for &(_, [kind, a, b]) in batch {
                match kind {
                    0 | 1 if group.analog != 0 => cc |= 1 << screens.analog.push(kind, a, b),
                    2 | 3 if group.digital != 0 => dtv |= screens.digital.push(kind, a, b),
                    _ => {}
                }
            }
            cc &= group.analog;
            dtv &= group.digital;
            while cc != 0 || dtv != 0 {
                if changes == 0 || budget == 0 {
                    self.reset(time);
                    return;
                }
                let Some(screens) = &self.screens else { return };
                let mut rows = Vec::new();
                let (service, text) = if cc != 0 {
                    let n = cc.trailing_zeros() as u8;
                    cc &= cc - 1;
                    (Service::Analog(n), screens.analog.read(n, &mut rows))
                } else {
                    let n = dtv.trailing_zeros() as u8;
                    dtv &= dtv - 1;
                    (Service::Digital(n), screens.digital.text(n))
                };
                changes -= 1;
                budget = budget.saturating_sub(text.len());
                self.record(time, Some((group.id, service)), text, rows);
            }
        }
        if packets.len() <= MAX_PREROLL_UNITS {
            let mut count = self.recent.iter().map(|p| p.units.len()).sum::<usize>() + units.len();
            while self.recent.len() >= MAX_PREROLL_SEGMENTS || count > MAX_PREROLL_UNITS {
                let Some(old) = self.recent.pop_front() else {
                    break;
                };
                count -= old.units.len();
            }
            self.recent.push_back(Preroll {
                key,
                start,
                end,
                gap,
                units,
            });
        }
    }

    /// Build a plain-text view for one service without replaying control
    /// codes. Identical consecutive screens are one continuous cue.
    pub fn cues(&self, group: usize, service: Service) -> Vec<Cue> {
        let mut cues = Vec::<Cue>::new();
        let mut previous: Option<&Change> = None;
        let mut visible = 0;
        for event in &self.history {
            if event.target.is_some_and(|id| id != (group, service)) {
                continue;
            }
            if previous.is_some_and(|p| p.text == event.text && p.rows == event.rows) {
                continue;
            }
            previous = Some(event);
            for cue in &mut cues[visible..] {
                cue.end = event.time;
            }
            visible = cues.len();
            let mut add = |text: &str, placement| {
                cues.push(Cue {
                    start: event.time,
                    end: self.edge,
                    text: text.to_owned(),
                    styles: Vec::new(),
                    placement,
                    appearance: None,
                    picture: None,
                })
            };
            if event.rows.is_empty() && !event.text.is_empty() {
                add(&event.text, None);
            }
            let mut from = 0;
            for rows in &event.rows {
                let end = usize::from(rows.end);
                add(&event.text[from..end], Some(rows.placement()));
                from = end + 1;
            }
        }
        cues.retain(|c| c.start < c.end);
        cues
    }
}

/// Caption services discovered while the file reader hands pictures to a decoder.
/// Keep only the caption bytes, never the pictures. Decode in presentation order.
#[derive(Default)]
pub struct FileCaptions {
    state: Broadcast,
    services: Vec<Service>,
    pending: Vec<(f64, [u8; 3])>,
    through: f64,
    replay: Option<f64>,
}

impl FileCaptions {
    /// A seek empties the decoder, but keeps track numbers stable.
    pub fn seek(&mut self) {
        self.state = Broadcast::default();
        self.through = 0.;
        self.replay = None;
        self.discard_pending();
    }

    /// Discard an incomplete scan without losing the commands that arrived
    /// concurrently from the new playback position.
    pub fn skip_gap(&mut self, time: f64) {
        let mut pending = std::mem::take(&mut self.pending);
        self.seek();
        pending.retain(|(at, _)| *at >= time);
        self.pending = pending;
    }

    /// Is the caption screen at this moment still known?
    pub fn covers(&self, time: f64) -> bool {
        time <= self.through && self.state.history.front().is_some_and(|c| c.time <= time)
    }

    /// Resume scanning a forward gap after the last complete screen. Earlier
    /// pictures at the preceding key frame must not repeat a paint command.
    pub fn resume_at(&self, time: f64) -> f64 {
        if time > self.through {
            self.through
        } else {
            0.
        }
    }

    /// Do not apply a second copy of a command when the picture reader
    /// restarts at a key frame in a range we have already seen.
    pub fn revisit(&mut self, time: f64) {
        if self.covers(time) {
            self.discard_pending();
            self.replay = Some(self.through);
        } else {
            self.seek();
        }
    }

    /// When returning inside the known history, only the unshown pictures go away.
    pub fn discard_pending(&mut self) {
        self.pending.clear();
    }

    /// Take one demultiplexed picture or QuickTime closed-caption sample.
    pub fn push(&mut self, codec: &str, config: &[u8], data: &[u8], time: f64) {
        if !time.is_finite() || data.len() > 16 << 20 || self.replay.is_some_and(|end| time <= end)
        {
            return;
        }
        let units = cea_video::picture(codec, config, data, time);
        if units.len() + self.pending.len() <= MAX_PREROLL_UNITS {
            self.pending.extend(units);
        }
    }

    /// Apply all complete screens up to a decode watermark. A B picture can
    /// still arrive before a reference picture that was handed over first.
    pub fn advance(&mut self, through: f64) -> bool {
        // Infinity flushes the queue. It cannot certify an unseen range.
        if through.is_finite() {
            self.through = self.through.max(through);
        }
        if self.pending.is_empty() {
            return false;
        }
        crate::order::sort_by_key(&mut self.pending, |p| crate::order::rank(p.0));
        let count = self.pending.partition_point(|p| p.0 <= through);
        if count == 0 {
            return false;
        }
        let units: Vec<_> = self.pending.drain(..count).collect();
        self.through = self.through.max(units[count - 1].0);
        let start = self.state.edge;
        let end = (units[count - 1].0 + 0.000001).max(start + 0.000001);
        let span = Interval {
            group: Group {
                id: 1,
                analog: 0x1e,
                digital: !1,
            },
            epoch: 0,
            start,
            end,
            offset: 0.,
            gap: false,
        };
        self.state.apply(span, Some(units));
        let mut changed = false;
        for change in self
            .state
            .history
            .iter()
            .rev()
            .take_while(|c| c.time >= start)
        {
            changed = true;
            if let Some((_, service)) = change.target
                && !change.text.is_empty()
                && !self.services.contains(&service)
            {
                self.services.push(service);
            }
        }
        changed
    }

    /// Services that have shown text, in order of discovery.
    pub fn services(&self) -> &[Service] {
        &self.services
    }

    /// What has appeared so far. A screen stays until an erase or a new one.
    pub fn cues(&self, service: Service) -> Vec<Cue> {
        let mut cues = self.state.cues(1, service);
        for cue in cues
            .iter_mut()
            .rev()
            .take_while(|c| c.end == self.state.edge)
        {
            cue.end = f64::INFINITY;
        }
        cues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CC1: Service = Service::Analog(1);

    fn span(start: f64) -> Interval {
        Interval {
            group: Group::new(1, [CC1].into_iter()),
            epoch: 1,
            start,
            end: start + 2.,
            offset: -10.,
            gap: false,
        }
    }

    fn pair(time: f64, a: u8, b: u8) -> (f64, [u8; 3]) {
        let odd = |x: u8| x | (((x.count_ones() + 1) & 1) as u8) << 7;
        (time + 10., [0, odd(a), odd(b)])
    }

    fn paint() -> Vec<(f64, [u8; 3])> {
        vec![
            pair(0.5, 0x14, 0x29),
            pair(0.5, b'B', b'o'),
            pair(0.5, b'a', b't'),
        ]
    }

    #[test]
    fn file_captions_wait_for_earlier_pictures_and_drop_unshown_ones_on_seek() {
        let mut cc = FileCaptions::default();
        let write = b"\0\0\x01\xb2GA94\x03\x42\xff\xfc\x94\x29\xfc\xc8\xe9\xff";
        let erase = b"\0\0\x01\xb2GA94\x03\x41\xff\xfc\x94\x2c\xff";
        cc.push("mpeg2video", &[], erase, 4.);
        assert!(!cc.advance(1.));
        cc.push("mpeg2video", &[], write, 2.);
        assert!(cc.advance(2.));
        // The erase at four is still pending. Only the first two seconds are known.
        assert_eq!(cc.resume_at(40.), 2.);
        assert_eq!(cc.resume_at(4.), 2.);
        assert_eq!(cc.resume_at(2.), 0.);
        assert_eq!(cc.resume_at(1.), 0.);
        cc.discard_pending();
        cc.push("mpeg2video", &[], erase, f64::NAN);
        assert!(!cc.advance(f64::INFINITY));
        let cues = cc.cues(CC1);
        assert_eq!(cues.len(), 1);
        assert_eq!((&*cues[0].text, cues[0].end), ("Hi", f64::INFINITY));
        cc.push("mpeg2video", &[], erase, 5.);
        assert!(cc.advance(5.));
        assert_eq!(cc.cues(CC1)[0].end, 5.);
        cc.revisit(3.);
        cc.push("mpeg2video", &[], write, 2.);
        assert!(!cc.advance(5.));
        assert_eq!(cc.cues(CC1).len(), 1);
        cc.revisit(8.);
        assert_eq!(cc.resume_at(40.), 0.);
        assert!(cc.cues(CC1).is_empty());
        assert_eq!(cc.services(), &[CC1]);
    }

    #[test]
    fn a_failed_scan_preserves_packets_queued_by_playback() {
        let mut cc = FileCaptions::default();
        let write = b"\0\0\x01\xb2GA94\x03\x42\xff\xfc\x94\x29\xfc\xc8\xe9\xff";
        cc.push("mpeg2video", &[], write, 1.);
        assert!(cc.advance(1.));
        cc.push("mpeg2video", &[], write, 40.);
        cc.push("mpeg2video", &[], write, 10.);
        cc.skip_gap(40.);
        assert!(!cc.advance(39.));
        assert!(cc.cues(CC1).is_empty());
        assert!(cc.advance(40.));
        let cues = cc.cues(CC1);
        assert_eq!((&*cues[0].text, cues[0].start), ("Hi", 40.));
    }

    #[test]
    fn a_quicktime_caption_track_keeps_line_21_time_between_samples() {
        let mut cc = FileCaptions::default();
        let sample = b"\0\0\0\x08free\0\0\0\x0ccdat\x94\x29\xc8\xe9";
        cc.push("eia_608", &[], sample, 1.);
        cc.push("c608", &[], b"\0\0\0\x0acdat\x94\x2c", 2.);
        assert!(cc.advance(2.));
        assert_eq!(cc.services(), &[CC1]);
        let cues = cc.cues(CC1);
        assert_eq!(cues.len(), 1);
        assert_eq!((&*cues[0].text, cues[0].end), ("Hi", 2.));
        assert!((cues[0].start - 1.03337).abs() < 0.00001);
        cc.seek();
        for n in 0..sample.len() {
            cc.push("c608", &[], &sample[..n], 3.);
        }
        cc.push("c608", &[], b"\0\0\0\x0dcdat\x94\x29\xc8\xe9x", 4.);
        assert!(!cc.advance(f64::INFINITY));
        assert!(cc.cues(CC1).is_empty());
    }

    #[test]
    fn picture_triplets_coalesce_preroll_clear_and_reject_bad_blocks() {
        let mut cc = FrameCaptions::default();
        for (_, [_, a, b]) in paint() {
            cc.push(&[0xfc, a, b]);
        }
        let mut changes = vec![];
        assert!(cc.take(|id, text| changes.push((id, text))));
        assert_eq!(changes, [(CC1, "Boat".into())]);
        cc.push(&[0xf8, 0x94, 0x2c]);
        assert!(!cc.take(|_, _| panic!("invalid triplet was decoded")));
        let (_, [_, a, b]) = pair(1., 0x14, 0x2c);
        cc.push(&[0xfc, a, b]);
        assert!(!cc.take(|id, text| changes.push((id, text))));
        assert_eq!(changes[1], (CC1, String::new()));
        for invalid in [&[0xfc, 0][..], &[0xfc; 3 * 257]] {
            cc.push(invalid);
            assert!(cc.take(|_, _| panic!("malformed snapshot")));
        }
    }

    #[test]
    fn only_valid_instream_ids_can_select_channels() {
        for service in (1..=4)
            .map(Service::Analog)
            .chain((1..=63).map(Service::Digital))
        {
            assert_eq!(Service::parse(&service.instream_id()), Some(service));
        }
        assert_eq!(Service::parse("CC1"), Some(CC1));
        assert_eq!(Service::parse("SERVICE1"), Some(Service::Digital(1)));
        for id in [
            "CC",
            "CC0",
            "CC01",
            "CC+1",
            "CC5",
            "cc2",
            "SERVICE0",
            "SERVICE01",
            "SERVICE64",
            "SERVICE1 ",
            "SERVICE256",
        ] {
            assert_eq!(Service::parse(id), None, "{id}");
        }
    }

    #[test]
    fn separate_speakers_keep_their_rows_and_columns_in_pop_and_paint_modes() {
        for mode in [0x20, 0x29] {
            let mut cc = Broadcast::default();
            let mut pairs = vec![
                pair(0.5, 0x14, mode),
                pair(0.5, 0x11, 0x40),
                pair(0.5, b'H', b'i'),
                pair(0.5, 0x14, 0x7c),
                pair(0.5, b'O', b'K'),
            ];
            if mode == 0x20 {
                pairs.push(pair(0.5, 0x14, 0x2f));
            }
            pairs.push(pair(1.5, 0x14, 0x2c));
            cc.apply(span(0.), Some(pairs));
            let cues = cc.cues(1, CC1);
            assert_eq!(cues.len(), 2);
            let top = cues[0].placement.unwrap();
            let bottom = cues[1].placement.unwrap();
            assert!(top.y < 0.3 && top.x < 0.25 && bottom.y > 0.7 && bottom.x > 0.75);
            assert_eq!((&*cues[0].text, &*cues[1].text), ("Hi", "OK"));
            assert!(cues.iter().all(|c| (c.start, c.end) == (0.5, 1.5)));
        }
    }

    #[test]
    fn rolling_text_stays_at_its_base_row() {
        let mut cc = Broadcast::default();
        cc.apply(
            span(0.),
            Some(vec![
                pair(0., 0x14, 0x25),
                pair(0., b'O', b'n'),
                pair(1., 0x14, 0x2d),
                pair(1., b'I', b'n'),
            ]),
        );
        let cues = cc.cues(1, CC1);
        assert_eq!(cues[1].text, "On\nIn");
        let at = cues[0].placement.unwrap();
        assert_eq!(at.anchor_y, 1.);
        assert_eq!(cues[1].placement, Some(at));
    }

    #[test]
    fn all_changes_on_one_picture_are_atomic_and_silence_preserves_the_display() {
        let mut cc = Broadcast::default();
        cc.apply(span(0.), Some(paint()));
        cc.apply(span(2.), Some(Vec::new()));
        assert_eq!(cc.cues(1, CC1)[0].end, 4.);
        cc.apply(span(4.), Some(vec![pair(5., 0x14, 0x2c)]));
        let cues = cc.cues(1, CC1);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Boat");
        assert_eq!((cues[0].start, cues[0].end), (0.5, 5.));
        assert!(cc.cues(2, CC1).is_empty());
        assert!(cc.cues(1, Service::Analog(2)).is_empty());
    }

    #[test]
    fn aligned_variant_boundaries_preserve_the_display() {
        let mut cc = Broadcast::default();
        cc.apply(span(0.), Some(paint()));
        cc.apply(span(1.995), Some(Vec::new()));
        assert_eq!(cc.cues(1, CC1)[0].end, 3.995);
    }

    #[test]
    fn segments_that_almost_meet_are_one_piece() {
        let mut state = Broadcast::default();
        state.apply(span(0.), Some(paint()));
        state.apply(span(2.0625), Some(vec![]));
        let cues = state.cues(1, CC1);
        assert_eq!((cues.len(), cues[0].start, cues[0].end), (1, 0.5, 4.0625));
        state.apply(span(4.25), Some(vec![]));
        assert_eq!(state.cues(1, CC1)[0].end, 4.0625, "this hole is visible");
    }

    #[test]
    fn discontinuities_gaps_and_failed_extraction_end_old_cues() {
        for event in 0..5 {
            let mut cc = Broadcast::default();
            cc.apply(span(0.), Some(paint()));
            let mut next = span(2.);
            match event {
                0 => next.epoch += 1,
                1 => next.group = Group::new(2, [CC1].into_iter()),
                2 => next.gap = true,
                3 => next = span(3.),
                _ => {}
            }
            cc.apply(next, (event != 4).then(Vec::new));
            let cues = cc.cues(1, CC1);
            assert_eq!(cues[0].end, 2., "event {event}");
            assert!(cc.screens.is_none());
        }
    }

    #[test]
    fn returning_to_a_silent_span_replays_only_contiguous_known_controls() {
        let mut cc = Broadcast::default();
        cc.apply(span(0.), Some(paint()));
        cc.apply(span(2.), Some(Vec::new()));
        cc.apply(span(4.), Some(vec![pair(5., 0x14, 0x2c)]));
        cc.seek();
        cc.apply(span(30.), Some(Vec::new()));
        assert!(cc.cues(1, CC1).is_empty());
        cc.seek();
        cc.apply(span(4.), Some(vec![pair(5., 0x14, 0x2c)]));
        let cues = cc.cues(1, CC1);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Boat");
        assert_eq!((cues[0].start, cues[0].end), (4., 5.));
        cc.seek();
        cc.apply(span(2.), None);
        cc.seek();
        cc.apply(span(4.), Some(Vec::new()));
        assert!(cc.cues(1, CC1).is_empty());
    }

    #[test]
    fn bound_snapshot_work_per_segment_and_evict_oldest_text_first() {
        let mut cc = Broadcast::default();
        let mut packets = paint();
        packets.extend((1..=2048).map(|i| pair(0.5 + f64::from(i) / 2048., b'A', b'B')));
        cc.apply(span(0.), Some(packets));
        assert!(cc.history.len() <= 1025);
        assert!(cc.screens.is_none());
        assert!(cc.cues(1, CC1).last().unwrap().end < 2.);
        let target = Some((1, CC1));
        cc.record(2., target, "A".repeat(super::super::MAX_BYTES), Vec::new());
        cc.record(3., target, "B".into(), Vec::new());
        assert_eq!(cc.history.len(), 1);
        assert_eq!(cc.bytes, 1);
    }
}
