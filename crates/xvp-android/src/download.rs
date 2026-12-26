//! Downloads, for Kotlin. The rules are in `xvp-core`, and Kotlin has the network and the
//! disk.
//!
//! A download is a number here, like a player.

use crate::{
    bell::lock,
    wire::download::{Answer, Origin, Question, Step},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};
use xvp_core::download::{Download, Offline, Task};

/// What a number stands for.
enum Entry {
    /// It is on its way to the disk.
    Plan(Box<Download>),
    /// All of it is there, and a player reads it.
    Copy(Offline),
}

static ENTRIES: Mutex<BTreeMap<i64, Arc<Mutex<Entry>>>> = Mutex::new(BTreeMap::new());

/// Open a download. The result is its number. None if nobody can read the state, or if it is
/// not complete and has to be.
pub fn open(origin: Origin) -> Option<i64> {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    let entry = match origin {
        Origin::New { address, wishes } => Entry::Plan(Box::new(Download::new(&address, wishes))),
        Origin::State(state) => Entry::Plan(Box::new(Download::read(&state).ok()?)),
        Origin::Complete(state) => Entry::Copy(Offline::read(&state).ok()??),
    };
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    lock(&ENTRIES).insert(number, Arc::new(Mutex::new(entry)));
    Some(number)
}

/// Forget a download.
pub fn close(number: i64) {
    lock(&ENTRIES).remove(&number);
}

/// Tell a download something, or ask it. None if nobody has this number or knows what the
/// question is about. `plays` says whether the device plays a MIME type.
pub fn ask(number: i64, question: Question, plays: impl Fn(&str) -> bool) -> Option<Answer> {
    let entry = lock(&ENTRIES).get(&number).cloned()?;
    match &mut *lock(&entry) {
        Entry::Plan(download) => tell(download, question, plays),
        Entry::Copy(copy) => match question {
            Question::Find {
                address,
                first,
                last,
            } => copy.find(&address, first, last).map(Answer::Found),
            _ => None,
        },
    }
}

