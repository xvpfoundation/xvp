use super::{
    Decoder, MOST, PATIENCE, checksum,
    filter::{BANDS, Slow},
    frame::Frame,
    header::Header,
    packet_len,
    random::*,
    window,
};
use crate::{Error, Place, Sound, bits::Bits};
use std::{f64::consts::PI, iter, sync::LazyLock};

/// A stream of every shape, frame by frame.
static STREAMS: LazyLock<Vec<(Shape, Vec<Vec<u8>>)>> = LazyLock::new(|| {
    let shapes = (0..Shape::COUNT).map(|number| (number, Shape::new(number)));
    let streams = shapes.map(|(number, shape)| (shape, stream(shape, 4, number + 1)));
    streams.collect()
});

/// A frame that has the wanted number of channels and a checksum or none.
fn find(simple: bool, mono: bool, has_checksum: bool) -> Vec<Vec<u8>> {
    let shape = Shape {
        simple,
        mono,
        rate: 48_000,
        free: false,
    };
    let frames = (1..).flat_map(|seed| stream(shape, 1, seed));
    let fits = frames.filter(|frame| (frame[1] & 1 == 0) == has_checksum);
    fits.take(12).collect()
}

fn play(decoder: &mut Decoder, frames: &[Vec<u8>]) -> Vec<Result<Sound, Error>> {
    frames.iter().map(|frame| decoder.decode(frame)).collect()
}

#[test]
fn every_shape_plays_all_its_channels() {
    for (shape, frames) in STREAMS.iter() {
        for sound in play(&mut Decoder::default(), frames) {
            let sound = sound.unwrap();
            assert_eq!(sound.rate, shape.rate);
            assert_eq!(sound.len(), if shape.simple { 384 } else { 1152 });
            let places: Vec<_> = sound.channels.iter().map(|(place, _)| *place).collect();
            if shape.mono {
                assert_eq!(places, [Place::Center]);
            } else {
                assert_eq!(places, [Place::Left, Place::Right]);
            }
            for (_, samples) in &sound.channels {
                assert_eq!(samples.len(), sound.len());
                assert!(samples.iter().all(|sample| sample.is_finite()));
            }
        }
    }
}

#[test]
fn the_streams_use_every_part_of_the_format() {
    let mut seen = std::collections::BTreeSet::new();
    for (shape, frames) in STREAMS.iter() {
        let more = stream(*shape, 40, 1000);
        for data in frames.iter().chain(&more) {
            let mut bits = Bits::new(data);
            let header = Header::read(&mut bits).unwrap();
            let kind = (header.simple, header.lower);
            seen.insert(("speed", kind, header.speed.unwrap_or(0) as u32));
            seen.insert(("bound", kind, header.bound as u32));
            seen.insert(("length", kind, header.padded.into()));
            let mut bits = Bits::new(&data[super::body(&header) / 8..]);
            let frame = Frame::read(&header, &mut bits, 8 * data.len()).unwrap();
            for line in frame.lines() {
                seen.insert(("steps", kind, line.steps));
                seen.insert(("choice", kind, line.choices[0]));
                seen.insert(("band", kind, line.band as u32));
            }
        }
    }
    let count = |what: &str, simple: bool, lower: bool| {
        let fits = |(other, kind, _): &&(_, _, _)| *other == what && *kind == (simple, lower);
        seen.iter().filter(fits).count()
    };
    for lower in [false, true] {
        // Free format is one more speed. Without a bound there are five of those.
        for simple in [false, true] {
            assert_eq!(count("speed", simple, lower), 15);
            assert_eq!(count("bound", simple, lower), 5);
            assert_eq!(count("length", simple, lower), 2);
        }
        assert_eq!(count("steps", true, lower), 14);
        assert_eq!(count("band", true, lower), 32);
        assert_eq!(count("choice", false, lower), 4);
        assert_eq!(count("band", false, lower), 30);
    }
    assert_eq!(count("steps", false, false), 17);
    assert_eq!(count("steps", false, true), 15);
}

#[test]
fn a_stream_falls_into_its_frames() {
    for (shape, frames) in STREAMS.iter() {
        let all = frames.concat();
        let mut rest = &all[..];
        for frame in frames {
            assert_eq!(packet_len(rest), Some(frame.len()), "{shape:?}");
            rest = &rest[frame.len()..];
        }
        assert_eq!(packet_len(rest), None);
    }
}

