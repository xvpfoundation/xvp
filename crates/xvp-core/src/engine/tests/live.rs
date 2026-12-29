//! A simulated live service with ads, and what the engine makes of it.

use super::*;

/// How many segments exist at the start.
const BEFORE: i64 = 10;
/// How many a manifest lists. Lists with parts are longer, so that a server may
/// leave out what is known.
const WINDOW: i64 = 6;
const LONG: i64 = 10;
/// How long a server keeps a segment that it no longer lists.
const GRACE: i64 = 3;
/// An unfinished segment is available in pieces of this length.
pub const PART: i64 = 500;
/// How much later than the picture HLS sound is listed, unless a test says more.
const LATE: i64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Hls,
    /// HLS with unfinished segments and answers that wait for news.
    Parts,
    Dash,
    /// DASH with a second period after 30 seconds.
    Periods,
}

const KINDS: [Kind; 4] = [Kind::Hls, Kind::Parts, Kind::Dash, Kind::Periods];

#[derive(Clone, Copy)]
pub(super) struct Live {
    pub kind: Kind,
    /// The last segment ever.
    pub last: i64,
    /// How many segments the service lists.
    pub window: i64,
    /// How many it keeps after that.
    pub grace: i64,
    /// A segment that is listed but does not exist.
    pub lacks: i64,
    /// A segment whose second part does not exist, which its list says.
    pub torn: i64,
    /// Whether the address is that of a playlist without a master.
    pub single: bool,
    /// The length of the segments that carry the sound.
    pub sound: i64,
    /// How much later than the picture HLS lists the sound.
    pub late: i64,
    /// How much later than its clock says a DASH service has a segment.
    pub tardy: i64,
    /// After how many seconds a DASH manifest wants to be read again.
    pub update: i64,
    /// Whether a DASH manifest says from the beginning when the show ends.
    pub planned: bool,
    /// Whether the best quality of a DASH show comes and goes.
    pub fickle: bool,
    /// Whether a DASH show has no pictures.
    pub mute: bool,
    /// Whether a DASH manifest announces something for every ten seconds of the show.
    pub announces: bool,
    /// Whether the last DASH manifest of a show with periods has lost the first one.
    pub forgets: bool,
    /// Whether an HLS show has subtitles, and how much further they count.
    pub subtitles: Option<i64>,
    /// Whether a server that promises to wait for news answers at once.
    pub hasty: bool,
    pub report: bool,
}

/// One segment: where it is in the show, on the clock of its recording, how long
/// it takes and which recording that is.
struct Piece {
    moment: i64,
    clock: i64,
    length: i64,
    epoch: i64,
}

impl Live {
    /// Every twenty seconds there is an ad of four, with a clock of its own. A
    /// recording starts with a new segment.
    fn piece(&self, quality: &str, number: i64) -> Piece {
        let length = if quality == "sound" {
            self.sound
        } else {
            SEGMENT
        };
        let (mut left, mut start) = (number - 1, 0);
        let mut epoch = 0;
        loop {
            let ad = epoch % 2 == 1;
            let all = match epoch {
                _ if !self.is_hls() => i64::MAX / 2,
                0 => 8_000,
                _ if ad => 4_000,
                _ => 16_000,
            };
            let count = all.div_euclid(length) + i64::from(all % length > 0);
            if left < count {
                let moment = start + left * length;
                let base = match self.kind {
                    Kind::Periods if moment >= 30_000 => ORIGIN - 30_000,
                    Kind::Periods | Kind::Dash => ORIGIN,
                    _ if ad => -start,
                    _ => 1_000_000,
                };
                let end = (start + all).min(self.last * SEGMENT);
                return Piece {
                    moment,
                    clock: base + moment,
                    length: length.min(end - moment),
                    epoch,
                };
            }
            (left, start, epoch) = (left - count, start + all, epoch + 1);
        }
    }

    /// When a segment of the picture starts in the show.
    pub fn moment(&self, number: &str) -> Time {
        ms(self.piece("v360", number.parse().unwrap()).moment)
    }

    /// What the simulator calls the place of it.
    pub fn place(&self, number: &str) -> i64 {
        self.piece("v360", number.parse().unwrap()).moment / SEGMENT
    }

    /// Every segment of a quality.
    fn pieces(&self, quality: &str) -> impl DoubleEndedIterator<Item = (i64, Piece)> {
        let all = (1..=self.last * 2).map(|number| (number, self.piece(quality, number)));
        let all: Vec<_> = all.take_while(|(_, piece)| piece.length > 0).collect();
        all.into_iter()
    }

    fn is_hls(&self) -> bool {
        matches!(self.kind, Kind::Hls | Kind::Parts)
    }

    fn late(&self, quality: &str) -> i64 {
        if quality == "sound" && self.is_hls() {
            self.late
        } else {
            0
        }
    }

    /// When a segment exists, or one part of it.
    pub fn ready(&self, quality: &str, number: i64, part: Option<i64>) -> i64 {
        let Piece { moment, length, .. } = self.piece(quality, number);
        let until = part.map_or(length, |part| length.min((part + 1) * PART));
        moment - BEFORE * SEGMENT + until + self.late(quality)
    }

