//! Subtitles in files of their own, next to those that a film or a stream brings along.
//!
//! A file is loaded once somebody wants to read it, and stays here for as long as its item.

use crate::wire::Script;
use std::time::Duration;
use xvp_core::{
    captions::{self, Cue, pictures::Sup},
    engine::Error,
    recovery::permanent,
    time::Time,
};
use xvp_native::playback::Cause;

/// The player counts its downloads from zero and never gets here.
const FIRST: u32 = 1 << 30;
/// Nobody writes so much text for a film.
const MOST: usize = 2 << 20;
/// A lost connection or a server with trouble gets so many more tries, each after twice the
/// time of the one before.
const TRIES: u32 = 4;
const PAUSE: Duration = Duration::from_secs(1);
/// More at the same time than this are no subtitles.
const CROWD: usize = 16;

/// What is known of a file.
#[derive(Debug, Default)]
enum File {
    /// Nobody has wanted it yet.
    #[default]
    New,
    /// The number of its download, the bytes that are here, and how often it did not come
    /// before.
    Loading(u32, Vec<u8>, u32),
    /// It did not come so often, and gets another try at this time.
    Waiting(u32, Duration),
    /// In the order in which they begin.
    Here(Vec<Cue>),
    /// The index and at most one unpacked screen.
    Disc(Sup),
    /// Nobody can read it.
    Useless,
}

/// The files of an item.
#[derive(Debug, Default)]
pub struct Scripts {
    all: Vec<Script>,
    files: Vec<File>,
    /// How many downloads there were. Each has a number of its own, because one that is over
    /// can still have something to say when the same file gets another try.
    downloads: u32,
    /// Which one is shown, and which one on top of that.
    wanted: [Option<usize>; 2],
    /// Show them so much later.
    delay: Time,
    /// Width and height of the film as it is shown, once somebody knows.
    film: Option<(u32, u32)>,
    shown: [Vec<Cue>; 2],
}

/// Something about a download.
#[derive(Debug)]
pub enum Load<'a> {
    /// The server has answered with this status.
    Responded(u16),
    /// The next bytes.
    Received(&'a [u8]),
    /// All of it is here.
    Finished,
    /// It ended early.
    Broke(Cause),
}

impl Scripts {
    pub fn new(all: Vec<Script>) -> Self {
        let files = all.iter().map(|_| File::New).collect();
        Self {
            all,
            files,
            ..Self::default()
        }
    }

    /// One more. Those before it keep their places.
    pub fn add(&mut self, script: Script) {
        self.all.push(script);
        self.files.push(File::New);
    }

    /// The files, in the order in which Kotlin has given them.
    pub fn all(&self) -> &[Script] {
        &self.all
    }

    /// Show these from now on, if there are any. Who chooses one that nobody could read wants
    /// another try.
    pub fn choose(&mut self, wanted: [Option<usize>; 2], delay: Time) {
        let wanted = wanted.map(|place| place.filter(|at| *at < self.all.len()));
        for at in self.wanted.into_iter().flatten() {
            if !wanted.contains(&Some(at))
                && let File::Disc(disc) = &mut self.files[at]
            {
                // Release the pixels when switching tracks.
                disc.update(-1.);
            }
        }
        for at in wanted.into_iter().flatten() {
            if self.is_useless(at) && !self.wanted.contains(&Some(at)) {
                self.files[at] = File::New;
            }
        }
        (self.wanted, self.delay) = (wanted, delay);
    }

    /// Whether nobody could read this one.
    pub fn is_useless(&self, at: usize) -> bool {
        matches!(self.files.get(at), Some(File::Useless))
    }

    /// The next download that is due, with its number.
    pub fn load(&mut self, now: Duration) -> Option<(u32, &str)> {
        let is_due = |file: &File| match file {
            File::New => Some(0),
            File::Waiting(tries, at) => (*at <= now).then_some(*tries),
            _ => None,
        };
        let wanted = self.wanted.into_iter().flatten();
        let mut due = wanted.filter_map(|at| Some((at, is_due(&self.files[at])?)));
        let (at, tries) = due.next()?;
        let id = FIRST + self.downloads;
        self.downloads += 1;
        self.files[at] = File::Loading(id, Vec::new(), tries);
        Some((id, &self.all[at].address))
    }

    /// When the next download is due, if somebody waits for one.
    pub fn deadline(&self) -> Option<Duration> {
        let wanted = self.wanted.iter().flatten();
        let due = wanted.filter_map(|at| match self.files[*at] {
            File::Waiting(_, at) => Some(at),
            _ => None,
        });
        due.min()
    }

