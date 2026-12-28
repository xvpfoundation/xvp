//! Download from servers in memory, stop anywhere, and look at what is on the disk.

use super::{state::is_name, *};
use crate::{
    adaptive::{dash as mpd, hls as m3u8, smooth},
    playlist::Protocol,
    time::{Time, seconds},
};
use std::collections::{HashMap, HashSet};

/// What a server gives for a request: the bytes and the length of the whole.
type Answer = Result<(Vec<u8>, Option<u64>), Failure>;

const SITE: &str = "https://media.test/film/";

fn wait(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

/// Files by their path behind [`SITE`].
#[derive(Clone, Default)]
struct Server {
    files: HashMap<String, Vec<u8>>,
    /// Without this in its query, a request is refused.
    token: Option<String>,
    /// Paths with a failure of their own.
    trouble: HashMap<String, Failure>,
}

impl Server {
    fn new(files: &[(&str, &[u8])]) -> Self {
        let files = files
            .iter()
            .map(|(name, body)| ((*name).to_owned(), body.to_vec()));
        Self {
            files: files.collect(),
            ..Self::default()
        }
    }

    /// The clips that all platforms are tested with.
    fn shared() -> Self {
        macro_rules! files {
            ($($name:literal),*) => {
                Self::new(&[$((
                    $name,
                    include_bytes!(concat!("../../../../testdata/stream/", $name)).as_slice(),
                )),*])
            };
        }
        files!(
            "master.m3u8",
            "low.m3u8",
            "low.mp4",
            "high.m3u8",
            "high.mp4",
            "english.m3u8",
            "english.mp4",
            "german.m3u8",
            "german.mp4",
            "words.m3u8",
            "words.vtt",
            "manifest.mpd",
            "tiles.jpg"
        )
    }

    fn answer(&self, fetch: &Fetch) -> Answer {
        let from = &fetch.from;
        let name = from.path.strip_prefix(SITE).expect("another server");
        let (name, query) = name.split_once('?').unwrap_or((name, ""));
        if self.token.as_deref().is_some_and(|token| token != query) {
            return Err(Failure::Status(403));
        }
        if let Some(failure) = self.trouble.get(name) {
            return Err(*failure);
        }
        let whole = self.files.get(name).ok_or(Failure::Status(404))?;
        let total = whole.len() as u64;
        let (first, end) = from
            .range
            .map_or((0, total), |(first, last)| (first, total.min(last + 1)));
        if first > end {
            return Err(Failure::Status(416));
        }
        Ok((whole[first as usize..end as usize].to_vec(), Some(total)))
    }
}

/// The folder of a download, and how often something was loaded for it.
#[derive(Clone, Default)]
struct Disk {
    files: HashMap<String, Vec<u8>>,
    /// The names of all files and texts that arrived.
    loaded: Vec<String>,
}

impl Disk {
    /// Do one thing. False if there is nothing to do now.
    fn step(
        &mut self,
        download: &mut Download,
        server: &Server,
        now: &mut Duration,
    ) -> Result<bool, Error> {
        let Some(task) = download.next(*now)? else {
            let Some(due) = download.due() else {
                return Ok(false);
            };
            assert!(due > *now, "there was something to do");
            *now = due;
            return Ok(true);
        };
        self.carry_out(task, download, server, *now);
        Ok(true)
    }

    fn carry_out(&mut self, task: Task, download: &mut Download, server: &Server, now: Duration) {
        match task {
            Task::Read(fetch) => match server.answer(&fetch) {
                Ok((body, total)) => {
                    self.loaded.push(fetch.name.clone());
                    download.received(&fetch.name, &body, &fetch.from.path, total);
                }
                Err(failure) => download.failed(&fetch.name, failure, now),
            },
            Task::Store(fetch) => {
                assert!(!self.files.contains_key(&fetch.name), "it is here already");
                match server.answer(&fetch) {
                    Ok((body, total)) => {
                        self.loaded.push(fetch.name.clone());
                        let bytes = body.len() as u64;
                        self.write(&fetch.name, body);
                        download.stored(&fetch.name, bytes, total);
                    }
                    Err(failure) => download.failed(&fetch.name, failure, now),
                }
            }
            Task::Write { name, body } => self.write(&name, body),
            Task::Delete(name) => drop(self.files.remove(&name).expect("there is no such file")),
            Task::Inspect(formats) => {
                let plays = |format: &String| !format.contains("hvc1");
                download.inspected(&formats.iter().map(plays).collect::<Vec<_>>());
            }
        }
    }

    fn write(&mut self, name: &str, body: Vec<u8>) {
        assert!(is_name(name), "{name}");
        self.files.insert(name.to_owned(), body);
    }

    fn run(&mut self, download: &mut Download, server: &Server) -> Result<(), Error> {
        let mut now = Duration::ZERO;
        while self.step(download, server, &mut now)? {}
        assert!(download.is_complete());
        Ok(())
    }

    /// The same with several fetches at once, as every host does it. Texts are small and
    /// end first, then the oldest one. After an error nothing is on its way any more.
    fn run_many(&mut self, download: &mut Download, server: &Server) -> Result<(), Error> {
        let mut now = Duration::ZERO;
        let mut flying = VecDeque::new();
        loop {
            while flying.len() < 4
                && let Some(task) = download.next(now)?
            {
                if matches!(task, Task::Read(_) | Task::Store(_)) {
                    flying.push_back(task);
                } else {
                    self.carry_out(task, download, server, now);
                }
            }
            let text = flying.iter().position(|task| matches!(task, Task::Read(_)));
            if let Some(task) = flying.remove(text.unwrap_or(0)) {
                self.carry_out(task, download, server, now);
            } else if download.is_complete() {
                return Ok(());
            } else {
                now = download.due().expect("it waits for nothing");
            }
        }
    }

    /// How often it read the manifest.
    fn manifests(&self) -> usize {
        let is_manifest = |name: &&String| name.starts_with("manifest.");
        self.loaded.iter().filter(is_manifest).count()
    }

    /// Go on after the process has ended.
    fn again(&self, address: &str, wishes: &Wishes) -> Download {
        let mut download = match self.files.get(STATE) {
            Some(state) => Download::read(state).unwrap(),
            None => Download::new(address, wishes.clone()),
        };
        for (name, body) in &self.files {
            download.found(name, body.len() as u64);
        }
        download
    }

    fn offline(&self) -> Offline {
        Offline::read(&self.files[STATE])
            .unwrap()
            .expect("not complete")
    }

    /// What a loader answers.
    fn get(&self, offline: &Offline, address: &str, range: Option<(u64, u64)>) -> Vec<u8> {
        let (first, last) = range.map_or((0, None), |(first, last)| (first, Some(last)));
        let found = offline.find(address, first, last);
        let found = found.unwrap_or_else(|| panic!("nobody has {address}"));
        let parts = found.parts.iter().flat_map(|part| {
            let (first, last) = (part.first as usize, part.last as usize);
            self.files[&part.name][first..=last].iter().copied()
        });
        parts.collect()
    }

    /// Without the state and what leads to the media.
    fn media(&self) -> Vec<&str> {
        let is_media = |name: &&str| ![".m3u8", ".mpd", ".xvp"].iter().any(|e| name.ends_with(e));
        let mut names: Vec<_> = self
            .files
            .keys()
            .map(String::as_str)
            .filter(is_media)
            .collect();
        names.sort_unstable();
        names
    }
}

fn at(path: &str) -> String {
    format!("{SITE}{path}")
}

fn languages(all: &[&str]) -> Vec<String> {
    all.iter().map(|&tag| tag.to_owned()).collect()
}

/// Download everything at once.
fn load(server: &Server, address: &str, wishes: &Wishes) -> Result<Disk, Error> {
    let mut disk = Disk::default();
    let mut download = Download::new(address, wishes.clone());
    disk.run(&mut download, server)?;
    Ok(disk)
}

/// The playlist of a track, and the address it came from.
fn window(text: &[u8]) -> m3u8::Window {
    match m3u8::parse_with_keys(std::str::from_utf8(text).unwrap(), false).unwrap() {
        m3u8::Manifest::Media(window) => window,
        m3u8::Manifest::Master(..) => panic!("a media playlist"),
    }
}

/// Compare every segment on the disk with the one on the server.
fn compare(disk: &Disk, server: &Server, stored: &str, original: &str) {
    let offline = disk.offline();
    let copy = window(&disk.get(&offline, &at(stored), None));
    let source = window(&server.files[original]);
    assert_eq!(copy.segments.len(), source.segments.len());
    for (copy, source) in copy.segments.iter().zip(&source.segments) {
        assert_eq!((copy.start, copy.duration), (source.start, source.duration));
        let setups = copy
            .init
            .iter()
            .zip(&source.init)
            .map(|(a, b)| (&**a, &**b));
        for (copy, source) in setups.chain([(&copy.media, &source.media)]) {
            let bytes = disk.get(&offline, &at(&copy.path), copy.range);
            let whole = &server.files[&source.path];
            let (first, last) = source.range.unwrap_or((0, whole.len() as u64 - 1));
            assert_eq!(bytes, whole[first as usize..=last as usize]);
        }
    }
}

#[test]
fn a_film_is_stored_in_pieces_and_read_as_one() {
    let film: Vec<u8> = (0..PIECE + 5000).map(|at| (at % 251) as u8).collect();
    let server = Server::new(&[("film.mp4", &film)]);
    let disk = load(&server, &at("film.mp4?token=1"), &Wishes::default()).unwrap();
    assert_eq!(disk.media().len(), 2);
    let offline = disk.offline();
    assert_eq!(offline.bytes(), film.len() as u64);
    let address = at("film.mp4?token=2");
    assert_eq!(disk.get(&offline, &address, None), film);
    for (first, last) in [
        (0, 9),
        (PIECE - 3, PIECE + 2),
        (PIECE, PIECE),
        (5, PIECE + 9000),
    ] {
        let end = film.len().min(last as usize + 1);
        let expected = &film[first as usize..end];
        assert_eq!(disk.get(&offline, &address, Some((first, last))), expected);
    }
    let behind = offline.find(&address, film.len() as u64, None).unwrap();
    assert_eq!((behind.total, behind.parts.len()), (film.len() as u64, 0));
    // The pieces are nothing that a player can ask for, and other films are not here.
    assert_eq!(offline.find(&at(disk.media()[0]), 0, None), None);
    assert_eq!(offline.find(&at("other.mp4"), 0, None), None);
}

#[test]
fn an_hls_stream_is_stored_in_one_quality_with_the_wished_languages() {
    let server = Server::shared();
    let wishes = Wishes {
        max_height: Some(100),
        audio: languages(&["de", "fr"]),
        subtitles: languages(&["en-GB"]),
        ..Wishes::default()
    };
    let disk = load(&server, &at("master.m3u8"), &wishes).unwrap();
    compare(&disk, &server, "video.xvp.m3u8", "low.m3u8");
    compare(&disk, &server, "sound1.xvp.m3u8", "german.m3u8");
    compare(&disk, &server, "text1.xvp.m3u8", "words.m3u8");
    // One file of setups and one of segments for both tracks, and the subtitles.
    assert_eq!(disk.media().len(), 5, "{:?}", disk.media());

    let all = Wishes {
        audio: languages(&["en", "de"]),
        ..Wishes::default()
    };
    let disk = load(&server, &at("master.m3u8"), &all).unwrap();
    compare(&disk, &server, "video.xvp.m3u8", "high.m3u8");
    compare(&disk, &server, "sound1.xvp.m3u8", "english.m3u8");
    compare(&disk, &server, "sound2.xvp.m3u8", "german.m3u8");
    assert!(!disk.files.contains_key("text1.xvp.m3u8"));

    let usual = load(&server, &at("master.m3u8"), &Wishes::default()).unwrap();
    compare(&usual, &server, "sound1.xvp.m3u8", "english.m3u8");
    assert!(!usual.files.contains_key("sound2.xvp.m3u8"));
}

#[test]
fn the_picture_and_the_subtitles_fit_the_viewer() {
    let quality = |name: &str, range: &str, bandwidth: u32| {
        format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth},CODECS=\"avc1.4d400c,mp4a.40.2\",\
             RESOLUTION=1920x1080,VIDEO-RANGE={range},AUDIO=\"a\",SUBTITLES=\"s\"\n{name}.m3u8\n"
        )
    };
    let sound = |language: &str| {
        format!(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"{language}\",\
             LANGUAGE=\"{language}\",URI=\"{language}.m3u8\"\n"
        )
    };
    let words = |name: &str, language: &str, forced: &str| {
        format!(
            "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"{name}\",AUTOSELECT=YES,\
             LANGUAGE=\"{language}\",FORCED={forced},URI=\"{name}.m3u8\"\n"
        )
    };
    let master = [
        "#EXTM3U\n".to_owned(),
        sound("en") + &sound("de"),
        words("full", "de", "NO") + &words("signs", "de", "YES") + &words("other", "en", "YES"),
        quality("bright", "PQ", 9_000_000) + &quality("plain", "SDR", 5_000_000),
    ];
    let mut server = Server::new(&[("master.m3u8", master.concat().as_bytes())]);
    for name in ["bright", "plain", "en", "de", "full", "signs", "other"] {
        let list =
            format!("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\n{name}\n#EXT-X-ENDLIST\n");
        server
            .files
            .insert(format!("{name}.m3u8"), list.into_bytes());
        server
            .files
            .insert(name.to_owned(), name.as_bytes().to_vec());
    }
    for (bright, subtitles, expected) in [
        (false, vec![], ["de", "plain", "signs"].as_slice()),
        (true, vec!["de"], &["bright", "de", "full", "signs"]),
    ] {
        let wishes = Wishes {
            audio: languages(&["de"]),
            subtitles: languages(&subtitles),
            high_dynamic_range: bright,
            ..Wishes::default()
        };
        let disk = load(&server, &at("master.m3u8"), &wishes).unwrap();
        let bodies = disk.media().into_iter().map(|name| &*disk.files[name]);
        let mut stored: Vec<_> = bodies
            .map(|body| std::str::from_utf8(body).unwrap())
            .collect();
        stored.sort_unstable();
        assert_eq!(stored, expected);
    }
}

