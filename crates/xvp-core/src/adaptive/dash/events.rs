//! Events that the manifest itself lists, such as the ads of a break. They are
//! the same as the ones in the media, but known long before it is loaded.

use super::{Node, Period, integer};
use crate::{
    adaptive::events::{Event, MAX_BODY, is_label, number},
    base64,
    order::{moment, sort_by_key},
    time::{Time, Timescale},
};

/// How many events one manifest can tell of.
const MOST: usize = 1024;

/// Give every period the events that its element lists. If there are too many, the
/// first ones matter to a film, and the last ones to a live stream.
pub(super) fn fill(periods: &mut [Period], nodes: &[Node], live: bool) {
    let mut room = MOST;
    for at in 0..nodes.len() {
        let at = if live { nodes.len() - 1 - at } else { at };
        let period = &mut periods[at];
        let mut events = read(nodes[at], period.start, period.end);
        if live {
            events.drain(..events.len().saturating_sub(room));
        }
        events.truncate(room);
        room -= events.len();
        period.events = events;
    }
}

/// Every event that a period lists, in order of time. A damaged one is no reason
/// to refuse the rest.
fn read(period: Node, start: Time, end: Option<Time>) -> Vec<Event> {
    let streams = period.children().filter(|n| n.has_tag_name("EventStream"));
    let mut events: Vec<_> = streams
        .filter_map(|stream| Stream::parse(stream, start))
        .flat_map(|stream| {
            let events = stream.node.children().filter(|n| n.has_tag_name("Event"));
            events.filter_map(move |event| stream.event(event))
        })
        // Nothing of a period happens after it.
        .filter(|event| end.is_none_or(|end| event.start <= end))
        .collect();
    sort_by_key(&mut events, |event| moment(event.start));
    events
}

/// What the events of one EventStream have in common.
struct Stream<'a, 'input> {
    node: Node<'a, 'input>,
    scheme: &'a str,
    value: &'a str,
    scale: Timescale,
    /// The tick at the start of the period.
    offset: u64,
    period: Time,
}

fn count(node: Node, name: &str, usual: u64) -> Option<u64> {
    node.attribute(name)
        .map_or(Some(usual), |v| integer(v).ok())
}

/// The text of an element, around any comments.
fn words(node: Node) -> String {
    let parts = node.children().filter(Node::is_text);
    parts.filter_map(|part| part.text()).collect()
}

impl<'a, 'input> Stream<'a, 'input> {
    fn parse(node: Node<'a, 'input>, period: Time) -> Option<Self> {
        let scheme = node.attribute("schemeIdUri").filter(|v| !v.is_empty())?;
        let value = node.attribute("value").unwrap_or_default();
        let scale = u32::try_from(count(node, "timescale", 1)?).ok()?;
        (is_label(scheme) && is_label(value)).then_some(Self {
            node,
            scheme,
            value,
            scale: Timescale::new(scale)?,
            offset: count(node, "presentationTimeOffset", 0)?,
            period,
        })
    }

    fn event(&self, node: Node<'a, 'input>) -> Option<Event> {
        let ticks = i128::from(count(node, "presentationTime", 0)?) - i128::from(self.offset);
        let duration = match node.attribute("duration") {
            Some(ticks) => Some(integer(ticks).ok()?),
            None => None,
        };
        let covered = self.scale.covers(ticks) && duration.is_none_or(|d| self.scale.covers(d));
        let data = self.data(node).filter(|data| data.len() <= MAX_BODY)?;
        let id = match node.attribute("id") {
            Some(id) => id.parse().unwrap_or_else(|_| number(id.as_bytes())),
            None => number(&data),
        };
        let event = Event {
            start: self.period + self.scale.time(ticks),
            duration: duration.map(|ticks| self.scale.time(ticks)),
            scheme: self.scheme.to_owned(),
            value: self.value.to_owned(),
            id,
            data,
            title: None,
        };
        covered.then(|| event.titled())
    }

