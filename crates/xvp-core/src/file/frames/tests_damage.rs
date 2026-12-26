//! Files that are not as they should be: joined, cut off, damaged or made up to do harm.

use super::tail::tests::{ape, old};
use super::tests::{
    LISTED, Listed, Reader, adts, all, enhanced, frame, mp3, noise, open, steady, uneven,
};
use crate::file::id3::tests::{entry, jpeg, tag};
use crate::file::{File, Opening, Sample, Step};

/// When each sample begins, in frames of 1152 samples, and where.
fn places(samples: &[Sample]) -> Vec<(i64, u64)> {
    let each = samples.iter().map(|sample| {
        assert_eq!(sample.time % 1152, 0);
        (sample.time / 1152, sample.offset)
    });
    each.collect()
}

/// The same for all frames of a file that has nothing else.
fn row(frames: &[Vec<u8>]) -> Vec<(i64, u64)> {
    let mut at = 0;
    let each = (0..).zip(frames).map(|(count, frame)| {
        at += frame.len() as u64;
        (count, at - frame.len() as u64)
    });
    each.collect()
}

#[test]
fn the_time_goes_on_where_frames_are_damaged() {
    let frames = uneven(300);
    let bytes = frames.concat();
    let row = row(&frames);
    let good = open(&bytes).unwrap();
    assert_eq!(places(&all(&good, &bytes)), row);
    // Some bytes in the middle of a frame do not matter. Its decoder deals with them.
    let mut bad = bytes.clone();
    bad[row[100].1 as usize + 40..][..20].fill(0);
    assert_eq!(places(&all(&open(&bad).unwrap(), &bad)), row);
    // Without a head it is lost, and maybe so are a few before and behind it. But all the
    // others are where they were.
    for lost in [1, 5, 20] {
        let mut bad = bytes.clone();
        let (from, to) = (row[100].1 as usize, row[100 + lost].1 as usize);
        bad[from..to].fill(0x55);
        let found = places(&all(&open(&bad).unwrap(), &bad));
        assert_eq!(found[..100], row[..100]);
        assert_eq!(found.len(), 300 - lost);
        let after = found[100..].iter().zip(&row[100 + lost..]);
        for (found, right) in after {
            assert_eq!(found.1, right.1);
            // Nobody knows how many there were. It depends on their speed.
            assert!(
                (found.0 - right.0).abs() <= lost as i64,
                "{found:?} {right:?}"
            );
        }
    }
}

#[test]
fn the_end_is_the_end_even_if_the_clock_is_off() {
    // The frames that are lost were much longer than those behind them.
    let frames: Vec<_> = [vec![mp3(14, false); 50], vec![mp3(1, false); 100]].concat();
    let mut bytes = LISTED.file(&frames);
    let truth = all(&open(&bytes).unwrap(), &bytes);
    bytes[truth[40].offset as usize..truth[50].offset as usize].fill(0);
    let found = all(&open(&bytes).unwrap(), &bytes);
    // As many frames as there would be room for, but no end before the last one.
    assert_eq!(found[40].time - found[39].time, 101 * 1152);
    assert_eq!(found.len(), 140);
    assert_eq!(found[139].offset, truth[149].offset);
    assert_eq!(found[139].duration, truth[149].duration);
}

#[test]
fn a_frame_without_its_end_is_left_out() {
    let frames = steady(300);
    let row = row(&frames);
    let bytes = frames.concat();
    let from = row[100].1 as usize;
    // Bytes that never arrived. The next frame begins within this one.
    let bad = [&bytes[..from + 90], &bytes[from + 250..]].concat();
    let file = open(&bad).unwrap();
    let found = places(&all(&file, &bad));
    let moved = row
        .iter()
        .map(|&(time, at)| (time, if time > 100 { at - 160 } else { at }));
    // The bytes that are left are more than half of a frame, so it takes its time.
    let expected: Vec<_> = moved.filter(|&(time, _)| time != 100).collect();
    assert_eq!(found, expected);
    // More bytes than there should be.
    let bad = [&bytes[..from], &[0x55; 100], &bytes[from..]].concat();
    let found = places(&all(&open(&bad).unwrap(), &bad));
    let moved = row
        .iter()
        .map(|&(time, at)| (time, if time > 99 { at + 100 } else { at }));
    assert_eq!(found, moved.collect::<Vec<_>>());
}

