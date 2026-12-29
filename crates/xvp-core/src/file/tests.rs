//! Which reader takes a file, however little of it is here.

use super::id3::tests::{entry, tag};
use super::*;
use crate::transmux::id3_size;

macro_rules! sample {
    ($name:literal) => {
        include_bytes!(concat!("../../tests/damaged/samples/", $name)).to_vec()
    };
}

/// What there is to go by: so many bytes, or all.
const FIRST: [usize; 5] = [4, 16, 64, 1024, usize::MAX];

/// Files that somebody here reads, and who takes them by their [`FIRST`] bytes.
fn ours() -> Vec<(&'static str, Vec<u8>, [&'static str; 5])> {
    // Packets with bytes in front of each and behind it.
    let packets = |front: usize, behind: usize| {
        let packets = sample!("broadcast.ts");
        let packets = packets.chunks(188);
        let packets =
            packets.map(|packet| [&vec![1; front][..], packet, &vec![2; behind]].concat());
        packets.collect::<Vec<_>>().concat()
    };
    let old = |mut film: Vec<u8>| {
        film[4..8].copy_from_slice(b"wide");
        film
    };
    let around = |inside: &[u8]| {
        let size = 8 + inside.len() as u32;
        [
            &size.to_be_bytes()[..],
            b"wide",
            inside,
            &sample!("pieces.mp4"),
        ]
        .concat()
    };
    let tagged = |song: Vec<u8>| {
        let note = entry(3, "TIT2", &[b'a'; 1200]);
        [tag(3, 0, &[note]), song].concat()
    };
    let song = sample!("song.mp3");
    let bare = song[id3_size(&song).expect("a tag")..].to_vec();
    let by_name = |name| ["nobody", name, name, name, name];
    let streams = ["nobody", "nobody", "nobody", "nobody", "streams"];
    let frames = ["nobody", "nobody", "nobody", "frames", "frames"];
    vec![
        ("MP4", sample!("film.mp4"), by_name("movie")),
        ("MP4 in pieces", sample!("pieces.mp4"), by_name("movie")),
        ("an old MOV", old(sample!("film.mp4")), by_name("movie")),
        // Whatever lies in a movie says nothing about the file.
        (
            "MP4 with a disc in it",
            around(&sample!("disc.mpg")),
            by_name("movie"),
        ),
        ("Matroska", sample!("recording.mkv"), ["matroska"; 5]),
        ("AVI", sample!("old.avi"), by_name("avi")),
        ("WAV", sample!("blocks.wav"), by_name("wave")),
        ("WAV with MP3", sample!("frames.wav"), by_name("wave")),
        ("AIFF", sample!("sound.aiff"), by_name("wave")),
        ("FLAC", sample!("sound.flac"), ["flac"; 5]),
        ("Ogg", sample!("film.ogg"), by_name("ogg")),
        ("Ogg with songs", sample!("songs.ogg"), by_name("ogg")),
        ("FLV", sample!("recording.flv"), by_name("flv")),
        (
            "a disc",
            sample!("disc.mpg"),
            ["nobody", "nobody", "streams", "streams", "streams"],
        ),
        ("a broadcast", packets(0, 0), streams),
        ("a broadcast of a camera", packets(4, 0), streams),
        ("a broadcast of a receiver", packets(0, 16), streams),
        (
            "a broadcast from the middle",
            packets(0, 0)[100..].to_vec(),
            streams,
        ),
        ("MP3", bare, frames),
        ("AAC", sample!("song.aac"), frames),
        ("AC-3", sample!("song.ac3"), frames),
        ("E-AC-3", sample!("song.eac3"), frames),
        ("AMR", sample!("speech.amr"), by_name("frames")),
        ("MP3 behind a tag", song, by_name("frames")),
        // Nobody knows what comes behind a tag before it ends, and most often that is MP3.
        (
            "FLAC behind a tag",
            tagged(sample!("sound.flac")),
            ["nobody", "frames", "frames", "frames", "flac"],
        ),
    ]
}