#[test]
fn a_frame_without_a_length_does_not_end_within_its_values() {
    let free = STREAMS.iter().filter(|(shape, _)| shape.free);
    let mut tried = 0;
    for (shape, frames) in free {
        let mut frame = frames[0].clone();
        let header = Header::read(&mut Bits::new(&frame)).unwrap();
        let body = super::body(&header) / 8;
        let read = Frame::read(&header, &mut Bits::new(&frame[body..]), 8 * frame.len());
        let end = body + read.unwrap().size / 8;
        if end < body + 100 {
            continue;
        }
        // The values look like the start of another frame.
        let start: [u8; 4] = *frame.first_chunk().unwrap();
        frame[end - 4..end].copy_from_slice(&start);
        let both = [&frame[..], &frames[1]].concat();
        assert_eq!(packet_len(&both), Some(frame.len()), "{shape:?}");
        tried += 1;
    }
    assert!(tried > 10, "{tried}");
}

#[test]
fn a_packet_can_have_several_frames() {
    for (shape, frames) in STREAMS.iter() {
        let one = Decoder::default().decode(&frames.concat()).unwrap();
        let parts = play(&mut Decoder::default(), frames);
        for (at, (_, samples)) in one.channels.iter().enumerate() {
            let parts = parts.iter().flatten();
            let own: Vec<f32> = parts.flat_map(|part| part.channels[at].1.clone()).collect();
            assert_eq!(*samples, own, "{shape:?}");
        }
    }
}

#[test]
fn what_stands_between_two_frames_is_skipped() {
    let (_, frames) = &STREAMS[0];
    let more = b"\x7f\xf0 more channels";
    let packet = [&frames[0][..], more, &frames[1], more].concat();
    let sound = Decoder::default().decode(&packet).unwrap();
    assert_eq!(sound.len(), 2 * 1152);
    assert_eq!(Ok(sound), Decoder::default().decode(&frames[..2].concat()));
}

#[test]
fn after_a_jump_a_stream_sounds_as_if_it_began_there() {
    for (_, frames) in STREAMS.iter() {
        let mut decoder = Decoder::default();
        let first = play(&mut decoder, frames);
        decoder.reset();
        assert_eq!(play(&mut decoder, frames), first);
    }
}

/// Broken packets are refused or play, and those behind them play as before, as soon as the
/// filter has forgotten them.
#[test]
fn damage_ends_with_the_packet() {
    let count = std::env::var("XVP_INPUTS").ok();
    let count = count.map_or(12, |count| count.parse().unwrap());
    let mut random = Random(7);
    let mut next = move |below: usize| random.next() as usize % below;
    let mut refused = 0;
    for (shape, frames) in STREAMS.iter() {
        let clean = play(&mut Decoder::default(), &frames[1..]);
        for _ in 0..count {
            let mut decoder = Decoder::default();
            assert!(decoder.decode(&frames[next(4)]).is_ok());
            let mut broken = frames[..=next(3)].concat();
            match next(4) {
                0 => broken.truncate(next(broken.len())),
                1 => {
                    for _ in 0..=next(8) {
                        let at = next(broken.len());
                        broken[at] ^= 1 << next(8);
                    }
                }
                2 => {
                    let at = next(broken.len());
                    broken.drain(at..(at + next(200)).min(broken.len()));
                }
                // What is behind the header is noise.
                _ => broken[4..].fill_with(|| next(256) as u8),
            }
            let failed = decoder.decode(&broken).is_err();
            refused += usize::from(failed);
            let after = play(&mut decoder, &frames[1..]);
            // The filter hears 15 steps of 32 samples back.
            let from = if failed { 0 } else { 15 * BANDS };
            for channel in 0..if shape.mono { 1 } else { 2 } {
                let all = |sounds: &[Result<Sound, Error>]| {
                    let sounds = sounds.iter().map(|sound| sound.as_ref().unwrap());
                    let samples = sounds.map(|sound| sound.channels[channel].1.clone());
                    samples.collect::<Vec<_>>().concat()
                };
                let (after, clean) = (all(&after), all(&clean));
                let wrong = (from..clean.len()).find(|&at| after[at] != clean[at]);
                assert_eq!(wrong, None, "{shape:?}");
            }
        }
    }
    assert!(refused > 100, "only {refused} were refused");
}

