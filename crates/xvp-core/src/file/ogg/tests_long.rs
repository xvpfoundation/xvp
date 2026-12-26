//! Files that are too long to write down, and how often they are read.

use super::codec::Nature;
use super::codec::tests::{ALL, headers};
use super::page::tests::page;
use super::tests::{LAST, SKIP, end, fill, open, opening, pages, record, song};
use super::{READ, links::LOOK};
use crate::file::{File, Sample, Step};

/// A file that is too long to write down. Its pages are made when somebody reads them.
#[derive(Default)]
struct Long {
    sheets: Vec<(u64, Sheet)>,
    size: u64,
}

/// What it takes to write a page.
struct Sheet {
    flags: u8,
    granule: i64,
    /// The numbers of its stream and of the page.
    place: (u32, u32),
    /// The first byte of all its packets, and how many of this length there are.
    first: u8,
    packets: (usize, usize),
    /// Or the page itself.
    ready: Option<Vec<u8>>,
}

impl Sheet {
    fn len(&self) -> usize {
        let (count, size) = self.packets;
        let made = 27 + count * (size / 255 + 1 + size);
        self.ready.as_ref().map_or(made, Vec::len)
    }

    fn bytes(&self) -> Vec<u8> {
        let (count, size) = self.packets;
        let mut packet = vec![0x55; size];
        packet[0] = self.first;
        let packets = vec![&packet[..]; count];
        let made = || page(self.flags, self.granule, self.place, &packets, false);
        self.ready.clone().unwrap_or_else(made)
    }
}

impl Long {
    fn push(&mut self, sheet: Sheet) {
        let at = self.size;
        self.size += sheet.len() as u64;
        self.sheets.push((at, sheet));
    }

    /// A page, or several, that somebody wrote down.
    fn ready(&mut self, bytes: Vec<u8>) {
        self.push(Sheet {
            flags: 0,
            granule: 0,
            place: (0, 0),
            first: 0,
            packets: (0, 1),
            ready: Some(bytes),
        });
    }

    /// The first pages of a stream.
    fn headers(&mut self, serial: u32, nature: Nature) {
        for page in pages(serial, &headers(nature, &[]), &[], 1) {
            self.ready(page);
        }
    }

    /// A second of Opus with packets of this size, on one page.
    fn sound(&mut self, serial: u32, second: usize, size: usize) {
        self.push(Sheet {
            flags: 0,
            granule: (second as i64 + 1) * 48_000,
            place: (serial, second as u32 + 2),
            first: 0xfc,
            packets: (50, size),
            ready: None,
        });
    }

    /// Pictures of Theora on a page of their own, 25 of them a second. Every 50th needs no
    /// other one, and is larger.
    fn pictures(&mut self, serial: u32, second: usize, size: usize) {
        let large = (10 * size).min(64_000);
        for number in 25 * second as i64..25 * (second as i64 + 1) {
            let after = number % 50;
            self.push(Sheet {
                flags: 0,
                granule: (number - after + 1) << 6 | after,
                place: (serial, number as u32 + 2),
                first: if after == 0 { 0 } else { 0x40 },
                packets: (1, if after == 0 { large } else { size }),
                ready: None,
            });
        }
    }

    fn read(&self, offset: u64, count: usize) -> Vec<u8> {
        let next = self.sheets.partition_point(|(at, _)| *at <= offset);
        let skip = (offset - self.sheets[next - 1].0) as usize;
        let mut bytes = Vec::new();
        for (_, sheet) in &self.sheets[next - 1..] {
            if bytes.len() >= skip + count {
                break;
            }
            bytes.extend(sheet.bytes());
        }
        bytes[skip..skip + count].to_vec()
    }

    /// Open it, and see where it was read for that.
    fn open(&self, nearby: bool) -> (Option<File>, Vec<(u64, usize)>) {
        let mut opening = opening(self.size);
        if nearby {
            opening.nearby();
        }
        let (mut step, mut reads) = (opening.start(), Vec::new());
        loop {
            match step {
                Step::Done(file) => return (file, reads),
                Step::Read { offset, count } => {
                    reads.push((offset, count));
                    step = opening.provide(&self.read(offset, count));
                }
            }
        }
    }

