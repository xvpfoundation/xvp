//! What a viewer sees of the ads in a stream, and what becomes of the stream.

use super::{queue::FOLLOWED, *};
use xvp_core::memory::Memory;

const PLACE: &str = "https://example.com/stream/";
/// How wide the pictures are of the film, and of the ad.
const FILM: [u32; 2] = [160, 320];
const AD: u32 = 128;
/// The ad is a file of four seconds with English subtitles.
const CLIP: &str = "X-ASSET-URI=\"https://example.com/Tracks.mkv\"";
/// The stream goes on where it was.
const STAYS: &str = "X-RESUME-OFFSET=0";

/// A desk with a stream of twelve seconds. It announces breaks, and each has a name, the
/// second when it is due, and whatever else there is to say.
fn desk(breaks: &[(&str, u32, &str)]) -> Desk {
    let mut desk = Desk::new();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/stream");
    let ranges = breaks.iter().map(|(name, at, rest)| {
        format!(
            "#EXT-X-DATERANGE:ID=\"{name}\",CLASS=\"com.apple.hls.interstitial\",\
             START-DATE=\"2026-12-24T04:00:{at:02}Z\",{rest}\n"
        )
    });
    let ranges: String = ranges.collect();
    let date = format!("#EXT-X-PROGRAM-DATE-TIME:2026-12-24T04:00:00Z\n{ranges}#EXTINF");
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        if name == "low.m3u8" || name == "high.m3u8" {
            let text = String::from_utf8(bytes).unwrap();
            bytes = text.replacen("#EXTINF", &date, 1).into_bytes();
        }
        desk.files.insert(format!("{PLACE}{name}"), bytes);
    }
    desk
}

fn film(item: u32) -> Opening {
    Opening {
        breaks: true,
        plays: true,
        wishes: Wishes {
            subtitles: Subtitles {
                languages: vec!["en".into()],
                always: true,
                ..Subtitles::default()
            },
            ..Wishes::default()
        },
        ..opening(item, &format!("{PLACE}master.m3u8"))
    }
}

impl Desk {
    /// What Kotlin heard about the ads of an item, in short.
    fn ads(&self, item: u32) -> Vec<String> {
        let read = |it: &[u8]| {
            if it[0] == 0 {
                return "over".to_owned();
            }
            let number = |at: usize| u32::from_le_bytes(it[at..at + 4].try_into().unwrap());
            let size = number(1) as usize;
            let name = std::str::from_utf8(&it[5..5 + size]).unwrap();
            let (index, count) = (number(5 + size) + 1, number(9 + size));
            let skip = match it[it.len() - 2..] {
                [0, _] => "",
                [_, 0] => " may",
                _ => " skip",
            };
            format!("{name} {index}/{count}{skip}")
        };
        self.heard(item, 16).into_iter().map(read).collect()
    }

    fn sees_ad(&self) -> bool {
        self.seen.last().is_some_and(|(width, _)| *width == AD)
    }

    fn sees_film(&self) -> bool {
        let last = self.seen.last();
        last.is_some_and(|(width, _)| FILM.contains(width))
    }

    /// Whether there is sound for this moment, or for the next one.
    fn hears(&self) -> bool {
        let position = self.position();
        let is_here = |packet: &Packet| {
            let end = packet.present + packet.duration;
            packet.present <= position + ms(100) && end > position
        };
        self.packets[1].iter().any(is_here)
    }

    /// Where the film is for the viewer.
    fn film(&self) -> Time {
        self.spot(self.engine.place().unwrap().show)
    }

    /// Where the ad is.
    fn ad(&self) -> Option<Time> {
        Some(self.spot(self.engine.place()?.ad?))
    }

    fn spot(&self, spot: Spot) -> Time {
        let is_there = spot.order.is_some_and(|order| self.orders >= order);
        if is_there { self.position() } else { spot.goal }
    }

    fn status(&self, item: u32) -> u8 {
        self.statuses(item).last().unwrap().1
    }

    fn until(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        for _ in 0..6000 {
            if is_so(self) {
                return;
            }
            self.run(10);
        }
        let widths: std::collections::BTreeSet<_> = self.seen.iter().map(|it| it.0).collect();
        let loads: Vec<_> = self.loads.iter().map(|it| (it.1, &it.2, it.3)).collect();
        let (ads, statuses) = (self.ads(1), self.statuses(1));
        panic!("never {what}: {ads:?} {statuses:?} {widths:?} {loads:#?}");
    }

    /// The same part was never loaded twice.
    fn assert_loaded_once(&self, name: &str) {
        let loads = self.loads.iter().filter(|load| load.2.contains(name));
        let mut loads: Vec<_> = loads.map(|load| (&load.2, load.3)).collect();
        loads.sort();
        let count = loads.len();
        loads.dedup();
        assert_eq!(loads.len(), count, "{:?}", self.loads);
    }

    /// The halves have heard exactly what the engine counts.
    pub(super) fn assert_in_step(&self) {
        let show = self.engine.show.as_ref().unwrap();
        let (front, _) = show.stands();
        assert_eq!(front.orders(), self.orders);
    }