#[test]
fn noise_does_no_harm() {
    let count = std::env::var("XVP_INPUTS").ok();
    let count = count.map_or(3000, |count| 100 * count.parse::<usize>().unwrap());
    let mut random = Random(11);
    let mut decoder = Decoder::default();
    let mut heard = 0;
    for _ in 0..count {
        let len = random.next() as usize % 900;
        let mut noise: Vec<u8> = (0..len).map(|_| random.next() as u8).collect();
        // Nearly all of it would be refused at once.
        if let [first, second, ..] = &mut noise[..] {
            (*first, *second) = (0xff, *second | 0xe0);
        }
        packet_len(&noise);
        if let Ok(sound) = decoder.decode(&noise) {
            heard += 1;
            let mut samples = sound.channels.iter().flat_map(|(_, samples)| samples);
            assert!(samples.all(|sample| sample.is_finite()));
        }
    }
    assert!(heard > 0);
}

#[test]
fn a_damaged_frame_costs_nothing_but_itself() {
    let frames = find(false, false, true);
    let mut broken = frames[..6].to_vec();
    broken[2][5] ^= 1;
    broken[5][5] ^= 1;
    let mut decoder = Decoder::default();
    let sound = decoder.decode(&broken.concat()).unwrap();
    assert_eq!(sound.len(), 6 * 1152);
    // The others start from silence, as they do after a jump.
    let mut other = Decoder::default();
    let before = other.decode(&frames[..2].concat()).unwrap();
    other.reset();
    let after = other.decode(&frames[3..5].concat()).unwrap();
    for (at, (_, samples)) in sound.channels.iter().enumerate() {
        assert_eq!(samples[..2 * 1152], before.channels[at].1);
        assert_eq!(samples[2 * 1152..3 * 1152], [0.; 1152]);
        assert_eq!(samples[3 * 1152..5 * 1152], after.channels[at].1);
        assert_eq!(samples[5 * 1152..], [0.; 1152]);
    }
    // With nothing else in the packet, there is no sound at all.
    assert_eq!(decoder.decode(&broken[2]), Err(Error::Damaged));
}

#[test]
fn the_start_of_a_frame_without_its_end_changes_nothing() {
    for (shape, frames) in STREAMS.iter().filter(|(shape, _)| !shape.free) {
        let half = &frames[1][..frames[1].len() / 2];
        let (mut cut, mut whole) = (Decoder::default(), Decoder::default());
        let packet = [&frames[0][..], half].concat();
        assert_eq!(cut.decode(&packet), whole.decode(&frames[0]), "{shape:?}");
        assert_eq!(cut.decode(&frames[2]), whole.decode(&frames[2]));
    }
}

#[test]
fn a_packet_has_one_rate() {
    let [fast, slow] = [0, 4].map(|at| &STREAMS[at].1);
    let packet = [&fast[0][..], &slow[0], &fast[1]].concat();
    let sound = Decoder::default().decode(&packet);
    assert_eq!(sound, Decoder::default().decode(&fast[..2].concat()));
}

#[test]
fn a_wrong_checksum_counts_once_the_stream_has_had_right_ones() {
    for simple in [false, true] {
        let frames = find(simple, false, true);
        let mut broken = frames.clone();
        for frame in &mut broken {
            frame[4] ^= 0x40;
        }
        let mut decoder = Decoder::default();
        // How many are refused until the decoder gives up on the checksums.
        let mut refused = |right: usize| {
            let right = play(&mut decoder, &frames[..right]);
            assert!(right.iter().all(Result::is_ok));
            let outcomes = play(&mut decoder, &broken);
            let refused = outcomes.iter().take_while(|sound| sound.is_err()).count();
            assert!(outcomes[refused..].iter().all(Result::is_ok));
            refused
        };
        // This writer may not know how, and is right once by accident.
        assert_eq!(refused(0), 0);
        assert_eq!(refused(1), 1);
        assert_eq!(refused(2), PATIENCE as usize);
        assert_eq!(refused(12), PATIENCE as usize);
    }
}