    /// Find a moment, and see what is read for that.
    fn look(&self, file: &File, index: usize, seconds: f64) -> (Option<Sample>, Vec<(u64, usize)>) {
        let (mut cursor, mut reads) = (file.seek(index, seconds).unwrap(), Vec::new());
        loop {
            match file.next(&mut cursor) {
                Step::Done(sample) => return (sample, reads),
                Step::Read { offset, count } => {
                    reads.push((offset, count));
                    cursor.provide(&self.read(offset, count));
                }
            }
        }
    }

    /// The same, but only the number of reads.
    fn seek(&self, file: &File, index: usize, seconds: f64) -> (Option<Sample>, usize) {
        let (sample, reads) = self.look(file, index, seconds);
        (sample, reads.len())
    }
}

/// How many bytes the packets of a second have, the most reads that a seek may take, and
/// how many it may take on average.
type Shape<'a> = (&'a dyn Fn(usize) -> usize, usize, f64);

#[test]
fn a_seek_in_a_long_file_takes_few_reads() {
    // Songs of three and a half minutes, from silence to more than anybody needs.
    let songs = [40, 320, 900, 3, 160, 500, 1200, 80];
    let song = |second: usize| songs[second / 210 % songs.len()];
    let quiet_first = |second: usize| if second < 2000 { 3 } else { 500 };
    let quiet_last = |second: usize| if second < 3500 { 500 } else { 3 };
    let shapes: [Shape<'_>; 5] = [
        (&|_| 320, 1, 1.),
        (&|second| 250 + second * 7919 % 140, 2, 1.1),
        (&song, 12, 5.),
        (&quiet_first, 8, 3.5),
        (&quiet_last, 13, 6.),
    ];
    for (size, most, usual) in shapes {
        let mut long = Long::default();
        long.headers(1, Nature::Opus);
        let mut seconds = 0;
        while long.size < 100_000_000 && seconds < 20_000 {
            long.sound(1, seconds, size(seconds));
            seconds += 1;
        }
        let (file, reads) = long.open(false);
        assert_eq!(reads, [(0, READ), (long.size - LOOK, LOOK as usize)]);
        let file = file.unwrap();
        assert!((file.about().duration - (seconds as f64 - 0.0065)).abs() < 1e-9);
        let mut all = 0;
        for step in 0..25 {
            let at = seconds as f64 * f64::from(step) / 25. + 0.7;
            let (sample, reads) = long.seek(&file, 0, at);
            let time = sample.unwrap().time as f64 / 48_000.;
            assert!((at - 0.121..=at - 0.1).contains(&time), "{at} {time}");
            assert!(reads <= most, "{reads} reads for {at}");
            all += reads;
        }
        assert!(all as f64 / 25. <= usual, "{all} reads in total");
    }
}

/// A film in which each picture has as many bytes as `size` says. Each pair tells from
/// when to when there is sound.
fn long_film(seconds: usize, sound: &[(usize, usize)], size: impl Fn(usize) -> usize) -> Long {
    let mut long = Long::default();
    long.headers(1, Nature::Theora);
    long.headers(2, Nature::Opus);
    // The first pages of all streams come before the other headers.
    long.sheets.swap(1, 2);
    let mut at = 0;
    for (place, sheet) in &mut long.sheets {
        *place = at;
        at += sheet.len() as u64;
    }
    for second in 0..seconds {
        long.pictures(1, second, size(second));
        if sound
            .iter()
            .any(|&(from, to)| from <= second && second < to)
        {
            long.sound(2, second, 160);
        }
    }
    long
}

