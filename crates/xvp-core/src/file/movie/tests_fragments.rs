use super::tests::{Sketch, aac, atom, audio, video, words};
use super::*;
use crate::file;

/// A track whose samples are all in fragments.
pub(crate) fn empty(track: Sketch<'_>) -> Vec<u8> {
    Sketch {
        durations: &[],
        offsets: &[],
        keys: None,
        chunks: &[],
        ..track
    }
    .build()
}

pub(crate) fn pictures(edits: &[(u32, i32)]) -> Vec<u8> {
    empty(Sketch { edits, ..video() })
}

pub(crate) fn movie(tracks: &[Vec<u8>], defaults: &[[u32; 6]]) -> Vec<u8> {
    let mvhd = atom(b"mvhd", &[&words(&[0, 0, 0, 1000, 0])]);
    let extends: Vec<_> = defaults
        .iter()
        .flat_map(|row| atom(b"trex", &[&words(row)]))
        .collect();
    let moov = atom(
        b"moov",
        &[&mvhd, &tracks.concat(), &atom(b"mvex", &[&extends])],
    );
    [&atom(b"ftyp", &[b"iso5\0\0\0\0"])[..], &moov].concat()
}

/// The part of a fragment about one track. The runs hold what follows their flags.
pub(crate) fn part(head: &[u32], time: Option<u32>, runs: &[&[u32]]) -> Vec<u8> {
    let mut boxes = atom(b"tfhd", &[&words(head)]);
    if let Some(time) = time {
        boxes.extend(atom(b"tfdt", &[&words(&[0, time])]));
    }
    for run in runs {
        boxes.extend(atom(b"trun", &[&words(run)]));
    }
    atom(b"traf", &[&boxes])
}

pub(crate) fn fragment(parts: &[Vec<u8>]) -> Vec<u8> {
    atom(b"moof", &[&atom(b"mfhd", &[&[0; 8]]), &parts.concat()])
}

pub(crate) fn media(size: usize) -> Vec<u8> {
    atom(b"mdat", &[&vec![0; size]])
}

/// Its samples count from its own first byte.
pub(crate) const OWN: u32 = 0x2_0000;
/// No key, and it needs another picture.
const NEEDS: u32 = 0x101_0000;
pub(crate) const PICTURE: [u32; 6] = [0, 1, 1, 40, 0, NEEDS];

/// Five pictures in two fragments, with other boxes in between.
fn film() -> (Vec<u8>, [u64; 2]) {
    let mut file = movie(&[pictures(&[(0, 80)])], &[PICTURE]);
    file.extend(atom(b"sidx", &[&[0; 24]]));
    let first = file.len() as u64;
    // Sizes and offsets of each, and other flags for the first one.
    let run = [0xa05, 3, 200, 0x200_0000, 10, 80, 11, 120, 12, 40];
    file.extend(fragment(&[part(&[OWN, 1], Some(0), &[&run])]));
    file.extend(media(300));
    file.extend(atom(b"styp", &[b"msdh\0\0\0\0"]));
    let second = file.len() as u64;
    let run = [0xa05, 2, 200, 0x200_0000, 13, 80, 14, 80];
    file.extend(fragment(&[part(&[OWN, 1], Some(120), &[&run])]));
    file.extend(media(300));
    file.extend(atom(b"mfra", &[&[0; 16]]));
    (file, [first, second])
}

#[test]
fn fragments_list_what_a_header_would() {
    let (bytes, [first, second]) = film();
    let film = file::open(&bytes).unwrap();
    let samples = file::samples(&film, &bytes, 0, 0.);
    let places: Vec<_> = samples.iter().map(|s| (s.offset, s.size)).collect();
    let (a, b) = (first + 200, second + 200);
    let expected = [(a, 10), (a + 10, 11), (a + 21, 12), (b, 13), (b + 13, 14)];
    assert_eq!(places, expected);
    let times: Vec<_> = samples.iter().map(|s| (s.time, s.duration)).collect();
    assert_eq!(times, [(0, 40), (80, 40), (40, 40), (120, 40), (160, 40)]);
    let keys: Vec<_> = samples.iter().map(|s| s.key).collect();
    assert_eq!(keys, [true, false, false, true, false]);
    assert_eq!((film.about().origin, film.about().duration), (0., 0.2));
    assert_eq!(film.about().tracks[0].rate, 25.);
    // A seek starts in the fragment that has the picture.
    assert_eq!(file::samples(&film, &bytes, 0, 0.13)[0], samples[3]);
    assert_eq!(file::samples(&film, &bytes, 0, 0.1)[0], samples[0]);
}

