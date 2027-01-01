use super::frame::tests::{INFO, head};
use super::frame::{Info, long};
use super::{comments::tests as comments, *};
use crate::file::id3::tests as id3;
use crate::file::{self, File, Opening, Part, Sample, damage};

const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a picture";

/// A frame with so many bytes of something between its head and its checksum.
fn frame(info: &Info, variable: bool, number: u64, samples: u32, size: usize) -> Vec<u8> {
    let mut frame = head(info, variable, number, samples);
    let noise = (0..size as u64).map(|at| (number * 31 + at * 7 / 3) as u8);
    frame.extend(noise);
    sealed(frame)
}

fn sealed(mut frame: Vec<u8>) -> Vec<u8> {
    frame.extend(long(0, &frame).to_be_bytes());
    frame
}

/// Frames of one length, as from every usual encoder. Their sizes differ.
fn fixed(info: &Info, count: u64) -> Vec<Vec<u8>> {
    let size = |number: u64| 1500 + (number * number * 13 % 1000) as usize;
    let frames = 0..count;
    let frames = frames.map(|number| frame(info, false, number, info.most, size(number)));
    frames.collect()
}

fn block(kind: u8, body: &[u8]) -> Vec<u8> {
    let size = (body.len() as u32).to_be_bytes();
    [&[kind, size[1], size[2], size[3]], body].concat()
}

fn description(info: &Info) -> Vec<u8> {
    let half = |value: u32| (value as u16).to_be_bytes();
    let bits = u64::from(info.rate) << 44
        | u64::from(info.channels - 1) << 41
        | u64::from(info.bits - 1) << 36
        | info.total;
    let lengths = [half(info.least), half(info.most)].concat();
    [&lengths[..], &[0; 6], &bits.to_be_bytes(), &[5; 16]].concat()
}

/// A file with these blocks behind the first one, the last of which is empty.
fn build(info: &Info, blocks: &[Vec<u8>], frames: &[Vec<u8>]) -> Vec<u8> {
    let first = block(0, &description(info));
    let last = block(0x81, &[]);
    [
        &b"fLaC"[..],
        &first,
        &blocks.concat(),
        &last,
        &frames.concat(),
    ]
    .concat()
}

/// An index with every so many frames, off by some bytes.
fn index(info: &Info, frames: &[Vec<u8>], step: usize, off: u64) -> Vec<u8> {
    let mut entries = Vec::new();
    let mut at = off;
    for (number, frame) in (0..).zip(frames) {
        if (number as usize).is_multiple_of(step) {
            entries.extend((number * u64::from(info.most)).to_be_bytes());
            entries.extend(at.to_be_bytes());
            entries.extend((info.most as u16).to_be_bytes());
        }
        at += frame.len() as u64;
    }
    // Room for later.
    entries.extend([&[0xff; 8][..], &[0; 10]].concat());
    block(3, &entries)
}

fn open(bytes: &[u8]) -> File {
    file::open_only(bytes).expect("a file that this reader understands")
}

fn read(file: &File, bytes: &[u8], seconds: f64) -> Vec<Sample> {
    file::samples(file, bytes, 0, seconds)
}

/// The bytes of each packet, and when it is heard.
fn packets(samples: &[Sample], bytes: &[u8]) -> Vec<(i64, Vec<u8>)> {
    let part = |sample: &Sample| bytes[sample.offset as usize..][..sample.size as usize].to_vec();
    let packets = samples.iter().map(|sample| (sample.time, part(sample)));
    packets.collect()
}

/// What each packet of a file with all these frames has to be.
fn expected(info: &Info, frames: &[Vec<u8>]) -> Vec<(i64, Vec<u8>)> {
    let times = (0..).map(|number| number * i64::from(info.most));
    times.zip(frames.iter().cloned()).collect()
}

