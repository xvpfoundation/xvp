//! Cue lookup for canvas and adaptive playback. The host only has to rebuild
//! its overlay at a cue boundary or when a packet changes the active set.
use wasm_bindgen::prelude::*;
use xvp_core::captions::ass::{Appearance, Script};

/// Extract a bounded family key. Browser font validation is still required.
#[wasm_bindgen]
pub fn font_family(bytes: &[u8]) -> Option<String> {
    captions::ass::font_family(bytes)
}
use xvp_core::captions::{self, Cue, Direction, layout::CueBox};
use xvp_core::order::{rank, sort_by_key};
use xvp_core::reading::{Reading, Text, best};

/// The place of the subtitles that suit a viewer best, out of tracks in these languages. Forced
/// ones are for everybody. If only those are wanted, they belong to the sound.
#[wasm_bindgen]
pub fn preferred_subtitles(
    tracks: Vec<String>,
    forced: &[u8],
    languages: Vec<String>,
    only_forced: bool,
    sound: &str,
) -> Option<usize> {
    let offer: Vec<_> = tracks
        .iter()
        .zip(forced)
        .map(|(language, &forced)| Text {
            language,
            forced: forced != 0,
            ..Text::default()
        })
        .collect();
    if !only_forced {
        return best(&offer, &languages, false);
    }
    let reading = Reading {
        languages,
        forced_only: true,
        ..Reading::default()
    };
    reading.pick(offer, sound)
}

/// Schedule decoded bitmap sets while keeping their pixels in the host.
#[wasm_bindgen]
#[derive(Default)]
pub struct BitmapSchedule(captions::bitmap::Schedule);

#[wasm_bindgen]
impl BitmapSchedule {
    /// Begin an empty subtitle stream.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a display event, returning false if invalid or over budget.
    pub fn push(&mut self, start: f64, duration: f64, bytes: usize) -> bool {
        self.0.push(start, duration, bytes)
    }

    /// Index into the retained outputs.
    pub fn visible(&self, time: f64) -> Option<usize> {
        self.0.visible(time)
    }

    /// Number of leading host buffers to release.
    pub fn discard_before(&mut self, time: f64) -> usize {
        self.0.discard_before(time)
    }
}

/// Resolve up to 16 simultaneous cues from each of the two timelines. Each
/// row is left, top, width, height, flow (0 fixed, 1 horizontal, ±2 vertical).
/// Return the adjusted left and top of each box in the same picture space.
#[wasm_bindgen]
pub fn position_captions(width: f64, height: f64, rows: &[f64]) -> Option<Vec<f64>> {
    let (boxes, remainder) = rows.as_chunks::<5>();
    if !remainder.is_empty()
        || boxes.len() > 32
        || ![width, height].iter().all(|n| n.is_finite() && *n > 0.)
        || !rows.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let mut placed = Vec::with_capacity(boxes.len());
    for &[x, y, w, h, flow] in boxes {
        let b = CueBox {
            origin: [x, y],
            size: [w, h],
        };
        if w < 0. || h < 0. {
            return None;
        }
        let flow = match flow {
            0. => {
                placed.push(b);
                continue;
            }
            1. => Direction::Horizontal,
            2. => Direction::Right,
            -2. => Direction::Left,
            _ => return None,
        };
        placed.push(b.place([width, height], flow, &placed));
    }
    Some(placed.into_iter().flat_map(|b| b.origin).collect())
}

/// Closed captions in the pictures already read for playback.
#[wasm_bindgen]
pub struct FileCaptions {
    codec: String,
    config: Vec<u8>,
    captions: captions::broadcast::FileCaptions,
}

#[wasm_bindgen]
impl FileCaptions {
    /// Begin a new video track, with its decoder configuration if available.
    #[wasm_bindgen(constructor)]
    pub fn new(codec: String, extra: &[u8]) -> Self {
        Self {
            codec,
            config: extra.to_vec(),
            captions: Default::default(),
        }
    }

    /// Clear the decoder when returning to a key frame.
    pub fn seek(&mut self) {
        self.captions.seek();
    }

    /// A read before the new key frame failed. Keep its queued pictures.
    pub fn skip_gap(&mut self, time: f64) {
        self.captions.skip_gap(time);
    }

