//! A film that follows another one without a gap.

use super::*;

/// Each segment has 50 pictures and their sound.
fn film(count: u64) -> Service {
    Service {
        length: 2000,
        count,
        ..Service::default()
    }
}

impl Studio {
    /// This comes when the film is over.
    fn queue(&mut self, mut next: Self) {
        next.waits = true;
        next.theater.now = self.now();
        next.run_errands();
        self.next = Some(Box::new(next));
        self.deliver();
    }

    fn run_errands(&mut self) {
        self.director.look(self.moment());
        self.deliver();
    }

    fn is_joined(&self) -> bool {
        let next = self.next.as_ref();
        next.is_some_and(|next| next.director.is_behind())
    }

    /// When playback comes to the next film.
    pub(super) fn passes(&self) -> Option<Duration> {
        let next = self.next.as_ref().filter(|_| self.is_joined())?;
        self.director.passes(&next.director, self.moment())
    }

    /// Something happens to the film that comes next, or playback comes there.
    pub(super) fn hear_next(&mut self) -> bool {
        let (now, report) = (self.now(), self.theater.report());
        let moment = Moment {
            now: age(now),
            position: report.position(now),
            orders: report.orders,
        };
        let sight = (report.seen, report.landed);
        let is_joined = self.is_joined();
        let Some(next) = &mut self.next else {
            return false;
        };
        if is_joined && self.director.has_passed(&next.director, moment, sight.0) {
            let plays = self.plays.then_some(self.pauses);
            next.director
                .take_over(&self.director, plays, sight, moment);
            let next = self.next.take().unwrap();
            (self.director, self.network) = (next.director, next.network);
            self.news = next.news;
            self.deliver();
            return true;
        }
        next.theater.now = now;
        let has_heard = next.hear();
        if has_heard {
            self.deliver();
        }
        has_heard
    }

    /// Nobody can tell from which film it is what a half cannot decode. So each of them comes
    /// on its own.
    pub(super) fn doubt(&mut self, complaint: &Complaint) {
        if self.is_joined() && matches!(complaint.trouble, Trouble::Refused(_)) {
            self.may = false;
            self.deliver();
        }
    }

    /// The viewer does not want to wait for the end.
    fn skip(&mut self) {
        self.may = false;
        self.deliver();
        let mut next = self.next.take().unwrap();
        next.director.follow(self.director.heard(), self.moment());
        (self.director, self.network, self.news) = (next.director, next.network, next.news);
        self.may = true;
        if self.plays {
            self.play();
        }
        self.deliver();
    }

    /// Every picture since a moment was seen for its time, whatever film it is from.
    fn check_pictures(&self, from: Instant) {
        let seen = self.theater.seen(from, self.now());
        let pictures = seen.iter().map(|(_, sight)| sight.unwrap().present);
        let mut pictures: Vec<_> = pictures.collect();
        pictures.dedup();
        for pair in pictures.windows(2) {
            // The sound of a film can be a little longer.
            let step = pair[1] - pair[0];
            assert!(step >= LASTING && step < LASTING + ms(25), "{pair:?}");
        }
    }

    /// Every sample since a moment was heard once. The sound of a film can begin some
    /// milliseconds after its pictures, and then so many are missing at the border.
    fn check_samples(&self, from: Instant, missing: u32) {
        let heard = self.theater.room.heard.iter();
        let heard = heard.filter(|heard| heard.at >= from);
        let (silence, heard): (Vec<_>, Vec<_>) = heard.copied().partition(|it| it.frame == 0);
        assert!(silence.len() <= missing as usize, "{}", silence.len());
        for pair in heard.windows(2) {
            // There are eight in a millisecond, and this has the first one of each.
            let step = pair[1].frame.checked_sub(pair[0].frame);
            let is_next = step.is_some_and(|step| step > 0 && step <= 8 + 8 * missing);
            assert!(is_next, "{pair:?}");
        }
    }
}

#[test]
fn the_next_film_begins_without_a_gap() {
    let mut studio = Studio::new(&film(4));
    studio.play();
    studio.run(1000);
    let from = studio.now();
    for _ in 0..2 {
        studio.queue(Studio::new(&film(4)));
        studio.until("the next film", 9000, |studio| studio.next.is_none());
        assert!(studio.position() < ms(10), "{:?}", studio.position());
        let took = studio.until("its picture", 100, |studio| {
            studio.director.is_there(studio.theater.report().landed)
        });
        assert!(took <= 20, "{took}");
        assert_eq!(studio.status(), Status::Playing);
    }
    studio.run(3000);
    studio.check_pictures(from);
    studio.check_samples(from, 12);
    assert_eq!(studio.theater.decoders, [1, 1]);
    assert!(studio.position().is_near(ms(3000), ms(20)));
    studio.until("the end", 6000, |studio| studio.status() == Status::Ended);
    assert!(studio.position().is_near(ms(8000), ms(2)));
}

#[test]
fn the_next_film_begins_where_the_media_of_the_first_is_over() {
    let mut studio = Studio::new(&short());
    studio.play();
    studio.run(1000);
    let from = studio.now();
    studio.queue(Studio::new(&film(4)));
    studio.until("the next film", 9000, |studio| studio.next.is_none());
    studio.run(1000);
    studio.check_pictures(from);
}

