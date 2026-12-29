//! Every reader in the core, and what it may never return.

use crate::change::{Random, damage};
use std::time::Duration;
use xvp_core::{
    adaptive::{MAX_SEGMENTS, cmaf, dash, events, hls, smooth},
    captions::{self, Cue, broadcast, segment},
    file,
    fragment::{self, Header},
    icy, mp4_timing,
    playlist::Playlist,
    time::{Time, Timescale},
    transmux,
};

macro_rules! samples {
    ($($name:literal),+ $(,)?) => {
        &[$(include_bytes!(concat!("samples/", $name))),+]
    };
}

pub const HLS: &[&[u8]] = samples!["live.m3u8", "master.m3u8", "locked.m3u8"];
pub const DASH: &[&[u8]] = samples!["live.mpd", "files.mpd"];
pub const SMOOTH: &[&[u8]] = samples!["smooth.xml"];
const CHANNELS: &[&[u8]] = samples![
    "channels.m3u",
    "channels.pls",
    "channels.asx",
    "channels.xspf"
];
pub const SUBTITLES: &[&[u8]] = samples![
    "subtitles.srt",
    "subtitles.vtt",
    "subtitles.ass",
    "subtitles.ttml",
    "subtitles.smi",
    "subtitles.sub",
    "subtitles.scc",
    "subtitles.mpl",
    "subtitles.sbv",
    "subtitles.aqt",
];
const FILM: &[u8] = include_bytes!("samples/film.mp4");
const RECORDING: &[u8] = include_bytes!("samples/recording.mkv");
/// One with the old index, and one that goes on beyond what that can reach.
const ARCHIVES: &[&[u8]] = samples!["old.avi", "long.avi"];
const TAGS: &[u8] = include_bytes!("samples/recording.flv");
/// Files that are nothing but frames of sound in a row.
const SONGS: &[&[u8]] = samples![
    "song.mp3",
    "song.aac",
    "song.ac3",
    "song.eac3",
    "speech.amr",
];
/// Files with nothing but sound: packets of one length, MP3, and two that name their parts.
const SOUNDS: &[&[u8]] = samples!["blocks.wav", "frames.wav", "sound.aiff", "sound.flac"];
/// Pictures with sound, and one song after the other.
const PAGES: &[&[u8]] = samples!["film.ogg", "songs.ogg"];
const PIECES: &[u8] = include_bytes!("samples/pieces.mp4");
const TEXT: &[u8] = include_bytes!("samples/subtitles.mp4");
const BROADCAST: &[u8] = include_bytes!("samples/broadcast.ts");
/// Pictures of MPEG-2 and two kinds of sound.
const DISC: &[u8] = include_bytes!("samples/disc.mpg");
/// Films with subtitles that are pictures.
const SIGNS: &[&[u8]] = samples!["signs.ts", "signs.m2ts", "signs.mpg"];

