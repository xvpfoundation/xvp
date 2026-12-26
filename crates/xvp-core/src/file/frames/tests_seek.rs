//! Seeks: where they lead, how exact they are and how much they read.

use super::tests::{LISTED, Listed, Reader, all, frame, marked, mp3, noise, steady, uneven};
use crate::file::{File, Sample};

/// Check that every sample after a seek is one of those from the start, with its own time,
/// and that the decoder gets enough of what comes before. Returns how much it had to read.
fn check(reader: &mut Reader, file: &File, truth: &[Sample], seconds: f64) -> (usize, usize) {
    let track = &file.about().tracks[0];
    reader.reads.clear();
    let found = reader.play(file, seconds, 1);
    let first = found.first().expect("something to hear");
    let at = truth.iter().position(|sample| sample == first);
    let at = at.unwrap_or_else(|| panic!("{seconds}: {first:?} has another time"));
    let (start, wanted) = (track.seconds(first.time), seconds.max(0.));
    assert!(at == 0 || start <= wanted - 0.1, "{seconds}: {start}");
    // But no more than it needs.
    assert!(start >= wanted - 0.55, "{seconds}: {start}");
    let bytes = reader.reads.iter().map(|read| read.1).sum();
    let reads = reader.reads.len();
    let found = reader.play(file, seconds, 300);
    assert_eq!(found, truth[at..][..found.len()]);
    (reads, bytes)
}

/// Moments all over so many seconds, in no order.
fn moments(length: f64) -> Vec<f64> {
    let places = noise(24, 5).into_iter().map(|byte| f64::from(byte) / 256.);
    places
        .map(|place| place * length)
        .chain([0., 0.01, length - 0.01])
        .collect()
}

/// How long the sound lasts after all, in seconds.
fn length(file: &File, truth: &[Sample]) -> f64 {
    let end = truth.last().map(|last| last.time + last.duration as i64);
    file.about().tracks[0].seconds(end.unwrap())
}

#[test]
fn a_constant_speed_leads_to_any_moment_at_once() {
    let frames = steady(5000);
    let table = Listed {
        name: *b"Info",
        ..LISTED
    };
    // Here two lengths take turns as well: 834 and 836 bytes.
    let end = |frames: u64| frames * 192_000 / 16 * 1536 / 44_100;
    let code = |at| 0x54 | u8::from(end(at + 1) - end(at) == 418);
    let dolby = (0..600).map(|at| frame(&[0x0b, 0x77, 0, 0, code(at), 0x40, 0x40]));
    let dolby = dolby.collect::<Vec<_>>().concat();
    let speech = [&b"#!AMR\n"[..], &[0x3c; 32].repeat(12_000)].concat();
    let cut = |bytes: Vec<u8>, by: usize| bytes[..bytes.len() - by].to_vec();
    for bytes in [
        frames.concat(),
        cut(frames.concat(), 5),
        cut(frames.concat(), 411),
        [frames.concat(), vec![7; 100]].concat(),
        table.file(&frames),
        dolby.clone(),
        cut(dolby, 300),
        speech.clone(),
        cut(speech, 31),
        frame(&[0xff, 0xfd, 0xa4, 0xc0]).repeat(900),
    ] {
        let mut reader = Reader::new(&bytes);
        let file = reader.open(false).unwrap();
        assert!(reader.reads.len() < 3);
        let truth = all(&file, &bytes);
        let length = length(&file, &truth);
        assert!((file.about().duration - length).abs() < 1e-9);
        for seconds in moments(length) {
            let (reads, count) = check(&mut reader, &file, &truth, seconds);
            assert!(reads == 1 && count <= 4096, "{seconds}: {reads} {count}");
        }
    }
}

#[test]
fn silence_at_the_end_comes_with_the_frames_there() {
    // The way through uneven frames can be longer than anybody could know.
    for (frames, most) in [(steady(5000), 1), (uneven(5000), 2)] {
        let bytes = LISTED.file(&frames);
        let mut reader = Reader::new(&bytes);
        let file = reader.open(false).unwrap();
        let truth = all(&file, &bytes);
        let length = length(&file, &truth);
        for tenths in 1..20 {
            let seconds = length - f64::from(tenths) / 10.;
            let (reads, count) = check(&mut reader, &file, &truth, seconds);
            assert!(
                reads <= most && count < 24_000,
                "{seconds}: {reads} {count}"
            );
        }
    }
}

