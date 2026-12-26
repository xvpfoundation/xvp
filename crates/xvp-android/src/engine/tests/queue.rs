//! What Kotlin and the halves hear when one item follows another one without a gap.

use super::{ads::Dice, *};

pub(super) const FOLLOWED: u8 = 27;
/// How long the clip is, and how long one of its pictures lasts.
const END: Time = Time::from_millis(4000);
const PICTURE: Time = Time::from_millis(42);

fn clip(item: u32) -> Opening {
    Opening {
        plays: true,
        ..opening(item, "file:///Clip.mp4")
    }
}

/// The clip plays, and it comes once more after that.
fn desk() -> Desk {
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(clip(1))));
    desk.send(Command::Prepare(Some(Box::new(clip(2)))));
    desk
}

impl Desk {
    fn follows(&self) -> bool {
        let ready = self.engine.ready.as_ref();
        ready.is_some_and(|ready| ready.director.is_behind())
    }

    /// Where the item is that Kotlin believes to be open.
    fn place(&self) -> (u32, Time) {
        let place = self.engine.place().unwrap();
        let spot = place.show;
        let is_there = spot.order.is_some_and(|order| self.orders >= order);
        let position = (self.position() - spot.offset).max(Time::ZERO);
        (place.number, if is_there { position } else { spot.goal })
    }

    /// The numbers with which this item was over, and another one had gone on.
    fn followed(&self, item: u32) -> Vec<u32> {
        let heard = self.heard(item, FOLLOWED).into_iter();
        let read = |it: &[u8]| u32::from_le_bytes(it[..4].try_into().unwrap());
        heard.map(read).collect()
    }

    /// The display never had to wait for a picture since the one with this number.
    #[track_caller]
    fn assert_no_gap(&self, since: usize) {
        for pair in self.seen[since..].windows(2) {
            let step = pair[1].1 - pair[0].1;
            assert!(step > Time::ZERO && step <= PICTURE, "{pair:?}");
        }
    }
}

#[test]
fn the_next_item_goes_on_where_the_one_before_ends() {
    let mut desk = desk();
    let emptied = desk.emptied;
    desk.run(3900);
    assert!(desk.follows());
    assert_eq!(desk.place().0, 1);
    desk.run(300);
    // Kotlin does not know it yet, so it hears where the item before has ended.
    assert_eq!(desk.followed(1), [1]);
    assert_eq!(desk.place(), (1, END));
    assert!(desk.engine.is_ahead());
    assert_eq!(desk.engine.item(), Some(2));
    assert!(desk.acts.contains(&Act::Forget(1)));
    desk.send(Command::Follow { item: 2, number: 3 });
    assert!(!desk.engine.is_ahead());
    let (number, position) = desk.place();
    assert!(number == 3 && position > ms(100) && position < ms(300));
    assert!(desk.is_ready(2, 3));
    desk.run(1000);
    assert_eq!(desk.heard(2, 19).len(), 1);
    assert_eq!(desk.statuses(2).last(), Some(&(3, PLAYING)));
    let old: Vec<_> = desk.statuses(1).iter().map(|status| status.1).collect();
    assert_eq!(old, [LOADING, PLAYING]);
    // Nothing had to begin anew for that.
    assert_eq!(desk.emptied, emptied);
    desk.assert_no_gap(0);
    // It is an item like all others.
    desk.send(Command::Seek {
        number: 4,
        to: ms(2000),
    });
    let (number, position) = desk.place();
    assert!(number == 4 && position >= ms(2000) && position < ms(2050));
    desk.run(3000);
    assert_eq!(desk.statuses(2).last(), Some(&(4, ENDED)));
}

#[test]
fn an_item_that_has_followed_already_does_not_open_again() {
    let mut desk = desk();
    let emptied = desk.emptied;
    desk.run(4100);
    assert!(desk.engine.is_ahead());
    // The viewer has gone on by hand before Kotlin knew.
    desk.send(Command::Open(Box::new(clip(2))));
    assert!(!desk.engine.is_ahead());
    let (number, position) = desk.place();
    assert!(number == 2 && position > ms(50) && position < ms(150));
    desk.run(1000);
    assert_eq!(desk.statuses(2).last(), Some(&(2, PLAYING)));
    assert_eq!(desk.emptied, emptied);
    desk.assert_no_gap(0);
}

