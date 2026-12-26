//! Other decoders see the same. The streams are made up and use every part of the format,
//! and FFmpeg agreed with these pictures.
//!
//! The `sketch` example compares many more streams. To make these again, with FFmpeg:
//!
//! `XVP_WRITE=1 cargo test -p xvp-picture --features lab --test alike`

#[cfg(feature = "lab")]
mod ffmpeg;
mod packets;

use std::{fs, path::Path};
use xvp_picture::{Picture, mpeg4::Decoder};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/alike");

/// A number in which every sample takes part.
fn print(picture: &Picture) -> String {
    let samples = picture.packed();
    let print = samples.iter().fold(0x811c_9dc5_u32, |sum, sample| {
        (sum ^ u32::from(*sample)).wrapping_mul(0x0100_0193)
    });
    format!("{print:08x}")
}

fn prints(stream: &[u8]) -> Vec<String> {
    let mut decoder = Decoder::default();
    let mut prints = Vec::new();
    for (time, packet) in packets::packets(stream).into_iter().enumerate() {
        decoder.decode(packet, time as i64).unwrap();
        prints.extend(std::iter::from_fn(|| decoder.shown()));
    }
    decoder.finish();
    prints.extend(std::iter::from_fn(|| decoder.shown()));
    prints.iter().map(|shown| print(&shown.picture)).collect()
}

/// Compare every stream of a list with the numbers next to it.
fn check(list: &str, count: usize) {
    let expected = fs::read_to_string(Path::new(FOLDER).join(list)).unwrap();
    let mut wrong = Vec::new();
    for line in expected.lines() {
        let (name, expected) = line.split_once(' ').unwrap();
        let prints = prints(&fs::read(Path::new(FOLDER).join(name)).unwrap());
        let expected: Vec<_> = expected.split(' ').collect();
        if prints != expected {
            let same = prints.iter().zip(&expected).take_while(|(a, b)| a == b);
            wrong.push(format!("{name} from picture {} on", same.count()));
        }
    }
    assert_eq!(expected.lines().count(), count);
    assert!(wrong.is_empty(), "other pictures in {}", wrong.join(", "));
}

#[test]
fn ffmpeg_sees_the_same() {
    #[cfg(feature = "lab")]
    if std::env::var("XVP_WRITE").is_ok() {
        write::agreed();
    }
    check("agreed.txt", 60);
}

/// FFmpeg reads these in a way of its own, so nobody agreed with these pictures. They only
/// show that something changed.
#[test]
fn disputed_streams_look_as_before() {
    #[cfg(feature = "lab")]
    if std::env::var("XVP_WRITE").is_ok() {
        write::disputed();
    }
    check("disputed.txt", 12);
}

#[cfg(feature = "lab")]
mod write {
    use super::*;
    use xvp_picture::mpeg4::random::{Made, Parts, make};

    fn save(list: &str, streams: &[(String, Made)]) {
        let mut lines = String::new();
        for (name, made) in streams {
            fs::write(Path::new(FOLDER).join(name), made.stream()).unwrap();
            let prints: Vec<_> = made.pictures.iter().map(|one| print(one)).collect();
            lines += &format!("{name} {}\n", prints.join(" "));
        }
        fs::write(Path::new(FOLDER).join(list), lines).unwrap();
    }

    /// Five streams for every mix of the larger parts of the format.
    pub fn agreed() {
        let mut kinds = std::collections::BTreeMap::<_, Vec<_>>::new();
        for seed in 0..2000 {
            let made = make(seed, Parts::PLAIN, 8);
            let has = made.parts;
            let kind = (
                has.between,
                has.interlaced,
                has.quarters,
                has.warps.is_some(),
            );
            kinds.entry(kind).or_default().push(made);
        }
        let mut streams = Vec::new();
        for (kind, mut all) in kinds.into_values().enumerate() {
            // The smallest ones say little.
            all.sort_by_key(|made| made.stream().len());
            for (number, made) in all.into_iter().skip(10).step_by(12).take(5).enumerate() {
                let pictures = made.pictures.iter().map(|picture| &**picture);
                ffmpeg::compare(&made.stream(), pictures).unwrap();
                streams.push((format!("{kind:02}-{number}.m4v"), made));
            }
        }
        save("agreed.txt", &streams);
    }

    pub fn disputed() {
        let seeds = 0..;
        let made = seeds.map(|seed| make(seed, Parts::ALL, 8));
        let wanted = made.filter(|made| {
            let pictures = made.pictures.iter().map(|picture| &**picture);
            made.stream().len() < 1500 && ffmpeg::compare(&made.stream(), pictures).is_err()
        });
        let names = (0..12).map(|number| format!("disputed-{number:02}.m4v"));
        save("disputed.txt", &names.zip(wanted).collect::<Vec<_>>());
    }
}
