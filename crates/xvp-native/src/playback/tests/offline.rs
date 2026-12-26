//! What a download stored plays without a network.

use super::{
    START, assert_plain, assert_true_to,
    clip::{self, Shape},
    films::part,
    service::{Service, Sound},
    source,
    world::{Reply, World, ms},
};
use crate::playback::{
    Event, Fetch, Lane, News, Order, Player, Reason, Response, Source, Status, index,
};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    time::Duration,
};
use xvp_core::{
    adaptive::Resource,
    client_data::Note,
    download::{Download, Offline, STATE, Task, Wishes},
    engine::Preferences,
    time::Time,
};

/// The same request as one of a player.
fn asked(from: &Resource) -> Fetch {
    Fetch {
        id: 0,
        address: from.path.clone(),
        range: from.range,
        header: false,
        reason: Reason::Media,
        fresh: false,
        anonymous: false,
        patience: None,
        headers: Vec::new(),
        note: Note::default(),
    }
}

/// Download everything from a server, and give out one that has nothing but that.
fn store(
    address: &str,
    wishes: Wishes,
    server: impl Fn(&Fetch) -> Reply,
) -> impl FnMut(&Fetch, Duration) -> Reply + 'static {
    let mut folder: HashMap<String, Vec<u8>> = HashMap::new();
    let mut download = Download::new(address, wishes);
    let load = |from: &Resource| {
        let reply = server(&asked(from));
        assert!(matches!(reply.status, 200 | 206), "{from:?}");
        let length = reply.body.len() as u64;
        let total = from.range.map_or(Some(length), |_| reply.total);
        (reply.body, total)
    };
    while let Some(task) = download.next(START).unwrap() {
        match task {
            Task::Read(fetch) => {
                let (body, total) = load(&fetch.from);
                download.received(&fetch.name, &body, &fetch.from.path, total);
            }
            Task::Store(fetch) => {
                let (body, total) = load(&fetch.from);
                download.stored(&fetch.name, body.len() as u64, total);
                folder.insert(fetch.name, body);
            }
            Task::Write { name, body } => drop(folder.insert(name, body)),
            Task::Delete(name) => drop(folder.remove(&name)),
            Task::Inspect(formats) => download.inspected(&vec![true; formats.len()]),
        }
    }
    let offline = Offline::read(&folder[STATE]).unwrap().unwrap();
    move |fetch, _| {
        let (first, last) = fetch.range.unwrap_or((0, u64::MAX));
        let found = offline.find(&fetch.address, first, Some(last));
        let found = found.unwrap_or_else(|| panic!("nobody has {}", fetch.address));
        if found.parts.is_empty() {
            return Reply::status(416);
        }
        let bytes = found.parts.iter().flat_map(|part| {
            let (first, last) = (part.first as usize, part.last as usize);
            &folder[&part.name][first..=last]
        });
        Reply {
            status: if fetch.range.is_some() { 206 } else { 200 },
            total: Some(found.total),
            ..Reply::ok(bytes.copied().collect())
        }
    }
}

/// Play all of it, with a jump on the way.
fn watch(address: &str, disk: impl FnMut(&Fetch, Duration) -> Reply + 'static) -> World {
    let source = Source {
        address: address.to_owned(),
        ..source()
    };
    let mut world = World::new(source, Preferences::default(), disk);
    world.send(Event::Play);
    world.until("the end", |world| world.status() == Status::Ended);
    world.assert_smooth();
    assert_plain(&world);
    let seen = world.seen.clone();
    world.send(Event::Seek(ms(11_000)));
    world.send(Event::Play);
    world.until("playback", World::is_playing);
    world.run(3.0);
    assert!(world.position() > ms(13_000));
    world.seen = seen;
    world
}

#[test]
fn a_stored_stream_plays_to_its_end() {
    let plain = Service {
        qualities: vec![1_000, 2_000],
        ..Service::default()
    };
    let services = [
        plain.clone(),
        Service {
            sound: Sound::Apart,
            breaks: vec![4, 6],
            ..plain.clone()
        },
        Service {
            transport: true,
            key: true,
            ..plain.clone()
        },
        Service {
            sound: Sound::Apart,
            key: true,
            ..plain.clone()
        },
    ];
    for service in services {
        // Some services call every master like the playlist of a quality.
        let address = "https://a.test/video.m3u8";
        let server = |fetch: &Fetch| {
            let mut fetch = fetch.clone();
            if fetch.address == address {
                fetch.address = "https://a.test/main.m3u8".to_owned();
            }
            service.answer(&fetch, START)
        };
        let world = watch(address, store(address, Wishes::default(), server));
        assert_true_to(&world, &service);
        // The one that was stored, and no other.
        assert!(world.seen.iter().all(|(_, label)| label.mark == 1));
    }
    let service = Service {
        sound: Sound::Apart,
        ..plain
    };
    let address = "https://a.test/main.mpd";
    let wishes = Wishes {
        max_height: Some(400),
        ..Wishes::default()
    };
    let world = watch(
        address,
        store(address, wishes, |fetch| service.answer(fetch, START)),
    );
    assert_true_to(&world, &service);
    assert!(world.seen.iter().all(|(_, label)| label.mark == 0));
}

