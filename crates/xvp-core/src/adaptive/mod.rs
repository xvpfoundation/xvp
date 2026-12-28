//! Portable adaptive streaming. All references remain relative to a response URL
//! until the host applies its URL and origin policy.

pub mod cmaf;
pub mod dash;
pub mod events;
pub mod hls;
pub mod smooth;

mod shape;
pub use shape::Shape;

use crate::{language::parts, time::Time};
use std::{sync::Arc, time::Duration};

/// A manifest can describe many more segments than its text size suggests.
pub const MAX_SEGMENTS: usize = 32_768;
/// Addresses that a DASH manifest can list for all renditions together. A template costs
/// nothing, but a download writes an address for every segment.
pub const MAX_ADDRESSES: usize = 4 * MAX_SEGMENTS;
/// Renditions kept per kind. A longer ladder plays from its first entries.
const MAX_VARIANTS: usize = 256;
/// Largest HLS playlist or DASH manifest. A day of two-second segments with
/// signed URLs fits. A channel list has its own limit in [`crate::playlist`].
pub const MAX_MANIFEST_BYTES: usize = 8 * 1024 * 1024;
const MAX_REFERENCE: usize = 4096;
type Result<T> = std::result::Result<T, &'static str>;

/// Refuse a web page in place of a stream. A hotel asks for the name of its guest like this.
pub(crate) fn refuse_page(text: &str) -> Result<()> {
    let mut start = text.trim_start_matches('\u{feff}').trim_start();
    // XHTML can say first that it is XML.
    if start.starts_with("<?xml")
        && let Some((_, rest)) = start.split_once("?>")
    {
        start = rest.trim_start();
    }
    // The name has to end there. `<html:MPD>` is a manifest.
    let is = |name: &str| {
        let (tag, rest) = start.split_at_checked(name.len()).unwrap_or_default();
        let ends = rest.is_empty() || rest.starts_with([' ', '\t', '\r', '\n', '/', '>']);
        ends && tag.eq_ignore_ascii_case(name)
    };
    if is("<!doctype html") || is("<html") {
        return Err("The address leads to a web page.");
    }
    Ok(())
}

/// Match the requested language first. Several can stand there with commas in
/// between, the best one first. Three letters mean the same as two. Within a language
/// tier prefer the requested description role. Equal ranks keep manifest order, and
/// without a match the default of the manifest stays.
pub fn preferred_audio_track<'a>(
    tracks: impl Iterator<Item = (&'a str, bool)>,
    requested: &str,
    description: Option<bool>,
) -> usize {
    let rank = |tag: &str| {
        let (language, region) = parts(tag);
        // Any track of a language is better than the best one of the next.
        let ranks = requested.split(',').zip((0..).step_by(2));
        let mut ranks = ranks.filter_map(|(requested, rank)| {
            let (wanted, place) = parts(requested.trim());
            let related = language.eq_ignore_ascii_case(wanted);
            related.then_some(rank + usize::from(!region.eq_ignore_ascii_case(place)))
        });
        ranks.next().unwrap_or(usize::MAX)
    };
    tracks
        .enumerate()
        .min_by_key(|(_, (tag, described))| {
            let rank = if requested.is_empty() { 0 } else { rank(tag) };
            (rank, description.is_some_and(|want| want != *described))
        })
        .map_or(0, |(index, _)| index)
}

/// A resource, optionally a byte slice with an inclusive last byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    /// URI reference, resolved against the containing manifest.
    pub path: String,
    /// First and last byte of a partial resource.
    pub range: Option<(u64, u64)>,
}

impl Resource {
    fn new(path: &str, range: Option<(u64, u64)>) -> Result<Self> {
        if path.is_empty() || path.len() > MAX_REFERENCE || path.chars().any(char::is_control) {
            return Err("Invalid media reference.");
        }
        if let Some((first, last)) = range
            && (last < first || last > 9_007_199_254_740_991 || last - first >= 64 * 1024 * 1024)
        {
            return Err("Invalid segment byte range.");
        }
        Ok(Self {
            path: path.into(),
            range,
        })
    }
}

