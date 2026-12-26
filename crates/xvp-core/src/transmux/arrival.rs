//! How much of a broadcast is here, before anybody decodes it.

use super::aac::RATES;
use crate::icy::{Frames, Scan};
use std::time::Duration;

const PACKET: usize = 188;
/// The clock of a transport stream, in ticks per second.
const CLOCK: u64 = 90_000;
/// A frame of sound begins somewhere in this many bytes.
const JOIN: usize = 8192;

/// Whether these are packets of a transport stream. Give it at least 189 bytes from the
/// start of the answer.
pub fn is_transport(bytes: &[u8]) -> bool {
    [0, PACKET].iter().all(|at| bytes.get(*at) == Some(&0x47))
}

/// How long the media in the beginning of a broadcast plays, as far as its own clock or
/// its frames of sound tell. Zero if they do not.
pub fn length(bytes: &[u8]) -> Duration {
    let sync = |at: &usize| (0..3).all(|n| bytes.get(at + n * PACKET) == Some(&0x47));
    if let Some(start) = (0..PACKET).find(sync) {
        return clock(&bytes[start..]);
    }
    mpeg(bytes).max(adts(bytes))
}

/// How far the clock of a program goes.
fn clock(bytes: &[u8]) -> Duration {
    let mut program = None;
    let mut ticks = 0;
    let (packets, _) = bytes.as_chunks::<PACKET>();
    for packet in packets.iter().take_while(|p| p[0] == 0x47) {
        if packet[3] & 0x20 == 0 || packet[4] < 7 || packet[5] & 0x10 == 0 {
            continue;
        }
        let id = [packet[1] & 0x1f, packet[2]];
        let base = packet[6..10].iter().fold(0, |n, b| n << 8 | u64::from(*b));
        let now = base << 1 | u64::from(packet[10] >> 7);
        let (own, last) = *program.get_or_insert((id, now));
        if own == id {
            let step = now.wrapping_sub(last) & ((1 << 33) - 1);
            // A clock that jumps says nothing about the media.
            ticks += if step < CLOCK { step } else { 0 };
            program = Some((own, now));
        }
    }
    Duration::from_micros(ticks * 1_000_000 / CLOCK)
}

fn mpeg(bytes: &[u8]) -> Duration {
    let mut frames = Frames::default();
    let mut at = 0;
    // More than any frame, and all that a station can begin with before the first one.
    let near = |at: usize| &bytes[at..bytes.len().min(at + JOIN)];
    loop {
        match frames.scan(near(at)) {
            Scan::Frame(size) => at += size,
            Scan::Skip(size) if at + size < JOIN => at += size,
            _ => break,
        }
    }
    Duration::try_from_secs_f64(frames.position()).unwrap_or_default()
}

fn adts(bytes: &[u8]) -> Duration {
    // The size of a frame and how long it plays.
    let frame = |at: usize| {
        let head = bytes.get(at..at + 7)?;
        let size = usize::from(head[3] & 3) << 11 | usize::from(head[4]) << 3;
        let size = size | usize::from(head[5] >> 5);
        let rate = RATES.get(usize::from(head[2] >> 2 & 15))?;
        let blocks = f64::from(1024 * (1 + u32::from(head[6] & 3)));
        let valid = head[0] == 0xff && head[1] & 0xf6 == 0xf0 && size > 7;
        valid.then_some((size, blocks / f64::from(*rate)))
    };
    // A station begins in the middle of a frame. Two in a row are no accident.
    let begins = |at: &usize| frame(*at).is_some_and(|(size, _)| frame(at + size).is_some());
    let Some(mut at) = (0..bytes.len().min(JOIN)).find(begins) else {
        return Duration::ZERO;
    };
    let mut seconds = 0.;
    while let Some((size, length)) = frame(at).filter(|(size, _)| at + size <= bytes.len()) {
        at += size;
        seconds += length;
    }
    Duration::from_secs_f64(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packet with the clock at this many ticks, and one without.
    fn packets(id: u8, ticks: u64) -> Vec<u8> {
        let mut bytes = vec![0xff; 2 * PACKET];
        bytes[..6].copy_from_slice(&[0x47, 1, id, 0x30, 7, 0x10]);
        let ticks = ticks & ((1 << 33) - 1);
        bytes[6..10].copy_from_slice(&u32::try_from(ticks >> 1).unwrap().to_be_bytes());
        bytes[10] = (ticks as u8 & 1) << 7 | 0x7e;
        bytes[PACKET..PACKET + 4].copy_from_slice(&[0x47, 1, id, 0x10]);
        bytes
    }

    #[test]
    fn the_clock_of_a_program_tells_how_much_is_here() {
        // It wraps on the way, and another program and half a packet do not matter.
        let start = (1 << 33) - 4500;
        let mut bytes = vec![7; 31];
        for n in 0..=10 {
            bytes.extend(packets(9, start + n * 9000));
            bytes.extend(packets(8, n * 80_000));
        }
        bytes.extend([0x47; 100]);
        assert_eq!(length(&bytes), Duration::from_secs(1));
        // Another film begins in the middle.
        let mut bytes = packets(9, 0);
        for ticks in [9000, 900_000_000, 900_009_000] {
            bytes.extend(packets(9, ticks));
        }
        assert_eq!(length(&bytes), Duration::from_millis(200));
    }

    #[test]
    fn frames_of_sound_tell_how_much_is_here() {
        let mut frame = vec![0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
        let bytes = [vec![3; 50], frame.repeat(40)].concat();
        let seconds = length(&bytes).as_secs_f64();
        assert!((seconds - 40. * 1152. / 44100.).abs() < 0.001);
        // AAC at 48 kHz, in frames of 200 bytes.
        let mut frame = [0; 200];
        frame[..7].copy_from_slice(&[0xff, 0xf1, 0x4c, 0x80, 25, 0x1f, 0xfc]);
        let bytes = [vec![3; 50], frame.repeat(48), frame[..99].to_vec()].concat();
        let seconds = length(&bytes).as_secs_f64();
        assert!((seconds - 1.024).abs() < 0.001);
    }

    #[test]
    fn what_nobody_knows_has_no_length() {
        for bytes in [vec![], vec![0x47], vec![0; 5000], vec![0xff; 5000]] {
            assert_eq!(length(&bytes), Duration::ZERO);
        }
        assert!(is_transport(&packets(9, 0)));
        assert!(!is_transport(&packets(9, 0)[..PACKET]));
        assert!(!is_transport(&[0; 400]));
    }
}
