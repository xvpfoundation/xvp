use crate::file::movie::tests::{Sketch, aac, atom, audio, words};
use crate::file::movie::tests_fragments::{
    OWN, PICTURE, empty, fragment, media, movie, part, pictures,
};
use crate::file::movie::{self, FRAGMENTS, Movie, PATIENT};
use crate::file::window::Window;
use crate::file::{self, Cursor, File, Host, Opening, Sample, Step};

/// The pictures of a fragment, which are 40 ms apart.
const PICTURES: u32 = 10;
/// The sounds of a fragment, which are 20 ms apart.
const SOUNDS: u32 = 20;
/// How long a fragment is in ticks. Both tracks count a thousand of them in a second.
const LENGTH: u32 = PICTURES * 40;

#[derive(Clone, Copy, PartialEq)]
enum Index {
    None,
    Front,
    Back,
}

/// A film in fragments of 0.4 seconds.
#[derive(Clone, Copy)]
struct Plan {
    count: u32,
    /// How many bytes of media each has.
    size: usize,
    /// How many of them have a picture to begin with: every so many.
    keys: u32,
    /// The clock of the first one.
    start: u32,
    /// How many bytes its list has that mean nothing.
    filling: usize,
    /// Whether the pictures have a fragment of their own.
    apart: bool,
    /// How many of them come before the first sound.
    silent: u32,
    /// How long the edit of the pictures is. Zero is for as long as they are.
    edit: u32,
    /// After how many of them the header comes again.
    again: u32,
    index: Index,
}

const PLAN: Plan = Plan {
    count: 300,
    size: 4_000,
    keys: 1,
    start: 0,
    filling: 0,
    apart: false,
    silent: 0,
    edit: 0,
    again: u32::MAX,
    index: Index::None,
};

fn captions() -> Vec<u8> {
    empty(Sketch {
        id: 3,
        handler: b"sbtl",
        scale: 1000,
        entry: atom(b"tx3g", &[&[0; 38]]),
        ..audio(Vec::new())
    })
}

impl Plan {
    fn list(self, number: u32) -> Vec<u8> {
        let time = self.start + number * LENGTH;
        let key = if number.is_multiple_of(self.keys) {
            0x200_0000
        } else {
            PICTURE[5]
        };
        // Flags for the first one, then sizes and offsets of each.
        let mut run = vec![0xa05, PICTURES, 900, key];
        for picture in 0..PICTURES {
            // Every third one is presented before the one in front of it.
            let offset = [80, 120, 40][picture as usize % 3];
            run.extend([40 + (number + picture) % 50, offset]);
        }
        let mut parts = vec![part(&[OWN, 1], Some(time), &[&run])];
        let mut before = Vec::new();
        if self.apart {
            before = fragment(&parts);
            before.extend(media(self.size));
            parts.clear();
        }
        if number >= self.silent {
            parts.push(part(&[OWN, 2], Some(time), &[&[1, SOUNDS, 2000]]));
        }
        // A line of text now and then.
        if number % 40 == 20 {
            parts.push(part(&[OWN, 3], Some(time + 100), &[&[1, 1, 3000]]));
        }
        if self.filling > 0 {
            parts.push(atom(b"free", &[&vec![0; self.filling]]));
        }
        [before, fragment(&parts)].concat()
    }

