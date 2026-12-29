mod addon;
mod ads;
mod queue;
mod reader;

use super::*;
use crate::wire::{Address, File, Reply, Script, Subtitles};
use std::{collections::HashMap, path::Path};
use xvp_native::playback::Packet;

fn file(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    std::fs::read(folder.join(name)).unwrap()
}

fn ms(milliseconds: i64) -> Time {
    Time::from_millis(milliseconds)
}

fn nanos(bytes: [u8; 8]) -> Time {
    wire::time(i64::from_le_bytes(bytes))
}

fn opening(item: u32, address: &str) -> Opening {
    let is_local = address.starts_with("file:");
    Opening {
        item,
        address: Address {
            text: address.to_owned(),
            file: is_local.then_some(File {
                descriptor: 5,
                offset: 0,
                length: 0,
            }),
        },
        backups: Vec::new(),
        kind: None,
        start: None,
        end: None,
        date: ms(1_800_000_000_000),
        client_data: None,
        breaks: false,
        embedded_fonts: false,
        plays: false,
        rate: 1.,
        scripts: Vec::new(),
        wishes: Wishes::default(),
    }
}

/// The item, the number and the address of a download, and the part that it wants.
type Download = (u32, u32, String, Option<(u64, u64)>);

/// An engine with halves that do everything at once, and with files that are there at once.
struct Desk {
    engine: Engine,
    now: Duration,
    files: HashMap<String, Vec<u8>>,
    /// Nothing is read or downloaded for the moment.
    is_offline: bool,
    waiting: Vec<Download>,
    /// Everything that somebody wanted to load.
    loads: Vec<Download>,
    /// Nobody answers at the addresses with this in them.
    silent: &'static str,
    /// Whether everything is a download of the viewer.
    nearby: bool,
    /// Of the files with this in their address so many bytes arrive, and then every download
    /// breaks.
    cut: &'static str,
    reach: u64,
    /// Whether the device has a decoder for a MIME type.
    decodes: fn(&str) -> bool,

    /// What the halves know: the orders for the clock, and where it was set last.
    orders: u32,
    landed: u32,
    clock: (Time, f64, Duration),
    /// A picture waits for this, and is on the display at once when it comes.
    is_blind: bool,
    packets: [Vec<Packet>; 2],
    flushes: u32,
    /// How often each half had to forget everything.
    emptied: [u32; 2],
    /// How wide the pictures were that somebody saw, and their times.
    seen: Vec<(u32, Time)>,

    /// What Kotlin heard, and the acts for others.
    told: Vec<Vec<u8>>,
    acts: Vec<Act>,
}

impl Desk {
    fn new() -> Self {
        let mut files = HashMap::new();
        for name in ["Clip.mp4", "Tracks.mkv"] {
            files.insert(format!("file:///{name}"), file(name));
            files.insert(format!("https://example.com/{name}"), file(name));
        }
        let mut desk = Self {
            engine: Engine::default(),
            now: Duration::from_secs(1000),
            files,
            is_offline: false,
            waiting: Vec::new(),
            loads: Vec::new(),
            silent: "nowhere",
            nearby: false,
            cut: "",
            reach: u64::MAX,
            decodes: |_| true,
            orders: 0,
            landed: 0,
            clock: (Time::ZERO, 0., Duration::ZERO),
            is_blind: false,
            packets: Default::default(),
            flushes: 0,
            emptied: [0; 2],
            seen: Vec::new(),
            told: Vec::new(),
            acts: Vec::new(),
        };
        desk.engine.hear(Note::Window(true), desk.moment());
        desk
    }

    fn position(&self) -> Time {
        let (at, rate, since) = self.clock;
        let elapsed = (self.now - since).as_secs_f64() * rate;
        at + Time::from_seconds(elapsed).unwrap()
    }

    fn moment(&self) -> Moment {
        Moment {
            now: self.now,
            position: self.position(),
            orders: self.orders,
        }
    }

    /// The time of the picture on the display.
    fn last(&self) -> Option<Time> {
        self.seen.last().map(|(_, at)| *at)
    }

    fn send(&mut self, command: Command) {
        self.engine.hear(Note::Command(command), self.moment());
        self.settle();
    }

    /// Do everything that there is to do, until nothing is left.
    fn settle(&mut self) {
        for _ in 0..1000 {
            let mut is_calm = true;
            while let Some((lane, message)) = self.engine.message() {
                is_calm = false;
                self.show(lane, message);
            }
            while let Some(act) = self.engine.act() {
                is_calm = false;
                self.act(act);
            }
            let is_answered = |load: &Download| !self.is_offline && !load.2.contains(self.silent);
            if let Some(at) = self.waiting.iter().rposition(is_answered) {
                let (item, id, address, range) = self.waiting.remove(at);
                is_calm = false;
                self.answer(item, id, &address, range);
            }
            if is_calm {
                let known = self.engine.known;
                self.engine.look(self.moment(), self.last(), self.landed);
                if known == self.engine.known && self.engine.acts.is_empty() {
                    return;
                }
            }
        }
        panic!("the engine works for nothing");
    }

    fn show(&mut self, lane: Lane, message: Message) {
        let index = usize::from(lane == Lane::Sound);
        let packets = &mut self.packets[index];
        match message {
            Message::Flush => {
                packets.clear();
                self.flushes += 1;
                self.emptied[index] += 1;
            }
            Message::Packet(packet) => packets.push(packet),
            Message::Clock { rate, at } if lane == Lane::Picture => {
                self.clock = (at.unwrap_or(self.position()), rate, self.now);
                self.orders += 1;
            }
            _ => (),
        }
        self.see();
    }

    /// Look at the display. It keeps its last picture until there is another one.
    fn see(&mut self) {
        let position = self.position();
        let is_here = |packet: &&Packet| packet.shown && packet.present <= position + ms(1);
        let here = self.packets[0].iter().filter(is_here);
        let last = here.max_by_key(|packet| packet.present);
        if let Some(packet) = last.filter(|_| !self.is_blind) {
            self.landed = self.orders;
            let picture = (packet.format.track.width, packet.present);
            if self.seen.last() != Some(&picture) {
                self.seen.push(picture);
            }
        }
    }

    fn act(&mut self, act: Act) {
        match &act {
            Act::Tell(message) => {
                self.told.push(message.clone());
                if message[0] == 1 {
                    let number = |at: usize| {
                        let bytes = message[at..at + 4].try_into().unwrap();
                        u32::from_le_bytes(bytes)
                    };
                    let size = number(9) as usize;
                    let address = String::from_utf8(message[13..13 + size].to_vec()).unwrap();
                    let range = (message[13 + size] == 1).then(|| {
                        let at = 14 + size;
                        let place =
                            |at: usize| u64::from(number(at)) | u64::from(number(at + 4)) << 32;
                        (place(at), place(at + 8))
                    });
                    self.load((number(1), number(5), address, range));
                }
            }
            Act::Read { item, id, range } => {
                let show = [&self.engine.show, &self.engine.ready];
                let show = show.into_iter().flatten();
                let show = { show }.find(|show| show.item == *item).unwrap();
                let load = (*item, *id, show.file.clone().unwrap(), *range);
                self.load(load);
            }
            Act::Inspect { item, ad, formats } => {
                let answers = formats.iter().map(|mime| (self.decodes)(mime)).collect();
                let (item, ad) = (*item, *ad);
                let note = Note::Inspected { item, ad, answers };
                self.engine.hear(note, self.moment());
            }
            _ => (),
        }
        self.acts.push(act);
    }