#[test]
fn one_segment_of_a_stream_keeps_its_time() {
    let mut bytes = movie(&[pictures(&[(0, 80)])], &[PICTURE]);
    let run = [0x205, 2, 200, 0, 10, 11];
    let late = part(&[OWN, 1], Some(90_000), &[&run]);
    bytes.extend(fragment(&[late]));
    bytes.extend(media(300));
    let film = file::open(&bytes).unwrap();
    // The edit skips the first 80 ms.
    let (origin, duration) = (film.about().origin, film.about().duration);
    assert!(origin == 89.92 && (duration - 0.08).abs() < 1e-9);
    assert_eq!(file::samples(&film, &bytes, 0, 0.)[0].time, 89_920);
}

#[test]
fn data_begins_where_each_kind_of_fragment_says() {
    let tracks = [pictures(&[]), empty(audio(aac(&[0x12, 0x10])))];
    let header = movie(&tracks, &[PICTURE, [0, 2, 1, 1024, 5, 0]]);
    let start = header.len() as u64;
    let places = |parts: &[Vec<u8>]| {
        let mut bytes = header.clone();
        bytes.extend(fragment(parts));
        bytes.extend(media(2000));
        let film = file::open(&bytes)?;
        let all = |i| file::samples(&film, &bytes, i, 0.);
        Some([0, 1].map(|i| all(i).iter().map(|s| s.offset - start).collect::<Vec<_>>()))
    };
    let two: &[u32] = &[0x205, 2, 500, 0, 10, 11];
    // The first sound follows the last picture, and the next run the one before.
    let sound = |flags, base: &[u32]| {
        let head = [&[flags, 2], base].concat();
        part(&head, None, &[&[0, 2], &[0, 1]])
    };
    let found = places(&[part(&[0, 1], None, &[two]), sound(0, &[])]);
    assert_eq!(found, Some([vec![500, 510], vec![521, 526, 531]]));
    // Or it counts from the fragment, or from a place in the file.
    let found = places(&[part(&[OWN, 1], None, &[two]), sound(OWN, &[])]);
    assert_eq!(found, Some([vec![500, 510], vec![0, 5, 10]]));
    let base = [0, start as u32 + 900];
    let found = places(&[part(&[OWN, 1], None, &[two]), sound(1, &base)]);
    assert_eq!(found, Some([vec![500, 510], vec![900, 905, 910]]));
    // Another description of the track, or a track that nobody described.
    for wrong in [
        part(&[2, 2, 2], None, &[&[0, 1]]),
        part(&[0, 3], None, &[&[0, 1]]),
    ] {
        assert_eq!(places(&[part(&[OWN, 1], None, &[two]), wrong]), None);
    }
}

#[test]
fn a_gap_lengthens_the_sound_before_it() {
    let times = |track: Sketch<'_>, at: [u32; 2]| {
        let defaults = [[0, track.id, 1, 1000, 5, 0], PICTURE];
        let mut bytes = movie(&[pictures(&[]), empty(track)], &defaults);
        for (time, picture) in at.into_iter().zip([0, 80]) {
            bytes.extend(fragment(&[
                part(&[OWN, 1], Some(picture), &[&[0x205, 2, 100, 0, 10, 11]]),
                part(&[OWN, 2], Some(time), &[&[1, 2, 150]]),
            ]));
            bytes.extend(media(300));
        }
        let film = file::open(&bytes)?;
        let samples = file::samples(&film, &bytes, 1, 0.);
        Some(
            samples
                .iter()
                .map(|s| (s.time, s.duration))
                .collect::<Vec<_>>(),
        )
    };
    let sound = || audio(aac(&[0x12, 0x10]));
    let plain = |last| Some(vec![(0, 1000), (1000, last), (1000 + last as i64, 1000)]);
    let first = |found: Option<Vec<_>>| {
        found.map(|mut found| {
            found.truncate(3);
            found
        })
    };
    assert_eq!(first(times(sound(), [0, 2000])), plain(1000));
    assert_eq!(first(times(sound(), [0, 2400])), plain(1400));
    // Rounding can take a little away, but nothing goes back in time.
    assert_eq!(first(times(sound(), [0, 1990])), plain(990));
    assert_eq!(times(sound(), [0, 900]), None);
    // A subtitle would stay on the screen, so an empty one follows it.
    let text = || Sketch {
        handler: b"sbtl",
        entry: atom(b"tx3g", &[&[0; 38]]),
        ..sound()
    };
    assert_eq!(first(times(text(), [0, 2000])), plain(1000));
    assert_eq!(
        times(text(), [0, 2400]),
        Some(vec![
            (0, 1000),
            (1000, 1000),
            (2000, 400),
            (2400, 1000),
            (3400, 1000)
        ])
    );
}