/// One media interval on the presentation clock.
#[derive(Clone, Debug)]
pub struct Segment {
    /// Media object.
    pub media: Resource,
    /// Initialization object shared by consecutive fragments.
    pub init: Option<Arc<Resource>>,
    /// Monotonic index, stable across live playlist reloads.
    pub number: u64,
    /// Partial segment within a low-latency HLS media sequence.
    pub part: Option<hls::Part>,
    /// Discontinuity sequence for timestamp resets.
    pub epoch: u64,
    /// Presentation position of the first frame.
    pub start: Time,
    /// Up to the start of what follows, so neighbors meet exactly.
    pub duration: Time,
    /// Full-segment encryption, if declared.
    pub encryption: Option<Arc<hls::Encryption>>,
    /// Encryption of the initialization object, if declared.
    pub init_encryption: Option<Arc<hls::Encryption>>,
}

/// What automatic selection knows about one video rendition.
#[derive(Clone, Copy, Debug)]
pub struct Rung<'a> {
    /// Advertised bits per second.
    pub bandwidth: u64,
    /// Width times height, or height alone. Zero where unknown.
    pub size: f64,
    /// PQ and HLG are high dynamic range. Everything else counts as SDR.
    pub range: Option<&'a str>,
    /// CODECS or a MIME type that contains them.
    pub codecs: &'a str,
}

impl Rung<'_> {
    fn range(&self) -> &str {
        self.range.filter(|r| *r != "SDR").unwrap_or_default()
    }

    /// How far each bit goes, compared with H.264.
    fn gain(&self) -> f64 {
        let has = |names: &[&str]| names.iter().any(|name| self.codecs.contains(name));
        if has(&["av01", "av02", "vvc1", "vvi1"]) {
            2.
        } else if has(&["hvc1", "hev1", "dvh1", "dvhe", "vp09"]) {
            1.6
        } else {
            1.
        }
    }

    /// Whether another rendition gives a better picture for no more data. A
    /// slightly better one is not worth a change of codec either.
    fn beaten_by(&self, other: &Self) -> bool {
        let quality = |rung: &Self| rung.bandwidth as f64 * rung.gain();
        other.bandwidth <= self.bandwidth
            && (other.size > self.size && self.size > 0.
                || other.size == self.size
                    && other.gain() > self.gain()
                    && 1.1 * quality(other) >= quality(self))
    }
}

/// Width and height in a label such as `1920x1080` or `1080p`. Zero where
/// unknown.
pub fn dimensions(label: &str) -> (f64, f64) {
    let number = |text: &str| text.parse::<u32>().map_or(0., f64::from);
    match label.split_once('x') {
        Some((width, height)) => (number(width), number(height)),
        None => (0., label.strip_suffix('p').map_or(0., number)),
    }
}