    /// Keep known screens when a new reader replaces unshown packets.
    pub fn discard_pending(&mut self) {
        self.captions.discard_pending();
    }

    /// Queue the captions of one encoded packet in decode order.
    pub fn push(&mut self, time: f64, data: &[u8]) {
        self.captions.push(&self.codec, &self.config, data, time);
    }

    /// Apply commands through a decoded picture, or all remaining commands at EOF.
    pub fn advance(&mut self, through: f64) -> bool {
        self.captions.advance(through)
    }

    /// Services that have produced text.
    pub fn services(&self) -> Vec<String> {
        self.captions
            .services()
            .iter()
            .map(|s| s.instream_id())
            .collect()
    }

    /// Copy the bounded history for one channel.
    pub fn snapshot(&self, id: &str) -> Option<CaptionTimeline> {
        let service = captions::broadcast::Service::parse(id)?;
        Some(CaptionTimeline::from_cues(self.captions.cues(service)))
    }
}

/// A sidecar document or a bounded window of demuxed text.
#[wasm_bindgen]
#[derive(Default)]
pub struct CaptionTimeline {
    cues: Vec<(Cue, Option<Appearance>)>,
    page: Option<Box<captions::teletext::Decoder>>,
    script: Script,
    // Maximum end time through each sidecar cue. A backward scan can stop
    // as soon as the remaining prefix has expired, even with overlapping cues.
    ends: Vec<f64>,
    bytes: usize,
    active: Vec<usize>,
    last: Option<f64>,
    next: f64,
}

impl CaptionTimeline {
    pub(crate) fn from_cues(cues: Vec<Cue>) -> Self {
        Self::from_events(cues.into_iter().map(|c| (c, None)).collect())
    }

    fn teletext(&mut self, data: &[u8], start: f64) -> bool {
        let page = self.page.get_or_insert_default();
        let closed = page.push(data, start);
        let next = page.current(f64::INFINITY);
        let open = self.cues.last().filter(|(cue, _)| cue.end == f64::INFINITY);
        if closed.is_none() && open.map(|(cue, _)| cue) == next.as_ref() {
            return false;
        }
        if let Some((cue, _)) = open {
            self.bytes -= cue.text.len();
            self.cues.pop();
            self.last = None;
        }
        for cue in closed.into_iter().chain(next) {
            self.add(cue, None);
        }
        true
    }

    fn from_events(mut cues: Vec<(Cue, Option<Appearance>)>) -> Self {
        sort_by_key(&mut cues, |cue| rank(cue.0.start));
        let ends = cues
            .iter()
            .scan(0_f64, |end, (cue, _)| {
                *end = end.max(cue.end);
                Some(*end)
            })
            .collect();
        Self {
            cues,
            ends,
            ..Self::default()
        }
    }
}

#[wasm_bindgen]
impl CaptionTimeline {
    /// Parse a UTF-8 sidecar. Invalid documents leave the previous track intact.
    /// Some old formats count in frames of the video, whose rate is optional.
    pub fn parse(document: &str, rate: Option<f64>) -> Option<CaptionTimeline> {
        captions::parse_styled(document, rate).map(Self::from_events)
    }

    /// A finite presentation bounds TTML paragraphs without an explicit end.
    pub fn for_media(document: &str, rate: Option<f64>, end: f64) -> Option<CaptionTimeline> {
        captions::parse_styled_for_media(document, rate, end).map(Self::from_events)
    }

    /// Create an empty packet timeline for a new reader.
    pub fn embedded() -> Self {
        Self::default()
    }

    /// Read static styles before the first Matroska event.
    pub fn script_header(&mut self, data: &[u8]) {
        if data.len() <= 256 * 1024
            && let Ok(text) = std::str::from_utf8(data)
        {
            self.script = Script::parse(text);
        }
    }

    /// Only a visible animated event needs another tick between cue boundaries.
    pub fn animated(&self) -> bool {
        self.active
            .iter()
            .any(|&i| self.cues[i].1.as_ref().is_some_and(Appearance::animated))
    }