    fn load(&mut self, load: Download) {
        self.loads.push(load.clone());
        self.waiting.push(load);
    }

    fn answer(&mut self, item: u32, id: u32, address: &str, range: Option<(u64, u64)>) {
        let moment = self.moment();
        let Some(whole) = self.files.get(address) else {
            let reply = Reply {
                status: 404,
                address: address.to_owned(),
                ..Reply::default()
            };
            let command = Command::Responded { item, id, reply };
            self.engine.hear(Note::Command(command), moment);
            let command = Command::Finished { item, id };
            return self.engine.hear(Note::Command(command), moment);
        };
        let size = whole.len() as u64;
        let (first, last) = range.unwrap_or((0, size - 1));
        let last = last.min(size - 1);
        let reach = if address.contains(self.cut) {
            self.reach
        } else {
            u64::MAX
        };
        let is_cut = last >= reach;
        let arrives = (last + 1).min(reach).max(first);
        let bytes = whole[first as usize..arrives as usize].to_vec();
        let reply = Reply {
            status: if range.is_some() { 206 } else { 200 },
            length: Some(last + 1 - first),
            range: range.map(|_| format!("bytes {first}-{last}/{size}")),
            address: address.to_owned(),
            nearby: self.nearby,
            ..Reply::default()
        };
        let command = Command::Responded { item, id, reply };
        self.engine.hear(Note::Command(command), moment);
        for bytes in bytes.chunks(200_000) {
            let bytes = bytes.to_vec();
            self.engine.hear(Note::Received { item, id, bytes }, moment);
        }
        let cause = xvp_native::playback::Cause::Lost;
        let command = if is_cut {
            Command::Broke { item, id, cause }
        } else {
            Command::Finished { item, id }
        };
        self.engine.hear(Note::Command(command), moment);
    }

    /// Let time go by. The halves want more all the time.
    fn run(&mut self, milliseconds: u64) {
        for _ in 0..milliseconds / 10 {
            self.now += Duration::from_millis(10);
            self.see();
            for lane in Lane::ALL {
                self.engine.hear(Note::Supply(lane), self.moment());
            }
            if self.engine.deadline().is_some_and(|at| at <= self.now) {
                self.engine.look(self.moment(), self.last(), self.landed);
            }
            self.settle();
        }
    }

    /// What Kotlin heard about one item, by the kind of the message.
    fn heard(&self, item: u32, kind: u8) -> Vec<&[u8]> {
        let about = [&[kind][..], &item.to_le_bytes()].concat();
        let told = self.told.iter();
        told.filter_map(|message| message.strip_prefix(&*about))
            .collect()
    }

    /// The statuses that Kotlin heard, with the number of the command before them.
    fn statuses(&self, item: u32) -> Vec<(u32, u8)> {
        let statuses = self.heard(item, 3).into_iter();
        let read = |it: &[u8]| (u32::from_le_bytes(it[..4].try_into().unwrap()), it[4]);
        statuses.map(read).collect()
    }

    fn is_ready(&self, item: u32, number: u32) -> bool {
        self.heard(item, 20).contains(&&number.to_le_bytes()[..])
    }

    /// Which subtitles are on, as often as Kotlin heard it.
    fn texts(&self, item: u32) -> Vec<Option<u32>> {
        let texts = self.heard(item, 17).into_iter();
        let read = |it: &[u8]| {
            let place = it.get(1..5)?.try_into().unwrap();
            Some(u32::from_le_bytes(place))
        };
        texts.map(read).collect()
    }
}

const FILM_OFFER: u8 = 30;

const LOADING: u8 = 0;
const PAUSED: u8 = 1;
const PLAYING: u8 = 2;
const BUFFERING: u8 = 3;
const RECONNECTING: u8 = 4;
const ENDED: u8 = 5;
const FAILED: u8 = 6;

#[test]
fn a_file_plays_from_its_beginning_to_its_end() {
    let mut desk = Desk::new();
    let shape = Shape {
        width: 640,
        height: 360,
    };
    desk.engine.hear(Note::Shape(shape), desk.moment());
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    assert_eq!(desk.statuses(1), [(1, LOADING), (1, PAUSED)]);
    assert!(desk.is_ready(1, 1));
    // Kotlin knows how large the picture is, and what there is to choose from.
    let picture = wire::Message::Picture(shape).write(1);
    assert_eq!(desk.told.iter().filter(|it| **it == picture).count(), 1);
    assert_eq!(desk.heard(1, FILM_OFFER).len(), 1);
    assert_eq!(desk.texts(1), [None]);
    let end = nanos(desk.heard(1, 4).last().unwrap()[8..16].try_into().unwrap());
    assert!(end > ms(3900) && end < ms(4100), "{end:?}");
    assert!(desk.heard(1, 1).is_empty(), "the file is on this device");
    assert_eq!(desk.position(), Time::ZERO);
    desk.send(Command::Play);
    desk.run(1000);
    assert!(desk.position() > ms(900) && desk.position() <= ms(1000));
    desk.run(8000);
    let statuses = desk.statuses(1);
    assert_eq!(statuses.last(), Some(&(1, ENDED)));
    assert!(statuses.contains(&(1, PLAYING)));
}

#[test]
fn kotlin_downloads_what_is_not_on_this_device() {
    let mut desk = Desk::new();
    desk.is_offline = true;
    desk.send(Command::Open(Box::new(opening(
        3,
        "https://example.com/Clip.mp4",
    ))));
    assert_eq!(desk.statuses(3), [(3, LOADING)]);
    assert_eq!(desk.waiting.len(), 1);
    let (item, _, address, _) = &desk.waiting[0];
    assert_eq!((*item, &**address), (3, "https://example.com/Clip.mp4"));
    assert!(!desk.acts.iter().any(|act| matches!(act, Act::Read { .. })));
    // Bytes of something else change nothing.
    let bytes = vec![0; 1000];
    let id = desk.waiting[0].1;
    let note = Note::Received { item: 2, id, bytes };
    desk.engine.hear(note, desk.moment());
    desk.is_offline = false;
    desk.settle();
    assert_eq!(desk.statuses(3).last(), Some(&(3, PAUSED)));
}

