use super::{
    device::{Decoder, Device},
    download::{Answer, Origin, Question, Step},
    *,
};
use std::{sync::Arc, time::Duration};
use xvp_core::{
    adaptive::Resource,
    breaks::Ad,
    captions::{Cue, Direction, Placement, Region, StyleRun, pictures::Pictures},
    client_data::ClientData,
    download::{self, Found, Purpose},
    engine::{
        DateRange, Error, Failure, Making, Missing, Preferences, Quality, SessionData, SessionFile,
        Subtitle,
    },
    file::Chapter,
};
use xvp_native::playback::{
    Cause, Event, Fetch, Kind, Lane, News, Offer, Order, Piece, Player, Preview, Reason, Source,
    Status,
};

/// What both sides know as bytes. Kotlin tests itself with the same file.
const SAMPLES: &str = include_str!("../../samples/messages.txt");

fn sample(name: &str) -> Vec<u8> {
    let line = SAMPLES
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("no sample has the name {name}"));
    let digits: Vec<_> = line.bytes().filter(|byte| *byte != b' ').collect();
    let (pairs, _) = digits.as_chunks::<2>();
    let digit = |byte: u8| char::from(byte).to_digit(16).unwrap() as u8;
    pairs
        .iter()
        .map(|[high, low]| digit(*high) << 4 | digit(*low))
        .collect()
}

#[track_caller]
fn tells(name: &str, message: &Message<'_>) {
    let bytes = message.write(3);
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    assert!(bytes == sample(name), "{name} {hex}");
}

#[track_caller]
fn news(name: &str, news: News) {
    let news = &news;
    tells(name, &Message::News { news, number: 9 });
}

#[track_caller]
fn hears(name: &str, command: Command) {
    let bytes = sample(name);
    assert_eq!(Command::read(&bytes), Some(command), "{name}");
    for end in 0..bytes.len() {
        assert_eq!(Command::read(&bytes[..end]), None, "{end} bytes of {name}");
    }
}

#[test]
fn an_inline_color_keeps_the_opacity_of_the_line() {
    let cues = xvp_core::captions::parse(
        r"[V4+ Styles]
Format: Name, PrimaryColour
Style: Main,&H80FFFFFF
[Events]
Dialogue: 0,0:00:00.00,0:00:01.00,Main,,0,0,0,,One {\c&H563412&}two",
    )
    .unwrap();
    assert_eq!(cues[0].appearance.as_ref().unwrap().rgba, 0xffff_ff7f);
    assert_eq!(cues[0].styles[0].color, Some(0x123456));
    let message = Message::Cues {
        first: &cues,
        second: &[],
        drawn: &Drawn::default(),
    };
    let argb = 0x7f12_3456_u32.to_le_bytes();
    assert!(message.write(3).windows(4).any(|color| color == argb));
}

#[test]
fn a_sampled_line_sends_its_effects_with_the_visible_text() {
    let lines = xvp_core::captions::parse(
        r"[Script Info]
PlayResX: 200
PlayResY: 100
[V4+ Styles]
Format: Name, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Outline, Shadow
Style: Main,20,&H00FFFFFF,&H000000FF,&H00000000,&H0000FF00,2,3
[Events]
Dialogue: 0,0:00:00.00,0:00:02.00,Main,,0,0,0,,{\fad(2000,0)\fscx125\fscy90\frz12\kf200}Hi",
    )
    .unwrap();
    let cue = lines[0].sample(1.);
    let frame = cue.appearance.as_ref().unwrap().sampled().unwrap();
    assert_eq!((frame.opacity, frame.rotation), (0.5, 12.));
    assert_eq!(frame.karaoke[0].progress, 0.5);
    tells(
        "cues-karaoke",
        &Message::Cues {
            first: &[],
            second: &[cue],
            drawn: &Drawn::default(),
        },
    );
}