/// Open a file as a host does, and tell what it had to read.
fn follow(bytes: &[u8], nearby: bool) -> (Option<File>, Vec<(u64, usize)>) {
    let mut opening = Opening::new(bytes.len() as u64);
    opening.equipped();
    opening.alone();
    if nearby {
        opening.nearby();
    }
    let mut reads = Vec::new();
    let mut step = opening.start();
    loop {
        let (offset, count) = match step {
            Step::Done(file) => return (file, reads),
            Step::Read { offset, count } => (offset, count),
        };
        assert!(count > 0 && reads.len() < 500);
        reads.push((offset, count));
        step = opening.provide(&bytes[offset as usize..][..count]);
    }
}

/// So many packets from a moment on, and the reads that they take.
fn seek(file: &File, bytes: &[u8], seconds: f64, most: usize) -> (Vec<Sample>, Vec<(u64, usize)>) {
    let mut cursor = file.seek(0, seconds).unwrap();
    let (mut samples, mut reads) = (Vec::new(), Vec::new());
    while samples.len() < most {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => {
                assert!(count > 0 && reads.len() < 10_000);
                reads.push((offset, count));
                cursor.provide(&bytes[offset as usize..][..count]);
            }
            Step::Done(Some(sample)) => samples.push(sample),
            Step::Done(None) => break,
        }
    }
    (samples, reads)
}

#[test]
fn every_frame_is_a_packet_with_its_time() {
    let info = Info {
        total: 50 * 4096 - 1000,
        ..INFO
    };
    let mut frames = fixed(&info, 49);
    frames.push(frame(&info, false, 49, 3096, 900));
    let bytes = build(&info, &[], &frames);
    let file = open(&bytes);
    assert_eq!(file.format(), "flac");
    let about = file.about();
    let seconds = info.total as f64 / 44_100.;
    assert_eq!((about.origin, about.duration), (0., seconds));
    let [track] = &about.tracks[..] else {
        panic!("one track");
    };
    assert_eq!((track.codec, track.kind), ("flac", file::Kind::Audio));
    assert_eq!((track.scale, track.grain), (44_100, 1));
    assert_eq!((track.sample_rate, track.channels), (44_100, 2));
    // As from Matroska and MP4.
    assert_eq!(track.config, description(&info));
    assert!(track.records.is_empty());
    let (samples, reads) = seek(&file, &bytes, 0., usize::MAX);
    assert_eq!(packets(&samples, &bytes), expected(&info, &frames));
    assert!(samples.iter().all(|sample| sample.key && !sample.more));
    assert_eq!(samples[48].duration, 4096);
    assert_eq!(samples[49].duration, 3096);
    // Every byte once, in order.
    let mut at = (bytes.len() - frames.concat().len()) as u64;
    for (offset, count) in reads {
        assert_eq!(offset, at);
        at += count as u64;
    }
    assert_eq!(at, bytes.len() as u64);
}

#[test]
fn frames_can_have_any_length() {
    let info = Info {
        least: 16,
        most: 5000,
        ..INFO
    };
    let lengths = [16, 4096, 5000, 192, 1, 576].iter().cycle().take(300);
    let mut time = 0;
    let mut frames = Vec::new();
    let mut all = Vec::new();
    // Old files do not say that they count samples.
    for (number, &samples) in lengths.enumerate() {
        let sizes = [40, 3000, 9000, 300, 9, 400];
        for (variable, frames) in [(true, &mut frames), (false, &mut all)] {
            frames.push((
                time as i64,
                frame(&info, variable, time, samples, sizes[number % 6]),
            ));
        }
        time += u64::from(samples);
    }
    for frames in [frames, all] {
        let only: Vec<_> = frames.iter().map(|(_, frame)| frame.clone()).collect();
        let bytes = build(&info, &[], &only);
        let file = open(&bytes);
        assert_eq!(packets(&read(&file, &bytes, 0.), &bytes), frames);
        // Nobody knew the length, so the end tells.
        assert_eq!(file.about().duration, time as f64 / 44_100.);
        for seconds in [0.3, 4.4, 7.77, 11.1] {
            let goal = ((seconds - 0.1) * 44_100.) as i64;
            let first = frames.partition_point(|(time, _)| *time <= goal) - 1;
            let found = read(&file, &bytes, seconds);
            assert_eq!(packets(&found, &bytes), frames[first..], "{seconds}");
        }
    }
}