#[test]
fn the_height_counts_before_the_range_and_the_codec() {
    let stored = |qualities: &[(&str, u32, &str, &str)], height, high_dynamic_range| {
        let mut master = "#EXTM3U\n".to_owned();
        let mut server = Server::default();
        for (name, bandwidth, size, more) in qualities {
            master += &format!(
                "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth},RESOLUTION={size},{more}\n{name}.m3u8\n"
            );
            let list =
                format!("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\n{name}\n#EXT-X-ENDLIST\n");
            let list = (format!("{name}.m3u8"), list.into_bytes());
            let body = ((*name).to_owned(), name.as_bytes().to_vec());
            server.files.extend([list, body]);
        }
        server
            .files
            .insert("master.m3u8".to_owned(), master.into_bytes());
        let wishes = Wishes {
            max_height: Some(height),
            high_dynamic_range,
            ..Wishes::default()
        };
        let disk = load(&server, &at("master.m3u8"), &wishes).unwrap();
        String::from_utf8(disk.files[disk.media()[0]].clone()).unwrap()
    };
    let avc = "CODECS=\"avc1.4d401f\"";
    let bright = "CODECS=\"hev1.2.4.L120.B0\",VIDEO-RANGE=PQ";
    let ranges = [
        ("720", 2_000_000, "1280x720", avc),
        ("1080", 5_000_000, "1920x1080", avc),
        ("bright", 4_000_000, "1920x1080", bright),
    ];
    assert_eq!(stored(&ranges, 720, true), "720");
    assert_eq!(stored(&ranges, 1080, true), "bright");
    assert_eq!(stored(&ranges, 1080, false), "1080");
    // The largest one costs less than the one in the middle.
    let codecs = [
        ("360", 1_000_000, "640x360", avc),
        ("480", 2_000_000, "854x480", avc),
        ("720", 1_900_000, "1280x720", "CODECS=\"hev1.1.6.L93.B0\""),
    ];
    assert_eq!(stored(&codecs, 480, false), "480");
    assert_eq!(stored(&codecs, 720, false), "720");
    assert_eq!(stored(&codecs, 240, false), "360");
    assert_eq!(stored(&codecs[1..], 240, false), "480");
}

#[test]
fn sound_inside_the_video_is_stored_with_it() {
    let master = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Talk\",LANGUAGE=\"en\",URI=\"talk.m3u8\"\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Deutsch\",LANGUAGE=\"de\",URI=\"de.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\nfilm.m3u8\n";
    let mut server = Server::new(&[("master.m3u8", master.as_bytes())]);
    for name in ["film", "talk", "de"] {
        let list =
            format!("#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\n{name}\n#EXT-X-ENDLIST\n");
        let list = (format!("{name}.m3u8"), list.into_bytes());
        let body = (name.to_owned(), name.as_bytes().to_vec());
        server.files.extend([list, body]);
    }
    for (wishes, media, separate) in [
        (vec![], ["film"].as_slice(), 0),
        (vec!["en"], &["film"], 0),
        (vec!["de"], &["de", "film"], 1),
        (vec!["en", "de"], &["de", "film"], 2),
    ] {
        let wishes = Wishes {
            audio: languages(&wishes),
            ..Wishes::default()
        };
        let address = at("master.m3u8");
        let disk = load(&server, &address, &wishes).unwrap();
        let mut stored: Vec<_> = disk.media().iter().map(|&at| &disk.files[at]).collect();
        stored.sort();
        let stored: Vec<_> = stored
            .iter()
            .map(|file| str::from_utf8(file).unwrap())
            .collect();
        assert_eq!(stored, media, "{wishes:?}");
        // The copy on the disk says so too.
        let text = String::from_utf8(disk.get(&disk.offline(), &address, None)).unwrap();
        let Ok(m3u8::Manifest::Master(variants, _)) = m3u8::parse_with_keys(&text, false) else {
            panic!("{text}");
        };
        assert_eq!(variants[0].audio.len(), separate, "{text}");
    }
}

