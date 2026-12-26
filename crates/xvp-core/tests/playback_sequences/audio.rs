//! Generate valid media with known answers independently of input chunking.

use super::{Events, seeds};
use xvp_core::{icy::Reader, sequence::Sequence};

#[test]
fn fragmented_icy_streams_preserve_audio_and_publish_only_complete_titles() {
    for seed in seeds() {
        let mut r = Events(seed);
        let interval = 512 + r.next(1537) as usize;
        let mut body = Vec::new();
        let mut audio = Vec::new();
        let mut titles = Vec::new();
        for index in 0..6 {
            let bytes = (0..interval).map(|_| r.next(256) as u8).collect::<Vec<_>>();
            body.extend(&bytes);
            audio.extend(bytes);
            if r.next(5) == 0 {
                body.push(0);
                continue;
            }
            let title = match r.next(4) {
                0 => String::new(),
                1 => "البث المباشر".into(),
                _ => format!("Channel {seed} / {index}"),
            };
            let metadata = format!("StreamTitle='{title}';");
            let blocks = metadata.len().div_ceil(16) + r.next(4) as usize;
            body.push(blocks as u8);
            let end = body.len() + blocks * 16;
            body.extend(metadata.as_bytes());
            body.resize(end, 0);
            titles.push((end, title));
        }
        let mut reader = Reader::new(interval).unwrap();
        let mut received = Vec::new();
        let mut published = Vec::new();
        let mut offset = 0;
        while offset < body.len() {
            let end = body
                .len()
                .min(offset + 1 + r.next(2 * interval as u64) as usize);
            while offset < end {
                let n = reader.audio(end - offset);
                if n > 0 {
                    received.extend_from_slice(&body[offset..offset + n]);
                    offset += n;
                } else {
                    let n = (end - offset).min(reader.needed());
                    assert!(
                        n > 0 && reader.accept(&body[offset..offset + n]),
                        "seed {seed}"
                    );
                    offset += n;
                    if let Some(title) = reader.take_title() {
                        published.push((offset, title));
                        assert_eq!(reader.take_title(), None, "seed {seed}");
                    }
                }
            }
        }
        assert_eq!(published, titles, "seed {seed}");
        assert!(received == audio, "seed {seed}");
        assert_eq!(reader.audio(interval + 1), interval, "seed {seed}");
    }
}

#[test]
fn generated_edits_match_independent_interleaved_mix_across_block_boundaries() {
    for seed in seeds() {
        let mut r = Events(seed);
        let rate = [8000, 44100, 48000, 96000][r.next(4) as usize];
        let channels = 1 + r.next(2) as usize;
        let fade = if r.next(3) == 0 {
            0
        } else {
            2 + r.next(63) as usize
        };
        let count = 2 + r.next(5) as usize;
        let seconds = |n: usize| n as f64 / f64::from(rate);
        let mut mixer = Sequence::new(rate, channels, seconds(fade)).unwrap();
        let mut reference = Vec::<f64>::new();
        let mut result = Vec::new();
        for clip in 0..count {
            let start = r.next(96000) as usize;
            let length = if clip == 0 || clip == count - 1 {
                fade
            } else {
                2 * fade
            };
            let length = length.max(1) + r.next(121) as usize;
            let origin = (reference.len() / channels).saturating_sub(fade);
            assert_eq!(
                mixer.begin(seconds(start), seconds(start + length)),
                Some(origin),
                "seed {seed}"
            );
            let mut planes = [Vec::new(), Vec::new()];
            for frame in 0..length {
                for (channel, plane) in planes.iter_mut().take(channels).enumerate() {
                    let value = r.next(2049) as f64 / 1024. - 1.;
                    plane.push(value as f32);
                    let pos = (origin + frame) * channels + channel;
                    if let Some(old) = reference.get_mut(pos) {
                        *old += (value - *old) * frame as f64 / (fade - 1) as f64;
                    } else {
                        reference.push(value);
                    }
                }
            }
            let mut consumed = 0;
            while consumed < length {
                let end = length.min(consumed + 1 + r.next(99) as usize);
                let right = if channels == 1 {
                    &[][..]
                } else {
                    &planes[1][consumed..end]
                };
                let pts = (seconds(start + consumed) * 1e6).round() / 1e6;
                result.extend(
                    mixer
                        .push(pts, &planes[0][consumed..end], right)
                        .unwrap_or_else(|| panic!("seed {seed}")),
                );
                consumed = end;
            }
        }
        let (header, tail) = mixer.finish().unwrap_or_else(|| panic!("seed {seed}"));
        result.extend(tail);
        assert_eq!(result.len(), reference.len() * 4, "seed {seed}");
        let word = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!(
            (word(44), word(52)),
            (reference.len() / channels, result.len()),
            "seed {seed}"
        );
        for (i, (sample, expected)) in result.as_chunks::<4>().0.iter().zip(reference).enumerate() {
            let actual = f64::from(f32::from_le_bytes(*sample));
            assert!(
                (actual - expected).abs() < 2e-7,
                "seed {seed}, sample {i}: {actual} vs {expected}"
            );
        }
    }
}