#[test]
fn a_head_within_a_frame_is_no_border() {
    // The next number, a later one, and a whole frame with a right checksum.
    let info = INFO;
    let mut frames = fixed(&info, 20);
    for (at, inside) in [
        (3, head(&info, false, 4, 4096)),
        (7, head(&info, false, 9, 4096)),
        (9, frame(&info, false, 100, 4096, 300)),
        (10, [&frames[12][..], &frames[13], &frames[14]].concat()),
    ] {
        let mut frame = head(&info, false, at, 4096);
        frame.extend([1, 2, 3]);
        frame.extend(&inside);
        frame.extend([4; 2000]);
        frames[at as usize] = sealed(frame);
    }
    let bytes = build(&info, &[], &frames);
    let file = open(&bytes);
    assert_eq!(
        packets(&read(&file, &bytes, 0.), &bytes),
        expected(&info, &frames)
    );
}

#[test]
fn a_damaged_frame_is_left_out() {
    let info = INFO;
    let good = fixed(&info, 40);
    let all = expected(&info, &good);
    let check = |frames: &[Vec<u8>], lost: &[usize]| {
        let bytes = build(&info, &[], frames);
        let file = open(&bytes);
        let left = all.iter().enumerate();
        let left = left.filter(|(at, _)| !lost.contains(at));
        let left: Vec<_> = left.map(|(_, packet)| packet.clone()).collect();
        assert_eq!(packets(&read(&file, &bytes, 0.), &bytes), left, "{lost:?}");
    };
    // One wrong bit.
    let mut frames = good.clone();
    frames[5][700] ^= 1;
    check(&frames, &[5]);
    // Without its head, nobody can tell where the one before it ends.
    let mut frames = good.clone();
    frames[5][0] = 0;
    check(&frames, &[4, 5]);
    // Something is missing.
    let mut frames = good.clone();
    frames[5].truncate(600);
    check(&frames, &[5]);
    let mut frames = good.clone();
    frames[5].clear();
    check(&frames, &[5]);
    // Something is there that does not belong there. It can be long.
    for size in [10, 20_000, 200_000] {
        let mut frames = good.clone();
        frames[5] = vec![0xff; size];
        check(&frames, &[4, 5]);
    }
    // Several in a row, and some far apart.
    let mut frames = good.clone();
    for at in [5, 6, 7, 20, 38] {
        frames[at][900] ^= 0x10;
    }
    check(&frames, &[5, 6, 7, 20, 38]);
    // The file was cut off.
    let mut frames = good.clone();
    frames[39].pop();
    check(&frames, &[39]);
}

#[test]
fn many_small_frames_behind_a_damaged_one_all_count() {
    // As long as this one could still go on, they lie within it.
    let info = INFO;
    let small = |number| frame(&info, false, number, 4096, 5);
    let mut frames: Vec<_> = (0..3000).map(small).collect();
    let mut all = expected(&info, &frames);
    frames[10][0] = 0;
    let bytes = build(&info, &[], &frames);
    all.drain(9..11);
    let file = open(&bytes);
    assert_eq!(packets(&read(&file, &bytes, 0.), &bytes), all);
    // The same shortly before the end, where only the end proves that it is damaged.
    let last = frames[2990].len() - 1;
    frames[2990][last] ^= 1;
    all.remove(2990 - 2);
    let bytes = build(&info, &[], &frames);
    assert_eq!(packets(&read(&file, &bytes, 0.), &bytes), all);
}

