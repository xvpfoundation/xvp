//! Other decoders see the same in MPEG-1 and MPEG-2 streams. These are made up and use every
//! part of the format, and FFmpeg agreed with the pictures: bit for bit if a stream has
//! nothing that decoders round, and up to rounding otherwise.
//!
//! The `sketch_mpeg2` example compares many more streams. To make these again, with FFmpeg:
//!
//! `XVP_WRITE=1 cargo test -p xvp-picture --features lab --test alike_mpeg2`

#[cfg(feature = "lab")]
#[path = "ffmpeg/mpeg2.rs"]
mod ffmpeg;
#[path = "packets/mpeg2.rs"]
mod packets;

use std::{fs, path::Path};
use xvp_picture::{Picture, mpeg2::Decoder};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/alike_mpeg2");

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
    assert!(prints.iter().all(|shown| !shown.damaged));
    prints.iter().map(|shown| print(&shown.picture)).collect()
}

#[test]
fn ffmpeg_sees_the_same() {
    #[cfg(feature = "lab")]
    if std::env::var("XVP_WRITE").is_ok() {
        write::agreed();
    }
    let expected = fs::read_to_string(Path::new(FOLDER).join("agreed.txt")).unwrap();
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
    assert_eq!(expected.lines().count(), 36);
    assert!(wrong.is_empty(), "other pictures in {}", wrong.join(", "));
}

#[cfg(feature = "lab")]
mod write {
    use super::*;
    use xvp_picture::mpeg2::random::{Parts, make};

    /// A stream for every mix of the larger parts of the format.
    pub fn agreed() {
        let mut kinds = std::collections::BTreeMap::<_, Vec<_>>::new();
        for seed in 0..3000 {
            let made = make(seed, Parts::ALL, 6);
            let has = made.parts;
            let kind = (
                has.old,
                has.interlaced,
                has.fields,
                has.tall,
                has.between,
                has.frequencies,
            );
            // One of each kind is much too wide.
            if made.pictures[0].0.width < 200 {
                kinds.entry(kind).or_default().push(made);
            }
        }
        let mut lines = String::new();
        for (kind, mut all) in kinds.into_values().enumerate() {
            // The smallest ones say little.
            all.sort_by_key(|made| made.stream().len());
            let made = &all[all.len() / 3];
            ffmpeg::compare(made).unwrap();
            let name = format!("{kind:02}.m2v");
            let stream = made.stream();
            fs::write(Path::new(FOLDER).join(&name), &stream).unwrap();
            lines += &format!("{name} {}\n", prints(&stream).join(" "));
        }
        fs::write(Path::new(FOLDER).join("agreed.txt"), lines).unwrap();
    }
}