#[test]
fn what_kotlin_says_too_late_is_not_about_the_next_item() {
    let mut desk = desk();
    desk.run(4100);
    assert!(desk.engine.is_ahead());
    let forward = true;
    desk.send(Command::Seek {
        number: 3,
        to: Time::ZERO,
    });
    desk.send(Command::Step { number: 4, forward });
    desk.send(Command::Repeat(Some((ms(1000), ms(2000)))));
    assert_eq!(desk.place(), (1, END));
    // This is about whatever plays.
    desk.send(Command::Pause);
    let position = desk.position();
    desk.run(100);
    assert_eq!(desk.position(), position);
    desk.send(Command::Follow { item: 2, number: 5 });
    assert_eq!(desk.place(), (5, position - END));
    assert_eq!(desk.statuses(2).last(), Some(&(5, PAUSED)));
    // Now it is about this one.
    desk.send(Command::Seek {
        number: 6,
        to: ms(500),
    });
    assert_eq!(desk.place(), (6, ms(500)));
    // Kotlin can also want something else in place of what has followed.
    desk.send(Command::Open(Box::new(clip(7))));
    assert_eq!(desk.place(), (7, Time::ZERO));
}

#[test]
fn whoever_opens_something_does_not_care_what_has_followed() {
    let mut desk = desk();
    desk.run(4100);
    assert!(desk.engine.is_ahead());
    desk.send(Command::Open(Box::new(clip(3))));
    assert!(!desk.engine.is_ahead());
    assert!(desk.acts.contains(&Act::Forget(2)));
    desk.run(200);
    let (number, position) = desk.place();
    assert!(number == 3 && position > ms(100) && position < ms(300));
}

#[test]
fn a_viewer_can_go_back_in_the_last_moment() {
    let mut desk = desk();
    desk.run(3950);
    assert!(desk.follows());
    desk.send(Command::Seek {
        number: 3,
        to: ms(3000),
    });
    assert!(!desk.follows());
    let before = desk.seen.len();
    desk.run(900);
    let (number, position) = desk.place();
    assert!(number == 3 && position > ms(3800) && position < END);
    assert!(desk.follows());
    desk.run(300);
    assert_eq!(desk.followed(1), [3]);
    desk.assert_no_gap(before);
}

#[test]
fn a_pause_at_the_border_is_one_of_the_item_that_can_be_seen() {
    let mut desk = desk();
    desk.run(3950);
    desk.send(Command::Pause);
    desk.run(500);
    assert!(desk.followed(1).is_empty());
    assert_eq!(desk.statuses(1).last(), Some(&(1, PAUSED)));
    desk.send(Command::Play);
    desk.run(100);
    assert_eq!(desk.followed(1), [1]);
    desk.assert_no_gap(0);
}

#[test]
fn whoever_pauses_and_goes_to_the_end_sees_that() {
    let mut desk = desk();
    desk.run(3950);
    assert!(desk.follows());
    desk.send(Command::Pause);
    desk.send(Command::Seek { number: 3, to: END });
    desk.run(500);
    assert!(desk.followed(1).is_empty());
    assert!(desk.is_ready(1, 3));
    assert_eq!(desk.statuses(1).last(), Some(&(3, ENDED)));
    assert!(desk.seen.last().unwrap().1 < END);
}

#[test]
fn a_viewer_can_go_on_before_the_end() {
    let mut desk = desk();
    desk.run(3800);
    assert!(desk.follows());
    desk.send(Command::Open(Box::new(clip(2))));
    assert_eq!(desk.place(), (2, Time::ZERO));
    assert!(desk.is_ready(2, 2));
    let before = desk.seen.len() - 1;
    desk.run(500);
    assert!(desk.followed(1).is_empty());
    desk.assert_no_gap(before);
}