#[test]
fn a_picture_and_styled_second_language_travel_together() {
    let first = xvp_core::captions::parse(
        r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" s:extent="4px 4px"><head><layout>
        <region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/>
        </layout></head><body><div region="r" begin="1s" end="3s">
        <image type="image/png" s:extent="1px 1px" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="/>
        </div></body></tt>"#,
    )
    .unwrap();
    let second = xvp_core::captions::parse(
        r"[V4+ Styles]
Format: Name, Fontname, PrimaryColour, Bold
Style: Main,Page,&H80FFFFFF,-1
[Events]
Dialogue: 0,0:00:01.00,0:00:03.00,Main,,0,0,0,,{\c&HFFFFFF&}One {\c&H563412&}two",
    )
    .unwrap();
    let mut drawn = Drawn::default();
    drawn.renew(first.iter().chain(&second));
    tells(
        "cues-png-text",
        &Message::Cues {
            first: &first,
            second: &second,
            drawn: &drawn,
        },
    );
    // The second language on its own must not replace the first.
    let news = &News::SecondCues(second);
    assert!(Message::News { news, number: 9 }.write(3).is_empty());
}

#[test]
fn only_a_recognized_font_reaches_android() {
    // A name table with one Windows Unicode family name.
    let bytes = b"OTTO\0\x01\0\x10\0\0\0\0name\0\0\0\0\0\0\0\x1c\0\0\0\x1a\
        \0\0\0\x01\0\x12\0\x03\0\x01\x04\x09\0\x01\0\x08\0\0\0P\0a\0g\0e";
    news("font", News::Font(piece(bytes)));
    news("font-damaged", News::Font(piece(&bytes[..bytes.len() - 1])));
}

/// A subtitle of a disc: a line of so many white pixels, half of which one can look through.
fn sign(width: u8) -> Vec<Cue> {
    let state = [0x16, 0, 19, 7, 128, 4, 56, 0x10, 0, 0, 0x80, 0, 0, 1];
    let place = [0, 0, 0, 0, 0, 192, 3, 132];
    let color = [0x14, 0, 7, 0, 0, 1, 235, 128, 128, 128];
    let object = [0x15, 0, 17, 0, 0, 0, 0xc0, 0, 0, 10, 0, width, 0, 1];
    let line = [0, 0x80 | width, 1, 0, 0, 0, 0x80, 0, 0];
    let packet = [&state[..], &place, &color, &object, &line].concat();
    let track = crate::track::tests::song("hdmv_pgs_subtitle", &[]);
    let mut cues = Vec::new();
    let mut reader = Pictures::new(&track, None).unwrap();
    let (start, lasts) = (Time::from_millis(1_000), Time::from_millis(2_000));
    assert!(reader.read(&packet, start, lasts, &mut cues));
    cues
}

#[test]
fn the_pixels_of_a_subtitle_travel_once() {
    let mut drawn = Drawn::default();
    let mut tell = |name: &str, cues: &[&[Cue]]| {
        let cues = cues.concat();
        drawn.renew(cues.iter());
        let (first, second, drawn) = (&cues[..], &[][..], &drawn);
        tells(
            name,
            &Message::Cues {
                first,
                second,
                drawn,
            },
        );
    };
    let (one, two) = (sign(3), sign(4));
    tell("cues-drawn", &[&one]);
    // The first one stays, and a second one comes.
    tell("cues-drawn-more", &[&one, &two]);
    tell("cues-none", &[]);
}

fn script() -> Script {
    Script {
        address: "https://example.com/a.srt".into(),
        label: "Kommentar".into(),
        language: "de".into(),
        forced: false,
        captions: true,
    }
}

fn piece(bytes: &[u8]) -> Piece {
    Piece {
        whole: Arc::new(bytes.to_vec()),
        offset: 0,
        size: bytes.len(),
    }
}

#[test]
fn times_survive_the_way_to_kotlin_and_back() {
    let odd = Time::from_units(1);
    for units in [0, 1, 2, 441, 705_599_999, -1, -352_800_001, i64::MAX / 2] {
        let time = Time::from_units(units);
        assert_eq!(super::time(nanos(time)), time);
    }
    assert_eq!(nanos(odd), 1);
    assert_eq!(nanos(Time::from_millis(-1500)), -1_500_000_000);
    assert_eq!(super::time(1_500_000_000), Time::from_millis(1500));
    assert_eq!(super::time(i64::MAX).units(), 6_508_011_309_204_729_809);
}

