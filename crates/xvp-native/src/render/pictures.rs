//! Which decoded picture the display gets, and when.
//!
//! A decoder gives pictures out early, and the display takes them with the moment from
//! which they are to be seen. So nobody has to be awake at each refresh: a few pictures at
//! a time are on their way. But what is on its way cannot be taken back when the viewer
//! pauses, so there are never more than it takes.

use super::{
    ORIGIN,
    clock::{Clock, Instant},
    grid::{Grid, Place},
    stamp,
};
use crate::playback::Packet;
use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};
use xvp_core::time::Time;

/// The refreshes of a display that nobody knows yet.
const PERIOD: Duration = Duration::from_nanos(16_666_667);
/// How long it takes at least until a new picture is seen, however fast the display is.
const SOONEST: Duration = Duration::from_millis(16);
/// This side can wake up so much later than it wants to, until something else is known.
const LATE: Duration = Duration::from_millis(12);
/// No more than this, or the viewer waits too long for a pause.
const LATEST: Duration = Duration::from_millis(150);
/// Whoever was late once can be later the next time.
const MARGIN: Duration = Duration::from_millis(8);
/// So many pictures can be on their way to the display. A decoder has few to spare.
const AWAY: usize = 5;
/// A picture goes to the display with a moment so long before the refresh that shows it.
/// Then small errors make no difference, not even on a display that is faster than it says.
const EARLY: Duration = Duration::from_millis(4);
/// Files round their times, so a picture can begin this much after the position that shows
/// it.
const SLIP: Time = Time::from_millis(1);
/// Some devices change the times a little. So many microseconds are less than there are
/// between two pictures.
const NEAR: i64 = 2000;
/// No decoder holds so many pictures. If they come out with times that never went in, nobody
/// knows which of them are still inside.
const MOST: usize = 64;
/// A picture that so many later ones have overtaken is missing. This is the longest order
/// that any codec has.
const ORDER: u8 = 16;

/// What to do with a decoded picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act<P> {
    /// Give it to the display, which shows it from this moment on.
    Show(P, Instant),
    /// Give it back to the decoder. Nobody gets to see it.
    Drop(P),
}

/// How many pictures there were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// The display got these.
    pub shown: u64,
    /// So many of them after their time.
    pub late: u64,
    /// These came so late that a later one took their place, or did not even get out of the
    /// decoder. Only those count that somebody could have seen.
    pub dropped: u64,
    /// These had no place: the display has fewer refreshes than the film has pictures, or
    /// there was no display.
    pub spare: u64,
}

/// What a picture is, while it is in the decoder.
#[derive(Clone, Copy, Debug)]
struct Fed {
    present: Time,
    duration: Time,
    shown: bool,
    at_once: bool,
    /// So many later ones came out before it.
    overtaken: u8,
}

impl Fed {
    fn is_over(&self, position: Time) -> bool {
        is_over(self.present, self.duration, position)
    }
}

/// A decoded picture that waits for its moment.
#[derive(Debug)]
struct Ready<P> {
    present: Time,
    duration: Time,
    at_once: bool,
    picture: P,
}

/// The pictures of one decoder. `P` is what the platform has of a decoded one.
#[derive(Debug)]
pub struct Pictures<P> {
    fed: BTreeMap<i64, Fed>,
    /// The latest one that the decoder got since it was empty.
    latest: Option<Time>,
    ready: VecDeque<Ready<P>>,
    /// Pictures before this are not shown.
    from: Option<Time>,
    /// There is a display only since playback was here. A decoder that begins anew still has
    /// to go through some pictures from before that.
    since: Option<Time>,
    /// The last one that the display got: when it begins, and when it is over.
    last: Option<(Time, Time)>,
    /// When the last one is over that left this side since the decoder began. The display has
    /// it, or had no refresh for it, and it does not come again by itself.
    gone: Time,
    /// The moments of those that the display has, and did not show yet.
    away: VecDeque<Instant>,
    /// How late this side can wake up.
    late: Duration,
    counts: Counts,
}

impl<P> Default for Pictures<P> {
    fn default() -> Self {
        Self {
            fed: BTreeMap::new(),
            latest: None,
            ready: VecDeque::new(),
            from: None,
            since: None,
            last: None,
            gone: Time::ZERO,
            away: VecDeque::new(),
            late: LATE,
            counts: Counts::default(),
        }
    }
}