    /// Whether a download with this number belongs to one of the files.
    pub const fn knows(id: u32) -> bool {
        id >= FIRST
    }

    /// Something happened to a download. The pictures come this often in 1 s, which some
    /// files count in. The result says which file nobody can read, and why.
    pub fn hear(
        &mut self,
        id: u32,
        load: &Load<'_>,
        rate: Option<f64>,
        end: Option<Time>,
        now: Duration,
    ) -> Result<(), (usize, Error)> {
        let is_it = |file: &File| matches!(file, File::Loading(own, ..) if *own == id);
        let Some(at) = self.files.iter().position(is_it) else {
            // It is over, and the rest of the download was on its way.
            return Ok(());
        };
        let file = &mut self.files[at];
        let File::Loading(_, bytes, tries) = file else {
            return Ok(());
        };
        let can_pass = match *load {
            Load::Responded(status) => !matches!(status, 200..300) && !permanent(Some(status)),
            Load::Broke(cause) => cause != Cause::Refused,
            _ => false,
        };
        if can_pass && *tries < TRIES {
            *file = File::Waiting(*tries + 1, now + PAUSE * (1 << *tries));
            return Ok(());
        }
        let error = match *load {
            Load::Responded(200..300) => return Ok(()),
            Load::Responded(status) => Error::Http(status),
            Load::Received(more) => {
                let size = bytes.len() + more.len();
                if size <= MOST
                    || size <= Sup::MAX_BYTES && is_disc(bytes.iter().chain(more).copied())
                {
                    bytes.extend(more);
                    return Ok(());
                }
                Error::Media("The file with subtitles is too large")
            }
            Load::Broke(Cause::Refused) => Error::Refused,
            Load::Broke(_) => Error::Network,
            Load::Finished => {
                let loaded = if is_disc(bytes.iter().copied()) {
                    Sup::parse(bytes).map(File::Disc)
                } else {
                    captions::parse_for_media(&text(bytes), rate, end.map_or(0., Time::as_seconds))
                        .map(File::Here)
                };
                if let Some(loaded) = loaded {
                    *file = loaded;
                    return Ok(());
                }
                Error::Media("The file with subtitles makes no sense")
            }
        };
        *file = File::Useless;
        Err((at, error))
    }

    /// The film is shown in this size.
    pub fn fit(&mut self, film: Option<(u32, u32)>) {
        self.film = film;
    }

    /// What to show at a time, unless that is what is there already.
    pub fn show(&mut self, position: Time) -> Option<&[Vec<Cue>; 2]> {
        let here = self.wanted.map(|place| self.at(place, position));
        if here == self.shown {
            return None;
        }
        self.shown = here;
        Some(&self.shown)
    }

    /// What there is to be seen right now.
    pub const fn shown(&self) -> &[Vec<Cue>; 2] {
        &self.shown
    }

    /// When that changes, if time goes on from here.
    pub fn next(&self, position: Time) -> Option<Time> {
        let places = self.wanted.into_iter().flatten();
        let changes = places.filter_map(|at| {
            let position = position - self.delay;
            let cues = match &self.files[at] {
                File::Disc(disc) => return Some(disc.next_after(position)? + self.delay),
                File::Here(cues) => cues,
                _ => return None,
            };
            let now = position.as_seconds();
            let moves = cues
                .iter()
                .any(|cue| cue.start <= now && now < cue.end && cue.animated());
            let tick = moves.then(|| position + Time::from_millis(33));
            let times = cues.iter().flat_map(|cue| [cue.start, cue.end]);
            let times = times.filter_map(Time::from_seconds).chain(tick);
            Some(times.filter(|time| *time > position).min()? + self.delay)
        });
        changes.min()
    }

    fn at(&mut self, place: Option<usize>, position: Time) -> Vec<Cue> {
        let position = position - self.delay;
        let cues = match place.map(|at| &mut self.files[at]) {
            Some(File::Disc(disc)) => {
                disc.fit(self.film.unwrap_or_default());
                return disc.cues_at(position);
            }
            Some(File::Here(cues)) => cues,
            _ => return Vec::new(),
        };
        let at = position.as_seconds();
        let here = cues.iter().filter(|cue| cue.start <= at && at < cue.end);
        here.take(CROWD).map(|cue| cue.sample(at)).collect()
    }
}