#[test]
fn bytes_that_only_look_like_a_frame_do_not_lead_astray() {
    // The head of a frame in the middle of others, and in damaged ones.
    let mut frames = steady(100);
    let lost = [50, 60, 61, 62, 63];
    for at in lost {
        frames[at].fill(0);
    }
    for at in [40, 50, 60] {
        frames[at][200..204].copy_from_slice(&[0xff, 0xfb, 0x90, 0x40]);
    }
    let bytes = frames.concat();
    let found = places(&all(&open(&bytes).unwrap(), &bytes));
    let mut expected = row(&frames);
    expected.retain(|(time, _)| !lost.contains(&(*time as usize)));
    assert_eq!(found, expected);
    // This one would reach beyond the end, so it does not cut the last frame off.
    let mut frames = steady(100);
    frames[99][200..204].copy_from_slice(&[0xff, 0xfb, 0xe0, 0x40]);
    let bytes = [frames.concat(), vec![7; 50]].concat();
    let found = places(&all(&open(&bytes).unwrap(), &bytes));
    assert_eq!(found, row(&frames));
}

#[test]
fn a_file_goes_on_behind_a_hole_of_some_megabytes() {
    let sound = steady(200).concat();
    // Where nothing comes for longer than that, nobody waits for more.
    for (megabytes, count) in [(3, 400), (17, 200)] {
        let hole = vec![0; megabytes << 20];
        let bytes = [&sound[..], &hole, &sound].concat();
        let mut reader = Reader::new(&bytes);
        let file = reader.open(false).unwrap();
        assert!(reader.reads.len() < 4, "{:?}", reader.reads);
        assert_eq!(all(&file, &bytes).len(), count);
    }
}

#[test]
fn files_that_somebody_put_together_play_on() {
    let (one, two) = (steady(120), uneven(700));
    let tags = [
        old("Ode", "Ada", 1),
        tag(
            3,
            0,
            &[entry(3, "TIT2", b"\0Two"), entry(3, "APIC", &[9; 7000])],
        ),
    ];
    let more = [
        &ape(&[("Title", 0, b"Two")], true)[..],
        &old("Two", "Bob", 2),
    ];
    for between in [tags.concat(), more.concat(), Vec::new()] {
        let (one, two) = (one.concat(), two.concat());
        let bytes = [&one[..], &between, &two].concat();
        for nearby in [false, true] {
            let file = Reader::new(&bytes).open(nearby).unwrap();
            let found = all(&file, &bytes);
            assert_eq!(found.len(), 820);
            // The tags take no time.
            let late = (0..)
                .zip(places(&found))
                .find(|&(count, (time, _))| time != count);
            assert_eq!(late, None);
            assert_eq!(found[120].offset, (one.len() + between.len()) as u64);
        }
    }
}

#[test]
fn a_tag_that_claims_more_than_there_is_ends_nothing_but_itself() {
    let (one, two) = (steady(120).concat(), steady(80).concat());
    let long = tag(3, 0, &[entry(3, "APIC", &[9; 90_000])]);
    let items = ape(&[("Title", 0, &[b'a'; 90_000])], true);
    // Its length is zero.
    let nothing = [&b"APETAGEX\xd0\x07\0\0"[..], &[0; 20]].concat();
    for tag in [&long[..3000], &items[..3000], &long[..10], &nothing] {
        // The second file did not arrive, or only its tag lacks an end.
        for (rest, count) in [(&two[..0], 120), (&two[..], 200)] {
            let bytes = [&one[..], tag, rest].concat();
            for nearby in [false, true] {
                let file = Reader::new(&bytes).open(nearby).unwrap();
                assert_eq!(all(&file, &bytes).len(), count);
            }
        }
    }
}

