//! The time by the clock of a live service. A wrong one on this device would ask
//! for segments that do not exist yet, or no longer.

use super::{Attempt, Command, Outbox, Purpose, RequestId};
use crate::{
    adaptive::{Resource, hls},
    address,
    time::Time,
};
use std::time::Duration;

/// Do not wait longer than this for the time.
const LIMIT: Duration = Duration::from_secs(3);

/// The time since 1970, once it is known.
#[derive(Clone, Copy, Default)]
pub(super) struct Date {
    /// The time when the clock of the engine was at zero.
    zero: Option<Time>,
    /// How much later than by this time the service has its segments. Its clock or that
    /// of the device can be wrong, or it needs a moment to publish them.
    pub late: Time,
}

impl Date {
    pub fn new(date: Time, now: Duration) -> Self {
        let zero = Some(date - Time::from(now));
        let late = Time::ZERO;
        Self { zero, late }
    }

    pub fn at(self, now: Duration) -> Option<Time> {
        Some(self.zero? + Time::from(now) - self.late)
    }
}

/// A segment that was there at once tells that the next one can be there a little sooner,
/// by this share of what they are late.
const SOONER: i64 = 128;

/// What the segments of one track tell about a clock that alone says which of them exist.
#[derive(Default)]
pub(super) struct Punctuality {
    /// When the newest segment should have been there, if it was missing.
    expected: Option<Time>,
    /// Whether the last segments came when they should.
    pub sure: bool,
    /// Whether the last one was missing although it was asked for at the right moment.
    corrected: bool,
    /// Whether it does not help to ask later.
    futile: bool,
}

impl Punctuality {
    /// The newest segment is not there. The track takes them to be this `late`.
    pub fn missed(&mut self, asked: Duration, late: Time) {
        self.expected.get_or_insert(Time::from(asked) - late);
    }

    /// Nobody asks for that segment again.
    pub fn give_up(&mut self) {
        (self.expected, self.sure) = (None, false);
    }

    /// A segment came. Tells how late they are from now on, if it says anything about that.
    /// It does if it was asked for as soon as it was listed, which is what `prompt` means.
    pub fn came(&mut self, asked: Duration, prompt: bool, late: Time) -> Option<Time> {
        let expected = self.expected.take();
        let corrected = prompt && expected.is_some();
        let again = std::mem::replace(&mut self.corrected, corrected);
        if self.futile || (expected.is_none() && !prompt) {
            return None;
        }
        self.sure = true;
        // Some servers never have a segment the first time that somebody wants it.
        self.futile = corrected && again;
        Some(match expected {
            _ if self.futile => Time::ZERO,
            Some(expected) => late.max(Time::from(asked) - expected),
            None => late - Time::from_units(late.units() / SOONER),
        })
    }
}

/// A manifest whose service is being asked for the time.
pub(super) struct Survey {
    pub text: String,
    pub base: String,
    /// How the manifest was read.
    pub reading: Attempt,
    /// The clocks to try, the last one first.
    clocks: Vec<(Source, String)>,
    attempt: Attempt,
    asked: Duration,
}

enum Source {
    /// The manifest says it.
    Stated,
    /// In the body of an answer.
    Body,
    /// In the `Date` header of an answer.
    Header,
}

impl Survey {
    pub fn new(
        text: &str,
        base: &str,
        clocks: &[(&str, String)],
        reading: Attempt,
        now: Duration,
    ) -> Self {
        let clocks = clocks.iter().rev().filter_map(|(kind, value)| {
            let source = match *kind {
                "direct" => return Some((Source::Stated, value.clone())),
                "http-head" => Source::Header,
                _ => Source::Body,
            };
            let first = value.split_whitespace().next()?;
            Some((source, address::follow(base, first)?))
        });
        Self {
            text: text.to_owned(),
            base: base.to_owned(),
            reading,
            clocks: clocks.collect(),
            attempt: Attempt::new(now),
            asked: now,
        }
    }

    /// When to ask, or when to stop waiting for the answer.
    pub fn due(&self) -> Option<Duration> {
        self.attempt.due().or(Some(self.asked + LIMIT))
    }

    /// Whether there is nothing left to ask.
    pub fn is_complete(&mut self, date: &mut Date, now: Duration) -> bool {
        while let Some((Source::Stated, value)) = self.clocks.last() {
            if let Some(stated) = hls::date(value) {
                *date = Date::new(stated, now);
                self.clocks.clear();
            } else {
                self.clocks.pop();
            }
        }
        self.clocks.is_empty()
    }