#[test]
fn kotlin_hears_what_nothing_here_decodes() {
    let mut desk = Desk::new();
    desk.decodes = |mime| mime.starts_with("audio");
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    desk.run(100);
    let words = |message: &[u8]| String::from_utf8_lossy(message).into_owned();
    let declined = desk.heard(1, 15);
    assert_eq!(declined.len(), 1);
    let declined = words(declined[0]);
    assert!(declined.contains("video/mp4; codecs=\"avc1."), "{declined}");
    assert!(!declined.contains("audio/"), "{declined}");
    assert!(declined.ends_with('\u{1}'), "FFmpeg would decode it");
    assert_eq!(desk.statuses(1).last(), Some(&(1, 6)));
    // The pictures play without their sound, and the offer says what is missing.
    desk.decodes = |mime| mime.starts_with("video");
    desk.send(Command::Open(Box::new(opening(2, "file:///Clip.mp4"))));
    desk.run(100);
    assert!(desk.is_ready(2, 2) && desk.heard(2, 15).is_empty());
    let offer = words(desk.heard(2, FILM_OFFER)[0]);
    assert!(offer.contains("audio/mp4; codecs=\"mp4a."), "{offer}");
}

#[test]
fn the_first_bytes_say_whether_the_add_on_would_read_a_file() {
    let mut desk = Desk::new();
    for (item, start, needs_ffmpeg) in [
        (1, &b".RMF\0\0\0\x12"[..], 1),
        (2, b"YUV4MPEG2 W320 H240", 1),
        (3, b"<!DOCTYPE html>", 0),
    ] {
        let address = format!("https://example.com/{item}");
        let bytes = [start, &[7; 5000]].concat();
        desk.files.insert(address.clone(), bytes);
        desk.send(Command::Open(Box::new(opening(item, &address))));
        desk.run(100);
        let declined = desk.heard(item, 15);
        assert_eq!(declined.len(), 1, "{start:?}");
        assert_eq!(declined[0].last(), Some(&needs_ffmpeg), "{start:?}");
    }
}

#[test]
fn a_file_on_the_device_needs_no_network() {
    let mut desk = Desk::new();
    (desk.cut, desk.reach) = ("Clip", 200_000);
    desk.send(Command::Online(false));
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    desk.send(Command::Play);
    let is = |desk: &Desk, status| desk.statuses(1).last() == Some(&(1, status));
    while !is(&desk, RECONNECTING) {
        assert!(!is(&desk, FAILED) && desk.now < Duration::from_secs(1060));
        desk.run(100);
    }
    // It is tried again after a second, and not once somebody asks the network again.
    desk.reach = u64::MAX;
    desk.run(2_000);
    assert!(is(&desk, PLAYING), "{:?}", desk.statuses(1));
}

#[test]
fn a_display_goes_dark_only_for_a_long_film() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    let matches = |desk: &mut Desk, matches_rate| {
        let wishes = Wishes {
            matches_rate,
            ..Wishes::default()
        };
        desk.send(Command::Prefer(wishes));
        desk.engine.film_rate()
    };
    fn show(desk: &mut Desk) -> &mut Show {
        desk.engine.show.as_mut().unwrap()
    }
    // This one takes a few seconds.
    assert!(show(&mut desk).end.is_some());
    assert_eq!(matches(&mut desk, true), None);
    show(&mut desk).end = Some(ms(90 * 60 * 1000));
    assert_eq!(matches(&mut desk, true), Some(24.));
    assert_eq!(matches(&mut desk, false), None);
    // Another quality has more pictures, and the source does not say it for each of them.
    let pictures = &mut show(&mut desk).offer.as_mut().unwrap().pictures;
    let (mut best, mut unknown) = (pictures[0].clone(), pictures[0].clone());
    (best.shape.pace, unknown.shape.pace) = (Some(48_000), None);
    pictures.extend([best, unknown]);
    assert_eq!(matches(&mut desk, true), Some(48.));
    for picture in &mut show(&mut desk).offer.as_mut().unwrap().pictures {
        picture.shape.pace = None;
    }
    assert_eq!(matches(&mut desk, true), None);
    // Nobody knows how long a live stream is.
    show(&mut desk).end = None;
    assert_eq!(matches(&mut desk, true), None);
}

#[test]
fn every_item_knows_whether_there_is_a_network() {
    let film = || Box::new(opening(2, "https://example.com/Clip.mp4"));
    let other = || Command::Open(Box::new(opening(1, "file:///Clip.mp4")));
    let next = || Command::Prepare(Some(film()));
    let away = || Command::Online(false);
    let orders = [
        vec![Command::Open(film()), away()],
        vec![away(), Command::Open(film())],
        vec![other(), next(), away(), Command::Open(film())],
        vec![other(), away(), next(), Command::Open(film())],
        // Nobody says anything, or the network is there again.
        vec![Command::Open(film())],
        vec![away(), Command::Open(film()), Command::Online(true)],
    ];
    for (number, commands) in orders.into_iter().enumerate() {
        let mut desk = Desk::new();
        desk.reach = 200_000;
        for command in commands {
            desk.send(command);
            desk.run(100);
        }
        desk.send(Command::Play);
        desk.run(100_000);
        let statuses = desk.statuses(2);
        let was = |status: u8| statuses.iter().any(|(_, it)| *it == status);
        assert!(was(PLAYING) && was(RECONNECTING), "{number}: {statuses:?}");
        assert_eq!(was(FAILED), number >= 4, "{number}: {statuses:?}");
    }
}

#[test]
fn the_place_of_a_command_is_known_once_the_clock_goes_there() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(Opening {
        start: Some(ms(2000)),
        plays: true,
        ..opening(1, "file:///Clip.mp4")
    })));
    assert_eq!(desk.engine.place().unwrap().number, 1);
    assert_eq!(desk.position(), ms(2000));
    desk.run(300);
    let seek = |number, to| Command::Seek { number, to: ms(to) };
    for (number, to) in [(2, 1000), (3, 3000), (4, 500)] {
        let orders = desk.orders;
        let command = Note::Command(seek(number, to));
        desk.engine.hear(command, desk.moment());
        // The halves have not heard of it yet, so whatever they say is about another place.
        let Place {
            number: known,
            show,
            ..
        } = desk.engine.place().unwrap();
        assert!(if known == number {
            show.order > Some(orders) && show.goal == ms(to)
        } else {
            known < number
        });
        desk.settle();
    }
    // Three of them so quickly are one or two.
    desk.run(400);
    let place = desk.engine.place().unwrap();
    assert_eq!(place.number, 4);
    assert!(Some(desk.orders) >= place.show.order);
    let off = desk.position() - ms(500);
    assert!(off >= Time::ZERO && off < ms(500), "{off:?}");
    assert!(desk.is_ready(1, 4) && !desk.is_ready(1, 3));
    // Whatever is told now is about the last command.
    assert_eq!(desk.statuses(1).last().unwrap().0, 4);
}