impl<P> Pictures<P> {
    /// Whether the decoder can go on with a packet. Some devices sort the times by
    /// themselves, so they cannot go back without forgetting what they have.
    pub fn follows(&self, packet: &Packet) -> bool {
        !packet.key || self.latest.is_none_or(|latest| packet.present > latest)
    }

    /// A packet goes to the decoder. This is the time to give it, in microseconds. The
    /// picture comes back with the same one.
    pub fn feed(&mut self, packet: &Packet) -> i64 {
        if self.latest.is_none() {
            // What did not come out by now never will.
            self.fed.clear();
        }
        self.latest = self.latest.max(Some(packet.present));
        // Two pictures cannot have the same time.
        let mut key = stamp(packet.present);
        while self.fed.contains_key(&key) {
            key += 1;
        }
        let fed = Fed {
            present: packet.present,
            duration: packet.duration,
            shown: packet.shown,
            at_once: packet.at_once,
            overtaken: 0,
        };
        self.fed.insert(key, fed);
        if self.fed.len() > MOST {
            self.fed.pop_first();
        }
        key
    }

    /// The decoder has nothing any more, and begins anew.
    fn forget(&mut self) {
        self.fed.clear();
        (self.latest, self.gone) = (None, Time::ZERO);
    }

    /// The decoder gave out a picture. [`Self::next`] says what to do with it, unless this
    /// gives it back: then nobody is to see it.
    pub fn decoded(&mut self, key: i64, picture: P) -> Option<P> {
        let fed = self.take(key).unwrap_or(Fed {
            present: Time::from_micros(key.saturating_sub(ORIGIN)),
            duration: Time::ZERO,
            // Nothing can be later than all that went in.
            shown: self.latest.is_some_and(|latest| key <= stamp(latest)),
            at_once: false,
            overtaken: 0,
        });
        let is_past = self.from.is_some_and(|from| fed.is_over(from));
        // Some decoders give pictures out of their order.
        let is_old = self.last.is_some_and(|(last, _)| fed.present < last);
        if !fed.shown || is_old || (is_past && !fed.at_once) {
            return Some(picture);
        }
        let later = self.ready.iter().rev();
        let later = later.take_while(|ready| ready.present > fed.present);
        let place = self.ready.len() - later.count();
        let ready = Ready {
            present: fed.present,
            duration: fed.duration,
            at_once: fed.at_once,
            picture,
        };
        self.ready.insert(place, ready);
        None
    }

    /// The decoder has given out everything, or takes too long to do so. What comes next
    /// begins anew.
    pub fn drained(&mut self) {
        self.latest = None;
    }

    /// What is known about a picture that the decoder gave out.
    fn take(&mut self, key: i64) -> Option<Fed> {
        let near = key.saturating_sub(NEAR)..=key.saturating_add(NEAR);
        let near = self.fed.range(near).map(|(at, _)| *at);
        let key = near.min_by_key(|at| at.abs_diff(key))?;
        let fed = self.fed.remove(&key);
        // Most decoders give pictures out in the order in which they are seen. Then the
        // ones before this were left out, because something that they need is missing.
        self.fed.retain(|at, fed| {
            fed.overtaken += u8::from(*at < key);
            fed.overtaken < ORDER
        });
        fed
    }

    /// The pictures that the decoder still has to give out.
    fn inside(&self) -> impl Iterator<Item = &Fed> {
        let fed = self.fed.values();
        fed.filter(|fed| fed.shown && fed.overtaken == 0)
    }

    /// Forget everything, as the decoder does. These are the pictures to give back, if it
    /// still wants them. What comes next can be the same ones again in another quality, and
    /// goes on at the position of the clock. The ones before that are only for the decoder.
    pub fn flush(&mut self, position: Time) -> impl Iterator<Item = P> {
        self.forget();
        self.from = Some(position);
        std::mem::take(&mut self.ready)
            .into_iter()
            .map(|ready| ready.picture)
    }

    /// Playback goes on somewhere else, and nothing is shown that is over before this. The
    /// viewer went there, or the film has a hole. These are the pictures to give back.
    pub fn skip(&mut self, from: Time) -> impl Iterator<Item = P> {
        (self.from, self.since) = (Some(from), None);
        // The one on the display can still be the right one.
        let limit = from + SLIP;
        let is_there = |(begin, end): &(Time, Time)| *begin <= limit && *end > limit;
        self.last = self.last.filter(is_there);
        let kept = std::mem::take(&mut self.ready);
        let is_over =
            |ready: &Ready<P>| !ready.at_once && is_over(ready.present, ready.duration, from);
        let (over, kept): (Vec<_>, _) = kept.into_iter().partition(is_over);
        self.ready = kept.into();
        over.into_iter().map(|ready| ready.picture)
    }

