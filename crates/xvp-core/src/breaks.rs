//! The breaks in a stream, such as ads: which one is due, and where the stream goes on.
//!
//! An HLS playlist announces them as date ranges of the class
//! `com.apple.hls.interstitial`. A second player shows them over the stream. Whoever has
//! both players tells this what happens, and carries out what [`Breaks::poll`] says.

use crate::{
    adaptive::hls::DateRange,
    address::follow,
    decimal,
    json::Value,
    order::{moment, sort_by_key},
    time::Time,
};
use std::collections::{HashSet, VecDeque};

/// The class of the date ranges that announce a break.
pub const CLASS: &str = "com.apple.hls.interstitial";
/// Get a break ready this long before it is due.
const AHEAD: Time = Time::from_millis(15_000);
/// Playback does not get this far between two looks. Something else moved the stream.
const LEAP: Time = Time::from_millis(1_500);
/// A stream that begins this close behind a break begins with it.
const CLOSE: Time = Time::from_millis(250);
/// Playlists round, so breaks at the same moment can lie this far apart.
const ROUNDING: Time = Time::from_millis(1);
/// No list of ads is longer.
const ADS: usize = 64;
/// How many breaks to remember.
const BREAKS: usize = 256;

/// When a break is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cue {
    /// Before the stream begins, wherever that is.
    Before,
    /// At its date.
    During,
    /// Once the stream is over.
    After,
}

#[derive(Clone, Debug, PartialEq)]
struct Break {
    id: String,
    start: Time,
    cue: Cue,
    /// Whether a viewer sees it only one time.
    once: bool,
    /// One ad, or a list of them.
    address: String,
    listed: bool,
    /// Where the stream goes on, counted from the start of the break. Without it the
    /// break takes the place of as much of the stream.
    resume: Option<Time>,
    /// It ends after this long, whatever is left of it.
    limit: Option<Time>,
    /// The viewer must not leave it early.
    stays: bool,
    /// The viewer must not get past it without seeing it.
    blocks: bool,
}

impl Break {
    fn new(start: Time, range: &DateRange) -> Option<Self> {
        if range.class != CLASS {
            return None;
        }
        let field = |name: &str| {
            let mut fields = range.fields();
            fields.find(|(own, _)| *own == name).map(|field| field.1)
        };
        let time = |name| decimal::number(field(name)?).and_then(Time::from_seconds);
        let has = |name, word| {
            let mut words = field(name).unwrap_or_default().split(',');
            words.any(|own| own.trim() == word)
        };
        let ad = field("X-ASSET-URI");
        let address = ad.or_else(|| field("X-ASSET-LIST"))?;
        Some(Self {
            id: range.id.clone(),
            start,
            cue: if has("CUE", "PRE") {
                Cue::Before
            } else if has("CUE", "POST") {
                Cue::After
            } else {
                Cue::During
            },
            once: has("CUE", "ONCE"),
            // It has to be a whole address, and one of a server.
            address: follow("", address)?,
            listed: ad.is_none(),
            // Going back would bring the same break again.
            resume: time("X-RESUME-OFFSET").map(|resume| resume.max(Time::ZERO)),
            limit: time("X-PLAYOUT-LIMIT").filter(|limit| *limit > Time::ZERO),
            stays: has("X-RESTRICT", "SKIP"),
            blocks: has("X-RESTRICT", "JUMP"),
        })
    }
}

/// What to do next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Download this list of ads, in place of an earlier one, and answer with
    /// [`Breaks::listed`].
    List {
        /// Names it in the answer.
        number: u32,
        /// Where it is.
        address: String,
    },
    /// Open this ad in the second player, in place of what is there. Do not play it yet.
    Open {
        /// Names it in [`Breaks::hear`].
        number: u32,
        /// Where it is.
        address: String,
    },
    /// Show the second player over the stream, and let it play if the viewer wants to
    /// play. This comes again for each ad, and when something in it changes.
    Show(Ad),
    /// Let the stream go on, from another position if there is one.
    Return(Option<Time>),
    /// The breaks after the stream are over, and so is the stream.
    End,
    /// Nobody needs the second player any more.
    Close,
}

/// The ad that a viewer sees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ad {
    /// Names the break in the playlist.
    pub id: String,
    /// Which ad of the break this is, from zero.
    pub index: usize,
    /// How many there are.
    pub count: usize,
    /// Whether the viewer may leave the break now.
    pub skippable: bool,
    /// Whether the service wants a button for that now.
    pub offered: bool,
}