    /// The message: bytes, words, or elements as they are written.
    fn data(&self, node: Node<'a, 'input>) -> Option<Vec<u8>> {
        // SCTE 214 wraps the bytes that the media would carry.
        if self.scheme.starts_with("urn:scte:scte35:")
            && let Some(binary) = node.descendants().find(|n| n.has_tag_name("Binary"))
        {
            return base64::decode(words(binary).as_bytes()).filter(|bytes| !bytes.is_empty());
        }
        let content = match node.children().find(Node::is_element) {
            Some(_) => {
                let (first, last) = (node.first_child()?, node.last_child()?);
                let text = node.document().input_text();
                let text = text.get(first.range().start..last.range().end)?;
                text.trim().to_owned()
            }
            None => words(node),
        };
        let content = match node.attribute("messageData") {
            Some(data) if content.trim().is_empty() => data.to_owned(),
            _ => content,
        };
        match node.attribute("contentEncoding") {
            None => Some(content.into_bytes()),
            Some("base64") => base64::decode(content.as_bytes()),
            Some(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_at;
    use super::*;
    use crate::time::seconds;

    fn film(kind: &str, periods: &[(u64, &str)]) -> Vec<Vec<Event>> {
        let periods = periods.iter().map(|(length, streams)| {
            format!(
                r#"<Period duration="PT{length}S">{streams}<AdaptationSet mimeType="video/mp4"
                codecs="avc1.4d401e"><Representation id="v" bandwidth="1"><SegmentTemplate
                duration="2" media="$Number$"/></Representation></AdaptationSet></Period>"#
            )
        });
        let text = format!(
            r#"<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="{kind}"
            xmlns:scte35="urn:scte:scte35:2014:xml+bin">{}</MPD>"#,
            periods.collect::<String>()
        );
        let read = parse_at(&text, false, |_| Some(seconds(100.))).unwrap();
        read.periods.into_iter().map(|p| p.events).collect()
    }

    fn read(streams: &str) -> Vec<Event> {
        film("static", &[(100, streams)]).remove(0)
    }

    #[test]
    fn events_of_the_manifest_have_a_place_in_the_film() {
        // The first stream is the example of ISO/IEC 23009-1.
        let calls = r#"<EventStream schemeIdUri="urn:uuid:XYZY" timescale="1000" value="call">
            <Event presentationTime="0" duration="10000" id="0"> 1 800 10101010</Event>
            <Event presentationTime="20000" duration="10000" id="1"> 1 800 10101011</Event>
            </EventStream>"#;
        let later = r#"<EventStream schemeIdUri="urn:a" timescale="90000"
            presentationTimeOffset="900000"><Event presentationTime="1080000"/>
            <Event presentationTime="450000" duration="990000" messageData="on"/>
            <Event presentationTime="99999999" id="1"/></EventStream>"#;
        let film = film("static", &[(40, calls), (60, later)]);
        let told = film.iter().flatten().map(|event| {
            let times = (event.start, event.duration);
            let data = String::from_utf8_lossy(&event.data).into_owned();
            (times, &*event.scheme, &*event.value, data)
        });
        let call = "urn:uuid:XYZY";
        let ten = Some(seconds(10.));
        assert!(told.eq([
            ((Time::ZERO, ten), call, "call", " 1 800 10101010".into()),
            ((seconds(20.), ten), call, "call", " 1 800 10101011".into()),
            ((seconds(35.), Some(seconds(11.))), "urn:a", "", "on".into()),
            ((seconds(42.), None), "urn:a", "", String::new()),
        ]));
        assert_eq!((film[0][0].id, film[0][1].id), (0, 1));
    }

    #[test]
    fn a_splice_has_the_bytes_that_the_media_would_carry() {
        // SCTE 214-1 wraps them like this. The letters can have space between them.
        let events = read(
            r#"<EventStream schemeIdUri="urn:scte:scte35:2014:xml+bin" timescale="90000">
            <Event presentationTime="1350000" duration="2700000" id="4"><scte35:Signal>
            <scte35:Binary>
              /DAlAAAAAAAAAP/wFAUAAAABf+/+
              LRQrAP4BI9MIAAEBAQAAfxV6SQ==
            </scte35:Binary>
            </scte35:Signal></Event></EventStream>
            <EventStream schemeIdUri="urn:scte:scte35:2013:xml"><Event presentationTime="16">
              <scte35:SpliceInfoSection a="&lt;"><scte35:SpliceNull/></scte35:SpliceInfoSection>
            </Event></EventStream>"#,
        );
        assert_eq!(events[0].data[..3], [0xfc, 0x30, 0x25]);
        assert_eq!((events[0].data.len(), events[0].id), (40, 4));
        assert_eq!(events[0].duration, Some(seconds(30.)));
        // Without them, the elements arrive as they are written.
        assert_eq!(
            events[1].data,
            br#"<scte35:SpliceInfoSection a="&lt;"><scte35:SpliceNull/></scte35:SpliceInfoSection>"#
        );
    }

    #[test]
    fn a_message_can_be_text_or_bytes() {
        let tag = b"ID3\x04\0\0\0\0\0\x0fTIT2\0\0\0\x05\0\0\x03Test";
        let events = read(&format!(
            r#"<EventStream schemeIdUri="https://aomedia.org/emsg/ID3">
            <Event presentationTime="1" contentEncoding="base64">{}</Event></EventStream>
            <EventStream schemeIdUri="urn:a"><Event presentationTime="2">a &amp; b</Event>
            <Event presentationTime="2"><!-- why -->c</Event>
            <Event presentationTime="3" id="x">c</Event>
            <Event presentationTime="4">d<!-- and -->e</Event></EventStream>"#,
            base64::encode(tag)
        ));
        let data: Vec<_> = events.iter().map(|event| &*event.data).collect();
        assert_eq!(data, [&tag[..], b"a & b", b"c", b"c", b"de"]);
        assert_eq!(events[0].title.as_deref(), Some("Test"));
        // Without a number, what it says tells one from the other.
        assert_ne!(events[1].id, events[2].id);
        assert_ne!(events[2].id, events[3].id);
    }

    #[test]
    fn damaged_events_are_left_out() {
        let long = "a".repeat(MAX_BODY + 1);
        let stream = |attributes: &str, events: &str| {
            format!("<EventStream {attributes}>{events}</EventStream>")
        };
        let good = r#"<Event id="1"/>"#;
        let all = [
            stream("", good),
            stream(r#"schemeIdUri="""#, good),
            stream(r#"schemeIdUri="a&#10;b""#, good),
            stream(&format!(r#"schemeIdUri="{long}""#), good),
            stream(r#"schemeIdUri="a" timescale="0""#, good),
            stream(r#"schemeIdUri="a" timescale="4294967296""#, good),
            stream(r#"schemeIdUri="a" presentationTimeOffset="-1""#, good),
            stream(
                r#"schemeIdUri="a""#,
                &format!(
                    r#"<Event presentationTime="x"/><Event duration="-1"/>
                    <Event presentationTime="18446744073709551615"/>
                    <Event duration="18446744073709551615"/>
                    <Event contentEncoding="base64">*</Event><Event contentEncoding="gzip"/>
                    <Event>{long}</Event>{good}"#
                ),
            ),
            stream(
                r#"schemeIdUri="urn:scte:scte35:2014:xml+bin""#,
                "<Event><Binary>*</Binary></Event><Event><Binary/></Event>",
            ),
        ];
        assert_eq!(read(&all.concat()).len(), 1);
    }

    #[test]
    fn a_long_list_keeps_what_matters() {
        let stream = |from: usize, count| {
            let events = (from..from + count).map(|id| format!(r#"<Event id="{id}"/>"#));
            let events: String = events.collect();
            format!(r#"<EventStream schemeIdUri="a">{events}</EventStream>"#)
        };
        let (first, second) = (stream(0, 1_000), stream(1_000, 1_000));
        let periods = [(20, &*first), (20, &*second)];
        let ends = |kind| {
            let events: Vec<_> = film(kind, &periods).into_iter().flatten().collect();
            (events.len(), events[0].id, events[MOST - 1].id)
        };
        assert_eq!(ends("static"), (MOST, 0, 1_023));
        assert_eq!(ends("dynamic"), (MOST, 976, 1_999));
    }
}