/// The renditions that automatic selection chooses from, in the same order.
/// They share one dynamic range, because a change of it is visible, and leave
/// out each one that costs more than a better picture. A ladder that repeats
/// every size in several codecs then behaves like one good ladder.
pub fn ladder(rungs: &[Rung<'_>], high_dynamic_range: bool) -> Vec<usize> {
    let cheapest = |range: &str| {
        let rates = rungs.iter().filter(|r| r.range() == range);
        rates.map(|r| r.bandwidth).min()
    };
    let standard = cheapest("");
    // High dynamic range must not cost a viewer on a slow link the picture.
    let affordable = |rate: &u64| standard.is_none_or(|low| *rate <= (2 * low).max(1_000_000));
    let high = ["PQ", "HLG"]
        .into_iter()
        .find(|range| cheapest(range).as_ref().is_some_and(affordable));
    let range = match (high, standard) {
        (Some(high), Some(_)) if high_dynamic_range => high,
        (_, Some(_)) => "",
        (high, None) => high.unwrap_or_default(),
    };
    let fits = |r: &Rung<'_>| r.range() == range;
    (0..rungs.len())
        .filter(|&i| fits(&rungs[i]) && !rungs.iter().any(|r| fits(r) && rungs[i].beaten_by(r)))
        .collect()
}

/// Pick the last segment starting at or before the playhead.
pub fn locate(segments: &[Segment], position: Time) -> usize {
    segments
        .partition_point(|s| s.start <= position)
        .saturating_sub(1)
}

/// Estimate throughput from segment transfers. A conservative start and
/// a slower upward response keep individual cached requests from dominating.
#[derive(Clone, Default)]
pub struct Throughput {
    rate: Option<f64>,
    samples: u32,
    /// The shortest time from a request to the beginning of its answer, in seconds.
    wait: Option<f64>,
}

/// What is here sooner than this many seconds comes from a cache, or from so near that it
/// makes no difference.
const NEAR: f64 = 0.005;

/// The first transfers of a stream are its smallest, so latency and a cold
/// connection weigh most on them. Let the next few correct that estimate at
/// an even weight, or playback stays on the lowest rendition for many
/// segments on a link that can carry a higher one.
const EARLY_SAMPLES: u32 = 4;

/// Expect so much of the speed from a server that nothing came from so far.
const ELSEWHERE: f64 = 0.5;

impl Throughput {
    /// Account for an actual media transfer, excluding decoding and append time.
    pub fn observe(&mut self, bytes: u32, elapsed_ms: f64) {
        if bytes == 0 || !elapsed_ms.is_finite() || elapsed_ms <= 0.0 {
            return;
        }
        let rate = f64::from(bytes) * 8000.0 / elapsed_ms.max(15.0);
        self.samples = self.samples.saturating_add(1);
        let weight = self.weight();
        self.rate = Some(match self.rate {
            Some(old) if rate > old => old * (1.0 - weight) + rate * weight,
            _ => rate,
        });
    }

    /// Account for an answer of any size that began after this time.
    pub fn observe_wait(&mut self, wait: Duration) {
        let wait = wait.as_secs_f64();
        if wait >= NEAR && self.wait.is_none_or(|least| wait < least) {
            self.wait = Some(wait);
        }
    }

    /// Account for a transfer that took `all` this time, whose first `wait` the answer had
    /// not begun. That says nothing about the speed, but every small segment pays it again.
    /// What goes beyond the usual wait counts as transfer: something in between can hold
    /// back an answer until it has all of it, and then the speed hides in the wait.
    pub fn observe_answer(&mut self, bytes: u32, all: Duration, wait: Duration) {
        if bytes == 0 || all.is_zero() {
            return;
        }
        self.observe_wait(wait);
        let flow = all.as_secs_f64() - wait.as_secs_f64().min(self.usual_wait());
        self.observe(bytes, flow.max(0.001) * 1000.0);
    }

    /// How many seconds pass before an answer begins, as far as anybody knows.
    pub fn usual_wait(&self) -> f64 {
        self.wait.unwrap_or(0.0)
    }

    fn weight(&self) -> f64 {
        if self.samples <= EARLY_SAMPLES {
            0.5
        } else {
            0.2
        }
    }

    /// What to expect of a stream from the same server, until its first transfer corrects that.
    #[must_use]
    pub fn hand_on(&self) -> Self {
        Self {
            samples: 0,
            ..self.clone()
        }
    }

    /// The same for one from another server. That can be slower, and nobody knows how long it
    /// takes to answer.
    #[must_use]
    pub fn hand_on_elsewhere(&self) -> Self {
        Self {
            rate: self.rate.map(|rate| rate * ELSEWHERE),
            ..Self::default()
        }
    }

    /// Whether all that is known comes from another stream.
    pub fn is_expected(&self) -> bool {
        self.rate.is_some() && self.samples == 0
    }

    /// Bits per second, once something was measured.
    pub fn rate(&self) -> Option<u64> {
        self.rate.map(|rate| rate as u64)
    }

    /// How long so many bits take in this many requests, one after the other. None if
    /// nothing was measured.
    pub fn takes(&self, bits: f64, requests: f64) -> Option<Duration> {
        let seconds = self.usual_wait() * requests + bits / self.rate?;
        Duration::try_from_secs_f64(seconds).ok()
    }

    /// Return the highest affordable variant index in an ascending bitrate list.
    pub fn select(&self, bitrates: impl Iterator<Item = u64>) -> usize {
        self.select_share(bitrates, 0.75)
    }

    /// The same for segments that are asked for one by one and last so long each.
    pub fn select_segments(&self, bitrates: impl Iterator<Item = u64>, length: Time) -> usize {
        let waits = self.usual_wait() / length.as_seconds().max(0.001);
        self.select_share(bitrates, 0.75 - waits)
    }

    fn select_share(&self, bitrates: impl Iterator<Item = u64>, share: f64) -> usize {
        let budget = self.rate.unwrap_or(0.0) * share;
        bitrates
            .take_while(|&rate| rate as f64 <= budget)
            .count()
            .saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_language_matching_is_stable() {
        let tags = ["en", "pt-BR", "pt-PT", ""];
        for (requested, expected) in [
            ("PT-pt", 2),
            ("pt", 1),
            ("pt-AO", 1),
            ("es", 0),
            ("", 0),
            ("es,pt-PT,en", 2),
            ("es, pt-AO, en", 1),
            ("es,it", 0),
            ("eng-US,por-PT", 0),
            ("por-PT,eng", 2),
        ] {
            let tracks = tags.into_iter().map(|tag| (tag, false));
            assert_eq!(preferred_audio_track(tracks, requested, None), expected);
        }
    }

    #[test]
    fn description_respects_language_tiers_and_explicit_standard_audio() {
        let choices = [
            ("en", false),
            ("en", true),
            ("fr", true),
            ("fr", false),
            ("fr-CA", false),
        ];
        let pick = |tag, role| preferred_audio_track(choices.into_iter(), tag, role);
        assert_eq!(pick("", Some(true)), 1);
        assert_eq!(pick("en", None), 0);
        assert_eq!(pick("EN-us", Some(true)), 1);
        assert_eq!(pick("fr", Some(false)), 3);
        assert_eq!(pick("fr", None), 2);
        assert_eq!(pick("fr-CA", Some(true)), 4);
        assert_eq!(pick("de", Some(true)), 1);
        assert_eq!(pick("de", None), 0);
    }

    fn rung<'a>(bandwidth: u64, size: f64, range: Option<&'a str>, codecs: &'a str) -> Rung<'a> {
        Rung {
            bandwidth,
            size,
            range,
            codecs,
        }
    }

    #[test]
    fn a_ladder_in_two_codecs_offers_the_better_picture_for_the_data() {
        let rungs = [
            rung(600, 360., None, "hvc1.1"),
            rung(900, 360., None, "avc1.4d"),
            rung(1_800, 720., None, "hvc1.1"),
            rung(3_000, 720., None, "avc1.64"),
            rung(3_200, 1080., None, "hvc1.1"),
            rung(5_800, 1080., None, "avc1.64"),
        ];
        assert_eq!(ladder(&rungs, false), [0, 2, 4, 5]);
        // One codec at several rates and unknown sizes keep every step.
        let plain = [1_000, 2_000, 4_000].map(|b| rung(b, 720., None, "avc1.64"));
        assert_eq!(ladder(&plain, true), [0, 1, 2]);
        let unknown = [1_000, 2_000].map(|b| rung(b, 0., None, ""));
        assert_eq!(ladder(&unknown, true), [0, 1]);
        // Copies of one rendition do not remove each other.
        let twins = [rung(1_000, 720., None, "avc1"); 2];
        assert_eq!(ladder(&twins, true), [0, 1]);
    }

    #[test]
    fn automatic_selection_stays_in_one_dynamic_range() {
        let mut rungs = [
            rung(1_000_000, 720., Some("SDR"), "hvc1.1"),
            rung(1_500_000, 720., Some("PQ"), "hvc1.2"),
            rung(5_000_000, 1080., None, "hvc1.1"),
            rung(6_000_000, 1080., Some("PQ"), "hvc1.2"),
        ];
        assert_eq!(ladder(&rungs, true), [1, 3]);
        assert_eq!(ladder(&rungs, false), [0, 2]);
        assert_eq!(ladder(&rungs[3..], false), [0]);
        // Only a very large picture has high dynamic range here.
        rungs[1].range = None;
        rungs[3].bandwidth = 20_000_000;
        assert_eq!(ladder(&rungs, true), [0, 1, 2]);
        assert!(ladder(&[], true).is_empty());
    }

    #[test]
    fn early_samples_correct_a_slow_first_transfer() {
        let levels = [600_000, 2_400_000, 5_000_000];
        let mut speed = Throughput::default();
        // A first segment that shared the link, then two at the link's rate.
        speed.observe(250_000, 800.);
        assert_eq!(speed.select(levels.into_iter()), 0);
        speed.observe(350_000, 560.);
        assert_eq!(speed.select(levels.into_iter()), 1);
        // Later samples move the estimate slowly, so one fast transfer from
        // a cache cannot lift playback to the top rendition.
        let mut settled = Throughput::default();
        for _ in 0..6 {
            settled.observe(300_000, 1000.);
        }
        settled.observe(2_000_000, 1000.);
        assert_eq!(settled.select(levels.into_iter()), 1);
    }

    #[test]
    fn the_wait_for_an_answer_is_a_price_of_every_segment_and_not_of_every_byte() {
        let levels = [500_000, 4_000_000, 16_000_000, 40_000_000];
        let ms = Duration::from_millis;
        let mut speed = Throughput::default();
        assert_eq!(speed.takes(1., 1.), None);
        // 20 KB at 50 Mbit/s from a server that is far away.
        for _ in 0..8 {
            speed.observe_answer(62_500, ms(130), ms(120));
        }
        // Nothing seems faster than what 15 milliseconds can show.
        assert_eq!(speed.rate(), Some(33_333_333));
        let select = |ms| speed.select_segments(levels.into_iter(), Time::from_millis(ms));
        assert_eq!([4_000, 333, 170, 100].map(select), [2, 1, 0, 0]);
        assert_eq!(speed.takes(1_000_000., 1.), Some(ms(150)));
        assert_eq!(speed.takes(1_000_000., 3.), Some(ms(390)));

        // What was here already says nothing.
        let before = speed.takes(1., 1.);
        speed.observe_answer(62_500, ms(0), ms(0));
        speed.observe_wait(ms(2));
        assert_eq!(speed.takes(1., 1.), before);
    }

    #[test]
    fn a_wait_that_small_answers_do_not_have_is_part_of_the_transfer() {
        let ms = Duration::from_millis;
        // Something in between has all of it before it hands over the first byte.
        let mut speed = Throughput::default();
        speed.observe_wait(ms(50));
        speed.observe_answer(250_000, ms(1_050), ms(1_049));
        assert_eq!(speed.rate(), Some(2_000_000));
        assert_eq!(speed.takes(2_000_000., 1.), Some(ms(1_050)));
    }

    #[test]
    fn the_first_transfer_corrects_what_another_stream_has_measured() {
        let ms = Duration::from_millis;
        assert!(!Throughput::default().hand_on().is_expected());
        let mut speed = Throughput::default();
        for _ in 0..8 {
            speed.observe_answer(1_000_000, ms(1_020), ms(20));
        }
        let known = |speed: &Throughput| (speed.rate(), speed.usual_wait());
        let (same, other) = (speed.hand_on(), speed.hand_on_elsewhere());
        assert_eq!(known(&same), (Some(8_000_000), 0.02));
        assert_eq!(known(&other), (Some(4_000_000), 0.));
        assert!(!speed.is_expected() && same.is_expected() && other.is_expected());
        // The other one takes much longer to get as far.
        speed.observe(2_000_000, 1000.);
        assert_eq!(speed.rate(), Some(9_600_000));
        for (mut next, rate) in [(same, 12_000_000), (other, 10_000_000)] {
            next.observe(2_000_000, 1000.);
            assert_eq!(next.rate(), Some(rate));
            assert!(!next.is_expected());
        }
    }

    #[test]
    fn step_down_immediately_on_bandwidth_loss() {
        let mut speed = Throughput::default();
        let levels = [250_000, 1_000_000, 4_000_000];
        assert_eq!(speed.select(levels.into_iter()), 0);
        speed.observe(500_000, 1000.);
        assert_eq!(speed.select(levels.into_iter()), 1);
        speed.observe(20_000, 1000.);
        assert_eq!(speed.select(levels.into_iter()), 0);
    }
}