fn tell(
    download: &mut Download,
    question: Question,
    plays: impl Fn(&str) -> bool,
) -> Option<Answer> {
    match question {
        Question::Found { name, bytes } => download.found(&name, bytes),
        Question::Renew(address) => download.renew(&address),
        Question::Received {
            name,
            body,
            address,
            total,
        } => download.received(&name, &body, &address, total),
        Question::Stored { name, bytes, total } => download.stored(&name, bytes, total),
        Question::Failed { name, failure, now } => download.failed(&name, failure, now),
        Question::Next(now) => {
            let step = loop {
                break match download.next(now) {
                    // Kotlin has told already what the device plays.
                    Ok(Some(Task::Inspect(formats))) => {
                        let answers: Vec<_> = formats.iter().map(|format| plays(format)).collect();
                        download.inspected(&answers);
                        continue;
                    }
                    Ok(Some(Task::Read(fetch))) => Step::Read(fetch),
                    Ok(Some(Task::Store(fetch))) => Step::Store(fetch),
                    Ok(Some(Task::Write { name, body })) => Step::Write { name, body },
                    Ok(Some(Task::Delete(name))) => Step::Delete(name),
                    Ok(None) if download.is_complete() => Step::Complete,
                    Ok(None) => Step::Wait(download.due()),
                    Err(error) => Step::Stop(error),
                };
            };
            return Some(Answer::Step(step));
        }
        Question::Progress { arriving, free } => {
            let fits = download.fits(arriving, free).is_ok();
            return Some(Answer::Progress(download.progress(arriving), fits));
        }
        Question::Find { .. } => return None,
    }
    Some(Answer::Heard)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use xvp_core::download::{STATE, Wishes};

    const LIST: &str = "https://example.com/film.m3u8?token=1";
    const MASTER: &str = "#EXTM3U\n\
        #EXT-X-STREAM-INF:BANDWIDTH=9000,CODECS=\"hvc1\",RESOLUTION=1920x1080\nhigh.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=3000,CODECS=\"avc1\",RESOLUTION=1280x720\nlow.m3u8\n";
    const FILM: u64 = 100_000;
    const MEDIA: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\n1.ts\n#EXT-X-ENDLIST\n";

    fn next(number: i64) -> Step {
        let plays = |format: &str| !format.contains("hvc1");
        match ask(number, Question::Next(Duration::ZERO), plays) {
            Some(Answer::Step(step)) => step,
            answer => panic!("{answer:?} is no step"),
        }
    }

    /// Carry out all steps, and give back the files.
    fn load(number: i64) -> BTreeMap<String, Vec<u8>> {
        let mut folder = BTreeMap::new();
        loop {
            let question = match next(number) {
                Step::Complete => return folder,
                Step::Read(fetch) => {
                    let address = fetch.from.path;
                    assert!(!address.contains("high"), "nobody here plays that");
                    Question::Received {
                        name: fetch.name,
                        body: if address == LIST { MASTER } else { MEDIA }.into(),
                        address,
                        total: None,
                    }
                }
                Step::Store(fetch) => {
                    folder.insert(fetch.name.clone(), b"pictures".to_vec());
                    Question::Stored {
                        name: fetch.name,
                        bytes: 8,
                        total: Some(8),
                    }
                }
                Step::Write { name, body } => {
                    folder.insert(name, body);
                    continue;
                }
                step => panic!("nobody expects {step:?}"),
            };
            assert_eq!(ask(number, question, |_| true), Some(Answer::Heard));
        }
    }

    fn origin() -> Origin {
        let address = LIST.to_owned();
        let wishes = Wishes::default();
        Origin::New { address, wishes }
    }

    #[test]
    fn a_stream_arrives_and_is_found_again() {
        let number = open(origin()).unwrap();
        let folder = load(number);
        close(number);
        assert_eq!(ask(number, Question::Renew(LIST.into()), |_| true), None);

        let copy = open(Origin::Complete(folder[STATE].clone())).unwrap();
        let find = |address: &str| {
            let (address, first, last) = (address.to_owned(), 0, None);
            ask(
                copy,
                Question::Find {
                    address,
                    first,
                    last,
                },
                |_| true,
            )
        };
        assert!(find("https://example.com/film.m3u8?token=2").is_some());
        assert!(find("https://example.com/other.m3u8").is_none());
        // A player only reads, so nothing else has an answer.
        assert_eq!(ask(copy, Question::Next(Duration::ZERO), |_| true), None);
        close(copy);
    }

    #[test]
    fn what_is_on_its_way_needs_no_more_room() {
        let address = "https://example.com/film.mp4".to_owned();
        let wishes = Wishes::default();
        let number = open(Origin::New { address, wishes }).unwrap();
        loop {
            let question = match next(number) {
                Step::Store(_) => break,
                Step::Write { .. } => continue,
                Step::Read(fetch) => Question::Received {
                    name: fetch.name,
                    body: vec![0; 10_000],
                    address: fetch.from.path,
                    total: Some(FILM),
                },
                step => panic!("nobody expects {step:?}"),
            };
            assert_eq!(ask(number, question, |_| true), Some(Answer::Heard));
        }
        let fits = |arriving, free| {
            let question = Question::Progress { arriving, free };
            match ask(number, question, |_| true) {
                Some(Answer::Progress(_, fits)) => fits,
                answer => panic!("{answer:?} is no progress"),
            }
        };
        assert!(fits(0, FILM));
        assert!(!fits(0, FILM - 1));
        // The disk has less room by what is there already.
        assert!(fits(1000, FILM - 1000));
        assert!(!fits(1000, FILM - 1001));
        close(number);
    }

    #[test]
    fn a_download_loads_from_the_address_that_it_got_last() {
        let number = open(origin()).unwrap();
        let hear = |address: &str| {
            let answer = ask(number, Question::Renew(address.into()), |_| true);
            assert_eq!(answer, Some(Answer::Heard));
        };
        let begins_at = |address: &str| {
            assert!(matches!(next(number), Step::Write { .. }));
            assert!(matches!(next(number), Step::Read(fetch) if fetch.from.path == address));
        };
        begins_at(LIST);
        let other = "https://example.org/film.m3u8";
        hear(other);
        begins_at(other);
        // The one that it has is no reason to begin anew.
        hear(other);
        assert_eq!(next(number), Step::Wait(None));
        hear(LIST);
        begins_at(LIST);
        close(number);
    }

    #[test]
    fn a_ranking_of_languages_brings_one_sound() {
        const SOUNDS: &str = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES,URI=\"en.m3u8\"\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Deutsch\",LANGUAGE=\"de\",URI=\"de.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=3000,CODECS=\"avc1,mp4a.40.2\",RESOLUTION=1280x720,AUDIO=\"a\"\nlow.m3u8\n";
        for (wish, sound) in [("de-AT,en", "de"), ("fr,en,de", "en"), ("fr", "en")] {
            let address = LIST.to_owned();
            let wishes = Wishes {
                audio: vec![wish.to_owned()],
                ..Wishes::default()
            };
            let number = open(Origin::New { address, wishes }).unwrap();
            let mut lists = Vec::new();
            loop {
                match next(number) {
                    Step::Write { .. } => {}
                    Step::Read(fetch) if fetch.from.path == LIST => {
                        let question = Question::Received {
                            name: fetch.name,
                            body: SOUNDS.into(),
                            address: fetch.from.path,
                            total: None,
                        };
                        assert_eq!(ask(number, question, |_| true), Some(Answer::Heard));
                    }
                    Step::Read(fetch) => lists.push(fetch.from.path),
                    Step::Wait(_) => break,
                    step => panic!("nobody expects {step:?}"),
                }
            }
            close(number);
            lists.sort_unstable();
            let expected = [sound, "low"].map(|name| format!("https://example.com/{name}.m3u8"));
            assert_eq!(lists, expected, "{wish}");
        }
    }

    #[test]
    fn only_a_good_state_opens() {
        assert_eq!(open(Origin::State(b"nonsense".to_vec())), None);
        let number = open(origin()).unwrap();
        let Step::Write { name, body: state } = next(number) else {
            panic!("the state comes first");
        };
        assert_eq!(name, STATE);
        assert_eq!(open(Origin::Complete(state.clone())), None);
        let again = open(Origin::State(state)).unwrap();
        close(again);
        close(number);
    }
}