    /// Nobody waits for more of an ad that is over.
    fn assert_no_ad_is_loaded(&self, item: u32) {
        let id = |load: &Download| load.2.contains("Tracks").then_some(load.1);
        let given_up = self.heard(item, 2);
        let is_given_up = |id: &u32| given_up.contains(&&id.to_le_bytes()[..]);
        let mut waits = self.waiting.iter().filter_map(id);
        assert!(waits.all(|id| is_given_up(&id)), "{:?}", self.waiting);
    }

    /// Android took the decoder or the sound device away, with all that was in it.
    pub(super) fn lose(&mut self, lane: Lane) {
        let index = usize::from(lane == Lane::Sound);
        self.packets[index].clear();
        let complaint = Complaint {
            trouble: Trouble::Lost,
            flushes: self.emptied[index],
        };
        self.engine
            .hear(Note::Complaint(lane, complaint), self.moment());
        self.settle();
    }
}

fn near(one: Time, other: Time) -> bool {
    one.is_near(other, ms(60))
}

#[test]
fn a_film_waits_for_an_ad_and_goes_on_where_it_was() {
    let mut desk = desk(&[("a", 5, &format!("{CLIP},{STAYS}"))]);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", |desk| desk.sees_ad());
    desk.assert_in_step();
    assert_eq!(desk.ads(1), ["a 1/1 may"]);
    assert!(near(desk.film(), ms(5000)), "{:?}", desk.film());
    assert_eq!(desk.status(1), PLAYING);
    let (_, last) = desk.seen[desk.seen.len() - 2];
    assert!(near(last, ms(4960)), "{last:?}");
    desk.run(2000);
    // The film stays where it is, and the ad moves on.
    assert!(near(desk.film(), ms(5000)));
    assert!(desk.ad().unwrap().is_near(ms(2000), ms(100)));
    desk.until("the film", |desk| desk.sees_film());
    desk.assert_in_step();
    assert_eq!(desk.ads(1), ["a 1/1 may", "over"]);
    assert_eq!(desk.ad(), None);
    assert!(near(desk.film(), ms(5000)), "{:?}", desk.film());
    assert!(desk.hears());
    let (_, first) = *desk.seen.last().unwrap();
    assert!(near(first, last), "{first:?} after {last:?}");
    desk.until("the end", |desk| desk.status(1) == ENDED);
    assert!(near(desk.film(), ms(12_000)), "{:?}", desk.film());
    // Kotlin hears nothing of the change but the ad itself.
    let statuses: Vec<_> = desk.statuses(1).iter().map(|status| status.1).collect();
    assert_eq!(statuses, [LOADING, BUFFERING, PLAYING, ENDED]);
    for name in ["high", "low", "english", "words", "Tracks"] {
        desk.assert_loaded_once(name);
    }
}

#[test]
fn ads_come_before_the_film_in_the_middle_and_after_it() {
    let mut desk = desk(&[
        ("a", 0, &format!("CUE=\"PRE\",{CLIP}")),
        ("b", 6, &format!("{CLIP},{STAYS}")),
        ("c", 12, &format!("CUE=\"POST\",{CLIP}")),
    ]);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("the first ad", Desk::sees_ad);
    // Nobody has to wait for the film to see an ad.
    assert!(desk.is_ready(1, 1));
    assert_eq!(desk.film(), Time::ZERO);
    desk.until("the film", Desk::sees_film);
    assert_eq!(desk.film(), Time::ZERO);
    let since = desk.now;
    desk.until("the second ad", Desk::sees_ad);
    assert!(near((desk.now - since).into(), ms(6000)));
    desk.until("the film", Desk::sees_film);
    desk.until("the last ad", Desk::sees_ad);
    assert_eq!(desk.status(1), PLAYING);
    desk.until("the end", |desk| desk.status(1) == ENDED);
    // The last picture of the film comes back.
    desk.run(100);
    let last = desk.seen.last();
    assert!(
        desk.sees_film() && near(desk.film(), ms(12_000)),
        "{last:?} {:?}",
        desk.film()
    );
    assert!(near(desk.seen.last().unwrap().1, ms(11_960)));
    let all = ["a", "b", "c"].map(|name| [format!("{name} 1/1 may"), "over".to_owned()]);
    assert_eq!(desk.ads(1), all.concat());
    desk.assert_loaded_once("high");
    desk.assert_loaded_once("english");
    // Whoever goes back sees the film again.
    let to = ms(3000);
    desk.send(Command::Seek { number: 2, to });
    desk.run(500);
    assert_eq!(desk.statuses(1).last(), Some(&(2, PLAYING)));
    assert!(near(desk.film(), ms(3500)));
}

#[test]
fn an_ad_is_loaded_before_its_turn() {
    for (cue, at) in [("ONCE", 8), ("POST", 12)] {
        let mut desk = desk(&[("a", at, &format!("CUE=\"{cue}\",{CLIP},{STAYS}"))]);
        desk.send(Command::Open(Box::new(film(1))));
        desk.run(7000);
        // From here on there is no network, and nobody notices.
        desk.is_offline = true;
        desk.until("the end", |desk| desk.status(1) == ENDED);
        assert_eq!(desk.ads(1), ["a 1/1 may", "over"], "{cue}");
        let took = Time::from(desk.now - Duration::from_secs(1000));
        assert!(took.is_near(ms(16_023), ms(100)), "{cue}: {took:?}");
        let statuses: Vec<_> = desk.statuses(1).iter().map(|status| status.1).collect();
        assert_eq!(statuses, [LOADING, BUFFERING, PLAYING, ENDED], "{cue}");
    }
}