#[test]
fn tags_behind_the_sound_are_no_part_of_it() {
    let info = INFO;
    let frames = fixed(&info, 30);
    let old = [&b"TAG"[..], &[b'x'; 125]].concat();
    let foot = |size: u32, head: bool| {
        let flags = u32::from(head) << 31;
        let numbers = [2000, size + 32, 1, flags].map(u32::to_le_bytes);
        [&b"APETAGEX"[..], &numbers.concat(), &[0; 8]].concat()
    };
    let short = [&foot(50, true)[..], &[b'x'; 50], &foot(50, true)].concat();
    let long = [&vec![b'x'; 90_000][..], &foot(90_000, false)].concat();
    for tags in [
        vec![],
        old.clone(),
        short.clone(),
        [&short[..], &old].concat(),
        long.clone(),
        [long, old].concat(),
        // Nobody knows where these end, and the checksum does not mind the zeros.
        vec![0; 3],
    ] {
        let mut bytes = build(&info, &[], &frames);
        let end = bytes.len();
        bytes.extend(&tags);
        let file = open(&bytes);
        assert_eq!(file.about().duration, 30. * 4096. / 44_100.);
        let samples = read(&file, &bytes, 0.);
        assert_eq!(samples.len(), 30);
        let last = samples[29].offset + u64::from(samples[29].size);
        let zeros = if tags.len() == 3 { 3 } else { 0 };
        assert_eq!(last, (end + zeros) as u64);
        // The same if nobody looked at the end before, and from a place near it.
        let known = Info {
            total: 30 * 4096,
            ..info
        };
        let bytes = [&build(&known, &[], &frames)[..], &tags].concat();
        let (file, reads) = follow(&bytes, false);
        assert_eq!(reads.len(), 1);
        let file = file.unwrap();
        for (seconds, from) in [(0., 0), (2.5, 25), (2.78, 28)] {
            let found = read(&file, &bytes, seconds);
            assert_eq!(found[..], samples[from..], "{} at {seconds}", tags.len());
        }
    }
    // Something else leaves the end of the last frame open.
    let mut bytes = build(&info, &[], &frames);
    bytes.extend([b'x'; 40]);
    assert_eq!(read(&open(&bytes), &bytes, 0.).len(), 29);
}

#[test]
fn a_seek_is_exact_with_and_without_an_index() {
    let info = Info {
        total: 2000 * 4096,
        ..INFO
    };
    // Loud parts take many more bytes than others.
    let size = |number: u64| if number % 900 < 300 { 200 } else { 6000 };
    let frames = 0..2000;
    let frames = frames.map(|number| frame(&info, false, number, 4096, size(number)));
    let frames: Vec<_> = frames.collect();
    let all = expected(&info, &frames);
    let usual = index(&info, &frames, 100, 0);
    // Without entries, with wrong ones, without an order, and with places behind the end.
    let wrong = index(&info, &frames, 100, 3_000_000);
    let mut mixed = usual.clone();
    mixed[4 + 5 * 18] ^= 0x7f;
    let far = index(&info, &frames, 100, u64::MAX / 2);
    for blocks in [vec![], vec![usual], vec![wrong], vec![mixed], vec![far]] {
        let bytes = build(&info, &blocks, &frames);
        let file = open(&bytes);
        for part in 0..=40 {
            let seconds = f64::from(part) * 2000. * 4096. / 44_100. / 40.;
            let goal = ((seconds - 0.1).max(0.) * 44_100.) as usize;
            let from = goal / 4096;
            let (_, reads) = seek(&file, &bytes, seconds, 1);
            assert!(reads.len() <= 14, "{} reads for {part}", reads.len());
            // Further than any look goes.
            let (samples, _) = seek(&file, &bytes, seconds, 50);
            let to = 2000.min(from + 50);
            assert_eq!(packets(&samples, &bytes), all[from..to], "{part}");
        }
        assert!(read(&file, &bytes, 1000.).is_empty());
        for seconds in [f64::NAN, f64::MIN, 0.09] {
            let (samples, _) = seek(&file, &bytes, seconds, 3);
            assert_eq!(packets(&samples, &bytes), all[..3]);
        }
    }
}