    fn build(self) -> Vec<u8> {
        let sound = empty(Sketch {
            scale: 1000,
            ..audio(aac(&[0x12, 0x10]))
        });
        let tracks = [pictures(&[(self.edit, 80)]), sound, captions()];
        let defaults = [PICTURE, [0, 2, 1, 20, 5, 0], [0, 3, 1, 1500, 6, 0]];
        let mut file = movie(&tracks, &defaults);
        let header = file.clone();
        let lists: Vec<_> = (0..self.count).map(|number| self.list(number)).collect();
        if self.index == Index::Front {
            // The first picture is presented 80 ticks after it is decoded.
            let mut sidx = words(&[0, 1, 1000, self.start + 80, 0, self.count]);
            for (list, next) in lists.iter().zip(1..) {
                let mut size = list.len() + self.size + 8;
                if next < self.count && next % self.again == 0 {
                    size += header.len();
                }
                sidx.extend(words(&[size as u32, LENGTH, 0x9000_0000]));
            }
            file.extend(atom(b"sidx", &[&sidx]));
        }
        let mut places = Vec::new();
        for (list, number) in lists.iter().zip(0..) {
            if number > 0 && number % self.again == 0 {
                file.extend(&header);
            }
            if number % self.keys == 0 {
                places.extend([
                    self.start + number * LENGTH + 80,
                    file.len() as u32,
                    0x0101_0100,
                ]);
            }
            file.extend(list);
            file.extend(media(self.size));
        }
        if self.index == Index::Back {
            // A number of one byte each for the fragment, the track in it and the sample.
            let rows = places.chunks(3).flat_map(|row| {
                let mut row = words(row);
                row.pop();
                row
            });
            let rows: Vec<_> = rows.collect();
            let count = places.len() as u32 / 3;
            let tfra = atom(b"tfra", &[&words(&[0, 1, 0, count]), &rows]);
            let size = tfra.len() as u32 + 24;
            file.extend(atom(
                b"mfra",
                &[&tfra, &atom(b"mfro", &[&words(&[0, size])])],
            ));
        }
        file
    }
}

/// The same file, with all of its fragments listed first.
fn listed(bytes: &[u8]) -> Option<File> {
    let size = bytes.len() as u64;
    let mut scan = movie::Scan::new(size);
    scan.nearby();
    scan.list_all();
    let mut step = scan.start();
    loop {
        step = match step {
            movie::Step::Read { offset, count } => scan.provide(&bytes[offset as usize..][..count]),
            movie::Step::Header { bytes, offset } => {
                return Movie::open(bytes, offset, size, Host::default());
            }
            _ => return None,
        }
    }
}

/// Open a file and count the reads that this takes.
fn open(bytes: &[u8]) -> (File, usize) {
    let (film, reads) = open_for(bytes, |_| ());
    (film.expect("a film"), reads)
}