#[test]
fn a_master_can_have_the_name_of_any_playlist() {
    let shared = Server::shared();
    for name in ["video", "sound1", "text1", "preview", "master"] {
        let mut server = shared.clone();
        let master = server.files.remove("master.m3u8").unwrap();
        server.files.insert(format!("{name}.m3u8"), master);
        let wishes = Wishes {
            subtitles: languages(&["en"]),
            ..Wishes::default()
        };
        let address = at(&format!("{name}.m3u8"));
        let disk = load(&server, &address, &wishes).unwrap();
        let offline = disk.offline();
        let text = String::from_utf8(disk.get(&offline, &address, None)).unwrap();
        let Ok(m3u8::Manifest::Master(variants, _)) = m3u8::parse_with_keys(&text, false) else {
            panic!("{text}");
        };
        let [variant] = &variants[..] else {
            panic!("one quality");
        };
        let lists = [
            &variant.playlist,
            variant.audio[0].playlist.as_ref().unwrap(),
            &variant.subtitles[0].playlist,
        ];
        for list in lists {
            // The parser refuses the master here.
            window(&disk.get(&offline, &at(&list.path), None));
        }
    }
}

#[test]
fn a_stored_stream_still_says_what_it_is() {
    let mut server = Server::shared();
    let master = server.files.get_mut("master.m3u8").unwrap();
    let data = "#EXTM3U\n#EXT-X-SESSION-DATA:DATA-ID=\"com.a.title\",VALUE=\"Night\"\n\
        #EXT-X-SESSION-DATA:DATA-ID=\"com.a.cast\",URI=\"cast.json\"\n";
    let text = String::from_utf8_lossy(master).replacen("#EXTM3U\n", data, 1);
    *master = text.into_bytes();
    let address = at("master.m3u8");
    let disk = load(&server, &address, &Wishes::default()).unwrap();
    let text = String::from_utf8(disk.get(&disk.offline(), &address, None)).unwrap();
    let Ok(m3u8::Manifest::Master(_, extras)) = m3u8::parse_with_keys(&text, false) else {
        panic!("{text}");
    };
    // Nobody has stored the file.
    let [data] = &extras.data[..] else {
        panic!("{text}");
    };
    assert_eq!((&*data.id, &*data.value), ("com.a.title", "Night"));
}

#[test]
fn a_dash_stream_is_stored_in_one_quality_with_the_wished_languages() {
    let server = Server::shared();
    let wishes = Wishes {
        max_height: Some(100),
        audio: languages(&["de"]),
        subtitles: languages(&["en"]),
        ..Wishes::default()
    };
    let disk = load(&server, &at("manifest.mpd"), &wishes).unwrap();
    let offline = disk.offline();
    let text = disk.get(&offline, &at("manifest.mpd"), None);
    let film = mpd::parse_at(std::str::from_utf8(&text).unwrap(), false, |_| None).unwrap();
    let original = std::str::from_utf8(&server.files["manifest.mpd"]).unwrap();
    let original = mpd::parse_at(original, false, |_| None).unwrap();
    let [copy] = &film.periods[..] else {
        panic!("one period");
    };
    let count = [&copy.video, &copy.audio, &copy.text, &copy.images].map(Vec::len);
    assert_eq!(count, [1, 1, 1, 1]);
    let source = &original.periods[0];
    for (copy, source) in [
        (&copy.video[0], &source.video[0]),
        (&copy.audio[0], &source.audio[1]),
        (&copy.images[0], &source.images[0]),
    ] {
        assert_eq!(copy.segments.len(), source.segments.len());
        for number in 0..copy.segments.len() {
            let [copied, wanted] = [copy, source].map(|r| r.segments.get(number).unwrap());
            assert_eq!(
                (copied.start, copied.duration),
                (wanted.start, wanted.duration)
            );
            let bytes = disk.get(&offline, &at(&copied.media.path), copied.media.range);
            let name = source.bases.first().map_or(&wanted.media.path, |base| base);
            let whole = &server.files[name];
            let (first, last) = wanted.media.range.unwrap_or((0, whole.len() as u64 - 1));
            assert_eq!(bytes, whole[first as usize..=last as usize]);
        }
    }
    let words = disk.get(&offline, &at(&copy.text[0].bases[0]), None);
    assert_eq!(words, server.files["words.vtt"]);
}

/// Every download that the tests below interrupt.
fn samples() -> Vec<(Server, &'static str, Wishes)> {
    let all = Wishes {
        audio: languages(&["en", "de"]),
        subtitles: languages(&["en"]),
        ..Wishes::default()
    };
    let film = vec![7; 3 * PIECE as usize / 2];
    vec![
        (Server::new(&[("film", &film)]), "film", Wishes::default()),
        (Server::shared(), "master.m3u8", all.clone()),
        (Server::shared(), "manifest.mpd", all),
        (locked(), "list.m3u8", Wishes::default()),
    ]
}

/// A stream whose segments are locked, with a new key on the way.
fn locked() -> Server {
    let list = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:7\n\
        #EXT-X-KEY:METHOD=AES-128,URI=\"one\"\n#EXTINF:2,\n1.ts\n#EXTINF:2,\n2.ts\n\
        #EXT-X-KEY:METHOD=AES-128,URI=\"two\",IV=0x1f\n#EXTINF:2,\n3.ts\n\
        #EXT-X-KEY:METHOD=AES-128,URI=\"one\"\n#EXTINF:2,\n4.ts\n#EXT-X-ENDLIST\n";
    Server::new(&[
        ("list.m3u8", list.as_bytes()),
        ("one", &[1; 16]),
        ("two", &[2; 16]),
        ("1.ts", b"first"),
        ("2.ts", b"second"),
        ("3.ts", b"third"),
        ("4.ts", b"fourth"),
    ])
}

#[test]
fn a_download_goes_on_from_every_single_step() {
    for (server, name, wishes) in samples() {
        let whole = load(&server, &at(name), &wishes).unwrap();
        for stop in 0.. {
            let mut disk = Disk::default();
            let mut download = Download::new(&at(name), wishes.clone());
            let mut now = Duration::ZERO;
            let steps =
                (0..stop).take_while(|_| disk.step(&mut download, &server, &mut now).unwrap());
            if steps.count() < stop {
                break;
            }
            // What it was writing has no final name yet.
            disk.files.insert("half.tmp".to_owned(), vec![0; 3]);
            let mut download = disk.again(&at(name), &wishes);
            disk.run(&mut download, &server).unwrap();
            assert_eq!(disk.files, whole.files, "{name} stopped after {stop}");
            let files = disk
                .loaded
                .iter()
                .filter(|name| whole.files.contains_key(*name));
            assert_eq!(
                files.count(),
                whole.media().len(),
                "nothing is loaded twice"
            );
        }
    }
}

#[test]
fn a_download_that_ends_after_every_step_still_gets_there() {
    for (server, name, wishes) in samples() {
        let whole = load(&server, &at(name), &wishes).unwrap();
        let mut disk = Disk::default();
        for round in 0.. {
            let mut download = disk.again(&at(name), &wishes);
            let mut now = Duration::ZERO;
            // One file or text for each life, and whatever has to be written for it.
            let before = disk.loaded.len();
            let mut goes_on = true;
            while goes_on && disk.loaded.len() == before {
                goes_on = disk.step(&mut download, &server, &mut now).unwrap();
            }
            // A text counts once the state has it.
            while let Ok(Some(Task::Write { name, body })) = download.next(now) {
                disk.write(&name, body);
            }
            if download.is_complete() {
                break;
            }
            assert!(round < 200, "{name} makes no progress");
        }
        assert_eq!(disk.files, whole.files, "{name}");
    }
}

#[test]
fn a_complete_download_has_nothing_to_do_and_a_lost_file_comes_back() {
    let server = Server::shared();
    let address = at("master.m3u8");
    let whole = load(&server, &address, &Wishes::default()).unwrap();
    let mut disk = whole.clone();
    let mut download = disk.again(&address, &Wishes::default());
    assert_eq!(download.next(Duration::ZERO), Ok(None));
    assert!(download.is_complete());
    let progress = download.progress(0);
    assert_eq!(
        (progress.total, progress.fraction),
        (Some(progress.bytes), 1.)
    );

    let lost = whole.media()[0].to_owned();
    disk.files.remove(&lost);
    disk.loaded.clear();
    let mut download = disk.again(&address, &Wishes::default());
    disk.run(&mut download, &server).unwrap();
    assert_eq!(disk.files, whole.files);
    let files = disk
        .loaded
        .iter()
        .filter(|name| whole.media().contains(&name.as_str()));
    assert_eq!(files.collect::<Vec<_>>(), [&lost]);
}

