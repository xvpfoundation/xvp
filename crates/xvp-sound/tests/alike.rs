//! Other decoders hear the same. The streams are made up and use every part of the
//! formats, and FFmpeg said what is in them.
//!
//! `npm run lab:sound` compares many more streams, and every sample of them. To make
//! these again, with FFmpeg:
//!
//! `XVP_WRITE=1 cargo test -p xvp-sound --features lab --test alike`

use std::{fs, path::Path};
use xvp_sound::ac3::{Decoder, packet_len};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/alike");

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
    let blocks = samples.chunks(256 * channels);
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
    assert_eq!(count, 2 * KINDS.len());
}

/// Whether a stream is enhanced, its channel mode, and where extra channels belong.
const KINDS: [(bool, usize, Option<u32>); 17] = {
    let mut kinds = [(true, 7, Some(0x1a00)); 17];
    let mut mode = 0;
    while mode < 8 {
        kinds[mode] = (false, mode, None);
        kinds[8 + mode] = (true, mode, None);
        mode += 1;
    }
    kinds
};

#[cfg(feature = "lab")]
fn write() {
    use std::fmt::Write;
    use xvp_sound::ac3::random::{Shape, stream};

    let mut lines = String::new();
    for (kind, &(enhanced, mode, extra)) in KINDS.iter().enumerate() {
        // The smallest of many streams that have more than one frame.
        let shape = |seed: u64| Shape {
            enhanced,
            rate: (seed % 3) as usize,
            mode,
            low: seed.is_multiple_of(2),
            exact: true,
            extra,
        };
        let mut streams: Vec<_> = (0..60).map(|seed| stream(shape(seed), 3, seed)).collect();
        streams.sort_by_key(Vec::len);
        for (number, data) in streams[10..12].iter().enumerate() {
            let end = if enhanced { "eac3" } else { "ac3" };
            let name = format!("{kind:02}-{number}.{end}");
            let path = Path::new(FOLDER).join(&name);
            fs::write(&path, data).unwrap();
            let ffmpeg = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-f", end, "-i"])
                .arg(&path)
                .args(["-f", "f32le", "-"])
                .output();
            let out = ffmpeg.unwrap().stdout;
            let (samples, _) = out.as_chunks::<4>();
            let samples: Vec<_> = samples
                .iter()
                .map(|&four| f32::from_le_bytes(four))
                .collect();
            let (_, channels) = play(data);
            lines += &name;
            for print in prints(&samples, channels) {
                write!(lines, " {print:.6}").unwrap();
            }
            lines.push('\n');
        }
    }
    fs::write(Path::new(FOLDER).join("expected.txt"), lines).unwrap();
}