#[test]
fn a_seek_in_a_long_film_takes_few_reads() {
    let scene = |second: usize| [500, 5_000, 1_500, 200][second / 40 % 4];
    let shapes: [Shape<'_>; 2] = [(&|_| 2_000, 3, 2.), (&scene, 11, 4.5)];
    for (size, most, usual) in shapes {
        let long = long_film(1000, &[(0, 1000)], size);
        let (file, reads) = long.open(false);
        assert_eq!(reads, [(0, READ), (long.size - READ as u64, READ)]);
        let file = file.unwrap();
        let mut all = [0; 2];
        for step in 0..25 {
            let at = 40. * f64::from(step) + 0.7;
            let (sample, reads) = long.seek(&file, 0, at);
            let sample = sample.unwrap();
            assert_eq!(
                (sample.time, sample.key),
                ((at * 25.) as i64 / 50 * 50, true)
            );
            assert!(reads <= most, "{reads} reads for {at}");
            all[0] += reads;
            let (sample, reads) = long.seek(&file, 1, at);
            let time = sample.unwrap().time as f64 / 48_000.;
            assert!((at - 0.121..=at - 0.1).contains(&time), "{at} {time}");
            assert!(reads <= most, "{reads} reads for {at}");
            all[1] += reads;
        }
        assert!(
            all.iter().all(|all| *all as f64 / 25. <= usual),
            "{all:?} reads in total"
        );
    }
}

#[test]
fn a_seek_in_a_film_with_large_pictures_takes_few_reads() {
    // A second of them has one and a half megabytes, and only then comes a page of sound.
    let long = long_film(300, &[(0, 300)], |_| 60_000);
    let (file, reads) = long.open(false);
    assert!(reads.len() <= 6, "{reads:?}");
    let (file, mut all) = (file.unwrap(), 0);
    for step in 0..30 {
        let at = 9.7 * f64::from(step) + 5.3;
        let (sample, reads) = long.seek(&file, 1, at);
        let time = sample.unwrap().time as f64 / 48_000.;
        assert!((at - 0.121..=at - 0.1).contains(&time), "{at} {time}");
        assert!(reads <= 12, "{reads} reads for {at}");
        all += reads;
    }
    assert!(all <= 150, "{all} reads in total");
}

#[test]
fn a_seek_into_a_long_silence_begins_near_the_wanted_moment() {
    let sounds: [&[_]; 3] = [&[(120, 150), (210, 240)], &[(90, 240)], &[(120, 150)]];
    for sound in sounds {
        let long = long_film(240, sound, |_| 2_000);
        let file = long.open(false).0.unwrap();
        // Where the picture of a moment lies.
        let place = |at: f64| {
            let number = (at * 25.) as u32 + 2;
            let mut sheets = long.sheets.iter();
            sheets
                .find(|(_, sheet)| sheet.place == (1, number))
                .unwrap()
                .0
        };
        for at in [40., 85., 95., 119., 135., 149., 155., 180., 209., 230.] {
            let (sample, reads) = long.look(&file, 1, at);
            let next = sound.iter().find(|(_, to)| *to as f64 > at - 0.1);
            let Some(next) = next.map(|(from, _)| at.max(*from as f64 + 0.1)) else {
                assert!(sample.is_none(), "{at}");
                continue;
            };
            let time = sample.unwrap().time as f64 / 48_000.;
            assert!((next - 0.121..=next - 0.1).contains(&time), "{at} {time}");
            // What lies behind the moment is read for the pictures anyway.
            let vain = reads.iter().filter(|(offset, _)| *offset < place(at - 8.));
            assert!(vain.count() <= 10, "{reads:?} for {at}");
        }
    }
}

#[test]
fn a_seek_takes_few_reads_even_if_no_page_has_a_whole_packet() {
    for nature in ALL {
        let packets = song(nature, 6_000, |number| 300 + number * 37 % 90);
        let mut long = Long::default();
        long.ready(fill(nature, &packets, 1));
        let file = open(&long.sheets[0].1.bytes());
        for step in 0..10 {
            let at = end(nature, &packets) * f64::from(step) / 10. + 0.2;
            let (sample, reads) = long.seek(&file, 0, at);
            assert!(sample.is_some() && reads <= 2, "{nature:?} {at} {reads}");
        }
    }
}

#[test]
fn a_stream_can_end_long_before_the_others() {
    let mut long = long_film(1000, &[(0, 300)], |_| 2_000);
    // Its end is not near the end of the file, and nobody goes all the way back for it.
    let (file, reads) = long.open(false);
    let bytes: usize = reads.iter().skip(1).map(|(_, count)| count).sum();
    assert!(reads.len() <= 6 && bytes <= 1024 * 1024 + READ, "{reads:?}");
    let file = file.unwrap();
    assert_eq!(file.about().duration, 1000.);
    for at in [0.7, 150., 299.] {
        let (sample, reads) = long.seek(&file, 1, at);
        let time = sample.unwrap().time as f64 / 48_000.;
        assert!(
            (at - 0.121..=at - 0.1).contains(&time) || at < 1.,
            "{at} {time}"
        );
        assert!(reads <= 10, "{reads} reads for {at}");
    }
    // Behind its end there is nothing, and it takes no reading to the end of the file to know.
    let (sample, reads) = long.seek(&file, 1, 400.);
    assert!(sample.is_none() && reads < 300, "{reads}");
    // Most writers mark the last page.
    let mut sheets = long.sheets.iter_mut().rev();
    let last = sheets.find(|(_, sheet)| sheet.place.0 == 2).unwrap();
    last.1.flags = LAST;
    let (sample, reads) = long.seek(&file, 1, 400.);
    assert!(sample.is_none() && reads < 24, "{reads}");
}

#[test]
fn a_short_file_opens_with_one_read_and_a_long_one_with_two() {
    for (count, opened) in [(50, 1), (2_000, 1), (20_000, 2)] {
        let packets = song(Nature::Opus, count, |_| 100);
        let bytes = record(Nature::Opus, &packets, 50);
        let mut opening = opening(bytes.len() as u64);
        let (mut step, mut reads) = (opening.start(), 0);
        while let Step::Read { offset, count } = step {
            reads += 1;
            step = opening.provide(&bytes[offset as usize..][..count]);
        }
        assert_eq!(reads, opened, "{} bytes", bytes.len());
    }
}

#[test]
fn a_cursor_reads_each_byte_once_and_in_order() {
    for nature in ALL {
        let packets = song(nature, 3_000, |number| 100 + number * 31 % 400);
        let bytes = record(nature, &packets, 20);
        let file = open(&bytes);
        for seconds in [0., 0.6 * end(nature, &packets)] {
            let mut cursor = file.seek(0, seconds).unwrap();
            let (mut at, mut found) = (None, 0);
            loop {
                match file.next(&mut cursor) {
                    Step::Done(None) => break,
                    Step::Done(Some(_)) => found += 1,
                    Step::Read { offset, count } => {
                        // A search may look elsewhere before it finds the first one.
                        assert!(found == 0 || at == Some(offset), "{nature:?} {offset}");
                        cursor.provide(&bytes[offset as usize..][..count]);
                        at = Some(offset + count as u64);
                    }
                }
            }
            assert_eq!(at, Some(bytes.len() as u64));
        }
    }
}

/// How many bytes the packets of a link have in each second.
type Song<'a> = &'a dyn Fn(usize, usize) -> usize;

#[test]
fn the_links_of_a_chain_are_found_with_few_reads() {
    // A radio station, songs with louder and quieter parts, songs that begin quietly, and
    // songs of which each has another bitrate.
    let song = |link: usize, second: usize| {
        let part = 85 + 3 * ((second / 23 * 7919 + link * 31) % 11);
        (250 + link * 7919 % 17 * 6) * part / 100
    };
    let shapes: [(Song<'_>, usize); 4] = [
        (&|_, second| 318 + second % 5, 14),
        (&song, 36),
        (&|_, second| if second < 60 { 10 } else { 400 }, 66),
        (&|link, _| [100, 500, 250, 900][link % 4], 58),
    ];
    for (size, most) in shapes {
        let mut long = Long::default();
        let mut ends = vec![0.];
        for link in 0..12 {
            long.headers(link as u32 + 1, Nature::Opus);
            let seconds = 140 + link * 37 % 130;
            for second in 0..seconds {
                long.sound(link as u32 + 1, second, size(link, second));
            }
            ends.push(ends[link] + seconds as f64 - SKIP as f64 / 48_000.);
        }
        let (file, reads) = long.open(false);
        let file = file.unwrap();
        assert!((file.about().duration - ends[12]).abs() < 1e-9);
        assert!(reads.len() <= most, "{} reads", reads.len());
        assert!(reads[1..].iter().all(|(_, count)| *count as u64 <= LOOK));
        for begin in &ends[..12] {
            for within in [0.05, 90.] {
                let at = begin + within;
                let (sample, reads) = long.seek(&file, 0, at);
                let time = sample.unwrap().time as f64 / 48_000.;
                // At the start of a link nothing in front of it helps the decoder.
                let first = begin - SKIP as f64 / 48_000.;
                let expected = if within < 1. { first } else { at - 0.11 };
                assert!((time - expected).abs() < 0.011, "{at} {time}");
                assert!(reads <= 9, "{reads} reads for {at}");
            }
        }
    }
}

#[test]
fn a_chain_with_a_large_hole_is_declined_soon() {
    // In the second link, near its start or far from it.
    for (hole, second, opens) in [
        (200_000, 5, true),
        (8_000_000, 5, false),
        (3_000_000, 100, false),
    ] {
        let mut long = Long::default();
        for (serial, seconds) in [(1, 10), (2, 400)] {
            long.headers(serial, Nature::Opus);
            for at in 0..seconds {
                if (serial, at) == (2, second) {
                    long.ready(vec![0; hole]);
                }
                long.sound(serial, at, 320);
            }
        }
        let (file, reads) = long.open(false);
        assert_eq!(file.is_some(), opens, "{hole} {second}");
        assert!(reads.len() < 50, "{} reads", reads.len());
    }
}

#[test]
fn a_chain_with_too_many_links_is_only_for_a_device() {
    // Sounds of a tenth of a second.
    let mut long = Long::default();
    for link in 0..300 {
        long.headers(link + 1, Nature::Opus);
        long.push(Sheet {
            flags: LAST,
            granule: 9_600,
            place: (link + 1, 2),
            first: 0xfc,
            packets: (10, 1200),
            ready: None,
        });
    }
    let (file, reads) = long.open(false);
    assert!(file.is_none() && reads.len() < 280, "{} reads", reads.len());
    let (file, _) = long.open(true);
    let each = (9_600 - SKIP) as f64 / 48_000.;
    assert!((file.unwrap().about().duration - 300. * each).abs() < 1e-6);
}

#[test]
fn music_can_begin_before_all_of_the_first_read_is_here() {
    let write = |count| record(Nature::Opus, &song(Nature::Opus, count, |_| 300), 50);
    let bytes = write(6_000);
    let size = bytes.len() as u64;
    let mut counts = (16..READ).step_by(499);
    let least = counts.find(|&count| opening(size).enough(&bytes[..count]));
    let least = least.expect("the first pages are enough");
    // The headers and the first page with sound tell all but the length.
    assert!(least < 16 * 1024, "{least}");
    let Step::Read { offset, .. } = opening(size).provide(&bytes[..least]) else {
        panic!("a file whose last page tells how long it is");
    };
    assert_eq!(offset, size - LOOK);
    // The end of a short one comes with the first read.
    let short = write(400);
    let is_enough = |count| opening(short.len() as u64).enough(&short[..count]);
    assert!(short.len() < READ && !is_enough(short.len() - 1));
    assert!(!(16..short.len()).step_by(4_999).any(is_enough));
}