/// One of these samples with damage.
pub fn damaged(random: &mut Random, samples: &[&[u8]]) -> Vec<u8> {
    let (sample, other) = (*random.pick(samples), *random.pick(samples));
    damage(random, sample, other)
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// Where the first box with this name starts and ends.
pub fn section(data: &[u8], name: &[u8; 4]) -> std::ops::Range<usize> {
    let at = data.windows(4).position(|four| four == name).unwrap() - 4;
    let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
    at..at + size as usize
}

/// Cues that a player can show.
fn check(cues: &[Cue]) {
    for cue in cues {
        let finite = cue.start.is_finite() && cue.end.is_finite();
        assert!(finite && cue.start < cue.end, "{} {}", cue.start, cue.end);
    }
}

/// What a master playlist says besides its qualities, which goes to the application.
fn check_session(extras: &hls::Extras) {
    assert!(extras.data.len() <= 256);
    for data in &extras.data {
        assert!(!data.id.is_empty() && data.value.len() <= events::MAX_BODY);
        assert!(data.file.is_none() || data.value.is_empty());
    }
    for key in &extras.keys {
        if let hls::SessionKey::System(data) = key {
            assert_eq!(section(data, b"pssh"), 0..data.len());
            assert!(data.len() >= 32);
        }
    }
}

pub fn hls(random: &mut Random) {
    let list = text(&damaged(random, HLS));
    let variables = hls::Variables::default();
    if let Ok((list, _)) = hls::substitute(&list, "https://media.test/a?b=c", &variables) {
        for licences in [false, true] {
            if let Ok(hls::Manifest::Master(_, extras)) = hls::parse_with_keys(&list, licences) {
                check_session(&extras);
            }
        }
    }
    let _ = hls::complete(&list, &text(&damaged(random, HLS)));
}

/// What the segments of a manifest promise to the code that asks for them.
fn check_dash(manifest: &str, licences: bool, date: i64) {
    let Ok(mut film) = dash::parse_at(manifest, licences, |_| Some(Timescale::SECONDS.time(date)))
    else {
        return;
    };
    let _ = film.align_video_ladders();
    let mut events = 0;
    for period in &film.periods {
        assert!(period.events.is_sorted_by_key(|event| event.start));
        for event in &period.events {
            assert!(!event.scheme.is_empty() && event.data.len() <= events::MAX_BODY);
            assert!(period.end.is_none_or(|end| event.start <= end));
        }
        events += period.events.len();
    }
    assert!(events <= 1024);
    let sets = film.periods.iter();
    let sets = sets.flat_map(|p| [&p.video, &p.audio, &p.text, &p.images]);
    for index in sets.flatten().map(|rendition| &rendition.segments) {
        let count = index.len();
        assert!(count <= MAX_SEGMENTS);
        assert!(index.start(count).is_none() && index.get(count).is_err());
        for at in [0, 1, count / 2, count.saturating_sub(1)] {
            if let Ok(segment) = index.get(at) {
                assert_eq!(index.start(at), Some(segment.start));
                assert!(segment.duration > Time::ZERO);
            }
        }
    }
}

pub fn dash(random: &mut Random) {
    let manifest = text(&damaged(random, DASH));
    let _ = dash::clocks(&manifest);
    check_dash(&manifest, true, 1_700_000_000);
    check_dash(&manifest, false, 1_000);
}

pub fn smooth(random: &mut Random) {
    if let Ok(manifest) = smooth::manifest(damaged(random, SMOOTH)) {
        check_dash(&manifest, true, 1_000);
    }
    let path = "Q(300000)/F(video=20000000)";
    let _ = smooth::fragment(path, &damage(random, PIECES, TEXT));
}

pub fn channels(random: &mut Random) {
    let _ = Playlist::parse(&text(&damaged(random, CHANNELS)));
}

pub fn subtitles(random: &mut Random) {
    let script = text(&damaged(random, SUBTITLES));
    if let Some(cues) = captions::parse_styled(&script, Some(25.)) {
        for (cue, _) in cues {
            check(&[cue]);
        }
    }
    for ass in [false, true] {
        let _ = captions::styled_packet(&script, ass);
    }
    let _ = captions::ass::Script::parse(&script);
    let _ = captions::ass::font_family(&damaged(random, SUBTITLES));
}

pub fn subtitle_segments(random: &mut Random) {
    use segment::Format::{Hls, Stpp, Ttml, WebVtt, Wvtt};
    let piece = segment::Piece {
        format: *random.pick(&[Hls, WebVtt, Ttml, Wvtt, Stpp]),
        start: Time::from_millis(4_000),
        end: Time::from_millis(8_000),
        shift: Time::from_millis(random.below(20_000) as i64 - 10_000),
    };
    let split = section(TEXT, b"moov").end;
    let (setup, media) = match piece.format {
        Wvtt | Stpp => (
            damage(random, &TEXT[..split], PIECES),
            damage(random, &TEXT[split..], PIECES),
        ),
        _ => (Vec::new(), damaged(random, SUBTITLES)),
    };
    if let Ok(cues) = piece.read("text/1", &setup, &media) {
        check(&cues);
    }
}

pub fn teletext(random: &mut Random) {
    // Page 888 and a boxed row inside one DVB PES payload, in wire order.
    let mut page = vec![
        0x10, 3, 44, 0x20, 0xe4, 0xa8, 0xa8, 0x0b, 0x0b, 0xa8, 0x0b, 0xa8, 0x0b, 0xa8, 0xa8,
    ];
    page.resize(47, 4);
    page.extend_from_slice(&[3, 44, 0x21, 0xe4, 0x0b, 0xa8, 0xd0, 0xd0, 0x83, 0x51, 0x51]);
    page.resize(93, 4);
    let mut decoder = captions::teletext::Decoder::default();
    for at in 0..3 {
        if let Some(cue) = decoder.push(&damage(random, &page, TEXT), f64::from(at)) {
            check(&[cue]);
        }
    }
    if let Some(cue) = decoder.current(3.) {
        assert!(cue.text.len() <= 24 * (40 * 4 + 1));
        check(&[cue]);
    }
}

pub fn broadcast(random: &mut Random) {
    let services = ["CC1", "CC3", "SERVICE1"].map(broadcast::Service::parse);
    let group = broadcast::Group::new(0, services.into_iter().flatten());
    let mut captions = broadcast::Broadcast::default();
    let split = section(PIECES, b"moov").end;
    captions.init(&damage(random, &PIECES[..split], TEXT));
    for second in 0..3 {
        let start = f64::from(second);
        let interval = broadcast::Interval {
            group,
            epoch: random.below(2) as u64,
            start,
            end: start + 1.,
            offset: 0.,
            gap: random.once_in(4),
        };
        let (media, contained) = if random.once_in(2) {
            (damage(random, BROADCAST, PIECES), true)
        } else {
            (damage(random, &PIECES[split..], TEXT), false)
        };
        captions.append(interval, &media, contained);
    }
    let mut frame = broadcast::FrameCaptions::default();
    // Captions come in packets of three bytes.
    let packets: Vec<u8> = (0..30).map(|_| random.any() as u8).collect();
    frame.push(&packets);
    frame.take(|_, _| ());
    for service in services.into_iter().flatten() {
        check(&captions.cues(0, service));
    }
}

/// Open a file and follow its tracks as a host does, which reads what it is asked
/// for and nothing else.
fn follow(data: &[u8]) {
    let hosts: [fn(&mut file::Opening); 5] = [
        |_| (),
        |opening| opening.alone(),
        |opening| opening.equipped(),
        |opening| {
            opening.alone();
            opening.equipped();
        },
        |opening| {
            opening.alone();
            opening.equipped();
            opening.in_order();
        },
    ];
    for tell in hosts {
        let new = || {
            let mut opening = file::Opening::new(data.len() as u64);
            tell(&mut opening);
            opening
        };
        play(data, new(), usize::MAX);
        // A host goes on with the first bytes that are enough.
        let few = data.len().min(2_048);
        if new().enough(&data[..few]) {
            play(data, new(), few);
        }
    }
}

/// So many bytes arrive for the first read, if it does not ask for less.
fn play(data: &[u8], mut opening: file::Opening, first: usize) {
    let part = |offset: u64, count: usize| {
        let rest = data.get(offset as usize..);
        let part = rest.and_then(|rest| rest.get(..count));
        part.expect("a reader asks for bytes outside the file")
    };
    let mut step = opening.start();
    if let file::Step::Read { offset, count } = step {
        step = opening.provide(part(offset, count.min(first)));
    }
    let mut reads = 0..500;
    // One that plays already can still have more to tell.
    let mut files = Vec::new();
    loop {
        step = match step {
            file::Step::Read { offset, count } => opening.provide(part(offset, count)),
            file::Step::Done(file) => {
                files.extend(file);
                match opening.later() {
                    file::Step::Done(_) => break,
                    more => more,
                }
            }
        };
        assert!(reads.next().is_some(), "the header never ends");
    }
    for file in &files {
        play_file(data, file);
    }
}

fn play_file(data: &[u8], file: &file::File) {
    let part = |offset: u64, count: usize| {
        let rest = data.get(offset as usize..);
        let part = rest.and_then(|rest| rest.get(..count));
        part.expect("a reader asks for bytes outside the file")
    };
    // These have no list of their samples that could be wrong.
    if file.format().starts_with("mpeg") {
        return play_mixed(data, file);
    }
    for index in 0..file.about().tracks.len() {
        let Some(mut cursor) = file.seek(index, 0.7) else {
            continue;
        };
        for _ in 0..4_000 {
            match file.next(&mut cursor) {
                file::Step::Read { offset, count } => cursor.provide(part(offset, count)),
                file::Step::Done(Some(_)) => {}
                file::Step::Done(None) => break,
            }
        }
    }
}

/// Read a file without a list of its samples from several places to its end.
fn play_mixed(data: &[u8], file: &file::File) {
    let about = file.about();
    assert!(about.origin.is_finite() && about.duration > 0.);
    for (index, track) in about.tracks.iter().enumerate() {
        for part in [-1., 0., 0.4, 0.9, 3.] {
            let Some(mut cursor) = file.seek(index, about.origin + part * about.duration) else {
                break;
            };
            let (mut parts, mut steps, mut since) = (Vec::new(), 0..20_000, None);
            loop {
                assert!(steps.next().is_some(), "the track never ends");
                match file.next(&mut cursor) {
                    file::Step::Read { offset, count } => {
                        cursor.provide(&data[offset as usize..][..count]);
                    }
                    file::Step::Done(Some(sample)) => {
                        let (from, size) = (sample.offset, sample.size as usize);
                        assert!(size > 0 && since.is_none_or(|since| since <= from));
                        let changed = cursor.changed();
                        assert!(changed.is_none_or(|track| track.sample_rate > 0));
                        parts.push(&data[from as usize..][..size]);
                        if !sample.more {
                            let size = parts.iter().map(|part| part.len()).sum();
                            let whole = track.packing.unpack(parts.drain(..));
                            assert!(whole.is_none_or(|whole| whole.len() <= size));
                        }
                    }
                    file::Step::Done(None) => break,
                }
                // Once there is a sample, a host lets go of what lies in front of this.
                if since.is_some() || !parts.is_empty() {
                    since = cursor.pending().or(since);
                }
            }
            assert!(parts.is_empty(), "a packet without its end");
        }
    }
}

/// What broadcasts and discs store, for a host that has no other reader.
pub fn mixed(random: &mut Random) {
    let data = match random.below(5) {
        4 => damaged(random, SIGNS),
        0 => {
            // Behind each sector, some samples without compression.
            let sectors = DISC.chunks(2048).flat_map(|sector| [sector, SAMPLES]);
            damage(random, &sectors.collect::<Vec<_>>().concat(), PIECES)
        }
        1 => {
            let step = *random.pick(&[188, 192, 204]);
            let front = if step == 192 { 4 } else { 0 };
            let store = |packet: &[u8]| {
                let mut room = vec![0; step];
                room[front..front + 188].copy_from_slice(packet);
                room
            };
            let packets: Vec<u8> = BROADCAST.chunks(188).flat_map(store).collect();
            damage(random, &packets, PIECES)
        }
        2 => {
            // Two films with clocks of their own.
            let (one, other) = (damage(random, BROADCAST, DISC), BROADCAST);
            [&one[..], &damage(random, other, PIECES)].concat()
        }
        _ => {
            // Every other packet has the second picture alone, which lies in the last bytes.
            let mut all = vec![(0x1b, HALVES.to_vec(), 16), (0x24, NEWER.to_vec(), 8)];
            // Or it has AAC with another number of channels.
            let (kind, stereo) = &sounds()[0];
            let mut single = stereo.clone();
            for frame in single.chunks_mut(18) {
                frame[3] = 0x40;
            }
            all.push((*kind, [&stereo[..], &single].concat(), single.len()));
            all.extend(sounds().into_iter().map(|(kind, data)| (kind, data, 0)));
            let samples = [&[0, 0x40, 0x31, 0x40][..], &[0x5a; 0x40]].concat();
            all.push((0x80, samples.repeat(4), 0));
            let (kind, data, last) = random.pick(&all);
            let (first, second) = data.split_at(data.len() - last);
            let packets = (0..1 + random.below(40) as u64).map(|at| {
                let time = (1 << 33) - 90_000 + at * 7200;
                let data = if at % 2 == 1 && *last > 0 {
                    second
                } else {
                    first
                };
                let damaged = random.once_in(4);
                let data = if damaged {
                    damage(random, data, PIECES)
                } else {
                    data.to_vec()
                };
                (time % (1 << 33), data)
            });
            sent(*kind, &packets.collect::<Vec<_>>())
        }
    };
    follow(&data);
}

/// A film without a list of its samples.
pub fn recording(random: &mut Random) {
    follow(&damage(random, RECORDING, PIECES));
}

/// A film whose index has to fit, so most of the damage moves nothing.
pub fn archive(random: &mut Random) {
    let sample = *random.pick(ARCHIVES);
    follow(&confused(random, sample));
}

/// Sound without anything around it, which has to be known by its frames alone.
pub fn frames(random: &mut Random) {
    let sample = *random.pick(SONGS);
    follow(&confused(random, sample));
}

/// A file with nothing but sound. Without a header that makes sense, none is a reason to
/// look any further.
pub fn sound(random: &mut Random) {
    let sample = *random.pick(SOUNDS);
    follow(&confused(random, sample));
}

/// A file with wrong numbers where they matter.
fn confused(random: &mut Random, sample: &[u8]) -> Vec<u8> {
    if random.once_in(4) {
        return damage(random, sample, PIECES);
    }
    let mut data = sample.to_vec();
    for _ in 0..1 + random.below(6) {
        let value = random.any().to_le_bytes();
        let part = &value[..1 << random.below(4)];
        // The header and the lists matter most, and they are at the ends of the file.
        let near = random.below(data.len().min(700));
        let at = match random.below(3) {
            0 => near,
            1 => data.len() - 1 - near,
            _ => random.below(data.len()),
        };
        let end = data.len().min(at + part.len());
        data[at..end].copy_from_slice(&part[..end - at]);
    }
    data
}

/// Give each page of an Ogg file the checksum that it should have.
fn seal(mut data: &mut [u8]) {
    while let Some(at) = data.windows(4).position(|name| name == b"OggS") {
        data = &mut data[at..];
        let laces = data
            .get(26)
            .and_then(|&count| data.get(27..27 + usize::from(count)));
        let size = laces.map(|laces| {
            let body: usize = laces.iter().map(|&lace| usize::from(lace)).sum();
            27 + laces.len() + body
        });
        let size = size.filter(|&size| size <= data.len());
        let (page, rest) = data.split_at_mut(size.unwrap_or(4));
        if size.is_some() {
            page[22..26].fill(0);
            let sum = page.iter().fold(0_u32, |sum, &byte| {
                (0..8).fold(sum ^ u32::from(byte) << 24, |sum, _| {
                    (sum << 1) ^ ((sum >> 31) * 0x04c1_1db7)
                })
            });
            page[22..26].copy_from_slice(&sum.to_le_bytes());
        }
        data = rest;
    }
}

/// Files whose pages have checksums, which keep damage away from everything else. So most
/// of it is done by somebody who corrects them.
pub fn pages(random: &mut Random) {
    let sample = *random.pick(PAGES);
    let mut data = sample.to_vec();
    if random.once_in(2) {
        data = damage(random, sample, PIECES);
    } else {
        // The heads of the pages say the most.
        let names = sample.windows(4).enumerate();
        let heads: Vec<_> = names.filter(|(_, name)| *name == b"OggS").collect();
        for _ in 0..1 + random.below(6) {
            let value = random.any().to_le_bytes();
            let part = &value[..1 << random.below(4)];
            let at = random.pick(&heads).0 + 5 + random.below(40);
            let end = data.len().min(at + part.len());
            data[at..end].copy_from_slice(&part[..end - at]);
        }
    }
    if !random.once_in(4) {
        seal(&mut data);
    }
    follow(&data);
}

/// A film that is a row of tags, each with its size and its time in front.
pub fn tags(random: &mut Random) {
    if random.once_in(4) {
        return follow(&damage(random, TAGS, PIECES));
    }
    let mut places = vec![13];
    while let Some(&at) = places.last()
        && let Some(&[_, a, b, c]) = TAGS[at..].first_chunk()
    {
        places.push(at + u32::from_be_bytes([0, a, b, c]) as usize + 15);
    }
    let mut data = TAGS.to_vec();
    for _ in 0..1 + random.below(6) {
        let value = random.any().to_be_bytes();
        let part = &value[..1 << random.below(3)];
        // The notes come first, and what matters of a tag is at its start.
        let at = match random.below(4) {
            0 => random.below(places[1]),
            _ => *random.pick(&places) + random.below(20),
        };
        let end = data.len().min(at + part.len());
        let at = at.min(end);
        data[at..end].copy_from_slice(&part[..end - at]);
    }
    if random.once_in(3) {
        data.truncate(random.below(data.len()));
    }
    follow(&data);
}

/// A film that lists its samples in fragments.
pub fn fragments(random: &mut Random) {
    let split = section(PIECES, b"moov").end;
    // Leave the header alone at times, or few of them get as far as the lists.
    let data = if random.once_in(2) {
        damage(random, PIECES, TEXT)
    } else {
        [&PIECES[..split], &damage(random, &PIECES[split..], TEXT)].concat()
    };
    follow(&data);
}

/// The same film as a stream, for a host that has decoders and no reader of its own.
pub fn stream(random: &mut Random) {
    let split = section(PIECES, b"moov").end;
    let (setup, media) = PIECES.split_at(split);
    let setup = match random.below(3) {
        0 => damage(random, setup, TEXT),
        _ => setup.to_vec(),
    };
    let mut media = media.to_vec();
    if random.once_in(3) {
        media = damage(random, &media, TEXT);
    } else {
        // The lists are short, and most of the damage would miss them.
        let list = section(&media, b"moof");
        for _ in 0..1 + random.below(4) {
            let at = list.start + random.below(list.len());
            let any = random.any() as u8;
            media[at] = *random.pick(&[0, 1, 2, 0x7f, 0x80, 0xff, any]);
        }
    }
    let _ = fragment::is_whole(&media);
    let named = fragment::inspect(&setup);
    let Some(header) = Header::read(&setup) else {
        return;
    };
    if let Some((mime, clock)) = named {
        assert_eq!((header.mime(), header.clock()), (&*mime, clock));
    }
    let clock = header.clock();
    let time = clock.start(&media).unwrap_or_default();
    if let Some(at) = clock.offset(&media, time + Time::from_millis(1_000)) {
        assert!(at < media.len());
    }
    for sample in header.samples(&media).unwrap_or_default() {
        assert!(sample.track < header.tracks().len());
        assert!(sample.size > 0 && sample.duration >= Time::ZERO);
        assert!(media.get(sample.offset..).unwrap().len() >= sample.size);
    }
}

/// A film whose header lists every sample.
pub fn film(random: &mut Random) {
    let header = section(FILM, b"moov");
    let data = if random.once_in(2) {
        damage(random, FILM, PIECES)
    } else {
        // Damage that is sure to reach the tables.
        let tables = damage(random, &FILM[header.clone()], PIECES);
        [&FILM[..header.start], &tables].concat()
    };
    follow(&data);
    let _ = mp4_timing::presentation_end(&data[..], 2.);
    let mut probe = mp4_timing::MovieProbe::new(data.len() as u64);
    probe.observe(0, &data);
    let _ = probe.composition_preroll();
    let _ = probe.finish(2.);
}

/// Whatever a segment becomes can be read again, every part of it. Says when its first
/// sample is shown.
fn follow_parts(made: &transmux::Fragment) -> f64 {
    let mut start = 0;
    let mut first = f64::MAX;
    for end in made.changes.iter().copied().chain([made.bytes.len()]) {
        let part = &made.bytes[start..end];
        let samples = Header::read(part).unwrap().samples(part).unwrap();
        assert!(!samples.is_empty());
        for sample in samples {
            assert!(sample.size > 0 && sample.duration > Time::ZERO);
            first = first.min(sample.present.as_seconds());
        }
        start = end;
    }
    first
}

fn follow_converted(made: Option<transmux::Fragment>, exact: bool) {
    let Some(made) = made else { return };
    let first = follow_parts(&made);
    // Both clocks round. A browser gets the time of the first packet, even if nothing
    // could be read from it.
    let near = (made.origin - first).abs() < 2e-4;
    assert!(
        near || (!exact && made.origin < first),
        "{} {first}",
        made.origin
    );
}

/// Convert segments that build on each other. Only sound that began before a segment can
/// be earlier than that.
fn follow_segments(segments: &[Vec<u8>], mut past: transmux::Past) {
    for data in segments {
        let made = transmux::transport_stream_with(data, transmux::Accepts::ALL, &past);
        if let Ok((made, next)) = made {
            assert!(follow_parts(&made) < made.origin + 2e-4);
            past = next;
        }
    }
}

pub fn transport_stream(random: &mut Random) {
    let mut data = damage(random, BROADCAST, PIECES);
    if random.once_in(2) {
        data.truncate(data.len() / 188 * 188);
    }
    let alone = random.once_in(2);
    follow_converted(transmux::transport_stream(&data, alone), false);
    let all = transmux::Accepts::ALL;
    let first = transmux::Past::default();
    let made = transmux::transport_stream_with(&data, all, &first);
    follow_converted(made.ok().map(|(made, _)| made), true);
    let known = transmux::Past::read(&data, all).unwrap_or_default();
    follow_segments(&[data.clone(), BROADCAST.to_vec()], known);
    // Cut into segments somewhere, as if there were no borders in it.
    let cuts = data.chunks(188 * (1 + random.below(300)));
    let cuts: Vec<_> = cuts.map(<[u8]>::to_vec).collect();
    follow_segments(&cuts, first);
    let mut replay = transmux::replay::Replay::new(1 << 20).unwrap();
    for part in data.chunks(1 + random.below(4_000)) {
        replay.push(part);
    }
    let _ = replay.snapshot().and_then(|snapshot| snapshot.validated());
}

/// Units of H.264: headers for pictures in halves, a point to start at, and both halves of
/// two pictures.
const HALVES: &[u8] = b"\0\0\x01\x67\x64\0\x1e\xf9\x68\x0a\x04\xa2\0\0\x01\x68\xed\x6c\0\0\x01\x06\x06\x01\xc4\x80\
    \0\0\x01\x65\x88\x81\x33\x55\0\0\x01\x41\x9a\x06\x77\x55\0\0\x01\x41\x9a\x24\x33\x55\0\0\x01\x41\x9a\x26\x77\x55";
/// Units of H.265: the three headers, a picture in two slices, and one that needs it.
const NEWER: &[u8] = b"\0\0\x01\x40\x01\x0c\x01\xff\xff\x02\x20\0\0\x03\0\x90\0\0\x03\0\0\x03\0\x3c\x95\x98\x09\
    \0\0\x01\x42\x01\x01\x02\x20\0\0\x03\0\x90\0\0\x03\0\0\x03\0\x3c\xa0\x0a\x08\x0b\x9f\x6d\x96\x56\x69\x24\
    \xca\xf0\xe6\xa1\x22\x01\x20\x80\0\0\x03\0\x80\0\0\x0c\x84\0\0\x01\x44\x01\xc1\x72\xb4\x62\x40\
    \0\0\x01\x26\x01\xa0\x5a\x77\0\0\x01\x26\x01\x20\x5a\x77\0\0\x01\x02\x01\xc0\x5a\x77";
/// The start of a frame of each kind of sound, and how long the frame is: AAC with an upper
/// band, AAC in the framing of broadcasts, MP3, AC-3, E-AC-3 with Dolby Atmos, and the frame
/// with further channels that can follow it.
const FRAMES: &[(u8, &[u8], usize)] = &[
    (
        0x0f,
        b"\xff\xf1\x58\x80\x02\x5f\xfc\x12\x34\x56\x78\x79\xba\x6a\xf3\x7c",
        18,
    ),
    (
        0x11,
        b"\x56\xe0\x0c\x20\x00\x11\x90\x1f\xe0\x08\x42\x86\xcb\x0e",
        15,
    ),
    (0x03, b"\xff\xe3\x18\xc4", 72),
    (0x81, b"\x0b\x77\x5a\x5a\x00\x40\x3f", 128),
    (0x87, b"\x0b\x77\x00\x7f\x3f\x87\xc4\x10\x11\x00", 256),
    (0x87, b"\x0b\x77\x40\x7f\x3f\x87\xd1\xa0\x00", 256),
];

/// A packet of a DVD with 32 samples for each of two channels.
const SAMPLES: &[u8] = b"\0\0\x01\xbd\0\x8f\x80\x80\x05\x21\0\x03\x7b\xb1\xa0\x01\0\x0c\0\x01\x80\
    0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\
    0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A transport stream with one track, whose tables are always right.
fn sent(kind: u8, packets: &[(u64, Vec<u8>)]) -> Vec<u8> {
    let sealed = |table: &[u8]| {
        let sum = table.iter().fold(u32::MAX, |sum, &byte| {
            (0..8).fold(sum ^ u32::from(byte) << 24, |sum, _| {
                sum << 1 ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 }
            })
        });
        [&[0], table, &sum.to_be_bytes()].concat()
    };
    let list = sealed(b"\0\xb0\x0d\0\x01\xc1\0\0\0\x01\xf0\0");
    // Without this, the number of plain sound stands for something else.
    let disc: &[u8] = if kind == 0x80 { b"\x05\x04HDMV" } else { b"" };
    let size = disc.len() as u8;
    let head = [2, 0xb0, 0x12 + size, 0, 1, 0xc1, 0, 0, 0xe1, 0, 0xf0, size];
    let map = [&head[..], disc, &[kind, 0xe1, 0, 0xf0, 0]].concat();
    let mut film = Vec::new();
    let mut put = |id: u16, mut data: &[u8]| {
        let mut start = 0x40;
        while !data.is_empty() {
            let (part, rest) = data.split_at(data.len().min(184));
            let count = (film.len() / 188) as u8 & 15;
            let [high, low] = id.to_be_bytes();
            film.extend([0x47, start | high, low, 0x10 | count]);
            if part.len() < 184 {
                let fill = 183 - part.len();
                *film.last_mut().unwrap() |= 0x20;
                film.push(fill as u8);
                film.extend((0..fill).map(|at| if at == 0 { 0 } else { 0xff }));
            }
            film.extend(part);
            (data, start) = (rest, 0);
        }
    };
    put(0, &list);
    put(0x1000, &sealed(&map));
    let stream = if matches!(kind, 0x1b | 0x24) {
        0xe0
    } else {
        0xc0
    };
    for (time, bytes) in packets {
        let mut packet = vec![0, 0, 1, stream, 0, 0, 0x80, 0x80, 5];
        packet.push(0x21 | (time >> 29) as u8 & 14);
        packet.extend([(time >> 22) as u8, (time >> 14) as u8 | 1]);
        packet.extend([(time >> 7) as u8, (time << 1) as u8 | 1]);
        packet.extend(bytes);
        put(256, &packet);
    }
    film
}