#[test]
fn another_item_can_follow_in_the_last_moment() {
    let mut desk = desk();
    desk.run(3900);
    assert!(desk.follows());
    let other = Opening {
        plays: true,
        ..opening(3, "file:///Tracks.mkv")
    };
    desk.send(Command::Prepare(Some(Box::new(other))));
    assert!(desk.acts.contains(&Act::Forget(2)));
    desk.run(300);
    assert_eq!(desk.followed(1), [1]);
    assert_eq!(desk.engine.item(), Some(3));
    // It has other pictures than the clip.
    let (width, _) = desk.seen[0];
    let first = desk.seen.iter().find(|picture| picture.0 != width);
    assert_eq!(first.unwrap().1, END);
    // And if nothing follows any more, the item ends.
    let mut desk = self::desk();
    desk.run(3900);
    desk.send(Command::Prepare(None));
    desk.run(300);
    assert!(desk.followed(1).is_empty());
    assert_eq!(desk.statuses(1).last(), Some(&(1, ENDED)));
}

#[test]
fn the_speed_counts_for_the_next_item_as_well() {
    let mut desk = desk();
    desk.run(3000);
    desk.send(Command::Rate(2.));
    desk.run(600);
    assert_eq!(desk.followed(1), [1]);
    desk.send(Command::Follow { item: 2, number: 3 });
    let before = desk.place().1;
    desk.run(500);
    let ran = desk.place().1 - before;
    assert!(ran >= ms(999) && ran <= ms(1001), "{ran:?}");
}

#[test]
fn the_next_item_has_the_speed_that_was_set_before_it_loads() {
    let mut slow = Desk::new();
    slow.is_offline = true;
    slow.send(Command::Open(Box::new(clip(1))));
    slow.send(Command::Prepare(Some(Box::new(clip(2)))));
    assert!(slow.engine.ready.is_none());
    slow.send(Command::Rate(2.));
    slow.is_offline = false;
    // Kotlin says how fast to play only when it opens something.
    let mut fast = Desk::new();
    let first = Opening {
        rate: 2.,
        ..clip(1)
    };
    fast.send(Command::Open(Box::new(first)));
    fast.send(Command::Prepare(Some(Box::new(clip(2)))));
    for mut desk in [slow, fast] {
        desk.run(2100);
        assert_eq!(desk.followed(1), [1]);
        desk.send(Command::Follow { item: 2, number: 3 });
        let before = desk.place().1;
        desk.run(500);
        let ran = desk.place().1 - before;
        assert!(ran >= ms(999) && ran <= ms(1001), "{ran:?}");
    }
}

#[test]
fn the_next_item_goes_by_wishes_from_before_it_loads() {
    let mut desk = Desk::new();
    desk.is_offline = true;
    desk.send(Command::Open(Box::new(clip(1))));
    // It speaks English and French.
    let next = Opening {
        plays: true,
        ..opening(2, "file:///Tracks.mkv")
    };
    desk.send(Command::Prepare(Some(Box::new(next))));
    assert!(desk.engine.ready.is_none());
    desk.send(Command::Prefer(Wishes {
        languages: vec!["fr".to_owned()],
        ..Wishes::default()
    }));
    desk.is_offline = false;
    desk.run(4100);
    assert_eq!(desk.followed(1), [1]);
    let sound = &desk.packets[1].last().unwrap().format;
    assert!(
        sound.track.language.starts_with("fr"),
        "{}",
        sound.track.language
    );
}

#[test]
fn nobody_hears_too_early_how_the_next_pictures_look() {
    let told = |desk: &Desk, item, shape| {
        let picture = wire::Message::Picture(shape).write(item);
        desk.told.iter().filter(|it| **it == picture).count()
    };
    let [clip, other] = [(640, 360), (128, 72)].map(|(width, height)| Shape { width, height });
    let mut desk = desk();
    desk.engine.hear(Note::Shape(clip), desk.moment());
    desk.run(3950);
    assert!(desk.follows());
    assert_eq!(told(&desk, 1, clip), 1);
    // The decoder knows it some pictures ahead.
    desk.engine.hear(Note::Shape(other), desk.moment());
    desk.settle();
    assert_eq!(told(&desk, 1, other) + told(&desk, 2, other), 0);
    desk.run(200);
    assert_eq!(desk.followed(1), [1]);
    assert_eq!((told(&desk, 1, other), told(&desk, 2, other)), (0, 1));
}

