//! Downloads from a server that says whatever it likes, to a folder that somebody changed.

use crate::{
    change::{Random, damage},
    readers::{DASH, HLS, SMOOTH, damaged},
};
use std::{collections::HashMap, time::Duration};
use xvp_core::{
    adaptive::{Resource, dash, hls},
    download::{Download, Error, Fetch, MAX_READ, Offline, STATE, Task, Wishes},
    engine::Failure,
};

const ADDRESS: &str = "https://media.test/film/start?token=1";
/// The rest of a stream with more files is no different.
const STEPS: usize = 2_000;

/// A list with an end, so that not every other one is refused as live.
fn manifest(random: &mut Random) -> Vec<u8> {
    let samples = *random.pick(&[HLS, HLS, DASH, SMOOTH]);
    let mut text = damaged(random, samples);
    if !random.once_in(8) {
        let whole = String::from_utf8_lossy(&text).replace("dynamic", "static");
        text = whole.into_bytes();
        if text.starts_with(b"#EXTM3U") {
            text.extend(b"\n#EXT-X-ENDLIST\n");
        }
    }
    text
}

fn check_fetch(fetch: &Fetch) {
    let name = &fetch.name;
    let harmless = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.');
    assert!(name.bytes().all(harmless) && !name.starts_with('.') && name.len() <= 64);
    assert_ne!(name, STATE);
    if let Some((first, last)) = fetch.from.range {
        assert!(first <= last);
    }
}

/// How long an answer is, and how long the server says that the whole is.
fn answer(random: &mut Random, fetch: &Fetch) -> Result<(u64, Option<u64>), Failure> {
    if random.once_in(60) {
        let failures = [Failure::Lost, Failure::Refused, Failure::Damaged];
        let status = Failure::Status(*random.pick(&[403, 404, 410, 429, 500]));
        return Err(*random.pick(&[failures[0], failures[1], failures[2], status]));
    }
    let length = fetch
        .from
        .range
        .map(|(first, last)| (last - first).saturating_add(1));
    let bytes = match random.below(40) {
        // More than that fits on no disk.
        0 => random.any() >> 20,
        1 => 0,
        _ => length.unwrap_or(16),
    };
    let total = match random.below(4) {
        0 => Some(random.any()),
        1 => None,
        _ => Some(
            fetch
                .from
                .range
                .map_or(bytes, |(_, last)| last.saturating_add(1)),
        ),
    };
    Ok((bytes, total))
}

/// Everything that a player could ask for is here.
fn check_offline(state: &[u8], texts: &HashMap<String, Vec<u8>>) {
    let Some(offline) = Offline::read(state).unwrap() else {
        return;
    };
    let text = |address: &str| {
        let found = offline
            .find(address, 0, None)
            .expect("a manifest is missing");
        assert_eq!(found.parts.len(), 1);
        texts
            .get(&found.parts[0].name)
            .map(|text| String::from_utf8(text.clone()).unwrap())
    };
    let Some(main) = text(ADDRESS) else {
        return; // It is a film.
    };
    let has = |from: &Resource| {
        let (first, last) = from
            .range
            .map_or((0, None), |(first, last)| (first, Some(last)));
        let inline = from.path.to_ascii_lowercase().starts_with("data:");
        let is_here = inline || offline.find(&from.path, first, last).is_some();
        assert!(is_here, "{from:?} is missing");
    };
    if !main.starts_with("#EXTM3U") {
        let film = dash::parse_at(&main, false, |_| None).unwrap();
        let sets = film.periods.iter();
        for set in sets
            .flat_map(|p| [&p.video, &p.audio, &p.text, &p.images])
            .flatten()
        {
            for at in 0..set.segments.len() {
                let segment = set.segments.get(at).unwrap();
                has(&segment.media);
                segment.init.iter().for_each(|init| has(init));
            }
        }
        return;
    }
    let lists = match hls::parse_with_keys(&main, false).unwrap() {
        hls::Manifest::Media(window) => vec![window],
        hls::Manifest::Master(..) => {
            let names = texts
                .keys()
                .filter(|name| name.ends_with(".m3u8") && **name != "master.xvp.m3u8");
            let lists = names.map(
                |name| match hls::parse_with_keys(&text(name).unwrap(), false) {
                    Ok(hls::Manifest::Media(window)) => window,
                    _ => panic!("{name} is no list"),
                },
            );
            lists.collect()
        }
    };
    for segment in lists.iter().flat_map(|list| &list.segments) {
        has(&segment.media);
        segment.init.iter().for_each(|init| has(init));
        let locks = segment.encryption.iter();
        locks.for_each(|lock| has(&lock.key));
    }
}

/// A fetch on its way, and whether it goes into the memory.
struct Flight {
    fetch: Fetch,
    reads: bool,
}