/// PG followed by two timestamps and a segment type. An ordinary text can start with PG too.
fn is_disc(mut bytes: impl Iterator<Item = u8>) -> bool {
    bytes.by_ref().take(2).eq(*b"PG")
        && (bytes.by_ref().take(8).any(|b| b == 0) || bytes.next() == Some(0x16))
}

/// The text of a file. Kotlin has brought everything that it knows into UTF-8, but a file
/// can still say itself how it is written.
fn text(bytes: &[u8]) -> String {
    let units = |read: fn([u8; 2]) -> u16, bytes: &[u8]| {
        let (pairs, _) = bytes.as_chunks();
        let units: Vec<_> = pairs.iter().map(|pair| read(*pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => units(u16::from_le_bytes, rest),
        [0xfe, 0xff, rest @ ..] => units(u16::from_be_bytes, rest),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Duration = Duration::from_secs(1000);
    const TWO: &str =
        "1\n00:00:01,000 --> 00:00:03,000\nOne\n\n2\n00:00:02,000 --> 00:00:04,000\nTwo\n";

    fn ms(milliseconds: i64) -> Time {
        Time::from_millis(milliseconds)
    }

    fn scripts() -> Scripts {
        let script = |address: &str| Script {
            address: address.to_owned(),
            ..Script::default()
        };
        Scripts::new(vec![script("a"), script("b")])
    }

    fn load(scripts: &mut Scripts, id: u32, bytes: &[u8]) -> Result<(), (usize, Error)> {
        for load in [Load::Responded(200), Load::Received(bytes), Load::Finished] {
            scripts.hear(id, &load, None, None, NOW)?;
        }
        Ok(())
    }

    fn texts(scripts: &mut Scripts, at: i64) -> Option<[Vec<String>; 2]> {
        let shown = scripts.show(ms(at))?;
        let texts = |cues: &Vec<Cue>| cues.iter().map(|cue| cue.text.clone()).collect();
        Some(shown.each_ref().map(texts))
    }

    // A white bar from one second to three, followed by a clear.
    const DISC: &[u8] = &[
        80, 71, 0, 1, 95, 144, 0, 0, 0, 0, 22, 0, 19, 0, 128, 0, 72, 16, 0, 1, 128, 0, 0, 1, 0, 0,
        0, 0, 0, 48, 0, 55, 80, 71, 0, 1, 95, 144, 0, 0, 0, 0, 20, 0, 7, 0, 0, 1, 235, 128, 128,
        255, 80, 71, 0, 1, 95, 144, 0, 0, 0, 0, 21, 0, 16, 0, 0, 0, 192, 0, 0, 9, 0, 32, 0, 1, 0,
        160, 1, 0, 0, 80, 71, 0, 1, 95, 144, 0, 0, 0, 0, 128, 0, 0, 80, 71, 0, 4, 30, 176, 0, 0, 0,
        0, 22, 0, 11, 0, 128, 0, 72, 16, 0, 1, 128, 0, 0, 0, 80, 71, 0, 4, 30, 176, 0, 0, 0, 0,
        128, 0, 0,
    ];

    #[test]
    fn a_moving_second_language_follows_media_time_and_delay() {
        let mut scripts = scripts();
        scripts.choose([None, Some(0)], ms(500));
        let (id, _) = scripts.load(NOW).unwrap();
        let words = br"[Script Info]
PlayResX: 200
PlayResY: 100
[V4+ Styles]
Format: Name, Fontsize
Style: Main,20
[Events]
Dialogue: 0,0:00:01.00,0:00:03.00,Main,,0,0,0,,{\move(20,50,180,50)\kf200}Hi";
        load(&mut scripts, id, words).unwrap();
        assert_eq!(scripts.next(ms(1000)), Some(ms(1500)));
        let at = |scripts: &mut Scripts, position| {
            let [first, second] = scripts.show(ms(position)).unwrap();
            assert!(first.is_empty());
            let line = &second[0];
            assert_eq!(line.text, "Hi");
            let frame = line.appearance.as_ref().unwrap().sampled().unwrap();
            (line.placement.unwrap().x, frame.karaoke[0].progress)
        };
        assert_eq!(at(&mut scripts, 2500), (0.5, 0.5));
        assert!(scripts.show(ms(2500)).is_none());
        assert!((ms(2501)..=ms(2550)).contains(&scripts.next(ms(2500)).unwrap()));
        assert_eq!(at(&mut scripts, 1500), (0.1, 0.));
        assert!(scripts.show(ms(3500)).unwrap()[1].is_empty());
        assert_eq!(scripts.next(ms(3500)), None);
    }

    #[test]
    fn a_disc_file_follows_seeks_delay_and_a_second_language() {
        let mut scripts = scripts();
        scripts.choose([Some(0), Some(1)], ms(500));
        let (first, _) = scripts.load(NOW).unwrap();
        let (second, _) = scripts.load(NOW).unwrap();
        for byte in DISC {
            scripts
                .hear(
                    first,
                    &Load::Received(std::slice::from_ref(byte)),
                    None,
                    None,
                    NOW,
                )
                .unwrap();
        }
        scripts
            .hear(first, &Load::Finished, None, None, NOW)
            .unwrap();
        load(&mut scripts, second, TWO.as_bytes()).unwrap();
        assert!(scripts.show(ms(1499)).is_none());
        assert_eq!(scripts.next(ms(1499)), Some(ms(1500)));
        for _ in 0..500 {
            let [pictures, words] = scripts.show(ms(1500)).unwrap();
            let cue = &pictures[0];
            assert_eq!((cue.start, cue.end), (1., 3.));
            assert_eq!(cue.picture.as_ref().unwrap().width, 32);
            assert_eq!(words[0].text, "One");
            assert!(scripts.show(ms(1501)).is_none());
            assert_eq!(scripts.next(ms(2500)), Some(ms(3500)));
            assert!(scripts.show(ms(3500)).unwrap()[0].is_empty());
        }
        scripts.choose([None, Some(0)], Time::ZERO);
        assert!(scripts.show(ms(1000)).unwrap()[1][0].picture.is_some());
        assert_eq!(scripts.next(ms(1000)), Some(ms(3000)));
        // Who turns it off and on again does not load it twice.
        scripts.choose([None; 2], Time::ZERO);
        assert!(scripts.show(ms(1000)).unwrap()[1].is_empty());
        scripts.choose([None, Some(0)], Time::ZERO);
        assert!(scripts.show(ms(1000)).unwrap()[1][0].picture.is_some());
        assert!(scripts.load(NOW).is_none());
    }

    #[test]
    fn a_disc_file_lies_on_a_film_without_black_bars_like_a_track_inside() {
        let mut scripts = scripts();
        scripts.choose([Some(0), None], Time::ZERO);
        let (id, _) = scripts.load(NOW).unwrap();
        load(&mut scripts, id, DISC).unwrap();
        let mut top = |film| {
            scripts.fit(film);
            let shown = scripts.show(ms(1000))?;
            Some(shown[0][0].picture.as_ref()?.place.top)
        };
        let whole = top(None).unwrap();
        // The picture can come later than the file.
        assert!(top(Some((1920, 804))).unwrap() > whole);
        assert_eq!(top(Some((1920, 804))), None);
    }

    #[test]
    fn a_label_on_a_text_can_also_begin_with_pg() {
        let mut scripts = scripts();
        scripts.choose([Some(0), None], Time::ZERO);
        let (first, _) = scripts.load(NOW).unwrap();
        let text = format!("PG rated captions\n\n{TWO}");
        load(&mut scripts, first, text.as_bytes()).unwrap();
        assert_eq!(texts(&mut scripts, 1000).unwrap()[0], ["One"]);
        scripts.choose([Some(1), None], Time::ZERO);
        let (second, _) = scripts.load(NOW).unwrap();
        scripts
            .hear(second, &Load::Received(text.as_bytes()), None, None, NOW)
            .unwrap();
        let too_much = vec![b' '; MOST];
        assert!(
            scripts
                .hear(second, &Load::Received(&too_much), None, None, NOW)
                .is_err()
        );
    }

    #[test]
    fn a_bad_or_too_large_disc_file_does_not_stop_the_other_track() {
        let mut scripts = scripts();
        scripts.choose([Some(0), Some(1)], Time::ZERO);
        let (first, _) = scripts.load(NOW).unwrap();
        let (second, _) = scripts.load(NOW).unwrap();
        assert!(load(&mut scripts, first, &DISC[..60]).is_err());
        load(&mut scripts, second, TWO.as_bytes()).unwrap();
        scripts.choose([None, Some(1)], Time::ZERO);
        scripts.choose([Some(0), Some(1)], Time::ZERO);
        let (again, _) = scripts.load(NOW).unwrap();
        let mut piece = vec![0; MOST];
        piece[..DISC.len()].copy_from_slice(DISC);
        for _ in 0..Sup::MAX_BYTES / MOST {
            scripts
                .hear(again, &Load::Received(&piece), None, None, NOW)
                .unwrap();
        }
        assert!(
            scripts
                .hear(again, &Load::Received(&[0]), None, None, NOW)
                .is_err()
        );
        assert_eq!(texts(&mut scripts, 1000).unwrap()[1], ["One"]);
        assert!(scripts.load(NOW).is_none());
    }

    #[test]
    fn a_file_is_loaded_when_somebody_wants_to_read_it() {
        let mut scripts = scripts();
        assert_eq!(scripts.load(NOW), None);
        scripts.choose([Some(1), None], Time::ZERO);
        assert_eq!(scripts.load(NOW), Some((FIRST, "b")));
        assert_eq!(scripts.load(NOW), None);
        assert_eq!(load(&mut scripts, FIRST, TWO.as_bytes()), Ok(()));
        // Somebody else, and back again: it is still here.
        scripts.choose([None, None], Time::ZERO);
        scripts.choose([Some(1), None], Time::ZERO);
        assert_eq!(scripts.load(NOW), None);
        // There is no such file.
        scripts.choose([Some(2), None], Time::ZERO);
        assert_eq!(scripts.load(NOW), None);
        assert!(!Scripts::knows(5000) && Scripts::knows(FIRST));
    }

    #[test]
    fn one_more_file_leaves_the_others_where_they_are() {
        let mut scripts = scripts();
        scripts.choose([Some(1), None], Time::ZERO);
        assert_eq!(scripts.load(NOW), Some((FIRST, "b")));
        assert_eq!(load(&mut scripts, FIRST, TWO.as_bytes()), Ok(()));
        scripts.add(Script {
            address: "c".to_owned(),
            ..Script::default()
        });
        assert_eq!(scripts.load(NOW), None);
        scripts.choose([Some(2), Some(1)], Time::ZERO);
        assert_eq!(scripts.load(NOW), Some((FIRST + 1, "c")));
        assert_eq!(texts(&mut scripts, 1500).unwrap()[1], ["One"]);
    }

    #[test]
    fn whoever_chooses_a_broken_file_again_wants_another_try() {
        let mut scripts = scripts();
        scripts.choose([Some(0), None], Time::ZERO);
        let (id, _) = scripts.load(NOW).unwrap();
        let answer = scripts.hear(id, &Load::Responded(404), None, None, NOW);
        assert_eq!(answer, Err((0, Error::Http(404))));
        assert!(scripts.is_useless(0) && !scripts.is_useless(1));
        // Another delay is no reason.
        scripts.choose([Some(0), None], ms(500));
        assert_eq!(scripts.load(NOW), None);
        scripts.choose([None, None], Time::ZERO);
        scripts.choose([Some(0), None], Time::ZERO);
        let (again, address) = scripts.load(NOW).unwrap();
        assert_eq!(address, "a");
        // The rest of the first download is still on its way, and says nothing about this one.
        assert_eq!(scripts.hear(id, &Load::Finished, None, None, NOW), Ok(()));
        assert!(!scripts.is_useless(0));
        assert_eq!(load(&mut scripts, again, TWO.as_bytes()), Ok(()));
        assert_eq!(texts(&mut scripts, 1500).unwrap()[0], ["One"]);
    }

    #[test]
    fn a_server_with_trouble_gets_time_and_then_nobody_waits_any_more() {
        let mut scripts = scripts();
        scripts.choose([Some(0), None], Time::ZERO);
        let mut now = NOW;
        for (trouble, pause) in [
            (Load::Responded(503), 1),
            (Load::Broke(Cause::Lost), 2),
            (Load::Responded(429), 4),
            (Load::Broke(Cause::Timeout), 8),
        ] {
            let (id, _) = scripts.load(now).unwrap();
            assert_eq!(scripts.hear(id, &trouble, None, None, now), Ok(()));
            // The page that says so is no text to read.
            assert_eq!(load(&mut scripts, id, TWO.as_bytes()), Ok(()));
            let due = scripts.deadline().unwrap();
            assert_eq!(due, now + Duration::from_secs(pause));
            assert_eq!(scripts.load(due - Duration::from_millis(1)), None);
            now = due;
        }
        let (id, _) = scripts.load(now).unwrap();
        let answer = scripts.hear(id, &Load::Responded(503), None, None, now);
        assert_eq!(answer, Err((0, Error::Http(503))));
        assert_eq!(scripts.load(now), None);
        assert_eq!(scripts.deadline(), None);
    }

    #[test]
    fn what_there_is_to_read_changes_with_the_time() {
        let mut scripts = scripts();
        scripts.choose([Some(0), Some(1)], Time::ZERO);
        while let Some((id, _)) = scripts.load(NOW) {
            let text = TWO.replace("One", if id == FIRST { "Eins" } else { "One" });
            assert_eq!(load(&mut scripts, id, text.as_bytes()), Ok(()));
        }
        assert_eq!(texts(&mut scripts, 0), None);
        assert_eq!(scripts.next(ms(0)), Some(ms(1000)));
        let [first, second] = texts(&mut scripts, 1000).unwrap();
        assert_eq!((first, second), (vec!["Eins".into()], vec!["One".into()]));
        assert_eq!(texts(&mut scripts, 1500), None);
        assert_eq!(scripts.next(ms(1500)), Some(ms(2000)));
        assert_eq!(texts(&mut scripts, 2500).unwrap()[0], ["Eins", "Two"]);
        assert_eq!(scripts.next(ms(3500)), Some(ms(4000)));
        assert_eq!(texts(&mut scripts, 9000).unwrap()[0], [""; 0]);
        assert_eq!(scripts.next(ms(9000)), None);
        // Later, and only the second one.
        scripts.choose([None, Some(1)], ms(500));
        assert_eq!(scripts.next(ms(0)), Some(ms(1500)));
        let shown = texts(&mut scripts, 1600).unwrap();
        assert_eq!((shown[0].len(), &*shown[1][0]), (0, "One"));
    }

    #[test]
    fn a_lost_connection_gets_more_tries() {
        let mut scripts = scripts();
        scripts.choose([Some(0), None], Time::ZERO);
        let mut now = NOW;
        for pause in [1, 2, 4, 8] {
            let (id, _) = scripts.load(now).unwrap();
            let lost = Load::Broke(Cause::Lost);
            assert_eq!(scripts.hear(id, &lost, None, None, now), Ok(()));
            assert_eq!(scripts.load(now), None);
            now += Duration::from_secs(pause);
            assert_eq!(scripts.deadline(), Some(now));
        }
        let (id, _) = scripts.load(now).unwrap();
        let lost = Load::Broke(Cause::Timeout);
        assert_eq!(
            scripts.hear(id, &lost, None, None, now),
            Err((0, Error::Network))
        );
        assert_eq!(scripts.load(now), None);
        assert_eq!(scripts.deadline(), None);
    }

    #[test]
    fn a_file_that_nobody_can_read_is_told_once() {
        let nonsense = Error::Media("The file with subtitles makes no sense");
        let mut scripts = scripts();
        scripts.choose([Some(0), Some(1)], Time::ZERO);
        let (first, _) = scripts.load(NOW).unwrap();
        let (second, _) = scripts.load(NOW).unwrap();
        let result = load(&mut scripts, first, b"no subtitles");
        assert_eq!(result, Err((0, nonsense)));
        assert_eq!(load(&mut scripts, first, b"no subtitles"), Ok(()));
        let gone = Load::Responded(404);
        let result = scripts.hear(second, &gone, None, None, NOW);
        assert_eq!(result, Err((1, Error::Http(404))));
        assert_eq!(scripts.load(NOW), None);
        assert_eq!(texts(&mut scripts, 1000), None);
        // It would be too much for the memory.
        let mut large = super::tests::scripts();
        large.choose([Some(0), None], Time::ZERO);
        let (id, _) = large.load(NOW).unwrap();
        let part = vec![b' '; MOST];
        assert_eq!(
            large.hear(id, &Load::Received(&part), None, None, NOW),
            Ok(())
        );
        assert!(
            large
                .hear(id, &Load::Received(b" "), None, None, NOW)
                .is_err()
        );
    }

    #[test]
    fn a_file_can_say_how_it_is_written() {
        let wide = |order: fn(u16) -> [u8; 2]| {
            let units = "\u{feff}Käse 🧀".encode_utf16();
            units.flat_map(order).collect::<Vec<_>>()
        };
        assert_eq!(text(&wide(u16::to_le_bytes)), "Käse 🧀");
        assert_eq!(text(&wide(u16::to_be_bytes)), "Käse 🧀");
        assert_eq!(text("Käse".as_bytes()), "Käse");
        assert_eq!(text(b"K\xe4se"), "K\u{fffd}se");
    }
}