#[test]
fn kotlin_can_say_everything() {
    let wishes = Wishes {
        languages: vec!["de-CH".into(), "en".into()],
        description: Some(true),
        subtitles: Subtitles {
            languages: vec!["de".into()],
            always: true,
            forced_only: false,
            captions: true,
        },
        height: Some(1080),
        bitrate: Some(5_000_000_000),
        high_dynamic_range: true,
        surface: Some((2400, 1080)),
        distance: Some(Time::from_millis(3_500)),
        history: 25,
        software: false,
        matches_rate: true,
    };
    let opening = Opening {
        item: 3,
        address: Address {
            text: "https://example.com/ä.m3u8".into(),
            file: None,
        },
        backups: vec!["https://example.org/a.m3u8".into()],
        kind: Some(Kind::Stream),
        start: Some(Time::from_millis(90_000)),
        end: Some(Time::from_millis(150_000)),
        date: Time::from_millis(1_800_000_000_000),
        client_data: Some(ClientData {
            content: "a".into(),
            session: "b".into(),
            headers: true,
        }),
        breaks: true,
        embedded_fonts: false,
        plays: false,
        rate: 1.25,
        scripts: vec![script(), Script::default()],
        wishes: wishes.clone(),
    };
    hears("open", Command::Open(Box::new(opening)));
    let file = Opening {
        item: 4,
        address: Address {
            text: "content://media/7".into(),
            file: Some(File {
                descriptor: 77,
                offset: 512,
                length: 4096,
            }),
        },
        backups: Vec::new(),
        kind: None,
        start: None,
        end: None,
        date: Time::ZERO,
        client_data: None,
        breaks: false,
        embedded_fonts: false,
        plays: true,
        rate: 1.,
        scripts: Vec::new(),
        wishes: Wishes::default(),
    };
    hears("open-file", Command::Open(Box::new(file.clone())));
    let mut trusted = file.clone();
    trusted.embedded_fonts = true;
    trusted.breaks = true;
    hears("open-font", Command::Open(Box::new(trusted)));
    let mut unknown = sample("open-font");
    let ordinary = sample("open-file");
    let option = unknown
        .iter()
        .zip(ordinary)
        .position(|(&a, b)| a != b)
        .unwrap();
    unknown[option] |= 4;
    assert_eq!(Command::read(&unknown), None);
    hears("prepare", Command::Prepare(Some(Box::new(file))));
    hears("prepare-nothing", Command::Prepare(None));
    hears("follow", Command::Follow { item: 3, number: 9 });
    hears("close", Command::Close);
    hears("play", Command::Play);
    hears("pause", Command::Pause);
    let to = Time::from_millis(12_345);
    hears("seek", Command::Seek { number: 9, to });
    let forward = true;
    hears("step", Command::Step { number: 9, forward });
    hears("rate", Command::Rate(1.5));
    let lane = Lane::Picture;
    let choice = Some(2);
    hears("select", Command::Select { lane, choice });
    let lane = Lane::Sound;
    let choice = None;
    hears("select-auto", Command::Select { lane, choice });
    let subtitles = |choice, second, delay| Command::Subtitles {
        choice,
        second,
        delay: Time::from_millis(delay),
    };
    hears("subtitles", subtitles(Some(Some(1)), Some(4), -250));
    hears("subtitles-off", subtitles(Some(None), None, 0));
    hears("subtitles-auto", subtitles(None, None, 0));
    let range = (Time::from_millis(1_000), to);
    hears("repeat", Command::Repeat(Some(range)));
    hears("repeat-over", Command::Repeat(None));
    hears("sound-delay", Command::SoundDelay(Time::from_millis(-120)));
    hears("script", Command::Script(script()));
    hears("prefer", Command::Prefer(wishes));
    let preview = |at, size| Command::Preview {
        number: 11,
        at,
        size,
    };
    hears("preview", preview(Some(to), 512));
    hears("preview-over", preview(None, 0));
    hears("skip", Command::Skip);
    hears("volume", Command::Volume(0.5));
    let effects = Effects {
        pitch: -2.5,
        gains: vec![6., 0., -12.],
    };
    hears("effects", Command::Effects(effects));
    hears("online", Command::Online(true));
    hears("rest", Command::Rest);
    let reply = Reply {
        status: 206,
        length: Some(5_000_000_000),
        range: Some("bytes 0-1/2".into()),
        version: Some("\"x\"".into()),
        date: None,
        wait: Some(Duration::from_secs(2)),
        address: "https://example.com/b".into(),
        station: Some("Radio".into()),
        interval: Some(16_000),
        nearby: true,
    };
    let (item, id) = (3, 8);
    hears("responded", Command::Responded { item, id, reply });
    hears("finished", Command::Finished { item, id });
    let cause = Cause::Timeout;
    hears("broke", Command::Broke { item, id, cause });
}