#[test]
fn an_item_that_waits_for_its_server_follows_all_the_same() {
    let mut desk = desk();
    desk.run(3900);
    assert!(desk.follows());
    let emptied = desk.emptied;
    let ready = desk.engine.ready.as_mut().unwrap();
    ready.status = Status::Reconnecting { attempt: 1 };
    desk.settle();
    assert!(desk.follows());
    assert_eq!(desk.emptied, emptied);
}

#[test]
fn an_item_that_has_to_stop_earlier_is_over_before_the_next_one() {
    let short = Opening {
        end: Some(ms(2500)),
        ..clip(1)
    };
    let mut desk = Desk::new();
    desk.send(Command::Open(Box::new(short)));
    desk.send(Command::Prepare(Some(Box::new(clip(2)))));
    desk.run(3000);
    assert!(desk.followed(1).is_empty());
    assert_eq!(desk.statuses(1).last(), Some(&(1, ENDED)));
    // A part that repeats does not end at all.
    let mut desk = self::desk();
    desk.run(3900);
    desk.send(Command::Repeat(Some((ms(3000), END))));
    desk.run(5000);
    assert!(desk.followed(1).is_empty());
    assert_eq!(desk.place().0, 1);
}

#[test]
fn sound_that_the_device_cannot_play_waits_for_its_turn() {
    let mut desk = desk();
    desk.run(3900);
    assert!(desk.follows());
    let format = desk.packets[1].last().unwrap().format.clone();
    let complaint = Complaint {
        trouble: Trouble::Refused(format),
        flushes: desk.emptied[1],
    };
    let moment = desk.moment();
    desk.engine
        .hear(Note::Complaint(Lane::Sound, complaint), moment);
    desk.settle();
    assert!(!desk.follows());
    // It was not about the item that plays, so that one still has its sound.
    assert!(desk.heard(1, 24).is_empty());
    desk.run(300);
    assert!(desk.followed(1).is_empty());
    assert_eq!(desk.statuses(1).last(), Some(&(1, ENDED)));
}

#[test]
fn the_next_item_takes_nothing_away_from_the_one_that_plays() {
    let address = "https://example.com/Clip.mp4";
    let begins = |desk: &Desk| desk.loads.iter().any(|load| load.0 == 2);
    let play = |desk: &mut Desk, end| {
        let first = Opening {
            plays: true,
            end,
            ..opening(1, address)
        };
        desk.send(Command::Open(Box::new(first)));
        desk.send(Command::Prepare(Some(Box::new(clip(2)))));
    };
    // The connection breaks on the way, and the rest of the first item is missing.
    let mut desk = Desk::new();
    (desk.cut, desk.reach) = ("https", 250_000);
    play(&mut desk, None);
    desk.run(500);
    assert_eq!(desk.statuses(1).last(), Some(&(1, PLAYING)));
    assert!(!begins(&desk));
    desk.reach = u64::MAX;
    desk.run(2000);
    assert!(begins(&desk));
    // Whoever stops earlier needs no more than that.
    let mut desk = Desk::new();
    (desk.cut, desk.reach) = ("https", 250_000);
    play(&mut desk, Some(ms(2000)));
    desk.run(500);
    assert!(begins(&desk));
}

/// What Kotlin does with a queue that never ends.
struct Queue {
    desk: Desk,
    /// The number that was given last, the item that Kotlin believes to be open, the last
    /// command that moved it, and what comes next.
    numbers: u32,
    item: u32,
    moved: u32,
    next: u32,
    /// How often one item followed another one without a gap.
    count: u32,
}

impl Queue {
    fn new() -> Self {
        let mut desk = Desk::new();
        desk.send(Command::Open(Box::new(clip(1))));
        desk.send(Command::Prepare(Some(Box::new(clip(2)))));
        Self {
            desk,
            numbers: 2,
            item: 1,
            moved: 1,
            next: 2,
            count: 0,
        }
    }