/// Put a token behind every address in the manifests.
fn signed(server: &Server, token: &str) -> Server {
    let mut signed = server.clone();
    signed.token = Some(token.to_owned());
    for (name, body) in &mut signed.files {
        if name.ends_with(".m3u8") || name.ends_with(".mpd") {
            let mut text = String::from_utf8(body.clone()).unwrap();
            for end in ["m3u8", "mp4", "vtt", "jpg", "one", "two", "ts"] {
                for mark in ["\"", "\n", "<"] {
                    let from = format!("{end}{mark}");
                    text = text.replace(&from, &format!("{end}?{token}{mark}"));
                }
            }
            // That was the name of a format.
            *body = text.replace(&format!("/mp4?{token}"), "/mp4").into_bytes();
        }
    }
    signed
}

#[test]
fn a_new_token_finds_the_files_from_before() {
    for (server, name, wishes) in samples() {
        let first = signed(&server, "token=1");
        let whole = load(&first, &at(&format!("{name}?token=1")), &wishes).unwrap();
        for stop in 1..whole.loaded.len() {
            let mut disk = Disk::default();
            let mut download = Download::new(&at(&format!("{name}?token=1")), wishes.clone());
            let mut now = Duration::ZERO;
            while disk.loaded.len() < stop {
                assert!(disk.step(&mut download, &first, &mut now).unwrap());
            }
            // A day later nothing opens with the old one.
            let second = signed(&server, "token=2");
            let address = at(&format!("{name}?token=2"));
            let mut download = disk.again(&address, &wishes);
            download.renew(&address);
            disk.run(&mut download, &second).unwrap();
            assert_eq!(disk.media(), whole.media());
            let mut files = HashSet::new();
            let loaded = disk
                .loaded
                .iter()
                .filter(|name| whole.files.contains_key(*name));
            assert!(
                loaded.into_iter().all(|name| files.insert(name)),
                "loaded twice"
            );
        }
    }
}

#[test]
fn addresses_that_expire_on_the_way_are_read_again() {
    let server = Server::shared();
    let mut first = signed(&server, "token=1");
    // The manifest itself opens for everybody, as with a cookie.
    let manifest = first.files["manifest.mpd"].clone();
    let mut disk = Disk::default();
    let mut download = Download::new(&at("manifest.mpd?token=1"), Wishes::default());
    let mut now = Duration::ZERO;
    while disk.loaded.len() < 3 {
        disk.step(&mut download, &first, &mut now).unwrap();
    }
    // Several requests are on their way when the token ends.
    let mut flying = Vec::new();
    while let Some(Task::Store(fetch)) = download.next(now).unwrap() {
        flying.push(fetch);
    }
    assert!(flying.len() > 1);
    let second = String::from_utf8(manifest)
        .unwrap()
        .replace("token=1", "token=2");
    first
        .files
        .insert("manifest.mpd".to_owned(), second.into_bytes());
    for fetch in &flying[1..] {
        download.failed(&fetch.name, Failure::Status(403), now);
    }
    let Some(Task::Read(fetch)) = download.next(now).unwrap() else {
        panic!("it reads the manifest again");
    };
    let body = &first.files["manifest.mpd"];
    download.received(&fetch.name, body, &fetch.from.path, Some(body.len() as u64));
    // Those that began before are not asked for twice, whatever becomes of them.
    let mut again = Vec::new();
    while let Some(task) = download.next(now).unwrap() {
        match task {
            Task::Store(fetch) => again.push(fetch),
            Task::Write { name, body } => disk.write(&name, body),
            task => panic!("{task:?}"),
        }
    }
    assert!(again.iter().all(|fetch| fetch.name != flying[0].name));
    assert!(
        again
            .iter()
            .all(|fetch| fetch.from.path.ends_with("?token=2"))
    );
    download.failed(&flying[0].name, Failure::Status(403), now);
    let Some(Task::Store(last)) = download.next(now).unwrap() else {
        panic!("it comes again");
    };
    assert!(last.from.path.ends_with("?token=2"));
    assert_eq!(last.name, flying[0].name);
}

#[test]
fn a_refusal_that_a_fresh_manifest_does_not_help_ends_the_download() {
    let mut server = Server::shared();
    let mut disk = Disk::default();
    let mut download = Download::new(&at("master.m3u8"), Wishes::default());
    let mut now = Duration::ZERO;
    while disk.media().len() < 3 {
        disk.step(&mut download, &server, &mut now).unwrap();
    }
    let trouble = Failure::Status(403);
    for name in ["high.mp4", "english.mp4"] {
        server.trouble.insert(name.to_owned(), trouble);
    }
    let refused = Err(Error::Source(engine::Error::Http(403)));
    assert_eq!(disk.run(&mut download, &server), refused);
    assert_eq!(disk.manifests(), 2);
    // The viewer tries again, and it goes on where it was.
    server.trouble.clear();
    assert_eq!(disk.media().len(), 3);
    disk.run(&mut download, &server).unwrap();
    compare(&disk, &server, "video.xvp.m3u8", "high.m3u8");
}

/// A list of so many segments with a second each.
fn long(count: usize) -> Server {
    let segments: String = (0..count)
        .map(|at| format!("#EXTINF:1,\n{at}.ts\n"))
        .collect();
    let list = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n{segments}#EXT-X-ENDLIST\n");
    let mut server = Server::new(&[("list.m3u8", list.as_bytes())]);
    for at in 0..count {
        server.files.insert(format!("{at}.ts"), vec![1; 10]);
    }
    server
}

#[test]
fn a_segment_that_is_gone_ends_the_download_at_once() {
    let mut server = long(200);
    server.files.remove("50.ts");
    let mut disk = Disk::default();
    let mut download = Download::new(&at("list.m3u8"), Wishes::default());
    let error = disk.run_many(&mut download, &server);
    assert_eq!(error, Err(Error::Source(engine::Error::Http(404))));
    assert_eq!(disk.manifests(), 2);
    // Nobody pays for a whole film to hear that it has a hole.
    assert!(disk.media().len() < 60, "{}", disk.media().len());
}

#[test]
fn a_token_that_ends_several_requests_can_be_renewed() {
    let mut all = samples();
    all.push((long(20), "list.m3u8", Wishes::default()));
    for (server, name, wishes) in all {
        let first = signed(&server, "token=1");
        let second = signed(&server, "token=2");
        let address = at(&format!("{name}?token=1"));
        let whole = load(&first, &address, &wishes).unwrap();
        for stop in 1..whole.loaded.len() {
            let mut disk = Disk::default();
            let mut download = Download::new(&address, wishes.clone());
            let mut now = Duration::ZERO;
            while disk.loaded.len() < stop {
                assert!(disk.step(&mut download, &first, &mut now).unwrap());
            }
            // The manifest is refused as well, so only the application can help.
            let refused = Err(Error::Source(engine::Error::Http(403)));
            assert_eq!(disk.run_many(&mut download, &second), refused);
            download.renew(&at(&format!("{name}?token=2")));
            disk.run_many(&mut download, &second).unwrap();
            assert_eq!(disk.media(), whole.media(), "{name} after {stop}");
        }
    }
}

#[test]
fn a_late_answer_to_an_old_request_changes_nothing() {
    let server = signed(&Server::shared(), "token=2");
    let mut download = Download::new(&at("master.m3u8?token=1"), Wishes::default());
    let next_read = |download: &mut Download| loop {
        match download.next(Duration::ZERO).unwrap() {
            Some(Task::Read(fetch)) => break fetch,
            Some(Task::Write { .. }) => {}
            other => panic!("{other:?}"),
        }
    };
    let old = next_read(&mut download);
    download.renew(&at("master.m3u8?token=2"));
    let new = next_read(&mut download);
    assert_ne!(old.name, new.name);
    download.received(&old.name, b"<html>", &old.from.path, None);
    download.failed(&old.name, Failure::Status(403), Duration::ZERO);
    assert_eq!(download.next(Duration::ZERO), Ok(None));
    let (body, total) = server.answer(&new).unwrap();
    download.received(&new.name, &body, &new.from.path, total);
    Disk::default().run_many(&mut download, &server).unwrap();
}