#[test]
fn a_seek_skips_what_is_longer_than_it_seemed() {
    // Most of the time is silence near the end. So all places before it seem to be near the
    // start.
    let info = Info {
        total: 6000 * 4096,
        ..INFO
    };
    let size = |number: u64| if number < 1000 { 5000 } else { 3 };
    let frames = 0..6000;
    let frames = frames.map(|number| frame(&info, false, number, 4096, size(number)));
    let bytes = build(&info, &[], &frames.collect::<Vec<_>>());
    let file = open(&bytes);
    for number in (5..1000).step_by(43) {
        let seconds = (number * 4096 + 5) as f64 / 44_100. + 0.1;
        let (samples, reads) = seek(&file, &bytes, seconds, 1);
        assert_eq!(samples[0].time, number * 4096);
        let count: usize = reads.iter().map(|(_, count)| count).sum();
        assert!(reads.len() <= 12 && count < 700_000, "{number}: {reads:?}");
    }
}

#[test]
fn an_index_and_an_even_file_save_reads() {
    let info = Info {
        total: 5000 * 4096,
        ..INFO
    };
    let frames = fixed(&info, 5000);
    let index = index(&info, &frames, 100, 0);
    for (blocks, most, limit) in [(vec![], 2, 160_000), (vec![index], 1, 45_000)] {
        let bytes = build(&info, &blocks, &frames);
        let (file, reads) = follow(&bytes, false);
        let file = file.unwrap();
        assert_eq!(reads.len(), 1);
        for part in 1..40 {
            let seconds = f64::from(part) * 5000. * 4096. / 44_100. / 40.;
            let (_, reads) = seek(&file, &bytes, seconds, 1);
            let count: usize = reads.iter().map(|(_, count)| count).sum();
            assert!(reads.len() <= most && count < limit, "{part}: {reads:?}");
        }
    }
}

#[test]
fn a_file_can_begin_and_end_in_the_middle_of_another_one() {
    let info = Info {
        total: 500 * 4096,
        ..INFO
    };
    let frames = fixed(&info, 500);
    let bytes = build(&info, &[], &frames[100..200]);
    let file = open(&bytes);
    let rate = 44_100.;
    assert_eq!(file.about().origin, 100. * 4096. / rate);
    assert_eq!(file.about().duration, 100. * 4096. / rate);
    let all = expected(&info, &frames);
    assert_eq!(packets(&read(&file, &bytes, 0.), &bytes), all[100..200]);
    let found = read(&file, &bytes, 150. * 4096. / rate + 0.1);
    assert_eq!(packets(&found, &bytes), all[150..200]);
    // The length is only checked where that takes no time, or if it makes no sense.
    let bytes = build(&info, &[], &frames[..400]);
    let (file, reads) = follow(&bytes, false);
    assert_eq!(reads.len(), 1);
    assert_eq!(file.unwrap().about().duration, 500. * 4096. / rate);
    let (file, reads) = follow(&bytes, true);
    assert_eq!(reads.len(), 2);
    assert_eq!(file.unwrap().about().duration, 400. * 4096. / rate);
    for total in [0, 1, 0xf_ffff_ffff] {
        let bytes = build(&Info { total, ..INFO }, &[], &frames[..400]);
        assert_eq!(open(&bytes).about().duration, 400. * 4096. / rate);
    }
}

#[test]
fn a_quiet_file_without_a_length_is_as_long_as_its_frames() {
    // All of them together are shorter than a single one can be.
    let info = INFO;
    let frames: Vec<_> = (0..400)
        .map(|number| frame(&info, false, number, 4096, 3))
        .collect();
    let bytes = build(&info, &[], &frames);
    assert!((bytes.len() as u64) < info.longest(4096));
    let (file, reads) = follow(&bytes, false);
    assert_eq!(file.unwrap().about().duration, 400. * 4096. / 44_100.);
    assert_eq!(reads.len(), 1);
}

#[test]
fn a_single_frame_is_a_file() {
    for (info, number, samples, start) in [
        (INFO, 0, 4096, 0),
        (INFO, 0, 100, 0),
        // The length of all others tells the time.
        (INFO, 7, 100, 7 * 4096),
        (Info { least: 16, ..INFO }, 0, 100, 0),
    ] {
        let bytes = build(&info, &[], &[frame(&info, false, number, samples, 50)]);
        let file = open(&bytes);
        assert_eq!(file.about().duration, f64::from(samples) / 44_100.);
        let [sample] = read(&file, &bytes, 0.)[..] else {
            panic!("one packet");
        };
        assert_eq!((sample.time, sample.duration), (start, samples.into()));
    }
    // Nobody can tell the time of this one.
    let info = Info { least: 16, ..INFO };
    let bytes = build(&info, &[], &[frame(&info, false, 7, 100, 50)]);
    assert!(file::open_only(&bytes).is_none());
}

