//! Files that FFmpeg reads, on its real thread, for a viewer who does whatever comes to mind.
//! Without FFmpeg 9 on this computer, this tests nothing.

use super::*;
use crate::ffmpeg::tests::{library, reader};
use std::{sync::mpsc, time::Instant};

const FILMS: [&str; 2] = ["Disc.mpg", "Old.wmv"];

/// The bell of the readers.
type Bell = mpsc::Receiver<()>;

/// An engine that knows FFmpeg. None without the add-on.
fn equipped() -> Option<(Desk, Bell)> {
    let library = library()?;
    let mut desk = Desk::new();
    let (bell, rings) = mpsc::channel();
    let ring = move || bell.send(()).unwrap_or_default();
    let make = move || Some(reader(library));
    desk.engine.invite(Readers::new(make, ring));
    Some((desk, rings))
}

/// Let the engine and the thread of the reader work until something is true. False if that
/// does not happen.
fn wait(desk: &mut Desk, bell: &Bell, done: &dyn Fn(&Desk) -> bool) -> bool {
    let start = Instant::now();
    while !done(desk) {
        if start.elapsed() > Duration::from_secs(20) {
            return false;
        }
        let _ = bell.recv_timeout(Duration::from_millis(1));
        desk.run(10);
    }
    true
}

fn is_over(desk: &Desk, item: u32) -> bool {
    let last = desk.statuses(item).last().map(|(_, status)| *status);
    matches!(last, Some(ENDED | FAILED))
}

/// Let a film play until it is over. False if it hangs. One with a damaged time can last for
/// hours, and then it is enough that it goes on.
fn play_out(desk: &mut Desk, bell: &Bell, item: u32) -> bool {
    let start = Instant::now();
    while !is_over(desk, item) && desk.position() < ms(60_000) {
        if start.elapsed() > Duration::from_secs(20) {
            return false;
        }
        let _ = bell.recv_timeout(Duration::from_millis(1));
        desk.run(100);
    }
    true
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

#[test]
fn a_film_that_ffmpeg_reads_plays_and_goes_where_the_viewer_wants() {
    let Some((mut desk, bell)) = equipped() else {
        return;
    };
    for (item, name) in (1..).zip(FILMS) {
        let address = format!("https://example.com/{name}");
        desk.files.insert(address.clone(), file(name));
        desk.send(Command::Open(Box::new(opening(item, &address))));
        let knows_contents = |desk: &Desk| !desk.heard(item, super::FILM_OFFER).is_empty();
        assert!(wait(&mut desk, &bell, &knows_contents), "{name}");
        for (number, to) in [(10, 2500), (11, 300), (12, 1700)] {
            let number = number + 10 * item;
            desk.send(Command::Seek { number, to: ms(to) });
            assert!(wait(&mut desk, &bell, &|desk| desk.is_ready(item, number)));
            assert!(desk.position().is_near(ms(to), ms(50)), "{name}");
        }
        desk.send(Command::Play);
        assert!(play_out(&mut desk, &bell, item));
        assert_eq!(desk.statuses(item).last().unwrap().1, ENDED, "{name}");
    }
}

/// A viewer opens a film, whatever is left of it, and then others in the middle of it.
fn story(seed: u64) {
    let Some((mut desk, bell)) = equipped() else {
        return;
    };
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut film = file(FILMS[dice.roll(2) as usize]);
    let is_whole = seed.is_multiple_of(3);
    if !is_whole {
        for _ in 0..dice.roll(60) {
            let at = dice.roll(film.len() as u64) as usize;
            film[at] = dice.roll(256) as u8;
        }
        if dice.roll(4) == 0 {
            film.truncate(1 + dice.roll(film.len() as u64) as usize);
        }
    }
    let address = ["file:///film", "https://example.com/film"][dice.roll(2) as usize];
    desk.files.insert(address.to_owned(), film);
    let mut item = 1;
    let mut number = 100;
    desk.send(Command::Open(Box::new(opening(item, address))));
    for _ in 0..dice.roll(12) {
        match dice.roll(8) {
            0..=2 => {
                number += 1;
                let to = ms(dice.roll(7_000) as i64);
                desk.send(Command::Seek { number, to });
            }
            3 => desk.send(Command::Play),
            4 => desk.send(Command::Pause),
            5 if dice.roll(3) == 0 => {
                item += 1;
                desk.send(Command::Open(Box::new(opening(item, address))));
            }
            6 => desk.run(10 * dice.roll(60)),
            // The reader gets as far as it gets in this time.
            _ => {
                let _ = bell.recv_timeout(Duration::from_micros(dice.roll(3_000)));
                if desk.engine.deadline().is_some_and(|at| at <= desk.now) {
                    desk.engine.look(desk.moment(), desk.last(), desk.landed);
                }
                desk.settle();
            }
        }
    }
    desk.send(Command::Play);
    let ends = play_out(&mut desk, &bell, item);
    let statuses = desk.statuses(item);
    assert!(
        ends,
        "{seed}: it hangs at {:?}, {statuses:?}",
        desk.position()
    );
    let last = statuses.last().unwrap().1;
    assert!(!is_whole || last == ENDED, "{seed}: {last}");
}

#[test]
fn nothing_that_a_viewer_does_breaks_a_film_that_ffmpeg_reads() {
    let count = std::env::var("XVP_STORIES").map_or(60, |count| count.parse().unwrap());
    // In the last two, a damaged time lies far ahead, and the reader has to go on nevertheless.
    for seed in (1..=count).chain([749, 890]) {
        story(seed);
    }
}
