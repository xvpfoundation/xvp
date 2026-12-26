//! How long the sound in a tag lasts, and when it begins.

use crate::file::avi::{Frames, frame};

/// As much of a tag as it takes to see all frames in it.
pub const MAX_FRAMES: u32 = 64 * 1024;
const SECOND: i64 = 1_000_000_000;
/// How far a row may be from the times that the file states, in nanoseconds. Nobody sees
/// that lips are off by this much.
const DRIFT: i64 = SECOND / 25;
/// So far off, something is missing.
const GAP: i64 = SECOND / 4;
/// So many times in a row, being off is no accident. Recorders of live sound stamp it when
/// it comes, which is too late now and then.
const PATIENCE: i32 = 8;

/// How to tell the length of the sound in a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Only a decoder could.
    Unknown,
    /// Each tag has so many samples for each channel.
    Packets { samples: u32, rate: u32 },
    /// Each so many bytes are so many samples.
    Blocks { size: u32, samples: u32, rate: u32 },
    /// Its frames say it.
    Frames(Frames),
    /// The first bytes of a packet of Opus say it, always in samples at 48 kHz.
    Opus,
    /// The head of a frame of FLAC says it.
    Flac { rate: u32 },
}

/// A part of a tag that is a packet of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Length in bytes.
    pub size: u32,
    /// How many samples each channel has, or zero if nobody knows.
    pub samples: u32,
    /// How many of them make a second.
    pub rate: u32,
}

impl Piece {
    /// How long it lasts, in nanoseconds.
    pub fn nanos(self) -> i64 {
        let time = i64::from(self.samples) * SECOND;
        time.checked_div(self.rate.into()).unwrap_or(0)
    }
}

impl Form {
    /// How many bytes at the start of so many it wants to see.
    pub fn head(self, size: u32) -> usize {
        let head = match self {
            Self::Unknown | Self::Packets { .. } | Self::Blocks { .. } => 0,
            Self::Frames(_) => MAX_FRAMES,
            Self::Opus => 2,
            Self::Flac { .. } => 16,
        };
        head.min(size) as usize
    }

    /// Cut the data of a tag into packets. `head` is what it wanted to see.
    pub fn pieces(self, size: u32, head: &[u8]) -> Vec<Piece> {
        let (samples, rate) = match self {
            Self::Unknown => (None, 0),
            Self::Packets { samples, rate } => (Some(samples), rate),
            Self::Blocks {
                size: block,
                samples,
                rate,
            } => ((size / block.max(1)).checked_mul(samples), rate),
            Self::Frames(kind) => return frames(kind, size, head),
            Self::Opus => (opus(head), 48_000),
            Self::Flac { rate } => (flac(head), rate),
        };
        let samples = samples.unwrap_or(0);
        vec![Piece {
            size,
            samples,
            rate,
        }]
    }
}

// Old writers put several frames of MP3 into a tag. Those of Dolby belong together.
fn frames(kind: Frames, size: u32, head: &[u8]) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut rest = head;
    while let Some(frame) = frame(kind, rest)
        && let Some(after) = rest.get(frame.size as usize..)
    {
        rest = after;
        let samples = if frame.extra { 0 } else { frame.samples };
        match pieces.last_mut().filter(|_| kind == Frames::Dolby) {
            Some(piece) => {
                piece.size += frame.size;
                piece.samples += samples;
            }
            None => pieces.push(Piece {
                size: frame.size,
                samples,
                rate: frame.rate,
            }),
        }
    }
    if rest.is_empty() && head.len() == size as usize && !pieces.is_empty() {
        return pieces;
    }
    // One of them is cut, or something else is between them.
    let rate = pieces.first().map_or(0, |piece| piece.rate);
    let samples = pieces.iter().map(|piece| piece.samples).sum();
    vec![Piece {
        size,
        samples,
        rate,
    }]
}

/// Clauses 3.1 and 3.2 of RFC 6716.
fn opus(packet: &[u8]) -> Option<u32> {
    let first = *packet.first()?;
    let size = match first >> 3 {
        mode @ 0..12 => 480 * [1, 2, 4, 6][usize::from(mode & 3)],
        mode @ 12..16 => 480 << (mode & 1),
        mode => 120 << (mode & 3),
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(packet.get(1)? & 63),
    };
    // No packet is longer than 120 ms.
    Some(size * count).filter(|&samples| samples <= 5760)
}

