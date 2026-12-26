//! Event messages of one adaptive connection, in the media or in its manifest.
//! Never interpret a scheme as a URL to fetch. All payloads and labels are
//! untrusted media.
use crate::time::{Time, Timescale};
use std::str;

const ID3: &str = "https://aomedia.org/emsg/ID3";
/// Maximum event box payload, including the version and timing fields.
pub const MAX_BODY: usize = 8192;
/// Longest scheme or value.
const MAX_LABEL: usize = 512;
const LIMIT: usize = 128;

/// An event mapped to the same presentation timeline as the samples around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Event onset, after the SourceBuffer timestamp offset.
    pub start: Time,
    /// Absent if the stream specifies no end.
    pub duration: Option<Time>,
    /// Scheme identifier, never dereferenced.
    pub scheme: String,
    /// Scheme-specific event stream value.
    pub value: String,
    /// Identifier within this event stream.
    pub id: u32,
    /// The message itself, without what describes it.
    pub data: Vec<u8>,
    /// Plain UTF-8 title from an unmodified ID3v2.4 TIT2 frame, when present.
    pub title: Option<String>,
}

fn take<const N: usize>(input: &mut &[u8]) -> Option<[u8; N]> {
    let (a, b) = input.split_at_checked(N)?;
    *input = b;
    a.try_into().ok()
}
fn label<'a>(input: &mut &'a [u8]) -> Option<&'a str> {
    let end = input.iter().take(MAX_LABEL + 1).position(|b| *b == 0)?;
    let value = str::from_utf8(&input[..end]).ok()?;
    *input = &input[end + 1..];
    (!value.chars().any(char::is_control)).then_some(value)
}
/// A scheme or a value from a manifest, if it could be in a box as well.
pub(super) fn is_label(text: &str) -> bool {
    text.len() <= MAX_LABEL && !text.chars().any(char::is_control)
}
/// A stable number for hosts that compare event identities.
pub(super) fn number(name: &[u8]) -> u32 {
    name.iter().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}
fn size(data: [u8; 4]) -> Option<usize> {
    data.iter().try_fold(0usize, |n, &byte| {
        (byte < 128).then_some((n << 7) | usize::from(byte))
    })
}
fn title(mut tag: &[u8]) -> Option<String> {
    if take::<6>(&mut tag)? != *b"ID3\x04\0\0" || size(take(&mut tag)?)? != tag.len() {
        return None;
    }
    let mut found = None;
    for _ in 0..64 {
        if tag.is_empty() || tag[0] == 0 {
            return tag.iter().all(|n| *n == 0).then_some(found).flatten();
        }
        let kind = take::<4>(&mut tag)?;
        if !kind
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return None;
        }
        let length = size(take(&mut tag)?)?;
        let flags = take::<2>(&mut tag)?;
        if length == 0 {
            return None;
        }
        let (body, next) = tag.split_at_checked(length)?;
        tag = next;
        if &kind == b"TIT2" {
            if flags != [0, 0] || body[0] != 3 || found.is_some() {
                return None;
            }
            let text = str::from_utf8(&body[1..]).ok()?.trim_end_matches('\0');
            if text.is_empty() || text.len() > 512 || text.chars().any(char::is_control) {
                return None;
            }
            found = Some(text.to_owned());
        }
    }
    tag.is_empty().then_some(found).flatten()
}

impl Event {
    /// Find the title inside, if this is a tag that can have one.
    pub(super) fn titled(mut self) -> Self {
        self.title = (self.scheme == ID3).then(|| title(&self.data)).flatten();
        self
    }

    /// Whether another one is a copy or a newer version of this. A repeated ID
    /// after a discontinuity can represent a new event at a different time.
    pub fn is_same(&self, other: &Self, tolerance: Time) -> bool {
        self.id == other.id
            && self.scheme == other.scheme
            && self.value == other.value
            && self.start.is_near(other.start, tolerance)
    }

    /// Decode the bounded contents of an emsg box. Ignore unknown versions,
    /// nonzero flags and unrepresentable or negative presentation instants.
    pub fn parse(mut body: &[u8], offset: Time) -> Option<Self> {
        if body.len() > MAX_BODY || take::<4>(&mut body)? != [1, 0, 0, 0] {
            return None;
        }
        let scale = Timescale::new(u32::from_be_bytes(take(&mut body)?))?;
        let ticks = u64::from_be_bytes(take(&mut body)?);
        let start = offset + scale.time(ticks);
        if !scale.covers(ticks) || start < Time::ZERO {
            return None;
        }
        let span = u32::from_be_bytes(take(&mut body)?);
        let id = u32::from_be_bytes(take(&mut body)?);
        let scheme = label(&mut body)?;
        let value = label(&mut body)?;
        if scheme.is_empty() {
            return None;
        }
        let event = Self {
            start,
            duration: (span != u32::MAX).then(|| scale.time(span)),
            scheme: scheme.to_owned(),
            value: value.to_owned(),
            id,
            data: body.to_vec(),
            title: None,
        };
        Some(event.titled())
    }
}

