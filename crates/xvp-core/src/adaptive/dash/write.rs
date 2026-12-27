//! A manifest for what a download has stored. It says the same as the one that was read,
//! except that every place is a file beside it.

use super::{Index, Period, Presentation, Rendition, Resource, Timeline};
use crate::{
    adaptive::{events::Event, shape::CHANNEL_COUNT},
    base64,
    time::{Time, Timescale},
};
use std::{fmt::Write, sync::Arc};

const ROLE: &str = "urn:mpeg:dash:role:2011";

/// Text for between quotation marks and between tags.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            c if c.is_control() => {
                let _ = write!(out, "&#{};", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

fn duration(time: Time) -> String {
    let count = Timescale::NANOSECONDS.floor(time);
    let (whole, rest) = (count / 1_000_000_000, count % 1_000_000_000);
    format!("PT{whole}.{rest:09}S")
}

impl Index {
    /// Whether this is a single document, which its base address names.
    pub(crate) fn is_document(&self) -> bool {
        matches!(&*self.list, [only] if only.path.is_empty())
    }

    /// Keep the timeline, and take these files in place of the addresses.
    pub(crate) fn relocate(&mut self, init: Option<Resource>, media: Vec<Resource>) {
        self.init = init.map(Arc::new);
        self.list = media;
    }

    fn write(&self, out: &mut String) {
        let origin = self.scale.floor(self.offset);
        let _ = write!(
            out,
            r#"<SegmentList timescale="{}" presentationTimeOffset="{origin}" startNumber="{}">"#,
            self.scale.get(),
            self.first
        );
        let range = |name: &str, resource: &Resource| {
            resource.range.map_or(String::new(), |(first, last)| {
                format!(r#" {name}="{first}-{last}""#)
            })
        };
        if let Some(init) = &self.init {
            let (path, range) = (plain(&init.path), range("range", init));
            let _ = write!(out, r#"<Initialization sourceURL="{path}"{range}/>"#);
        }
        self.timing.write(out);
        for media in &self.list {
            let (path, range) = (plain(&media.path), range("mediaRange", media));
            let _ = write!(out, r#"<SegmentURL media="{path}"{range}/>"#);
        }
        *out += "</SegmentList>";
    }
}

impl Timeline {
    fn write(&self, out: &mut String) {
        *out += "<SegmentTimeline>";
        let next = self.runs.iter().skip(1).map(|run| run.index);
        for (run, end) in self.runs.iter().zip(next.chain([self.len])) {
            let (start, length, more) = (run.tick, run.duration, end - run.index - 1);
            let _ = write!(out, r#"<S t="{start}" d="{length}" r="{more}"/>"#);
        }
        *out += "</SegmentTimeline>";
    }
}

impl Rendition {
    fn write(&self, kind: &str, out: &mut String) {
        let (content, mime, codecs) = match self.mime.split_once("; codecs=\"") {
            Some((mime, codecs)) => (kind, mime, codecs.trim_end_matches('"')),
            // The kind would hide which images they are.
            None if kind == "image" => ("", &*self.mime, ""),
            None if self.mime.contains('/') => (kind, &*self.mime, ""),
            // Fragments of text say only which kind they are.
            None => (kind, "application/mp4", &*self.mime),
        };
        let mut attributes = String::new();
        let mut add = |name: &str, value: &str| {
            if !value.is_empty() {
                let value = plain(value);
                let _ = write!(attributes, r#" {name}="{value}""#);
            }
        };
        add("contentType", content);
        add("mimeType", mime);
        add("codecs", codecs);
        add("lang", &self.language);
        if let Some((width, height)) = self.shape.size {
            add("width", &width.to_string());
            add("height", &height.to_string());
        } else {
            let height = self.label.strip_suffix('p').unwrap_or_default();
            let known = height.bytes().all(|byte| byte.is_ascii_digit());
            add("height", if known { height } else { "" });
        }
        if let Some(pace) = self.shape.pace {
            add("frameRate", &format!("{pace}/1000"));
        }
        let _ = write!(out, "<AdaptationSet{attributes}>");
        let mut property = |tag: &str, scheme: &str, value: &str| {
            let _ = write!(out, r#"<{tag} schemeIdUri="{scheme}" value="{value}"/>"#);
        };
        for (told, role) in [(self.main, "main"), (self.description, "description")] {
            if told {
                property("Role", ROLE, role);
            }
        }
        if let Some(channels) = self.shape.channels {
            let count = channels.to_string();
            property("AudioChannelConfiguration", CHANNEL_COUNT, &count);
        }
        let transfer = self.range.map(|range| match range {
            "PQ" => "16",
            "HLG" => "18",
            _ => "1",
        });
        if let Some(transfer) = transfer {
            let scheme = "urn:mpeg:mpegB:cicp:TransferCharacteristics";
            property("SupplementalProperty", scheme, transfer);
        }
        if let Some(tiles) = self.tiles {
            let scheme = "http://dashif.org/guidelines/thumbnail_tile";
            let grid = format!("{}x{}", tiles.columns, tiles.rows);
            property("EssentialProperty", scheme, &grid);
        }
        let label = plain(&self.label);
        if matches!(kind, "audio" | "text") {
            let _ = write!(out, "<Label>{label}</Label>");
        }
        let _ = write!(
            out,
            r#"<Representation id="{label}" bandwidth="{}">"#,
            self.bandwidth
        );
        if self.segments.is_document() {
            for base in &self.bases {
                let _ = write!(out, "<BaseURL>{}</BaseURL>", plain(base));
            }
        } else {
            self.segments.write(out);
        }
        *out += "</Representation></AdaptationSet>";
    }
}

impl Event {
    fn write(&self, period: Time, out: &mut String) {
        // One that began before the period needs a clock that did as well.
        let (at, clock) = (self.start - period, Timescale::EXACT);
        let (at, offset) = (at.max(Time::ZERO), (-at).max(Time::ZERO));
        let (scheme, value) = (plain(&self.scheme), plain(&self.value));
        let _ = write!(
            out,
            r#"<EventStream schemeIdUri="{scheme}" value="{value}" timescale="{}" presentationTimeOffset="{}"><Event presentationTime="{}" id="{}""#,
            clock.get(),
            clock.floor(offset),
            clock.floor(at),
            self.id
        );
        if let Some(duration) = self.duration {
            let _ = write!(out, r#" duration="{}""#, clock.floor(duration));
        }
        let data = base64::encode(&self.data);
        let _ = write!(
            out,
            r#" contentEncoding="base64" messageData="{data}"/></EventStream>"#
        );
    }
}

impl Period {
    fn write(&self, out: &mut String) {
        let _ = write!(out, r#"<Period start="{}">"#, duration(self.start));
        for event in &self.events {
            event.write(self.start, out);
        }
        for (kind, renditions) in [
            ("video", &self.video),
            ("audio", &self.audio),
            ("text", &self.text),
            ("image", &self.images),
        ] {
            for rendition in renditions {
                rendition.write(kind, out);
            }
        }
        *out += "</Period>";
    }
}

impl Presentation {
    /// This manifest as text, for a film that has an end.
    pub(crate) fn text(&self) -> String {
        let length = duration(self.duration.unwrap_or_default());
        let mut out = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" minBufferTime="PT2S" profiles="urn:mpeg:dash:profile:isoff-main:2011" mediaPresentationDuration="{length}">"#
        );
        for period in &self.periods {
            period.write(&mut out);
        }
        out += "</MPD>\n";
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_at;
    use super::*;

    fn read(text: &str) -> Presentation {
        parse_at(text, false, |_| None).unwrap()
    }

    /// Everything that a player takes from a manifest.
    fn told(film: &Presentation) -> Vec<String> {
        let period = |period: &Period| {
            let sets = [&period.video, &period.audio, &period.text, &period.images];
            let sets = sets.into_iter().flatten().map(|r| {
                let segments: Vec<_> = (0..r.segments.len())
                    .map(|at| r.segments.get(at).unwrap())
                    .map(|s| format!("{:?}", (s.media, s.init, s.number, s.start, s.duration)))
                    .collect();
                format!(
                    "{:?} {:?} {:?}",
                    (r.range, r.shape, &r.language, r.description, r.main),
                    (&r.label, &r.mime, r.bandwidth, r.tiles),
                    (r.segments.offset, segments)
                )
            });
            let times = format!("{:?} {:?} {:?}", period.start, period.end, period.events);
            [times].into_iter().chain(sets).collect::<Vec<_>>()
        };
        let length = format!("{:?}", film.duration);
        let periods = film.periods.iter().flat_map(period);
        [length].into_iter().chain(periods).collect()
    }

    /// Take the addresses into lists, as a download does.
    fn relocated(mut film: Presentation) -> Presentation {
        for period in &mut film.periods {
            let sets = [
                &mut period.video,
                &mut period.audio,
                &mut period.text,
                &mut period.images,
            ];
            for rendition in sets.into_iter().flatten() {
                let index = &mut rendition.segments;
                if index.is_document() {
                    continue;
                }
                let all = (0..index.len()).map(|at| index.get(at).unwrap());
                let (init, media): (Vec<_>, Vec<_>) = all.map(|s| (s.init, s.media)).unzip();
                let init = init[0].as_deref().cloned();
                index.relocate(init, media);
            }
        }
        film
    }

    #[test]
    fn a_manifest_that_is_written_says_what_was_read() {
        let text = r#"<MPD type="static" mediaPresentationDuration="PT10.5S">
<Period duration="PT4.004S"><EventStream schemeIdUri="urn:a&amp;b" value="1" timescale="30000"
 presentationTimeOffset="1001"><Event id="7" duration="1001">&lt;a&gt;</Event>
<Event presentationTime="31031" messageData="b"/></EventStream>
<AdaptationSet mimeType="video/mp4" codecs="hvc1.2.4.L150">
<SupplementalProperty schemeIdUri="urn:mpeg:mpegB:cicp:TransferCharacteristics" value="16"/>
<Representation id="v" bandwidth="100" width="1920" height="1080" frameRate="24000/1001">
<SegmentTemplate timescale="90000" presentationTimeOffset="900001" startNumber="7"
 initialization="$RepresentationID$/i?a=1&amp;b=2" media="$Bandwidth$/$Time$-$Number%05d$">
<SegmentTimeline><S t="900001" d="180180"/><S d="90000" r="1"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet>
<AdaptationSet mimeType="audio/mp4" codecs="mp4a.40.2" lang="de"><Label>B &amp; "d"</Label>
<Role schemeIdUri="urn:mpeg:dash:role:2011" value="main"/>
<Role schemeIdUri="urn:mpeg:dash:role:2011" value="description"/>
<AudioChannelConfiguration value="6"
 schemeIdUri="urn:mpeg:dash:23003:3:audio_channel_configuration:2011"/>
<Representation id="a" bandwidth="9"><SegmentTemplate duration="2" media="a$Number$"/>
</Representation></AdaptationSet>
<AdaptationSet mimeType="text/vtt" lang="en"><Label>A &lt;b&gt; "c"</Label>
<Representation id="t"><BaseURL>words.vtt</BaseURL></Representation></AdaptationSet>
<AdaptationSet mimeType="application/mp4" codecs="stpp" lang="fr">
<Representation id="f"><SegmentTemplate duration="2" initialization="fi" media="f$Number$"/>
</Representation></AdaptationSet>
<AdaptationSet mimeType="image/jpeg"><Representation id="i" bandwidth="5" width="320" height="90">
<EssentialProperty schemeIdUri="http://dashif.org/guidelines/thumbnail_tile" value="5x4"/>
<SegmentTemplate duration="4" media="i$Number$"/></Representation></AdaptationSet></Period>
<Period><AdaptationSet mimeType="video/mp4" codecs="avc1.4d400c">
<Representation id="w" bandwidth="100" height="720"><SegmentList duration="3">
<Initialization sourceURL="w" range="0-9"/><SegmentURL media="w" mediaRange="10-19"/>
<SegmentURL media="w" mediaRange="20-39"/><SegmentURL media="x"/></SegmentList>
</Representation></AdaptationSet><AdaptationSet mimeType="audio/mp4" codecs="ec-3">
<Representation id="id" bandwidth="9"><SegmentTemplate duration="2" media="b$Number$"/>
</Representation></AdaptationSet></Period></MPD>"#;
        let film = read(text);
        let sets = &film.periods[0];
        assert_eq!((sets.text.len(), sets.images.len()), (2, 1));
        assert_eq!(sets.events.len(), 2);
        let expected = told(&film);
        let written = relocated(film).text();
        assert_eq!(told(&read(&written)), expected, "{written}");
    }
}