#[test]
fn a_table_does_not_know_what_somebody_put_behind_its_file() {
    let (one, two) = (uneven(1000), uneven(900));
    let bytes = [LISTED.file(&one), old("Ode", "Ada", 1), LISTED.file(&two)].concat();
    let mut reader = Reader::new(&bytes);
    let file = reader.open(true).unwrap();
    let found = all(&file, &bytes);
    // The other table is a frame like any other here.
    assert_eq!(found.len(), 1000 + 1 + 900);
    assert!(found.iter().all(|sample| sample.duration == 1152));
    let length = 1901. * 1152. / 44_100.;
    assert!((file.about().duration - length).abs() < 0.15 * length);
    // If the first one is short, the table is of no use at all.
    let bytes = [LISTED.file(&steady(100)), steady(5000).concat()].concat();
    let mut reader = Reader::new(&bytes);
    let file = reader.open(false).unwrap();
    assert!(reader.reads.len() < 3, "{:?}", reader.reads);
    assert_eq!(all(&file, &bytes).len(), 5100);
    let end = (5100 * 1152 - 1105) as f64 / 44_100.;
    assert!((file.about().duration - end).abs() < 1e-9);
}

#[test]
fn a_few_frames_behind_the_stated_end_are_heard_as_a_whole() {
    let frames = steady(900);
    let bytes = 417 + frames[..897].concat().len();
    let table = Listed {
        frames: Some(897),
        bytes: Some(bytes as u32),
        ..LISTED
    };
    let bytes = table.file(&frames);
    let found = all(&open(&bytes).unwrap(), &bytes);
    assert_eq!(found.len(), 900);
    // The silence is where the encoder left it.
    let short = found.iter().position(|sample| sample.duration < 1152);
    assert_eq!(short, Some(896));
    assert!(found[897..].iter().all(|sample| sample.duration == 1152));
}

#[test]
fn a_file_that_did_not_arrive_as_a_whole_plays_as_far_as_it_goes() {
    let frames = uneven(2000);
    let whole = LISTED.file(&frames);
    let truth = all(&open(&whole).unwrap(), &whole);
    for share in [999_usize, 900, 700, 400, 30, 1] {
        let bytes = &whole[..whole.len() * share / 1000];
        let file = open(bytes).unwrap();
        let found = all(&file, bytes);
        // The last ones know nothing of the silence at the end.
        assert_eq!(found, truth[..found.len()]);
        let end = found.last().map(|last| last.time + last.duration as i64);
        let end = file.about().tracks[0].seconds(end.unwrap());
        let off = (file.about().duration - end).abs();
        assert!(off < 0.02 * end + 0.05, "{share}: {off}");
    }
    // With a constant speed, there is nothing to guess.
    let whole = LISTED.file(&steady(2000));
    let truth = all(&open(&whole).unwrap(), &whole);
    for count in [1500, 1998] {
        for more in [0, 1, 208, 209, 210, 416] {
            let bytes = &whole[..truth[count].offset as usize + more];
            let file = open(bytes).unwrap();
            assert_eq!(all(&file, bytes), truth[..count], "{count} {more}");
            let end = file.about().tracks[0].seconds(truth[count].time);
            assert_eq!(file.about().duration, end, "{count} {more}");
        }
    }
}

/// Files of all kinds, with everything that can be in them.
fn samples() -> Vec<Vec<u8>> {
    let picture = [b"\0image/jpeg\0\x03\0", &jpeg(700)[..]].concat();
    let places = [0_u32, 9, u32::MAX, u32::MAX]
        .map(u32::to_be_bytes)
        .concat();
    let chapter = [&b"c\0"[..], &places, &entry(4, "TIT2", b"\x03One")].concat();
    let front = tag(
        4,
        0,
        &[
            entry(4, "TIT2", b"\x01\xff\xfeO\0d\0e\0"),
            entry(4, "APIC", &picture),
            entry(4, "CHAP", &chapter),
        ],
    );
    let cover = [b"front.jpg\0", &jpeg(300)[..]].concat();
    let items: [(&str, u8, &[u8]); 3] = [
        ("Title", 0, b"Ode"),
        ("Year", 0, b"1999"),
        ("Cover Art (Front)", 1, &cover),
    ];
    let behind = [ape(&items, true), old("Ode", "Ada", 1)].concat();
    let quiet = |count| (0..count).map(|at| mp3(1 + (at % 3) as u8, false));
    let quiet = |count: usize| quiet(count).collect::<Vec<_>>();
    let speech = [0x3c, 0x04, 0x44, 0x7c].map(|head| {
        let mut frame = vec![0x55; [32, 13, 6, 1][usize::from(head >> 6)]];
        frame[0] = head;
        frame
    });
    let long = Listed {
        silence: Some((576, 4095)),
        ..LISTED
    };
    vec![
        [long.file(&vec![mp3(14, false); 12]), ape(&items, true)].concat(),
        [&front[..], &LISTED.file(&quiet(25)), &behind].concat(),
        [
            LISTED.file(&quiet(12)),
            behind,
            front.clone(),
            LISTED.file(&quiet(12)),
        ]
        .concat(),
        [quiet(12).concat(), front, quiet(12).concat()].concat(),
        (1..30)
            .map(|size| adts(&noise(size * 13, 5)))
            .collect::<Vec<_>>()
            .concat(),
        [enhanced(0, 0, 200), enhanced(1, 0, 120), enhanced(0, 1, 90)]
            .concat()
            .repeat(14),
        frame(&[0x0b, 0x77, 0, 0, 2, 0x40, 0x40]).repeat(20),
        [&b"#!AMR\n"[..], &speech.concat().repeat(40)].concat(),
    ]
}