#[test]
fn a_file_without_the_first_block_or_a_frame_is_declined() {
    let info = INFO;
    let frames = fixed(&info, 3).concat();
    let first = block(0, &description(&info));
    let last = block(0x81, &[]);
    let mark = &b"fLaC"[..];
    assert!(file::open_only(&[mark, &first, &last, &frames].concat()).is_some());
    let mut large = first.clone();
    large[3] += 1;
    for bad in [
        // No first block, another one before it, two of them, and one that is too long.
        [mark, &last, &frames].concat(),
        [
            mark,
            &block(4, &comments::block(&[])),
            &first,
            &last,
            &frames,
        ]
        .concat(),
        [mark, &first, &first, &last, &frames].concat(),
        [mark, &large, &[0], &last, &frames].concat(),
        // A block that means the start of a frame, and one that goes on behind the end.
        [mark, &first, &block(0x7f, b"abc"), &last, &frames].concat(),
        [mark, &first, &[0x81, 0xff, 0xff, 0xff], &frames[..]].concat(),
        // No frame, none that is whole, and noise.
        [mark, &first, &last].concat(),
        [mark, &first, &last, &frames[..1000]].concat(),
        [mark, &first, &last, &[0xff; 50_000][..]].concat(),
        [mark, &first, &first[..20]].concat(),
    ] {
        assert!(file::open_only(&bad).is_none());
    }
    // Sound that no decoder plays.
    let odd = Info { bits: 3, ..INFO };
    assert!(file::open_only(&build(&odd, &[], &fixed(&info, 3))).is_none());
}

/// A picture with all that comes before it.
fn picture(shows: u8, note: &str, data: &[u8]) -> Vec<u8> {
    let long = |data: &[u8]| [&(data.len() as u32).to_be_bytes()[..], data].concat();
    let start = [&[0, 0, 0, shows][..], &long(b"image/jpeg")].concat();
    block(
        6,
        &[start, long(note.as_bytes()), vec![0; 16], long(data)].concat(),
    )
}

#[test]
fn tags_and_a_cover_come_from_the_header() {
    let info = INFO;
    let frames = fixed(&info, 30);
    let texts = comments::block(&["TITLE=One", "ARTIST=Two", "TRACKNUMBER=3", "TRACKTOTAL=9"]);
    let blocks = [
        picture(4, "The back", b"\x89PNG\r\n\x1a\n"),
        block(4, &texts),
        block(1, &[0; 5000]),
        picture(3, "The front", JPEG),
        // More than can come before a picture, and a length beyond the block.
        picture(3, &"x".repeat(5000), JPEG),
    ];
    let bytes = build(&info, &blocks, &frames);
    let file = open(&bytes);
    let tags = [("title", "One"), ("artist", "Two"), ("track", "3/9")];
    let tags = tags.map(|(field, text)| (field, text.to_owned()));
    assert_eq!(file.about().tags.text, tags);
    let Part { offset, size } = file.about().cover.unwrap();
    assert_eq!(&bytes[offset as usize..][..size], JPEG);
    // More than the block has, and nothing.
    for size in [JPEG.len() as u8 + 1, 0] {
        let mut wrong = picture(3, "", JPEG);
        let at = wrong.len() - JPEG.len() - 1;
        wrong[at] = size;
        let bytes = build(&info, &[wrong], &frames);
        assert_eq!(open(&bytes).about().cover, None, "{size}");
    }
}