/// The same for a host that says something about itself.
fn open_for(bytes: &[u8], tell: impl Fn(&mut Opening)) -> (Option<File>, usize) {
    let mut opening = Opening::new(bytes.len() as u64);
    tell(&mut opening);
    let mut step = opening.start();
    for reads in 0..1_000 {
        match step {
            Step::Read { offset, count } => {
                step = opening.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(file) => return (file, reads),
        }
    }
    panic!("The reads never end")
}

/// The first sample at a moment, and the reads that it takes to find it.
fn first(file: &File, bytes: &[u8], track: usize, seconds: f64) -> (Option<Sample>, usize) {
    let mut cursor = file.seek(track, seconds).expect("a track");
    for reads in 0..1_000 {
        match step(file, bytes, &mut cursor) {
            Step::Read { .. } => {}
            Step::Done(sample) => return (sample, reads),
        }
    }
    panic!("The reads never end")
}

fn step(file: &File, bytes: &[u8], cursor: &mut Cursor) -> Step<Option<Sample>> {
    let step = file.next(cursor);
    if let Step::Read { offset, count } = step {
        cursor.provide(&bytes[offset as usize..][..count]);
    }
    step
}

#[test]
fn a_walk_finds_the_samples_that_a_list_has() {
    for index in [Index::None, Index::Front, Index::Back] {
        let late = Plan {
            keys: 7,
            start: 90_000,
            ..PLAN
        };
        let long = Plan {
            keys: 2,
            filling: 80_000,
            ..PLAN
        };
        let apart = Plan {
            count: 12,
            size: 300_000,
            apart: true,
            ..PLAN
        };
        let silent = Plan {
            silent: 100,
            ..PLAN
        };
        for plan in [PLAN, late, long, apart, silent] {
            let plan = Plan { index, ..plan };
            let bytes = plan.build();
            let (walked, _) = open(&bytes);
            let whole = listed(&bytes).unwrap();
            assert!(walked.walks() && !whole.walks());
            let (one, other) = (walked.about(), whole.about());
            assert_eq!(one.origin, other.origin);
            assert!((one.duration - other.duration).abs() < 1e-6);
            assert_eq!(one.tracks[0].rate, other.tracks[0].rate);
            for seconds in [-5., 0., 0.39, 0.4, 3.3, 57.12, 100., 119.95, 500.] {
                let seconds = one.origin + seconds;
                for track in 0..2 {
                    assert_eq!(
                        file::samples(&walked, &bytes, track, seconds),
                        file::samples(&whole, &bytes, track, seconds),
                        "track {track} from {seconds}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_edit_can_end_before_the_last_fragment() {
    // Within the pictures of a fragment.
    let plan = Plan {
        edit: 100_220,
        ..PLAN
    };
    let bytes = plan.build();
    let (walked, whole) = (open(&bytes).0, listed(&bytes).unwrap());
    for seconds in [0., 57.12, 100.1] {
        let samples = file::samples(&walked, &bytes, 0, seconds);
        assert_eq!(samples, file::samples(&whole, &bytes, 0, seconds));
        assert!(samples.last().unwrap().time < 100_400);
    }
}

#[test]
fn a_long_film_begins_after_a_few_reads() {
    for count in [64, 256, 6_000] {
        for (index, most) in [(Index::Front, 2), (Index::Back, 5), (Index::None, 7)] {
            let plan = Plan {
                count,
                index,
                ..PLAN
            };
            let bytes = plan.build();
            let (film, reads) = open(&bytes);
            assert!(reads <= most, "{reads} reads for {count} fragments");
            assert!((film.about().duration - f64::from(count) * 0.4).abs() < 1e-6);
            // The bytes of the opening are here already.
            assert!(first(&film, &bytes, 0, 0.).1 <= 2);
        }
    }
}

#[test]
fn sound_that_begins_late_is_waited_for() {
    let far = |_: &mut Opening| ();
    let large = Plan {
        count: 150,
        size: 300_000,
        silent: 100,
        ..PLAN
    };
    // Every fragment takes a read. Another reader should not have to wait for so many.
    let bytes = large.build();
    let (film, reads) = open_for(&bytes, far);
    assert!(
        film.is_none() && reads <= FRAGMENTS as usize + 2,
        "{reads} reads"
    );
    for tell in [Opening::alone, Opening::nearby] {
        for index in [Index::None, Index::Front, Index::Back] {
            let bytes = Plan { index, ..large }.build();
            let (film, reads) = open_for(&bytes, tell);
            assert!(reads < 110, "{reads} reads");
            let film = film.unwrap();
            // Nobody looks through all of the fragments again.
            for seconds in [0., 20.] {
                let (sound, reads) = first(&film, &bytes, 1, seconds);
                assert_eq!(sound.map(|sound| sound.time), Some(40_000));
                assert!(reads <= 2, "{reads} reads");
            }
        }
    }
    // One read finds many small ones.
    let small = Plan {
        count: 3_000,
        silent: 2_000,
        ..PLAN
    };
    let (_, reads) = open(&small.build());
    assert!(reads < 50, "{reads} reads");
    // Sound that never comes is nothing to wait for forever.
    let never = Plan {
        count: 300,
        silent: 300,
        ..large
    };
    let (film, reads) = open_for(&never.build(), Opening::alone);
    assert!(
        film.is_none() && reads <= PATIENT as usize + 2,
        "{reads} reads"
    );
}

#[test]
fn a_header_that_comes_again_changes_nothing() {
    for index in [Index::None, Index::Front, Index::Back] {
        let plan = Plan { index, ..PLAN };
        let once = plan.build();
        let again = Plan { again: 7, ..plan }.build();
        let (one, other) = (open(&once).0, open(&again).0);
        assert_eq!(one.about().duration, other.about().duration);
        for seconds in [0., 57.12, 119.95] {
            for track in 0..3 {
                let samples = |film: &File, bytes: &[u8]| -> Vec<_> {
                    let samples = file::samples(film, bytes, track, seconds);
                    samples
                        .iter()
                        .map(|s| (s.time, s.duration, s.size, s.key))
                        .collect()
                };
                assert_eq!(samples(&one, &once), samples(&other, &again));
            }
        }
    }
}

#[test]
fn a_search_finds_a_fragment_wherever_it_begins() {
    let list = PLAN.list(0);
    let reach = 64 * 1024;
    for at in (reach - 20..reach + 20).chain([0, 1, 5_000]) {
        let bytes = [vec![7; at], list.clone(), vec![7; reach]].concat();
        // The search ends in front of the place, or with its first byte.
        for (end, expected) in [(at, None), (at + 1, Some(at as u64))] {
            let mut window = Window::new(bytes.len() as u64, 1_000);
            let mut from = 0;
            let found = loop {
                match super::seek::find(&window, &mut from, end as u64) {
                    Ok(found) => break found,
                    Err(need) => {
                        let part = &bytes[need.offset as usize..][..need.count];
                        window.fill(need, part);
                    }
                }
            };
            assert_eq!(found, expected);
        }
    }
}

#[test]
fn a_seek_reads_little_of_a_long_film() {
    let count = 6_000;
    for (index, most) in [(Index::Front, 6), (Index::Back, 2), (Index::None, 40)] {
        let bytes = Plan {
            count,
            index,
            keys: 5,
            ..PLAN
        }
        .build();
        let film = open(&bytes).0;
        for seconds in [40.1, 700., 1234.5, 2399.] {
            let (sample, reads) = first(&film, &bytes, 0, seconds);
            // The film begins anew every two seconds.
            let expected = (seconds / 2.).floor() * 2000.;
            assert_eq!(sample.map(|sample| sample.time as f64), Some(expected));
            assert!(reads <= most, "{reads} reads for {seconds}");
        }
    }
}

#[test]
fn a_seek_near_the_start_does_not_read_all_until_there() {
    // It goes past sixty fragments, and none is in the same read as the next one.
    let plan = Plan {
        size: 200_000,
        ..PLAN
    };
    let bytes = plan.build();
    let film = open(&bytes).0;
    let (sample, reads) = first(&film, &bytes, 0, 25.3);
    assert_eq!(sample.map(|sample| sample.time), Some(25_200));
    assert!(reads < 20, "{reads} reads");
}

#[test]
fn a_caption_does_not_need_the_ones_before() {
    let bytes = PLAN.build();
    let film = open(&bytes).0;
    // One begins every 16 seconds, from 8.1 on.
    let times = |seconds| -> Vec<_> {
        let samples = file::samples(&film, &bytes, 2, seconds);
        samples.iter().map(|sample| sample.time).collect()
    };
    let all: Vec<i64> = (0..7).map(|number| 8_100 + 16_000 * number).collect();
    assert_eq!(times(0.), all);
    assert_eq!(times(25.), all[1..]);
    // This one is over for more than ten seconds.
    assert_eq!(times(71.9), all[4..]);
    // The host learns how far that is, although there is nothing to give.
    let mut cursor = film.seek(2, 26.).unwrap();
    while let Step::Read { .. } = step(&film, &bytes, &mut cursor) {}
    assert_eq!(cursor.reached(), None);
    let mut reached = Vec::new();
    while let Step::Read { .. } = step(&film, &bytes, &mut cursor) {
        reached.extend(cursor.reached());
    }
    assert!(reached.is_sorted() && reached.len() > 5);
    assert!(reached[0] < 28_000 && reached.last() > Some(&36_000));
}

#[test]
fn an_index_that_is_wrong_only_takes_time() {
    let count = 600;
    for index in [Index::Front, Index::Back] {
        let mut bytes = Plan {
            count,
            index,
            ..PLAN
        }
        .build();
        let good = open(&bytes).0;
        let name: &[u8] = if index == Index::Front {
            b"sidx"
        } else {
            b"tfra"
        };
        let at = bytes.windows(4).position(|part| part == name).unwrap() + 4;
        // All entries but the last one lead into the media behind their fragments.
        let (rows, width, place) = match index {
            Index::Front => (at + 24, 12, 0),
            _ => (at + 16, 11, 4),
        };
        for row in 0..count as usize - 1 {
            let place = rows + row * width + place;
            let value = u32::from_be_bytes(bytes[place..][..4].try_into().unwrap());
            // Those in front count from each other, so every other one goes back.
            let wrong = match index {
                Index::Front if row % 2 == 1 => value - 1000,
                _ => value + 1000,
            };
            bytes[place..][..4].copy_from_slice(&wrong.to_be_bytes());
        }
        let film = open(&bytes).0;
        for seconds in [0., 33.3, 200.] {
            for track in 0..3 {
                let expected = first(&good, &bytes, track, seconds).0.unwrap();
                let (found, reads) = first(&film, &bytes, track, seconds);
                let found = found.unwrap();
                assert!(found.key && found.time <= expected.time);
                // It searches, and does not read on from the start.
                assert!(reads < 30, "{reads} reads for {seconds}");
            }
        }
    }
}

#[test]
fn a_long_recording_that_was_cut_off_plays_to_its_end() {
    let plan = Plan { count: 900, ..PLAN };
    let bytes = plan.build();
    let last = bytes.len() - plan.size - 8;
    let list = plan.list(plan.count - 1).len();
    // In the media, in the list, and in the first box of the last fragment.
    for end in [last + 950, last - list / 2, last - list + 10] {
        let cut = &bytes[..end];
        let (film, whole) = (open(cut).0, listed(cut).unwrap());
        assert!((film.about().duration - whole.about().duration).abs() < 1e-6);
        let samples = |film| file::samples(film, cut, 0, 358.);
        assert_eq!(samples(&film), samples(&whole));
    }
}

#[test]
fn a_damaged_fragment_costs_no_more_than_itself() {
    let mut bytes = PLAN.build();
    let whole = open(&bytes).0;
    let before = file::samples(&whole, &bytes, 0, 0.);
    // The first run of the hundredth fragment claims to have more samples than it lists.
    let mut lists = bytes.windows(4).enumerate();
    let list = lists.clone().filter(|(_, name)| *name == b"moof").nth(100);
    let from = list.unwrap().0;
    let run = lists.position(|(at, name)| at > from && name == b"trun");
    bytes[run.unwrap() + 8..][..4].copy_from_slice(&[0, 1, 0, 0]);
    let film = open(&bytes).0;
    let after = file::samples(&film, &bytes, 0, 0.);
    let lost = 100 * PICTURES as usize..101 * PICTURES as usize;
    assert_eq!(after[..lost.start], before[..lost.start]);
    assert_eq!(after[lost.start..], before[lost.end..]);
}

#[test]
fn damage_in_a_long_film_does_no_harm() {
    let mut state = 7_u64;
    let mut roll = |sides: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as usize % sides
    };
    for index in [Index::None, Index::Front, Index::Back] {
        let good = Plan {
            count: 80,
            index,
            ..PLAN
        }
        .build();
        for _ in 0..200 {
            let mut bad = good.clone();
            bad.truncate(good.len() - roll(3) * roll(good.len() / 8));
            for _ in 0..1 + roll(6) {
                // Mostly where the lists are.
                let near = roll(80) * (good.len() / 80) + roll(600);
                let at = near.min(bad.len() - 1);
                bad[at] = roll(256) as u8;
            }
            let Some(film) = file::open(&bad) else {
                continue;
            };
            for seconds in [f64::NEG_INFINITY, 0., 13.7, 31., f64::INFINITY, f64::NAN] {
                for track in 0..film.about().tracks.len() {
                    if film.seek(track, seconds).is_none() {
                        continue;
                    }
                    for sample in file::samples(&film, &bad, track, seconds) {
                        assert!(sample.offset + u64::from(sample.size) <= bad.len() as u64);
                    }
                }
            }
        }
    }
}