#[test]
fn nonsense_is_no_command() {
    assert_eq!(Command::read(&[]), None);
    assert_eq!(Command::read(&[0]), None);
    // More bytes than the message has.
    assert_eq!(Command::read(&[2, 0]), None);
    // A list that says it has two thousand million texts.
    let mut open = sample("open-file");
    // It stands behind the kind, the item, the address and the file.
    let count = 1 + 4 + 4 + 17 + 1 + 4 + 8 + 8;
    open[count..count + 4].copy_from_slice(&i32::MAX.to_le_bytes());
    assert_eq!(Command::read(&open), None);
}

#[test]
fn kotlin_can_describe_the_device() {
    let video = Decoder {
        name: "c2.vendor.hevc.decoder".into(),
        mime: "video/hevc".into(),
        is_software: false,
        is_adaptive: true,
        size: (8192, 4320),
        profiles: vec![(1, 0x100_0000), (2, 0x40_0000)],
    };
    let sound = Decoder {
        name: "c2.android.aac.decoder".into(),
        mime: "audio/mp4a-latm".into(),
        is_software: true,
        ..Decoder::default()
    };
    let device = Device {
        level: 37,
        names: ["google", "pixel 10", "frankel"].map(String::from),
        offset: -1_000_000,
        decoders: vec![video, sound],
    };
    let bytes = sample("device");
    assert_eq!(Device::read(&bytes), Some(device));
    for end in 0..bytes.len() {
        assert_eq!(Device::read(&bytes[..end]), None, "{end}");
    }
}

/// Something that the engine wants to have. Nobody else can make one.
fn fetch() -> Fetch {
    let source = Source {
        address: "https://example.com/a.mp4".into(),
        ..Source::default()
    };
    let mut player = Player::new(source, Preferences::default());
    player.handle(Event::Tick, Duration::ZERO, Time::ZERO);
    let orders = std::iter::from_fn(|| player.poll());
    let fetches = orders.filter_map(|order| match order {
        Order::Fetch(fetch) => Some(fetch),
        _ => None,
    });
    fetches.last().expect("a film begins with a download")
}

#[test]
fn rust_can_ask_for_every_download() {
    let mut part = fetch();
    part.id = 8;
    part.range = Some((5_000_000_000, 5_000_000_099));
    part.header = false;
    part.reason = Reason::Media;
    part.fresh = true;
    part.anonymous = false;
    part.patience = Some(Duration::from_secs(8));
    part.headers = vec![("CMCD-Object", "br=800".into())];
    tells("fetch", &Message::Fetch(&part));
    let mut all = fetch();
    all.id = 8;
    all.range = None;
    all.header = true;
    all.reason = Reason::Service;
    all.fresh = false;
    all.anonymous = true;
    all.patience = None;
    all.headers = Vec::new();
    tells("fetch-all", &Message::Fetch(&all));
    let address = "https://example.com/a.srt";
    tells("fetch-script", &Message::Script { id: 8, address });
}