#[test]
fn songs_follow_each_other_without_a_gap() {
    let shape = clip::Shape {
        pictures: None,
        sound: true,
        captions: false,
        mark: 0,
    };
    let song = || file("song.mp4", clip::film(shape, 5000, true));
    let mut studio = song();
    studio.play();
    studio.run(1000);
    let from = studio.now();
    studio.queue(song());
    studio.until("the next song", 5000, |studio| studio.next.is_none());
    studio.run(2000);
    studio.check_samples(from, 0);
    assert!(studio.position().is_near(ms(2000), ms(20)));
}

#[test]
fn the_last_moments_can_be_seen_again() {
    let mut studio = Studio::new(&film(4));
    studio.play();
    studio.run(1000);
    studio.queue(Studio::new(&film(4)));
    for to in [7000, 3000, 7900] {
        studio.until("the last moments", 9000, Studio::is_joined);
        studio.send(Event::Seek(ms(to)));
        studio.until("the place", 500, |studio| {
            studio.position().is_near(ms(to), ms(20))
        });
    }
    // A pause in between changes nothing.
    studio.pause();
    studio.run(500);
    let stands = studio.position();
    studio.run(500);
    assert_eq!(studio.position(), stands);
    assert!(studio.next.is_some());
    studio.play();
    studio.until("the next film", 500, |studio| studio.next.is_none());
    let from = studio.now() - millis(40);
    studio.run(1000);
    studio.check_pictures(from);
    studio.check_samples(from, 6);
    assert_eq!(studio.theater.decoders, [1, 1]);
}

#[test]
fn a_film_of_another_kind_begins_in_time() {
    let takes = [
        Take::default(),
        Take {
            has_other_pictures: true,
            is_wide: true,
            is_odd: false,
        },
    ];
    let service = Service {
        breaks: vec![0],
        ..film(4)
    };
    let mut studio = Studio::with(&service, &takes[..1].repeat(2));
    studio.play();
    studio.run(1000);
    let from = studio.now();
    studio.queue(Studio::with(&service, &takes));
    studio.until("the next film", 9000, |studio| studio.next.is_none());
    studio.run(1000);
    studio.check_pictures(from);
    // The one for pictures knows both kinds.
    assert_eq!(studio.theater.decoders, [1, 2]);
}

#[test]
fn the_sound_goes_on_with_the_next_film_while_nobody_looks() {
    let mut studio = Studio::new(&film(4));
    studio.play();
    studio.run(3000);
    studio.queue(Studio::new(&film(4)));
    studio.theater.window(false);
    let from = studio.now();
    studio.until("the next film", 6000, |studio| studio.next.is_none());
    studio.run(1000);
    studio.check_samples(from, 6);
}

/// Something happens in the last moments of a film.
fn meddle(studio: &mut Studio, dice: &mut Dice, others: &mut impl FnMut(&mut Dice) -> Studio) {
    let what = match dice.roll(10) {
        0 => {
            studio.pause();
            studio.run(dice.roll(400));
            studio.play();
            "pause".to_owned()
        }
        1 | 2 => {
            let to = ms(5000 + dice.roll(3100) as i64);
            studio.send(Event::Seek(to));
            format!("seek {to:?}")
        }
        3 => {
            let next = others(dice);
            studio.may = false;
            studio.deliver();
            studio.may = true;
            studio.queue(next);
            "another queue".to_owned()
        }
        4 if studio.next.is_some() => {
            studio.skip();
            "next".to_owned()
        }
        5 => {
            studio.theater.window(false);
            studio.run(dice.roll(900));
            studio.theater.window(true);
            "window".to_owned()
        }
        6 => {
            let rate = [0.5, 1., 1.5, 2.][dice.roll(4) as usize];
            studio.send(Event::Rate(rate));
            format!("rate {rate}")
        }
        7 => {
            studio.theater.block(Lane::Picture, millis(dice.roll(300)));
            studio.block(millis(dice.roll(300)));
            "stuck".to_owned()
        }
        8 => {
            let manner = Manner::any(dice);
            studio.theater.move_to(manner);
            "route".to_owned()
        }
        _ => {
            studio.go(dice.roll(2) == 0);
            studio.play();
            "step".to_owned()
        }
    };
    println!("{:?}: {what} {}", studio.now(), studio.next.is_some());
}

#[test]
fn whatever_happens_at_the_border_both_films_are_right() {
    for seed in seeds(1..=60) {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ seed);
        let mut other = |dice: &mut Dice| {
            let service = Service {
                sound: [Sound::Inside, Sound::Apart, Sound::None][dice.roll(3) as usize],
                breaks: vec![0],
                ..film(4)
            };
            let takes = [Take::default(), Take::any(dice)];
            println!("{service:?} {takes:?}");
            Studio::with(&service, &takes)
        };
        println!("seed {seed}");
        let mut studio = other(&mut dice);
        studio.theater.skill = Skill::any(&mut dice);
        studio.theater.dice = Dice(seed);
        studio.theater.missing = vec!["mp3"];
        studio.play();
        studio.run(500);
        let next = other(&mut dice);
        studio.queue(next);
        studio.run(5000 + dice.roll(2500));
        for _ in 0..dice.roll(5) {
            meddle(&mut studio, &mut dice, &mut other);
            studio.run(dice.roll(900));
        }
        studio.send(Event::Rate(1.));
        studio.play();
        if studio.next.is_some() {
            studio.run(500);
            studio.until("the next film", 14_000, |studio| {
                studio.next.is_none() || studio.status() == Status::Ended
            });
            if studio.next.is_some() {
                println!("as before");
                studio.skip();
            }
        }
        studio.until("playback", 6000, |studio| {
            studio.status() == Status::Playing
        });
        studio.until("the end", 20_000, |studio| studio.status() == Status::Ended);
    }
}
