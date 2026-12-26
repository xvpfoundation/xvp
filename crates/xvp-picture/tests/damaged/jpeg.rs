//! The same for films of JPEG pictures.

use super::change::{Random, damage};
use super::{PATIENCE, number};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;
use std::time::Instant;
use xvp_picture::jpeg::{Decoder, Shown, describe};

#[path = "../packets/jpeg.rs"]
mod packets;

/// Films that other decoders agree on, and some that they dispute.
static FILMS: LazyLock<Vec<Vec<u8>>> = LazyLock::new(|| {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/alike/jpeg");
    let files = std::fs::read_dir(folder).unwrap();
    let paths = files.map(|file| file.unwrap().path());
    let mut paths: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|end| end == "mjpeg"))
        .collect();
    paths.sort();
    let films = paths.iter().map(|path| std::fs::read(path).unwrap());
    films.collect()
});

/// Run a check for many numbers, and say which one fails.
fn try_all(name: &str, usual: u64, check: impl Fn(&mut Random, &mut Decoder)) {
    let count = number("XVP_INPUTS").unwrap_or(usual);
    let all = number("XVP_INPUT").map_or(0..count, |only| only..only + 1);
    for input in all {
        let begin = Instant::now();
        let run = AssertUnwindSafe(|| {
            let random = &mut Random::new(name, input);
            let mut decoder = Decoder::default();
            check(random, &mut decoder);
            recovers(random, decoder);
        });
        assert!(catch_unwind(run).is_ok(), "{name}: input {input} failed");
        let took = begin.elapsed();
        assert!(took < PATIENCE, "{name}: input {input} took {took:?}");
    }
}

/// Decode packets. Each gives one complete picture at once, or an error and none.
fn play(decoder: &mut Decoder, packets: &[Vec<u8>]) -> Vec<Shown> {
    let mut all = Vec::new();
    for (time, packet) in (0..).zip(packets) {
        let result = decoder.decode(packet, time);
        let Some(shown) = decoder.shown() else {
            assert!(result.is_err() || packet.is_empty());
            continue;
        };
        assert!(result.is_ok() && shown.time == time && decoder.shown().is_none());
        let picture = &shown.picture;
        assert!(picture.width > 0 && picture.height > 0);
        for (plane, shrink) in picture.planes.iter().zip([1, 2, 2]) {
            assert!(plane.stride * shrink >= picture.width);
            let lines = plane.samples.len() / plane.stride;
            assert!(lines * shrink >= picture.height);
            // Nothing is smaller than a bit for each block of 64 samples.
            assert!(picture.width * picture.height <= 2 * 64 * 16 * 8 * packet.len());
        }
        all.push(shown);
    }
    decoder.finish();
    all
}

/// The packets of a film. Two pictures of the same size can be the fields of one.
fn split(random: &mut Random, film: &[u8]) -> Vec<Vec<u8>> {
    let together = 1 + random.below(2);
    let pictures = packets::pictures(film);
    pictures.chunks(together).map(|all| all.concat()).collect()
}

/// Nothing of what was wrong stays but tables, which belong to the file: a good film looks as
/// if it was the first one.
fn recovers(random: &mut Random, mut used: Decoder) {
    let film = random.pick(&FILMS);
    let packets = split(random, film);
    used.configure(&[]).unwrap();
    let again = play(&mut used, &packets);
    let first = play(&mut Decoder::default(), &packets);
    assert_eq!((again.len(), first.len()), (packets.len(), packets.len()));
    for (again, first) in again.iter().zip(&first) {
        assert!(again.time == first.time && again.damaged == first.damaged);
        assert!(again.picture.packed() == first.picture.packed());
    }
}

#[test]
fn damaged_jpeg_films_show_what_is_left() {
    try_all("jpeg", 600, |random, decoder| {
        let [film, other] = [random.pick(&FILMS), random.pick(&FILMS)];
        let film = damage(random, film, other);
        let _ = describe(&film);
        let _ = decoder.configure(&film);
        let packets = split(random, &film);
        play(decoder, &packets);
    });
}

#[test]
fn damaged_jpeg_packets_show_what_is_left() {
    try_all("jpeg packets", 600, |random, decoder| {
        let [film, other] = [random.pick(&FILMS), random.pick(&FILMS)];
        let others = split(random, other);
        let mut packets = Vec::new();
        for packet in split(random, film) {
            // Lost, twice, cut short, in another order, or with one of another film.
            match random.below(8) {
                0 => {}
                1 => packets.extend([packet.clone(), packet]),
                2 => packets.push(packet[..random.below(packet.len())].to_vec()),
                3 => packets.insert(random.below(packets.len()), packet),
                4 => packets.push(damage(random, &packet, other)),
                5 => packets.push([packet, random.pick(&others).clone()].concat()),
                _ => packets.push(packet),
            }
        }
        play(decoder, &packets);
    });
}

#[test]
fn noise_is_not_a_jpeg_picture() {
    try_all("jpeg noise", 600, |random, decoder| {
        // Often it follows a good beginning, and markers make it look like more.
        let film = random.pick(&FILMS);
        let good = split(random, film);
        let mut packets = good[..random.below(good.len())].to_vec();
        let picture = random.pick(&good);
        let mut noise = picture[..random.below(picture.len())].to_vec();
        for _ in 0..random.below(12) {
            let names = [
                0xc0, 0xc2, 0xc4, 0xd0, 0xd3, 0xd9, 0xda, 0xda, 0xdb, 0xdc, 0xdd, 0xe0,
            ];
            noise.extend([0xff, *random.pick(&names), 0, random.below(80) as u8]);
            for _ in 0..random.below(200) {
                noise.push(random.any() as u8);
            }
        }
        packets.push(noise);
        play(decoder, &packets);
    });
}