#[test]
fn chapters_come_from_the_comments() {
    let frames = fixed(&INFO, 10);
    let chapters = |comments: &[&str]| {
        let blocks = [block(4, &comments::block(comments))];
        let about = open(&build(&INFO, &blocks, &frames)).about;
        let chapters = about.chapters.into_iter();
        let chapters: Vec<_> = chapters.map(|c| (c.title, c.start, c.end)).collect();
        (chapters, about.duration)
    };
    let (found, end) = chapters(&[
        "CHAPTER001=00:00:00.000",
        "CHAPTER001NAME=One",
        "TITLE=All",
        "chapter002=00:00:00.010",
        "Chapter002Name=Two",
    ]);
    let (one, two) = ("One".to_owned(), "Two".to_owned());
    assert_eq!(found, [(one, 0., 0.01), (two, 0.01, end)]);
    // The name may come first.
    let (found, end) = chapters(&["CHAPTER001NAME=Intro", "CHAPTER001=00:00:00.000"]);
    assert_eq!(found, [("Intro".to_owned(), 0., end)]);
    // A chapter needs no name, but a time.
    let (found, end) = chapters(&["CHAPTER1=0:0:0", "CHAPTER2=soon", "CHAPTER2NAME=Two"]);
    assert_eq!(found, [(String::new(), 0., end)]);
}

#[test]
fn a_tag_says_which_speakers_the_channels_are_for() {
    let info = INFO;
    let layout = |mask: u32| {
        let tag = format!("WAVEFORMATEXTENSIBLE_CHANNEL_MASK=0x{mask:04X}");
        let blocks = [block(4, &comments::block(&["TITLE=One", &tag]))];
        let file = open(&build(&info, &blocks, &fixed(&info, 30)));
        file.about().tracks[0].records.clone()
    };
    // As many bits as there are channels, from the back to the front.
    let mask = ((1 << info.channels) - 1) << 4;
    let words = [0, 1 << 16, mask, 0].map(u32::to_be_bytes).concat();
    assert_eq!(layout(mask), [(*b"chan", words)]);
    assert_eq!(layout(mask | 1), []);
    assert_eq!(layout(0), []);
}

#[test]
fn a_large_picture_is_not_read_to_open_the_file() {
    let info = Info {
        total: 300 * 4096,
        ..INFO
    };
    let frames = fixed(&info, 300);
    let large = [JPEG, &vec![7; 1_500_000]].concat();
    let blocks = [
        picture(3, "", &large),
        block(4, &comments::block(&["TITLE=One"])),
    ];
    let bytes = build(&info, &blocks, &frames);
    let (file, reads) = follow(&bytes, false);
    let file = file.unwrap();
    assert_eq!(file.about().cover.unwrap().size, large.len());
    assert_eq!(file.about().tags.text.len(), 1);
    assert_eq!(reads.len(), 2);
    assert!(reads[1].1 <= 32 * 1024);
    // Neither is what the other kind of tag has, which can stand in front of the file.
    let body = [&b"\0image/jpeg\0\x03\0"[..], &large].concat();
    let tag = id3::tag(
        3,
        0,
        &[
            id3::entry(3, "APIC", &body),
            id3::entry(3, "TIT2", b"\0Other"),
            id3::entry(3, "TPE1", b"\0Two"),
        ],
    );
    let blocks = [block(4, &comments::block(&["TITLE=One"]))];
    let bytes = [tag, build(&info, &blocks, &frames)].concat();
    let (file, reads) = follow(&bytes, false);
    let file = file.unwrap();
    // The tags of the right kind count first.
    let tags = [("title", "One".to_owned()), ("artist", "Two".to_owned())];
    assert_eq!(file.about().tags.text, tags);
    assert_eq!(file.about().cover.unwrap().size, large.len());
    // Most files with such a tag are songs in other formats, so the reader of those looks
    // behind it first. Then this one starts over.
    let places: Vec<_> = reads.iter().map(|(offset, _)| *offset).collect();
    let behind = 10 + 10 + body.len() as u64;
    assert_eq!(places, [0, behind, 0, behind]);
    assert!(reads.iter().map(|(_, count)| count).sum::<usize>() < 700_000);
    assert_eq!(
        packets(&read(&file, &bytes, 0.), &bytes),
        expected(&info, &frames)
    );
}

