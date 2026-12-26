//! What a file with nothing but sound can never make its reader do: ask for bytes that are
//! not there, or go on without an end.

use super::{File, Opening, Step, finish, samples};

/// Read a file with a wrong byte at every place, with several wrong numbers, and up to
/// every place.
pub fn numbers(good: &[u8]) {
    for at in 0..good.len() {
        for value in [0, 1, 0x7f, 0x80, 0xff] {
            let mut bad = good.to_vec();
            bad[at] = value;
            read(&bad);
        }
        read(&good[..at]);
    }
    let mut random = 0x5eed_u64;
    let mut roll = |sides: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random as usize % sides
    };
    for _ in 0..3000 {
        let mut bad = good.to_vec();
        for _ in 0..=roll(3) {
            let at = roll(bad.len() - 8);
            let value = match roll(4) {
                0 => u64::MAX,
                1 => 0,
                2 => 1 << roll(64),
                _ => roll(usize::MAX) as u64,
            };
            let size = 1 << roll(4);
            bad[at..at + size].copy_from_slice(&value.to_le_bytes()[..size]);
        }
        read(&bad);
    }
}

fn opening(size: u64, nearby: bool) -> Opening {
    let mut opening = Opening::new(size);
    opening.equipped();
    opening.alone();
    if nearby {
        opening.nearby();
    }
    opening
}

fn read(bytes: &[u8]) {
    for nearby in [false, true] {
        let Some(file) = finish(opening(bytes.len() as u64, nearby), bytes) else {
            continue;
        };
        assert!(file.about().duration > 0.);
        for seconds in [f64::MIN, 0.02, 0.105, 0.2, 1e9, f64::NAN] {
            let mut end = i64::MIN;
            for sample in samples(&file, bytes, 0, seconds) {
                assert!(sample.time >= end && sample.size > 0);
                end = sample.time + sample.duration as i64;
                assert!(sample.offset + u64::from(sample.size) <= bytes.len() as u64);
            }
        }
    }
}

/// Read a file from a server that is wrong about its length. Behind the end are zeros.
pub fn lengths(bytes: &[u8]) {
    let part = |offset: u64, count: usize| {
        let at = usize::try_from(offset).unwrap_or(usize::MAX);
        let mut part = bytes.get(at..).unwrap_or_default().to_vec();
        part.resize(count, 0);
        part
    };
    let open = |size: u64, nearby: bool| -> Option<File> {
        let mut opening = opening(size, nearby);
        let mut step = opening.start();
        for _ in 0..20 {
            match step {
                Step::Read { offset, count } => step = opening.provide(&part(offset, count)),
                Step::Done(file) => return file,
            }
        }
        panic!("The header never ends");
    };
    for size in [1 << 40, 1 << 63, u64::MAX - 1, u64::MAX] {
        for file in [false, true]
            .into_iter()
            .filter_map(|nearby| open(size, nearby))
        {
            for seconds in [0., 1., file.about().duration / 2., f64::MAX] {
                let mut cursor = file.seek(0, seconds).expect("a track");
                // Nobody can read all of it.
                for _ in 0..20 {
                    if let Step::Read { offset, count } = file.next(&mut cursor) {
                        assert!(size - offset >= count as u64);
                        cursor.provide(&part(offset, count));
                    }
                }
            }
        }
    }
}