#[test]
fn rust_can_say_everything() {
    tells("cancel", &Message::Cancel(8));
    news("status", News::Status(Status::Playing));
    let attempt = 2;
    news(
        "status-reconnecting",
        News::Status(Status::Reconnecting { attempt }),
    );
    let timeline = News::Timeline {
        start: Time::from_millis(-1_000),
        end: Time::from_millis(60_000),
        live: true,
        distance: Time::from_millis(6_000),
    };
    news("timeline", timeline);
    let mut quality = Quality {
        bandwidth: 5_000_000_000,
        mime: "video/mp4; codecs=\"hvc1\"".into(),
        label: "1080p".into(),
        // The media does not know it.
        language: "und".into(),
        description: false,
        making: Default::default(),
        formats: Default::default(),
        shape: Default::default(),
        captions: None,
    };
    quality.formats.video_range = Some("PQ");
    quality.shape.size = Some((1920, 1080));
    quality.shape.pace = Some(23_976);
    let mut sound = Quality {
        bandwidth: 0,
        mime: String::new(),
        label: "Kommentar".into(),
        // As files write it.
        language: "ger".into(),
        description: true,
        making: Making {
            generated: true,
            translated: false,
        },
        formats: Default::default(),
        shape: Default::default(),
        captions: None,
    };
    sound.shape.channels = Some(6);
    let subtitle = Subtitle {
        label: String::new(),
        language: "en".into(),
        codec: "webvtt",
        forced: true,
        making: Making {
            generated: false,
            translated: true,
        },
        captions: false,
        inside: None,
    };
    let missing = Quality {
        mime: "audio/mp4; codecs=\"dts\"".into(),
        language: "eng".into(),
        ..Quality::default()
    };
    let offer = Offer {
        pictures: vec![quality],
        sounds: vec![sound],
        subtitles: vec![subtitle],
        two_subtitles: false,
        missing: vec![missing],
    };
    tells("offer", &Message::Offer(&offer, &[script()]));
    let film = Offer {
        two_subtitles: true,
        ..offer.clone()
    };
    let mut expected = Message::Offer(&offer, &[script()]).write(3);
    expected[0] = 30;
    assert_eq!(Message::Offer(&film, &[script()]).write(3), expected);
    let (lane, choice) = (Lane::Sound, 4);
    news("chosen", News::Chosen { lane, choice });
    let placed = Cue {
        start: 1.5,
        end: f64::INFINITY,
        text: "Hällo\nyou".into(),
        styles: vec![StyleRun {
            start: 0,
            end: 5,
            color: None,
            flags: 3,
        }],
        placement: Some(Placement {
            x: 0.5,
            y: 0.25,
            anchor_x: 0.5,
            anchor_y: 1.,
            line: Some(-2),
            size: None,
            align: 0.,
            physical: true,
            logical_anchor: false,
            direction: Direction::Right,
            region: Some(Region {
                index: 1,
                lines: 3,
                scroll_up: true,
            }),
        }),
        picture: None,
        appearance: None,
    };
    let plain = Cue {
        start: 0.,
        end: 2.,
        text: "a".into(),
        styles: Vec::new(),
        placement: None,
        picture: None,
        appearance: None,
    };
    let (first, second) = (&[placed][..], &[plain][..]);
    let drawn = &Drawn::default();
    tells(
        "cues",
        &Message::Cues {
            first,
            second,
            drawn,
        },
    );
    let date = Time::from_millis(1_800_000_000_000);
    news("date", News::Date(Some(date)));
    news("date-unknown", News::Date(None));
    let range = DateRange {
        id: "ad-1".into(),
        class: "com.example".into(),
        start: date,
        duration: Some(Time::from_millis(30_000)),
        attributes: "X-ID=\"1\"".into(),
    };
    let start = Time::from_millis(12_345);
    news("range", News::Range { start, range });
    let message = xvp_core::engine::Message {
        start,
        duration: Some(Time::from_millis(30_000)),
        scheme: "urn:scte:scte35:2014:xml+bin".into(),
        value: "1".into(),
        // Kotlin has no number of this size without a sign.
        id: u32::MAX,
        data: vec![0xfc, 0x30],
        title: None,
    };
    news("message", News::Message(message));
    let file = SessionFile {
        address: "https://example.com/cast.json".into(),
        raw: false,
    };
    let data = |id: &str, language: &str, value: &str, file| SessionData {
        id: id.into(),
        language: language.into(),
        value: value.into(),
        file,
    };
    let data = vec![
        data("com.example.title", "de", "Nacht", None),
        data("com.example.cast", "", "", Some(file)),
    ];
    news("session-data", News::SessionData(data));
    let about = News::About {
        tags: vec![("title", "Clip".into())],
        chapters: vec![Chapter {
            start: 0.,
            end: 1.5,
            title: "One".into(),
        }],
    };
    news("about", about);
    news("cover", News::Cover(piece(&[1, 2, 3])));
    let cell = Preview::Cell {
        image: piece(&[4, 5]),
        column: 1,
        row: 2,
        columns: 10,
        rows: 20,
    };
    let number = 11;
    let picture = Some(Small::Image(&cell));
    tells("small-image", &Message::Preview { number, picture });
    let picture = Some(Small::Pixels {
        shape: Shape {
            width: 2,
            height: 1,
        },
        pixels: &[1, 2, 3, 255, 4, 5, 6, 255],
    });
    tells("small-pixels", &Message::Preview { number, picture });
    let picture = None;
    tells("small-none", &Message::Preview { number, picture });
    let ad = Ad {
        id: "a".into(),
        index: 1,
        count: 3,
        skippable: true,
        offered: false,
    };
    tells("ad", &Message::Ad(Some((&ad, None))));
    let length = Some(Time::from_millis(30_000));
    tells("ad-length", &Message::Ad(Some((&ad, length))));
    tells("ad-over", &Message::Ad(None));
    news("lost", News::Lost(Error::Network));
    let wait = Duration::from_secs(30);
    news("failed", News::Failed(Error::Busy { status: 503, wait }));
    let missing = Missing::Decoder(vec!["video/x".into(), "video/y".into()]);
    news(
        "failed-unsupported",
        News::Failed(Error::Unsupported(missing)),
    );
    let declined = Message::Declined {
        number: 9,
        reason: "a codec",
        missing: &["video/x".into(), "audio/y".into()],
        needs_ffmpeg: true,
    };
    tells("declined", &declined);
    tells("subtitles-on", &Message::Subtitles(Some(1)));
    tells("subtitles-none", &Message::Subtitles(None));
    tells("ready", &Message::Ready(9));
    tells("begun", &Message::Begun(Duration::from_millis(40)));
    tells("followed", &Message::Followed { number: 9, next: 8 });
    tells(
        "useless",
        &Message::Useless {
            script: 1,
            error: &Error::Http(404),
        },
    );
    let shape = Shape {
        width: 1920,
        height: 804,
    };
    tells("picture", &Message::Picture(shape));
    let name = "c2.android.avc.decoder";
    tells("decoder", &Message::Decoder { lane, name });
    let detail = "-10000";
    tells("recovered", &Message::Recovered { name, detail });
    tells("mute", &Message::Mute("dts"));
    tells("broken", &Message::Broken { name, detail });
    tells("mistake", &Message::Mistake("a"));
}