    pub fn request(&mut self, out: &mut Outbox, now: Duration) {
        if let Some(id) = self.attempt.flight
            && now >= self.asked + LIMIT
        {
            out.push(Command::Cancel(id));
            self.skip(now);
        }
        if self.attempt.due().is_some_and(|at| at <= now)
            && let Some((source, path)) = self.clocks.last()
        {
            let from = Resource {
                path: path.clone(),
                range: None,
            };
            let header = matches!(source, Source::Header);
            self.asked = now;
            out.fetch(&mut self.attempt, from, Purpose::Clock { header }, None);
        }
    }

    /// Take in the time. False if this was another request.
    pub fn answered(&mut self, id: RequestId, text: &str, date: &mut Date, now: Duration) -> bool {
        if self.attempt.flight != Some(id) {
            return false;
        }
        match hls::date(text).or_else(|| header_date(text)) {
            Some(answer) => {
                // It was written about halfway through the round trip.
                *date = Date::new(answer, self.asked + (now - self.asked) / 2);
                self.clocks.clear();
            }
            None => self.skip(now),
        }
        true
    }

    /// Go on to the next clock. False if this was another request.
    pub fn failed(&mut self, id: RequestId, now: Duration) -> bool {
        let mine = self.attempt.flight == Some(id);
        if mine {
            self.skip(now);
        }
        mine
    }

    fn skip(&mut self, now: Duration) {
        self.clocks.pop();
        self.attempt = Attempt::new(now);
    }
}

/// A date as in HTTP headers, such as `Sun, 06 Nov 1994 08:49:37 GMT`.
fn header_date(text: &str) -> Option<Time> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let mut words = text.split_whitespace().skip(1);
    let (day, month, year) = (words.next()?, words.next()?, words.next()?);
    let month = MONTHS
        .find(month)
        .filter(|at| month.len() == 3 && at % 3 == 0)?
        / 3
        + 1;
    hls::date(&format!("{year}-{month}-{day}T{}Z", words.next()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_is_never_a_file_of_the_device() {
        let clocks = ["file:///etc/hosts", "app://clock", "//time.test/now"];
        let clocks = clocks.map(|address| ("http-iso", address.to_owned()));
        let survey = Survey::new(
            "",
            "https://media.test/live",
            &clocks,
            Attempt::new(Duration::ZERO),
            Duration::ZERO,
        );
        let addresses: Vec<_> = survey.clocks.iter().map(|(_, address)| address).collect();
        assert_eq!(addresses, ["https://time.test/now"]);
    }

    #[test]
    fn what_a_service_is_late_by_is_learned_from_what_was_missing() {
        let ms = Duration::from_millis;
        let time = Time::from_millis;
        let mut track = Punctuality::default();
        // It was listed already when the track came to it.
        track.missed(ms(1_000), Time::ZERO);
        track.missed(ms(1_500), Time::ZERO);
        assert_eq!(track.came(ms(2_000), false, Time::ZERO), Some(time(1_000)));
        // The next one tells exactly.
        track.missed(ms(4_000), time(1_000));
        assert_eq!(track.came(ms(4_500), true, time(1_000)), Some(time(1_500)));
        // Once it is known, segments come at once, and maybe a little sooner.
        let sooner = track.came(ms(6_000), true, time(1_500)).unwrap();
        assert!(sooner < time(1_500) && sooner > time(1_480), "{sooner:?}");
        assert_eq!(track.came(ms(7_000), false, sooner), None);
        assert!(track.sure);
        // Asking later does not help if every segment is missing at first.
        track.missed(ms(8_000), sooner);
        assert!(track.came(ms(8_500), true, sooner) > Some(sooner));
        track.missed(ms(10_000), sooner);
        assert_eq!(track.came(ms(10_500), true, sooner), Some(Time::ZERO));
        track.missed(ms(12_000), Time::ZERO);
        assert_eq!(track.came(ms(12_500), true, Time::ZERO), None);
    }

    #[test]
    fn dates_of_http_headers_are_understood() {
        let expected = hls::date("1994-11-06T08:49:37Z");
        assert!(expected.is_some());
        assert_eq!(header_date("Sun, 06 Nov 1994 08:49:37 GMT"), expected);
        for wrong in [
            "",
            "Sun, 06 Nov 1994",
            "Sun, 06 ovD 1994 08:49:37 GMT",
            "now",
        ] {
            assert_eq!(header_date(wrong), None);
        }
    }
}
