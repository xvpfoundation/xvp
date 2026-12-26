//! Other decoders see the same JPEG pictures. The films are made up and use every part of the
//! format, and FFmpeg agreed with these pictures.
//!
//! The `sketch_jpeg` example compares many more films. To make these again, with FFmpeg:
//!
//! `XVP_WRITE=1 cargo test -p xvp-picture --features lab --test alike_jpeg`

#[cfg(feature = "lab")]
#[path = "ffmpeg/jpeg.rs"]
mod ffmpeg;
#[path = "packets/jpeg.rs"]
mod packets;

use std::{fs, path::Path};
use xvp_picture::{Picture, jpeg::Decoder};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/alike/jpeg");

/// A number in which every sample takes part.
fn print(picture: &Picture) -> String {
    let samples = picture.packed();
    let print = samples.iter().fold(0x811c_9dc5_u32, |sum, sample| {
        (sum ^ u32::from(*sample)).wrapping_mul(0x0100_0193)
    });
    format!("{print:08x}")
}

/// Decode a film of so many packets. Those with two fields have two pictures.
fn prints(stream: &[u8], count: usize) -> Vec<String> {
    let mut decoder = Decoder::default();
    let pictures = packets::pictures(stream);
    let packets = pictures.chunks(pictures.len().div_ceil(count));
    let decode = |(time, packet): (usize, &[&[u8]])| {
        decoder.decode(&packet.concat(), time as i64).unwrap();
        let shown = decoder.shown().unwrap();
        assert_eq!((shown.time, shown.damaged), (time as i64, false));
        print(&shown.picture)
    };
    packets.enumerate().map(decode).collect()
}

/// Compare every film of a list with the numbers next to it.
fn check(list: &str, count: usize) {
    let expected = fs::read_to_string(Path::new(FOLDER).join(list)).unwrap();
    let mut wrong = Vec::new();
    for line in expected.lines() {
        let (name, expected) = line.split_once(' ').unwrap();
        let expected: Vec<_> = expected.split(' ').collect();
        let film = fs::read(Path::new(FOLDER).join(name)).unwrap();
        if prints(&film, expected.len()) != expected {
            wrong.push(name);
        }
    }
    assert_eq!(expected.lines().count(), count);
    assert!(wrong.is_empty(), "other pictures in {}", wrong.join(", "));
}

#[test]
fn ffmpeg_sees_the_same_jpeg_pictures() {
    #[cfg(feature = "lab")]
    if std::env::var("XVP_WRITE").is_ok() {
        write::agreed();
    }
    check("agreed.txt", 36);
}

/// FFmpeg does not know these, or reads them in a way of its own, so nobody agreed with these
/// pictures. They only show that something changed.
#[test]
fn disputed_jpeg_pictures_look_as_before() {
    #[cfg(feature = "lab")]
    if std::env::var("XVP_WRITE").is_ok() {
        write::disputed();
    }
    check("disputed.txt", 12);
}

#[cfg(feature = "lab")]
mod write {
    use super::*;
    use xvp_picture::jpeg::random::{Made, Parts, make};

    /// Larger films say no more.
    const MOST: usize = 3000;

    fn save(list: &str, films: &[(String, Made)]) {
        let mut lines = String::new();
        for (name, made) in films {
            fs::write(Path::new(FOLDER).join(name), made.packets.concat()).unwrap();
            let prints: Vec<_> = made.pictures.iter().map(print).collect();
            lines += &format!("{name} {}\n", prints.join(" "));
        }
        fs::write(Path::new(FOLDER).join(list), lines).unwrap();
    }

    fn compare(made: &Made) -> Result<(), String> {
        ffmpeg::compare(&ffmpeg::Film {
            packets: &made.packets,
            often: &made.often,
            is_rgb: made.parts.rgb,
            has_fields: made.parts.fields,
            pictures: &made.pictures.iter().collect::<Vec<_>>(),
        })
    }

    /// Three films for every mix of the larger parts of the format.
    pub fn agreed() {
        let mut kinds = std::collections::BTreeMap::<_, Vec<_>>::new();
        for seed in 0..4000 {
            let made = make(seed, Parts::PLAIN, 3);
            let has = made.parts;
            let is_better = has.progressive && !has.fields;
            let kind = (is_better, has.fields, has.rgb, has.restarts);
            if made.packets.concat().len() < MOST {
                kinds.entry(kind).or_default().push(made);
            }
        }
        let mut films = Vec::new();
        for (kind, mut all) in kinds.into_values().enumerate() {
            all.sort_by_key(|made| made.packets.concat().len());
            let step = all.len() / 4;
            for (number, made) in all.into_iter().skip(step).step_by(step).take(3).enumerate() {
                compare(&made).unwrap();
                films.push((format!("{kind:02}-{number}.mjpeg"), made));
            }
        }
        save("agreed.txt", &films);
    }

    pub fn disputed() {
        let made = (0..).map(|seed| make(seed, Parts::ALL, 3));
        let wanted = made.filter(|made| {
            let size = made.packets.concat().len();
            (MOST / 3..MOST).contains(&size) && compare(made).is_err()
        });
        let names = (0..12).map(|number| format!("disputed-{number:02}.mjpeg"));
        save("disputed.txt", &names.zip(wanted).collect::<Vec<_>>());
    }
}
