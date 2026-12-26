//! A format that nobody else reads, and its reader, which can have every fault.
//!
//! A tape has a header, one record for each sample and an index at the end, as most files
//! of that kind do. Times are in ticks of the [`studio`](super::studio).

use super::studio::{Kind, SCALE, Strip, time};
use crate::playback::{
    Bytes, Contents, Lane, Reader, Readers, Sample,
    film::guest::hang,
    testing::{Dice, format},
};
use std::{
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use xvp_core::{
    file::{self, Chapter, Track},
    time::Time,
};

const MAGIC: &[u8; 4] = b"TAPE";
/// What stands before each record, so that a damaged one can be left out.
const MARK: u8 = 0xa5;
/// The bytes of a record before those of its sample.
const HEAD: usize = 31;
const NONE: i64 = i64::MIN;

/// What a tape leaves out.
#[derive(Clone, Copy, Debug)]
pub struct Tape {
    /// Whether it has an index. Otherwise the reader finds nothing but the beginning.
    pub index: bool,
    /// Whether the header says how long it is.
    pub length: bool,
    /// Whether it says how long samples last, and when to decode them.
    pub lasting: bool,
    pub decode: bool,
    /// Whether pictures say when to present them.
    pub present: bool,
    /// Ticks between the tracks of one moment.
    pub skew: i64,
}

pub const GOOD: Tape = Tape {
    index: true,
    length: true,
    lasting: true,
    decode: true,
    present: true,
    skew: 0,
};

/// Put the tracks on a tape, by the time of decoding.
pub fn tape(strips: &[Strip], tape: Tape) -> Vec<u8> {
    let mut records = Vec::new();
    for (track, strip) in strips.iter().enumerate() {
        // A picture is decoded before all that follow it are presented.
        let mut first = i64::MAX;
        let all = strip.shots.iter().rev();
        let mut decode: Vec<_> = all
            .map(|shot| {
                first = first.min(shot.at);
                first
            })
            .collect();
        decode.reverse();
        for (shot, decode) in strip.shots.iter().zip(decode) {
            let skew = if track == 0 { 0 } else { tape.skew };
            records.push((decode + skew, track, shot, decode));
        }
    }
    records.sort_by_key(|record| (record.0, record.1));
    let ends = strips.iter().flat_map(|strip| &strip.shots);
    let end = ends.map(|shot| shot.at + shot.lasts).max();
    let mut bytes = MAGIC.to_vec();
    bytes.push(strips.len() as u8);
    for strip in strips {
        bytes.push(strip.kind as u8);
        bytes.extend_from_slice(strip.language.as_bytes());
    }
    let end = end.filter(|_| tape.length).unwrap_or(NONE);
    bytes.extend_from_slice(&end.to_be_bytes());
    let place = bytes.len();
    bytes.extend_from_slice(&[0; 8]);
    let mut index = Vec::new();
    for (_, track, shot, decode) in records {
        if track == 0 && shot.key {
            index.extend_from_slice(&shot.at.to_be_bytes());
            index.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        }
        let is_picture = strips[track].kind == Kind::Picture;
        let present = if tape.present || !is_picture {
            shot.at
        } else {
            NONE
        };
        let decode = if tape.decode { decode } else { NONE };
        let lasts = if tape.lasting || !is_picture {
            shot.lasts
        } else {
            0
        };
        bytes.extend_from_slice(&[MARK, track as u8, shot.key.into()]);
        for number in [present, decode, lasts] {
            bytes.extend_from_slice(&number.to_be_bytes());
        }
        bytes.extend_from_slice(&(shot.bytes.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&shot.bytes);
    }
    if tape.index {
        let at = bytes.len() as u64;
        bytes[place..place + 8].copy_from_slice(&at.to_be_bytes());
        bytes.extend_from_slice(&index);
    }
    bytes
}

/// Something that a thread can hang at until a test ends.
#[derive(Clone, Default)]
pub struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    pub fn open(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }

    fn pass(&self) {
        let open = self.0.0.lock().unwrap();
        if !*open {
            hang(|| drop(self.0.1.wait_while(open, |open| !*open).unwrap()));
        }
    }
}

/// The faults of a reader. Each has the number of a sample, or none.
#[derive(Clone, Default)]
pub struct Faults {
    pub refuses: bool,
    pub opens_broken: bool,
    /// It breaks down here, always.
    pub breaks: Option<usize>,
    /// It computes for ever here, unless the gate is open.
    pub hangs: Option<(usize, Gate)>,
    /// Every so many samples it finds damage instead of one.
    pub damage: Option<usize>,
    /// It says that something is damaged for ever from here on.
    pub lost: Option<usize>,
    /// Its times mean nothing.
    pub lies: Option<u64>,
    /// It begins a new clock here.
    pub restarts: Option<(usize, i64)>,
    /// It breaks down when it goes away.
    pub leaves_broken: bool,
}

/// How many readers live, and how many there ever were.
#[derive(Clone, Default)]
pub struct Count(Arc<(AtomicUsize, AtomicUsize)>);

impl Count {
    pub fn living(&self) -> usize {
        self.0.0.load(Ordering::SeqCst)
    }

    pub fn made(&self) -> usize {
        self.0.1.load(Ordering::SeqCst)
    }

    /// Wait until no reader is left. That may take some moments and no more.
    pub fn assert_gone(&self) {
        for _ in 0..2_000 {
            if self.living() == 0 {
                return;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        panic!("{} readers are left", self.living());
    }
}

/// See the [module](self).
pub struct Deck {
    faults: Faults,
    count: Count,
    bytes: Option<Box<dyn Bytes>>,
    start: u64,
    index: Vec<(i64, u64)>,
    wanted: Vec<usize>,
    number: usize,
    dice: Dice,
}

impl Deck {
    pub fn boxed(faults: Faults, count: &Count) -> Box<dyn Reader> {
        count.0.0.fetch_add(1, Ordering::SeqCst);
        count.0.1.fetch_add(1, Ordering::SeqCst);
        Box::new(Self {
            dice: Dice(faults.lies.unwrap_or_default() | 1),
            faults,
            count: count.clone(),
            bytes: None,
            start: 0,
            index: Vec::new(),
            wanted: Vec::new(),
            number: 0,
        })
    }

    fn bytes(&mut self) -> &mut Box<dyn Bytes> {
        self.bytes.as_mut().expect("it is open")
    }

    fn numbers<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.bytes().read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// Lies about a time, if that is its fault.
    fn told(&mut self, at: Time) -> Option<Time> {
        if self.faults.lies.is_none() {
            return Some(at);
        }
        match self.dice.roll(12) {
            0 => None,
            1 => Some(Time::from_millis(self.dice.roll(60_000) as i64 - 20_000)),
            2 => Some(Time::MAX),
            3 => Some(Time::from_millis(i64::MIN)),
            4 => Some(at - Time::from_millis(self.dice.roll(3_000) as i64)),
            5 => Some(at + Time::from_millis(self.dice.roll(3_000) as i64)),
            _ => Some(at),
        }
    }
}

impl Reader for Deck {
    fn open(&mut self, bytes: Box<dyn Bytes>) -> io::Result<Contents> {
        assert!(self.bytes.is_none(), "it opens once");
        self.bytes = Some(bytes);
        assert!(!self.faults.opens_broken, "a reader that breaks down");
        if self.faults.refuses || self.numbers::<4>()? != *MAGIC {
            return Err(ErrorKind::Unsupported.into());
        }
        let count = self.numbers::<1>()?[0];
        let mut contents = Contents::default();
        for number in 0..count {
            let [kind, language @ ..] = self.numbers::<4>()?;
            let is_picture = kind == Kind::Picture as u8;
            let lane = if is_picture {
                Lane::Picture
            } else {
                Lane::Sound
            };
            let is_text = kind == Kind::Text as u8;
            let known = format(1, lane).track.clone();
            contents.tracks.push(Track {
                kind: if is_text {
                    file::Kind::Text
                } else {
                    known.kind
                },
                codec: match (is_text, &language) {
                    // No language at all: these are pictures.
                    (true, b"zxx") => "hdmv_pgs_subtitle",
                    (true, _) => "subrip",
                    _ => known.codec,
                },
                language: String::from_utf8_lossy(&language).into_owned(),
                width: u32::from(number) * 320,
                config: vec![1, 66, 0, 31],
                ..known
            });
        }
        let end = i64::from_be_bytes(self.numbers()?);
        contents.end = (end != NONE).then(|| time(end));
        let index = u64::from_be_bytes(self.numbers()?);
        self.start = self.bytes().stream_position()?;
        // Nobody knows the end of a file that comes in order and without a length.
        let size = self.bytes().seek(SeekFrom::End(0));
        if let Ok(size) = size
            && index > 0
        {
            self.bytes().seek(SeekFrom::Start(index))?;
            for _ in 0..size.saturating_sub(index) / 16 {
                let at = i64::from_be_bytes(self.numbers()?);
                let place = u64::from_be_bytes(self.numbers()?);
                self.index.push((at, place));
            }
        }
        contents.tags = vec![("title", "A tape".to_owned())];
        contents.chapters = vec![Chapter {
            start: 0.,
            end: 5.,
            title: "One".to_owned(),
        }];
        contents.cover = Some(vec![0xff, 0xd8, 1, 2, 3]);
        let start = self.start;
        self.bytes().seek(SeekFrom::Start(start))?;
        Ok(contents)
    }

    fn select(&mut self, tracks: &[usize]) {
        self.wanted = tracks.to_vec();
    }

    fn seek(&mut self, to: Time) -> io::Result<()> {
        let known = self.index.iter().rev();
        let mut known = known.filter(|(at, _)| time(*at) <= to);
        let place = known.next().or(self.index.first()).map(|(_, place)| *place);
        let start = (to == Time::ZERO).then_some(self.start);
        let place = start.or(place).ok_or(ErrorKind::Unsupported)?;
        self.bytes().seek(SeekFrom::Start(place))?;
        Ok(())
    }

    fn next(&mut self) -> io::Result<Option<Sample>> {
        loop {
            let mut head = [0; HEAD];
            if self.bytes().read(&mut head[..1])? == 0 {
                return Ok(None);
            }
            if head[0] != MARK {
                // The index.
                return Ok(None);
            }
            self.bytes().read_exact(&mut head[1..])?;
            let number = |at: usize| i64::from_be_bytes(head[at..at + 8].try_into().unwrap());
            let [present, decode, lasts] = [3, 11, 19].map(number);
            let size = u32::from_be_bytes(head[27..31].try_into().unwrap());
            let track = usize::from(head[1]);
            if !self.wanted.contains(&track) {
                self.bytes().seek(SeekFrom::Current(size.into()))?;
                continue;
            }
            let mut bytes = vec![0; size as usize];
            self.bytes().read_exact(&mut bytes)?;
            self.number += 1;
            let number = self.number;
            assert!(
                self.faults.breaks != Some(number),
                "a reader that breaks down"
            );
            if let Some((at, gate)) = &self.faults.hangs
                && *at <= number
            {
                gate.pass();
            }
            let damaged = |every: usize| number.is_multiple_of(every);
            let lost = self.faults.lost.is_some_and(|from| from <= number);
            if lost || self.faults.damage.is_some_and(damaged) {
                return Err(ErrorKind::InvalidData.into());
            }
            let shift = match self.faults.restarts {
                Some((from, by)) if from <= number => by,
                _ => 0,
            };
            let known = |ticks: i64| (ticks != NONE).then(|| time(ticks + shift));
            let present = known(present).and_then(|at| self.told(at));
            let decode = known(decode).and_then(|at| self.told(at));
            return Ok(Some(Sample {
                track,
                bytes,
                present,
                decode,
                duration: self.told(time(lasts)).unwrap_or_default(),
                key: head[2] != 0,
            }));
        }
    }
}

impl Drop for Deck {
    fn drop(&mut self) {
        self.count.0.0.fetch_sub(1, Ordering::SeqCst);
        assert!(!self.faults.leaves_broken, "a reader that breaks down");
    }
}

/// Readers for tapes, all with the same faults.
pub fn readers(faults: Faults, count: &Count) -> Readers {
    let count = count.clone();
    Readers::new(move || Some(Deck::boxed(faults.clone(), &count)), || ())
}

/// One second in ticks.
pub const SECOND: i64 = SCALE;