/// What happens in the second player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The ad can start.
    Ready,
    /// How far it is.
    At(Time),
    /// It is over, after this long.
    Ended(Time),
    /// It cannot be played.
    Failed,
}

/// Where the stream is.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The position in the stream.
    pub position: Time,
    /// Where the stream ends, if that is known.
    pub end: Option<Time>,
    /// Whether more of the stream will follow.
    pub live: bool,
    /// Whether the viewer wants to play.
    pub wanted: bool,
}

/// A break that is ready, on its way or playing.
#[derive(Debug)]
struct Current {
    event: Break,
    number: u32,
    ads: Vec<String>,
    index: usize,
    /// When the viewer may leave it, if its list says so.
    skip: Option<Time>,
    /// The ad at the index can start.
    ready: bool,
    /// Nothing is left to play in it.
    empty: bool,
    /// The length of the ads before this one, and how far this one is.
    before: Time,
    at: Time,
}

impl Current {
    fn played(&self) -> Time {
        self.before + self.at
    }

    fn skippable(&self) -> bool {
        !self.event.stays && self.played() >= self.skip.unwrap_or_default()
    }
}

/// The stream waits for this.
#[derive(Debug, Default)]
struct Turn {
    /// The breaks that are left.
    left: VecDeque<Break>,
    /// Where the stream was, and how much further it goes on.
    from: Time,
    gone: Time,
    /// The viewer wants to be somewhere else afterwards, and the stream is there.
    moved: bool,
    /// The stream is over.
    last: bool,
    /// What the viewer sees now.
    shown: Option<Ad>,
}

/// The breaks of one stream.
#[derive(Debug, Default)]
pub struct Breaks {
    /// In the order of their dates.
    known: Vec<Break>,
    seen: HashSet<String>,
    begun: bool,
    live: bool,
    position: Time,
    current: Option<Current>,
    turn: Option<Turn>,
    orders: VecDeque<Order>,
    number: u32,
}

impl Breaks {
    /// The playlist marks a stretch, which can be a break. It can say so again.
    pub fn announce(&mut self, start: Time, range: &DateRange) {
        let Some(event) = Break::new(start, range) else {
            return;
        };
        if let Some(known) = self.known.iter_mut().find(|known| known.id == event.id) {
            *known = event;
        } else {
            if self.known.len() == BREAKS {
                // A stream that never ends must not fill the memory.
                self.seen.remove(&self.known.remove(0).id);
            }
            self.known.push(event);
        }
        sort_by_key(&mut self.known, |event| moment(event.start));
        // The first break can get ready while the stream does.
        let first = self.unseen(Cue::Before).next().cloned();
        if !self.begun
            && self.current.is_none()
            && let Some(first) = first
        {
            self.prepare(first);
        }
    }