#[test]
fn a_player_opens_the_first_address_whatever_came_later() {
    let mut server = long(6);
    let list = server.files["list.m3u8"].clone();
    server.files.insert("day2/list.m3u8".to_owned(), list);
    for at in 0..6 {
        server.files.insert(format!("day2/{at}.ts"), vec![1; 10]);
    }
    let first = at("list.m3u8");
    let later = at("day2/list.m3u8");
    let mut disk = Disk::default();
    let mut download = Download::new(&first, Wishes::default());
    let mut now = Duration::ZERO;
    while disk.media().len() < 3 {
        disk.step(&mut download, &server, &mut now).unwrap();
    }
    download.renew(&later);
    disk.run(&mut download, &server).unwrap();
    assert!(disk.offline().find(&first, 0, None).is_some());

    // Nothing is left to load, so another address is of no use.
    let before = disk.files.clone();
    let mut download = disk.again(&first, &Wishes::default());
    download.renew(&at("day3/list.m3u8"));
    assert_eq!(download.next(Duration::ZERO), Ok(None));
    assert!(download.is_complete());
    download.renew(&at("day4/list.m3u8"));
    assert_eq!(download.next(Duration::ZERO), Ok(None));
    assert_eq!(disk.files, before);
    // But a file can be missing, and only the new address leads to it.
    let lost = disk.media()[0].to_owned();
    disk.files.remove(&lost);
    let mut download = disk.again(&first, &Wishes::default());
    server.files.remove("list.m3u8");
    download.renew(&later);
    disk.run(&mut download, &server).unwrap();
    assert_eq!(disk.media().len(), 6);
    assert!(disk.offline().find(&first, 0, None).is_some());
}

#[test]
fn a_segment_that_was_cut_off_is_not_kept() {
    let server = long(1);
    let mut disk = Disk::default();
    let mut download = Download::new(&at("list.m3u8"), Wishes::default());
    let mut now = Duration::ZERO;
    let fetch = loop {
        match download.next(now).unwrap() {
            Some(Task::Store(fetch)) => break fetch,
            Some(task) => disk.carry_out(task, &mut download, &server, now),
            None => panic!("a segment is missing"),
        }
    };
    // Some servers send nothing at all, and say that this is fine.
    for (bytes, total) in [(4, Some(10)), (0, Some(0))] {
        download.stored(&fetch.name, bytes, total);
        let delete = Task::Delete(fetch.name.clone());
        assert_eq!(download.next(now), Ok(Some(delete)));
        assert_eq!(download.next(now), Ok(None));
        now = download.due().unwrap();
        assert_eq!(download.next(now), Ok(Some(Task::Store(fetch.clone()))));
    }
    // A server that packs its answers states less than there is in the end.
    download.stored(&fetch.name, 10, Some(7));
    while download.next(now).unwrap().is_some() {}
    assert!(download.is_complete());
}

#[test]
fn a_file_is_tried_several_times_before_it_ends_the_download() {
    let server = Server::shared();
    let mut disk = Disk::default();
    let mut download = Download::new(&at("master.m3u8"), Wishes::default());
    let mut now = Duration::ZERO;
    let fetch = loop {
        match download.next(now).unwrap() {
            Some(Task::Store(fetch)) => break fetch,
            Some(Task::Read(fetch)) => {
                let (body, total) = server.answer(&fetch).unwrap();
                download.received(&fetch.name, &body, &fetch.from.path, total);
            }
            Some(Task::Inspect(formats)) => download.inspected(&vec![true; formats.len()]),
            Some(Task::Write { name, body }) => disk.write(&name, body),
            other => panic!("{other:?}"),
        }
    };
    let mut others = Vec::new();
    while let Some(Task::Store(fetch)) = download.next(now).unwrap() {
        others.push(fetch.name);
    }
    let mut tries = 1;
    let error = loop {
        download.failed(&fetch.name, Failure::Lost, now);
        match download.next(now) {
            Ok(None) => {}
            Ok(other) => panic!("{other:?}"),
            Err(error) => break error,
        }
        now = download.due().unwrap();
        let task = download.next(now).unwrap();
        assert_eq!(task, Some(Task::Store(fetch.clone())));
        tries += 1;
    };
    assert_eq!((tries, error), (6, Error::Source(engine::Error::Network)));
    // Whoever goes on gets those again that were stopped with it.
    let first = download.next(now);
    assert_eq!(first, Ok(Some(Task::Store(fetch.clone()))));
    for name in others {
        let Ok(Some(Task::Store(fetch))) = download.next(now) else {
            panic!("{name} is missing");
        };
        assert_eq!(fetch.name, name);
    }
    // A server that is busy says when to come back.
    let busy = Failure::Busy {
        status: 503,
        wait: wait(30_000),
    };
    download.failed(&fetch.name, busy, now);
    assert_eq!(download.due(), Some(now + wait(30_000)));
    assert_eq!(download.next(now), Ok(None));
}

#[test]
fn what_a_player_can_do_without_does_not_end_a_download() {
    let wishes = Wishes {
        subtitles: languages(&["en"]),
        ..Wishes::default()
    };
    let gone = |name: &str| {
        let mut server = Server::shared();
        server.files.remove(name);
        server
    };
    let empty: &[u8] = b"#EXTM3U\n";
    let mut broken = Server::shared();
    broken.files.insert("words.m3u8".to_owned(), empty.to_vec());
    for server in [gone("words.vtt"), gone("words.m3u8"), broken] {
        let disk = load(&server, &at("master.m3u8"), &wishes).unwrap();
        compare(&disk, &server, "video.xvp.m3u8", "high.m3u8");
        let master = disk.get(&disk.offline(), &at("master.m3u8"), None);
        let master = String::from_utf8(master).unwrap();
        assert!(!master.contains("SUBTITLES"), "{master}");
        assert_eq!(
            disk.files
                .keys()
                .filter(|name| name.starts_with("text"))
                .count(),
            0
        );
    }
    let disk = load(&gone("tiles.jpg"), &at("manifest.mpd"), &wishes).unwrap();
    let manifest = disk.get(&disk.offline(), &at("manifest.mpd"), None);
    let manifest = String::from_utf8(manifest).unwrap();
    assert!(!manifest.contains("image") && manifest.contains("text/vtt"));
    let lacks = load(&gone("high.mp4"), &at("manifest.mpd"), &wishes);
    assert_eq!(lacks.err(), Some(Error::Source(engine::Error::Http(404))));
}

#[test]
fn what_cannot_be_stored_is_refused_by_its_name() {
    let list = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\na\n";
    let ended = format!("{list}#EXT-X-ENDLIST\n");
    let drm = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"i\"\n\
        #EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://a\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n\
        #EXTINF:2,\na\n#EXT-X-ENDLIST\n";
    let master = |name: &str| format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n{name}\n");
    let mpd = |kind: &str, lock: &str| {
        format!(
            "<MPD {kind} mediaPresentationDuration=\"PT4S\"><Period><AdaptationSet \
            mimeType=\"video/mp4\" codecs=\"avc1.4d401e\">{lock}<Representation id=\"v\" \
            bandwidth=\"1\"><SegmentTemplate duration=\"2\" media=\"$Number$\"/></Representation>\
            </AdaptationSet></Period></MPD>"
        )
    };
    let lock = "<ContentProtection schemeIdUri=\"urn:mpeg:dash:mp4protection:2011\"/>";
    let live = "type=\"dynamic\" minimumUpdatePeriod=\"PT2S\" availabilityStartTime=\"2024-01-01T00:00:00Z\"";
    let texts = [
        ("live.m3u8", list.to_owned(), Error::Live),
        ("master.m3u8", master("live.m3u8"), Error::Live),
        ("drm.m3u8", drm.to_owned(), Error::Protected),
        ("locked.m3u8", master("drm.m3u8"), Error::Protected),
        ("live.mpd", mpd(live, ""), Error::Live),
        ("locked.mpd", mpd("type=\"static\"", lock), Error::Protected),
        ("both.mpd", mpd(live, lock), Error::Protected),
        (
            "sign-in",
            "<!DOCTYPE html><title>Hotel</title>".to_owned(),
            plan::media("The address leads to a web page."),
        ),
        (
            "page.m3u8",
            "<HTML>Hotel</HTML>".to_owned(),
            plan::media("The address leads to a web page."),
        ),
        (
            "none.m3u8",
            String::new(),
            plan::media("The address does not lead to a stream."),
        ),
        (
            "broken.mpd",
            "<MPD>".to_owned(),
            plan::media("Malformed DASH XML."),
        ),
    ];
    let mut server = Server::default();
    for (name, text, _) in &texts {
        server
            .files
            .insert((*name).to_owned(), text.clone().into_bytes());
    }
    for (name, _, expected) in texts {
        let error = load(&server, &at(name), &Wishes::default()).err();
        assert_eq!(error, Some(expected), "{name}");
    }
    // The same address can have an end a little later.
    let mut download = Download::new(&at("live.m3u8"), Wishes::default());
    let mut disk = Disk::default();
    assert_eq!(disk.run(&mut download, &server), Err(Error::Live));
    server
        .files
        .insert("live.m3u8".to_owned(), ended.into_bytes());
    server.files.insert("a".to_owned(), vec![1]);
    disk.run(&mut download, &server).unwrap();

    let error = |error: Error| (error.code(), error.to_string().is_empty());
    assert_eq!(error(Error::Live), ("live", false));
    assert_eq!(error(Error::Full), ("space", false));
}