#[test]
fn an_ad_takes_its_share_of_the_memory_only_while_it_is_shown() {
    let mut desk = desk(&[("a", 5, &format!("{CLIP},{STAYS}"))]);
    desk.send(Command::Open(Box::new(film(1))));
    let small = memory::share(None);
    let film = |desk: &Desk| desk.engine.show.as_ref().unwrap().preferences.clone();
    desk.until("an ad that gets ready", |desk| {
        desk.engine.show.as_ref().unwrap().ads.next.is_some()
    });
    let next = |desk: &Desk| {
        let ad = desk.engine.show.as_ref().unwrap().ads.next.as_ref();
        ad.map(|ad| (ad.seat.is_some(), ad.memory))
    };
    assert_eq!(next(&desk), Some((false, small)));
    // What the viewer wants is for all of them, and the memory is for each.
    let has_more = |memory: Option<Memory>| memory.is_some_and(|all| all.ahead() > small.ahead());
    assert!(has_more(film(&desk).memory));
    desk.send(Command::Prefer(Wishes {
        bitrate: Some(5_000_000),
        ..Wishes::default()
    }));
    assert_eq!(next(&desk), Some((false, small)));
    assert_eq!(film(&desk).max_bitrate, Some(5_000_000));
    assert!(has_more(film(&desk).memory));

    desk.until("an ad", Desk::sees_ad);
    desk.run(200);
    let shown = &desk.engine.show.as_ref().unwrap().ads.shown;
    assert!(shown.as_ref().unwrap().seat.is_some());
    desk.until("the film", Desk::sees_film);
    assert!(desk.engine.show.as_ref().unwrap().ads.shown.is_none());
    desk.until("the end", |desk| desk.status(1) == ENDED);
}

#[test]
fn a_break_can_have_more_than_one_ad() {
    let list = |parts: &str| format!("{{\"ASSETS\": [{parts}]}}").into_bytes();
    let part = |name: &str| format!("{{\"URI\": \"{name}\", \"DURATION\": 4}}");
    let mut desk = desk(&[(
        "a",
        5,
        &format!("X-ASSET-LIST=\"https://example.com/list\",{STAYS}"),
    )]);
    let parts = ["Tracks.mkv", "nothing.mp4", "Clip.mp4"]
        .map(part)
        .join(",");
    desk.files
        .insert("https://example.com/list".to_owned(), list(&parts));
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("the end", |desk| desk.status(1) == ENDED);
    // The one in the middle is not there.
    assert_eq!(desk.ads(1), ["a 1/3 may", "a 3/3 may", "over"]);
    let took = desk.now - Duration::from_secs(1000);
    assert!(near(took.into(), ms(20_000 + 60)), "{took:?}");
    desk.assert_loaded_once("high");
}

#[test]
fn an_ad_without_a_place_to_go_on_takes_the_place_of_the_film() {
    let mut desk = desk(&[("a", 5, CLIP)]);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", Desk::sees_ad);
    desk.until("the film", Desk::sees_film);
    assert!(near(desk.film(), ms(9023)), "{:?}", desk.film());
    let first = desk.seen.last().unwrap().1;
    assert!(near(first, ms(9000)), "{first:?}");
    desk.until("the end", |desk| desk.status(1) == ENDED);
    desk.assert_loaded_once("high");
}

#[test]
fn an_ad_that_does_not_work_does_not_hurt_the_film() {
    // What is wrong, and how long the film waits at most, if there is time before the ad is
    // due and if there is none.
    type Trouble = fn(&mut Desk);
    let troubles: [(&str, Trouble, [i64; 2]); 5] = [
        (
            "is not there",
            |desk| drop(desk.files.remove("https://example.com/Tracks.mkv")),
            [100, 100],
        ),
        (
            "is no film",
            |desk| {
                let address = "https://example.com/Tracks.mkv".to_owned();
                desk.files.insert(address, vec![7; 5000]);
            },
            [100, 100],
        ),
        ("never comes", |desk| desk.silent = "Tracks", [8100, 8100]),
        (
            "breaks off before it can begin",
            |desk| (desk.cut, desk.reach) = ("Tracks", 3_000),
            [1200, 6500],
        ),
        (
            "has a codec that nobody knows",
            |desk| desk.decodes = |mime| !mime.contains("avc1.64"),
            [100, 100],
        ),
    ];
    for at in [0, 5, 12] {
        for (name, trouble, patience) in troubles {
            let cue = match at {
                0 => "CUE=\"PRE\",",
                12 => "CUE=\"POST\",",
                _ => "",
            };
            let mut desk = desk(&[("a", at, &format!("{cue}{CLIP},{STAYS}"))]);
            trouble(&mut desk);
            desk.send(Command::Open(Box::new(film(1))));
            desk.until("the end", |desk| desk.status(1) == ENDED);
            let took = Time::from(desk.now - Duration::from_secs(1000)) - ms(12_000);
            let patience = ms(patience[usize::from(at == 0)]);
            assert!(took < patience, "{name} at {at}: {took:?}");
            assert!(desk.ads(1).is_empty(), "{name} at {at}");
            assert!(desk.heard(1, 14).is_empty(), "{name} at {at}");
            assert!(near(desk.film(), ms(12_000)) && desk.sees_film());
            desk.assert_loaded_once("high");
            desk.assert_no_ad_is_loaded(1);
        }
    }
}