/// How files begin that nobody here reads.
const OTHERS: [(&str, &[u8]); 20] = [
    (
        "ASF",
        b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\0\xaa\0\x62\xce\x6c",
    ),
    (
        "MXF",
        b"\x06\x0e\x2b\x34\x02\x05\x01\x01\x0d\x01\x02\x01\x01\x02\x04\0",
    ),
    ("RealMedia", b".RMF\0\0\0\x12\0\x01\0\0\0\0\0\x08"),
    ("Flash", b"FWS\x0a\x5f\x3b\x03\0\x78\0\x04\xb0\0\0\x96\0"),
    ("Core Audio", b"caff\0\x01\0\0desc\0\0\0\0"),
    ("MIDI", b"MThd\0\0\0\x06\0\x01\0\x02\x01\xe0MT"),
    (
        "pictures of MPEG-2",
        b"\0\0\x01\xb3\x0a\0\x78\x13\xff\xff\xe0\x18\0\0\x01\xb5",
    ),
    (
        "pictures of H.264",
        b"\0\0\0\x01\x67\x64\0\x0c\xac\xd9\x42\x84\x7e\x26\xe1\0",
    ),
    ("JPEG", b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0"),
    ("PNG", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"),
    ("GIF", b"GIF89a\xa0\0\x78\0\xf7\0\0\0\0\0"),
    ("PDF", b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1"),
    ("ZIP", b"PK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\0\0"),
    ("gzip", b"\x1f\x8b\x08\0\0\0\0\0\0\x03\0\0\0\0\0\0"),
    ("a program", b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0"),
    ("a text", b"A text, and more"),
    ("a wide text", b"\xff\xfeA\0 \0t\0e\0x\0t\0,\0"),
    ("a page", b"<!doctype html><"),
    ("a playlist", b"#EXTM3U\n#EXTINF:"),
    ("JSON", b"{\"error\":{\"code\""),
];

fn opening(size: usize, host: Host) -> Opening {
    Opening {
        music: false,
        recordings: false,
        size: size as u64,
        host,
        search: Search::New,
    }
}

/// Who takes a file that begins like this. Whatever nobody knows goes to the reader of movies.
fn reader(opening: &Opening, bytes: &[u8]) -> &'static str {
    match opening.recognize(bytes) {
        Search::Avi(_) => "avi",
        Search::Flac(_) => "flac",
        Search::Flv(_) => "flv",
        Search::Frames(_) => "frames",
        Search::Matroska(_) => "matroska",
        Search::Movie(_) if movie::is(bytes) => "movie",
        Search::Movie(_) => "nobody",
        Search::Multiplex(_) => "streams",
        Search::Ogg(_) => "ogg",
        Search::Wave(_) => "wave",
        Search::New | Search::Pieces(_) | Search::Look(_) => unreachable!("no reader of a format"),
    }
}

#[test]
fn a_host_with_another_reader_can_request_recordings_for_captions() {
    let bytes = sample!("broadcast.ts");
    let mut read = opening(
        bytes.len(),
        Host {
            equipped: true,
            ..Host::default()
        },
    );
    assert_eq!(reader(&read, &bytes), "nobody");
    read.recordings();
    assert_eq!(reader(&read, &bytes), "streams");
    assert!(finish(read, &bytes).is_some());
}

#[test]
fn every_format_has_one_reader() {
    let only = Host {
        equipped: true,
        ..ALONE
    };
    for (name, bytes, readers) in ours() {
        let new = |host| opening(bytes.len(), host);
        let first = FIRST.map(|count| &bytes[..count.min(bytes.len())]);
        let taken = first.map(|first| reader(&new(only), first));
        assert_eq!(taken, readers, "{name}");
        let what = |file: Option<File>| {
            let file = file.unwrap_or_else(|| panic!("{name} does not open"));
            let About {
                tracks, duration, ..
            } = file.about();
            (file.format(), *duration, tracks.clone())
        };
        let whole = what(finish(new(only), &bytes));
        // Whoever goes on before all of the first read is here meets the same reader.
        for count in (1..=64).chain((65..bytes.len()).step_by(97)) {
            let mut early = new(only);
            if early.enough(&bytes[..count]) {
                assert_eq!(
                    reader(&early, &bytes[..count]),
                    readers[4],
                    "{name} {count}"
                );
                let step = early.provide(&bytes[..count]);
                assert_eq!(what(go_on(early, step, &bytes)), whole, "{name} {count}");
            }
        }
        // Everybody else has a player for all but these.
        let is_common = matches!(readers[4], "movie" | "matroska" | "avi");
        for host in [
            Host::default(),
            ALONE,
            Host {
                alone: false,
                ..only
            },
        ] {
            let expected = if is_common { readers[4] } else { "nobody" };
            assert_eq!(reader(&new(host), &bytes), expected, "{name}");
            assert_eq!(finish(new(host), &bytes).is_some(), is_common, "{name}");
        }
    }
}

#[test]
fn nobody_takes_what_only_looks_like_a_format_of_ours() {
    let only = Host {
        equipped: true,
        ..ALONE
    };
    let mut state = 7_u32;
    let noise = std::iter::repeat_with(|| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    });
    let noise: Vec<_> = noise.take(20_000).collect();
    // Many of them can hold frames of sound, and some have these in a row.
    let inside = [noise.clone(), sample!("song.mp3"), sample!("song.ac3")];
    let others = OTHERS.iter().flat_map(|(name, start)| {
        let with = |rest: &Vec<u8>| (*name, [start, &rest[..]].concat());
        inside.each_ref().map(with)
    });
    let same = [0, 0xff].map(|byte| ("the same byte", vec![byte; 5000]));
    for (name, bytes) in others.chain([("noise", noise.clone())]).chain(same) {
        let new = || opening(bytes.len(), only);
        for first in FIRST.map(|count| &bytes[..count.min(bytes.len())]) {
            assert_eq!(reader(&new(), first), "nobody", "{name} {}", first.len());
            assert!(!new().enough(first), "{name} {}", first.len());
        }
        assert!(finish(new(), &bytes).is_none(), "{name}");
    }
    // This has the mark of a packet at every place, but no film in it.
    let marks = [b'G'; 5000];
    assert_eq!(reader(&opening(5000, only), &marks), "streams");
    assert!(finish(opening(5000, only), &marks).is_none());
}