#[test]
fn a_command_is_ready_when_its_picture_is_on_the_display() {
    let mut desk = Desk::new();
    desk.is_blind = true;
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    desk.run(100);
    assert!(!desk.is_ready(1, 1));
    desk.landed = desk.orders;
    desk.settle();
    assert!(desk.is_ready(1, 1));
    desk.send(Command::Seek {
        number: 2,
        to: ms(1500),
    });
    desk.run(300);
    assert!(!desk.is_ready(1, 2));
    // Nobody waits for pictures if there is nothing to show them on.
    desk.engine.hear(Note::Window(false), desk.moment());
    desk.settle();
    assert!(desk.is_ready(1, 2));
}

#[test]
fn an_item_that_opens_at_its_end_is_ready_as_well() {
    for has_window in [true, false] {
        for start in [3990, 4000, 60_000] {
            let mut desk = Desk::new();
            desk.engine.hear(Note::Window(has_window), desk.moment());
            desk.send(Command::Open(Box::new(Opening {
                start: Some(ms(start)),
                ..opening(1, "file:///Clip.mp4")
            })));
            desk.run(1000);
            assert!(desk.is_ready(1, 1), "at {start}, {has_window}");
        }
    }
}

#[test]
fn the_next_item_is_loaded_before_the_end_and_starts_at_once() {
    let mut desk = Desk::new();
    let first = Opening {
        plays: true,
        ..opening(1, "https://example.com/Clip.mp4")
    };
    let second = Opening {
        plays: true,
        ..opening(2, "file:///Clip.mp4")
    };
    desk.send(Command::Open(Box::new(first)));
    desk.send(Command::Prepare(Some(Box::new(second.clone()))));
    // The clip is short, so its end is near from the start.
    desk.run(200);
    assert_eq!(desk.statuses(2), [(2, LOADING), (2, PAUSED)]);
    assert!(!desk.is_ready(2, 2));
    let (orders, flushes) = (desk.orders, desk.flushes);
    desk.is_offline = true;
    desk.send(Command::Open(Box::new(second)));
    // The halves counted on.
    assert!(desk.orders > orders);
    assert!(desk.flushes >= flushes + 2);
    let place = desk.engine.place().unwrap();
    let order = place.show.order.unwrap();
    assert!(place.number == 2 && order > orders && order <= desk.orders);
    assert!(desk.is_ready(2, 2));
    desk.run(500);
    assert!(desk.position() > ms(400));
    assert_eq!(desk.statuses(2).last(), Some(&(2, PLAYING)));
    // Nobody reads the file of an item that is over.
    desk.is_offline = false;
    desk.send(Command::Open(Box::new(opening(5, "file:///Tracks.mkv"))));
    assert!(desk.acts.contains(&Act::Forget(2)));
}

#[test]
fn something_that_does_not_follow_after_all_is_forgotten() {
    let mut desk = Desk::new();
    let boxed = |item| Some(Box::new(opening(item, "file:///Clip.mp4")));
    desk.send(Command::Open(boxed(1).unwrap()));
    desk.send(Command::Prepare(boxed(2)));
    desk.settle();
    assert!(desk.engine.ready.is_some());
    desk.send(Command::Prepare(boxed(3)));
    assert!(desk.acts.contains(&Act::Forget(2)));
    desk.send(Command::Prepare(None));
    assert!(desk.acts.contains(&Act::Forget(3)));
    assert!(desk.engine.ready.is_none() && desk.engine.next.is_none());
    desk.send(Command::Close);
    assert!(desk.acts.ends_with(&[Act::Forget(1), Act::Rest]));
    assert!(desk.engine.place().is_none());
    assert!(desk.packets.iter().all(Vec::is_empty));
    // The next one begins as if nothing had been.
    desk.send(Command::Open(boxed(4).unwrap()));
    assert!(desk.is_ready(4, 4));
}

#[test]
fn subtitles_follow_the_rules_until_the_viewer_chooses() {
    let wishes = |language: &str| Wishes {
        subtitles: Subtitles {
            languages: vec![language.to_owned()],
            always: true,
            ..Subtitles::default()
        },
        ..Wishes::default()
    };
    let pick = |choice, delay| Command::Subtitles {
        choice,
        second: None,
        delay: ms(delay),
    };
    // The file has English subtitles and speaks English and French.
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(Opening {
        wishes: wishes("ja"),
        ..opening(1, "file:///Tracks.mkv")
    })));
    assert_eq!(desk.texts(1), [None]);
    desk.send(Command::Prefer(wishes("en")));
    assert_eq!(desk.texts(1), [None, Some(0)]);
    // Later is not something else.
    desk.send(pick(None, 500));
    assert_eq!(desk.texts(1).len(), 2);
    desk.send(pick(Some(None), 500));
    assert_eq!(desk.texts(1), [None, Some(0), None]);
    // The rules have nothing to say about that any more.
    desk.send(Command::Prefer(wishes("eng")));
    assert_eq!(desk.texts(1).len(), 3);
    desk.send(pick(Some(Some(0)), 0));
    desk.send(Command::Prefer(wishes("ja")));
    assert_eq!(desk.texts(1), [None, Some(0), None, Some(0)]);
    desk.send(pick(None, 0));
    assert_eq!(desk.texts(1).last(), Some(&None));

    // A delay can arrive before the list of tracks.
    desk.is_offline = true;
    desk.send(Command::Open(Box::new(Opening {
        start: Some(ms(1000)),
        wishes: wishes("en"),
        ..opening(2, "file:///Tracks.mkv")
    })));
    desk.send(pick(None, 2000));
    assert!(desk.texts(2).is_empty());
    desk.is_offline = false;
    desk.run(200);
    assert_eq!(desk.texts(2), [Some(0)]);
    assert!(desk.engine.show.as_ref().unwrap().cues[0].is_empty());
    desk.send(pick(None, 0));
    assert_eq!(desk.engine.show.as_ref().unwrap().cues[0].len(), 1);
}

#[test]
fn a_status_belongs_to_the_command_before_it() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        ..opening(1, "file:///Clip.mp4")
    })));
    desk.run(8000);
    assert_eq!(desk.statuses(1).last(), Some(&(1, ENDED)));
    // The viewer sees the end again.
    desk.send(Command::Seek {
        number: 2,
        to: ms(1000),
    });
    desk.send(Command::Play);
    desk.run(300);
    let statuses = desk.statuses(1);
    let after: Vec<_> = statuses.iter().filter(|(number, _)| *number == 2).collect();
    assert!(!after.is_empty() && after.iter().all(|(_, status)| *status != ENDED));
    assert_eq!(statuses.last(), Some(&(2, PLAYING)));
}