/// Clause 9.1 of RFC 9639.
fn flac(frame: &[u8]) -> Option<u32> {
    let &[0xff, 0xf8 | 0xf9, code, _, ref rest @ ..] = frame else {
        return None;
    };
    // The number of the frame has as many bytes as it begins with ones.
    let number = match rest.first()?.leading_ones() {
        0 => 1,
        ones => ones as usize,
    };
    let mut more = rest.get(number..)?.iter();
    Some(match code >> 4 {
        1 => 192,
        code @ 2..=5 => 576 << (code - 2),
        6 => u32::from(*more.next()?) + 1,
        7 => (u32::from(*more.next()?) << 8 | u32::from(*more.next()?)) + 1,
        code @ 8.. => 256 << (code - 8),
        0 => return None,
    })
}

/// Puts packets of sound in a row.
///
/// The file counts in milliseconds, and no frame lasts a whole number of them. Played at
/// the times in the file, each would leave a tiny gap or cover the end of the one before
/// it. So a packet begins where the last one ends, as long as that stays near the stated
/// time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    /// What tells the clock of its packets from others in the file.
    shift: i64,
    /// When the row began, and how many samples it has so far.
    start: i64,
    samples: u64,
    rate: u32,
    /// How many packets came too late one after the other, or too early if negative.
    off: i32,
}

impl Row {
    /// Begin anew if the clock is another one. The sound of a second recording does not
    /// join that of the first.
    pub fn follow(&mut self, shift: i64) {
        if shift != self.shift {
            *self = Self {
                shift,
                ..Self::default()
            };
        }
    }

    /// The end of the row, in nanoseconds.
    fn end(&self) -> i64 {
        let ticks = u128::from(self.samples) * SECOND as u128;
        let ticks = ticks.checked_div(self.rate.into()).unwrap_or(0);
        self.start
            .saturating_add(i64::try_from(ticks).unwrap_or(i64::MAX))
    }

