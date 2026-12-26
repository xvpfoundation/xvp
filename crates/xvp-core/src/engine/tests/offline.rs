//! Play what a download has stored, with a server that refuses everything.

use super::*;
use crate::download::{Download, Fetch, Offline, STATE, Task, Wishes};

/// The path of what lies on the disk under an address. Texts go to the others that the
/// server has.
pub type Disk = dyn Fn(&Resource, &mut HashMap<String, String>) -> String;

const ADDRESS: &str = "https://media.test/film/film";

/// What a server has under a path. Media is nothing but its own path, as long as it has
/// to be.
fn serve(host: &Host, path: &str) -> Vec<u8> {
    if let Some(text) = host.files.get(path) {
        return text.clone().into_bytes();
    }
    match path.split_once('/') {
        None => host.source.as_bytes().to_vec(),
        Some((_, "list")) => {
            let lock = |number| match number {
                1 if host.locked => "#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n",
                _ => "",
            };
            playlist_with("", true, SEGMENT, lock).into_bytes()
        }
        Some((quality, "file")) => {
            let mut file = format!("{:100}", format!("{quality}/setup")).into_bytes();
            file.extend(index());
            for number in 1..=LENGTH / SEGMENT {
                file.extend(format!("{:1000}", format!("{quality}/{number}")).into_bytes());
            }
            file
        }
        Some(_) => format!("{path:16}").into_bytes(),
    }
}

/// Download the film of this host, and take it away from the network.
fn store(host: &mut Host, wishes: Wishes) {
    let mut folder: HashMap<String, Vec<u8>> = HashMap::new();
    let mut download = Download::new(ADDRESS, wishes);
    let load = |fetch: &Fetch| {
        let path = fetch.from.path.split_once(ROOT).unwrap().1;
        let whole = serve(host, path);
        let (first, last) = fetch.from.range.unwrap_or((0, u64::MAX));
        let end = whole.len().min(last.saturating_add(1) as usize);
        (
            whole[first as usize..end].to_vec(),
            Some(whole.len() as u64),
        )
    };
    while let Some(task) = download.next(Duration::ZERO).unwrap() {
        match task {
            Task::Read(fetch) => {
                let (body, total) = load(&fetch);
                download.received(&fetch.name, &body, &fetch.from.path, total);
            }
            Task::Store(fetch) => {
                let (body, total) = load(&fetch);
                let bytes = body.len() as u64;
                folder.insert(fetch.name.clone(), body);
                download.stored(&fetch.name, bytes, total);
            }
            Task::Write { name, body } => drop(folder.insert(name, body)),
            Task::Delete(name) => drop(folder.remove(&name)),
            Task::Inspect(formats) => {
                let plays = formats.iter().map(|format| (host.decodes)(format));
                download.inspected(&plays.collect::<Vec<_>>());
            }
        }
    }
    let offline = Offline::read(&folder[STATE]).unwrap().unwrap();
    host.disk = Some(Box::new(move |from, texts| {
        let (first, last) = from
            .range
            .map_or((0, None), |(first, last)| (first, Some(last)));
        let found = offline.find(&from.path, first, last);
        let found = found.unwrap_or_else(|| panic!("nobody has {}", from.path));
        let parts = found.parts.iter().flat_map(|part| {
            folder[&part.name][part.first as usize..=part.last as usize]
                .iter()
                .copied()
        });
        let text = String::from_utf8(parts.collect()).unwrap();
        if !["#EXTM3U", "<?xml", "WEBVTT"]
            .iter()
            .any(|start| text.starts_with(start))
        {
            return text.trim_end().to_owned();
        }
        let path = format!("{}/list", found.parts[0].name);
        texts.insert(path.clone(), text);
        path
    }));
}

/// The film to its end, with a seek on the way.
fn watch(host: &mut Host) {
    host.open();
    host.send(Event::Play);
    host.until(|host| host.position >= ms(3_000));
    host.seek(ms(12_500));
    host.until(Host::over);
    assert_eq!(host.error, None);
    assert_eq!(host.status.last(), Some(&Status::Ended));
}

#[test]
fn a_stored_film_plays_without_a_network() {
    let named = ["1080", "360", "720"]
        .iter()
        .fold(files().to_owned(), |text, height| {
            let id = format!("id=\"v{height}\"");
            text.replace(&id, &format!("{id} height=\"{height}\""))
        });
    for (source, locked) in [
        (manifest(), false),
        (&*named, false),
        (halves(), false),
        (master(), false),
        (master(), true),
    ] {
        for (height, quality) in [(None, "v1080/"), (Some(720), "v720/"), (Some(1), "v360/")] {
            let mut host = Host::new(|_, _| Ok(20_000));
            (host.source, host.locked) = (source.to_owned().into(), locked);
            let wishes = Wishes {
                max_height: height,
                ..Wishes::default()
            };
            store(&mut host, wishes);
            watch(&mut host);
            let pictures = host.pictures();
            assert!(
                pictures.iter().all(|path| path.starts_with(quality)),
                "{pictures:?}"
            );
            // The numbers start again in the second half.
            let last = if source == halves() { 5 } else { 10 };
            assert_eq!(pictures.last(), Some(&&*format!("{quality}{last}")));
            assert!(host.played.contains(&format!("sound/{last}")));
        }
    }
}

#[test]
fn stored_subtitles_and_timeline_pictures_need_no_network_either() {
    let mut host = Host::new(|_, _| Ok(20_000));
    text::subtitle(&mut host);
    let wishes = Wishes {
        subtitles: vec!["en".to_owned()],
        ..Wishes::default()
    };
    store(&mut host, wishes);
    host.send(Event::Subtitle {
        track: Some(0),
        delay: Time::ZERO,
    });
    host.play();
    assert_eq!(host.error, None);
    assert_eq!(host.subtitles.len(), 1);
    text::check(&host);
    assert_eq!(host.cues.len(), 10);
    host.point(Some(ms(7_000)));
    host.until(|host| !host.pointers.is_empty());
    // The picture of the film itself is on the disk already.
    let (path, _) = host.pointers[0].as_ref().unwrap();
    assert_eq!(path, "v1080/4");
}