#[test]
fn on_this_device_every_moment_is_exact() {
    let frames = uneven(9000);
    for bytes in [LISTED.file(&frames), frames.concat()] {
        let mut reader = Reader::new(&bytes);
        let file = reader.open(true).unwrap();
        let truth = all(&file, &bytes);
        let (file, length) = (reader.open(true).unwrap(), length(&file, &truth));
        for seconds in moments(length) {
            check(&mut reader, &file, &truth, seconds);
        }
        // By now every place is known, so there is no long way any more.
        for seconds in moments(length) {
            let (_, count) = check(&mut reader, &file, &truth, seconds);
            assert!(count < 40_000, "{seconds}: {count}");
        }
    }
}

#[test]
fn every_mark_of_fraunhofer_is_exact() {
    let frames = uneven(9000);
    for own in [false, true] {
        let bytes = marked(&frames, 60, own);
        let mut reader = Reader::new(&bytes);
        let file = reader.open(false).unwrap();
        assert_eq!(file.about().duration, 9000. * 1152. / 44_100.);
        assert_eq!(reader.reads.len(), 1);
        let truth = all(&file, &bytes);
        assert_eq!((truth[0].time, truth[0].offset), (0, 1044));
        let file = reader.open(false).unwrap();
        for seconds in moments(file.about().duration) {
            let (reads, count) = check(&mut reader, &file, &truth, seconds);
            assert!(reads < 4 && count < 100_000, "{seconds}: {reads} {count}");
        }
    }
}

#[test]
fn short_frames_need_more_of_those_before_them() {
    for speed in [1, 2, 5, 14] {
        let bytes = mp3(speed, false).repeat(4000);
        let file = Reader::new(&bytes).open(false).unwrap();
        let truth = all(&file, &bytes);
        for seconds in [0.2, 7.77, 50.] {
            let first = Reader::new(&bytes).play(&file, seconds, 1)[0];
            let wanted = (seconds * 44_100.) as i64;
            let before = truth
                .iter()
                .filter(|sample| sample.time >= first.time && sample.time + 1152 <= wanted);
            // The sound of a frame can begin 511 bytes in front of it. The heads and the
            // fields behind them do not count.
            let room: u32 = before.map(|sample| sample.size - 36).sum();
            assert!(first.time == 0 || room >= 511, "{speed} {seconds}: {room}");
        }
    }
}

/// How far off the times after seeks are, in seconds. Apart from that, everything has to be
/// right: whole frames in a row, on one clock, from a bit before the wanted moment on.
fn estimate(file: &File, bytes: &[u8], truth: &[Sample]) -> f64 {
    let mut reader = Reader::new(bytes);
    let track = &file.about().tracks[0];
    let mut most = 0;
    for seconds in moments(file.about().duration) {
        reader.reads.clear();
        let first = reader.play(file, seconds, 1);
        assert!(reader.reads.len() < 5, "{seconds}: {:?}", reader.reads);
        let found = reader.play(file, seconds, 300);
        assert_eq!(first[0], found[0]);
        let at = truth
            .iter()
            .position(|sample| sample.offset == found[0].offset);
        let truth = &truth[at.unwrap()..];
        let late = found[0].time - truth[0].time;
        for (sample, truth) in found.iter().zip(truth) {
            let time = truth.time + late;
            // How much of the end is silence, nobody knows for certain.
            let duration = if truth.duration < 1152 {
                sample.duration
            } else {
                1152
            };
            let expected = Sample {
                time,
                duration,
                ..*truth
            };
            assert_eq!(*sample, expected);
        }
        let start = track.seconds(found[0].time);
        // The shortest frames of these files need nine of those before them.
        assert!(start <= (seconds - 0.235).max(0.), "{seconds}: {start}");
        assert!(start >= seconds - 0.65, "{seconds}: {start}");
        most = most.max(late.abs());
    }
    track.seconds(most)
}

#[test]
fn a_table_of_contents_leads_to_about_the_right_place() {
    let frames = uneven(9000);
    let bytes = LISTED.file(&frames);
    let mut reader = Reader::new(&bytes);
    let file = reader.open(false).unwrap();
    assert_eq!(reader.reads.len(), 1);
    let truth = all(&reader.open(false).unwrap(), &bytes);
    let off = estimate(&file, &bytes, &truth);
    assert!(off < 0.01 * file.about().duration, "{off}");
}

#[test]
fn without_a_table_the_speed_so_far_leads_there() {
    let frames = uneven(9000);
    let bytes = frames.concat();
    let mut reader = Reader::new(&bytes);
    let file = reader.open(false).unwrap();
    // A look at the end for its tags is all that it takes.
    assert_eq!(reader.reads.len(), 2);
    let truth = all(&reader.open(false).unwrap(), &bytes);
    let length = 9000. * 1152. / 44_100.;
    assert!((file.about().duration - length).abs() < 0.1 * length);
    let off = estimate(&file, &bytes, &truth);
    assert!(off < 0.1 * length, "{off}");
}