/// Four frames of each kind of sound, by the number that a transport stream has for it.
fn sounds() -> Vec<(u8, Vec<u8>)> {
    let frame = |&(kind, start, size): &(u8, &[u8], usize)| {
        let mut frame = start.to_vec();
        frame.resize(size, 0x5a);
        (kind, frame)
    };
    let mut sound: Vec<_> = FRAMES.iter().map(frame).collect();
    // The last one is no sound of its own.
    let further = sound.pop().unwrap().1;
    sound.push((0x87, [&sound.last().unwrap().1[..], &further].concat()));
    for (_, data) in &mut sound {
        *data = data.repeat(4);
    }
    sound
}

/// Every codec that a transport stream or a segment of plain sound can hold.
pub fn broadcasts(random: &mut Random) {
    let sound = sounds();
    let mut all: Vec<_> = sound
        .iter()
        .map(|(kind, data)| (*kind, &data[..]))
        .collect();
    all.extend([(0x1b, HALVES), (0x24, NEWER)]);
    let (kind, data) = *random.pick(&all);
    let (_, other) = *random.pick(&all);
    // Some of the clocks start over.
    let turn = random.once_in(3);
    let start = (1 << 33) - if turn { 5000 } else { 5 * 90_000 };
    let packets = (0..1 + random.below(5) as u64)
        .map(|at| ((start + at * 7200) % (1 << 33), damage(random, data, other)))
        .collect::<Vec<_>>();
    let whole = sent(kind, &[(start, data.to_vec())]);
    let all = transmux::Accepts::ALL;
    let first = transmux::Past::default();
    let made = transmux::transport_stream_with(&whole, all, &first);
    assert!(made.is_ok(), "{kind:x} is not converted without damage");
    let film = sent(kind, &packets);
    let made = transmux::transport_stream_with(&film, all, &first);
    follow_converted(made.ok().map(|(made, _)| made), true);
    let size = 188 * (1 + random.below(film.len() / 188));
    let parts: Vec<_> = film.chunks(size).map(<[u8]>::to_vec).collect();
    follow_segments(&parts, transmux::Past::read(&whole, all).unwrap());
    follow_segments(&parts, first.clone());
    let alone = random.once_in(2);
    follow_converted(transmux::transport_stream(&film, alone), false);
    let plain = damage(random, data, other);
    let _ = transmux::is_packed_audio(&plain);
    let made = transmux::packed_audio(&plain, all, &first);
    follow_converted(made.map(|(made, _)| made), true);
}