#[test]
fn a_film_without_a_length_is_refused() {
    let mut download = Download::new(&at("radio"), Wishes::default());
    while let Some(task) = download.next(Duration::ZERO).unwrap() {
        if let Task::Read(fetch) = task {
            download.received(&fetch.name, &[0xff; 4096], &fetch.from.path, None);
        }
        if download.record.documents.len() == 1 {
            break;
        }
    }
    let state = download.next(Duration::ZERO);
    assert!(matches!(state, Ok(Some(Task::Write { .. }))));
    // Nobody finds an answer in the state that can be another one the next time.
    let state = download.next(Duration::ZERO);
    let Ok(Some(Task::Write { body, .. })) = state else {
        panic!("it forgets what it read");
    };
    assert!(Record::read(&body).unwrap().documents.is_empty());
    assert_eq!(download.next(Duration::ZERO), Err(Error::Length));
}

#[test]
fn a_stream_in_parts_needs_a_server_that_gives_them() {
    let list = "#EXTM3U\n#EXTINF:4,\n#EXT-X-BYTERANGE:100@0\na.ts\n#EXT-X-ENDLIST\n";
    let mut server = Server::new(&[("list.m3u8", list.as_bytes())]);
    let trouble = &mut server.trouble;
    trouble.insert("a.ts".to_owned(), Failure::Status(200));
    let error = load(&server, &at("list.m3u8"), &Wishes::default()).err();
    assert_eq!(error, Some(Error::Length));
}

#[test]
fn a_stream_that_the_device_cannot_play_is_not_stored() {
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"hvc1.1\"\nlist\n";
    let server = Server::new(&[("master.m3u8", master.as_bytes())]);
    let error = load(&server, &at("master.m3u8"), &Wishes::default()).err();
    assert_eq!(error.unwrap().code(), "unsupported");
}

#[test]
fn a_film_that_changes_on_the_way_starts_again() {
    let old = Server::new(&[("film", &vec![1; 3 * PIECE as usize])]);
    let new = Server::new(&[("film", &vec![2; 3 * PIECE as usize + 1])]);
    let mut disk = Disk::default();
    let mut download = Download::new(&at("film"), Wishes::default());
    let mut now = Duration::ZERO;
    while disk.media().len() < 2 {
        disk.step(&mut download, &old, &mut now).unwrap();
    }
    disk.run(&mut download, &new).unwrap();
    let film = disk.get(&disk.offline(), &at("film"), None);
    assert_eq!(film, new.files["film"]);
    assert_eq!(disk.media().len(), 4);
}

#[test]
fn a_film_that_changes_all_the_time_ends_the_download_until_it_stays() {
    let total = 2 * PIECE;
    let mut download = Download::new(&at("film"), Wishes::default());
    let mut heads = 0;
    let error = loop {
        match download.next(Duration::ZERO) {
            Ok(Some(Task::Read(fetch))) => {
                heads += 1;
                download.received(&fetch.name, &[1; 4096], &fetch.from.path, Some(total));
            }
            Ok(Some(Task::Store(fetch))) => download.stored(&fetch.name, PIECE, Some(total + 1)),
            Ok(Some(_)) => {}
            Ok(None) => panic!("it waits for nothing"),
            Err(error) => break error,
        }
    };
    assert_eq!((heads, error.code()), (2, "media"));

    // The same with a recording that goes on, where each length is a new one.
    let mut recording = Download::new(&at("film"), Wishes::default());
    let mut total = 2 * PIECE;
    let error = loop {
        match recording.next(Duration::ZERO) {
            Ok(Some(Task::Read(fetch))) => {
                recording.received(&fetch.name, &[1; 4096], &fetch.from.path, Some(total));
            }
            Ok(Some(Task::Store(fetch))) => {
                total += 1;
                assert!(total < 2 * PIECE + 10, "it never ends");
                recording.stored(&fetch.name, PIECE, Some(total));
            }
            Ok(_) => {}
            Err(error) => break error,
        }
    };
    assert_eq!(error.code(), "media");
    let total = 2 * PIECE;
    let server = Server::new(&[("film", &vec![1; total as usize + 1])]);
    Disk::default().run(&mut download, &server).unwrap();
}

#[test]
fn keys_are_stored_once_and_segments_keep_their_numbers() {
    let mut server = locked();
    let disk = load(&server, &at("list.m3u8"), &Wishes::default()).unwrap();
    let offline = disk.offline();
    // The address of the media leads to the playlist, whatever that is called here.
    let list = window(&disk.get(&offline, &at("list.m3u8"), None));
    let locks = list.segments.iter().map(|segment| {
        let lock = segment.encryption.as_ref().unwrap();
        (
            disk.get(&offline, &at(&lock.key.path), None)[0],
            lock.iv.unwrap(),
        )
    });
    assert_eq!(
        locks.collect::<Vec<_>>(),
        [(1, 7), (1, 8), (2, 0x1f), (1, 10)]
    );
    let keys = disk
        .media()
        .iter()
        .filter(|name| name.ends_with(".key"))
        .count();
    assert_eq!(keys, 2);
    // A page that asks for a password is no key.
    server.files.insert("two".to_owned(), b"<html>".to_vec());
    let error = load(&server, &at("list.m3u8"), &Wishes::default()).err();
    assert_eq!(error.unwrap().code(), "media");
}

#[test]
fn an_index_inside_a_file_is_read_first() {
    let mut index = vec![0, 0, 0, 56];
    index.extend(b"sidx");
    for word in [0, 1, 1000, 0, 0, 2, 100, 2000, 0, 50, 2000, 0_u32] {
        index.extend(word.to_be_bytes());
    }
    let mut film = vec![1; 10];
    film.extend(&index);
    film.extend([2; 100]);
    film.extend([3; 50]);
    let manifest = format!(
        "<MPD type=\"static\" mediaPresentationDuration=\"PT4S\"><Period><AdaptationSet \
        mimeType=\"video/mp4\" codecs=\"avc1.4d401e\"><Representation id=\"v\" bandwidth=\"1\">\
        <BaseURL>film.mp4</BaseURL><SegmentBase timescale=\"1000\" indexRange=\"10-{}\">\
        <Initialization range=\"0-9\"/></SegmentBase></Representation></AdaptationSet></Period></MPD>",
        9 + index.len()
    );
    let server = Server::new(&[("film.mpd", manifest.as_bytes()), ("film.mp4", &film)]);
    let disk = load(&server, &at("film.mpd"), &Wishes::default()).unwrap();
    // The setup, and both segments in one file.
    assert_eq!(disk.media().len(), 2);
    let offline = disk.offline();
    let text = disk.get(&offline, &at("film.mpd"), None);
    let film = mpd::parse_at(std::str::from_utf8(&text).unwrap(), false, |_| None).unwrap();
    let segments = &film.periods[0].video[0].segments;
    let bytes = |at_: usize| {
        let media = segments.get(at_).unwrap().media;
        disk.get(&offline, &at(&media.path), media.range)
    };
    assert_eq!((bytes(0), bytes(1)), (vec![2; 100], vec![3; 50]));
}

#[test]
fn smooth_streaming_is_stored_with_what_its_fragments_need() {
    let manifest = include_bytes!("../../tests/damaged/samples/smooth.xml");
    let read = smooth::manifest(manifest.to_vec()).unwrap();
    let film = mpd::parse_at(&read, false, |_| None).unwrap();
    let mut server = Server::new(&[("film.ism/manifest", manifest)]);
    for rendition in film
        .periods
        .iter()
        .flat_map(|p| p.video.iter().chain(&p.audio).chain(&p.text))
    {
        for number in 0..rendition.segments.len() {
            let path = rendition.segments.get(number).unwrap().media.path;
            let path = path.split('#').next().unwrap();
            let body = path.as_bytes().to_vec();
            server.files.insert(format!("film.ism/{path}"), body);
        }
    }
    let disk = load(&server, &at("film.ism/manifest"), &Wishes::default()).unwrap();
    let text = disk.get(&disk.offline(), &at("film.ism/manifest"), None);
    let film = mpd::parse_at(std::str::from_utf8(&text).unwrap(), false, |_| None).unwrap();
    let segment = film.periods[0].video[0].segments.get(0).unwrap();
    assert!(smooth::is_fragment(&segment.media.path));
    assert!(smooth::embedded(&segment.init.unwrap().path).is_some());
}