#[test]
fn a_checksum_protects_everything_up_to_the_scale_factors() {
    for simple in [false, true] {
        for data in find(simple, false, true) {
            let header = Header::read(&mut Bits::new(&data)).unwrap();
            let frame = Frame::read(&header, &mut Bits::new(&data[6..]), 8 * data.len());
            let protected = frame.unwrap().protected;
            let right = checksum(&data, protected);
            assert_eq!(right.to_be_bytes(), data[4..6]);
            for at in 0..48 + protected + 8 {
                let mut broken = data.clone();
                broken[at / 8] ^= 128 >> (at % 8);
                let counts = (16..32).contains(&at) || (48..48 + protected).contains(&at);
                assert_eq!(checksum(&broken, protected) != right, counts, "{at}");
            }
        }
    }
}

#[test]
fn a_frame_that_ends_early_is_damaged() {
    for (shape, frames) in STREAMS.iter().filter(|(shape, _)| !shape.free) {
        let frame = &frames[0];
        for len in [0, 1, 3, 4, 5, 6, 20, frame.len() - 1] {
            let cut = Decoder::default().decode(&frame[..len]);
            assert_eq!(cut, Err(Error::Damaged), "{shape:?}, {len}");
        }
    }
}

#[test]
fn a_frame_that_gives_away_more_than_it_has_is_damaged() {
    // 32 kbit/s, and every band wants as many bits as it can have.
    let mut frame = vec![0xff; 96];
    frame[..4].copy_from_slice(&[0xff, 0xfd, 0x14, 0xc0]);
    assert_eq!(packet_len(&frame), Some(96));
    assert_eq!(Decoder::default().decode(&frame), Err(Error::Damaged));
    // Without any, it is silent.
    frame[4..].fill(0);
    let sound = Decoder::default().decode(&frame).unwrap();
    assert_eq!(sound.channels, [(Place::Center, vec![0.; 1152])]);
}

#[test]
fn layer_iii_is_for_others_unless_the_stream_was_ours() {
    let mut frame = vec![0; 417];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    let mut decoder = Decoder::default();
    assert_eq!(decoder.decode(&frame), Err(Error::Unsupported));
    assert!(decoder.decode(&STREAMS[0].1[0]).is_ok());
    // One wrong bit in a header makes a layer III out of a layer II.
    assert_eq!(decoder.decode(&frame), Err(Error::Damaged));
}

#[test]
fn nothing_else_is_taken_for_a_frame() {
    for data in [
        &b""[..],
        b"\xff",
        b"\xff\xfd",
        b"RIFF    WAVEfmt ",
        &[0; 64],
        &[255; 64],
        // The version, the layer, the speed and the rate are not in use.
        b"\xff\xed\xa4\x00",
        b"\xff\xf9\xa4\x00",
        b"\xff\xfd\xf4\x00",
        b"\xff\xfd\xac\x00",
    ] {
        assert_eq!(packet_len(data), None);
        assert_eq!(Decoder::default().decode(data), Err(Error::Damaged));
    }
}

#[test]
fn a_small_packet_cannot_fill_the_memory() {
    // The shortest frames there are, all of them silent.
    let mut frame = [0; 48];
    frame[..4].copy_from_slice(&[0xff, 0xf5, 0x14, 0x00]);
    assert_eq!(packet_len(&frame), Some(48));
    let sound = Decoder::default().decode(&frame.repeat(2000)).unwrap();
    assert!((MOST..MOST + 1152).contains(&sound.len()));
}

#[test]
fn both_sides_go_on_from_a_sound_in_the_middle() {
    let mono = find(false, true, false);
    let mut silent = vec![0; 576];
    silent[..4].copy_from_slice(&[0xff, 0xfd, 0xa4, 0x00]);
    let mut decoder = Decoder::default();
    let loud = mono.iter().find(|frame| {
        let sound = decoder.decode(frame).unwrap();
        sound.channels[0].1[1000..]
            .iter()
            .any(|sample| sample.abs() > 0.1)
    });
    assert!(loud.is_some());
    let sound = decoder.decode(&silent).unwrap();
    let [(_, left), (_, right)] = &sound.channels[..] else {
        panic!("{sound:?}");
    };
    assert!(left.iter().any(|sample| *sample != 0.));
    assert_eq!(left, right);
}