/// Open a file, follow it from several moments on, and see that it is in order.
fn exercise(bytes: &[u8]) {
    for nearby in [false, true] {
        let mut reader = Reader::new(bytes);
        let Some(file) = reader.open(nearby) else {
            return;
        };
        let about = file.about();
        assert!(about.duration > 0. && about.duration.is_finite());
        let within =
            |part: &crate::file::Part| part.offset + part.size as u64 <= bytes.len() as u64;
        assert!(about.cover.as_ref().is_none_or(within));
        for seconds in [0.3, 0., about.duration * 0.7, about.duration, 1e300] {
            let found = reader.play(&file, seconds, usize::MAX);
            assert!(found.len() <= bytes.len());
            for pair in found.windows(2) {
                let end = pair[0].offset + u64::from(pair[0].size);
                assert!(pair[1].offset >= end && pair[1].time > pair[0].time);
            }
            let inside = |last: &Sample| last.offset + u64::from(last.size) <= bytes.len() as u64;
            assert!(found.last().is_none_or(inside));
        }
    }
}

#[test]
fn damaged_files_never_panic_or_run_away() {
    for (kind, good) in samples().into_iter().enumerate() {
        exercise(&good);
        assert!(open(&good).is_some(), "{kind}");
        for end in (0..good.len()).step_by(131) {
            exercise(&good[..end]);
        }
        // The start matters most, and then the end.
        let last = good.len() - 1;
        for near in (0..150).chain((150..1400).step_by(13)) {
            for at in [near, last.saturating_sub(near)] {
                let mut bad = good.clone();
                let new = [0, 0x7f, 0xff, bad[at] ^ 0x10][near % 4];
                bad[at] = new;
                exercise(&bad);
            }
        }
        let numbers = noise(4 * 150, kind as u32);
        for part in numbers.chunks(4) {
            let mut bad = good.clone();
            let at = (usize::from(part[0]) << 8 | usize::from(part[1])) % good.len();
            match part[2] % 4 {
                0 => bad[at] = part[3],
                1 => bad.truncate(at),
                2 => drop(bad.drain(at..(at + usize::from(part[3])).min(good.len()))),
                _ => drop(bad.splice(at..at, noise(part[3].into(), 9))),
            }
            exercise(&bad);
        }
    }
}

