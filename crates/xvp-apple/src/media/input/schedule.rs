//! Each period has independent initialization and timestamps. A live update
//! reuses the last consumed boundary per track, even for unequal audio/video
//! fragment lengths. Use absolute presentation time across seeks and reloads.
use super::{
    Client, INVALID, Input, Result, Source, remote,
    segments::{Level, Messages, Segments, Video},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use url::Url;
use xvp_core::{
    adaptive::{MAX_SEGMENTS, Throughput, dash},
    time::Time,
};

/// Keep the track identity even when just one timeline has advanced.
pub(in crate::media) struct Batch {
    pub period: Time,
    pub shared_end: Option<Time>,
    pub track_count: usize,
    pub inputs: [Option<Input>; 2],
    pub ends: [Option<Time>; 2],
}

pub(in crate::media) struct Dash {
    throughput: Rc<RefCell<Throughput>>,
    messages: Option<Rc<RefCell<Messages>>>,
    refreshed: std::time::Instant,
    client: Client,
    url: Url,
    base: Url,
    periods: std::collections::VecDeque<dash::Period>,
    /// In seconds for the player, infinite while live.
    pub duration: f64,
    pub refresh: Option<Duration>,
    window: Rc<Cell<Option<dash::LiveWindow>>>,
    pub target: Time,
    edges: [Option<Time>; 2],
}

impl Dash {
    pub(super) fn load(client: Client, url: Url) -> Result<Self> {
        let mut state = Self::new(client, url);
        state.reload()?;
        Ok(state)
    }

    fn new(client: Client, url: Url) -> Self {
        Self {
            throughput: Default::default(),
            messages: client.options.dash_events.then(Default::default),
            refreshed: std::time::Instant::now(),
            client,
            base: url.clone(),
            url,
            periods: Default::default(),
            duration: 0.,
            refresh: None,
            window: Default::default(),
            target: Time::ZERO,
            edges: [None, None],
        }
    }

    pub fn refresh_delay(&self) -> Option<Duration> {
        self.refresh
            .map(|interval| interval.saturating_sub(self.refreshed.elapsed()))
    }
    pub fn reload(&mut self) -> Result<()> {
        let (text, base) = self
            .client
            .manifest(&self.url, xvp_core::adaptive::MAX_MANIFEST_BYTES)?;
        self.update(&text, base)
    }

    fn update(&mut self, text: &str, base: Url) -> Result<()> {
        use time::{OffsetDateTime, format_description::well_known::Rfc3339};
        let manifest = dash::parse_at(text, false, |date| {
            let start = OffsetDateTime::parse(date, &Rfc3339).ok()?;
            Time::from_seconds((OffsetDateTime::now_utc() - start).as_seconds_f64())
        })
        .map_err(|_| INVALID)?;
        self.refreshed = std::time::Instant::now();
        self.periods = manifest.periods.into();
        self.base = base;
        self.duration = manifest.duration.map_or(f64::INFINITY, Time::as_seconds);
        self.window.set(manifest.window);
        self.refresh = manifest.refresh;
        Ok(())
    }

    fn level(&self, mut rendition: dash::Rendition, remaining: &mut usize) -> Result<Level> {
        let mut link = self.base.clone();
        for part in &rendition.bases {
            link = link.join(part).map_err(|_| INVALID)?;
        }
        if !remote(&link) || (self.base.scheme() == "https" && link.scheme() != "https") {
            return Err(INVALID);
        }
        if let Some(index) = &rendition.index_range {
            let data = self.client.resource(&link, index, 1024 * 1024)?;
            rendition
                .load_index(&data, *remaining)
                .map_err(|_| INVALID)?;
        }
        *remaining = remaining
            .checked_sub(rendition.segments.len())
            .ok_or(INVALID)?;
        Ok(Level {
            base: link,
            rendition,
        })
    }

    fn tracks(&self, mut period: dash::Period) -> Result<Vec<Segments>> {
        let options = &self.client.options;
        let mut languages = Vec::new();
        for audio in &period.audio {
            if !audio.language.is_empty() && !languages.contains(&audio.language) {
                languages.push(audio.language.clone());
            }
        }
        // Keep a language stable across refreshes and period ID changes.
        let audio = period
            .audio
            .iter()
            .position(|r| r.language.eq_ignore_ascii_case(&options.audio_language))
            .unwrap_or(0);
        let mut remaining = MAX_SEGMENTS;
        let audio = if period.audio.is_empty() {
            None
        } else {
            Some(self.level(period.audio.remove(audio), &mut remaining)?)
        };
        let video = Video {
            window: self.window.clone(),
            throughput: self.throughput.clone(),
            languages,
            language: audio
                .as_ref()
                .map_or_else(String::new, |a| a.rendition.language.clone()),
            audio_rate: audio.as_ref().map_or(0, |a| a.rendition.bandwidth),
        };
        let first = period.video.first().ok_or(INVALID)?;
        let group = first.group;
        let cap = options.maximum_bitrate.max(first.bandwidth);
        let mut levels = Vec::new();
        for r in period.video {
            if r.group == group && (options.maximum_bitrate == 0 || r.bandwidth <= cap) {
                levels.push(self.level(r, &mut remaining)?);
            }
        }
        let choice = if options.video_bitrate == 0 {
            self.throughput.borrow().select(
                levels
                    .iter()
                    .map(|l| l.rendition.bandwidth.saturating_add(video.audio_rate)),
            )
        } else {
            levels
                .partition_point(|l| l.rendition.bandwidth <= options.video_bitrate)
                .saturating_sub(1)
        };
        // Pair only tracks from this batch. A retired period must not
        // signal a later one, even if its decoder drained on a refresh.
        let mut client = self.client.clone();
        client.chunk_failure = Default::default();
        let mut tracks = vec![Segments::new(client.clone(), levels, choice, Some(video))];
        if let Some(audio) = audio {
            tracks.push(Segments::new(client, vec![audio], 0, None));
        }
        for track in &mut tracks {
            track.messages.clone_from(&self.messages);
        }
        Ok(tracks)
    }
    pub fn take_events(&self) -> Option<serde_json::Value> {
        use base64::Engine;
        let mut messages = self.messages.as_ref()?.borrow_mut();
        if !std::mem::take(&mut messages.changed) {
            return None;
        }
        Some(serde_json::Value::Array(
            messages
                .timeline
                .between(Time::ZERO, Time::MAX)
                .map(|event| {
                    serde_json::json!({
                        "start": event.start.as_seconds(),
                        "duration": event.duration.map(Time::as_seconds),
                        "scheme": event.scheme, "value": event.value, "id": event.id,
                        "data": base64::engine::general_purpose::STANDARD.encode(&event.data),
                        "title": event.title,
                    })
                })
                .collect(),
        ))
    }

    // An input may be deferred across multiple refreshes. Only an opened
    // decoder owns those fragments and can advance the consumed boundary.
    pub fn opened(&mut self, kind: usize, end: Option<Time>) {
        if end.is_some() {
            self.edges[kind] = end;
        }
    }

    pub fn next(&mut self, target: f64, held: Option<(Time, usize)>) -> Result<Option<Batch>> {
        let live = self.window.get().is_some();
        if self.edges == [None, None] {
            let target = Time::from_seconds(target).ok_or(INVALID)?;
            self.target = match self.window.get() {
                Some(w) if self.client.options.dash_seek => {
                    target.clamp(w.start, (w.end - Time::from_millis(1)).max(w.start))
                }
                Some(w) => match self.client.options.dash_join_delay {
                    Some(delay) => Time::from_seconds(delay)
                        .and_then(|delay| w.join_behind(delay))
                        .ok_or(INVALID)?,
                    None => w.join,
                },
                None => target,
            };
        }
        while let Some(period) = self.periods.pop_front() {
            let boundary = self.periods.front().map(|p| p.start);
            if boundary.is_some_and(|end| end <= self.target)
                || held.is_some_and(|(start, _)| period.start < start)
            {
                continue;
            }
            let mut inputs = [None, None];
            let mut ends = [None, None];
            let period_start = period.start;
            // A final static item can carry a trailing packet after the
            // declared presentation. Only splices need an exact PCM cut.
            let splice = if live { period.end } else { boundary };
            let tracks = self.tracks(period)?;
            let track_count = tracks.len();
            // Only the last open period can still publish additional audio
            // or video. A closed period must drain even with a shorter track.
            let shared_end = if live && boundary.is_none() && tracks.len() == 2 {
                Some(period_start + tracks[0].timeline().end().min(tracks[1].timeline().end()))
            } else {
                None
            };
            for (kind, mut track) in tracks.into_iter().enumerate() {
                let index = track.timeline();
                if index.is_empty() {
                    continue;
                }
                let mut low = 0;
                let mut high = index.len();
                let next = self.edges[kind];
                let start = self.target - period_start;
                while low < high {
                    let mid = low + (high - low) / 2;
                    let skip = match next {
                        Some(edge) => index.covered(mid, edge - period_start),
                        None => index.start(mid).ok_or(INVALID)? <= start,
                    };
                    if skip { low = mid + 1 } else { high = mid }
                }
                let i = if next.is_some() {
                    low
                } else {
                    low.saturating_sub(1)
                };
                if i == index.len() {
                    continue;
                }
                let first = index.start(i).ok_or(INVALID)?;
                if live {
                    let end = period_start + index.end();
                    ends[kind] = Some(boundary.map_or(end, |limit| end.min(limit)));
                }
                if kind == 1 {
                    track.audio_end = splice;
                }
                track.position(i, first, period_start);
                inputs[kind] = Some(Input {
                    length: None,
                    source: Source::Segments(Box::new(track)),
                });
            }
            let resume = held.filter(|(start, _)| *start == period_start);
            if let Some((_, kind)) = resume
                && shared_end.is_some()
                && inputs[1 - kind].is_none()
            {
                // The held track alone grew. Retain the joint inventory
                // and wait for its peer before opening any new fragments.
                continue;
            }
            if resume.is_some() || inputs.iter().any(Option::is_some) {
                return Ok(Some(Batch {
                    period: period_start,
                    shared_end,
                    track_count,
                    inputs,
                    ends,
                }));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(value: f64) -> Time {
        Time::from_seconds(value).unwrap()
    }

    fn schedule() -> Dash {
        let url = Url::parse("http://127.0.0.1/test.mpd").unwrap();
        Dash::new(
            Client::new(&url, Default::default(), Default::default()),
            url,
        )
    }

    fn period(start: u32, video: u32, audio: u32) -> String {
        let mut xml = format!(r#"<Period start="PT{start}S">"#);
        for (kind, codec, len) in [
            ("video", "avc1.42E01E", video),
            ("audio", "mp4a.40.2", audio),
        ] {
            xml.push_str(&format!(r#"
                <AdaptationSet contentType="{kind}" codecs="{codec}">
                    <SegmentTemplate timescale="1" media="{kind}-$Time$.m4s" initialization="{kind}.mp4">
                        <SegmentTimeline><S t="0" d="1" r="{}"/></SegmentTimeline>
                    </SegmentTemplate>
                    <Representation id="{kind}" bandwidth="200"/>
                </AdaptationSet>"#, len-1));
        }
        xml + "</Period>"
    }

    fn load(dash: &mut Dash, live: bool, periods: &str) {
        let attrs = if live {
            r#"type="dynamic""#
        } else {
            r#"type="static" mediaPresentationDuration="PT4S""#
        };
        let xml = format!("<MPD {attrs}>{periods}</MPD>");
        dash.update(&xml, dash.url.clone()).unwrap();
    }

    fn begin(dash: &mut Dash) -> Input {
        load(dash, true, &period(0, 4, 2));
        let mut batch = dash.next(0., None).unwrap().unwrap();
        assert_eq!(batch.shared_end, Some(seconds(2.)));
        for (kind, end) in batch.ends.into_iter().enumerate() {
            dash.opened(kind, end);
        }
        batch.inputs[0].take().unwrap()
    }

    #[test]
    fn padded_audio_does_not_consume_the_next_periods_first_fragment() {
        let mut dash = schedule();
        begin(&mut dash);
        dash.opened(1, Some(seconds(4.016)));
        load(&mut dash, true, &(period(0, 4, 4) + &period(4, 2, 2)));
        let batch = dash.next(0., None).unwrap().unwrap();
        assert_eq!(batch.period, seconds(4.));
        for input in batch.inputs {
            let Source::Segments(track) = input.unwrap().source else {
                panic!()
            };
            assert_eq!(track.start, seconds(4.));
        }
    }

    #[test]
    fn refresh_waits_for_peer_without_losing_deferred_fragments() {
        let mut dash = schedule();
        let video = begin(&mut dash);
        let held = Some((seconds(0.), 0));
        for end in [4, 6, 6] {
            load(&mut dash, true, &period(0, end, 2));
            assert!(dash.next(0., held).unwrap().is_none());
        }
        // Audio moves the seekable end even on an already-open video reader.
        load(&mut dash, true, &period(0, 6, 3));
        let batch = dash.next(0., held).unwrap().unwrap();
        assert_eq!(video.dash_info().unwrap()["windowEnd"], 3.);
        assert_eq!(batch.shared_end, Some(seconds(3.)));
        dash.opened(1, batch.ends[1]);
        assert_eq!(dash.edges, [Some(seconds(4.)), Some(seconds(3.))]);
        load(&mut dash, true, &period(0, 6, 6));
        let next = dash.next(0., held).unwrap().unwrap();
        for (input, expected) in next.inputs.into_iter().zip([4., 3.].map(seconds)) {
            let Source::Segments(track) = input.unwrap().source else {
                panic!()
            };
            assert_eq!(track.start, expected);
        }
    }

    #[test]
    fn a_period_closing_without_new_segments_drains_its_tail_once() {
        for live in [true, false] {
            let mut dash = schedule();
            let video = begin(&mut dash);
            let mut periods = period(0, 4, 2);
            if live {
                periods += &period(4, 2, 2);
            }
            load(&mut dash, live, &periods);
            let resume = dash.next(0., Some((seconds(0.), 0))).unwrap().unwrap();
            assert!(resume.inputs.iter().all(Option::is_none));
            assert_eq!(resume.period, Time::ZERO);
            assert_eq!(resume.shared_end, None);
            assert_eq!(video.dash_info().unwrap()["windowEnd"].is_null(), !live);
            let next = dash.next(0., None).unwrap();
            assert_eq!(next.map(|b| b.period), live.then_some(seconds(4.)));
        }
    }
}