#[test]
fn on_this_device_the_length_comes_from_all_parts_of_a_file() {
    // The first half takes half of the bytes that the other one takes.
    let bytes = [mp3(5, false).repeat(4000), mp3(9, false).repeat(4000)].concat();
    let length = 8000. * 1152. / 44_100.;
    let off = |nearby| {
        let mut reader = Reader::new(&bytes);
        let file = reader.open(nearby).unwrap();
        (
            (file.about().duration - length).abs() / length,
            reader.reads.len(),
        )
    };
    let (far, reads) = off(false);
    assert!(far > 0.4 && reads == 2, "{far} {reads}");
    let (near, reads) = off(true);
    assert!(near < 0.02 && reads < 40, "{near} {reads}");
    // Silence takes hardly any bytes. Where one look sees nothing else, the rest of that part
    // still has sound.
    let loud = |count| mp3(9, false).repeat(count);
    let bytes = [loud(3398), mp3(1, false).repeat(80), loud(2602)].concat();
    let file = Reader::new(&bytes).open(true).unwrap();
    let length = 6080. * 1152. / 44_100.;
    let off = (file.about().duration - length).abs();
    assert!(off > 0. && off < 0.02 * length, "{off}");
    // If not much is left, the rest comes as a whole, and the length is exact.
    let bytes = uneven(900).concat();
    let mut reader = Reader::new(&bytes);
    let file = reader.open(true).unwrap();
    assert_eq!(file.about().duration, 900. * 1152. / 44_100.);
    assert_eq!(reader.reads.len(), 3);
}

#[test]
fn a_clock_goes_on_where_another_cursor_stopped() {
    let frames = uneven(9000);
    let bytes = LISTED.file(&frames);
    let mut reader = Reader::new(&bytes);
    let file = reader.open(false).unwrap();
    let track = &file.about().tracks[0];
    let mut follow = |seconds: f64| {
        let first = reader.play(&file, seconds, 800);
        // The next one begins where the first one stopped, or a few seconds earlier.
        for at in [799, 790, 400, 30] {
            let seconds = track.seconds(first[at].time);
            reader.reads.clear();
            let second = reader.play(&file, seconds, 800);
            assert!(reader.reads.iter().map(|read| read.1).sum::<usize>() < 1_000_000);
            let from = first.iter().position(|sample| *sample == second[0]);
            let shared = &first[from.expect("the same clock")..];
            assert!(shared.len() > 799 - at);
            assert_eq!(second[..shared.len()], *shared);
        }
    };
    follow(150.);
    // Far behind and far before that, there are new clocks.
    follow(200.);
    follow(50.);
}

#[test]
fn what_was_heard_from_the_start_is_exact() {
    let frames = uneven(9000);
    let bytes = frames.concat();
    let mut reader = Reader::new(&bytes);
    let file = reader.open(false).unwrap();
    let truth = reader.play(&file, 0., usize::MAX);
    for seconds in moments(length(&file, &truth)) {
        let (reads, count) = check(&mut reader, &file, &truth, seconds);
        assert!(reads < 6 && count < 40_000, "{seconds}: {reads} {count}");
    }
}

#[test]
fn a_seek_past_either_end_does_no_harm() {
    let frames = uneven(2000);
    for bytes in [steady(2000).concat(), frames.concat(), LISTED.file(&frames)] {
        for nearby in [false, true] {
            let mut reader = Reader::new(&bytes);
            let file = reader.open(nearby).unwrap();
            let truth = all(&file, &bytes);
            for seconds in [-5., f64::MIN, f64::NAN] {
                assert_eq!(reader.play(&file, seconds, usize::MAX), truth);
            }
            let length = length(&file, &truth);
            assert!(!reader.play(&file, length, usize::MAX).is_empty());
            for seconds in [length + 1., 1e9, f64::MAX, f64::INFINITY] {
                reader.reads.clear();
                assert_eq!(reader.play(&file, seconds, usize::MAX), []);
                assert!(reader.reads.len() < 5);
            }
        }
    }
}

#[test]
fn playing_reads_every_byte_once() {
    let frames = uneven(3000);
    for bytes in [frames.concat(), LISTED.file(&frames), steady(3000).concat()] {
        let mut reader = Reader::new(&bytes);
        let file = reader.open(false).unwrap();
        reader.reads.clear();
        let found = reader.play(&file, 0., usize::MAX);
        assert_eq!(found.len(), 3000);
        let mut end = found[0].offset;
        for &(offset, count) in &reader.reads {
            assert_eq!((offset, count <= 16 * 1024), (end, true));
            end += count as u64;
        }
        assert_eq!(end, bytes.len() as u64);
    }
}