#[test]
fn whoever_leaves_the_end_plays_on() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        ..opening(1, "file:///Clip.mp4")
    })));
    desk.run(8000);
    // The viewer still wants to play, but does not know yet that it is over.
    let seek = |number, to| Command::Seek { number, to: ms(to) };
    desk.send(seek(2, 1000));
    desk.run(500);
    assert_eq!(desk.statuses(1).last(), Some(&(2, PLAYING)));
    assert!(desk.position() > ms(1300) && desk.position() < ms(1600));
    desk.run(8000);
    assert_eq!(desk.statuses(1).last(), Some(&(2, ENDED)));
    // From the end to the end is still the end, and that is told again.
    desk.send(seek(3, 60_000));
    desk.run(500);
    assert_eq!(desk.statuses(1).last(), Some(&(3, ENDED)));
    // To play does not mean to start over. Kotlin says so if somebody wants that.
    let end = desk.position();
    desk.send(Command::Play);
    desk.run(500);
    assert_eq!(desk.statuses(1).last(), Some(&(3, ENDED)));
    assert_eq!(desk.position(), end);
    desk.send(Command::Pause);
    desk.send(seek(4, 0));
    desk.run(500);
    assert_eq!(desk.statuses(1).last(), Some(&(4, PAUSED)));
    assert_eq!(desk.position(), Time::ZERO);
}

#[test]
fn whoever_goes_back_in_the_moment_of_the_end_plays_on() {
    for moment in 0..40 {
        let mut desk = Desk::new();
        desk.send(Command::Open(Box::new(Opening {
            plays: true,
            start: Some(ms(3000)),
            ..opening(1, "file:///Clip.mp4")
        })));
        desk.run(800 + moment * 10);
        let to = ms(1000);
        desk.send(Command::Seek { number: 2, to });
        desk.run(500);
        assert_eq!(desk.statuses(1).last(), Some(&(2, PLAYING)), "{moment}");
    }
}

#[test]
fn a_failure_answers_every_command() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        ..opening(1, "https://example.com/nothing.mp4")
    })));
    assert_eq!(desk.statuses(1).last(), Some(&(1, FAILED)));
    // The reason comes first, so that nobody sees the one without the other.
    let kinds: Vec<_> = desk.told.iter().map(|message| message[0]).collect();
    assert!(kinds.ends_with(&[14, 3]), "{kinds:?}");
    // Kotlin does not know that yet, and has to hear that nothing comes of this.
    let to = ms(1000);
    desk.send(Command::Seek { number: 2, to });
    assert_eq!(desk.statuses(1).last(), Some(&(2, FAILED)));
    assert!(!desk.is_ready(1, 1) && !desk.is_ready(1, 2));
    // Something else can still play.
    desk.send(Command::Open(Box::new(opening(3, "file:///Clip.mp4"))));
    assert!(desk.is_ready(3, 3));
}

#[test]
fn a_clip_ends_where_the_viewer_wants() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        start: Some(ms(500)),
        end: Some(ms(1500)),
        ..opening(1, "file:///Clip.mp4")
    })));
    desk.run(900);
    assert_eq!(desk.statuses(1).last(), Some(&(1, PLAYING)));
    desk.run(400);
    // It stands still there, and to play does not go on.
    let end = desk.position();
    assert!(end >= ms(1500) && end < ms(1530), "{end:?}");
    assert_eq!(desk.statuses(1).last(), Some(&(1, ENDED)));
    desk.send(Command::Play);
    desk.run(300);
    assert_eq!(desk.position(), end);
    // Whoever goes back plays up to the same place again.
    desk.send(Command::Seek {
        number: 2,
        to: ms(500),
    });
    desk.run(500);
    assert_eq!(desk.statuses(1).last(), Some(&(2, PLAYING)));
    desk.run(1000);
    assert_eq!(desk.statuses(1).last(), Some(&(2, ENDED)));
}

/// Where the clock stands because no more media comes, if the sound takes so long.
fn stops(before: Option<u64>, after: Option<u64>) -> Time {
    let mut desk = Desk::new();
    desk.reach = 200_000;
    let tell = |desk: &mut Desk, latency: Option<u64>| {
        if let Some(latency) = latency.map(Duration::from_millis) {
            desk.engine.hear(Note::Latency(latency), desk.moment());
        }
    };
    tell(&mut desk, before);
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        ..opening(1, "file:///Clip.mp4")
    })));
    desk.run(200);
    tell(&mut desk, after);
    desk.run(3800);
    let (at, rate, _) = desk.clock;
    assert_eq!(rate, 0.);
    at
}

#[test]
fn a_pause_for_media_begins_as_early_as_the_sound_needs() {
    let usual = stops(None, None);
    assert!(usual > ms(1000) && usual < ms(3500), "{usual:?}");
    // It is told while nothing is open, while something plays, or both.
    for (before, after) in [(Some(300), None), (None, Some(300)), (Some(60), Some(300))] {
        let early = usual - stops(before, after);
        assert!(early.is_near(ms(350), ms(50)), "{early:?}");
    }
}

#[test]
fn the_sound_of_everything_comes_as_late_as_the_viewer_wants_it() {
    let mut desk = Desk::new();
    let check = |desk: &Desk, delay: i64| {
        let late = |packet: &Packet| packet.present - packet.decode == ms(delay);
        assert!(!desk.packets[1].is_empty());
        assert!(desk.packets[1].iter().all(late), "{delay}");
    };
    desk.send(Command::SoundDelay(ms(200)));
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        end: Some(ms(1000)),
        ..opening(1, "file:///Clip.mp4")
    })));
    desk.run(200);
    check(&desk, 200);
    let next = Box::new(opening(2, "file:///Clip.mp4"));
    desk.send(Command::Prepare(Some(next.clone())));
    desk.run(200);
    desk.send(Command::SoundDelay(ms(-120)));
    desk.run(100);
    check(&desk, -120);
    // What comes next was already there.
    desk.send(Command::Open(next));
    desk.run(200);
    check(&desk, -120);
}

#[test]
fn what_follows_a_clip_is_loaded_before_the_clip_ends() {
    let mut desk = Desk::new();
    let first = Opening {
        plays: true,
        end: Some(ms(1000)),
        ..opening(1, "file:///Clip.mp4")
    };
    desk.send(Command::Open(Box::new(first)));
    let second = Box::new(opening(2, "file:///Clip.mp4"));
    desk.send(Command::Prepare(Some(second)));
    desk.run(100);
    assert!(desk.engine.ready.is_some());
}

#[test]
fn a_part_repeats_until_somebody_ends_that() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        ..opening(1, "file:///Clip.mp4")
    })));
    desk.send(Command::Repeat(Some((ms(1000), ms(1600)))));
    // It plays into the part from the outside.
    desk.run(900);
    assert!(desk.position() > ms(850) && desk.position() < ms(950));
    let mut turns = 0;
    let mut last = desk.position();
    for _ in 0..60 {
        desk.run(50);
        let position = desk.position();
        assert!(position < ms(1630), "{position:?}");
        turns += u32::from(position < last);
        last = position;
    }
    assert!((3..=5).contains(&turns), "{turns}");
    // The viewer hears nothing of that, because nobody has asked for it.
    let statuses = desk.statuses(1);
    let playing: Vec<_> = statuses.iter().filter(|it| it.1 == PLAYING).collect();
    assert_eq!(playing, [&(1, PLAYING)], "{statuses:?}");
    desk.send(Command::Repeat(None));
    desk.run(4000);
    assert_eq!(desk.statuses(1).last(), Some(&(1, ENDED)));
    // The end of the film is as good as any other.
    desk.send(Command::Repeat(Some((ms(3000), ms(60_000)))));
    desk.run(300);
    assert!(desk.position() > ms(3000) && desk.position() < ms(3400));
    // Who pauses stays where it is.
    desk.send(Command::Pause);
    let position = desk.position();
    desk.run(2000);
    assert_eq!(desk.position(), position);
}