#[test]
fn an_ad_that_breaks_off_is_here_at_its_turn_if_the_server_is_back() {
    let folder = "https://example.com/ad";
    let text = format!("X-ASSET-URI=\"{folder}/low.m3u8\",{STAYS}");
    let mut desk = desk(&[("a", 11, &text)]);
    let clips = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/stream");
    for name in ["low.m3u8", "low.mp4"] {
        let file = std::fs::read(clips.join(name)).unwrap();
        desk.files.insert(format!("{folder}/{name}"), file);
    }
    // There is a segment of two seconds, and a part of the next one. That is too little to be
    // ready, and after six seconds its player does not try again by itself.
    (desk.cut, desk.reach) = ("ad/low.mp4", 12_000);
    desk.send(Command::Open(Box::new(film(1))));
    desk.run(7500);
    desk.reach = u64::MAX;
    // Its pictures look like those of the film.
    desk.until("an ad", |desk| desk.ad().is_some());
    let took = desk.now - Duration::from_secs(1000);
    assert!(near(took.into(), ms(11_000)), "{took:?}");
}

#[test]
fn a_silent_server_holds_the_film_once_and_not_for_each_of_its_ads() {
    for at in [0, 5, 12] {
        let cue = match at {
            0 => "CUE=\"PRE\",",
            12 => "CUE=\"POST\",",
            _ => "",
        };
        let listed = format!("{cue}X-ASSET-LIST=\"https://example.com/list\",{STAYS}");
        let mut desk = desk(&[("a", at, &listed), ("b", at, &format!("{cue}{CLIP}"))]);
        let ads = [r#"{"URI": "Tracks.mkv"}"#; 20].join(",");
        let list = format!("{{\"ASSETS\": [{ads}]}}");
        desk.files
            .insert("https://example.com/list".to_owned(), list.into());
        desk.silent = "Tracks";
        desk.send(Command::Open(Box::new(film(1))));
        desk.until("the end", |desk| desk.status(1) == ENDED);
        let took = Time::from(desk.now - Duration::from_secs(1000)) - ms(12_000);
        assert!(took < ms(8100), "{at}: {took:?}");
        assert!(desk.sees_film() && desk.ads(1).is_empty());
        desk.assert_no_ad_is_loaded(1);
    }
}

#[test]
fn an_ad_for_the_ears_has_only_one_picture() {
    let place = format!("X-ASSET-URI=\"https://example.com/Still.mp4\",{STAYS}");
    let mut desk = desk(&[("a", 5, &place)]);
    let still = file("Still.mp4");
    desk.files
        .insert("https://example.com/Still.mp4".to_owned(), still);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", Desk::sees_ad);
    assert!(near(desk.film(), ms(5000)));
    desk.run(3000);
    assert!(desk.sees_ad() && desk.status(1) == PLAYING);
    assert!(near(desk.ad().unwrap(), ms(3000)));
    desk.until("the end", |desk| desk.status(1) == ENDED);
    let took = Time::from(desk.now - Duration::from_secs(1000));
    assert!(near(took, ms(16_000)), "{took:?}");
}

#[test]
fn an_ad_that_stops_in_the_middle_does_not_hold_the_film() {
    // The film has only the high quality, and the ad is the low one. The server says nothing
    // about its third part, or after some time that it is not there.
    for (is_silent, patience) in [(true, 8200), (false, 300)] {
        let place = format!("X-ASSET-URI=\"{PLACE}ad.m3u8\",{STAYS}");
        let mut desk = desk(&[("a", 5, &place)]);
        let low = std::str::from_utf8(&desk.files[&format!("{PLACE}low.m3u8")]).unwrap();
        let (third, _) = low.match_indices("#EXT-X-BYTERANGE:").nth(2).unwrap();
        let (start, rest) = low.split_at(third);
        let start = start.replace("CLASS=", "X-CLASS=");
        let rest = rest.replace("low.mp4", "nowhere.mp4");
        let ad = format!("{start}{rest}").into_bytes();
        desk.files.insert(format!("{PLACE}ad.m3u8"), ad);
        desk.send(Command::Open(Box::new(Opening {
            address: opening(1, &format!("{PLACE}high.m3u8")).address,
            ..film(1)
        })));
        let sees_ad = |desk: &Desk| desk.seen.last().is_some_and(|it| it.0 == FILM[0]);
        desk.until("the ad", sees_ad);
        desk.run(3000);
        assert_eq!(desk.status(1), PLAYING);
        desk.until("a wait", |desk| desk.status(1) == BUFFERING);
        assert!(desk.ad().unwrap().is_near(ms(4000), ms(200)));
        if !is_silent {
            desk.silent = "nobody";
        }
        let since = desk.now;
        desk.until("the film", |desk| !sees_ad(desk));
        let took = Time::from(desk.now - since);
        assert!(took < ms(patience), "{is_silent}: {took:?}");
        assert!(near(desk.film(), ms(5000)));
        assert_eq!(desk.ads(1), ["a 1/1 may", "over"]);
        desk.until("the end", |desk| desk.status(1) == ENDED);
        assert!(desk.heard(1, 14).is_empty());
    }
}

#[test]
fn an_ad_in_one_file_that_breaks_off_plays_what_is_here() {
    // Two thirds of each file arrive. Both kinds can begin before all of it is here.
    for (name, reach) in [("Tracks.mkv", 40_000), ("Clip.mp4", 230_000)] {
        let place = format!("CUE=\"PRE\",X-ASSET-URI=\"https://example.com/{name}\",{STAYS}");
        let mut desk = desk(&[("a", 0, &place)]);
        (desk.cut, desk.reach) = (name, reach);
        desk.send(Command::Open(Box::new(film(1))));
        desk.until("the ad", |desk| desk.ad().is_some());
        desk.run(1500);
        assert_eq!(desk.status(1), PLAYING, "{name}");
        desk.until("a wait", |desk| desk.status(1) == BUFFERING);
        let since = desk.now;
        desk.until("the film", |desk| desk.ad().is_none());
        let took = Time::from(desk.now - since);
        assert!(took < ms(8200), "{name}: {took:?}");
        assert_eq!(desk.ads(1), ["a 1/1 may", "over"], "{name}");
        desk.until("the end", |desk| desk.status(1) == ENDED);
        assert!(desk.heard(1, 14).is_empty(), "{name}");
        assert!(near(desk.film(), ms(12_000)), "{name}");
    }
}

#[test]
fn a_viewer_pauses_in_an_ad() {
    let mut desk = desk(&[("a", 5, &format!("{CLIP},{STAYS}"))]);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", Desk::sees_ad);
    desk.run(1000);
    desk.send(Command::Pause);
    let ad = desk.ad().unwrap();
    assert_eq!(desk.status(1), PAUSED);
    desk.run(60_000);
    assert_eq!(desk.ad(), Some(ad));
    desk.send(Command::Play);
    desk.run(1000);
    assert_eq!(desk.status(1), PLAYING);
    assert!(near(desk.ad().unwrap(), ad + ms(1000)));
    // The film goes on by itself.
    desk.until("the film", Desk::sees_film);
    let since = desk.now;
    desk.until("the end", |desk| desk.status(1) == ENDED);
    assert!(near((desk.now - since).into(), ms(7000)));
}

#[test]
fn a_viewer_leaves_an_ad() {
    let list = r#"{"ASSETS": [{"URI": "Tracks.mkv"}], "SKIP-CONTROL": {"OFFSET": 2}}"#;
    let listed = format!("X-ASSET-LIST=\"https://example.com/list\",{STAYS}");
    let mut desk = desk(&[("a", 5, &listed)]);
    desk.files
        .insert("https://example.com/list".to_owned(), list.into());
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", Desk::sees_ad);
    desk.run(1000);
    // Not so soon.
    desk.send(Command::Skip);
    desk.run(200);
    assert!(desk.sees_ad());
    desk.run(1000);
    assert_eq!(desk.ads(1), ["a 1/1", "a 1/1 skip"]);
    desk.send(Command::Skip);
    assert!(desk.sees_film() && near(desk.film(), ms(5000)));
    assert_eq!(desk.ads(1).last().unwrap(), "over");
    desk.run(1000);
    assert_eq!(desk.status(1), PLAYING);
    assert!(near(desk.film(), ms(6000)));
}

#[test]
fn a_viewer_goes_somewhere_else_from_an_ad() {
    for (cue, rest, stays) in [
        ("ONCE", "", false),
        ("ONCE", ",X-RESTRICT=\"SKIP,JUMP\"", true),
        ("PRE", "", true),
        ("POST", "", false),
    ] {
        let at = if cue == "POST" { 12 } else { 5 };
        let text = format!("CUE=\"{cue}\",{CLIP}{rest}");
        for pauses in [false, true] {
            let mut desk = desk(&[("a", at, &text)]);
            desk.send(Command::Open(Box::new(film(1))));
            desk.until("an ad", Desk::sees_ad);
            desk.run(1000);
            if pauses {
                desk.send(Command::Pause);
            }
            let to = ms(2000);
            desk.send(Command::Seek { number: 2, to });
            desk.run(200);
            // The controls show the new place in any case.
            assert_eq!(desk.engine.place().unwrap().number, 2, "{text}");
            let played = if pauses || stays { 0 } else { 200 };
            assert!(
                near(desk.film(), ms(2000 + played)),
                "{text}: {:?}",
                desk.film()
            );
            assert_eq!(desk.sees_ad(), stays, "{text}");
            assert!(desk.is_ready(1, 2), "{text}");
            let status = if pauses { PAUSED } else { PLAYING };
            assert_eq!(desk.statuses(1).last(), Some(&(2, status)), "{text}");
            desk.send(Command::Play);
            desk.until("the film", Desk::sees_film);
            desk.assert_in_step();
            desk.run(1000);
            assert!(
                near(desk.film(), ms(3000 + played)),
                "{text}: {:?}",
                desk.film()
            );
            assert_eq!(desk.statuses(1).last(), Some(&(2, PLAYING)), "{text}");
            assert!(desk.hears(), "{text}");
        }
    }
}

#[test]
fn a_film_has_its_sound_when_the_viewer_goes_back_from_the_ad_after_it() {
    for choice in [0, 1] {
        let mut desk = desk(&[("a", 12, &format!("CUE=\"POST\",{CLIP}"))]);
        desk.send(Command::Open(Box::new(film(1))));
        desk.run(6000);
        // From here on there are other pictures, while the sound is there from the beginning.
        let lane = Lane::Picture;
        let choice = Some(choice);
        desk.send(Command::Select { lane, choice });
        desk.until("an ad", Desk::sees_ad);
        let to = ms(2700);
        desk.send(Command::Seek { number: 2, to });
        desk.until("the film", Desk::sees_film);
        for _ in 0..80 {
            desk.run(100);
            assert!(desk.hears(), "{choice:?}: {:?}", desk.film());
        }
        desk.assert_in_step();
    }
}

#[test]
fn the_wait_is_over_with_the_first_picture_of_the_ad_before_a_film() {
    let mut desk = desk(&[("a", 0, &format!("CUE=\"PRE\",{CLIP},{STAYS}"))]);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", Desk::sees_ad);
    desk.run(100);
    assert!(desk.sees_ad());
    assert_eq!(desk.heard(1, 19).len(), 1);
    desk.until("the film", Desk::sees_film);
    desk.run(1000);
    assert_eq!(desk.heard(1, 19).len(), 1);
}

#[test]
fn an_ad_plays_as_it_is_and_the_film_as_the_viewer_wants() {
    let mut desk = desk(&[("a", 5, &format!("{CLIP},{STAYS}"))]);
    desk.send(Command::Open(Box::new(Opening {
        rate: 2.,
        ..film(1)
    })));
    let since = desk.now;
    desk.until("an ad", Desk::sees_ad);
    assert!(near((desk.now - since).into(), ms(2500)));
    desk.run(1000);
    assert!(desk.ad().unwrap().is_near(ms(1000), ms(60)));
    desk.send(Command::Rate(1.5));
    desk.run(1000);
    assert!(desk.ad().unwrap().is_near(ms(2000), ms(60)));
    let choice = Some(1);
    let lane = Lane::Sound;
    desk.send(Command::Select { lane, choice });
    desk.until("the film", Desk::sees_film);
    desk.run(1000);
    assert!(near(desk.film(), ms(6500)), "{:?}", desk.film());
    // The film speaks German now, and only what is still to come was loaded for that.
    let german = desk
        .loads
        .iter()
        .filter(|load| load.2.ends_with("german.mp4"));
    let first = german.filter_map(|load| load.3).map(|range| range.0).nth(1);
    assert!(first.unwrap() > 765, "{first:?}");
    desk.assert_loaded_once("high");
}

#[test]
fn nobody_reads_the_subtitles_of_the_film_over_an_ad() {
    let shown = |desk: &Desk| {
        let cues = desk.heard(1, 7).into_iter().next_back();
        cues.map(|it| String::from_utf8_lossy(it).into_owned())
    };
    for always in [true, false] {
        let mut desk = desk(&[("a", 5, &format!("{CLIP},{STAYS}"))]);
        let mut film = film(1);
        film.wishes.subtitles.always = always;
        desk.send(Command::Open(Box::new(film)));
        desk.send(Command::Subtitles {
            choice: Some(Some(0)),
            second: None,
            delay: Time::ZERO,
        });
        desk.run(4500);
        assert!(shown(&desk).unwrap().contains("They sleep"));
        desk.until("an ad", Desk::sees_ad);
        assert_eq!(shown(&desk).unwrap(), "\0\0\0\0");
        desk.run(500);
        // Those of the ad follow the rules, whatever the viewer reads in the film.
        let own = shown(&desk).unwrap();
        assert_eq!(own != "\0\0\0\0", always, "{own}");
        assert!(!own.contains("They sleep"));
        desk.until("the film", Desk::sees_film);
        desk.run(100);
        assert!(shown(&desk).unwrap().contains("They sleep"));
        desk.run(3500);
        assert!(shown(&desk).unwrap().contains("It is warm"));
    }
}

#[test]
fn an_ad_gets_its_media_again_when_a_decoder_goes_away() {
    let mut desk = desk(&[("a", 5, &format!("{CLIP},{STAYS}"))]);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", Desk::sees_ad);
    desk.run(1000);
    // The app was in the background for a while, and the sound went on.
    desk.engine.hear(Note::Window(false), desk.moment());
    desk.run(500);
    Lane::ALL.into_iter().for_each(|lane| desk.lose(lane));
    desk.engine.hear(Note::Window(true), desk.moment());
    desk.run(100);
    assert!(desk.sees_ad());
    assert!(near(desk.ad().unwrap(), ms(1600)));
    let shown = desk.seen.last().unwrap().1;
    assert!(near(shown, ms(1600)), "{shown:?}");
    desk.until("the film", Desk::sees_film);
    desk.run(500);
    Lane::ALL.into_iter().for_each(|lane| desk.lose(lane));
    desk.run(500);
    let shown = desk.seen.last().unwrap().1;
    assert!(near(shown, ms(6000)), "{shown:?}");
    desk.assert_in_step();
    desk.assert_loaded_once("high");
    desk.assert_loaded_once("Tracks");
}

#[test]
fn another_item_can_come_during_an_ad() {
    let mut desk = desk(&[("a", 5, &format!("{CLIP},{STAYS}"))]);
    desk.send(Command::Open(Box::new(film(1))));
    desk.until("an ad", Desk::sees_ad);
    desk.run(500);
    let file = |item| Box::new(opening(item, "https://example.com/Clip.mp4"));
    desk.send(Command::Prepare(Some(file(2))));
    let mut next = file(2);
    next.plays = true;
    desk.send(Command::Open(next));
    assert!(desk.is_ready(2, 2));
    desk.assert_in_step();
    desk.run(1000);
    assert_eq!(desk.statuses(2).last(), Some(&(2, PLAYING)));
    assert!(near(desk.film(), ms(1000)) && desk.ad().is_none());
    assert_eq!(desk.seen.last().unwrap().0, FILM[1]);
    // Nothing plays any more once the player is closed, whatever was on.
    desk.send(Command::Open(Box::new(film(3))));
    desk.until("an ad", Desk::sees_ad);
    desk.send(Command::Close);
    assert!(desk.packets.iter().all(Vec::is_empty));
    let place = desk.position();
    desk.run(1000);
    assert_eq!(desk.position(), place);
    // An answer that comes too late does no harm.
    let id = desk.loads.last().unwrap().1;
    let note = Note::Command(Command::Finished { item: 3, id });
    desk.engine.hear(note, desk.moment());
    desk.settle();
}

#[test]
fn an_ad_before_the_next_item_is_ready_with_it() {
    let mut desk = desk(&[("a", 0, &format!("CUE=\"PRE\",{CLIP}"))]);
    let first = Opening {
        plays: true,
        ..opening(1, "file:///Clip.mp4")
    };
    desk.send(Command::Open(Box::new(first)));
    desk.send(Command::Prepare(Some(Box::new(film(2)))));
    desk.run(1000);
    assert!(desk.ads(2).is_empty());
    // By now everything is here that both of them need to begin.
    desk.is_offline = true;
    let before = desk.seen.len();
    desk.send(Command::Open(Box::new(film(2))));
    assert!(desk.is_ready(2, 2));
    assert_eq!(desk.ads(2), ["a 1/1 may"]);
    desk.run(1000);
    // Nobody sees a picture of the film before that of the ad.
    assert!(desk.seen[before..].iter().all(|(width, _)| *width == AD));
    assert_eq!(desk.statuses(2).last(), Some(&(2, PLAYING)));
}

pub(super) struct Dice(pub(super) u64);

impl Dice {
    /// A number below `sides`.
    pub(super) fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

#[test]
fn whatever_happens_the_film_comes_to_its_end() {
    for seed in 1..=25 {
        torment(seed);
    }
}

#[test]
fn an_ad_at_the_border_keeps_two_items_apart() {
    let clip = |item| Opening {
        plays: true,
        ..opening(item, "file:///Clip.mp4")
    };
    let runs = |breaks: &[_], first: Opening, next: Opening| {
        let mut desk = desk(breaks);
        desk.send(Command::Open(Box::new(first)));
        desk.send(Command::Prepare(Some(Box::new(next))));
        desk.until("over", |desk| {
            desk.engine.is_ahead() || desk.status(1) == ENDED
        });
        desk
    };
    let last = [("a", 12, &*format!("CUE=\"POST\",{CLIP}"))];
    let desk = runs(&last, film(1), clip(2));
    assert!(desk.heard(1, FOLLOWED).is_empty());
    assert_eq!(desk.ads(1), ["a 1/1 may", "over"]);
    let first = [("a", 0, &*format!("CUE=\"PRE\",{CLIP}"))];
    let desk = runs(&first, clip(1), film(2));
    assert!(desk.heard(1, FOLLOWED).is_empty());
    // One that is over long before does not matter.
    let early = [("a", 4, &*format!("{CLIP},{STAYS}"))];
    let desk = runs(&early, film(1), clip(2));
    assert_eq!(desk.heard(1, FOLLOWED).len(), 1);
    assert_eq!(desk.ads(1), ["a 1/1 may", "over"]);
}

/// Everything that can happen, in any order.
fn torment(seed: u64) {
    let mut dice = Dice(seed * 7919);
    let ads: Vec<_> = (0..1 + dice.roll(4))
        .map(|_| {
            let (cue, at) = match dice.roll(6) {
                0 => ("CUE=\"PRE\",", 0),
                1 => ("CUE=\"POST\",", 12),
                2 => ("CUE=\"ONCE\",", dice.roll(12) as u32),
                _ => ("", dice.roll(12) as u32),
            };
            let clip = match dice.roll(8) {
                0 => CLIP.replace("Tracks", "nothing"),
                1 | 2 => "X-ASSET-LIST=\"https://example.com/list\"".to_owned(),
                _ => CLIP.to_owned(),
            };
            let stays = ["", ",X-RESUME-OFFSET=0", ",X-RESTRICT=\"SKIP,JUMP\""];
            let rest = stays[dice.roll(3) as usize];
            (at, format!("{cue}{clip}{rest}"))
        })
        .collect();
    let names = ["a", "b", "c", "d"];
    let breaks: Vec<_> = names
        .iter()
        .zip(&ads)
        .map(|(name, (at, rest))| (*name, *at, rest.as_str()))
        .collect();
    let mut desk = desk(&breaks);
    let list = r#"{"ASSETS": [{"URI": "Tracks.mkv"}, {"URI": "Clip.mp4"}], "SKIP-CONTROL": {"OFFSET": 1}}"#;
    desk.files
        .insert("https://example.com/list".to_owned(), list.into());
    desk.send(Command::Open(Box::new(film(1))));
    let mut story = Vec::new();
    let mut number = 1;
    let mut has_window = true;
    for _ in 0..40 {
        let roll = dice.roll(20);
        story.push(roll);
        match roll {
            0 => desk.send(Command::Pause),
            1 | 2 => desk.send(Command::Play),
            3 | 4 => {
                number += 1;
                let to = ms(dice.roll(125) as i64 * 100);
                desk.send(Command::Seek { number, to });
            }
            5 => desk.send(Command::Skip),
            6 => desk.send(Command::Rate([0.5, 1., 2.][dice.roll(3) as usize])),
            7 => {
                has_window = !has_window;
                desk.engine.hear(Note::Window(has_window), desk.moment());
                desk.settle();
            }
            8 => Lane::ALL.into_iter().for_each(|lane| desk.lose(lane)),
            9 => desk.lose(Lane::ALL[dice.roll(2) as usize]),
            10 => {
                number += 1;
                let forward = dice.roll(2) == 0;
                desk.send(Command::Step { number, forward });
            }
            11 => {
                let choice = Some(dice.roll(2) as usize);
                let lane = Lane::ALL[dice.roll(2) as usize];
                desk.send(Command::Select { lane, choice });
            }
            12 => desk.is_offline = !desk.is_offline,
            13 => desk.silent = ["nowhere", "Tracks", "list", "stream"][dice.roll(4) as usize],
            14 => desk.send(Command::Repeat(None)),
            _ => (),
        }
        desk.run(dice.roll(150) * 10);
        desk.assert_in_step();
        let is_film = desk.ad().is_none() && desk.film() < ms(11_900);
        if is_film && !desk.is_offline && desk.status(1) == PLAYING {
            assert!(
                desk.hears(),
                "{seed}: {breaks:?} {story:?} {:?}",
                desk.film()
            );
        }
    }
    // Everything gets well again.
    desk.is_offline = false;
    desk.silent = "nowhere";
    desk.engine.hear(Note::Window(true), desk.moment());
    desk.settle();
    desk.send(Command::Rate(1.));
    desk.send(Command::Play);
    for _ in 0..9000 {
        if desk.status(1) == ENDED {
            break;
        }
        desk.run(10);
    }
    let seen: Vec<_> = desk.seen.iter().rev().take(3).collect();
    let what = format!(
        "{seed}: {breaks:?} {story:?} {:?} {seen:?} {:?} {:?}",
        desk.film(),
        desk.ads(1),
        desk.statuses(1).iter().rev().take(4).collect::<Vec<_>>(),
    );
    assert_eq!(desk.status(1), ENDED, "{what}");
    desk.run(200);
    desk.assert_in_step();
    assert!(desk.sees_film() && near(desk.film(), ms(12_000)), "{what}");
    assert!(desk.heard(1, 14).is_empty(), "{what}");
    let ads = desk.ads(1);
    assert!(ads.last().is_none_or(|last| last == "over"), "{what}");
    desk.assert_no_ad_is_loaded(1);
}

#[test]
fn a_decoder_has_room_for_all_qualities_of_the_next_item() {
    let mut desk = desk(&[]);
    let small = Opening {
        plays: true,
        ..opening(1, "file:///Tracks.mkv")
    };
    desk.send(Command::Open(Box::new(small)));
    desk.send(Command::Prepare(Some(Box::new(film(2)))));
    assert_eq!(desk.engine.largest(), (AD, 72));
    let has_film = |desk: &Desk| {
        let mut packets = desk.packets[0].iter();
        packets.any(|packet| packet.format.track.width == FILM[0])
    };
    desk.until("got a picture of the film", has_film);
    // It opens for the first packet, which is of the lowest quality.
    assert_eq!(desk.engine.item(), Some(1));
    assert_eq!(desk.engine.largest(), (FILM[1], 180));
}

#[test]
fn the_next_stream_begins_as_well_as_the_connection_allows() {
    // The speed of a disk says nothing about the connection.
    for (nearby, first) in [(false, "high.m3u8"), (true, "low.m3u8")] {
        let mut desk = desk(&[]);
        desk.nearby = nearby;
        // Only a download that takes a moment tells how fast the connection is.
        desk.silent = "low.mp4";
        desk.send(Command::Open(Box::new(film(1))));
        desk.run(50);
        desk.silent = "nowhere";
        desk.send(Command::Prepare(Some(Box::new(film(2)))));
        desk.run(4000);
        let list = |item: u32| {
            let mut lists = desk.loads.iter().filter(|load| load.0 == item);
            let is_picture =
                |load: &&Download| ["low", "high"].iter().any(|name| load.2.contains(name));
            lists.find(is_picture).unwrap().2.clone()
        };
        assert_eq!(list(1), format!("{PLACE}low.m3u8"));
        assert_eq!(list(2), format!("{PLACE}{first}"));
    }
}