    /// RGBA, relative size, keypad alignment, flags, outline and shadow pairs,
    /// optional anchor and, for animations, transform and active syllables.
    pub fn appearance(&self, index: usize) -> Option<Vec<f64>> {
        let (cue, source) = &self.cues[*self.active.iter().rev().nth(index)?];
        let source = source.as_ref()?;
        let frame = source.frame(self.last? - cue.start, cue.end - cue.start);
        let style = frame.as_ref().map_or(source, |f| &f.style);
        let mut values = vec![
            f64::from(style.rgba),
            style.size,
            f64::from(style.align),
            f64::from(style.flags),
        ];
        for effect in [style.outline, style.shadow] {
            let (size, color) = effect.unwrap_or((-1., 0));
            values.extend([size, f64::from(color)]);
        }
        if let Some(position) = style.position {
            values.extend(position);
        }
        if let Some(frame) = frame {
            values.resize(10, f64::NAN);
            values.push(frame.opacity);
            values.extend(frame.scale);
            values.extend([frame.rotation, f64::from(source.rgba)]);
            for part in frame.karaoke {
                values.extend([
                    f64::from(part.start),
                    f64::from(part.end),
                    part.progress,
                    f64::from(part.secondary),
                    f64::from(part.outline),
                ]);
            }
        }
        Some(values)
    }

    /// Never use this family key directly as a CSS declaration.
    pub fn family(&self, index: usize) -> Option<String> {
        self.cues[*self.active.iter().rev().nth(index)?]
            .1
            .as_ref()?
            .family
            .clone()
    }

    /// Add a sample of a text track.
    pub fn push(&mut self, start: f64, duration: f64, codec: &str, data: &[u8], lines: u8) -> bool {
        if codec == "dvb_teletext" {
            return self.teletext(data, start);
        }
        let end = start + duration;
        if !start.is_finite() || !end.is_finite() || end <= start {
            return false;
        }
        // In WebM the identifier and settings precede the text. A separate
        // reader can already have removed both, even for the same codec.
        let mut body = data;
        let mut placement = None;
        for line in 0..lines {
            let Some(at) = body.iter().position(|b| *b == b'\n') else {
                return false;
            };
            if line == 1
                && codec == "webvtt"
                && let Ok(settings) = std::str::from_utf8(&body[..at])
            {
                placement = captions::webvtt_placement(settings);
            }
            body = &body[at + 1..];
        }
        let Some((mut cue, appearance)) = captions::sample(codec, body, &self.script, start, end)
        else {
            return false;
        };
        cue.placement = placement.or(cue.placement);
        self.add(cue, appearance)
    }

    fn add(&mut self, cue: Cue, appearance: Option<Appearance>) -> bool {
        if self.cues.len() >= 2048 || self.bytes + cue.text.len() > 2 * 1024 * 1024 {
            return false;
        }
        self.ends.clear();
        self.bytes += cue.text.len();
        let index = self.cues.partition_point(|(old, _)| old.start <= cue.start);
        self.cues.insert(index, (cue, appearance));
        self.last = None;
        true
    }

    /// Release packet history behind the reader. A reverse seek opens a new reader.
    pub fn discard_before(&mut self, time: f64) {
        self.ends.clear();
        let previous = self.cues.len();
        self.cues.retain(|(cue, _)| {
            if cue.end > time {
                true
            } else {
                self.bytes -= cue.text.len();
                false
            }
        });
        if previous != self.cues.len() {
            self.last = None;
        }
    }

    /// Return true when the host needs fresh text. Bound concurrent boxes even
    /// for malicious documents with thousands of overlapping intervals.
    pub fn update(&mut self, time: f64) -> bool {
        if self
            .last
            .is_some_and(|last| time >= last && time < self.next)
        {
            self.last = Some(time);
            return false;
        }
        let stop = self.cues.partition_point(|(cue, _)| cue.start <= time);
        let mut next = self
            .cues
            .get(stop)
            .map_or(f64::INFINITY, |(cue, _)| cue.start);
        let first = self.ends[..self.ends.len().min(stop)].partition_point(|end| *end <= time);
        let active: Vec<_> = (first..stop)
            .rev()
            .filter(|&i| self.cues[i].0.end > time)
            .take(16)
            .collect();
        for &i in &active {
            next = next.min(self.cues[i].0.end);
        }
        let changed = self.last.is_none() || self.active != active;
        self.last = Some(time);
        self.next = next;
        self.active = active;
        changed
    }