    /// When a packet begins and how long it lasts, both in nanoseconds. The file says that
    /// it begins at `stated`, or nothing if it follows another one in its tag.
    pub fn push(&mut self, piece: Piece, stated: Option<i64>) -> (i64, u64) {
        let stated = stated.unwrap_or(self.end());
        let late = stated.saturating_sub(self.end());
        self.off = if late > DRIFT {
            self.off.max(0) + 1
        } else if late < -DRIFT {
            self.off.min(0) - 1
        } else {
            0
        };
        let known = piece.samples > 0 && piece.rate == self.rate;
        if !known || late.saturating_abs() > GAP || self.off.abs() > PATIENCE {
            *self = Self {
                shift: self.shift,
                start: stated,
                rate: piece.rate,
                ..Self::default()
            };
        }
        let start = self.end();
        self.samples += u64::from(piece.samples);
        (start, self.end().abs_diff(start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of MP3 in mono: 32 kbit/s at 48 kHz, so 96 bytes for 24 ms.
    fn tone() -> Vec<u8> {
        let mut frame = vec![0; 96];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x14, 0xc0]);
        frame
    }

    /// Two blocks of Enhanced AC-3 at 48 kHz, on their own or with more channels for the
    /// frame before.
    fn dolby(extra: bool) -> Vec<u8> {
        let mut frame = vec![0; 32];
        frame[..6].copy_from_slice(&[0x0b, 0x77, if extra { 0x40 } else { 0 }, 15, 0x14, 0x80]);
        frame
    }

    fn cut(form: Form, data: &[u8]) -> Vec<(u32, u32)> {
        let size = data.len() as u32;
        let pieces = form.pieces(size, &data[..form.head(size)]);
        pieces
            .iter()
            .map(|piece| (piece.size, piece.samples))
            .collect()
    }

    #[test]
    fn a_tag_with_several_frames_of_mp3_has_as_many_packets() {
        let mpeg = Form::Frames(Frames::Mpeg);
        assert_eq!(cut(mpeg, &tone()), [(96, 1152)]);
        assert_eq!(cut(mpeg, &tone().repeat(3)), [(96, 1152); 3]);
        // One that is cut leaves the tag as it is.
        assert_eq!(cut(mpeg, &tone().repeat(3)[..200]), [(200, 2304)]);
        assert_eq!(cut(mpeg, &[7; 50]), [(50, 0)]);
        let long = tone().repeat(1000);
        assert_eq!(cut(mpeg, &long), [(96_000, 682 * 1152)]);
    }

    #[test]
    fn frames_of_dolby_stay_together() {
        let form = Form::Frames(Frames::Dolby);
        let unit = [dolby(false), dolby(true), dolby(false), dolby(true)].concat();
        assert_eq!(cut(form, &unit), [(128, 1024)]);
    }

    #[test]
    fn plain_sound_is_counted_in_bytes() {
        let form = Form::Blocks {
            size: 4,
            samples: 1,
            rate: 44_100,
        };
        assert_eq!(cut(form, &[0; 4096]), [(4096, 1024)]);
        assert_eq!(cut(form, &[0; 3]), [(3, 0)]);
        assert_eq!(cut(Form::Unknown, &[0; 3]), [(3, 0)]);
    }

    #[test]
    fn the_first_bytes_of_opus_tell_its_length() {
        for (packet, samples) in [
            (&[0x78, 0][..], 960),
            (&[0xfc, 0], 960),
            (&[0xe0, 0], 120),
            (&[0x18, 0], 2880),
            (&[0x79, 0], 1920),
            (&[0xfb, 0x83], 2880),
            (&[0x1b, 63], 0),
            (&[0x1b], 0),
            (&[], 0),
        ] {
            assert_eq!(cut(Form::Opus, packet)[0].1, samples, "{packet:?}");
        }
    }

    #[test]
    fn the_head_of_a_frame_of_flac_tells_its_length() {
        let form = Form::Flac { rate: 48_000 };
        for (frame, samples) in [
            (&[0xff, 0xf8, 0xc9, 8, 0][..], 4096),
            (&[0xff, 0xf9, 0x19, 8, 0], 192),
            (&[0xff, 0xf8, 0x59, 8, 0], 4608),
            (&[0xff, 0xf8, 0x69, 8, 0xc4, 0x80, 99], 100),
            (&[0xff, 0xf8, 0x79, 8, 5, 0x03, 0xe7], 1000),
            (&[0xff, 0xf8, 0x79, 8, 5, 0x03], 0),
            (&[0xff, 0xf8, 0x09, 8, 0], 0),
            (&[0xff, 0xfb, 0xc9, 8, 0], 0),
        ] {
            assert_eq!(cut(form, frame)[0].1, samples, "{frame:?}");
        }
    }

    fn push(row: &mut Row, stated: i64) -> i64 {
        let piece = Piece {
            size: 1,
            samples: 1024,
            rate: 48_000,
        };
        let (start, duration) = row.push(piece, Some(stated * 1_000_000));
        assert!(duration.abs_diff(21_333_333) <= 1);
        start
    }

    #[test]
    fn rounded_times_leave_no_gap() {
        let mut row = Row::default();
        let mut end = 59_000_000;
        for (at, stated) in [59, 80, 102, 123, 144, 166, 187].into_iter().enumerate() {
            let start = push(&mut row, stated);
            assert_eq!(start, end, "packet {at}");
            end = row.end();
        }
        assert_eq!(end, 59_000_000 + 7 * 1024 * SECOND / 48_000);
    }

    #[test]
    fn sound_that_comes_late_now_and_then_stays_in_its_row() {
        let mut row = Row::default();
        for packet in 0..1000 {
            let time = packet * 1024 / 48;
            let late = if packet % 7 == 3 { 70 } else { 0 };
            let start = push(&mut row, time + late);
            assert!(start.abs_diff(time * 1_000_000) < 1_000_000);
        }
    }

    #[test]
    fn a_row_follows_the_file_if_that_goes_elsewhere() {
        // Something is missing.
        let mut row = Row::default();
        push(&mut row, 0);
        assert_eq!(push(&mut row, 500), 500_000_000);
        // The clock of the sound is a little slow, so it has to catch up now and then.
        let mut row = Row::default();
        for packet in 0..5000 {
            let time = packet * 215 / 10;
            let start = push(&mut row, time);
            assert!(start.abs_diff(time * 1_000_000) < 45_000_000, "{packet}");
        }
        // Another rate, and a packet of which nobody knows the length.
        let other = Piece {
            size: 1,
            samples: 441,
            rate: 44_100,
        };
        let stated = row.end() + 5;
        assert_eq!(row.push(other, Some(stated)), (stated, 10_000_000));
        let unknown = Piece {
            samples: 0,
            ..other
        };
        assert_eq!(row.push(unknown, Some(7)), (7, 0));
        assert_eq!(row.push(unknown, Some(9)), (9, 0));
    }

    #[test]
    fn a_row_ends_with_its_clock() {
        let mut row = Row::default();
        push(&mut row, 0);
        row.follow(0);
        assert_eq!(push(&mut row, 22), 1024 * SECOND / 48_000);
        row.follow(100);
        assert_eq!(push(&mut row, 122), 122_000_000);
    }
}
