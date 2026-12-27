//! The breaks of a stream, such as ads. The core knows the rules, and the page has both players.

use js_sys::{Object, Reflect};
use wasm_bindgen::prelude::*;
use xvp_core::{
    adaptive::hls::DateRange,
    breaks::{Breaks, CLASS, Event, Look, Order},
    time::Time,
};

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** What a page does for the breaks of a stream. */
export type BreakOrder =
  /** Download a list of ads. */
  | { kind: 'list'; number: number; address: string }
  /** Open an ad in the second player, in place of what is there. Do not play it yet. */
  | { kind: 'open'; number: number; address: string }
  /** Show the second player. This comes again for each ad, and when something in it changes. */
  | { kind: 'show'; id: string; index: number; count: number; skippable: boolean; offered: boolean }
  /** Let the stream go on, from another place if there is one. */
  | { kind: 'return'; to?: number }
  /** The breaks after the stream are over, and so is the stream. */
  | { kind: 'end' }
  /** Nobody needs the second player any more. */
  | { kind: 'close' }
"#;

fn object<const N: usize>(fields: [(&str, JsValue); N]) -> Object {
    let object = Object::new();
    for (name, value) in fields {
        // Setting a field of a plain object cannot fail.
        let _ = Reflect::set(&object, &name.into(), &value);
    }
    object
}

/// Stop the stream this long before a break, or its first picture afterwards could already be on
/// the screen. In seconds.
const EARLY: f64 = 0.015;
/// The stream is where it belongs if it is this close.
const CLOSE: Time = Time::from_millis(250);
/// A break is not worth waiting longer for its list, or for an ad that starts or goes on. In
/// milliseconds.
const PATIENCE: f64 = 8000.;

/// What happens in the second player.
#[wasm_bindgen]
#[derive(Clone, Copy)]
pub enum Second {
    /// The ad can start.
    Ready,
    /// It plays, and this is how far it is.
    At,
    /// It is over.
    Ended,
    /// It cannot be played.
    Failed,
}

/// All times are in seconds, except those of a clock of the page.
#[wasm_bindgen]
#[derive(Default)]
pub struct StreamBreaks {
    breaks: Breaks,
    /// Where the stream was last, or has to go on.
    place: Time,
    /// What the viewer waits for, and until when at most.
    awaited: Option<(u32, bool, Time)>,
    limit: Option<f64>,
}

fn time(seconds: f64) -> Time {
    Time::from_seconds(seconds).unwrap_or_default()
}

#[wasm_bindgen]
impl StreamBreaks {
    /// A stream without any break so far.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// The playlist marks a stretch, which can be a break. It can say so again.
    pub fn announce(&mut self, start: f64, attributes: &[u8]) {
        let mut range = DateRange {
            id: String::new(),
            class: CLASS.into(),
            attributes: String::from_utf8_lossy(attributes).into_owned(),
            start: Time::ZERO,
            duration: None,
        };
        let id = range.fields().find(|(name, _)| *name == "ID");
        if let Some(id) = id.map(|(_, id)| id.to_owned()) {
            range.id = id;
            self.breaks.announce(time(start), &range);
        }
    }

    /// Find out whether a break is due while the stream plays. The result says how long that
    /// takes until the next one, unless that is unknown.
    pub fn look(&mut self, position: f64, end: Option<f64>, live: bool, rate: f64) -> Option<f64> {
        let mut position = time(position) + time(EARLY * rate);
        // After a seek a picture can be there that begins a little before the wanted place. A
        // break in between would come again.
        if position < self.place && self.place - position < CLOSE {
            position = self.place;
        }
        self.place = position;
        self.breaks.look(Look {
            position,
            end: end.and_then(Time::from_seconds),
            live,
            wanted: true,
        });
        let next = self.breaks.next(position)?;
        Some((next - position).as_seconds() / rate)
    }

    /// The viewer goes somewhere else.
    pub fn seek(&mut self, to: f64) {
        self.place = time(to);
        self.breaks.seek(self.place);
    }

    /// The stream is over. True if something plays before anybody hears of it.
    pub fn end(&mut self) -> bool {
        self.breaks.end()
    }

    /// Whether the stream has to wait.
    pub fn holds(&self) -> bool {
        self.breaks.holds()
    }

    /// Whether the stream is over but for this break.
    pub fn is_last(&self) -> bool {
        self.breaks.is_last()
    }

    /// Leave the break. False if the viewer must not do that now.
    pub fn skip(&mut self) -> bool {
        self.breaks.skip()
    }

    /// The list of ads and the address that it came from, or nothing if it did not arrive.
    pub fn listed(&mut self, number: u32, list: Option<String>, base: &str) {
        self.breaks.listed(number, list.as_deref().zip(Some(base)));
    }

    /// Something happened in the second player, after so many seconds of the ad.
    pub fn hear(&mut self, number: u32, event: Second, at: f64) {
        let event = match event {
            Second::Ready => Event::Ready,
            Second::At => Event::At(time(at)),
            Second::Ended => Event::Ended(time(at)),
            Second::Failed => Event::Failed,
        };
        self.breaks.hear(number, event);
    }