    /// Whether the picture of a place is gone already, and a later one is on the display or
    /// none at all. Only after [`Self::skip`].
    pub fn is_gone(&self, from: Time) -> bool {
        self.last.is_none() && self.gone > from + SLIP
    }

    /// Leave out what did not come out of the decoder yet, because it is too late for all of
    /// it. So many more pictures did not even get there.
    pub fn leave(&mut self, more: usize) -> impl Iterator<Item = P> {
        let inside = self.inside().map(|fed| (fed.present, fed.duration));
        let ready = self.ready.iter().map(|it| (it.present, it.duration));
        let left = inside.chain(ready);
        let left = left.filter(|(present, duration)| self.is_missed(*present, *duration));
        self.counts.dropped += (left.count() + more) as u64;
        self.forget();
        let ready = std::mem::take(&mut self.ready);
        ready.into_iter().map(|ready| ready.picture)
    }

    /// Playback is here, and from now on somebody can see it. The display is a new one that
    /// has nothing yet.
    pub fn appear(&mut self, position: Time) {
        (self.since, self.last) = (Some(position), None);
    }

    /// Whether somebody misses a picture that does not get to the display. Nobody does if it
    /// was over before there was one, or before the place where playback began, or if the
    /// display had it already.
    pub fn is_missed(&self, present: Time, duration: Time) -> bool {
        let is_new = self.last.is_none_or(|(last, _)| present > last);
        let from = self.from.max(self.since);
        is_new && from.is_none_or(|from| !is_over(present, duration, from))
    }

    /// When the next picture begins that has to come out of the decoder.
    pub fn awaited(&self) -> Option<Time> {
        self.inside().next().map(|fed| fed.present)
    }

    /// Nobody can see anything at the moment. This gives back what is over at a position,
    /// but never the last one: it is the first thing to see again.
    pub fn pass(&mut self, position: Time) -> Option<P> {
        let is_due = |next: &Ready<P>| next.present <= position + SLIP;
        self.ready.get(1).filter(|next| is_due(next))?;
        self.counts.spare += 1;
        self.ready.pop_front().map(|ready| ready.picture)
    }

    /// Whether the decoder still has the picture of a position, or a later one.
    pub fn is_awaited(&self, position: Time) -> bool {
        self.inside()
            .any(|fed| !is_over(fed.present, fed.duration, position))
    }

    /// When [`Self::pass`] has something to give back.
    pub fn passes(&self, clock: &Clock) -> Option<Instant> {
        clock.when(self.ready.get(1)?.present)
    }

    /// The decoder is gone, and with it all that did not get to the display. These are not
    /// worth anything any more.
    pub fn lose(&mut self) -> impl Iterator<Item = P> {
        self.forget();
        let ready = std::mem::take(&mut self.ready);
        ready.into_iter().map(|ready| ready.picture)
    }

    /// Whether the display has the picture of a position, or a later one.
    pub fn is_there(&self, position: Time) -> bool {
        // Some pictures do not say how long they last.
        self.last
            .is_some_and(|(begin, end)| end > position || begin == end)
    }

    /// Whether there is something to see at the position of a clock that is about to run.
    pub fn is_primed(&self, position: Time) -> bool {
        self.is_there(position) || !self.ready.is_empty()
    }

    /// The last picture that the display got. Whoever pauses stops there, because it cannot
    /// be taken back.
    pub fn last(&self) -> Option<Time> {
        self.last.map(|(begin, _)| begin)
    }

    /// How many are decoded and wait.
    pub fn waiting(&self) -> usize {
        self.ready.len()
    }

    /// How many pictures there were.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// This side woke up so much later than it wanted to. If that happens, pictures go to
    /// the display earlier.
    pub fn overslept(&mut self, by: Duration) {
        let wanted = (by + MARGIN).clamp(LATE, LATEST);
        // It takes some hundred quiet pictures to believe that all is well again.
        let calm = self.late - (self.late - LATE) / 256;
        self.late = wanted.max(calm);
    }