#[test]
fn both_languages_in_one_film_reach_the_view() {
    for name in ["Bilingual.mkv", "Bilingual.mp4"] {
        let mut desk = Desk::new();
        let address = format!("file:///{name}");
        desk.files.insert(address.clone(), file(name));
        desk.send(Command::Open(Box::new(opening(1, &address))));
        assert_eq!(desk.heard(1, FILM_OFFER).len(), 1);
        let both = |second| Command::Subtitles {
            choice: Some(Some(0)),
            second,
            delay: Time::ZERO,
        };
        let shown = |desk: &Desk| {
            let cues = desk.heard(1, 7);
            String::from_utf8_lossy(cues.last().unwrap()).into_owned()
        };
        desk.send(both(Some(1)));
        desk.run(200);
        let cues = shown(&desk);
        assert!(cues.contains("One") && cues.contains("Eins"), "{cues:?}");
        desk.send(Command::Seek {
            number: 2,
            to: ms(3500),
        });
        desk.run(200);
        let cues = shown(&desk);
        assert!(cues.contains("Two") && cues.contains("Zwei"), "{cues:?}");
        desk.send(both(None));
        let cues = shown(&desk);
        assert!(cues.contains("Two") && !cues.contains("Zwei"), "{cues:?}");
    }
}

#[test]
fn a_seek_never_pairs_the_new_words_with_a_file_at_the_old_time() {
    let mut desk = Desk::new();
    let address = "file:///Bilingual.mp4";
    desk.files.insert(address.into(), file("Bilingual.mp4"));
    let mut film = opening(1, address);
    film.scripts.push(Script {
        address: "file:///words.srt".into(),
        ..Script::default()
    });
    let words = "1\n00:00:00,000 --> 00:00:02,000\nUno\n\n2\n00:00:03,000 --> 00:00:05,000\nDos\n";
    desk.files
        .insert(film.scripts[0].address.clone(), words.into());
    desk.send(Command::Open(Box::new(film)));
    desk.send(Command::Subtitles {
        choice: Some(Some(0)),
        second: Some(2),
        delay: Time::ZERO,
    });
    desk.run(200);
    desk.send(Command::Seek {
        number: 2,
        to: ms(3500),
    });
    desk.run(200);
    let cues = desk.heard(1, 7);
    let frames: Vec<_> = cues
        .iter()
        .map(|bytes| String::from_utf8_lossy(bytes))
        .collect();
    assert!(
        frames
            .iter()
            .any(|frame| frame.contains("One") && frame.contains("Uno"))
    );
    assert!(
        frames
            .iter()
            .any(|frame| frame.contains("Two") && frame.contains("Dos"))
    );
    for frame in frames {
        assert!(
            !(frame.contains("One") && frame.contains("Dos")),
            "{frame:?}"
        );
        assert!(
            !(frame.contains("Two") && frame.contains("Uno")),
            "{frame:?}"
        );
    }
}

#[test]
fn two_caption_services_share_the_picture_of_a_stream() {
    let mut desk = Desk::new();
    let master = b"#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",URI=\"english.m3u8\"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"Words\",URI=\"words.m3u8\"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"Deutsch\",LANGUAGE=\"de\",URI=\"texte.m3u8\"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID=\"cc\",NAME=\"English\",INSTREAM-ID=\"CC1\"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID=\"cc\",NAME=\"French\",INSTREAM-ID=\"SERVICE1\"
#EXT-X-STREAM-INF:BANDWIDTH=68355,CODECS=\"avc1.4d400c,mp4a.40.2\",AUDIO=\"a\",SUBTITLES=\"s\",CLOSED-CAPTIONS=\"cc\"
low.m3u8";
    let address = "https://example.com/master.m3u8";
    desk.files.insert(address.into(), master.to_vec());
    for (from, to) in [("words.m3u8", "texte.m3u8"), ("words.vtt", "texte.vtt")] {
        let contents = String::from_utf8(file(&format!("stream/{from}"))).unwrap();
        let words = contents
            .replace("words.vtt", "texte.vtt")
            .replace("Two birds at sea", "Zwei Vögel");
        desk.files
            .insert(format!("https://example.com/{to}"), words.into_bytes());
    }
    for name in [
        "low.m3u8",
        "low.mp4",
        "english.m3u8",
        "english.mp4",
        "words.m3u8",
        "words.vtt",
    ] {
        let mut bytes = file(&format!("stream/{name}"));
        if name == "low.mp4" {
            // Give the first SEI message CC1 and SERVICE1, shortening the encoder label.
            let cc = b"\x04\x29\xb5\0\x31GA94\x03\x4a\xff\xfc\x94\x29\xfc\xc8\xe9\
                       \xff\x08\x2e\xfe\x98\x20\xfe\0\0\xfe\x01\x29\xfe\0B\xfeon\xfejo\xfeur\xff";
            let at = 1390;
            assert_eq!(&bytes[at..at + 4], b"\x05\xff\xff\xec");
            bytes.copy_within(at..at + 4, at + cc.len());
            bytes[at + cc.len() + 3] -= cc.len() as u8;
            bytes[at..at + cc.len()].copy_from_slice(cc);
        }
        desk.files
            .insert(format!("https://example.com/{name}"), bytes);
    }
    let mut start = opening(1, address);
    start.start = Some(ms(1000));
    desk.send(Command::Open(Box::new(start)));
    let tracks = &desk.engine.show.as_ref().unwrap().texts;
    let find = |name| tracks.iter().position(|t| t.label == name).unwrap();
    let [cc1, service, words, german] = ["English", "French", "Words", "Deutsch"].map(find);
    let mut show = |first, second| {
        desk.send(Command::Subtitles {
            choice: Some(Some(first)),
            second,
            delay: Time::ZERO,
        });
        desk.run(200);
        let cues = &desk.engine.show.as_ref().unwrap().cues;
        cues.each_ref()
            .map(|line| line.iter().map(|cue| cue.text.as_str()).collect::<String>())
    };
    assert_eq!(show(cc1, None), ["Hi", ""]);
    assert_eq!(show(cc1, Some(service)), ["Hi", "Bonjour"]);
    assert_eq!(show(service, Some(cc1)), ["Bonjour", "Hi"]);
    assert_eq!(show(service, None), ["Bonjour", ""]);
    assert_eq!(show(words, Some(service)), ["Two birds at sea", "Bonjour"]);
    assert_eq!(show(cc1, Some(words)), ["Hi", "Two birds at sea"]);
    assert_eq!(
        show(words, Some(german)),
        ["Two birds at sea", "Zwei Vögel"]
    );
    assert_eq!(
        show(german, Some(words)),
        ["Zwei Vögel", "Two birds at sea"]
    );
    assert_eq!(show(german, None), ["Zwei Vögel", ""]);
    assert_eq!(show(words, Some(words)), ["Two birds at sea", ""]);
}

