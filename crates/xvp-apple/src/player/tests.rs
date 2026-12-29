//! Films between the player and the outputs of a host.

use super::*;
use crate::sample::tests::decoder::{ALONE, Made};
use std::sync::PoisonError;

const CLIP: &[u8] = include_bytes!("../../../../testdata/Clip.mp4");
/// Its decoder needs some pictures before others that are shown in front of them.
const SIGNS: &[u8] = include_bytes!("../../../../testdata/Signs.mp4");

#[test]
fn cue_colors_line_up_with_decorations_in_json() {
    let cues =
        xvp_core::captions::parse("WEBVTT\n\n00:01.000 --> 00:02.000\n<c.red>山</c><i>B</i>\n")
            .unwrap();
    let line = cue(&cues[0]);
    assert_eq!(line["colors"], json!([0xff0000, null]));
    assert_eq!(line["decorations"], json!([0, 1, 0, 1, 2, 2]));
}

#[test]
fn the_end_of_a_live_caption_is_a_number_in_json() {
    let mut cues = xvp_core::captions::parse("00:00:00 --> 00:00:02\nHello").unwrap();
    cues[0].end = f64::INFINITY;
    assert!(cue(&cues[0])["end"].as_f64().is_some_and(|end| end > 2.));
}

/// The clip with the matrix of a phone that was held upright.
fn on_its_side() -> Vec<u8> {
    const ONE: u32 = 1 << 16;
    let bytes = |numbers: &[u32]| numbers.iter().copied().flat_map(u32::to_be_bytes).collect();
    let end = [0, 0, 1 << 30, 320 * ONE, 180 * ONE];
    // Only the header of the pictures has their size behind the matrix.
    let old: Vec<u8> = bytes(&[&[ONE, 0, 0, 0, ONE, 0][..], &end].concat());
    let new: Vec<u8> = bytes(&[&[0, ONE, 0, ONE.wrapping_neg(), 0, 0][..], &end].concat());
    let mut film = CLIP.to_vec();
    let places = film.windows(old.len());
    let place = places.into_iter().position(|part| part == old).unwrap();
    film[place..][..new.len()].copy_from_slice(&new);
    film
}

/// An application that has the film on its disk, and shows nothing.
struct Host {
    core: Core,
    film: Vec<u8>,
    now: Duration,
    /// Where the clock is, and how fast it runs.
    position: Time,
    rate: f64,
    /// How many pictures its screen takes, and the times of those that it has.
    room: usize,
    times: Vec<f64>,
    /// The light of each of them, if it is decoded.
    lights: Vec<Option<Vec<u8>>>,
    /// How many it got only for the decoder.
    hidden: usize,
    /// From when to when it has sound, one piece after the other.
    sounds: Vec<(f64, f64)>,
    /// Where the player said that the film is over.
    ended: Option<Time>,
    /// Whether the clock went to a place whose picture is not here yet.
    is_landing: bool,
}

impl Host {
    /// With a film that is not upright.
    fn new() -> Self {
        Self {
            // A screen takes about nine pictures that are decoded.
            room: 9,
            ..Self::with(on_its_side())
        }
    }

    fn with(film: Vec<u8>) -> Self {
        Self::open(film, None)
    }

    fn open(film: Vec<u8>, start: Option<Time>) -> Self {
        let source = Source {
            address: "file:///film.mp4".to_owned(),
            backups: Vec::new(),
            kind: Some(Kind::Film),
            start,
            nearby: true,
            date: Time::ZERO,
            client_data: None,
            breaks: false,
        };
        Self {
            core: Core::new(source, Preferences::default()),
            film,
            now: Duration::ZERO,
            position: Time::ZERO,
            rate: 0.,
            room: usize::MAX,
            times: Vec::new(),
            lights: Vec::new(),
            hidden: 0,
            sounds: Vec::new(),
            ended: None,
            is_landing: false,
        }
    }

    fn send(&mut self, event: Event<'_>) {
        self.core.handle(self.moment(), event);
    }