    fn number(&mut self) -> u32 {
        self.numbers += 1;
        self.numbers
    }

    fn prepare(&mut self) {
        self.next = self.number();
        self.desk
            .send(Command::Prepare(Some(Box::new(clip(self.next)))));
    }

    fn open(&mut self, item: u32) {
        (self.item, self.moved) = (item, item);
        self.desk.send(Command::Open(Box::new(clip(item))));
        self.prepare();
    }

    /// Hear what the engine has said.
    fn listen(&mut self) {
        let followed = self.desk.followed(self.item);
        if let Some(number) = followed.last() {
            if *number == self.moved {
                self.count += 1;
                self.moved = self.number();
                self.item = self.next;
                let (item, number) = (self.item, self.moved);
                self.desk.send(Command::Follow { item, number });
                self.prepare();
            } else {
                let item = self.number();
                self.open(item);
            }
        } else if self.desk.statuses(self.item).last() == Some(&(self.moved, ENDED)) {
            self.open(self.next);
        }
    }
}

/// Let everything happen to a queue that can.
fn torment(seed: u64) {
    let mut dice = Dice(seed * 7919);
    let mut queue = Queue::new();
    for _ in 0..60 {
        let is_late = dice.roll(3) == 0;
        match dice.roll(14) {
            0 => queue.desk.send(Command::Pause),
            1 | 2 => queue.desk.send(Command::Play),
            3..=5 => {
                let to = ms(3000 + dice.roll(1050) as i64);
                let number = queue.number();
                queue.moved = number;
                queue.desk.send(Command::Seek { number, to });
            }
            6 => {
                let number = queue.number();
                queue.moved = number;
                let forward = dice.roll(2) == 0;
                queue.desk.send(Command::Step { number, forward });
            }
            7 => {
                let rate = [0.5, 1., 2.][dice.roll(3) as usize];
                queue.desk.send(Command::Rate(rate));
            }
            8 => queue.prepare(),
            9 => queue.open(queue.next),
            10 => queue.desk.lose(Lane::ALL[dice.roll(2) as usize]),
            11 => {
                let moment = queue.desk.moment();
                let has_window = dice.roll(2) == 0;
                queue.desk.engine.hear(Note::Window(has_window), moment);
                queue.desk.settle();
            }
            12 => {
                let delay = ms(dice.roll(100) as i64);
                queue.desk.send(Command::SoundDelay(delay));
            }
            _ => (),
        }
        if !is_late {
            queue.listen();
        }
        queue.desk.run(dice.roll(60) * 10);
        queue.listen();
        queue.desk.assert_in_step();
        let (number, position) = queue.desk.place();
        // Many seeks in a row are one, so the last one can still wait.
        let show = queue.desk.engine.show.as_ref().unwrap();
        assert!(number == queue.moved || show.pending.is_some(), "{seed}");
        assert!(position <= END, "{seed} {position:?}");
    }
    // Everything gets well again.
    let moment = queue.desk.moment();
    queue.desk.engine.hear(Note::Window(true), moment);
    queue.desk.settle();
    queue.desk.send(Command::SoundDelay(Time::ZERO));
    queue.desk.send(Command::Rate(1.));
    queue.desk.send(Command::Play);
    let is_over = |queue: &Queue| queue.desk.statuses(queue.item).last().unwrap().1 == ENDED;
    for _ in 0..500 {
        queue.desk.run(10);
        queue.listen();
    }
    assert!(!is_over(&queue), "{seed}");
    let (count, seen) = (queue.count, queue.desk.seen.len() - 1);
    for _ in 0..800 {
        queue.desk.run(10);
        queue.listen();
    }
    assert_eq!(queue.count, count + 2, "{seed}");
    queue.desk.assert_no_gap(seen);
}

#[test]
fn whatever_happens_the_queue_goes_on() {
    let seeds = std::env::var("XVP_SEED")
        .ok()
        .and_then(|it| it.parse().ok());
    for seed in seeds.map_or(1..40, |seed| seed..seed + 1) {
        torment(seed);
    }
}
