//! Another decoder hears the same in layers I and II of MPEG audio. The streams are made up
//! and use every part of the format, and FFmpeg said what is in them.
//!
//! The example `layers` compares many more streams, and every sample of them. To make these
//! again, with FFmpeg:
//!
//! `XVP_WRITE=1 cargo test -p xvp-sound --features lab --test layers`

use std::{fs, path::Path};
use xvp_sound::{
    Error,
    mpeg::{Decoder, packet_len},
};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/layers");

/// Nine rates, and layer I, layer II for one channel, and twice layer II for two.
const COUNT: usize = 36;

/// One number for each block of each channel, in which every sample takes part.
fn prints(samples: &[f32], channels: usize) -> Vec<f64> {
    let block = |block: &[f32], channel: usize| {
        let own = block.iter().skip(channel).step_by(channels);
        let weigh = |(at, sample): (usize, &f32)| {
            // Odd steps around a circle, so no two samples can stand in for each other.
            f64::from(*sample) * (at as f64 * 2.399_963).sin()
        };
        own.enumerate().map(weigh).sum()
    };
    let blocks = samples.chunks(384 * channels);
    let all = blocks.flat_map(|part| (0..channels).map(move |channel| block(part, channel)));
    all.collect()
}

fn play(mut data: &[u8]) -> (Vec<f32>, usize) {
    let mut decoder = Decoder::default();
    let (mut out, mut channels) = (Vec::new(), 0);
    while let Some(len) = packet_len(data) {
        let sound = decoder.decode(&data[..len]).unwrap();
        channels = sound.channels.len();
        for at in 0..sound.len() {
            out.extend(sound.channels.iter().map(|(_, channel)| channel[at]));
        }
        data = &data[len..];
    }
    (out, channels)
}

#[test]
fn ffmpeg_hears_the_same() {
    #[cfg(feature = "lab")]
    if std::env::var("XVP_WRITE").is_ok() {
        write();
    }
    let expected = fs::read_to_string(Path::new(FOLDER).join("expected.txt")).unwrap();
    let mut count = 0;
    for line in expected.lines() {
        let mut words = line.split(' ');
        let name = words.next().unwrap();
        let expected: Vec<f64> = words.map(|word| word.parse().unwrap()).collect();
        let (samples, channels) = play(&fs::read(Path::new(FOLDER).join(name)).unwrap());
        let prints = prints(&samples, channels);
        assert_eq!(prints.len(), expected.len(), "{name}");
        for (at, (own, other)) in prints.iter().zip(&expected).enumerate() {
            let (block, channel) = (at / channels, at % channels);
            assert!(
                (own - other).abs() <= 1e-4 * (1. + other.abs()),
                "{name}: {own} instead of {other} in block {block} of channel {channel}"
            );
        }
        count += 1;
    }
    assert_eq!(count, COUNT);
}

/// FFmpeg finds all these checksums right, too, but for joint stereo in layer I. There it always
/// takes 256 bits, and the standard only those that the frame has.
#[test]
fn the_checksums_of_the_streams_are_right() {
    let mut count = 0;
    for file in fs::read_dir(FOLDER).unwrap() {
        let data = fs::read(file.unwrap().path()).unwrap();
        let mut rest = &data[..];
        while let Some(len) = packet_len(rest) {
            let mut frame = rest[..len].to_vec();
            rest = &rest[len..];
            if frame[1] & 1 == 1 {
                continue;
            }
            // Only after right ones, a wrong one is damage.
            let mut decoder = Decoder::default();
            assert!(decoder.decode(&frame).is_ok() && decoder.decode(&frame).is_ok());
            frame[5] ^= 1;
            assert_eq!(decoder.decode(&frame), Err(Error::Damaged));
            count += 1;
        }
    }
    assert!(count > 50, "only {count} have one");
}

#[cfg(feature = "lab")]
fn write() {
    use std::fmt::Write;
    use xvp_sound::mpeg::random::{Shape, stream};

    let mut lines = String::new();
    for number in 0..COUNT as u64 {
        // A small one of many streams.
        let shape = Shape::new(number);
        let streams = (0..40).map(|seed| stream(shape, 5, 40 * number + seed));
        let mut streams: Vec<_> = streams
            .map(|frames| [silence(&frames), frames].concat())
            .collect();
        streams.sort_by_key(|frames| frames.iter().map(Vec::len).sum::<usize>());
        let data = streams[8].concat();
        let codec = shape.codec();
        let name = format!("{number:02}-{}.{codec}", shape.rate);
        let path = Path::new(FOLDER).join(&name);
        fs::write(&path, &data).unwrap();
        let ffmpeg = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "mp3", "-c:a", &format!("{codec}float")])
            .arg("-i")
            .arg(&path)
            .args(["-f", "f32le", "-"])
            .output();
        let out = ffmpeg.unwrap().stdout;
        let (samples, _) = out.as_chunks::<4>();
        let samples: Vec<_> = samples
            .iter()
            .map(|&four| f32::from_le_bytes(four))
            .collect();
        let (own, channels) = play(&data);
        assert_eq!(own.len(), samples.len(), "{name}");
        lines += &name;
        for print in prints(&samples, channels) {
            write!(lines, " {print:.5}").unwrap();
        }
        lines.push('\n');
    }
    fs::write(Path::new(FOLDER).join("expected.txt"), lines).unwrap();
}

/// The first frame without any sound. FFmpeg starts to read where two frames in a row have
/// the same mode.
#[cfg(feature = "lab")]
fn silence(frames: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut silent = vec![0; frames[0].len()];
    silent[..4].copy_from_slice(&frames[0][..4]);
    // It has no checksum.
    silent[1] |= 1;
    vec![silent]
}