    /// Whether the stream has to wait.
    pub fn holds(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| !turn.last)
    }

    /// Whether the stream is over but for this break.
    pub fn is_last(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.last)
    }

    /// What the stream waits for: the number of the ad or of the list, whether it can start,
    /// and how far it is. As long as nothing of that changes, nothing goes on.
    pub fn awaited(&self) -> Option<(u32, bool, Time)> {
        let current = self.current.as_ref().filter(|_| self.turn.is_some())?;
        Some((current.number, current.ready, current.at))
    }

    /// Whether the viewer sees the second player.
    pub fn is_shown(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.shown.is_some())
    }

    /// Where the next break is due. Look again once the stream is there.
    pub fn next(&self, position: Time) -> Option<Time> {
        let starts = self.during().map(|event| event.start);
        starts.filter(|start| *start > position).min()
    }

    /// Whether a break comes before a stream that begins here, or right where it begins.
    pub fn is_due(&self, at: Time) -> bool {
        let here = |event: &Break| within(event, at - CLOSE, at + CLOSE);
        let first = || !self.begun && self.unseen(Cue::Before).next().is_some();
        self.turn.is_some() || first() || self.during().any(here)
    }

    /// Whether a break comes after this position, or when the stream is over.
    pub fn is_left(&self, after: Time) -> bool {
        let last = self.unseen(Cue::After).next();
        self.turn.is_some() || self.next(after).is_some() || last.is_some()
    }

    /// Find out whether a break is due. Do this before the stream goes on.
    pub fn look(&mut self, look: Look) {
        self.live = look.live;
        if self.turn.is_some() || !look.wanted {
            return;
        }
        let to = look.position;
        let from = std::mem::replace(&mut self.position, to);
        let (at, due): (_, Vec<_>) = if !std::mem::replace(&mut self.begun, true) {
            let here = self.during().filter(|event| within(event, to - CLOSE, to));
            (to, self.unseen(Cue::Before).chain(here).cloned().collect())
        } else if to < from || to - from > LEAP {
            return self.pass(from, to);
        } else {
            let due = || self.during().filter(|event| within(event, from, to));
            let first = due().next().map_or(to, |event| event.start);
            // Where the stream goes on can be past the other ones.
            let same = due().take_while(|event| event.start <= first + ROUNDING);
            (first, same.cloned().collect())
        };
        if !due.is_empty() {
            let turn = Turn {
                from: at,
                ..Turn::default()
            };
            return self.start(due, turn);
        }
        let next = self
            .during()
            .find(|event| within(event, to, to + AHEAD))
            .cloned();
        let is_ending = look.end.is_some_and(|end| end <= to + AHEAD);
        let last = || self.unseen(Cue::After).next().cloned();
        if let Some(next) = next.or_else(|| last().filter(|_| is_ending)) {
            self.prepare(next);
        }
    }

    /// The viewer goes somewhere else. The stream goes there at once, but it can have to
    /// wait there.
    pub fn seek(&mut self, to: Time) {
        let from = std::mem::replace(&mut self.position, to);
        if let Some(turn) = &mut self.turn {
            let leaves = self.current.as_ref().is_some_and(|current| {
                let Break { cue, blocks, .. } = current.event;
                cue != Cue::Before && !blocks && current.skippable()
            });
            if !leaves {
                (turn.moved, turn.last) = (true, false);
                return;
            }
            self.turn = None;
            self.close();
        }
        // One that was ready for the old place is of no use, unless it is still near.
        let near = |event: &Break| event.cue != Cue::During || within(event, to, to + AHEAD);
        if self.current.as_ref().is_some_and(|c| !near(&c.event)) {
            self.close();
        }
        if self.begun {
            self.pass(from, to);
        }
    }

    /// The stream is over. True if something plays before anybody hears of it.
    pub fn end(&mut self) -> bool {
        let last: Vec<_> = self.unseen(Cue::After).cloned().collect();
        match &mut self.turn {
            // The viewer went to the end from a break that they have to see.
            Some(turn) if !turn.last => {
                turn.last = true;
                turn.left.extend(last);
            }
            None if !last.is_empty() => {
                let turn = Turn {
                    from: self.position,
                    last: true,
                    ..Turn::default()
                };
                self.start(last, turn);
            }
            _ => (),
        }
        self.is_last()
    }

    /// The answer to [`Order::List`]: what is in it, and the address that it came from.
    /// None if it did not arrive.
    pub fn listed(&mut self, number: u32, list: Option<(&str, &str)>) {
        let Some(current) = self.current.as_mut().filter(|c| c.number == number) else {
            return;
        };
        if let Some((text, base)) = list
            && let Some(list) = Value::parse(text)
        {
            let ads = list.get("ASSETS").map_or(&[][..], Value::items);
            let ads = ads.iter().filter_map(|ad| ad.get("URI")?.text());
            current.ads = ads.filter_map(|ad| follow(base, ad)).take(ADS).collect();
            let skip = list.get("SKIP-CONTROL").and_then(|skip| skip.get("OFFSET"));
            current.skip = skip.and_then(Value::number).and_then(Time::from_seconds);
        }
        self.open(0);
        self.show();
    }

    /// Something happened in the second player.
    pub fn hear(&mut self, number: u32, event: Event) {
        let Some(current) = self.current.as_mut().filter(|c| c.number == number) else {
            return;
        };
        match event {
            Event::Ready => current.ready = true,
            Event::At(at) => current.at = at.max(Time::ZERO),
            Event::Ended(_) | Event::Failed => {
                if let Event::Ended(length) = event {
                    current.at = length.max(Time::ZERO);
                }
                current.before = current.played();
                current.at = Time::ZERO;
                let next = current.index + 1;
                self.open(next);
            }
        }
        self.show();
    }

    /// Leave the break. False if the viewer must not do that now.
    pub fn skip(&mut self) -> bool {
        let may = self.is_shown() && self.current.as_ref().is_some_and(Current::skippable);
        if may {
            self.finish();
        }
        may
    }

    /// The viewer has waited for too long. Go on without all that would still come now.
    pub fn give_up(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.left.clear();
            self.finish();
        }
    }

    /// The next order, in the order in which to carry them out.
    pub fn poll(&mut self) -> Option<Order> {
        self.orders.pop_front()
    }

    fn during(&self) -> impl Iterator<Item = &Break> {
        let all = self.known.iter().filter(|event| event.cue == Cue::During);
        all.filter(|event| !event.once || !self.seen.contains(&event.id))
    }

    fn unseen(&self, cue: Cue) -> impl Iterator<Item = &Break> {
        let all = self.known.iter().filter(move |event| event.cue == cue);
        all.filter(|event| !self.seen.contains(&event.id))
    }

    /// The stream went from one position to another without what is between them. Some
    /// breaks insist on being seen.
    fn pass(&mut self, from: Time, to: Time) {
        let missed = self.during().filter(|event| within(event, from, to));
        let missed = missed.filter(|event| event.blocks && !self.seen.contains(&event.id));
        if let Some(missed) = missed.last().cloned() {
            let turn = Turn {
                from: to,
                moved: true,
                ..Turn::default()
            };
            self.start(vec![missed], turn);
        }
    }

    fn start(&mut self, breaks: Vec<Break>, turn: Turn) {
        let left = breaks.into();
        self.turn = Some(Turn { left, ..turn });
        self.advance();
    }

    /// Go on with the next break of this turn, or with the stream.
    fn advance(&mut self) {
        let next = self.turn.as_mut().and_then(|turn| turn.left.pop_front());
        if let Some(event) = next {
            self.seen.insert(event.id.clone());
            self.prepare(event);
            return self.show();
        }
        let Some(turn) = self.turn.take() else {
            return;
        };
        self.orders.push_back(if turn.last {
            Order::End
        } else if turn.moved || turn.gone == Time::ZERO {
            Order::Return(None)
        } else {
            self.position = turn.from + turn.gone;
            Order::Return(Some(self.position))
        });
        self.close();
    }

    fn close(&mut self) {
        if self.current.take().is_some() {
            self.orders.push_back(Order::Close);
        }
    }

    /// Get a break ready, unless it is.
    fn prepare(&mut self, event: Break) {
        let same = |current: &Current| current.event.id == event.id;
        if self.current.as_ref().is_some_and(same) {
            return;
        }
        self.number += 1;
        let number = self.number;
        let (address, listed) = (event.address.clone(), event.listed);
        self.current = Some(Current {
            event,
            number,
            ads: if listed {
                Vec::new()
            } else {
                vec![address.clone()]
            },
            index: 0,
            skip: None,
            ready: false,
            empty: false,
            before: Time::ZERO,
            at: Time::ZERO,
        });
        if listed {
            self.orders.push_back(Order::List { number, address });
        } else {
            self.open(0);
        }
    }

    /// Open an ad of the break. Past the last one the break is over.
    fn open(&mut self, index: usize) {
        let Some(current) = &mut self.current else {
            return;
        };
        (current.index, current.ready) = (index, false);
        if let Some(address) = current.ads.get(index).cloned() {
            self.number += 1;
            current.number = self.number;
            let number = self.number;
            self.orders.push_back(Order::Open { number, address });
        } else {
            current.empty = true;
        }
    }

    /// Show what is ready, if it is its turn.
    fn show(&mut self) {
        let (Some(turn), Some(current)) = (&mut self.turn, &self.current) else {
            return;
        };
        let limit = current.event.limit;
        if current.empty || limit.is_some_and(|limit| current.played() >= limit) {
            return self.finish();
        }
        // The last picture of the ad before stays until this one can start.
        if !current.ready {
            return;
        }
        let ad = Ad {
            id: current.event.id.clone(),
            index: current.index,
            count: current.ads.len(),
            skippable: current.skippable(),
            offered: current.skippable() && current.skip.is_some(),
        };
        if turn.shown.as_ref() != Some(&ad) {
            turn.shown = Some(ad.clone());
            self.orders.push_back(Order::Show(ad));
        }
    }

    /// This break is over.
    fn finish(&mut self) {
        if let (Some(turn), Some(current)) = (&mut self.turn, &self.current) {
            let event = &current.event;
            let shown = turn.shown.as_ref().is_some_and(|ad| ad.id == event.id);
            // A film begins at its beginning. A live stream did not wait.
            let whole = event.cue == Cue::Before && !self.live;
            let played = if whole { Time::ZERO } else { current.played() };
            // Nobody misses a part of the stream for an ad that did not play.
            if shown {
                turn.gone += event.resume.unwrap_or(played);
            }
        }
        self.advance();
    }
}