#[test]
fn each_pair_of_disc_subtitles_survives_switching_and_a_seek() {
    let mut desk = Desk::new();
    let address = "file:///Signs.mkv";
    desk.files.insert(address.into(), file("Signs.mkv"));
    let mut start = opening(1, address);
    start.start = Some(ms(6000));
    desk.send(Command::Open(Box::new(start)));
    let pictures = |desk: &Desk| {
        desk.engine
            .show
            .as_ref()
            .unwrap()
            .cues
            .each_ref()
            .map(|lane| lane.iter().filter(|cue| cue.picture.is_some()).count())
    };
    for (round, (first, second)) in [(0, 1), (2, 0), (1, 2)].into_iter().enumerate() {
        let choose = |second| Command::Subtitles {
            choice: Some(Some(first)),
            second,
            delay: Time::ZERO,
        };
        desk.send(choose(Some(second)));
        desk.run(200);
        assert_eq!(pictures(&desk), [1, 1]);
        for (n, to) in [0, 6000].into_iter().enumerate() {
            desk.send(Command::Seek {
                number: (2 + 2 * round + n) as u32,
                to: ms(to),
            });
            desk.run(200);
            assert_eq!(pictures(&desk), if to == 0 { [0, 0] } else { [1, 1] });
        }
        desk.send(choose(None));
        desk.run(200);
        assert_eq!(pictures(&desk), [1, 0]);
    }
}

#[test]
fn a_new_offer_keeps_both_the_file_and_the_language_in_the_film() {
    let mut desk = Desk::new();
    let mut film = opening(1, "file:///Tracks.mkv");
    film.scripts.push(Script {
        address: "file:///words.srt".into(),
        ..Script::default()
    });
    desk.send(Command::Open(Box::new(film)));
    let moment = desk.moment();
    let show = desk.engine.show.as_mut().unwrap();
    show.read(Some(Some(1)), Some(0), Time::ZERO, moment);
    let original = show.offer.clone().unwrap();
    let mut more = original.clone();
    let mut other = more.subtitles[0].clone();
    other.language = "fr".into();
    more.subtitles.insert(0, other);
    show.take_offer(more.clone());
    assert_eq!((show.chosen, show.second), (Some(Some(2)), Some(1)));
    show.take_offer(more);
    assert_eq!((show.chosen, show.second), (Some(Some(2)), Some(1)));
    show.take_offer(original);
    assert_eq!((show.chosen, show.second), (Some(Some(1)), Some(0)));
}

#[test]
fn files_with_subtitles_stand_behind_those_of_the_film() {
    let script = |name: &str, language: &str| Script {
        address: format!("https://example.com/{name}.srt"),
        language: language.to_owned(),
        ..Script::default()
    };
    let text = |name| format!("1\n00:00:01,000 --> 00:00:02,000\n{name}\n");
    let mut desk = Desk::new();
    for name in ["de", "fr"] {
        let address = format!("https://example.com/{name}.srt");
        desk.files.insert(address, text(name).into_bytes());
    }
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        scripts: vec![script("de", "de"), script("fr", "fr"), script("no", "it")],
        wishes: Wishes {
            subtitles: Subtitles {
                languages: vec!["de".into()],
                always: true,
                ..Subtitles::default()
            },
            ..Wishes::default()
        },
        ..opening(1, "file:///Tracks.mkv")
    })));
    // The film brings one, so the first file has the second place.
    assert_eq!(desk.texts(1), [Some(1)]);
    let asked = |desk: &Desk, name: &str| {
        let fetches = desk.heard(1, 1).into_iter();
        let texts = fetches.map(String::from_utf8_lossy);
        texts
            .filter(|it| it.contains(&format!("{name}.srt")))
            .count()
    };
    assert_eq!((asked(&desk, "de"), asked(&desk, "fr")), (1, 0));
    let shown = |desk: &Desk| {
        let cues = desk.heard(1, 7);
        cues.last()
            .map(|it| String::from_utf8_lossy(it).into_owned())
    };
    assert_eq!(shown(&desk), None);
    desk.run(1100);
    assert!(shown(&desk).unwrap().contains("de"));
    let both = |second| Command::Subtitles {
        choice: Some(Some(1)),
        second,
        delay: Time::ZERO,
    };
    desk.send(both(Some(2)));
    let cues = shown(&desk).unwrap();
    assert!(cues.contains("de") && cues.contains("fr"), "{cues}");
    // Kotlin hears when they are over, although nobody looks after the player.
    desk.run(1100);
    assert_eq!(shown(&desk).unwrap(), "\0\0\0\0");
    // Kotlin hears which file is not there, and the film goes on.
    desk.send(both(Some(3)));
    let useless = desk.heard(1, 18);
    assert_eq!((useless.len(), useless[0][0]), (1, 2));
    desk.run(200);
    assert_eq!(desk.statuses(1).last(), Some(&(1, PLAYING)));
}

#[test]
fn another_file_in_the_same_language_takes_the_place_of_a_broken_one() {
    let mut desk = Desk::new();
    let text = "1\n00:00:00,000 --> 00:00:09,000\nHallo\n";
    let address = |name: &str| format!("https://example.com/{name}.srt");
    desk.files.insert(address("good"), text.into());
    let script = |name: &str, language: &str| Script {
        address: address(name),
        language: language.to_owned(),
        ..Script::default()
    };
    let scripts = ["broken", "gone", "good"].map(|name| script(name, "de"));
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        scripts: [vec![script("english", "en")], scripts.into()].concat(),
        wishes: Wishes {
            subtitles: Subtitles {
                languages: vec!["de".into()],
                always: true,
                ..Subtitles::default()
            },
            ..Wishes::default()
        },
        ..opening(1, "file:///Clip.mp4")
    })));
    desk.run(500);
    // Kotlin hears of each that is no good, and the third one is shown.
    let useless: Vec<_> = desk.heard(1, 18).iter().map(|it| it[0]).collect();
    assert_eq!(useless, [1, 2]);
    assert_eq!(desk.texts(1), [Some(1), Some(2), Some(3)]);
    let cues = String::from_utf8_lossy(desk.heard(1, 7).last().unwrap()).into_owned();
    assert!(cues.contains("Hallo"), "{cues}");
}

#[test]
fn every_question_for_a_small_picture_has_one_answer() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    // Kotlin waits for each of them, also for one that is close to the last.
    for (number, at) in [(1, 2000), (2, 2000), (3, 2010), (4, 1990), (5, 2500)] {
        desk.send(Command::Preview {
            number,
            at: Some(ms(at)),
            size: 320,
        });
        desk.run(500);
        let draws = desk.acts.iter();
        let draws = draws.filter(|act| matches!(act, Act::Draw { number: n, .. } if *n == number));
        assert_eq!(draws.count(), 1, "{number}");
        let picture = None;
        let item = 1;
        let drawn = Note::Drawn {
            item,
            number,
            picture,
        };
        desk.engine.hear(drawn, desk.moment());
    }
}