    /// Do what the player wants, as the pipeline does. Says whether it dropped pictures.
    fn carry_out(&mut self) -> bool {
        let mut dropped = false;
        loop {
            let task = self.core.order();
            match (task.kind, task.lane) {
                (0, _) => return dropped,
                (1, _) => self.fetch(&task.fetch),
                (3, 0) => self.feed(),
                (3, _) => {
                    while let Some(sample) = self.core.sample(Lane::Sound).map(Made) {
                        self.sounds.push(sample.heard());
                    }
                }
                (4, 0) => {
                    dropped = true;
                    self.times.clear();
                    self.lights.clear();
                }
                (4, _) => self.sounds.clear(),
                (6, _) if task.status == 5 => self.ended = Some(self.position),
                (5, _) => {
                    self.is_landing |= time(task.clock.at).is_some();
                    self.position = time(task.clock.at).unwrap_or(self.position);
                    self.rate = task.clock.rate;
                }
                _ => {}
            }
        }
    }

    fn fetch(&mut self, fetch: &Download) {
        let first = usize::try_from(fetch.first).unwrap_or(0);
        let last = usize::try_from(fetch.last).unwrap_or(usize::MAX);
        let last = last.min(self.film.len() - 1);
        let bytes = self.film[first..=last].to_vec();
        let range = format!("bytes {first}-{last}/{}", self.film.len());
        let response = Response {
            status: 206,
            length: Some(bytes.len() as u64),
            range: Some(&range),
            address: "file:///film.mp4",
            ..Response::default()
        };
        let id = fetch.id;
        self.send(Event::Responded { id, response });
        self.send(Event::Received { id, bytes: &bytes });
        self.send(Event::Finished(id));
    }

    fn feed(&mut self) {
        while self.times.len() < self.room
            && let Some(sample) = self.core.sample(Lane::Picture).map(Made)
        {
            if sample.is_shown() {
                self.times.push(sample.span().0);
                self.lights.push(sample.light());
            } else {
                self.hidden += 1;
            }
        }
        if self.is_landing && !self.times.is_empty() {
            self.is_landing = false;
            self.send(Event::Landed);
        }
    }

    fn moment(&self) -> Moment {
        Moment {
            now: self.now.as_nanos() as u64,
            position: self.position.units(),
        }
    }

    /// Let the clock run.
    fn run(&mut self, milliseconds: u64) {
        for _ in 0..milliseconds {
            self.now += Duration::from_millis(1);
            self.position += Time::from_seconds(self.rate / 1_000.).unwrap();
            if self.core.deadline().is_some_and(|at| at <= self.now) {
                self.send(Event::Tick);
                self.carry_out();
            }
        }
    }

    /// Whether the viewer got to the next picture without a seek.
    fn step(&mut self) -> bool {
        let moment = Moment {
            now: self.now.as_nanos() as u64,
            position: self.position.units(),
        };
        self.core.go(moment, true).is_some_and(|step| step.ready) && !self.carry_out()
    }

    /// How long the outputs have pictures after the clock.
    fn ahead(&self) -> f64 {
        self.times.iter().copied().fold(0., f64::max) - self.position.as_seconds()
    }

    /// The last picture that is due.
    fn shown(&self) -> f64 {
        let due = self.times.iter().copied();
        let due = due.filter(|time| *time <= self.position.as_seconds() + 0.001);
        due.reduce(f64::max).unwrap()
    }

    /// How many pictures the outputs have for later.
    fn waiting(&self) -> usize {
        let later = self.times.iter();
        later
            .filter(|time| **time > self.position.as_seconds() + 0.001)
            .count()
    }

    /// Let time pass until the screen is full.
    fn fill(&mut self) {
        self.wait(|host| host.times.len() == 9);
    }