#[test]
fn progress_only_grows_and_ends_with_everything() {
    for (server, name, wishes) in samples() {
        let mut disk = Disk::default();
        let mut download = Download::new(&at(name), wishes);
        assert_eq!(download.progress(0), Progress::default());
        assert_eq!(download.fits(0, 0), Ok(()));
        let mut now = Duration::ZERO;
        let mut last = download.progress(0);
        while disk.step(&mut download, &server, &mut now).unwrap() {
            let next = download.progress(0);
            assert!(next.fraction >= last.fraction && next.fraction <= 1.);
            assert!(next.total.is_none_or(|total| total >= next.bytes));
            last = next;
        }
        assert_eq!(last.fraction, 1.);
        assert_eq!(last.total, Some(last.bytes));
        assert_eq!(last.bytes, disk.offline().bytes());
        let state = disk.files[STATE].len() as u64;
        let all: usize = disk.files.values().map(Vec::len).sum();
        assert_eq!(last.bytes, all as u64 - state);
    }
}

#[test]
fn a_disk_without_room_is_known_before_it_is_full() {
    let server = Server::new(&[("film", &vec![1; 2 * PIECE as usize])]);
    let mut disk = Disk::default();
    let mut download = Download::new(&at("film"), Wishes::default());
    let mut now = Duration::ZERO;
    while disk.media().is_empty() {
        disk.step(&mut download, &server, &mut now).unwrap();
    }
    assert_eq!(download.fits(0, PIECE - 1), Err(Error::Full));
    assert_eq!(download.fits(0, PIECE), Ok(()));
    // What is on its way takes room already.
    assert_eq!(download.fits(1000, PIECE - 1001), Err(Error::Full));
    assert_eq!(download.fits(1000, PIECE - 1000), Ok(()));
    let half = download.progress(PIECE / 2);
    assert_eq!((half.bytes, half.total), (3 * PIECE / 2, Some(2 * PIECE)));
    assert_eq!(half.fraction, 0.75);
    assert!(half.is_exact);
}

#[test]
fn a_total_without_every_length_is_a_guess() {
    let mut disk = Disk::default();
    let mut download = Download::new(&at("list.m3u8"), Wishes::default());
    let mut now = Duration::ZERO;
    while !disk.files.keys().any(|name| name.ends_with(".ts")) {
        disk.step(&mut download, &locked(), &mut now).unwrap();
        assert!(!download.progress(0).is_exact);
    }
    while disk.step(&mut download, &locked(), &mut now).unwrap() {}
    assert!(download.progress(0).is_exact);
}

#[test]
fn a_system_that_loads_on_its_own_is_not_asked_twice() {
    let server = Server::new(&[("film", &vec![1; 3 * PIECE as usize])]);
    let mut disk = Disk::default();
    let mut download = Download::new(&at("film"), Wishes::default());
    let mut flying = Vec::new();
    while let Some(task) = download.next(Duration::ZERO).unwrap() {
        match task {
            Task::Read(fetch) => {
                let (body, total) = server.answer(&fetch).unwrap();
                download.received(&fetch.name, &body, &fetch.from.path, total);
            }
            Task::Store(fetch) => flying.push(fetch),
            Task::Write { name, body } => disk.write(&name, body),
            task => panic!("{task:?}"),
        }
    }
    assert_eq!(flying.len(), 3);
    // The process ends, and the system finishes the first one meanwhile.
    disk.write(&flying[0].name, vec![1; PIECE as usize]);
    let mut download = disk.again(&at("film"), &Wishes::default());
    download.expect(&flying[1].name);
    download.expect("something-else");
    assert_eq!(
        download.next(Duration::ZERO),
        Ok(Some(Task::Store(flying[2].clone())))
    );
    assert_eq!(download.next(Duration::ZERO), Ok(None));
    let total = Some(3 * PIECE);
    download.stored(&flying[1].name, PIECE, total);
    download.stored("something-else", 5, None);
    let delete = Task::Delete("something-else".to_owned());
    assert_eq!(download.next(Duration::ZERO), Ok(Some(delete)));
    // One that is not whole does not count.
    download.stored(&flying[2].name, PIECE - 1, total);
    let delete = Task::Delete(flying[2].name.clone());
    assert_eq!(download.next(Duration::ZERO), Ok(Some(delete)));
    assert_eq!(download.next(Duration::ZERO), Ok(None), "a moment later");
    let again = download.next(download.due().unwrap());
    assert_eq!(again, Ok(Some(Task::Store(flying[2].clone()))));
    download.stored(&flying[2].name, PIECE, total);
    while download.next(Duration::ZERO).unwrap().is_some() {}
    assert!(download.is_complete());
}

#[test]
fn a_damaged_state_is_refused_and_the_files_are_still_found() {
    let server = Server::shared();
    let address = at("master.m3u8");
    let mut disk = Disk::default();
    let mut download = Download::new(&address, Wishes::default());
    let mut now = Duration::ZERO;
    while disk.media().len() < 2 {
        disk.step(&mut download, &server, &mut now).unwrap();
    }
    let state = disk.files.remove(STATE).unwrap();
    assert!(Download::read(&state).is_ok());
    for end in 0..state.len() {
        assert_eq!(Download::read(&state[..end]).err(), Some(Error::State));
    }
    for at in (0..state.len()).step_by(7) {
        let mut damaged = state.clone();
        damaged[at] ^= 1 << (at % 8);
        assert_eq!(Download::read(&damaged).err(), Some(Error::State));
    }
    let mut download = disk.again(&address, &Wishes::default());
    disk.run(&mut download, &server).unwrap();
    let whole = load(&server, &address, &Wishes::default()).unwrap();
    assert_eq!(disk.files, whole.files);
    let files = disk
        .loaded
        .iter()
        .filter(|name| whole.media().contains(&name.as_str()));
    assert_eq!(files.count(), whole.media().len());
}

#[test]
fn a_state_cannot_lead_out_of_its_folder() {
    let state = |main: &str, name: &str, bytes| {
        let finished = Finished {
            main: main.to_owned(),
            files: vec![(name.to_owned(), bytes), ("b".to_owned(), 1)],
        };
        Record {
            address: at("a"),
            finished: Some(finished),
            ..Record::default()
        }
        .write()
    };
    assert!(Offline::read(&state("", "a", 1)).unwrap().is_some());
    let long = "a".repeat(65);
    for name in [
        "../a", "/a", "a/b", "a\\b", "", ".", "..", ".a", "A", "a\0", "ä", "c:", &long,
    ] {
        assert_eq!(
            Offline::read(&state("", name, 1)).err(),
            Some(Error::State),
            "{name}"
        );
    }
    assert_eq!(
        Offline::read(&state("missing", "a", 1)).err(),
        Some(Error::State)
    );
    assert_eq!(
        Offline::read(&state("", "a", u64::MAX)).err(),
        Some(Error::State)
    );
}

#[test]
fn hostile_addresses_give_harmless_names() {
    let paths = [
        "../../../etc/passwd",
        "a/..%2f..%2fb.mp4",
        "CON.mp4",
        "x.a/b",
        "y.MP4",
        "z.\u{202e}gpj",
        "nul\\..\\x.ts",
        "same.ts",
        "same.ts",
        "same.ts?other",
    ];
    let long = format!("{}.{}", "l".repeat(900), "e".repeat(900));
    let segments: String = paths
        .iter()
        .copied()
        .chain([&*long])
        .map(|path| format!("#EXTINF:1,\n{path}\n"))
        .collect();
    let list = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n{segments}#EXT-X-ENDLIST\n");
    let mut download = Download::new(&at("list.m3u8"), Wishes::default());
    let mut names = HashSet::new();
    while let Some(task) = download.next(Duration::ZERO).unwrap() {
        match task {
            Task::Read(fetch) => {
                let total = Some(list.len() as u64);
                download.received(&fetch.name, list.as_bytes(), &fetch.from.path, total);
            }
            Task::Store(fetch) => {
                assert!(is_name(&fetch.name), "{}", fetch.name);
                assert!(names.insert(fetch.name), "every segment has its own file");
            }
            _ => {}
        }
    }
    assert_eq!(names.len(), paths.len() + 1);
}

#[test]
fn a_stream_cannot_ask_for_more_files_than_there_may_be() {
    let segments = "#EXTINF:1,\na\n".repeat(crate::adaptive::MAX_SEGMENTS);
    let list = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n{segments}#EXT-X-ENDLIST\n");
    let sounds: String = (0..5)
        .map(|n| format!("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"{n}\",LANGUAGE=\"{n}\",URI=\"list\"\n"))
        .collect();
    let master = format!("#EXTM3U\n{sounds}#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\nlist\n");
    let server = Server::new(&[
        ("master.m3u8", master.as_bytes()),
        ("list", list.as_bytes()),
    ]);
    let wishes = Wishes {
        audio: languages(&["0", "1", "2", "3", "4"]),
        ..Wishes::default()
    };
    let error = load(&server, &at("master.m3u8"), &wishes).err();
    assert_eq!(error, Some(plan::media("The stream has too many files.")));
}