    /// What to do next, if there is something to do at this moment. Ask until there is
    /// not.
    pub fn next(&mut self, clock: &Clock, grid: &mut Grid, now: Instant) -> Option<Act<P>> {
        while self.away.front().is_some_and(|at| *at <= now) {
            self.away.pop_front();
        }
        if clock.is_running() {
            self.run(clock, grid, now)
        } else {
            self.stand(clock.position(now), now)
        }
    }

    /// When to ask again, if nothing else happens before.
    pub fn deadline(&self, clock: &Clock, grid: &Grid) -> Option<Instant> {
        let first = self.ready.front().filter(|_| clock.is_running())?;
        let wanted = clock.when(first.present)? - self.lead(grid);
        // Or once one of those on their way is there.
        let there = self.away.len().checked_sub(AWAY);
        let there = there.and_then(|at| self.away.get(at));
        Some(there.map_or(wanted, |at| wanted.max(*at)))
    }

    /// When the last picture goes to the display that is decoded. None if there is none, or
    /// as long as the clock stands.
    pub fn lasts(&self, clock: &Clock, grid: &Grid) -> Option<Instant> {
        let last = self.ready.back().filter(|_| clock.is_running())?;
        Some(clock.when(last.present)? - self.lead(grid))
    }

    /// So long before it is seen, a picture goes to the display.
    fn lead(&self, grid: &Grid) -> Duration {
        2 * grid.period().unwrap_or(PERIOD) + self.late
    }

    /// While the clock stands, only the picture of its position is to be seen.
    fn stand(&mut self, position: Time, now: Instant) -> Option<Act<P>> {
        let is_due = |ready: &Ready<P>| ready.at_once || ready.present <= position + SLIP;
        let due = self.ready.iter().take_while(|ready| is_due(ready)).count();
        if due == 0 {
            return None;
        }
        let first = self.ready.pop_front()?;
        if due > 1 {
            // There is a later one that is due as well.
            return Some(Act::Drop(first.picture));
        }
        Some(self.show(first, now))
    }

    fn run(&mut self, clock: &Clock, grid: &mut Grid, now: Instant) -> Option<Act<P>> {
        let period = grid.period().unwrap_or(PERIOD);
        let soonest = now + period.max(SOONEST);
        let due = |ready: &Ready<P>| clock.when(ready.present);
        let first = due(self.ready.front()?)?;
        if first > now + self.lead(grid) || self.away.len() >= AWAY {
            return None;
        }
        // It is late, and so is the next one. Only one of them can be seen.
        let next = self.ready.get(1).and_then(due);
        if first < soonest && next.is_some_and(|next| next <= soonest) {
            let ready = self.ready.pop_front()?;
            if self.is_missed(ready.present, ready.duration) {
                self.counts.dropped += 1;
            } else {
                self.counts.spare += 1;
            }
            return Some(Act::Drop(ready.picture));
        }
        let ready = self.ready.pop_front()?;
        match grid.place(first, soonest) {
            Place::At(refresh) => {
                self.counts.late += u64::from(first < now);
                let early = grid.period().map_or(Duration::ZERO, |p| EARLY.min(p / 2));
                Some(self.show(ready, refresh - early))
            }
            Place::Shared => {
                self.counts.spare += 1;
                self.gone = ready.present + ready.duration;
                Some(Act::Drop(ready.picture))
            }
        }
    }

    fn show(&mut self, ready: Ready<P>, at: Instant) -> Act<P> {
        self.gone = ready.present + ready.duration;
        self.last = Some((ready.present, self.gone));
        self.counts.shown += 1;
        self.away.push_back(at);
        Act::Show(ready.picture, at)
    }
}