#[test]
fn a_small_picture_belongs_to_a_question() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    let preview = |number, at| Command::Preview {
        number,
        at,
        size: 320,
    };
    desk.send(preview(7, Some(ms(2000))));
    desk.run(200);
    let drawn = desk.acts.iter().find_map(|act| match act {
        Act::Draw {
            item,
            number,
            size,
            packets,
        } => Some((*item, *number, *size, packets)),
        _ => None,
    });
    let (item, number, size, packets) = drawn.unwrap();
    assert_eq!((item, number, size), (1, 7, 320));
    assert!(packets[0].key && packets.last().unwrap().present <= ms(2000));
    let drawn = |number| Note::Drawn {
        item,
        number,
        picture: Some((
            Shape {
                width: 1,
                height: 1,
            },
            vec![7; 4],
        )),
    };
    // Kotlin hears of it once, and only if it still waits.
    for (number, count) in [(6, 0), (7, 1), (7, 1)] {
        desk.engine.hear(drawn(number), desk.moment());
        desk.settle();
        assert_eq!(desk.heard(1, 12).len(), count, "{number}");
    }
    desk.send(preview(8, Some(ms(3000))));
    desk.send(preview(9, None));
    desk.engine.hear(drawn(8), desk.moment());
    desk.settle();
    assert_eq!(desk.heard(1, 12).len(), 1);
    let last = desk
        .acts
        .iter()
        .rfind(|act| matches!(act, Act::Draw { .. }));
    assert!(matches!(last, Some(Act::Draw { packets, .. }) if packets.is_empty()));
}

#[test]
fn whoever_steps_sees_one_picture_after_the_other() {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(opening(1, "file:///Clip.mp4"))));
    let mut last = desk.position();
    for number in 2..6 {
        let forward = true;
        desk.send(Command::Step { number, forward });
        desk.run(100);
        assert!(desk.is_ready(1, number), "{number}");
        let step = desk.position() - last;
        assert!(step > ms(10) && step < ms(60), "{step:?}");
        last = desk.position();
    }
    let forward = false;
    desk.send(Command::Step { number: 6, forward });
    desk.run(300);
    assert!(desk.is_ready(1, 6));
    assert!(desk.position() < last);
}

#[test]
fn a_viewer_brings_a_file_with_subtitles_while_the_film_plays() {
    let text = "1\n00:00:00,000 --> 00:00:09,000\nHallo\n";
    let address = "https://example.com/mine.srt";
    let script = Script {
        address: address.to_owned(),
        ..Script::default()
    };
    let choice = |place| Command::Subtitles {
        choice: Some(Some(place)),
        second: None,
        delay: Time::ZERO,
    };
    let mut desk = Desk::new();
    desk.files.insert(address.to_owned(), text.into());
    // It can come before anybody knows what is in the film.
    desk.is_offline = true;
    desk.send(Command::Open(Box::new(Opening {
        plays: true,
        ..opening(1, "file:///Tracks.mkv")
    })));
    desk.send(Command::Script(script.clone()));
    assert_eq!(desk.heard(1, FILM_OFFER).len(), 0);
    desk.is_offline = false;
    desk.run(500);
    assert_eq!(desk.heard(1, FILM_OFFER).len(), 1);
    desk.send(choice(1));
    assert_eq!(desk.texts(1).last(), Some(&Some(1)));
    // Or later. Then Kotlin hears again what there is, and playback goes on.
    let (flushes, position) = (desk.flushes, desk.position());
    desk.send(Command::Script(Script {
        address: "https://example.com/nothing.srt".to_owned(),
        ..script
    }));
    let offers = desk.heard(1, FILM_OFFER);
    assert_eq!(offers.len(), 2);
    assert!(offers[1].len() > offers[0].len());
    // The one that is on stays on.
    assert_eq!(desk.texts(1).last(), Some(&Some(1)));
    desk.run(100);
    let cues = String::from_utf8_lossy(desk.heard(1, 7).last().unwrap()).into_owned();
    assert!(cues.contains("Hallo"), "{cues}");
    desk.send(choice(2));
    let useless = desk.heard(1, 18);
    assert_eq!((useless.len(), useless[0][0]), (1, 1));
    // Nobody is left with a choice that shows nothing, but it can be made once more.
    assert_eq!(desk.texts(1).last(), Some(&None));
    desk.send(choice(2));
    assert_eq!(desk.heard(1, 18).len(), 2);
    assert_eq!(desk.texts(1).last(), Some(&None));
    desk.run(100);
    assert!(desk.position() > position + ms(150));
    assert_eq!(desk.flushes, flushes);
    assert_eq!(desk.statuses(1).last(), Some(&(1, PLAYING)));
}

#[test]
fn an_item_begins_with_the_first_picture_or_sound_that_is_there() {
    let begun = |desk: &Desk| -> Vec<Time> {
        let begun = desk.heard(1, 19).into_iter();
        begun.map(|it| nanos(it.try_into().unwrap())).collect()
    };
    let open = |plays| {
        Command::Open(Box::new(Opening {
            plays,
            ..opening(1, "file:///Clip.mp4")
        }))
    };
    // The picture is there before anybody wants to play.
    let mut desk = Desk::new();
    desk.is_blind = true;
    desk.send(open(false));
    desk.run(200);
    assert_eq!(begun(&desk), []);
    desk.is_blind = false;
    desk.show(Lane::Sound, Message::Dry { ended: false });
    desk.run(20);
    assert_eq!(begun(&desk), [Time::ZERO]);
    desk.send(Command::Play);
    desk.run(1000);
    assert_eq!(begun(&desk).len(), 1);
    // Whoever comes back from the end begins once more, and a seek alone is no beginning.
    desk.run(20_000);
    assert_eq!(desk.statuses(1).last(), Some(&(1, ENDED)));
    assert_eq!(begun(&desk).len(), 1);
    for number in [2, 3] {
        let to = ms(100);
        desk.send(Command::Seek { number, to });
        desk.run(500);
        assert_eq!(begun(&desk).len(), 2);
    }
    // Without a window, everything can be loaded long before the sound comes out.
    let mut desk = Desk::new();
    desk.engine.hear(Note::Window(false), desk.moment());
    desk.is_blind = true;
    desk.send(open(false));
    desk.run(500);
    assert!(desk.is_ready(1, 1));
    assert_eq!(begun(&desk), []);
    desk.send(Command::Play);
    let start = desk.now;
    while begun(&desk).is_empty() {
        desk.run(10);
        assert!(desk.now < start + Duration::from_millis(400));
    }
    // It says how long ago that was.
    let since = Time::from(desk.now - start);
    assert!(
        begun(&desk)[0].is_near(since, ms(1)),
        "{:?} {since:?}",
        begun(&desk)
    );
}