#[test]
fn a_recording_that_was_cut_off_plays_to_its_end() {
    let (bytes, [_, second]) = film();
    // Within the last picture, and within the list of the last fragment.
    for (end, count) in [(second + 220, 4), (second + 30, 3)] {
        let cut = &bytes[..end as usize];
        let film = file::open(cut);
        let samples = film.map_or(0, |film| file::samples(&film, cut, 0, 0.).len());
        assert_eq!(samples, count);
    }
}

/// Open a file with pictures in fragments, each so many bytes behind the last one. They do
/// not say when they begin.
/// Returns whether that worked, and after how many reads.
fn visit(count: u32, step: usize, tell: impl Fn(&mut file::Opening)) -> (bool, usize) {
    let head = movie(&[pictures(&[])], &[PICTURE]);
    let size = head.len() + count as usize * step;
    let mut opening = file::Opening::new(size as u64);
    tell(&mut opening);
    let mut next = opening.start();
    for reads in 0.. {
        let (offset, length) = match next {
            file::Step::Read { offset, count } => (offset as usize, count),
            file::Step::Done(file) => return (file.is_some(), reads),
        };
        let mut bytes = vec![0; length];
        let mut put = |at: usize, part: &[u8]| {
            let from = at.clamp(offset, offset + length);
            let to = (at + part.len()).clamp(offset, offset + length);
            if from < to {
                bytes[from - offset..to - offset].copy_from_slice(&part[from - at..to - at]);
            }
        };
        put(0, &head);
        let near = offset.saturating_sub(head.len()) / step;
        for i in near as u32..count.min((near + length / step + 2) as u32) {
            let run = [0x205, 1, 80, 0, 10];
            let list = fragment(&[part(&[OWN, 1], None, &[&run])]);
            let at = head.len() + i as usize * step;
            put(at, &list);
            let rest = (step - list.len()) as u32;
            put(
                at + list.len(),
                &[&rest.to_be_bytes()[..], b"mdat"].concat(),
            );
        }
        next = opening.provide(&bytes);
    }
    unreachable!()
}

#[test]
fn many_fragments_are_only_visited_on_this_device() {
    let far = |_: &mut file::Opening| ();
    let (large, most) = (1_000_000, FRAGMENTS as u32);
    assert!(visit(most, large, far).0);
    // Another reader should not have to wait for that.
    let (found, reads) = visit(4 * most, large, far);
    assert!(!found && reads < 8, "{reads} reads");
    let (found, reads) = visit(4 * most, large, file::Opening::nearby);
    assert!(found && reads <= 4 * most as usize + 2, "{reads} reads");
    // Without another reader it is worth more, but nobody waits for minutes.
    assert!(visit(PATIENT as u32, large, file::Opening::alone).0);
    let (found, reads) = visit(4 * PATIENT as u32, large, file::Opening::alone);
    assert!(!found && reads < 8, "{reads} reads");
}

#[test]
fn one_read_finds_many_small_fragments() {
    let far = |_: &mut file::Opening| ();
    // A recorder can begin a new one with every picture.
    let (found, reads) = visit(5000, 2000, far);
    assert!(found && reads < 50, "{reads} reads");
}

#[test]
fn other_ways_to_mix_fragments_are_declined() {
    let (bytes, _) = film();
    assert!(file::open(&bytes).is_some());
    let header = movie(&[pictures(&[])], &[PICTURE]);
    let with = |more: &[u8]| file::open(&[&bytes[..], more].concat()).is_some();
    assert!(with(&atom(b"free", &[&[0; 8]])));
    // A second film, and something that is no box.
    assert!(!with(&header[16..]));
    assert!(!with(&[0, 0, 0, 3, b'm', b'o', b'o', b'f']));
    // Samples in the header as well.
    let mixed = movie(&[video().build()], &[PICTURE]);
    let run = [0x205, 1, 100, 0, 10];
    let next = fragment(&[part(&[OWN, 1], Some(240), &[&run])]);
    assert!(file::open(&[mixed, next, media(8000)].concat()).is_none());
    // No fragment at all.
    assert!(file::open(&header).is_none());
}