    /// A segment and which part of it a path means.
    fn parse<'a>(&self, path: &'a str) -> (&'a str, i64, Option<i64>) {
        let (quality, name) = path.split_once('/').unwrap();
        let (number, part) = match name.split_once('.') {
            Some((number, part)) => (number, Some(part.parse().unwrap())),
            None => (name, None),
        };
        let number: i64 = number.parse().unwrap();
        // The second period counts from 101.
        let length = if quality == "sound" {
            self.sound
        } else {
            SEGMENT
        };
        let number = match number {
            101.. if self.kind == Kind::Periods => number - 100 + 30_000 / length,
            _ => number,
        };
        (quality, number, part)
    }

    pub fn has(&self, path: &str, now: u64) -> bool {
        let (quality, number, part) = self.parse(path);
        let ready = self.ready(quality, number, part) + self.tardy;
        let Piece { moment, length, .. } = self.piece(quality, number);
        let gone = ready + (self.window + self.grace) * SEGMENT;
        // A finished show with periods stays as a film, and so does what the
        // last HLS playlist lists. Without periods less is left than was listed.
        let kept = match self.kind {
            Kind::Periods => 0,
            Kind::Dash => self.last - 2,
            _ => self.last - self.window,
        };
        let film = self.is_over(now as i64) && moment + length > kept * SEGMENT;
        let torn = number == self.torn && part == Some(1);
        let exists = ready <= now as i64 && length > 0 && number != self.lacks && !torn;
        exists && (film || (now as i64) < gone)
    }

    fn is_over(&self, now: i64) -> bool {
        self.ready("", self.last, None) <= now
    }

    /// When a segment or a part starts on its clock, and how long it takes.
    pub fn recorded(&self, path: &str) -> (Time, i64) {
        let (quality, number, part) = self.parse(path);
        let lag = if quality == "sound" { LAG } else { 0 };
        let piece = self.piece(quality, number);
        let into = part.unwrap_or(0) * PART;
        let left = piece.length - into;
        let length = if part.is_some() { left.min(PART) } else { left };
        (ms(piece.clock + into + lag), length)
    }

    /// Check that sound and picture of one moment appear together.
    pub fn check(&self, path: &str, start: Time, shown: &mut HashMap<i64, Time>) {
        let (quality, number, part) = self.parse(path);
        let lag = if quality == "sound" { LAG } else { 0 };
        let moment = self.piece(quality, number).moment + part.unwrap_or(0) * PART;
        let offset = start - ms(moment + lag);
        let other = *shown.entry(moment / SEGMENT).or_insert(offset);
        assert!(
            other.is_near(offset, ms(1)),
            "{path} is {:?} away from the other track",
            offset - other
        );
    }

    /// How long the server waits before it answers.
    pub fn holds(&self, path: &str, now: u64) -> u64 {
        let Some((path, query)) = path.split_once('?').filter(|_| !self.hasty) else {
            return 0;
        };
        let value = |name: &str| {
            let item = query.split('&').find_map(|item| item.strip_prefix(name))?;
            item.strip_prefix('=')?.parse::<i64>().ok()
        };
        let Some(number) = value("_HLS_msn") else {
            return 0;
        };
        let quality = path.split('/').next().unwrap();
        let number = number - if quality == "sound" { 100 } else { 0 };
        let last = self.pieces(quality).next_back().unwrap().0;
        let ready = self.ready(quality, number.min(last), value("_HLS_part"));
        (ready - now as i64).max(0) as u64
    }

    pub fn text(&self, path: &str, now: u64) -> String {
        let skip = path.contains("_HLS_skip=YES");
        let path = path.split('?').next().unwrap();
        if path == "time" {
            return date(now);
        }
        if self.single {
            return self.list("v360", now as i64, skip);
        }
        if let Some(name) = path.strip_suffix(".vtt") {
            let (_, number, _) = self.parse(name);
            return text::said(self.recorded(name).0, number);
        }
        if path != "film" {
            return self.list(path.split('/').next().unwrap(), now as i64, skip);
        }
        if self.is_hls() && self.subtitles.is_some() {
            return text::subtitled("").to_owned();
        }
        if self.is_hls() {
            return master().to_owned();
        }
        self.manifest(now as i64)
    }

    fn list(&self, quality: &str, now: i64, skip: bool) -> String {
        let exists = |number, part| self.ready(quality, number, part) <= now;
        let all: Vec<_> = self.pieces(quality).collect();
        let last = all.last().unwrap().0;
        let newest = (1..=last).rfind(|n| exists(*n, None)).unwrap();
        let ends = |(_, piece): &&(i64, Piece)| piece.moment + piece.length;
        let edge = ends(&&all[newest as usize - 1]);
        // The first one with something in the last so many segments of picture.
        let since = |count| {
            let mut all = all.iter();
            all.find(|p| ends(p) > edge - count * SEGMENT).unwrap().0
        };
        let oldest = since(self.window);
        let sequence = match quality {
            "sound" => oldest + 100,
            "text" => oldest + self.subtitles.unwrap_or_default(),
            _ => oldest,
        };
        let mut text = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXT-X-MEDIA-SEQUENCE:{sequence}\n\
             #EXT-X-DISCONTINUITY-SEQUENCE:{}\n",
            self.piece(quality, oldest).epoch
        );
        let subtitles = quality == "text";
        let parts = self.kind == Kind::Parts && !subtitles;
        if parts {
            text += "#EXT-X-PART-INF:PART-TARGET=0.5\n\
                     #EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=1.5,CAN-SKIP-UNTIL=12\n";
        }
        let mut start = oldest;
        if skip && since(7) > oldest + 1 {
            // Leave out what is more than twelve seconds old.
            start = since(7);
            text += &format!("#EXT-X-SKIP:SKIPPED-SEGMENTS={}\n", start - oldest);
        }
        for number in start..=(newest + 1).min(last) {
            let Piece { epoch, length, .. } = self.piece(quality, number);
            let changes = epoch != self.piece(quality, number - 1).epoch;
            if changes && number > oldest && (number <= newest || parts) {
                text += "#EXT-X-DISCONTINUITY\n";
            }
            if (changes || number == oldest) && (number <= newest || parts) && !subtitles {
                text += "#EXT-X-MAP:URI=\"setup\"\n";
            }
            let recent = parts && number >= since(2);
            for part in (0..).take_while(|part| recent && part * PART < length) {
                if exists(number, Some(part)) {
                    let first = match part {
                        0 => ",INDEPENDENT=YES",
                        1 if number == self.torn => ",GAP=YES",
                        _ => "",
                    };
                    let seconds = PART.min(length - part * PART) as f64 / 1000.0;
                    text +=
                        &format!("#EXT-X-PART:DURATION={seconds},URI=\"{number}.{part}\"{first}\n");
                }
            }
            if number <= newest {
                let seconds = length as f64 / 1000.0;
                let name = if subtitles { ".vtt" } else { "" };
                text += &format!("#EXTINF:{seconds},\n{number}{name}\n");
            }
        }
        if newest == last {
            text += "#EXT-X-ENDLIST\n";
        } else if self.report && parts && quality != "v1080" {
            text += "#EXT-X-RENDITION-REPORT:URI=\"../v1080/list\",LAST-MSN=10,LAST-PART=2\n";
        }
        text
    }

    fn manifest(&self, now: i64) -> String {
        let (_, rest) = super::manifest().split_once("<Period>").unwrap();
        let (period, _) = rest.split_once("</Period>").unwrap();
        let mut period = uneven(period, self.sound);
        if self.mute {
            period = unseen(&period);
        }
        if self.announces {
            period.insert_str(0, &announcements(now / 1_000 + 20));
        }
        if self.fickle && now / 5_000 % 2 == 1 {
            let from = period.find(r#"<Representation id="v1080""#).unwrap();
            let end = "</Representation>";
            let length = period[from..].find(end).unwrap() + end.len();
            period.replace_range(from..from + length, "");
        }
        let over = self.is_over(now);
        let end = format!(r#"mediaPresentationDuration="PT{}S""#, self.last * 2);
        let more = format!(r#"minimumUpdatePeriod="PT{}S""#, self.update);
        let state = match (over, self.planned) {
            (true, false) => end,
            (false, false) => more,
            (_, true) => end + " " + &more,
        };
        let film = over && self.kind == Kind::Periods;
        let kind = if film { "static" } else { "dynamic" };
        let mut periods = String::new();
        if self.kind == Kind::Periods {
            if !(film && self.forgets) {
                periods += &format!(r#"<Period id="a" start="PT0S">{period}</Period>"#);
            }
            // The next one is known a little before it starts.
            if now > self.ready("", 14, None) {
                let number = r#"SegmentTemplate startNumber="101""#;
                let period = period.replace("SegmentTemplate", number);
                let clock = r#"EventStream presentationTimeOffset="30""#;
                let period = period.replace("<EventStream", &format!("<{clock}"));
                periods += &format!(r#"<Period id="b" start="PT30S">{period}</Period>"#);
            }
        } else {
            periods += &format!(r#"<Period id="a" start="PT0S">{period}</Period>"#);
        }
        format!(
            r#"<MPD type="{kind}" availabilityStartTime="2023-11-14T22:13:00Z" {state}
            timeShiftBufferDepth="PT{}S" suggestedPresentationDelay="PT6S">
            <UTCTiming schemeIdUri="urn:mpeg:dash:utc:http-iso:2014" value="time"/>
            {periods}</MPD>"#,
            self.window * SEGMENT / 1_000
        )
    }
}

/// What a manifest announces when the show is this many seconds old: something for
/// every ten seconds, from eight seconds before that until long after it. Its length
/// is known once it is over.
fn announcements(age: i64) -> String {
    let events = (1..20).map(|id| (id, id * 10));
    let events = events.filter(|(_, at)| (at - 8..at + 30).contains(&age));
    let events = events.map(|(id, at)| {
        let length = if age > at + 4 { r#"duration="4""# } else { "" };
        format!(r#"<Event presentationTime="{at}" id="{id}" {length}/>"#)
    });
    let events: String = events.collect();
    format!(r#"<EventStream schemeIdUri="urn:test">{events}</EventStream>"#)
}

/// The time at the service.
fn date(now: u64) -> String {
    let at = 13 * 60 + 20 + now / 1000;
    format!(
        "2023-11-14T22:{:02}:{:02}.{:03}Z",
        at / 60,
        at % 60,
        now % 1000
    )
}

fn host(
    kind: Kind,
    last: i64,
    network: impl FnMut(&str, u32) -> Result<u64, Failure> + 'static,
) -> Host {
    let mut host = Host::new(network);
    host.live = Some(Live {
        kind,
        last,
        window: if kind == Kind::Parts { LONG } else { WINDOW },
        grace: GRACE,
        lacks: 0,
        torn: 0,
        single: false,
        sound: SEGMENT,
        late: LATE,
        tardy: 0,
        update: 2,
        planned: false,
        fickle: false,
        mute: false,
        announces: false,
        forgets: false,
        subtitles: None,
        hasty: false,
        report: false,
    });
    host.source = "live".into();
    host
}

/// A show that goes on for a minute.
pub(super) fn service(
    kind: Kind,
    network: impl FnMut(&str, u32) -> Result<u64, Failure> + 'static,
) -> Host {
    host(kind, 40, network)
}

/// The numbers of the segments that one track showed, without parts.
fn numbers(host: &Host, video: bool) -> Vec<i64> {
    let all = host.played.iter().filter(|p| p.starts_with('v') == video);
    let live = host.live.unwrap();
    let mut numbers: Vec<_> = all.map(|path| live.parse(path).1).collect();
    numbers.dedup();
    numbers
}

#[test]
fn a_live_stream_plays_from_near_its_edge_to_its_end() {
    for kind in KINDS {
        let mut host = host(kind, 30, |_, _| Ok(20_000));
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        for video in [true, false] {
            let numbers = numbers(&host, video);
            let first = if kind == Kind::Parts { 9..=11 } else { 7..=8 };
            assert!(
                first.contains(&numbers[0]),
                "{kind:?} joins at {}",
                numbers[0]
            );
            assert!(
                numbers.iter().copied().eq(numbers[0]..=30),
                "{kind:?} {numbers:?}"
            );
        }
        let expected = [
            Status::Loading,
            Status::Buffering,
            Status::Playing,
            Status::Ended,
        ];
        assert_eq!(host.status, expected, "{kind:?} never stops");
        assert!(!host.timeline.2, "{kind:?} is no longer live");
    }
}

/// Whoever stays close to the live edge never has much in hand.
#[test]
fn a_live_picture_gets_better_as_soon_as_the_connection_allows() {
    for kind in KINDS {
        for (rate, best) in [(20_000, "v1080"), (5_000, "v720"), (700, "v360")] {
            let mut host = host(kind, 30, move |_, _| Ok(rate));
            host.play();
            assert_eq!(host.error, None, "{kind:?} {rate}");
            let stops = host.status.iter().filter(|s| **s == Status::Buffering);
            assert_eq!(stops.count(), 1, "{kind:?} {rate} stops only to start");
            let live = host.live.unwrap();
            let mut others: Vec<_> = host.pictures();
            others.retain(|path| !path.starts_with(best));
            others.dedup_by_key(|path| live.parse(path).1);
            assert!(others.len() <= 2, "{kind:?} {rate} {others:?}");
        }
    }
}

#[test]
fn a_missing_part_only_costs_the_shortcut() {
    for torn in 12..20 {
        let mut host = host(Kind::Parts, 30, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().torn = torn;
        host.play();
        assert_eq!(host.error, None, "{torn}");
        assert_eq!(host.missed, 0, "{torn}: nobody asks for what is missing");
        assert!(host.holes.is_empty(), "{torn} {:?}", host.holes);
        let stops = host.status.iter().filter(|s| **s == Status::Buffering);
        assert_eq!(stops.count(), 1, "{torn} stops only to start");
        for video in [true, false] {
            let numbers = numbers(&host, video);
            assert!(
                numbers.iter().copied().eq(numbers[0]..=30),
                "{torn} {numbers:?}"
            );
        }
    }
}

#[test]
fn nobody_waits_long_for_the_list_of_a_better_picture() {
    for kind in [Kind::Hls, Kind::Parts] {
        // The lists of the others take a minute, or never come.
        for rate in [Ok(1), Err(Failure::Timeout)] {
            let mut host = host(kind, 30, move |path, _| match path.split_once('/') {
                Some(("v720" | "v1080", _)) => rate,
                _ => Ok(20_000),
            });
            host.play();
            assert_eq!(host.error, None, "{kind:?} {rate:?}");
            let stops = host.status.iter().filter(|s| **s == Status::Buffering);
            assert_eq!(stops.count(), 1, "{kind:?} {rate:?} stops only to start");
            let numbers = numbers(&host, true);
            assert!(numbers.iter().copied().eq(numbers[0]..=30), "{numbers:?}");
        }
    }
}

#[test]
fn a_wrong_clock_on_the_device_does_not_matter() {
    for off in [-3_600, 3_600] {
        let mut host = host(Kind::Dash, 25, |_, _| Ok(20_000));
        host.date += off;
        host.play();
        assert_eq!(host.error, None);
        assert_eq!(host.tries["time"], 1, "the time is asked for once");
        assert_eq!(numbers(&host, true).last(), Some(&25));
    }
}

#[test]
fn numbered_segments_are_found_without_another_manifest() {
    for (update, most) in [(2, 25), (10, 6), (30, 3), (500, 3)] {
        let mut host = host(Kind::Dash, 30, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().update = update;
        host.play();
        assert_eq!(host.error, None, "{update}");
        let stops = host.status.iter().filter(|s| **s == Status::Buffering);
        assert_eq!(stops.count(), 1, "{update} stops only to start");
        let numbers = numbers(&host, true);
        assert!(numbers.iter().copied().eq(numbers[0]..=30), "{numbers:?}");
        assert!(
            host.tries["film"] <= most,
            "{update}: {:?}",
            host.tries["film"]
        );
        // Whoever asks for more than there is learns that the show is over.
        assert!(host.missed <= 4, "{update}: {}", host.missed);
    }
}

#[test]
fn a_service_that_is_later_than_its_clock_is_asked_later() {
    for (tardy, misses) in [(300, 4), (1_000, 8), (2_000, 14), (3_500, 24)] {
        for (update, manifests) in [(2, 36), (30, 10)] {
            let mut host = host(Kind::Dash, 40, |_, _| Ok(20_000));
            let live = host.live.as_mut().unwrap();
            (live.tardy, live.update) = (tardy, update);
            host.play();
            assert_eq!(host.error, None, "{tardy} {update}");
            let stops = host.status.iter().filter(|s| **s == Status::Buffering);
            assert_eq!(stops.count(), 1, "{tardy} {update} stops only to start");
            let numbers = numbers(&host, true);
            assert!(numbers.iter().copied().eq(numbers[0]..=40), "{numbers:?}");
            // Two tracks ask once more each at the end of the show.
            let missed = host.missed;
            assert!(missed <= misses + 4, "{tardy} {update}: {missed}");
            let read = host.tries["film"];
            assert!(read <= manifests, "{tardy} {update}: {read}");
        }
    }
}

#[test]
fn a_clock_that_is_fast_is_found_out_without_a_time_server() {
    for (off, misses) in [(1, 10), (2, 17), (3, 25), (8, 45)] {
        let mut host = host(Kind::Dash, 40, |path, _| match path {
            "time" => Err(Failure::Status(404)),
            _ => Ok(20_000),
        });
        host.date += off;
        host.live.as_mut().unwrap().update = 30;
        host.play();
        assert_eq!(host.error, None, "{off}");
        let stops = host.status.iter().filter(|s| **s == Status::Buffering);
        assert_eq!(stops.count(), 1, "{off} stops only to start");
        assert!(host.missed <= misses, "{off}: {}", host.missed);
        assert!(host.tries["film"] <= 8, "{off}: {}", host.tries["film"]);
    }
}

#[test]
fn a_server_that_never_has_a_segment_at_first_is_not_taken_for_a_late_one() {
    let mut seen = HashSet::new();
    let mut host = host(Kind::Dash, 40, |_, _| Ok(20_000));
    host.trouble = Box::new(move |_, path, _| {
        let first = is_segment(path) && seen.insert(path.to_owned());
        first.then_some(Failure::Status(404))
    });
    host.play();
    assert_eq!(host.error, None);
    let stops = host.status.iter().filter(|s| **s == Status::Buffering);
    assert_eq!(stops.count(), 1);
    assert_eq!(host.engine.date.late, Time::ZERO);
    // Every 2 seconds of a show with 40 segments, and not once more for each of them.
    let read = host.tries["film"];
    assert!(read <= 36, "{read}");
}

#[test]
fn a_transfer_that_hides_in_the_wait_does_not_look_fast() {
    for kind in [Kind::Hls, Kind::Dash, Kind::Parts] {
        for (rate, most) in [(3_000, 1_500), (5_000, 4_000)] {
            let mut host = host(kind, 30, move |_, _| Ok(rate));
            host.lumps = true;
            host.play();
            assert_eq!(host.error, None, "{kind:?} {rate}");
            let stops = host.status.iter().filter(|s| **s == Status::Buffering);
            assert_eq!(stops.count(), 1, "{kind:?} {rate} stops only to start");
            let height = |path: &&str| match path.split_once('/').unwrap().0 {
                "v360" => 400,
                "v720" => 1_500,
                _ => 4_000,
            };
            let best = host.pictures().iter().map(height).max().unwrap();
            assert!(best <= most, "{kind:?} {rate}: {best}");
            assert!(best > 400, "{kind:?} {rate} is worth more");
        }
    }
}

#[test]
fn a_distant_server_does_not_look_like_a_slow_connection() {
    for latency in [20, 60, 120, 200] {
        let mut host = host(Kind::Parts, 30, |_, _| Ok(20_000));
        host.latency = latency;
        host.play();
        assert_eq!(host.error, None);
        let stops = host.status.iter().filter(|s| **s == Status::Buffering);
        assert_eq!(stops.count(), 1, "{latency} ms");
        let best = host.pictures().iter().position(|p| p.starts_with("v1080"));
        assert!(best.is_some_and(|at| at < 20), "{latency} ms: {best:?}");
        assert!(host.pictures().last().unwrap().starts_with("v1080"));
    }
}

#[test]
fn what_a_live_manifest_announces_is_told_once() {
    for kind in [Kind::Dash, Kind::Periods] {
        let mut host = service(kind, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().announces = true;
        host.play();
        assert_eq!(host.error, None);
        let zero = host.commands.iter().find_map(|command| match command {
            Command::Date(zero) => *zero,
            _ => None,
        });
        let zero = zero.unwrap() - hls::date("2023-11-14T22:13:00Z").unwrap();
        let mut told = HashMap::new();
        for command in &host.commands {
            let Command::Message(message) = command else {
                continue;
            };
            let place = Timescale::SECONDS.time(message.id * 10) - zero;
            assert!(message.start.is_near(place, ms(1)), "{message:?} {place:?}");
            told.entry(message.id)
                .or_insert_with(Vec::new)
                .push(message.duration);
        }
        // First that it comes, and then how long it was.
        let (first, whole) = (vec![Some(ms(4_000))], vec![None, Some(ms(4_000))]);
        assert_eq!(told[&1], first);
        for id in 3..=7 {
            assert_eq!(told[&id], whole, "{id}");
        }
    }
}

#[test]
fn nobody_reads_the_manifest_of_a_show_that_ended_as_planned() {
    let mut host = host(Kind::Dash, 30, |_, _| Ok(20_000));
    let live = host.live.as_mut().unwrap();
    (live.planned, live.update) = (true, 7);
    host.play();
    assert_eq!(host.error, None);
    assert_eq!(numbers(&host, true).last(), Some(&30));
    // The show ends after 40 seconds, and what is left of it plays for some more.
    assert!(host.now > 43_000);
    assert_eq!((host.tries["film"], host.missed), (6, 0));
}

#[test]
fn a_dash_service_without_pictures_plays_to_the_end() {
    let mut host = host(Kind::Dash, 30, |_, _| Ok(20_000));
    host.live.as_mut().unwrap().mute = true;
    host.play();
    assert_eq!(host.error, None);
    assert!(host.pictures().is_empty());
    let numbers = numbers(&host, false);
    assert!(numbers.iter().copied().eq(numbers[0]..=30), "{numbers:?}");
}

#[test]
fn a_manifest_that_cannot_be_read_again_still_tells_of_new_segments() {
    let mut host = host(Kind::Dash, 30, |path, attempt| match (path, attempt) {
        ("film", 2..=6) => Err(Failure::Damaged),
        _ => Ok(20_000),
    });
    host.play();
    assert_eq!(host.error, None);
    let stops = host.status.iter().filter(|s| **s == Status::Buffering);
    assert_eq!(stops.count(), 1);
}

#[test]
fn a_service_that_does_not_tell_the_time_is_not_waited_for() {
    let mut host = host(Kind::Dash, 15, |path, _| match path {
        "time" => Ok(1),
        _ => Ok(20_000),
    });
    host.open();
    host.send(Event::Play);
    host.until(|h| h.running);
    assert!(
        (3_000..4_000).contains(&host.now),
        "started at {}",
        host.now
    );
    host.until(Host::over);
    assert_eq!(host.error, None);
}

#[test]
fn a_viewer_far_behind_live_misses_nothing() {
    for kind in KINDS {
        for wait in [0, 50, 100, 150] {
            let mut host = host(kind, 40, |_, _| Ok(20_000));
            host.open();
            host.send(Event::Play);
            host.until(|h| h.running);
            for _ in 0..1_000 + wait {
                host.step();
            }
            host.played.clear();
            let (start, ..) = host.timeline;
            host.seek(start + ms(1_000));
            host.until(Host::over);
            assert_eq!(host.error, None, "{kind:?}");
            let numbers = numbers(&host, true);
            assert!(
                numbers.iter().copied().eq(numbers[0]..=40),
                "{kind:?} {numbers:?}"
            );
        }
    }
}

#[test]
fn a_seek_to_an_ad_starts_sound_and_picture_together() {
    for kind in [Kind::Hls, Kind::Parts] {
        for to in (0..6_000).step_by(250) {
            // Nothing has shown yet how far apart the two lists are.
            let mut host = host(kind, 12, |_, _| Ok(20_000));
            host.open();
            host.send(Event::Play);
            host.until(|h| h.timeline.2);
            host.seek(ms(to));
            host.until(Host::over);
            assert_eq!(host.error, None, "{kind:?} {to}");
        }
    }
}

#[test]
fn a_place_to_start_from_is_only_for_recordings() {
    // An application can name one before it knows what it opens.
    for kind in KINDS {
        let mut host = host(kind, 30, |_, _| Ok(20_000));
        host.seek(ms(2_500));
        host.play();
        let first = numbers(&host, true)[0];
        assert!(first >= 7, "{kind:?} joins at {first}");
    }
}

#[test]
fn a_viewer_can_go_back_and_return_to_live() {
    for kind in KINDS {
        let mut host = host(kind, 40, |_, _| Ok(20_000));
        host.open();
        host.send(Event::Play);
        for back in [5_000, 0, 7_500] {
            host.until(|h| h.running);
            let start = host.timeline.0;
            host.seek(start + ms(back));
            assert!(host.position >= start);
            host.until(|h| h.running);
            host.seek(ms(999_999));
            let edge = host.timeline.1;
            assert!(
                host.position < edge,
                "nobody is closer than the stream allows"
            );
            assert!(host.position > edge - ms(9_000), "{kind:?}");
        }
        host.until(Host::over);
        assert_eq!(host.error, None, "{kind:?}");
    }
}

/// How often playback went elsewhere.
fn flushes(host: &Host) -> usize {
    let flush = |c: &&Command| matches!(c, Command::Flush { .. });
    host.commands.iter().filter(flush).count()
}

#[test]
fn a_viewer_who_goes_to_the_oldest_moment_stays_there() {
    for kind in KINDS {
        for (late, rounds) in [(-2_500, 0), (0, 0), (0, 5), (LATE, 0), (2_500, 0)] {
            // The media may not have shown yet where the lists really lie.
            for steps in [0, 1_000] {
                let mut host = host(kind, 40, |_, _| Ok(20_000));
                host.rounds = if kind == Kind::Hls { rounds } else { 0 };
                host.live.as_mut().unwrap().late = late;
                host.open();
                host.send(Event::Play);
                host.until(|h| h.timeline.2);
                for _ in 0..steps {
                    host.step();
                }
                let (start, ..) = host.timeline;
                let before = flushes(&host);
                host.seek(start);
                host.until(|h| h.running);
                if late == 0 {
                    assert_eq!(flushes(&host), before + 1, "{kind:?} {steps}");
                }
                let off = host.position - start;
                let most = ms(late.abs() + 2 * LAG + rounds * WINDOW);
                assert!(off <= most, "{kind:?} {late} {steps}: {off:?} later");
            }
        }
    }
}

#[test]
fn a_segment_that_left_the_list_is_not_waited_for() {
    for kind in KINDS {
        for to in (0..4_000).step_by(100) {
            // The connection breaks at every first attempt.
            let mut host = host(kind, 40, |path, attempt| match attempt {
                1 if is_segment(path) => Err(Failure::Lost),
                _ => Ok(20_000),
            });
            // This service deletes a segment as soon as it leaves the list.
            let live = host.live.as_mut().unwrap();
            (live.window, live.grace) = (20, 0);
            // Some of what broke off was under way already.
            host.early = to % 200 == 0;
            host.open();
            host.send(Event::Play);
            host.until(|h| h.now > 25_000);
            host.seek(host.timeline.0 + ms(to));
            host.until(Host::over);
            assert_eq!(host.error, None, "{kind:?} {to}");
            assert!(host.missed < 4, "{kind:?} {to}: {}", host.missed);
        }
    }
}

#[test]
fn a_viewer_far_behind_live_can_pause_for_a_while() {
    for kind in KINDS {
        // The second show is over before the viewer pauses.
        for (last, until) in [(80, 40_000), (30, 42_000)] {
            let mut host = host(kind, last, |_, _| Ok(20_000));
            host.live.as_mut().unwrap().window = 20;
            host.open();
            host.send(Event::Play);
            host.until(|h| h.now > until);
            let (start, ..) = host.timeline;
            host.played.clear();
            host.seek(start + ms(500));
            host.until(|h| h.running);
            host.send(Event::Pause);
            // The service has deleted by then what most players would load next.
            let since = host.now;
            host.until(|h| h.now > since + 27_000);
            host.send(Event::Play);
            host.until(Host::over);
            assert_eq!(host.error, None, "{kind:?} {last}");
            let numbers = numbers(&host, true);
            assert!(
                numbers.iter().copied().eq(numbers[0]..=last),
                "{kind:?} {numbers:?}"
            );
        }
    }
}

#[test]
fn a_quality_that_comes_and_goes_costs_nothing() {
    for kind in [Kind::Dash, Kind::Periods] {
        let mut host = host(kind, 40, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().fickle = true;
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        let numbers = numbers(&host, true);
        assert!(
            numbers.iter().copied().eq(numbers[0]..=40),
            "{kind:?} {numbers:?}"
        );
        let best = host.played.iter().filter(|p| p.starts_with("v1080"));
        assert!(best.count() > 5, "{kind:?} uses it while it is there");
    }
}

#[test]
fn a_viewer_who_pauses_too_long_goes_on_with_the_oldest_media_left() {
    for kind in KINDS {
        let mut host = host(kind, 60, |_, _| Ok(20_000));
        host.open();
        host.send(Event::Play);
        host.until(|h| h.running);
        host.send(Event::Pause);
        for _ in 0..5_500 {
            host.step();
        }
        host.send(Event::Play);
        host.until(|h| {
            h.commands
                .iter()
                .rev()
                .take(40)
                .any(|c| matches!(c, Command::Flush { .. }))
        });
        let ahead = host.position - host.timeline.0;
        assert!(ahead > ms(1_000), "{kind:?}: the window moves on at once");
        host.until(Host::over);
        assert_eq!(host.error, None, "{kind:?}");
        let numbers = numbers(&host, true);
        let jumps = numbers.windows(2).filter(|n| n[1] != n[0] + 1);
        assert_eq!(jumps.count(), 1, "{kind:?} {numbers:?}");
        assert_eq!(numbers.last(), Some(&60));
    }
}

#[test]
fn a_service_that_is_briefly_gone_costs_nothing() {
    let failures = [Failure::Status(503), Failure::Damaged];
    for (kind, failure) in KINDS.into_iter().flat_map(|k| failures.map(|f| (k, f))) {
        let mut host = host(kind, 30, move |path, attempt| {
            let list = path.starts_with("film") || path.contains("list");
            if list && attempt % 5 == 3 {
                Err(failure)
            } else {
                Ok(20_000)
            }
        });
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        let numbers = numbers(&host, true);
        assert!(
            numbers.iter().copied().eq(numbers[0]..=30),
            "{kind:?} {numbers:?}"
        );
    }
}

#[test]
fn a_segment_that_a_live_service_never_had_is_left_out() {
    for kind in KINDS {
        let mut host = host(kind, 30, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().lacks = 14;
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        for video in [true, false] {
            let numbers = numbers(&host, video);
            let without = (numbers[0]..=30).filter(|n| *n != 14);
            let mut unique = numbers.clone();
            unique.sort_unstable();
            unique.dedup();
            assert!(unique.into_iter().eq(without), "{kind:?} {numbers:?}");
        }
    }
}

#[test]
fn a_live_show_can_be_joined_between_its_headers() {
    for (wait, has) in [
        (
            0,
            (|quality, number| quality == "sound" || number % 4 == 2) as fn(&str, i64) -> bool,
        ),
        (1, |quality, number| quality == "sound" || number % 4 == 2),
        (2, |quality, number| quality == "sound" || number % 4 == 2),
        (3, |quality, number| quality == "sound" || number % 4 == 2),
        // Its list has none at first.
        (0, |quality, number| quality == "sound" || number == 10),
    ] {
        let mut host = host(Kind::Hls, 40, |_, _| Ok(20_000));
        host.now += 2_000 * wait;
        host.heads = Some(has);
        host.play();
        assert_eq!(host.error, None, "{wait}");
        let numbers = numbers(&host, true);
        assert!(numbers.is_sorted_by(|a, b| a + 1 == *b), "{numbers:?}");
        assert_eq!(numbers.last(), Some(&40));
    }
}

#[test]
fn a_viewer_can_look_around_in_a_live_show_with_few_headers() {
    let mut host = host(Kind::Hls, 40, |_, _| Ok(20_000));
    host.heads = Some(|quality, number| quality == "sound" || number % 6 == 0);
    host.open();
    host.send(Event::Play);
    let wait = |host: &mut Host, steps| (0..steps).for_each(|_| host.step());
    wait(&mut host, 40);
    // What is of no use in one place says nothing about the next one.
    for _ in 0..8 {
        host.seek(host.timeline.0 + ms(100));
        wait(&mut host, 20);
    }
    host.until(Host::over);
    assert_eq!(host.error, None);
}

#[test]
fn a_viewer_who_lands_on_the_end_of_a_missing_segment_stays_there() {
    for rest in [10, 50, 90] {
        let mut host = host(Kind::Hls, 40, |_, _| Ok(20_000));
        host.open();
        host.send(Event::Play);
        host.until(|h| h.now > 25_000);
        let next = host.timeline.0 + ms(2 * SEGMENT);
        host.trouble = Box::new(|_, path, _| {
            let gone = path.ends_with("/18");
            gone.then_some(Failure::Status(404))
        });
        let before = flushes(&host);
        host.seek(next - ms(rest));
        host.until(|h| h.running);
        assert_eq!(flushes(&host), before + 1, "{rest}");
        host.until(Host::over);
        assert_eq!(host.error, None);
    }
}

#[test]
fn a_live_playlist_without_a_master_plays() {
    for kind in [Kind::Hls, Kind::Parts] {
        let mut host = host(kind, 25, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().single = true;
        host.play();
        assert_eq!(host.error, None, "{kind:?}");
        assert!(host.tries.keys().all(|path| !path.starts_with("sound")));
        assert!(numbers(&host, true).ends_with(&[23, 24, 25]), "{kind:?}");
    }
}

#[test]
fn a_rendition_report_leads_to_one_request_for_the_announced_part() {
    let reported = "v1080/list?_HLS_msn=10&_HLS_part=2";
    for refused in [false, true] {
        let mut host = host(Kind::Parts, 25, move |path, _| {
            if refused && path == reported {
                return Err(Failure::Status(400));
            }
            Ok(20_000)
        });
        host.live.as_mut().unwrap().report = true;
        host.play();
        assert_eq!(host.error, None);
        assert_eq!(host.tries.get(reported), Some(&1));
        assert_eq!(host.tries.contains_key("v1080/list"), refused);
        assert!(numbers(&host, true).ends_with(&[24, 25]));
    }
}

#[test]
fn only_what_changed_is_asked_for_and_the_answer_can_wait() {
    let mut host = host(Kind::Parts, 25, |path, _| {
        // This server promises too much.
        if path.starts_with("sound") && path.contains('?') {
            Err(Failure::Status(400))
        } else {
            Ok(20_000)
        }
    });
    host.play();
    assert_eq!(host.error, None);
    let lists = |start: &str, more: bool| {
        let mine = |path: &&String| path.starts_with(start) && path.contains("list");
        let all = host.tries.keys().filter(mine);
        all.filter(|path| path.contains("_HLS_skip") == more)
            .count()
    };
    assert!(lists("v", true) > 5 * lists("v", false));
    assert!(host.tries["sound/list"] > 5, "the plain list still works");
}

#[test]
fn a_server_that_does_not_wait_for_news_is_not_flooded() {
    let asked = |hasty| {
        let mut host = host(Kind::Parts, 25, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().hasty = hasty;
        host.play();
        assert_eq!(host.error, None);
        assert!(numbers(&host, true).ends_with(&[23, 24, 25]));
        let lists = host.tries.iter().filter(|(path, _)| path.contains("list"));
        lists.map(|(_, count)| count).sum::<u32>()
    };
    let (patient, hasty) = (asked(false), asked(true));
    assert!(hasty < 4 * patient, "{hasty} instead of {patient}");
}

#[test]
fn whoever_had_to_stop_close_to_live_gets_more_in_hand() {
    // Media comes slower than it plays.
    let mut host = host(Kind::Parts, 30, |path, _| {
        Ok(if path.contains("list") { 20_000 } else { 200 })
    });
    host.open();
    host.send(Event::Play);
    let mut starts = Vec::new();
    for _ in 0..2 {
        host.until(|h| h.running);
        starts.push(host.held_until(host.position) - host.position);
        host.until(|h| !h.running);
    }
    assert!(
        starts[0] < ms(1_500) && starts[1] >= ms(1_500),
        "{starts:?}"
    );
}

#[test]
fn a_live_list_is_read_once_for_every_segment() {
    let mut host = host(Kind::Hls, 40, |_, _| Ok(20_000));
    host.play();
    assert_eq!(host.error, None);
    let stops = host.status.iter().filter(|s| **s == Status::Buffering);
    assert_eq!(stops.count(), 1, "stops only to start");
    // Those of other qualities are only read to go there.
    let lists = host.tries.iter().filter(|(path, _)| path.contains("list"));
    let most = lists.map(|(_, count)| *count).max().unwrap();
    let segments = numbers(&host, true).len() as u32;
    assert!(most <= segments + 2, "{most} for {segments}");
    // The list says that a segment can take three seconds, but these take two.
    assert!(most + 2 >= segments, "{most} for {segments}");
}

/// A poor connection and a restless viewer.
pub(super) fn session(seed: u64) -> Host {
    let mut random = random(seed);
    let mut luck = random.clone();
    let mut fate = random.clone();
    let kind = KINDS[seed as usize % 4];
    let mut host = host(kind, 60, move |_, attempt| match luck(10) {
        0 if attempt % 4 != 0 => Err(Failure::Lost),
        1 if attempt % 4 == 1 => Err(Failure::Damaged),
        _ => Ok(1_000 + luck(12_000)),
    });
    if seed.is_multiple_of(3) {
        host.mirrors = &["one", "two"];
        host.trouble = Box::new(move |server, _, _| {
            let down = server == "one" && fate(20) == 0;
            down.then_some(Failure::Timeout)
        });
        host.stuck = seed.is_multiple_of(2).then_some(("one", 20_000));
    }
    host.reserve = ms(random(60) as i64);
    host.early = seed % 8 < 4;
    host.show = shows(seed);
    let sound = [SEGMENT, 1_200, 3_000][seed as usize / 4 % 3];
    let live = host.live.as_mut().unwrap();
    live.sound = sound;
    live.late = [0, LATE, 2_500, -2_500, 5_000][seed as usize / 12 % 5];
    live.fickle = seed % 7 < 3;
    host.keeps = seed % 5 < 2;
    if kind == Kind::Dash {
        live.update = [2, 10, 30][seed as usize / 4 % 3];
    }
    if kind == Kind::Hls {
        host.rounds = [0, 0, 1, 3][seed as usize / 4 % 4];
        if seed.is_multiple_of(5) {
            host.heads = Some(|quality, number| quality == "sound" || number % 4 == 2);
            host.early = false;
        }
    }
    host.open();
    for round in 0..12 {
        for _ in 0..random(600) {
            host.step();
        }
        if seed % 8 == 3 && round % 4 == 1 {
            host.watch_at([2.0, 0.5, 4.0][round / 4]);
        }
        let (start, end, _) = host.timeline;
        let span = (end - start).as_seconds().max(0.0) * 1_000.0;
        let somewhere = start + ms(random(span as u64 + 1) as i64);
        match random(5) {
            0 => host.send(Event::Pause),
            1 => host.seek(somewhere),
            2 => host.point((random(5) > 0).then_some(somewhere)),
            _ => host.send(Event::Play),
        }
    }
    host.send(Event::Play);
    host.until(Host::over);
    assert_eq!(host.error, None, "seed {seed} {kind:?}");
    host
}

#[test]
fn random_live_sessions_keep_every_rule_and_finish() {
    simulate(80, session);
}

/// Long runs of the lab found these.
#[test]
fn live_sessions_that_once_failed_now_finish() {
    for seed in [3_347, 11_440, 16_279, 17_304, 20_060, 41_028, 59_132] {
        session(seed);
    }
}

/// The show was part of a longer channel, whose first period has expired by then.
fn forgetful(network: impl FnMut(&str, u32) -> Result<u64, Failure> + 'static) -> Host {
    let mut host = host(Kind::Periods, 40, network);
    host.live.as_mut().unwrap().forgets = true;
    host
}

#[test]
fn a_show_whose_first_period_expired_plays_to_its_end() {
    let mut host = forgetful(|_, _| Ok(20_000));
    host.play();
    assert_eq!(host.error, None);
    for video in [true, false] {
        let numbers = numbers(&host, video);
        assert!(numbers.iter().copied().eq(numbers[0]..=40), "{numbers:?}");
    }
    let expected = [
        Status::Loading,
        Status::Buffering,
        Status::Playing,
        Status::Ended,
    ];
    assert_eq!(host.status, expected);
    assert!(!host.timeline.2, "it is no longer live");
}

#[test]
fn a_recording_that_starts_later_than_zero_plays_from_its_first_period() {
    let mut host = forgetful(|_, _| Ok(20_000));
    host.now = 200_000;
    host.play();
    assert_eq!(host.error, None);
    // The first period had 15 segments.
    assert!(numbers(&host, true).into_iter().eq(16..=40));
    assert_eq!(host.timeline, (Time::ZERO, ms(50_000), false));
}

#[test]
fn a_finished_show_plays_on_where_the_server_has_deleted_its_oldest_media() {
    let mut host = host(Kind::Dash, 30, |_, _| Ok(20_000));
    host.open();
    host.send(Event::Play);
    host.until(|h| h.output.get(&Track::Audio).is_some_and(|(_, ended)| *ended));
    let (start, end, _) = host.timeline;
    // By now only the newest segments are left.
    host.send(Event::Pause);
    for _ in 0..900 {
        host.step();
    }
    for to in [start, start + ms(4_000), end - ms(8_000)] {
        host.seek(to);
        host.send(Event::Play);
        host.until(Host::over);
        assert_eq!(host.error, None, "from {to:?}");
        assert_eq!(numbers(&host, true).last(), Some(&30));
    }
}

#[test]
fn a_viewer_replays_as_much_as_the_application_wants() {
    for (seconds, longest) in [(None, 25_000), (Some(5), 25_000), (Some(40), 40_000)] {
        for kind in KINDS {
            let mut host = host(kind, 60, |_, _| Ok(20_000));
            let history = History::new(seconds).unwrap();
            host.send(Event::Prefer(Preferences {
                history,
                ..Preferences::default()
            }));
            host.open();
            host.send(Event::Play);
            // The end of a show takes nothing away.
            host.until(Host::over);
            let mut gone = Time::ZERO;
            let mut releases = 0;
            for command in &host.commands {
                if let Command::Release(until) = command {
                    assert!(*until > gone + ms(10_000), "in batches");
                    (gone, releases) = (*until, releases + 1);
                }
            }
            assert!(releases > 2, "{kind:?}");
            let kept = host.position - gone;
            assert!(
                kept >= ms(longest) && kept < ms(longest + 15_000),
                "{kept:?}"
            );
        }
    }
}

#[test]
fn a_replay_is_shorter_if_there_is_no_memory_for_it() {
    for kind in KINDS {
        let mut host = host(kind, 60, |_, _| Ok(20_000));
        // Whoever gets more memory in the middle keeps more from then on.
        for (megabytes, longest) in [(4, 25_000), (400, 60_000)] {
            host.send(Event::Prefer(Preferences {
                history: History::new(Some(40)).unwrap(),
                memory: Some(Memory::new(megabytes * 1_000_000)),
                ..Preferences::default()
            }));
            if megabytes == 4 {
                host.open();
                host.send(Event::Play);
            }
            let from = host.position;
            host.until(|h| h.position > from + ms(50_000));
            let gone = host
                .commands
                .iter()
                .rev()
                .find_map(|command| match command {
                    Command::Release(until) => Some(*until),
                    _ => None,
                });
            let kept = host.position - gone.expect("something goes");
            assert!(kept < ms(longest), "{kind:?} {megabytes} {kept:?}");
            assert_eq!(kept > ms(25_000), megabytes == 400, "{kind:?} {kept:?}");
        }
    }
}

#[test]
fn a_viewer_who_goes_far_back_leaves_no_more_behind_than_before() {
    for kind in KINDS {
        let mut host = host(kind, 80, |_, _| Ok(20_000));
        host.live.as_mut().unwrap().window = 80;
        host.open();
        host.send(Event::Play);
        host.until(|h| h.timeline.2 && h.position > h.timeline.0 + ms(70_000));
        let (start, ..) = host.timeline;
        host.seek(start);
        let before = host.commands.len();
        host.until(|h| h.position > start + ms(45_000));
        let gone = host.commands[before..].iter().find_map(|c| match c {
            Command::Release(until) => Some(*until),
            _ => None,
        });
        let gone = gone.expect("what was seen a second time goes too");
        assert!(gone < start + ms(20_000), "{kind:?} {gone:?}");
    }
}

#[test]
fn going_live_means_what_the_service_or_the_application_says() {
    let distance = |kind, distance| {
        let mut host = host(kind, 40, |_, _| Ok(20_000));
        host.send(Event::Prefer(Preferences {
            distance,
            ..Preferences::default()
        }));
        host.open();
        host.send(Event::Play);
        host.until(|h| h.running);
        let told = host
            .commands
            .iter()
            .rev()
            .find_map(|command| match command {
                Command::Timeline { distance, .. } => Some(*distance),
                _ => None,
            });
        told.unwrap()
    };
    assert_eq!(distance(Kind::Hls, None), ms(6_000), "three segments");
    assert_eq!(
        distance(Kind::Dash, None),
        ms(6_000),
        "what the manifest says"
    );
    // The key picture that playback starts with can be further back.
    assert_eq!(distance(Kind::Parts, None), ms(1_500), "the hold-back");
    for kind in KINDS {
        assert_eq!(distance(kind, Some(ms(4_000))), ms(4_000), "{kind:?}");
    }
}