    /// When the visible cues change next, as of the last update.
    pub fn next(&self) -> f64 {
        self.next
    }

    /// Count of visible cues.
    pub fn count(&self) -> usize {
        self.active.len()
    }

    /// Visible plain text in document order.
    pub fn text(&self, index: usize) -> Option<String> {
        Some(
            self.cues[*self.active.iter().rev().nth(index)?]
                .0
                .text
                .clone(),
        )
    }

    /// Whether any cue carries an image in place of text.
    pub fn has_pictures(&self) -> bool {
        self.cues.iter().any(|(cue, _)| cue.picture.is_some())
    }

    /// The compressed PNG of a visible IMSC cue, for the browser to decode.
    pub fn picture(&self, index: usize) -> Option<Vec<u8>> {
        let cue = &self.cues[*self.active.iter().rev().nth(index)?].0;
        Some(cue.picture.as_ref()?.png()?.to_vec())
    }

    /// Fractions of the video followed by the pixel dimensions of the image.
    pub fn picture_place(&self, index: usize) -> Option<Vec<f64>> {
        let cue = &self.cues[*self.active.iter().rev().nth(index)?].0;
        let picture = cue.picture.as_ref()?;
        let place = picture.place;
        Some(vec![
            place.left,
            place.top,
            place.width,
            place.height,
            f64::from(picture.width),
            f64::from(picture.height),
        ])
    }

    /// Whether a sidecar has authored appearance, including cues outside the current time.
    pub fn has_styles(&self) -> bool {
        self.cues.iter().any(|entry| entry.1.is_some())
    }

    /// RGBA per decoration run, or zero to inherit the viewer's foreground.
    pub fn colors(&self, index: usize) -> Option<Vec<u32>> {
        let cue = &self.cues[*self.active.iter().rev().nth(index)?].0;
        cue.styles.iter().any(|s| s.color.is_some()).then(|| {
            cue.styles
                .iter()
                .map(|s| s.color.map_or(0, |c| c << 8 | 255))
                .collect()
        })
    }

    /// UTF-16 start, end and decoration bits for each styled range.
    pub fn styles(&self, index: usize) -> Option<Vec<u16>> {
        let cue = &self.cues[*self.active.iter().rev().nth(index)?].0;
        (!cue.styles.is_empty()).then(|| {
            cue.styles
                .iter()
                .flat_map(|run| [run.start, run.end, u16::from(run.flags)])
                .collect()
        })
    }