/// Whether nothing of a picture is left to see at a position.
fn is_over(present: Time, duration: Time, position: Time) -> bool {
    if duration > Time::ZERO {
        present + duration <= position + SLIP
    } else {
        present + SLIP < position
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        playback::{
            Lane,
            testing::{Dice, format, packet},
        },
        render::testing::{Screen, Sight, ms},
    };
    use std::rc::Rc;

    const START: Instant = Instant::from_nanos(7_000_000_000);

    /// Play a film for some seconds. `decode` is how many milliseconds a picture takes, and
    /// `sleep` how many this side oversleeps.
    fn play(
        rate: f64,
        screen: &mut Screen,
        seconds: f64,
        decode: impl Fn(usize) -> f64,
        mut sleep: impl FnMut() -> f64,
    ) -> Counts {
        const BUFFERS: usize = 5;
        let format = format(1, Lane::Picture);
        let mut pictures = Pictures::default();
        let mut grid = Grid::default();
        let mut clock = Clock::default();
        clock.stand(Time::ZERO);
        clock.run(Time::ZERO, START + Duration::from_millis(100), 1., START);
        let (mut now, mut fed, mut done) = (START, 0, START.nanos());
        let mut decoding: VecDeque<(i64, i64, usize)> = VecDeque::new();
        let end = START + Duration::from_secs_f64(seconds);
        let mut looked = START - Duration::from_secs(1);
        screen.open(true);
        while now < end {
            if now.since(looked) > 500_000_000 {
                looked = now;
                let period = Duration::from_nanos(screen.period.unsigned_abs());
                grid.observe(screen.refresh(now), period);
            }
            // The decoder works on one picture after the other, while it has room.
            while decoding.len() + pictures.waiting() < BUFFERS {
                let present = Time::from_seconds(fed as f64 / rate).unwrap();
                let key = pictures.feed(&packet(&format, present, Time::ZERO, fed == 0));
                done = done.max(now.nanos()) + (decode(fed) * 1e6) as i64;
                decoding.push_back((done, key, fed));
                fed += 1;
            }
            while decoding.front().is_some_and(|(at, ..)| *at <= now.nanos()) {
                let (_, key, number) = decoding.pop_front().unwrap();
                assert_eq!(pictures.decoded(key, number), None);
            }
            while let Some(act) = pictures.next(&clock, &mut grid, now) {
                if let Act::Show(picture, at) = act {
                    let sight = Sight {
                        present: Time::ZERO,
                        number: picture as u32,
                    };
                    screen.give(sight, Rc::new(()), at, now);
                }
            }
            let wake = pictures.deadline(&clock, &grid).unwrap_or(end);
            let wake = decoding.front().map_or(wake, |(at, ..)| {
                // Whoever has something to show does not wait for more.
                if pictures.waiting() == 0 {
                    Instant::from_nanos(*at)
                } else {
                    wake
                }
            });
            let late = Duration::from_secs_f64(sleep() / 1000.);
            let before = now;
            now = now.max(wake) + late;
            if now == before {
                now = now + Duration::from_micros(100);
            }
            pictures.overslept(late);
            screen.advance(now);
        }
        pictures.counts()
    }

    #[test]
    fn pictures_with_times_that_never_went_in_do_not_pile_up() {
        let format = format(1, Lane::Picture);
        let mut pictures = Pictures::default();
        for number in 0..500 {
            let at = ms(40 * number);
            let key = pictures.feed(&packet(&format, at, ms(40), number == 0));
            // All of them are wrong by 5 ms.
            pictures.decoded(key + 5000, ());
            assert!(pictures.waiting() <= 1);
            pictures.skip(at + ms(40)).for_each(drop);
        }
        assert!(pictures.fed.len() <= MOST);
    }

    #[test]
    fn every_picture_is_seen_for_the_same_time() {
        for (rate, hertz, turns) in [
            (30., 60., 2),
            (60., 60., 1),
            (24., 120., 5),
            (25., 50., 2),
            (60., 120., 2),
            (30., 90., 3),
        ] {
            for phase in [0., 0.13, 0.5, 0.77] {
                let mut dice = Dice(42);
                let mut screen = Screen::new(hertz, phase, START);
                // Threads wake up late all the time.
                let sleep = || dice.roll(4000) as f64 / 1000.;
                let counts = play(rate, &mut screen, 10., |_| 5., sleep);
                assert_eq!((counts.late, counts.spare, screen.lost), (0, 0, 0));
                let seen = screen.turns();
                let uneven = seen.iter().skip(2).filter(|&&n| n != turns).count();
                assert_eq!(uneven, 0, "{rate} on {hertz} from {phase}: {seen:?}");
            }
        }
    }

    #[test]
    fn film_on_sixty_refreshes_is_as_even_as_it_can_be() {
        for phase in [0., 0.3, 0.5, 0.9] {
            let mut screen = Screen::new(60., phase, START);
            let counts = play(24., &mut screen, 10., |_| 5., || 0.7);
            assert_eq!((counts.late, counts.spare, screen.lost), (0, 0, 0));
            let seen = screen.turns();
            let pairs = seen[4..].windows(2).all(|pair| pair[0] + pair[1] == 5);
            assert!(pairs, "{seen:?}");
        }
    }

    #[test]
    fn a_picture_that_takes_long_is_hidden_by_the_ones_before() {
        // Every fiftieth takes as long as three.
        let slow = |n: usize| if n % 50 == 49 { 100. } else { 8. };
        let mut screen = Screen::new(60., 0.2, START);
        let counts = play(30., &mut screen, 10., slow, || 0.5);
        assert_eq!((counts.late, counts.spare, screen.lost), (0, 0, 0));
        assert!(screen.turns()[2..].iter().all(|&n| n == 2));
    }

    #[test]
    fn a_decoder_that_is_too_slow_still_shows_something_all_the_time() {
        let mut screen = Screen::new(60., 0.2, START);
        let counts = play(60., &mut screen, 5., |_| 20., || 0.5);
        // It decodes 50 pictures a second. None of them waits for its moment any more.
        assert!(counts.shown > 200, "{counts:?}");
        assert!(screen.turns().iter().all(|&n| n <= 3));
    }

    #[test]
    fn a_display_with_fewer_refreshes_leaves_pictures_out() {
        let mut screen = Screen::new(60., 0.4, START);
        let counts = play(120., &mut screen, 5., |_| 2., || 0.5);
        // For half a second nobody is sure about the display. It leaves them out itself.
        assert_eq!(counts.late, 0);
        assert!(screen.lost <= 31, "{}", screen.lost);
        let shown = counts.shown - screen.lost as u64;
        assert!((285..=310).contains(&shown), "{counts:?}");
        assert!((255..=310).contains(&counts.spare), "{counts:?}");
        assert!(screen.turns()[2..].iter().all(|&n| n == 1));
    }

    #[test]
    fn whoever_wakes_up_late_plans_further_ahead() {
        let mut pictures = Pictures::<()>::default();
        let mut late = |by| {
            pictures.overslept(Duration::from_millis(by));
            pictures.late.as_millis()
        };
        assert_eq!(late(2), 12);
        assert_eq!(late(45), 53);
        assert_eq!(late(4000), 150);
        for _ in 0..3000 {
            late(0);
        }
        assert_eq!(late(0), 12);
    }

    #[test]
    fn few_pictures_are_on_their_way_at_a_time() {
        let mut clock = Clock::default();
        clock.run(Time::ZERO, START, 1., START);
        let mut grid = Grid::default();
        let mut pictures = Pictures::default();
        // This side oversleeps, and wants to be far ahead.
        pictures.overslept(Duration::from_millis(500));
        fill(&mut pictures, &[20, 40, 60, 80, 100, 120, 140, 160], |_| {});
        let mut shown = |now| {
            let next = std::iter::from_fn(|| pictures.next(&clock, &mut grid, now));
            (next.count(), pictures.deadline(&clock, &grid))
        };
        let after = |at| START + Duration::from_millis(at);
        assert_eq!(shown(START), (5, Some(after(20))));
        assert_eq!(shown(after(20)), (1, Some(after(40))));
        assert_eq!(shown(after(75)), (2, None));
    }

    /// Feed pictures with these times, and decode them in the order of their times.
    fn fill(pictures: &mut Pictures<i64>, times: &[i64], change: impl Fn(&mut Packet)) {
        let format = format(1, Lane::Picture);
        let mut keys: Vec<_> = times
            .iter()
            .map(|&time| {
                let mut packet = packet(&format, ms(time), ms(40), false);
                change(&mut packet);
                (pictures.feed(&packet), time)
            })
            .collect();
        keys.sort_unstable();
        for (key, time) in keys {
            pictures.decoded(key, time);
        }
    }

    fn acts(pictures: &mut Pictures<i64>, clock: &Clock, now: Instant) -> Vec<Act<i64>> {
        let mut grid = Grid::default();
        std::iter::from_fn(|| pictures.next(clock, &mut grid, now)).collect()
    }

    #[test]
    fn a_clock_that_stands_shows_the_picture_of_its_position() {
        let mut clock = Clock::default();
        clock.stand(ms(100));
        let mut pictures = Pictures::default();
        assert!(!pictures.is_primed(ms(100)));
        fill(&mut pictures, &[0, 120, 40, 80, 160], |_| {});
        assert!(pictures.is_primed(ms(100)));
        let shown = acts(&mut pictures, &clock, START);
        assert_eq!(shown, [Act::Drop(0), Act::Drop(40), Act::Show(80, START)]);
        assert_eq!(pictures.last(), Some(ms(80)));
        // It stays there, and nothing has to be done.
        assert_eq!(acts(&mut pictures, &clock, START), []);
        assert_eq!(pictures.deadline(&clock, &Grid::default()), None);
        // Somebody goes on by a single picture.
        clock.stand(ms(120));
        assert_eq!(pictures.skip(ms(120)).count(), 0);
        let shown = acts(&mut pictures, &clock, START);
        assert_eq!(shown, [Act::Show(120, START)]);
        // A hole that ends within the last one needs no other, but one behind it does.
        assert_eq!(pictures.skip(ms(150)).count(), 0);
        assert_eq!(pictures.last(), Some(ms(120)));
        assert_eq!(pictures.skip(ms(200)).collect::<Vec<_>>(), [160]);
        assert_eq!(acts(&mut pictures, &clock, START), []);
        assert!(!pictures.is_primed(ms(200)));
        // Nor is it the right one for what comes before it.
        assert_eq!(pictures.last(), None);
    }

    #[test]
    fn pictures_that_come_out_of_order_are_put_in_order() {
        let format = format(1, Lane::Picture);
        let mut pictures = Pictures::default();
        let mut clock = Clock::default();
        let feed = |pictures: &mut Pictures<i64>, time, shown| {
            let packet = packet(&format, ms(time), ms(40), false);
            pictures.feed(&Packet { shown, ..packet })
        };
        let keys = [0, 80, 40, 60, 120].map(|time| feed(&mut pictures, time, time != 60));
        // This decoder gives them out as they went in. It still has all of them, but nobody
        // waits for one that was overtaken.
        assert_eq!(pictures.decoded(keys[0], 0), None);
        assert_eq!(pictures.awaited(), Some(ms(40)));
        assert_eq!(pictures.decoded(keys[1], 80), None);
        assert_eq!(pictures.awaited(), Some(ms(120)));
        assert_eq!(pictures.decoded(keys[2], 40), None);
        assert_eq!(pictures.decoded(keys[3], 60), Some(60));
        clock.stand(ms(80));
        let shown = acts(&mut pictures, &clock, START);
        assert_eq!(shown, [Act::Drop(0), Act::Drop(40), Act::Show(80, START)]);
        // This one is too late for good.
        let key = feed(&mut pictures, 40, true);
        assert_eq!(pictures.decoded(key, 41), Some(41));
    }

    #[test]
    fn time_does_not_go_back_inside_a_decoder() {
        let format = format(1, Lane::Picture);
        let mut pictures = Pictures::<()>::default();
        let first = |time| packet(&format, ms(time), ms(40), true);
        assert!(pictures.follows(&first(2000)));
        // The one after a key picture can be seen before it.
        for (time, key) in [(2000, true), (1960, false), (2080, false), (2040, false)] {
            let packet = packet(&format, ms(time), ms(40), key);
            assert!(pictures.follows(&packet));
            pictures.feed(&packet);
        }
        assert!(pictures.follows(&first(2120)));
        // The same pictures again, or another film.
        for time in [0, 2000, 2080] {
            assert!(!pictures.follows(&first(time)));
        }
        assert_eq!(pictures.flush(Time::ZERO).count(), 0);
        assert!(pictures.follows(&first(0)));
    }

    #[test]
    fn the_picture_of_a_seek_is_shown_without_the_clock() {
        let clock = Clock::default();
        let mut pictures = Pictures::default();
        fill(&mut pictures, &[5000], |packet| packet.at_once = true);
        let shown = acts(&mut pictures, &clock, START);
        assert_eq!(shown, [Act::Show(5000, START)]);
    }

    #[test]
    fn what_only_the_decoder_needs_is_not_shown() {
        let format = format(1, Lane::Picture);
        let mut pictures = Pictures::default();
        let mut hidden = packet(&format, ms(0), ms(40), true);
        hidden.shown = false;
        let key = pictures.feed(&hidden);
        assert_eq!(pictures.decoded(key, 1), Some(1));
        // Nor is what a hole swallows.
        assert_eq!(pictures.skip(ms(1000)).count(), 0);
        let keys = [900, 999, 1000].map(|time| {
            let packet = packet(&format, ms(time), ms(40), false);
            pictures.feed(&packet)
        });
        assert_eq!(pictures.decoded(keys[0], 2), Some(2));
        assert_eq!(pictures.decoded(keys[1], 3), None);
        assert_eq!(pictures.decoded(keys[2], 4), None);
        assert_eq!(pictures.flush(Time::ZERO).collect::<Vec<_>>(), [3, 4]);
        assert!(!pictures.is_primed(ms(1000)));
    }

    #[test]
    fn a_decoder_can_leave_pictures_out_and_make_up_times() {
        let format = format(1, Lane::Picture);
        let mut pictures = Pictures::default();
        let keys = [-40, 0, 0, 40].map(|time| {
            let packet = packet(&format, ms(time), ms(40), false);
            pictures.feed(&packet)
        });
        // Two pictures with one time can still be told apart.
        assert_eq!(keys.map(|key| key - ORIGIN), [-40_000, 0, 1, 40_000]);
        assert_eq!(pictures.decoded(keys[2], 0), None);
        assert_eq!(pictures.awaited(), Some(ms(40)));
        assert_eq!(pictures.decoded(keys[3] + 7, 1), None);
        assert_eq!(pictures.ready[1].present, ms(40));
        // One that nobody asked for has only its own time.
        assert_eq!(pictures.decoded(keys[3] - 9, 2), None);
        assert_eq!(pictures.ready[1].present, Time::from_micros(39_991));
        // But nothing can come out that is later than all that went in.
        for key in [keys[3] + 9, i64::MAX] {
            assert_eq!(pictures.decoded(key, 5), Some(5));
        }
        // Hidden ones stay hidden, whatever the device makes of their times.
        let mut hidden = packet(&format, ms(80), ms(40), false);
        hidden.shown = false;
        let key = pictures.feed(&hidden);
        assert_eq!(pictures.decoded(key - 500, 3), Some(3));
        // What was left out is forgotten in the end.
        for time in 3..30 {
            let key = pictures.feed(&packet(&format, ms(time * 40), ms(40), false));
            pictures.decoded(key, 4);
        }
        assert!(pictures.fed.is_empty());
    }

    #[test]
    fn no_time_does_any_harm() {
        // All that counts is that this comes to an end.
        let format = format(1, Lane::Picture);
        let times = [i64::MIN, -1, 0, 1000, i64::MAX].map(Time::from_micros);
        for (present, position) in times
            .iter()
            .flat_map(|one| times.map(|other| (*one, other)))
        {
            for rate in [0., 0.25, 4.] {
                let mut clock = Clock::default();
                clock.stand(position);
                clock.run(position, START, rate, START);
                let mut grid = Grid::default();
                grid.observe(START, PERIOD);
                let mut pictures = Pictures::default();
                let mut picture = packet(&format, present, present, true);
                for at_once in [false, true] {
                    picture.at_once = at_once;
                    let key = pictures.feed(&picture);
                    for key in [i64::MIN, 0, key, i64::MAX] {
                        pictures.decoded(key, ());
                    }
                    pictures.deadline(&clock, &grid);
                    pictures.passes(&clock);
                    while pictures.pass(position).is_some() {}
                    while pictures.next(&clock, &mut grid, START).is_some() {}
                    pictures.skip(position).for_each(drop);
                }
            }
        }
    }

    #[test]
    fn a_late_picture_is_better_than_none() {
        let mut clock = Clock::default();
        clock.run(Time::ZERO, START, 1., START);
        let mut pictures = Pictures::default();
        fill(&mut pictures, &[0], |_| {});
        // Nothing else is there, so it is shown 200 ms late.
        let now = START + Duration::from_millis(200);
        let shown = acts(&mut pictures, &clock, now);
        assert_eq!(shown, [Act::Show(0, now + PERIOD)]);
        // Of these, one is on time.
        fill(&mut pictures, &[40, 80, 120, 160, 200, 240, 400], |_| {});
        let shown = acts(&mut pictures, &clock, now);
        let late = [40, 80, 120, 160].map(Act::Drop);
        assert_eq!(shown[..4], late);
        assert_eq!(shown.len(), 6, "{shown:?}");
        let counts = pictures.counts();
        assert_eq!((counts.late, counts.dropped), (1, 4));
        let wake = pictures.deadline(&clock, &Grid::default()).unwrap();
        let wanted = START + Duration::from_millis(400) - 2 * PERIOD - LATE;
        assert_eq!(wake, wanted);
    }
}