#[test]
fn a_long_frame_behind_a_large_picture_takes_one_more_read() {
    // Six channels with 24 bits.
    let info = Info {
        channels: 6,
        bits: 24,
        total: 20 * 4096,
        ..INFO
    };
    let frames = 0..20;
    let frames = frames.map(|number| frame(&info, false, number, 4096, 70_000));
    let frames: Vec<_> = frames.collect();
    let large = [JPEG, &vec![7; 400_000]].concat();
    let bytes = build(&info, &[picture(3, "", &large)], &frames);
    let (file, reads) = follow(&bytes, false);
    assert!(file.is_some());
    assert_eq!(reads.len(), 3, "{reads:?}");
}

#[test]
fn a_tag_in_front_can_hide_what_the_file_is() {
    let info = INFO;
    let title = |size: usize| id3::entry(3, "TIT2", &vec![b'x'; size]);
    let flac = build(&info, &[], &fixed(&info, 3));
    for size in [10, 5000, 300_000] {
        let tag = id3::tag(3, 0, &[title(size)]);
        let start = [&tag[..], &flac].concat();
        assert!(is(&start) && !is(&start[..16]));
        assert!(file::open_only(&start).is_some());
        // Two of them, and something else behind.
        assert!(file::open_only(&[&tag[..], &start].concat()).is_some());
        let other = [&tag[..], &[0xff; 5000]].concat();
        assert!(!is(&other));
        assert!(file::open_only(&other).is_none());
    }
    assert!(!is(b"") && !is(b"fLa") && !is(b"ID3") && !is(&[0; 16]));
}

#[test]
fn only_a_host_without_another_reader_gets_these_files() {
    let bytes = build(&INFO, &[], &fixed(&INFO, 5));
    assert!(file::open_only(&bytes).is_some());
    assert!(file::open(&bytes).is_none());
    assert!(file::open_equipped(&bytes).is_none());
    assert!(file::is_known_alone(&bytes[..16]) && !file::is_known(&bytes[..16]));
    let mut opening = Opening::new(bytes.len() as u64);
    opening.alone();
    assert!(!opening.enough(&bytes));
    opening.equipped();
    // The first bytes tell where to go on, and so does every part of them.
    assert!(opening.enough(&bytes[..16]) && !opening.enough(&[]));
    let mut step = opening.provide(&bytes[..16]);
    while let Step::Read { offset, count } = step {
        assert_eq!(offset, 16);
        step = opening.provide(&bytes[16..][..count]);
    }
    assert!(matches!(step, Step::Done(Some(_))));
}

/// Small files of every kind.
fn all() -> Vec<Vec<u8>> {
    let small = |variable: bool| {
        let step = if variable { 100 } else { 1 };
        let frames = 0..6;
        let frames = frames.map(|at| frame(&INFO, variable, at * step, 100, 30 + at as usize));
        frames.collect::<Vec<_>>()
    };
    let info = Info { total: 600, ..INFO };
    let frames = small(false);
    let texts = comments::block(&["TITLE=One", "ARTIST=Two"]);
    let blocks = [
        index(&INFO, &frames, 2, 0),
        block(4, &texts),
        picture(3, "note", JPEG),
    ];
    let tag = id3::tag(3, 0, &[id3::entry(3, "TIT2", b"\0Other")]);
    let old = [&b"TAG"[..], &[0; 125]].concat();
    vec![
        build(&info, &blocks, &frames),
        [tag, build(&INFO, &[], &small(true)), old].concat(),
    ]
}

#[test]
fn damage_does_no_harm() {
    for good in all() {
        assert!(file::open_only(&good).is_some());
        damage::numbers(&good);
    }
}

#[test]
fn a_length_without_sense_does_no_harm() {
    // No frame is longer than one of this file can be.
    let large = Info {
        most: 65_535,
        channels: 8,
        bits: 32,
        total: 0,
        ..INFO
    };
    let large = build(&large, &[], &fixed(&large, 3));
    for bytes in all().into_iter().chain([large]) {
        damage::lengths(&bytes);
    }
}