/// Everything that can lie in such a file, also what has no end or no length.
fn parts() -> Vec<Vec<u8>> {
    let quiet = [mp3(1, false), mp3(2, false), mp3(3, false)].concat();
    let title = tag(3, 0, &[entry(3, "TIT2", b"\0Ode")]);
    let long = tag(4, 0x10, &[entry(4, "APIC", &[9; 900])]);
    let cover = [b"front.jpg\0", &jpeg(200)[..]].concat();
    let items: [(&str, u8, &[u8]); 2] = [("Title", 0, b"Ode"), ("Cover Art (Front)", 1, &cover)];
    let texts = ape(&items, true);
    let bare = ape(&[("Title", 0, &[b'a'; 900])], false);
    let nothing = [&b"APETAGEX\xd0\x07\0\0"[..], &[0; 20]].concat();
    let table = Listed {
        silence: Some((576, 4095)),
        ..LISTED
    };
    let speech = [&b"#!AMR\n"[..], &[0x3c; 32].repeat(9)].concat();
    let ends = [&title[..], &long, &texts, &bare].map(|tag| tag[..tag.len() / 2].to_vec());
    let others = vec![
        quiet.clone(),
        quiet.repeat(4),
        steady(4).concat(),
        table.file(&steady(3)),
        table.file(&uneven(9)),
        adts(&noise(90, 1)).repeat(4),
        frame(&[0x0b, 0x77, 0, 0, 2, 0x40, 0x40]).repeat(3),
        [enhanced(0, 0, 200), enhanced(1, 0, 120), enhanced(0, 1, 90)].concat(),
        speech,
        title,
        long,
        texts,
        bare,
        nothing,
        old("Ode", "Ada", 1),
        noise(100, 1),
        vec![0; 300],
        vec![0xff; 40],
        vec![0xff, 0xfb, 0x90, 0x40],
    ];
    [others, ends.to_vec()].concat()
}

#[test]
fn parts_in_any_order_play_to_their_end() {
    let parts = parts();
    let mut known = 0;
    for seed in 0..2_000 {
        let numbers = noise(9, seed + 77);
        let count = 2 + usize::from(numbers[0] % 7);
        // Most of them begin with sound, since nobody takes the others.
        let first = parts[usize::from(numbers[8]) % 9].clone();
        let others = numbers[1..count].iter();
        let others = others.map(|&number| parts[usize::from(number) % parts.len()].clone());
        let bytes = [first, others.collect::<Vec<_>>().concat()].concat();
        known += usize::from(open(&bytes).is_some());
        exercise(&bytes);
    }
    assert!(known > 1_000, "{known}");
}

#[test]
fn a_server_can_claim_any_length() {
    let sound = [
        tag(3, 0, &[entry(3, "TIT2", b"\0Ode")]),
        LISTED.file(&uneven(900)),
    ]
    .concat();
    let speech = [&b"#!AMR\n"[..], &[0x3c; 32].repeat(9000)].concat();
    // Somebody who hardly says anything needs a byte for a fiftieth of a second.
    let pause = [&[0x7c; 7][..], &[0x44; 6]].concat().repeat(9000);
    let pause = [&b"#!AMR\n"[..], &pause].concat();
    let table = Listed {
        frames: Some(0),
        bytes: Some(0),
        ..LISTED
    };
    let bare = table.file(&uneven(900));
    let songs = [sound, bare, steady(900).concat(), uneven(900).concat()];
    for bytes in songs.into_iter().chain([speech, pause]) {
        for size in [u64::MAX, 1 << 40] {
            for nearby in [false, true] {
                // Behind the first bytes there are the same ones again.
                let load = |offset: u64, count: usize| {
                    assert!(offset + count as u64 <= size);
                    let at = (offset % bytes.len() as u64) as usize;
                    let all = bytes[at..].iter().chain(bytes.iter().cycle());
                    all.take(count).copied().collect::<Vec<_>>()
                };
                let mut opening = Opening::new(size);
                opening.alone();
                opening.equipped();
                if nearby {
                    opening.nearby();
                }
                let mut step = opening.start();
                let mut reads = 0..60;
                let file: Option<File> = loop {
                    match step {
                        Step::Read { offset, count } => {
                            step = opening.provide(&load(offset, count));
                        }
                        Step::Done(file) => break file,
                    }
                    assert!(reads.next().is_some(), "the start never ends");
                };
                let file = file.unwrap();
                for seconds in [0., 300., file.about().duration * 0.999, f64::MAX] {
                    let mut cursor = file.seek(0, seconds).unwrap();
                    let mut left = 600;
                    while left > 0 {
                        left -= 1;
                        match file.next(&mut cursor) {
                            Step::Read { offset, count } => cursor.provide(&load(offset, count)),
                            Step::Done(Some(_)) => {}
                            Step::Done(None) => break,
                        }
                    }
                }
            }
        }
    }
}