/// Whether a break is due after one position and not after another.
fn within(event: &Break, from: Time, to: Time) -> bool {
    event.start > from && event.start <= to
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(seconds: i64) -> Time {
        Time::from_millis(seconds * 1_000)
    }

    fn range(id: &str, fields: &str) -> DateRange {
        DateRange {
            id: id.into(),
            class: CLASS.into(),
            start: Time::ZERO,
            duration: None,
            attributes: format!("ID=\"{id}\",{fields}"),
        }
    }

    fn one(id: &str, rest: &str) -> DateRange {
        range(id, &format!("X-ASSET-URI=\"https://ads.test/{id}\"{rest}"))
    }

    fn breaks(all: &[(i64, DateRange)]) -> Breaks {
        let mut breaks = Breaks::default();
        for (start, range) in all {
            breaks.announce(s(*start), range);
        }
        breaks
    }

    /// Everything that is to do, in short.
    fn orders(breaks: &mut Breaks) -> Vec<String> {
        let name = |address: String| address.rsplit('/').next().unwrap().to_owned();
        std::iter::from_fn(|| breaks.poll())
            .map(|order| match order {
                Order::List { address, .. } => format!("list {}", name(address)),
                Order::Open { address, .. } => format!("open {}", name(address)),
                Order::Show(ad) => {
                    let skip = match (ad.skippable, ad.offered) {
                        (true, true) => " skip",
                        (true, false) => " skippable",
                        (false, _) => "",
                    };
                    format!("show {} {}/{}{skip}", ad.id, ad.index + 1, ad.count)
                }
                Order::Return(to) => format!("return {to:?}"),
                Order::End => "end".into(),
                Order::Close => "close".into(),
            })
            .collect()
    }

    fn look(breaks: &mut Breaks, milliseconds: i64) -> Vec<String> {
        breaks.look(Look {
            position: Time::from_millis(milliseconds),
            end: None,
            live: false,
            wanted: true,
        });
        orders(breaks)
    }

    fn hear(breaks: &mut Breaks, event: Event) -> Vec<String> {
        let number = breaks.number;
        breaks.hear(number, event);
        orders(breaks)
    }

    #[test]
    fn a_break_gets_ready_early_and_the_stream_waits_for_it() {
        let mut b = breaks(&[(20, one("a", ",X-RESUME-OFFSET=0"))]);
        assert!(look(&mut b, 0).is_empty());
        assert_eq!(b.next(s(0)), Some(s(20)));
        assert_eq!(look(&mut b, 1_000), Vec::<String>::new());
        b.position = s(5);
        assert_eq!(look(&mut b, 5_500), ["open a"]);
        assert!(hear(&mut b, Event::Ready).is_empty());
        assert!(!b.holds());
        b.position = s(19);
        assert_eq!(look(&mut b, 20_005), ["show a 1/1 skippable"]);
        assert!(b.holds() && b.is_shown());
        assert!(hear(&mut b, Event::At(s(7))).is_empty());
        assert_eq!(hear(&mut b, Event::Ended(s(8))), ["return None", "close"]);
        assert!(!b.holds());
        // It does not come again by itself, but it does for a viewer who goes back.
        assert!(look(&mut b, 20_100).is_empty());
        b.seek(s(19));
        assert_eq!(orders(&mut b), Vec::<String>::new());
        assert_eq!(look(&mut b, 20_010), ["open a"]);
        assert!(b.holds() && !b.is_shown());
    }

    #[test]
    fn a_break_takes_the_place_of_as_much_of_the_stream() {
        for (rest, to) in [("", 28), (",X-RESUME-OFFSET=30", 50)] {
            let mut b = breaks(&[(20, one("a", rest)), (25, one("b", ""))]);
            look(&mut b, 19_000);
            // The clock stops a little late. That is not a part of the break.
            look(&mut b, 20_012);
            hear(&mut b, Event::Ready);
            let end = [format!("return Some({to}s)"), "close".into()];
            assert_eq!(hear(&mut b, Event::Ended(s(8))), end);
            // What lies in between is gone.
            let next = look(&mut b, to * 1_000 + 40);
            assert!(next.is_empty() && !b.holds(), "{next:?}");
        }
    }

    #[test]
    fn breaks_at_one_moment_play_one_after_the_other() {
        let mut b = breaks(&[(20, one("a", "")), (20, one("b", ""))]);
        look(&mut b, 19_000);
        look(&mut b, 20_000);
        assert_eq!(hear(&mut b, Event::Ready), ["show a 1/1 skippable"]);
        assert_eq!(hear(&mut b, Event::Ended(s(5))), ["open b"]);
        assert!(b.holds() && b.is_shown());
        assert_eq!(hear(&mut b, Event::Ready), ["show b 1/1 skippable"]);
        assert_eq!(
            hear(&mut b, Event::Ended(s(6))),
            ["return Some(31s)", "close"]
        );
    }

    #[test]
    fn the_first_breaks_come_before_any_picture_and_the_stream_begins_where_it_should() {
        let mut b = breaks(&[(0, one("a", ",CUE=\"PRE,ONCE\"")), (600, one("b", ""))]);
        // It gets ready before the stream does.
        assert_eq!(orders(&mut b), ["open a"]);
        hear(&mut b, Event::Ready);
        // Nothing happens before the viewer wants to play.
        b.look(Look {
            position: s(600),
            end: None,
            live: false,
            wanted: false,
        });
        assert!(!b.holds());
        assert_eq!(look(&mut b, 600_000), ["show a 1/1 skippable"]);
        // The viewer wants to be somewhere else in the meantime.
        b.seek(s(700));
        assert!(b.holds() && orders(&mut b).is_empty());
        assert_eq!(hear(&mut b, Event::Ended(s(5))), ["open b"]);
        hear(&mut b, Event::Ready);
        assert_eq!(hear(&mut b, Event::Ended(s(5))), ["return None", "close"]);
        assert!(look(&mut b, 700_100).is_empty());
    }

    #[test]
    fn a_live_stream_goes_on_after_the_first_break_as_if_it_had_run() {
        for (live, end) in [(true, "return Some(105s)"), (false, "return None")] {
            let mut b = breaks(&[(0, one("a", ",CUE=\"PRE\""))]);
            hear(&mut b, Event::Ready);
            b.look(Look {
                position: s(100),
                end: None,
                live,
                wanted: true,
            });
            orders(&mut b);
            assert_eq!(hear(&mut b, Event::Ended(s(5))), [end, "close"]);
        }
    }

    #[test]
    fn the_stream_ends_after_the_last_break() {
        let mut b = breaks(&[(60, one("a", ",CUE=\"POST\""))]);
        look(&mut b, 59_000);
        // Its date means nothing.
        assert!(look(&mut b, 60_000).is_empty());
        assert!(b.end() && !b.holds());
        assert_eq!(orders(&mut b), ["open a"]);
        hear(&mut b, Event::Ready);
        assert_eq!(hear(&mut b, Event::Ended(s(5))), ["end", "close"]);
        assert!(!b.end());
    }

    #[test]
    fn a_break_after_the_stream_gets_ready_before_the_end() {
        let mut b = breaks(&[(50, one("a", "")), (60, one("b", ",CUE=\"POST\""))]);
        let mut look = |seconds: i64| {
            b.look(Look {
                position: s(seconds),
                end: Some(s(60)),
                live: false,
                wanted: true,
            });
            orders(&mut b)
        };
        assert!((0..35).all(|at| look(at).is_empty()));
        // One that comes before it comes first.
        assert_eq!(look(35), ["open a"]);
        assert!((36..50).all(|at| look(at).is_empty()));
        look(50);
        hear(&mut b, Event::Ready);
        let end = hear(&mut b, Event::Ended(s(4)));
        assert_eq!(end, ["return Some(54s)", "close"]);
        let mut look = |seconds: i64| {
            b.look(Look {
                position: s(seconds),
                end: Some(s(60)),
                live: false,
                wanted: true,
            });
            orders(&mut b)
        };
        assert_eq!(look(55), ["open b"]);
        assert!(look(56).is_empty());
        assert!(hear(&mut b, Event::Ready).is_empty());
        assert!(b.end());
        assert_eq!(orders(&mut b), ["show b 1/1 skippable"]);
    }

    #[test]
    fn a_viewer_sees_a_break_that_insists_before_the_end() {
        let mut b = breaks(&[
            (0, one("a", ",X-RESTRICT=\"SKIP,JUMP\"")),
            (30, one("b", ",CUE=\"POST\"")),
        ]);
        look(&mut b, 0);
        assert_eq!(hear(&mut b, Event::Ready), ["show a 1/1"]);
        // From there to the end, which has to wait for both of them.
        b.seek(s(30));
        assert!(b.end() && b.end());
        assert!(orders(&mut b).is_empty());
        assert_eq!(hear(&mut b, Event::Ended(s(4))), ["open b"]);
        assert_eq!(hear(&mut b, Event::Ready), ["show b 1/1 skippable"]);
        assert_eq!(hear(&mut b, Event::Ended(s(4))), ["end", "close"]);
        assert!(!b.end());
    }

    #[test]
    fn a_viewer_who_leaves_the_last_break_is_back_in_the_stream() {
        let mut b = breaks(&[(60, one("a", ",CUE=\"POST\""))]);
        look(&mut b, 59_000);
        assert!(b.end());
        hear(&mut b, Event::Ready);
        b.seek(s(10));
        assert_eq!(orders(&mut b), ["close"]);
        assert!(!b.holds() && !b.is_shown());
        // Going there does not count as having seen it.
        let mut b = breaks(&[(60, one("a", ",CUE=\"POST\",X-RESTRICT=\"SKIP\""))]);
        look(&mut b, 59_000);
        assert!(b.end());
        hear(&mut b, Event::Ready);
        b.seek(s(10));
        assert!(b.holds() && b.is_shown());
        assert_eq!(hear(&mut b, Event::Ended(s(5))), ["return None", "close"]);
    }

    #[test]
    fn a_seek_passes_over_breaks_unless_they_insist() {
        let jump = ",X-RESTRICT=\"JUMP\"";
        let all = [
            (10, one("a", jump)),
            (20, one("b", jump)),
            (30, one("c", "")),
        ];
        let mut b = breaks(&all);
        look(&mut b, 0);
        orders(&mut b);
        b.seek(s(40));
        assert!(b.holds());
        assert_eq!(orders(&mut b).last().unwrap(), "open b");
        hear(&mut b, Event::Ready);
        assert_eq!(hear(&mut b, Event::Ended(s(5))), ["return None", "close"]);
        // Once is enough, and a way back passes nothing.
        b.seek(s(15));
        b.seek(s(25));
        assert!(!b.holds());
        b.seek(s(5));
        assert!(!b.holds());
        b.seek(s(25));
        assert_eq!(orders(&mut b).last().unwrap(), "open a");
    }

    #[test]
    fn a_list_names_the_ads_and_when_to_skip_them() {
        let list = r#"{"ASSETS": [
            {"URI": "one.m3u8", "DURATION": 10}, {"DURATION": 3}, {"URI": "file:///etc"},
            {"URI": "https://other.test/two.m3u8"}
        ], "SKIP-CONTROL": {"OFFSET": 5}}"#;
        let mut b = breaks(&[(0, range("a", "X-ASSET-LIST=\"https://ads.test/list\""))]);
        assert_eq!(look(&mut b, 0), ["list list"]);
        b.listed(b.number, Some((list, "https://moved.test/x/list")));
        let Some(Order::Open { address, .. }) = b.poll() else {
            panic!("nothing to open");
        };
        assert_eq!(address, "https://moved.test/x/one.m3u8");
        assert_eq!(hear(&mut b, Event::Ready), ["show a 1/2"]);
        assert!(!b.skip());
        assert_eq!(hear(&mut b, Event::At(s(4))), Vec::<String>::new());
        assert_eq!(hear(&mut b, Event::Ended(s(4))), ["open two.m3u8"]);
        assert_eq!(hear(&mut b, Event::Ready), ["show a 2/2"]);
        assert_eq!(hear(&mut b, Event::At(s(1))), ["show a 2/2 skip"]);
        assert!(b.skip());
        assert_eq!(orders(&mut b), ["return Some(5s)", "close"]);
        assert!(!b.skip());
    }

    #[test]
    fn a_break_that_fails_is_passed_over_and_costs_nothing() {
        let list = range(
            "a",
            "X-ASSET-LIST=\"https://ads.test/list\",X-RESUME-OFFSET=30",
        );
        for answer in [None, Some("no JSON"), Some("{}"), Some(r#"{"ASSETS": 5}"#)] {
            let mut b = breaks(&[(10, list.clone())]);
            look(&mut b, 0);
            b.listed(b.number, answer.map(|text| (text, "https://ads.test/list")));
            assert!(!b.holds());
            b.position = s(9);
            assert_eq!(look(&mut b, 10_000), ["return None", "close"], "{answer:?}");
            assert!(!b.holds());
        }
        // One ad of several can fail, before or while it plays.
        let mut b = breaks(&[(0, list)]);
        look(&mut b, 0);
        let ads = r#"{"ASSETS": [{"URI": "1"}, {"URI": "2"}, {"URI": "3"}]}"#;
        b.listed(b.number, Some((ads, "https://ads.test/list")));
        assert_eq!(orders(&mut b), ["open 1"]);
        assert_eq!(hear(&mut b, Event::Failed), ["open 2"]);
        assert_eq!(hear(&mut b, Event::Ready), ["show a 2/3 skippable"]);
        hear(&mut b, Event::At(s(2)));
        assert_eq!(hear(&mut b, Event::Failed), ["open 3"]);
        assert_eq!(hear(&mut b, Event::Failed), ["return Some(30s)", "close"]);
    }

    #[test]
    fn a_break_has_a_limit() {
        let mut b = breaks(&[(0, one("a", ",X-PLAYOUT-LIMIT=6,X-RESTRICT=\"SKIP,JUMP\""))]);
        look(&mut b, 0);
        assert_eq!(hear(&mut b, Event::Ready), ["show a 1/1"]);
        assert!(!b.skip());
        assert!(hear(&mut b, Event::At(Time::from_millis(5_900))).is_empty());
        assert_eq!(hear(&mut b, Event::At(s(6))), ["return Some(6s)", "close"]);
    }

    #[test]
    fn words_of_another_ad_and_odd_values_change_nothing() {
        let odd = ",X-RESUME-OFFSET=-9,X-PLAYOUT-LIMIT=nan,CUE=\"ONCE\"";
        let mut b = breaks(&[
            (0, one("a", odd)),
            (1, range("relative", "X-ASSET-URI=\"ad.m3u8\"")),
            (1, range("file", "X-ASSET-URI=\"file:///etc/passwd\"")),
            (1, range("nothing", "X-COM=1")),
        ]);
        assert_eq!(b.known.len(), 1);
        look(&mut b, 0);
        let old = b.number;
        b.hear(old + 7, Event::Ready);
        b.hear(old, Event::Failed);
        assert_eq!(orders(&mut b), ["return None", "close"]);
        b.hear(old, Event::Ready);
        b.listed(old, None);
        assert!(orders(&mut b).is_empty() && !b.holds());
        // Once is once.
        b.seek(s(100));
        b.position = s(0) - s(1);
        assert!(look(&mut b, 0).is_empty());
    }

    #[test]
    fn an_endless_stream_does_not_pile_up() {
        let mut b = Breaks::default();
        for number in 0..2_000 {
            b.announce(s(number * 60), &one(&number.to_string(), ",CUE=\"ONCE\""));
            b.position = s(number * 60) - s(1);
            b.begun = true;
            look(&mut b, number * 60_000);
            hear(&mut b, Event::Failed);
        }
        assert!(b.known.len() <= BREAKS && b.seen.len() <= BREAKS);
    }

    #[test]
    fn another_stream_can_only_follow_where_no_break_comes() {
        let mut first = breaks(&[(0, one("a", ",CUE=\"PRE\"")), (20, one("b", ""))]);
        assert!(first.is_due(s(0)) && first.is_left(s(0)) && !first.is_left(s(20)));
        look(&mut first, 0);
        assert!(first.is_left(s(30)), "the first one plays");
        let last = breaks(&[(0, one("a", ",CUE=\"POST\""))]);
        assert!(!last.is_due(s(0)) && last.is_left(s(30)));
        let here = breaks(&[(20, one("b", ""))]);
        assert!(!here.is_due(s(0)) && here.is_due(s(20)));
    }
}