pub fn pieces(random: &mut Random) {
    let split = section(PIECES, b"moov").end;
    let media = damage(random, &PIECES[split..], TEXT);
    let offset = Time::from_millis(random.below(4_000) as i64 - 2_000);
    let mut timeline = events::Timeline::default();
    timeline.fragment(&media, offset);
    if let Some(event) = events::Event::parse(&media, offset) {
        timeline.range(event);
    }
    let _ = timeline.between(Time::ZERO, Time::MAX).count();
    // The host cuts a piece at its boxes.
    let (mut chunks, mut rest) = (cmaf::Chunks::default(), &media[..]);
    while rest.len() >= 8 {
        let long = rest[..4] == [0, 0, 0, 1] && rest.len() >= 16;
        let Ok(size) = chunks.header(&rest[..if long { 16 } else { 8 }]) else {
            break;
        };
        assert!(size >= 8, "the host would never get on");
        rest = rest.get(size as usize..).unwrap_or_default();
        let _ = chunks.boundary();
    }
}

pub fn index(random: &mut Random) {
    let manifest = text(DASH[1]);
    let mut film = dash::parse_at(&manifest, false, |_| None).unwrap();
    let rendition = &mut film.periods[0].video[0];
    let sample = &PIECES[section(PIECES, b"sidx")];
    // What was asked for has this size, whatever it contains.
    let size = 201 - random.below(2) * 100;
    let mut data = damage(random, sample, PIECES);
    data.resize(size, 0);
    if rendition.load_index(&data, 100).is_ok() {
        assert!(rendition.segments.len() <= 100);
    }
}

pub fn station(random: &mut Random) {
    let interval = [512, 1_024, 8_192][random.below(3)];
    if let Some(mut station) = icy::Station::new("audio/mpeg", &interval.to_string()) {
        let mut data: Vec<u8> = (0..6_000).map(|_| random.any() as u8).collect();
        // Frames and titles that a reader recognises.
        for _ in 0..random.below(20) {
            let at = random.below(data.len() - 40);
            let mark: &[u8] = random.pick(&[
                &b"\xff\xfb\x90\x64"[..],
                b"\x02StreamTitle='A - B';",
                b"StreamTitle='",
            ]);
            data[at..at + mark.len()].copy_from_slice(mark);
        }
        let begin = Duration::ZERO;
        for part in data.chunks_mut(1 + random.below(2_000)) {
            let size = part.len();
            match station.filter(part) {
                Some(kept) => assert!(kept <= size),
                None => break,
            }
            while station.due(begin.as_secs_f64() + 5.).is_some() {}
        }
    }
}