/// A bounded, presentation-ordered window. Copies of an event on multiple
/// renditions share an identity.
#[derive(Default)]
pub struct Timeline(Vec<Event>);
impl Timeline {
    /// Scan a complete clear fragment without touching media samples. Like
    /// the browser adapter, examine at most 128 headers and 16 small events.
    /// Return true only if the retained timeline changed.
    pub fn fragment(&mut self, mut bytes: &[u8], offset: Time) -> bool {
        let mut changed = false;
        let mut remaining = 16;
        for _ in 0..128 {
            let mut rest = bytes;
            let (Some(size), Some(kind)) = (take::<4>(&mut rest), take::<4>(&mut rest)) else {
                break;
            };
            let size = u32::from_be_bytes(size);
            let (total, skip) = match size {
                0 => (bytes.len(), 8),
                1 => {
                    let Some(wide) = rest.first_chunk::<8>() else {
                        break;
                    };
                    let Ok(total) = usize::try_from(u64::from_be_bytes(*wide)) else {
                        break;
                    };
                    (total, 16)
                }
                n => (n as usize, 8),
            };
            let Some(body) = bytes.get(skip..total) else {
                break;
            };
            if &kind == b"emsg" && body.len() <= MAX_BODY {
                if let Some(event) = Event::parse(body, offset) {
                    changed |= self.insert(event);
                }
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
            bytes = &bytes[total..];
        }
        changed
    }

    /// Accept at most the latest 128 unique event onsets. Keep the first
    /// valid message when two renditions disagree about the payload.
    pub fn push(&mut self, body: &[u8], offset: Time) {
        let Some(event) = Event::parse(body, offset) else {
            return;
        };
        self.insert(event);
    }
    fn insert(&mut self, event: Event) -> bool {
        let near = Time::from_micros(1);
        if self.0.iter().any(|e| e.is_same(&event, near)) {
            return false;
        }
        let i = self.0.partition_point(|e| e.start <= event.start);
        if i == 0 && self.0.len() == LIMIT {
            return false;
        }
        self.0.insert(i, event);
        if self.0.len() > LIMIT {
            self.0.remove(0);
        }
        true
    }
    /// Move staged events into the retained window after a successful append.
    pub fn commit(&mut self, batch: &mut Self) {
        for event in batch.0.drain(..) {
            self.insert(event);
        }
    }
    /// Record a complete ICY title at the end of the last accepted audio block.
    pub fn radio(&mut self, start: Time, id: u32, title: String) {
        if start >= Time::ZERO && title.len() <= 512 && !title.chars().any(char::is_control) {
            self.insert(Event {
                start,
                duration: None,
                id,
                scheme: "icy".into(),
                value: "StreamTitle".into(),
                data: title.as_bytes().to_vec(),
                title: Some(title),
            });
        }
    }

    /// Record a date range of the playlist, or replace an earlier version of
    /// it. A live playlist can add the end of a range later.
    pub fn range(&mut self, event: Event) {
        self.0
            .retain(|e| e.scheme != event.scheme || e.id != event.id);
        self.insert(event);
    }

    /// Record an event of the manifest, or replace an earlier version of it.
    pub fn message(&mut self, event: Event) {
        let near = Time::from_millis(1);
        self.0.retain(|e| !e.is_same(&event, near));
        self.insert(event);
    }

    /// Forget events starting in a removed media interval.
    pub fn remove(&mut self, start: Time, end: Time) {
        self.0.retain(|e| !(start..end).contains(&e.start));
    }
    /// Query by onset in the half-open interval.
    pub fn between(&self, start: Time, end: Time) -> impl Iterator<Item = &Event> {
        self.0
            .iter()
            .filter(move |e| (start..end).contains(&e.start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::seconds;
    fn event(pts: u64) -> Vec<u8> {
        let mut bytes = vec![1, 0, 0, 0];
        bytes.extend(1000u32.to_be_bytes());
        bytes.extend(pts.to_be_bytes());
        bytes.extend(200u32.to_be_bytes());
        bytes.extend(3u32.to_be_bytes());
        bytes.extend(ID3.as_bytes());
        bytes.extend(b"\0music\0ID3\x04\0\0\0\0\0\x0fTIT2\0\0\0\x05\0\0\x03Test");
        bytes
    }
    #[test]
    fn only_bounded_top_level_messages_change_the_clock() {
        let body = event(250);
        let mut wide = b"\0\0\0\x01emsg".to_vec();
        wide.extend((body.len() as u64 + 16).to_be_bytes());
        wide.extend(&body);
        let mut timeline = Timeline::default();
        for n in 0..wide.len() {
            assert!(!timeline.fragment(&wide[..n], seconds(5.)));
        }
        for prefix in [b"\0\0\0\0mdat", b"\0\0\0\x07emsg", b"\xff\xff\xff\xfffree"] {
            assert!(!timeline.fragment(&[&prefix[..], &wide].concat(), seconds(5.)));
        }
        assert!(!timeline.fragment(
            &[b"\0\0\0\x08free".repeat(128), wide.clone()].concat(),
            seconds(5.)
        ));
        assert!(timeline.fragment(&wide, seconds(5.)));
        assert!(!timeline.fragment(&wide, seconds(5.)));
        assert_eq!(
            timeline
                .between(seconds(5.), seconds(6.))
                .next()
                .unwrap()
                .start,
            seconds(5.25)
        );
        assert!(timeline.fragment(&[&b"\0\0\0\0emsg"[..], &body].concat(), seconds(9.)));
        assert_eq!(timeline.between(seconds(0.), seconds(10.)).count(), 2);
    }

    #[test]
    fn presentation_time_is_relative_to_the_adjusted_period() {
        let msg = event(5750);
        let parsed = Event::parse(&msg, seconds(-3.5)).unwrap();
        assert_eq!(parsed.start, seconds(2.25));
        assert_eq!(parsed.duration, Some(seconds(0.2)));
        assert_eq!(parsed.id, 3);
        assert_eq!(parsed.value, "music");
        assert_eq!(parsed.title.as_deref(), Some("Test"));
        assert!(Event::parse(&msg, seconds(-6.)).is_none());
        assert!(Event::parse(&event(1 << 53), Time::ZERO).is_none());
    }
    #[test]
    fn truncated_labels_and_bad_timing_are_not_events() {
        let mut msg = event(0);
        for n in 0..msg.len() - 25 {
            assert!(Event::parse(&msg[..n], seconds(0.)).is_none());
        }
        msg[16..20].fill(255);
        assert_eq!(Event::parse(&msg, seconds(0.)).unwrap().duration, None);
        for i in [0, 1, 2, 3, 24] {
            let mut bad = msg.clone();
            bad[i] = 255;
            assert!(Event::parse(&bad, seconds(0.)).is_none());
        }
        let mut big = msg.clone();
        big.resize(MAX_BODY + 1, 0);
        assert!(Event::parse(&big, seconds(0.)).is_none());
        msg[4..8].fill(0);
        assert!(Event::parse(&msg, seconds(0.)).is_none());
    }
    #[test]
    fn invalid_or_unsupported_titles_leave_the_message_opaque() {
        let msg = event(0);
        let tag = &msg[msg.len() - 25..];
        for n in 0..tag.len() {
            assert_eq!(title(&tag[..n]), None);
        }
        for i in [3, 5, 9, 14, 17, 18, 19, 20, 23] {
            let mut bad = msg.clone();
            let start = msg.len() - 25;
            bad[start + i] = 255;
            let parsed = Event::parse(&bad, seconds(0.)).unwrap();
            assert!(parsed.title.is_none());
            assert_eq!(parsed.data, &bad[start..]);
        }
    }
    #[test]
    fn duplicate_renditions_replay_and_eviction() {
        let mut events = Timeline::default();
        for n in (0..150).rev() {
            let msg = event(0);
            events.push(&msg, seconds(f64::from(n)));
            events.push(&msg, seconds(f64::from(n) + 1e-7));
        }
        assert_eq!(events.between(seconds(0.), seconds(200.)).count(), 128);
        assert_eq!(
            events
                .between(seconds(0.), seconds(23.))
                .next()
                .unwrap()
                .start,
            seconds(22.)
        );
        events.remove(seconds(22.), seconds(100.));
        assert_eq!(events.between(seconds(100.), seconds(150.)).count(), 50);
        events.push(&event(0), seconds(3.));
        assert_eq!(events.between(seconds(0.), seconds(100.)).count(), 1);
    }
}