    /// Half-open interval and optional placement. A single trailing field
    /// identifies a numbered line. Three fields give a region's index,
    /// line count and scroll direction. These settings are mutually exclusive.
    pub fn layout(&self, index: usize) -> Option<Vec<f64>> {
        let cue = &self.cues[*self.active.iter().rev().nth(index)?].0;
        let mut layout = Vec::with_capacity(match cue.placement {
            None => 2,
            Some(p) if p.region.is_some() => 12,
            Some(p) if p.line.is_some() => 10,
            Some(_) => 9,
        });
        layout.extend([cue.start, cue.end]);
        if let Some(p) = cue.placement {
            let direction = match p.direction {
                captions::Direction::Horizontal => 0.,
                captions::Direction::Left => -1.,
                captions::Direction::Right => 1.,
            };
            // 0/1 start/end, 2/3 physical left/right, 4/5 start/end
            // with a position anchor dependent on the cue's base direction.
            let alignment = if p.physical {
                p.align + 2.
            } else if p.logical_anchor {
                p.align + 4.
            } else {
                p.align
            };
            layout.extend([
                p.x,
                p.y,
                p.anchor_x,
                p.anchor_y,
                p.size.unwrap_or_default(),
                alignment,
                direction,
            ]);
            if let Some(region) = p.region {
                layout.extend([
                    f64::from(region.index),
                    f64::from(region.lines),
                    f64::from(u8::from(region.scroll_up)),
                ]);
            } else if let Some(line) = p.line {
                layout.push(f64::from(line));
            }
        }
        Some(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_captions_wait_for_earlier_b_pictures_and_flush_at_eof() {
        let mut file = FileCaptions::new("mpeg2video".into(), &[]);
        let erase = b"\0\0\x01\xb2GA94\x03\x41\xff\xfc\x94\x2c\xff";
        let paint = b"\0\0\x01\xb2GA94\x03\x42\xff\xfc\x94\x29\xfc\xc8\xe9\xff";
        file.push(0.100, erase);
        file.push(0.033, paint);
        assert!(file.services().is_empty());
        assert!(file.advance(0.033));
        assert_eq!(file.services(), ["CC1"]);
        let mut visible = file.snapshot("CC1").unwrap();
        visible.update(0.033);
        assert_eq!(visible.text(0).as_deref(), Some("Hi"));
        assert_eq!(visible.layout(0).unwrap()[..2], [0.033, f64::INFINITY]);
        assert!(file.advance(f64::INFINITY));
        let mut shown = file.snapshot("CC1").unwrap();
        shown.update(0.099);
        assert_eq!(shown.layout(0).unwrap()[..2], [0.033, 0.100]);
        shown.update(0.100);
        assert_eq!(shown.count(), 0);
        file.push(1., paint);
        file.discard_pending();
        assert!(!file.advance(f64::INFINITY));
        file.seek();
        assert_eq!(file.services(), ["CC1"]);
        assert!(file.snapshot("CC0").is_none());
    }

    #[test]
    fn zero_duration_teletext_keeps_the_current_page_until_the_next_header() {
        let mut pages = CaptionTimeline::embedded();
        let data = include_bytes!("../../../testdata/Teletext.ts");
        let mut packets = data
            .as_chunks::<188>()
            .0
            .iter()
            .filter(|packet| packet[..3] == [0x47, 0x41, 1])
            .map(|packet| &packet[13 + usize::from(packet[12])..]);
        let header = packets.next().unwrap();
        let row = packets.next().unwrap();
        assert!(!pages.push(0.5, 0., "dvb_teletext", header, 0));
        assert!(pages.push(0.54, 0., "dvb_teletext", row, 0));
        assert!(!pages.push(0.6, 0., "dvb_teletext", row, 0));
        pages.update(1.);
        assert_eq!(pages.text(0).as_deref(), Some("Hi"));
        assert_eq!(pages.layout(0).unwrap()[..2], [0.5, f64::INFINITY]);
        assert!(pages.push(2., 0., "dvb_teletext", header, 0));
        pages.update(2.);
        assert_eq!(pages.count(), 0);
        pages.update(1.);
        assert_eq!(pages.layout(0).unwrap()[..2], [0.5, 2.]);
        pages.discard_before(2.);
        assert_eq!(pages.bytes, 0);
    }

    #[test]
    fn geometry_is_bounded_and_preserves_fixed_dialogue() {
        let data = [12., 36., 20., 10., 0., 10., 35., 20., 10., 1.];
        assert_eq!(
            position_captions(60., 48., &data).unwrap(),
            [12., 36., 10., 26.]
        );
        assert_eq!(position_captions(0., 48., &data), None);
        assert_eq!(position_captions(60., 48., &[0.; 165]), None);
        assert_eq!(position_captions(60., 48., &[f64::NAN; 5]), None);
        assert_eq!(position_captions(60., 48., &data[..9]), None);
    }

    #[test]
    fn seek_across_overlaps_and_boundaries() {
        let mut track = CaptionTimeline::parse(
            "WEBVTT\n\n00:00.000 --> 00:04.000\nA\n\n00:01.000 --> 00:02.000 position:10%\nB",
            None,
        )
        .unwrap();
        assert!(track.update(1.));
        assert_eq!(track.count(), 2);
        assert_eq!(track.layout(1).unwrap()[2], 0.1);
        assert!(!track.update(1.8));
        assert_eq!(track.next(), 2.);
        assert!(track.update(2.));
        assert_eq!(track.text(0).as_deref(), Some("A"));
        assert!(track.update(4.));
        assert_eq!(track.next(), f64::INFINITY);
        assert_eq!(track.count(), 0);
        assert!(track.update(1.5));
        assert_eq!(track.count(), 2);
    }

    #[test]
    fn only_a_visible_image_lends_its_bytes() {
        let doc = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" s:extent="4px 4px"><head><layout>
            <region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/>
            </layout></head><body><div region="r" begin="1s" end="3s">
            <image type="image/png" s:extent="1px 1px" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="/>
            </div></body></tt>"#;
        let mut track = CaptionTimeline::parse(doc, None).unwrap();
        assert!(track.has_pictures());
        assert!(track.picture(0).is_none());
        assert!(track.update(1.));
        assert!(track.picture(0).unwrap().starts_with(b"\x89PNG"));
        assert_eq!(
            track.picture_place(0).unwrap(),
            [0.25, 0.5, 0.25, 0.25, 1., 1.]
        );
        assert!(track.update(3.));
        assert!(track.picture(0).is_none());
    }

    #[test]
    fn colors_follow_utf16_runs_and_authored_styles_are_known_before_playback() {
        let mut track = CaptionTimeline::parse(
            "WEBVTT\n\n00:01.000 --> 00:03.000\n<c.red>山</c><b>B</b>\n",
            None,
        )
        .unwrap();
        assert!(!track.has_styles());
        assert!(track.update(1.));
        assert_eq!(track.colors(0), Some(vec![0xff0000ff, 0]));
        assert_eq!(track.colors(1), None);
    }

    #[test]
    fn styles_follow_the_correct_event_after_seek_ordering_and_eviction() {
        let header = "[V4+ Styles]\nFormat: Name, Fontname, Bold\nStyle: Main,Title,-1\n[Events]\n";
        let mut track = CaptionTimeline::parse(&format!(
            "{header}Dialogue: 0,0:00:02.00,0:00:05.00,Main,,0,0,0,,Later\nDialogue: 0,0:00:00.00,0:00:04.00,Missing,,0,0,0,,Earlier"
        ), None).unwrap();
        assert!(track.has_styles());
        assert!(track.update(3.));
        assert_eq!(track.family(0), None);
        assert_eq!(track.family(1).as_deref(), Some("Title"));
        assert!(track.update(1.));
        assert_eq!(track.appearance(0), None);
        assert_eq!(track.count(), 1);
        let mut packets = CaptionTimeline::embedded();
        packets.script_header(header.as_bytes());
        assert!(packets.push(0., 1., "ass", b"0,0,Missing,,0,0,0,,Other", 0));
        assert!(packets.push(0., 3., "ass", b"1,0,Main,,0,0,0,,Title", 0));
        packets.discard_before(2.);
        assert!(packets.update(2.));
        assert_eq!(packets.family(0).as_deref(), Some("Title"));
        assert_eq!(packets.appearance(0).unwrap()[3], 1.);
    }

    #[test]
    fn sample_active_ass_effects_without_changing_cue_boundaries() {
        let mut packets = CaptionTimeline::embedded();
        packets.script_header(include_bytes!("../../../testdata/Styled.ass"));
        assert!(packets.push(1., 3., "ass", br"0,0,Default,,0,0,0,,{\move(100,30,500,30,0,2000)\fad(1000,500)\t(0,2000,\fscx140\frz20)\kf100}Yel{\ko50}low", 0));
        assert!(packets.update(1.));
        assert!(packets.animated());
        assert!(!packets.update(1.5));
        assert_eq!(packets.next(), 4.);
        let at = packets.appearance(0).unwrap();
        assert_eq!(&at[8..14], &[200. / 640., 30. / 360., 0.5, 1.1, 1., 5.]);
        assert_eq!(&at[15..18], &[0., 3., 0.5]);
        assert_eq!(&at[20..23], &[3., 6., 0.]);
        assert_eq!(at[24], 0.);
        assert!(!packets.update(2.5));
        assert_eq!(packets.appearance(0).unwrap()[17], 1.);
        assert!(!packets.update(1.5));
        assert_eq!(packets.appearance(0).unwrap(), at);
        assert!(packets.update(4.));
        assert!(!packets.animated());
    }

    #[test]
    fn outlines_and_shadows_scale_with_the_picture() {
        let header = "PlayResY: 400\n[V4+ Styles]\nFormat: Name, Outline, Shadow, OutlineColour, BackColour\nStyle: Main,2,1,&H000000FF,&H8000FF00";
        let mut packets = CaptionTimeline::embedded();
        packets.script_header(header.as_bytes());
        assert!(packets.push(0., 1., "ass", b"0,0,Main,,0,0,0,,Title", 0));
        assert!(packets.push(
            1.,
            1.,
            "ass",
            br"1,0,Main,,0,0,0,,{\bord0.5\shad0\3c&HFF0000&}Sign",
            0,
        ));
        assert!(packets.update(0.));
        let style = packets.appearance(0).unwrap();
        assert_eq!(
            style.get(4..8),
            Some(
                &[
                    2. / 400.,
                    f64::from(0xff0000ffu32),
                    1. / 400.,
                    f64::from(0x00ff007fu32)
                ][..]
            )
        );
        assert!(packets.update(1.));
        let next = packets.appearance(0).unwrap();
        assert_eq!(
            next.get(4..8),
            Some(&[0.5 / 400., 65535., 0., f64::from(0x00ff007fu32)][..])
        );
    }

    #[test]
    fn webm_cues_have_the_same_place_as_the_file() {
        let mut file = CaptionTimeline::parse(
            "WEBVTT\n\n00:00.000 --> 00:01.000 line:0 align:start\nAbove",
            None,
        )
        .unwrap();
        let mut track = CaptionTimeline::embedded();
        assert!(track.push(0., 1., "webvtt", b"first\nline:0 align:start\nAbove", 2));
        file.update(0.);
        track.update(0.);
        assert!(file.layout(0).is_some());
        assert_eq!(track.layout(0), file.layout(0));
        assert_eq!(track.text(0), file.text(0));
        assert!(track.push(1., 1., "webvtt", b"\ninvalid\nNext", 2));
        track.update(1.);
        assert_eq!(track.text(0).as_deref(), Some("Next"));
        assert!(!track.push(2., 1., "webvtt", b"missing\nsettings", 2));
        assert!(track.push(2., 1., "webvtt", b"One\nTwo", 0));
        track.update(2.);
        assert_eq!(track.text(0).as_deref(), Some("One\nTwo"));
    }

    #[test]
    fn packet_bounds_and_eviction() {
        let mut track = CaptionTimeline::embedded();
        assert!(!track.push(1., 1., "mov_text", &[0, 3, 0], 0));
        assert!(track.push(1., 1., "mov_text", b"\0\x02HiSTYLE", 0));
        assert!(track.push(0., 3., "ass", b"0,0,x,x,0,0,0,,Hey", 0));
        track.update(1.);
        assert_eq!(track.text(1).as_deref(), Some("Hi"));
        track.discard_before(2.);
        assert!(track.update(2.));
        assert_eq!(track.text(0).as_deref(), Some("Hey"));
        assert_eq!(track.bytes, 3);
    }
}

/// A Blu-ray sidecar uses the same display sets as an embedded PGS track.
/// Only a change of screen needs pixels to cross into the page.
#[wasm_bindgen]
pub struct DiscCaptions(captions::pictures::Sup);

#[wasm_bindgen]
impl DiscCaptions {
    /// Index the file, leaving its objects compressed.
    pub fn parse(file: &[u8]) -> Option<DiscCaptions> {
        captions::pictures::Sup::parse(file).map(Self)
    }

    /// Whether a different set of pictures is on screen now.
    pub fn update(&mut self, time: f64) -> bool {
        self.0.update(time)
    }

    /// The next change in seconds.
    pub fn next_change(&self) -> f64 {
        self.0.next_change()
    }

    /// Pixel dimensions followed by left, top, width and height in shares of the video.
    pub fn place(&self, index: usize) -> Option<Vec<f64>> {
        let picture = self.0.pictures().get(index)?;
        let place = picture.place;
        Some(vec![
            f64::from(picture.width),
            f64::from(picture.height),
            place.left,
            place.top,
            place.width,
            place.height,
        ])
    }

    /// Canvas ImageData takes straight RGBA.
    pub fn rgba(&self, index: usize) -> Option<Vec<u8>> {
        let picture = self.0.pictures().get(index)?;
        let colors = picture
            .colors()
            .map(|argb| argb.rotate_left(8).to_be_bytes());
        let mut pixels = Vec::with_capacity(picture.dots().len() * 4);
        for &dot in picture.dots() {
            pixels.extend_from_slice(&colors[usize::from(dot)]);
        }
        Some(pixels)
    }
}