/// The analysis filter of clause C.1.3, and how loud each band is at each step.
fn analyze(sound: &[f64]) -> Vec<[f64; BANDS]> {
    let turns: Vec<[f64; 64]> = (0..BANDS)
        .map(|band| {
            let angle = |k: usize| (2 * band + 1) as f64 * (k as f64 - 16.) * PI / 64.;
            std::array::from_fn(|k| angle(k).cos())
        })
        .collect();
    let mut past = vec![0.; 512];
    let steps = sound.as_chunks::<BANDS>().0.iter().map(|new| {
        past.truncate(512 - BANDS);
        past.splice(0..0, new.iter().rev().copied());
        let part = |k: usize| {
            let places = (k..512).step_by(64);
            let values = places.map(|at| past[at] * f64::from(window::at(at)) / 65536. / 32.);
            values.sum::<f64>()
        };
        let parts: [f64; 64] = std::array::from_fn(part);
        std::array::from_fn(|band| (0..64).map(|k| turns[band][k] * parts[k]).sum())
    });
    steps.collect()
}

/// ISO/IEC 11172-4 sends a sweep from 20 Hz to 10 kHz, 20 dB below the loudest, through a
/// decoder. One of full accuracy differs from a perfect one by less than one step of 16 bits
/// over the root of twelve on average, and never by more than two steps.
#[test]
fn a_sweep_is_as_exact_as_the_standard_demands_and_comes_back() {
    const FRAMES: usize = 250;
    let rate = 44_100.;
    let length = (FRAMES * 384) as f64 / rate;
    let sweep: Vec<f64> = (0..FRAMES * 384)
        .map(|at| {
            let time = at as f64 / rate;
            0.1 * (2. * PI * (20. * time + (10_000. - 20.) * time * time / 2. / length)).sin()
        })
        .collect();
    // Layer I with 448 kbit/s, one channel, and 15 bits for each value of the lower bands.
    let steps = 32767.;
    let mut decoder = Decoder::default();
    let mut slow = Slow::new();
    let (mut found, mut wanted) = (Vec::new(), Vec::new());
    for part in analyze(&sweep).as_chunks::<12>().0 {
        let mut bits = String::from("11111111111111111110000000000000");
        bits.replace_range(12..32, "11111110000011000000");
        let used = 16;
        bits += &"1110".repeat(used);
        bits += &"0000".repeat(BANDS - used);
        // The smallest scale that is large enough.
        let scale = |number: i32| 2_f64.powf(1. - f64::from(number) / 3.);
        let numbers: Vec<i32> = (0..used)
            .map(|band| {
                let loudest = part
                    .iter()
                    .fold(0_f64, |most, step| most.max(step[band].abs()));
                (0..62).rev().find(|&at| scale(at) > loudest).unwrap()
            })
            .collect();
        bits.extend(numbers.iter().map(|number| format!("{number:06b}")));
        for step in part {
            let mut values = [0.; BANDS];
            for band in 0..used {
                let scale = scale(numbers[band]);
                let code = ((step[band] / scale * steps + steps - 1.) / 2.).round();
                let code = code.clamp(0., steps - 1.);
                bits += &format!("{:015b}", code as u32);
                values[band] = (2. * code - (steps - 1.)) / steps * scale;
            }
            wanted.extend(slow.step(values));
        }
        let header = &bits[..32];
        let byte = |bits: &[u8]| u8::from_str_radix(str::from_utf8(bits).unwrap(), 2);
        let mut frame: Vec<u8> = bits
            .as_bytes()
            .chunks(8)
            .map(|bits| byte(&[bits, &b"00000000"[bits.len()..]].concat()).unwrap())
            .collect();
        let size = packet_len(&frame).unwrap_or_else(|| panic!("{header}"));
        assert!(frame.len() <= size, "{} of {size} bytes", frame.len());
        frame.resize(size, 0);
        found.extend(decoder.decode(&frame).unwrap().channels.remove(0).1);
    }
    let differences = || iter::zip(&found, &wanted).map(|(a, b)| f64::from(*a) - b);
    let square: f64 = differences().map(|error| error * error).sum();
    let mean = (square / found.len() as f64).sqrt();
    let most = differences().fold(0_f64, |most, error| most.max(error.abs()));
    println!("{mean:.1e} on average, {most:.1e} at most");
    // The standard asks for 8.8e-6 and 6.1e-5.
    assert!(mean < 2_f64.powi(-15) / 12_f64.sqrt() / 100., "{mean:e}");
    assert!(most < 2_f64.powi(-14) / 100., "{most:e}");
    // Both filters together keep it for 481 samples.
    let late = iter::zip(&found[481..], &sweep).map(|(a, b)| (f64::from(*a) - b).abs());
    let most = late.fold(0_f64, f64::max);
    assert!(most < 1e-4, "{most:e}");
}