#[test]
fn a_player_learns_what_it_opens_when_the_address_does_not_tell() {
    let film = vec![7; 100];
    let hls = &Server::shared().files["low.m3u8"].clone();
    let dash = &Server::shared().files["manifest.mpd"].clone();
    for (body, protocol) in [
        (&film, Protocol::File),
        (hls, Protocol::Hls),
        (dash, Protocol::Dash),
    ] {
        let mut server = Server::shared();
        server.files.insert("watch".to_owned(), body.clone());
        let disk = load(&server, &at("watch"), &Wishes::default()).unwrap();
        assert_eq!(disk.offline().protocol(), protocol);
    }
}

#[test]
fn an_address_that_did_not_change_starts_nothing_over() {
    for (server, name, wishes) in samples() {
        let whole = load(&server, &at(name), &wishes).unwrap();
        let mut disk = Disk::default();
        let mut download = Download::new(&at(name), wishes);
        let mut now = Duration::ZERO;
        while disk.step(&mut download, &server, &mut now).unwrap() {
            assert!(disk.loaded.len() <= whole.loaded.len(), "it loads again");
            download.renew(&at(name));
        }
        assert_eq!(disk.loaded, whole.loaded);
        assert_eq!(disk.files, whole.files);
    }
}

/// A film whose tracks count their segments of a second each: how many of sound and of
/// subtitles there are, each in a language of its own.
fn counted(seconds: usize, sounds: usize, texts: usize) -> (Server, Wishes) {
    let track = |mime: &str, name: &str, language: &str| {
        format!(
            "<AdaptationSet mimeType=\"{mime}\" lang=\"{language}\"><SegmentTemplate \
             duration=\"1\" initialization=\"{name}\" media=\"{name}?$Number$\"/>\
             <Representation id=\"{name}\" bandwidth=\"100\"/></AdaptationSet>"
        )
    };
    let languages: Vec<_> = (b'a'..=b'z').map(|c| format!("a{}", c as char)).collect();
    let (heard, read) = (&languages[..sounds], &languages[..texts]);
    let mut sets = track("video/mp4\" codecs=\"avc1.42c01e", "video", "");
    sets.extend(
        heard
            .iter()
            .map(|tag| track("audio/mp4\" codecs=\"mp4a.40.2", "sound", tag)),
    );
    sets.extend(
        read.iter()
            .map(|tag| track("application/mp4\" codecs=\"wvtt", "words", tag)),
    );
    let film =
        format!("<MPD mediaPresentationDuration=\"PT{seconds}S\"><Period>{sets}</Period></MPD>");
    let server = Server::new(&[
        ("film.mpd", film.as_bytes()),
        ("video", b"v"),
        ("sound", b"s"),
        ("words", b"w"),
    ]);
    let wishes = Wishes {
        audio: heard.to_vec(),
        subtitles: read.to_vec(),
        ..Wishes::default()
    };
    (server, wishes)
}

#[test]
fn a_film_can_have_more_segments_than_one_track_may_have() {
    for (seconds, sounds, texts) in [(18_000, 1, 0), (6000, 4, 2)] {
        assert!(seconds * (1 + sounds + texts) > crate::adaptive::MAX_SEGMENTS);
        let (server, wishes) = counted(seconds, sounds, texts);
        let disk = load(&server, &at("film.mpd"), &wishes).unwrap();
        let copy = std::str::from_utf8(&disk.files["manifest.mpd"]).unwrap();
        let copy = mpd::parse_at(copy, false, |_| None).unwrap();
        let period = &copy.periods[0];
        let sets = [&period.video, &period.audio, &period.text];
        assert_eq!(sets.map(Vec::len), [1, sounds, texts]);
        let mut tracks = sets.into_iter().flatten();
        assert!(tracks.all(|track| track.segments.len() == seconds));
    }
}

#[test]
fn what_a_player_could_not_open_is_refused_before_it_is_loaded() {
    let refused = |server: &Server, address: &str, wishes: &Wishes| {
        let mut disk = Disk::default();
        let mut download = Download::new(&at(address), wishes.clone());
        let error = disk.run(&mut download, server).unwrap_err();
        assert!(disk.media().is_empty(), "{error}");
        error
    };
    // One timeline for all tracks, which the copy has to repeat.
    let line = "<S d=\"1\"/><S d=\"2\"/>".repeat(15_000);
    let set = |mime: &str, language: &str| {
        format!(
            "<AdaptationSet mimeType=\"{mime}\" lang=\"{language}\">\
             <Representation id=\"a\"/></AdaptationSet>"
        )
    };
    let tags = ["a", "b", "c"];
    let sounds = tags.map(|tag| set("audio/mp4\" codecs=\"mp4a.40.2", tag));
    let film = format!(
        "<MPD mediaPresentationDuration=\"PT45000S\"><Period><SegmentTemplate \
         initialization=\"i\" media=\"$Number$\"><SegmentTimeline>{line}</SegmentTimeline>\
         </SegmentTemplate>{}{}</Period></MPD>",
        set("video/mp4\" codecs=\"avc1.42c01e", ""),
        sounds.concat()
    );
    assert!(mpd::parse_at(&film, false, |_| None).is_ok());
    let wishes = Wishes {
        audio: languages(&tags),
        ..Wishes::default()
    };
    let server = Server::new(&[("film.mpd", film.as_bytes())]);
    let error = refused(&server, "film.mpd", &wishes);
    assert_eq!(error, plan::media("DASH manifest too large."));

    // The copy gives every segment its key, and all names are longer.
    let segments = (0..32_000).map(|at| {
        let (day, setup) = (at % 28 + 1, at % 2);
        format!(
            "#EXT-X-MAP:URI=\"{setup}\",BYTERANGE=\"9@0\"\n#EXT-X-BYTERANGE:9@{at}\n\
             #EXT-X-PROGRAM-DATE-TIME:2026-01-{day:02}T00:00:00Z\n#EXTINF:1,\nfile\n"
        )
    });
    let segments: String = segments.collect();
    let list = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n\
         {segments}#EXT-X-ENDLIST\n"
    );
    assert_eq!(window(list.as_bytes()).segments.len(), 32_000);
    let server = Server::new(&[("film.m3u8", list.as_bytes())]);
    let error = refused(&server, "film.m3u8", &Wishes::default());
    assert_eq!(error, plan::media("HLS playlist too large."));
}

#[test]
fn a_show_that_lost_its_first_periods_begins_at_zero() {
    let period = |start: u32, first: u32| {
        format!(
            "<Period start=\"PT{start}S\"><EventStream schemeIdUri=\"urn:a\"><Event \
             presentationTime=\"3\" id=\"{start}\">b</Event></EventStream><AdaptationSet \
             mimeType=\"video/mp4\" codecs=\"avc1.42c01e\"><Representation id=\"v\">\
             <SegmentTemplate initialization=\"i\" media=\"$Time$\" \
             presentationTimeOffset=\"{first}\"><SegmentTimeline><S t=\"{first}\" d=\"2\" \
             r=\"4\"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period>"
        )
    };
    let film = format!(
        "<MPD type=\"dynamic\" availabilityStartTime=\"2026-01-01T00:00:00Z\" \
         mediaPresentationDuration=\"PT120S\">{}{}</MPD>",
        period(100, 20),
        period(110, 40)
    );
    let mut server = Server::new(&[("show.mpd", film.as_bytes()), ("i", b"i")]);
    let segments = [20, 40]
        .into_iter()
        .flat_map(|first| (first..first + 10).step_by(2));
    server
        .files
        .extend(segments.map(|time| (time.to_string(), time.to_string().into_bytes())));
    let disk = load(&server, &at("show.mpd"), &Wishes::default()).unwrap();
    let copy = std::str::from_utf8(&disk.files["manifest.mpd"]).unwrap();
    let copy = mpd::parse_at(copy, false, |_| None).unwrap();
    assert_eq!(copy.duration, Some(seconds(20.)));
    let mut times = Vec::new();
    for (period, media) in copy.periods.iter().zip(["20", "40"]) {
        let first = period.video[0].segments.get(0).unwrap();
        assert_eq!(disk.files[&first.media.path], media.as_bytes());
        assert_eq!(first.start, Time::ZERO);
        times.push((period.start, period.end.unwrap(), period.events[0].start));
    }
    let expected = [(0., 10., 3.), (10., 20., 13.)];
    assert_eq!(
        times,
        expected.map(|(a, b, c)| (seconds(a), seconds(b), seconds(c)))
    );
}