    /// Let time pass until something is so. The decoder needs real time.
    fn wait(&mut self, is_so: impl Fn(&Self) -> bool) {
        for _ in 0..2000 {
            self.carry_out();
            if is_so(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
            self.now += Duration::from_millis(1);
            if self.core.deadline().is_some_and(|at| at <= self.now) {
                self.send(Event::Tick);
            }
        }
        panic!("only {} pictures", self.times.len());
    }
}

#[test]
fn a_viewer_who_pauses_sees_pictures_again_after_trouble() {
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let mut host = Host::new();
    host.fill();
    let times = host.times.clone();
    assert!(times.is_sorted_by(|a, b| a < b));
    host.now += Duration::from_secs(5);
    host.send(Event::Tick);
    host.carry_out();
    // The film is here, and nothing happens in a pause.
    assert!(host.core.deadline().is_none_or(|at| at > host.now));
    host.core.fail(Trouble::Lost);
    // The host asks for orders before it looks at the clock.
    assert!(!host.carry_out());
    assert!(host.core.deadline().unwrap() <= host.now);
    host.send(Event::Tick);
    assert!(host.carry_out());
    host.fill();
    assert_eq!(host.times, times);
}

#[test]
fn a_seek_shows_the_pictures_of_the_other_place() {
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let mut host = Host::new();
    host.fill();
    // The key picture is half a second before that.
    host.send(Event::Seek(Time::from_millis(3000)));
    assert!(host.carry_out());
    host.fill();
    assert!((host.times[0] - 3.).abs() < 0.05, "{:?}", host.times);
}

#[test]
fn a_source_can_begin_anywhere_on_the_clock() {
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let mut host = Host::new();
    host.fill();
    let times = host.times.clone();

    let mut host = Host::new();
    host.core.offset = Time::from_millis(60_000);
    host.position = host.core.offset;
    host.fill();
    let moved = times.iter().map(|time| time + 60.);
    let pairs = host.times.iter().zip(moved);
    assert!(pairs.clone().all(|(a, b)| (a - b).abs() < 0.001));
    // Its own timeline begins at zero all the same.
    host.send(Event::Seek(Time::from_millis(3000)));
    assert!(host.carry_out());
    assert_eq!(host.position, Time::from_millis(63_000));
    host.fill();
    assert!((host.times[0] - 63.).abs() < 0.05, "{:?}", host.times);
}

#[test]
fn a_clock_that_stands_still_gets_only_the_picture_that_it_shows() {
    let mut host = Host::with(CLIP.to_vec());
    host.send(Event::Tick);
    host.carry_out();
    assert_eq!(host.times, [0.]);
    for to in [3_000, 1_000, 1_500, 3_900, 0] {
        host.send(Event::Seek(Time::from_millis(to)));
        host.carry_out();
        host.run(200);
        assert_eq!(host.times, [host.shown()], "{to}");
        assert!((host.shown() - to as f64 / 1_000.).abs() < 1. / 24., "{to}");
    }
}

#[test]
fn every_place_has_a_picture() {
    for (film, frames) in [(CLIP, 24.), (SIGNS, 25.)] {
        let mut host = Host::with(film.to_vec());
        host.send(Event::Tick);
        host.carry_out();
        for at in (0..90).map(|count| f64::from(count * 37 % 90)) {
            let begin = at / frames;
            // Many players only know whole milliseconds.
            for to in [begin, (begin * 1_000.).floor() / 1_000.] {
                let to = Time::from_seconds(to).unwrap();
                host.send(Event::Seek(to));
                host.carry_out();
                host.run(200);
                // This one does not have the media yet.
                let mut other = Host::open(film.to_vec(), Some(to));
                other.send(Event::Tick);
                other.carry_out();
                for host in [&host, &other] {
                    let has = |at: f64| host.times.iter().any(|time| (time - at).abs() < 0.001);
                    let is_before = to.as_seconds() < begin && has(begin - 1. / frames);
                    assert!(has(begin) || is_before, "{to:?}: {:?}", host.times);
                    assert!(host.waiting() <= 4, "{to:?}: {:?}", host.times);
                }
            }
        }
    }
}

#[test]
fn a_seek_waits_until_the_one_before_it_has_its_picture() {
    let mut host = Host::with(CLIP.to_vec());
    host.send(Event::Tick);
    host.carry_out();
    // The system still decodes.
    host.room = 0;
    host.send(Event::Seek(Time::from_millis(1_000)));
    host.carry_out();
    host.send(Event::Seek(Time::from_millis(2_000)));
    host.carry_out();
    host.run(400);
    assert_eq!(host.position, Time::from_millis(1_000));
    host.send(Event::Landed);
    host.carry_out();
    assert_eq!(host.position, Time::from_millis(2_000));
}

#[test]
fn the_border_of_two_sources_gets_more_pictures() {
    let mut host = Host::with(SIGNS.to_vec());
    host.core.leads = true;
    host.send(Event::Play);
    host.carry_out();
    host.run(500);
    assert!((0.85..1.2).contains(&host.ahead()), "{}", host.ahead());
    // The one that comes next has them before its clock runs.
    let mut next = Host::with(SIGNS.to_vec());
    next.core.follows = true;
    next.send(Event::Tick);
    next.carry_out();
    assert_eq!(next.rate, 0.);
    assert!((0.95..1.2).contains(&next.ahead()), "{}", next.ahead());
}

#[test]
fn a_source_is_through_once_nothing_of_it_waits() {
    let mut host = Host::with(CLIP.to_vec());
    host.send(Event::Tick);
    host.carry_out();
    host.send(Event::Seek(Time::from_millis(3_900)));
    host.carry_out();
    assert!(!host.core.is_through(Lane::Picture));
    let last = std::iter::from_fn(|| host.core.next(Lane::Picture)).last();
    assert!(host.core.is_through(Lane::Picture));
    // A step wants to see it, or the pictures in front of it are not turned yet.
    host.core.step.extend(last);
    assert!(!host.core.is_through(Lane::Picture));
    host.core.after = host.core.step.pop_front();
    assert!(!host.core.is_through(Lane::Picture));
}

#[test]
fn a_decoder_gets_what_it_needs_for_a_picture() {
    let mut host = Host::with(SIGNS.to_vec());
    host.send(Event::Tick);
    host.carry_out();
    for at in 50..90 {
        // The middle of a picture.
        let to = Time::from_millis(at * 40 + 20);
        host.send(Event::Seek(to));
        host.carry_out();
        host.run(200);
        assert!((host.shown() - at as f64 / 25.).abs() < 0.001, "{at}");
        // Those that are shown later, but decoded before this one.
        assert!(host.waiting() <= 3, "{at}: {:?}", host.times);
    }
}

#[test]
fn a_seek_leaves_out_pictures_that_nobody_needs() {
    let mut host = Host::with(SIGNS.to_vec());
    host.send(Event::Tick);
    host.carry_out();
    // The key picture is 48 pictures before this one.
    host.send(Event::Seek(Time::from_millis(3_900)));
    host.carry_out();
    assert!((host.shown() - 3.88).abs() < 0.001);
    assert!((15..35).contains(&host.hidden), "{}", host.hidden);
}

#[test]
fn a_clock_that_runs_gets_a_moment_more() {
    for (film, rate) in [(CLIP, 1.), (SIGNS, 1.), (SIGNS, 2.), (SIGNS, 4.)] {
        let mut host = Host::with(film.to_vec());
        host.send(Event::Rate(rate));
        host.send(Event::Play);
        host.carry_out();
        assert_eq!(host.rate, rate);
        let frames = if film == CLIP { 24. } else { 25. };
        // Eight pictures, or a quarter of a second of the time of the viewer.
        let most = 8_f64.max(rate * frames / 4.);
        for _ in 0..30 {
            host.run(50);
            let waiting = host.waiting() as f64;
            // A refill can come after half of that.
            assert!(
                waiting >= most - rate * frames / 8. - 1.,
                "{waiting} at {rate}"
            );
            assert!(waiting <= most + 4., "{waiting} at {rate}");
        }
        // Whoever pauses sees nothing of what comes, and goes on with it.
        host.send(Event::Pause);
        host.carry_out();
        let count = host.times.len();
        host.run(1_000);
        assert_eq!(host.times.len(), count);
        host.send(Event::Play);
        host.carry_out();
        host.run(200);
        assert!(host.waiting() as f64 >= most - rate * frames / 8. - 1.);
    }
}

#[test]
fn a_seek_while_the_film_plays_leads_to_pictures_that_go_on() {
    let mut host = Host::with(SIGNS.to_vec());
    host.send(Event::Play);
    host.carry_out();
    host.run(500);
    // Far ahead of what the outputs have, and back.
    for to in [8., 1.] {
        host.send(Event::Seek(Time::from_seconds(to).unwrap()));
        host.carry_out();
        assert!((host.shown() - to).abs() < 0.041);
        assert!((8..14).contains(&host.waiting()), "{:?}", host.times);
        host.run(500);
        assert!((host.shown() - to - 0.5).abs() < 0.041);
    }
}

#[test]
fn a_step_forward_needs_no_seek() {
    for film in [CLIP, SIGNS] {
        let mut host = Host::with(film.to_vec());
        host.send(Event::Tick);
        host.carry_out();
        host.send(Event::Seek(Time::from_millis(1_000)));
        host.carry_out();
        let length = if film == CLIP { 1. / 24. } else { 1. / 25. };
        for count in 1..=30_u32 {
            assert!(host.step(), "{count}");
            let expected = 1. + f64::from(count) * length;
            assert!((host.shown() - expected).abs() < 0.002, "{count}");
            assert!(host.waiting() <= 3, "{:?}", host.times);
            // Some of them come faster than the clock moves.
            host.run(u64::from(count % 3) * 20);
        }
    }
}

#[test]
fn a_player_takes_its_share_of_the_memory() {
    let held = |host: &Host| host.core.preferences.memory.unwrap();
    let mut host = Host::with(CLIP.to_vec());
    host.send(Event::Tick);
    let little = held(&host);
    // Nobody wanted to see it before.
    host.core.play(host.moment(), true);
    let all = held(&host);
    assert!(all.ahead() > little.ahead());
    // Another one starts, and is gone again.
    let mut other = Host::with(CLIP.to_vec());
    other.core.play(other.moment(), true);
    host.send(Event::Tick);
    assert_eq!(held(&host).ahead(), all.ahead() / 2);
    drop(other);
    host.send(Event::Tick);
    assert_eq!(held(&host), all);
    // What the application wants does not change that.
    host.core.prefer(host.moment(), Preferences::default());
    assert_eq!(held(&host), all);
    // The system needs it for something else.
    host.core.save(host.moment(), true);
    assert_eq!(held(&host), little);
    host.send(Event::Pause);
    assert_eq!(held(&host), little);
    host.core.save(host.moment(), false);
    assert_eq!(held(&host), all);
}

#[test]
fn a_flac_configuration_the_device_refuses_needs_another_reader() {
    use crate::sample::tests::decoder::{as_track, first};
    let packets = first(CLIP.to_vec(), xvp_core::file::Kind::Audio);
    let mut core = Host::with(CLIP.to_vec()).core;
    core.waiting = as_track(&packets[..1], |track| {
        track.codec = "flac";
        track.config = vec![0; 34];
    })
    .pop();
    assert!(core.sample(Lane::Sound).is_none());
    assert!(matches!(core.failure, Some(Some(News::Declined(_)))));
    assert_eq!(core.deadline(), Some(core.now));
    core.order();
    assert_eq!(core.deadline(), None);
}

#[test]
fn sound_can_come_later_or_earlier() {
    let hear = |delay: i64, rate: f64| {
        let mut host = Host::with(CLIP.to_vec());
        host.core.set_speed(host.moment(), rate);
        host.core.set_delay(host.moment(), Time::from_millis(delay));
        host.send(Event::Play);
        host.carry_out();
        host
    };
    for rate in [0.5, 1., 2.] {
        let plain = hear(0, rate);
        for delay in [-200, 150] {
            let host = hear(delay, rate);
            assert!(plain.sounds.len() > 1);
            assert_eq!(host.sounds.len(), plain.sounds.len());
            let way = delay as f64 / 1_000. * rate;
            let pairs = host.sounds.iter().zip(&plain.sounds);
            for ((start, _), (at, _)) in pairs {
                assert!((start - at - way).abs() < 0.001, "{start} {at} at {rate}");
            }
            // The pictures stay where they are.
            assert_eq!(host.times, plain.times);
        }
    }
}

#[test]
fn another_delay_takes_back_the_sound_that_waits() {
    let mut host = Host::with(CLIP.to_vec());
    host.send(Event::Play);
    host.carry_out();
    host.run(1_000);
    let pictures = host.times.len();
    host.core.set_delay(host.moment(), Time::from_millis(100));
    host.carry_out();
    let first = host.sounds[0].0;
    assert!((0.9..1.15).contains(&first), "{first}");
    assert!(host.times.len() >= pictures, "The pictures go on.");
    // The same again changes nothing, and at another speed the way is another one.
    host.sounds.clear();
    host.core.set_delay(host.moment(), Time::from_millis(100));
    host.carry_out();
    assert!(host.sounds.is_empty());
    host.core.set_speed(host.moment(), 2.);
    host.carry_out();
    assert!(!host.sounds.is_empty());
}

/// The sound of the source before it is over that much later or earlier, too.
#[test]
fn the_sound_of_the_next_source_begins_with_its_delay() {
    let mut next = Host::with(CLIP.to_vec());
    next.core.follows = true;
    next.send(Event::Tick);
    next.carry_out();
    // As the pipeline does it, the next one stands where the other one ends.
    next.position = Time::from_millis(10_000);
    let offset = next.position - next.core.player.entrance().unwrap();
    next.core.place(offset, true);
    for (delay, speed, start) in [
        (-200, 1., 9.8),
        (0, 1., 10.),
        (150, 1., 10.15),
        (-200, 2., 9.6),
    ] {
        next.core.set_speed(next.moment(), speed);
        next.core.set_delay(next.moment(), Time::from_millis(delay));
        next.carry_out();
        let first = next.sounds[0].0;
        assert!((first - start).abs() < 0.001, "{first} at {delay}");
        // The delay can also be there before the place.
        let floor = next.core.buffers.floor;
        next.core.place(offset, true);
        assert_eq!(next.core.buffers.floor, floor);
    }
}

#[test]
fn a_film_ends_with_its_last_sound() {
    for (delay, late) in [(0, 0.), (150, 0.15), (-150, 0.)] {
        let mut host = Host::with(CLIP.to_vec());
        host.core.set_delay(host.moment(), Time::from_millis(delay));
        host.send(Event::Play);
        host.carry_out();
        host.run(5_000);
        let end = host.core.player.ends().unwrap().as_seconds();
        let ended = host.ended.expect("the end").as_seconds();
        assert!((ended - end - late).abs() < 0.02, "{ended} {end} {delay}");
    }
}

/// Each lasts from the beginning to the third second.
const DRAWN: [&[u8]; 3] = [
    include_bytes!("../../../../testdata/sup.mkv"),
    include_bytes!("../../../../testdata/dvdsub.mkv"),
    include_bytes!("../../../../testdata/dvbsub.mkv"),
];

#[test]
fn subtitles_that_are_pictures_are_drawn_on_the_film() {
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    for film in DRAWN {
        let mut host = Host::with(film.to_vec());
        host.room = 9;
        let choose = |host: &mut Host, choice, delay| {
            let delay = Time::from_millis(delay);
            host.send(Event::Subtitle { choice, delay });
        };
        host.wait(|host| !host.times.is_empty());
        assert_eq!(host.lights[0], None, "the system decodes it");

        // The viewer sees them in the pause, and nobody has to go anywhere.
        choose(&mut host, Some(0), 0);
        host.wait(|host| host.times.len() == 9 && host.lights[0].is_some());
        assert_eq!(host.times[0], 0.);
        let drawn = host.lights.clone();

        // They come later now, so the film is there without them.
        choose(&mut host, Some(0), 3_000);
        host.wait(|host| host.times.len() == 9 && host.lights != drawn);
        let changed = |one: &[u8], other: &[u8]| {
            let pairs = one.iter().zip(other);
            pairs
                .filter(|(one, other)| one.abs_diff(**other) > 40)
                .count()
        };
        for (one, other) in host.lights.iter().zip(&drawn) {
            let count = changed(one.as_ref().unwrap(), other.as_ref().unwrap());
            assert!((20..4_000).contains(&count), "{count}");
        }

        // They end at their time.
        choose(&mut host, Some(0), 0);
        host.send(Event::Seek(Time::from_millis(2_750)));
        host.wait(|host| host.times.len() == 9 && host.times[0] > 2.7);
        let with = host.lights.clone();
        choose(&mut host, Some(0), 3_000);
        host.wait(|host| host.times.len() == 9 && host.lights != with);
        let pairs = host.lights.iter().zip(&with);
        let is_drawn: Vec<_> = pairs.map(|(one, other)| one != other).collect();
        let is_due: Vec<_> = host.times.iter().map(|time| *time < 3.).collect();
        assert!(is_due.contains(&true) && is_due.contains(&false));
        // The other way round, they begin there.
        assert!(is_drawn.iter().all(|drawn| *drawn), "{is_drawn:?}");

        // Without them, the film goes to the screen as it came.
        choose(&mut host, None, 0);
        host.wait(|host| !host.times.is_empty() && host.lights[0].is_none());
    }
}

/// Matroska counts in milliseconds, so there one picture seems to last until after the next
/// one begins.
#[test]
fn a_seek_to_the_beginning_of_a_picture_shows_it() {
    let mut host = Host::with(DRAWN[0].to_vec());
    host.wait(|host| !host.times.is_empty());
    host.send(Event::Seek(Time::from_millis(2_750)));
    host.wait(|host| host.times == [2.75]);
}