#[test]
fn a_stored_film_plays_to_its_end() {
    // Three pieces, and the index at the end.
    let shape = Shape {
        pictures: Some(45_000),
        sound: true,
        captions: false,
        mark: 0,
    };
    let film = clip::film(shape, 30_000, false);
    assert!(film.len() > 32 << 20);
    let address = "https://a.test/film.mp4";
    let disk = store(address, Wishes::default(), |fetch| part(&film, fetch));
    let world = watch("https://a.test/film.mp4?token=2", disk);
    for (position, label) in &world.seen {
        assert!(
            label.at.is_near(*position, ms(60)),
            "{label:?} {position:?}"
        );
    }
}

/// Everything that both outputs get from a source which fits into the memory.
fn packets(address: &str, mut server: impl FnMut(&Fetch) -> Reply) -> [Vec<(Time, Vec<u8>)>; 2] {
    let source = Source {
        address: address.to_owned(),
        ..source()
    };
    let mut player = Player::new(source, Preferences::default());
    let mut packets = [Vec::new(), Vec::new()];
    let mut replies = VecDeque::new();
    let mut now = START;
    player.handle(Event::Play, now, Time::ZERO);
    while !Lane::ALL.iter().all(|&lane| player.is_through(lane)) {
        while let Some(order) = player.poll() {
            match order {
                Order::Fetch(fetch) => replies.push_back((server(&fetch), fetch)),
                Order::Cancel(id) => replies.retain(|(_, fetch)| fetch.id != id),
                Order::Inspect(formats) => {
                    // Only the good quality, so that the network does not choose.
                    let plays = |format: &String| !format.contains("avc1.4d400c");
                    let answers = formats.iter().map(plays).collect();
                    player.handle(Event::Inspected(answers), now, Time::ZERO);
                }
                Order::Tell(News::Failed(error)) => panic!("{error:?}"),
                _ => {}
            }
        }
        for lane in Lane::ALL {
            while let Some(packet) = player.next(lane) {
                let bytes = packet.data.bytes().unwrap().to_vec();
                packets[index(lane)].push((packet.present, bytes));
            }
        }
        if let Some((
            reply,
            Fetch {
                id, address, range, ..
            },
        )) = replies.pop_front()
        {
            let total = reply
                .total
                .map_or("*".to_owned(), |total| total.to_string());
            let range = range.map(|(first, _)| {
                format!(
                    "bytes {first}-{}/{total}",
                    first + reply.body.len() as u64 - 1
                )
            });
            let response = Response {
                status: reply.status,
                length: Some(reply.body.len() as u64),
                range: range.as_deref(),
                address: &address,
                ..Response::default()
            };
            player.handle(Event::Responded { id, response }, now, Time::ZERO);
            let bytes = &reply.body[..];
            player.handle(Event::Received { id, bytes }, now, Time::ZERO);
            player.handle(Event::Finished(id), now, Time::ZERO);
        }
        now += Duration::from_millis(10);
        assert!(now < START * 2, "it never ends");
        player.handle(Event::Tick, now, Time::ZERO);
    }
    packets
}

#[test]
fn the_shared_streams_give_the_same_pictures_and_sounds_from_the_disk() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/stream/");
    let read = |fetch: &Fetch| {
        let name = fetch.address.rsplit('/').next().unwrap();
        part(&fs::read(format!("{root}{name}")).unwrap(), fetch)
    };
    for name in ["master.m3u8", "manifest.mpd"] {
        let address = format!("https://a.test/{name}");
        let online = packets(&address, read);
        let mut disk = store(&address, Wishes::default(), read);
        let offline = packets(&address, |fetch| disk(fetch, START));
        // 12 seconds with 24 pictures in each.
        assert_eq!(online[0].len(), 288);
        assert!(online == offline, "{name}");
    }
}