fn take_off(flying: &mut Vec<Flight>, flight: Flight) {
    let is_new = |other: &Flight| other.fetch.name != flight.fetch.name;
    assert!(flying.iter().all(is_new), "it is on its way already");
    flying.push(flight);
}

/// A fetch ends in one way or another.
fn land(
    random: &mut Random,
    Flight { fetch, reads }: Flight,
    download: &mut Download,
    folder: &mut HashMap<String, u64>,
    now: Duration,
) {
    let (bytes, total) = match answer(random, &fetch) {
        Ok(answer) => answer,
        Err(failure) => return download.failed(&fetch.name, failure, now),
    };
    if !reads {
        folder.insert(fetch.name.clone(), bytes);
        return download.stored(&fetch.name, bytes, total);
    }
    let mut body = manifest(random);
    if let Some((first, last)) = fetch.from.range {
        body.truncate((last - first) as usize + 1);
    }
    let total = if random.once_in(8) {
        total
    } else {
        Some(body.len() as u64)
    };
    download.received(&fetch.name, &body, &fetch.from.path, total);
}

pub fn session(random: &mut Random) {
    let wishes = Wishes {
        max_height: random.once_in(2).then(|| random.any() as u32),
        audio: vec!["en".to_owned(), "de".to_owned()],
        subtitles: vec!["en".to_owned()],
        high_dynamic_range: random.once_in(2),
    };
    let mut folder: HashMap<String, u64> = HashMap::new();
    let mut texts: HashMap<String, Vec<u8>> = HashMap::new();
    let mut download = Download::new(ADDRESS, wishes.clone());
    let mut flying: Vec<Flight> = Vec::new();
    let mut now = Duration::ZERO;
    let mut errors = 0;
    let mut is_expired = false;
    for _ in 0..STEPS {
        let progress = download.progress(random.any() >> random.below(64));
        assert!((0. ..=1.).contains(&progress.fraction));
        // Several fetches are on their way, and they end in any order.
        if flying.len() == 4 || !flying.is_empty() && random.once_in(3) {
            let flight = flying.swap_remove(random.below(flying.len()));
            if is_expired {
                download.failed(&flight.fetch.name, Failure::Status(403), now);
            } else {
                land(random, flight, &mut download, &mut folder, now);
            }
            continue;
        }
        match download.next(now) {
            Ok(Some(Task::Read(fetch))) => {
                check_fetch(&fetch);
                let length = fetch.from.range.map(|(first, last)| last - first);
                assert!(length.is_none_or(|length| length < MAX_READ as u64));
                take_off(&mut flying, Flight { fetch, reads: true });
            }
            Ok(Some(Task::Store(fetch))) => {
                check_fetch(&fetch);
                let reads = false;
                take_off(&mut flying, Flight { fetch, reads });
            }
            Ok(Some(Task::Write { name, body })) => {
                folder.insert(name.clone(), body.len() as u64);
                texts.insert(name, body);
            }
            Ok(Some(Task::Delete(name))) => {
                folder.remove(&name).expect("there is no such file");
                texts.remove(&name);
            }
            Ok(Some(Task::Inspect(formats))) => {
                let answers: Vec<_> = formats.iter().map(|_| !random.once_in(6)).collect();
                download.inspected(&answers);
            }
            Ok(None) if download.is_complete() => break,
            Ok(None) if flying.is_empty() => {
                now = download.due().expect("it waits for nothing");
            }
            Ok(None) => {}
            Err(_) => {
                errors += 1;
                flying.clear();
                // The viewer tries again, with a token that opens everything.
                if std::mem::take(&mut is_expired) {
                    download.renew(ADDRESS);
                }
            }
        }
        if errors > 3 {
            break;
        }
        if random.once_in(200) {
            download.renew(ADDRESS);
        }
        is_expired |= random.once_in(200);
        if random.once_in(100) {
            // The process ends, and perhaps the disk was damaged, too.
            let state = texts.get(STATE).cloned().unwrap_or_default();
            let state = if random.once_in(2) {
                damage(random, &state, &state)
            } else {
                state
            };
            download = match Download::read(&state) {
                Ok(download) => download,
                Err(error) => {
                    assert_eq!(error, Error::State);
                    Download::new(ADDRESS, wishes.clone())
                }
            };
            folder
                .iter()
                .for_each(|(name, bytes)| download.found(name, *bytes));
            // Some systems go on with files when the process has ended.
            flying.retain(|flight| !flight.reads && random.once_in(2));
            flying
                .iter()
                .for_each(|flight| download.expect(&flight.fetch.name));
        }
    }
    if download.is_complete() {
        check_offline(&texts[STATE], &texts);
    }
}