    /// Go on without the break if none of its ads starts or gets further. Returns when to come
    /// back. Time counts only while the viewer wants to play. An ad that fails gives the next
    /// one no more of it, or a long list from a server that is down would hold the stream for
    /// minutes.
    pub fn watch(&mut self, now: f64, wanted: bool) -> Option<f64> {
        let awaited = self.breaks.awaited().filter(|_| wanted);
        let moves = awaited.is_some_and(|(_, is_ready, _)| is_ready);
        let is_new = self.awaited != awaited;
        self.awaited = awaited;
        let limit = self.limit.filter(|_| !(is_new && moves));
        let limit = limit.unwrap_or(now + PATIENCE);
        self.limit = awaited.map(|_| limit);
        if awaited.is_some() && limit <= now {
            self.limit = None;
            self.breaks.give_up();
        }
        self.limit
    }

    /// What to do next.
    #[wasm_bindgen(unchecked_return_type = "BreakOrder | undefined")]
    pub fn poll(&mut self) -> Option<Object> {
        let named = |kind: &str, number: u32, address: String| {
            object([
                ("kind", kind.into()),
                ("number", number.into()),
                ("address", address.into()),
            ])
        };
        Some(match self.breaks.poll()? {
            Order::List { number, address } => named("list", number, address),
            Order::Open { number, address } => named("open", number, address),
            Order::Show(ad) => object([
                ("kind", "show".into()),
                ("id", ad.id.into()),
                ("index", ad.index.into()),
                ("count", ad.count.into()),
                ("skippable", ad.skippable.into()),
                ("offered", ad.offered.into()),
            ]),
            Order::Return(to) => {
                self.place = to.unwrap_or(self.place);
                let to = to.map(Time::as_seconds);
                object([("kind", "return".into()), ("to", to.into())])
            }
            Order::End => object([("kind", "end".into())]),
            Order::Close => object([("kind", "close".into())]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn announced(attributes: &str) -> StreamBreaks {
        let mut breaks = StreamBreaks::new();
        breaks.announce(5., attributes.as_bytes());
        breaks
    }

    fn opened(breaks: &mut StreamBreaks) -> u32 {
        match breaks.breaks.poll() {
            Some(Order::Open { number, .. }) => number,
            order => panic!("{order:?} opens nothing"),
        }
    }

    const AD: &str = r#"ID="one",X-ASSET-URI="https://a.test/1.mp4""#;

    #[test]
    fn the_stream_stops_before_the_break_at_any_speed() {
        let mut breaks = announced(AD);
        assert_eq!(breaks.look(1., Some(60.), false, 2.), Some(1.985));
        assert_eq!(breaks.look(4.96, Some(60.), false, 2.), Some(0.005));
        assert!(!breaks.holds());
        assert_eq!(breaks.look(4.97, Some(60.), false, 2.), None);
        assert!(breaks.holds());
    }

    #[test]
    fn a_picture_before_the_break_does_not_bring_it_again() {
        let mut breaks = announced(&format!("{AD},X-RESUME-OFFSET=0.1"));
        breaks.look(4.98, None, false, 1.);
        breaks.look(5., None, false, 1.);
        assert!(breaks.holds());
        let number = opened(&mut breaks);
        breaks.hear(number, Second::Ready, 0.);
        breaks.hear(number, Second::Ended, 5.);
        while let Some(order) = breaks.breaks.poll() {
            if let Order::Return(Some(to)) = order {
                breaks.place = to;
            }
        }
        for position in [4.98, 5.02, 5.2] {
            breaks.look(position, None, false, 1.);
            assert!(!breaks.holds());
        }
    }

    #[test]
    fn nobody_waits_longer_than_a_moment_for_an_ad() {
        let mut breaks = announced(AD);
        breaks.look(4.9, None, false, 1.);
        assert_eq!(breaks.watch(0., true), None);
        breaks.look(5., None, false, 1.);
        assert_eq!(breaks.watch(100., true), Some(8100.));
        assert_eq!(breaks.watch(3000., true), Some(8100.));
        // A pause does not count.
        assert_eq!(breaks.watch(4000., false), None);
        assert_eq!(breaks.watch(5000., true), Some(13_000.));
        // Whatever plays gets its time again.
        let number = opened(&mut breaks);
        breaks.hear(number, Second::Ready, 0.);
        assert_eq!(breaks.watch(6000., true), Some(14_000.));
        breaks.hear(number, Second::At, 1.);
        assert_eq!(breaks.watch(13_000., true), Some(21_000.));
        assert_eq!(breaks.watch(21_000., true), None);
        assert!(!breaks.holds());
    }

    #[test]
    fn a_stretch_without_a_name_is_no_break() {
        let mut breaks = announced(r#"X-ASSET-URI="https://a.test/1.mp4""#);
        assert_eq!(breaks.look(1., None, false, 1.), None);
    }
}