#[test]
fn kotlin_can_open_a_download() {
    let new = |address: &str, wishes| Origin::New {
        address: address.into(),
        wishes,
    };
    let wishes = download::Wishes {
        max_height: Some(720),
        audio: vec!["de".into()],
        subtitles: vec!["en".into(), "fr".into()],
        ..download::Wishes::default()
    };
    let state = || vec![1, 255];
    for (name, origin) in [
        ("load-new", new("https://example.com/ä.m3u8", wishes)),
        ("load-new-all", new("a.mp4", download::Wishes::default())),
        ("load-state", Origin::State(state())),
        ("load-complete", Origin::Complete(state())),
    ] {
        let bytes = sample(name);
        assert_eq!(Origin::read(&bytes), Some(origin), "{name}");
        for end in 0..bytes.len() {
            assert_eq!(Origin::read(&bytes[..end]), None, "{end} bytes of {name}");
        }
    }
}

#[test]
fn kotlin_can_ask_a_download() {
    const LARGE: u64 = 5_000_000_000;
    let name = || "video.mp4".to_owned();
    let address = || "https://example.com/b".to_owned();
    let failed = |failure| Question::Failed {
        name: "a".into(),
        failure,
        now: Duration::from_secs(1),
    };
    let find = |first, last| Question::Find {
        address: address(),
        first,
        last,
    };
    for (sent, question) in [
        (
            "load-found",
            Question::Found {
                name: name(),
                bytes: LARGE,
            },
        ),
        ("load-renew", Question::Renew(address())),
        ("load-next", Question::Next(Duration::from_secs(90))),
        (
            "load-received",
            Question::Received {
                name: "manifest.0".into(),
                body: b"#EXTM3U".into(),
                address: address(),
                total: Some(7),
            },
        ),
        (
            "load-stored",
            Question::Stored {
                name: name(),
                bytes: LARGE,
                total: None,
            },
        ),
        ("load-lost", failed(Failure::Lost)),
        ("load-timeout", failed(Failure::Timeout)),
        ("load-status", failed(Failure::Status(404))),
        (
            "load-busy",
            failed(Failure::Busy {
                status: 503,
                wait: Duration::from_secs(5),
            }),
        ),
        ("load-refused", failed(Failure::Refused)),
        ("load-damaged", failed(Failure::Damaged)),
        (
            "load-progress",
            Question::Progress {
                arriving: 1000,
                free: LARGE,
            },
        ),
        ("load-find", find(5, Some(LARGE))),
        ("load-find-rest", find(0, None)),
    ] {
        let bytes = sample(sent);
        assert_eq!(Question::read(&bytes), Some(question), "{sent}");
        for end in 0..bytes.len() {
            assert_eq!(Question::read(&bytes[..end]), None, "{end} bytes of {sent}");
        }
    }
}

#[test]
fn a_download_can_answer_everything() {
    const LARGE: u64 = 5_000_000_000;
    let fetch = |name: &str, range, purpose| download::Fetch {
        name: name.into(),
        from: Resource {
            path: "https://example.com/b".into(),
            range,
        },
        purpose,
    };
    let progress = |bytes, total, fraction| download::Progress {
        bytes,
        total,
        is_exact: true,
        fraction,
    };
    let part = |name: &str, first, last| download::Part {
        name: name.into(),
        first,
        last,
    };
    let steps = [
        ("step-wait", Step::Wait(None)),
        ("step-wait-until", Step::Wait(Some(Duration::from_secs(2)))),
        ("step-complete", Step::Complete),
        (
            "step-read",
            Step::Read(fetch("manifest.0", None, Purpose::Manifest)),
        ),
        (
            "step-store",
            Step::Store(fetch("video.mp4", Some((16, LARGE)), Purpose::Media)),
        ),
        (
            "step-store-key",
            Step::Store(fetch("key.bin", None, Purpose::Key)),
        ),
        (
            "step-store-subtitles",
            Step::Store(fetch("text.vtt", None, Purpose::Subtitles)),
        ),
        (
            "step-store-preview",
            Step::Store(fetch("preview.jpg", None, Purpose::Preview)),
        ),
        (
            "step-write",
            Step::Write {
                name: "download.xvp".into(),
                body: vec![1, 255],
            },
        ),
        ("step-delete", Step::Delete("video.mp4".into())),
        ("step-stop", Step::Stop(download::Error::Live)),
        ("step-stop-http", Step::Stop(Error::Http(404).into())),
    ];
    let steps = steps.map(|(name, step)| (name, Answer::Step(step)));
    let others = [
        (
            "progress",
            Answer::Progress(progress(1000, Some(LARGE), 0.25), true),
        ),
        (
            "progress-new",
            Answer::Progress(progress(0, None, 0.), false),
        ),
        (
            "parts",
            Answer::Found(Found {
                total: LARGE,
                parts: vec![part("a.mp4", 5, 9), part("b.mp4", 0, 3)],
            }),
        ),
        (
            "parts-none",
            Answer::Found(Found {
                total: 16,
                parts: Vec::new(),
            }),
        ),
    ];
    for (name, answer) in steps.into_iter().chain(others) {
        assert_eq!(answer.write(), sample(name), "{name}");
    }
    assert_eq!(Answer::Heard.write(), []);
}
