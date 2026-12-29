//! Which subtitles to show at a moment.

use std::ops::Range;
use xvp_core::{
    captions::Cue,
    engine::STRETCHES,
    order::{rank, sort_by_key},
    time::Time,
};

/// More texts at once than this are no subtitles.
const MOST: usize = 16;
/// Subtitles can be pictures. Older stretches go once all of them have more bytes than this.
const LARGE: usize = 16 * 1024 * 1024;

/// The subtitles that the viewer chose, as far as they are here, and what the
/// application shows of them.
#[derive(Default)]
pub(super) struct Cues {
    /// Stretches of the timeline, the newest last. Nothing else is shown in one.
    stretches: Vec<(Range<Time>, Vec<Cue>)>,
    shown: Vec<Cue>,
    has_pictures: bool,
}

impl Cues {
    /// Take in a stretch. It replaces those that it meets.
    pub fn add(&mut self, span: Range<Time>, cues: Vec<Cue>) {
        self.stretches
            .retain(|(old, _)| old.end <= span.start || span.end <= old.start);
        self.has_pictures |= cues.iter().any(|cue| cue.picture.is_some());
        self.stretches.push((span, cues));
        let mut total = 0;
        let fits = |(_, cues): &&(Range<Time>, Vec<Cue>)| {
            let pictures = cues.iter().filter_map(|cue| cue.picture.as_ref());
            total += pictures.map(|picture| picture.size()).sum::<usize>();
            total <= LARGE
        };
        let newest = self.stretches.iter().rev().take(STRETCHES);
        let count = newest.take_while(fits).count().max(1);
        self.stretches.drain(..self.stretches.len() - count);
    }

    /// TTML can reveal its image profile only when the first picture arrives.
    pub fn has_pictures(&self) -> bool {
        self.has_pictures
    }

    /// There are none any more.
    pub fn clear(&mut self) {
        self.stretches.clear();
        self.has_pictures = false;
    }

    fn at(&self, time: Time) -> Option<&(Range<Time>, Vec<Cue>)> {
        self.stretches.iter().find(|(span, _)| span.contains(&time))
    }

    /// What to show at a time. The last one goes on top.
    pub fn list(&self, time: Time) -> Vec<Cue> {
        let at = time.as_seconds();
        let cues = self.at(time).map_or(&[][..], |(_, cues)| cues);
        let here = cues.iter().filter(|cue| cue.start <= at && at < cue.end);
        let mut here: Vec<_> = here.collect();
        sort_by_key(&mut here, |cue| rank(cue.start));
        here.drain(..here.len().saturating_sub(MOST));
        here.into_iter().map(|cue| cue.sample(at)).collect()
    }

    /// The same, unless the application already shows it.
    pub fn show(&mut self, time: Time) -> Option<Vec<Cue>> {
        let here = self.list(time);
        if here == self.shown {
            return None;
        }
        self.shown.clone_from(&here);
        Some(here)
    }

    /// When that changes, if time goes on from here.
    pub fn next(&self, time: Time) -> Option<Time> {
        let spans = self.stretches.iter().flat_map(|(s, _)| [s.start, s.end]);
        let cues = self.at(time).map_or(&[][..], |(_, cues)| cues);
        let at = time.as_seconds();
        let moves = cues
            .iter()
            .any(|cue| cue.start <= at && at < cue.end && cue.animated());
        let tick = moves.then(|| time + Time::from_millis(33));
        let cues = cues.iter().flat_map(|cue| [cue.start, cue.end]);
        let all = spans.chain(cues.filter_map(Time::from_seconds)).chain(tick);
        all.filter(|at| *at > time && *at < Time::MAX).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALWAYS: Range<Time> = Time::ZERO..Time::MAX;

    fn seconds(seconds: i64) -> Time {
        Time::from_millis(seconds * 1000)
    }

    fn cue(start: f64, end: f64, text: &str) -> Cue {
        Cue {
            start,
            end,
            text: text.to_owned(),
            styles: Vec::new(),
            placement: None,
            picture: None,
            appearance: None,
        }
    }

    fn texts(cues: &mut Cues, at: i64) -> Option<Vec<String>> {
        let shown = cues.show(seconds(at))?;
        Some(shown.into_iter().map(|cue| cue.text).collect())
    }

    #[test]
    fn animated_lines_follow_the_clock_even_on_a_backward_seek() {
        let script = "[Script Info]\nPlayResX: 400\nPlayResY: 200\n[Events]\nDialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\move(0,0,400,200)\\fad(1000,0)}Line";
        let mut cues = Cues::default();
        cues.add(ALWAYS, xvp_core::captions::parse(script).unwrap());
        assert_eq!(cues.next(seconds(0)), Some(seconds(1)));
        assert!(cues.next(seconds(1)).unwrap() < Time::from_millis(1050));
        for ms in [1500, 2500, 1250] {
            let at = Time::from_millis(ms);
            let line = &cues.show(at).unwrap()[0];
            assert_eq!(line.placement.unwrap().x, (ms - 1000) as f64 / 2000.);
            let frame = line.appearance.as_ref().unwrap().sampled().unwrap();
            assert_eq!(frame.opacity, ((ms - 1000) as f64 / 1000.).min(1.));
            assert!(cues.show(at).is_none());
        }
        assert!(cues.next(seconds(3)).is_none());
    }

    #[test]
    fn a_ttml_stretch_can_need_the_picture_decoder() {
        let doc = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" s:extent="4px 4px"><head><layout>
            <region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/>
            </layout></head><body><div region="r" begin="1s" end="3s">
            <image type="image/png" s:extent="1px 1px" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="/>
            </div></body></tt>"#;
        let mut cues = Cues::default();
        assert!(!cues.has_pictures());
        cues.add(ALWAYS, xvp_core::captions::parse(doc).unwrap());
        assert!(cues.has_pictures());
        cues.clear();
        assert!(!cues.has_pictures());
    }

    #[test]
    fn only_changes_are_told() {
        let mut cues = Cues::default();
        let first = vec![cue(1., 4., "one"), cue(2., 3., "two")];
        cues.add(seconds(0)..seconds(10), first);
        assert_eq!(texts(&mut cues, 0), None);
        assert_eq!(cues.next(seconds(0)), Some(seconds(1)));
        assert_eq!(texts(&mut cues, 1), Some(vec!["one".into()]));
        assert_eq!(texts(&mut cues, 1), None);
        assert_eq!(cues.next(seconds(1)), Some(seconds(2)));
        assert_eq!(texts(&mut cues, 2).unwrap(), ["one", "two"]);
        assert_eq!(texts(&mut cues, 3).unwrap(), ["one"]);
        assert_eq!(texts(&mut cues, 4).unwrap(), [""; 0]);
        assert_eq!(cues.next(seconds(4)), Some(seconds(10)));
        assert_eq!(cues.next(seconds(10)), None);
    }

    #[test]
    fn a_stretch_replaces_what_it_meets_and_the_oldest_go() {
        let mut cues = Cues::default();
        cues.add(seconds(0)..seconds(4), vec![cue(0., 9., "old")]);
        // The next stretch repeats a text that runs on.
        cues.add(seconds(4)..seconds(8), vec![cue(0., 9., "old")]);
        assert_eq!(texts(&mut cues, 3).unwrap(), ["old"]);
        assert_eq!(texts(&mut cues, 5), None);
        cues.add(seconds(2)..seconds(6), vec![cue(2., 9., "new")]);
        assert_eq!(texts(&mut cues, 5).unwrap(), ["new"]);
        assert_eq!(texts(&mut cues, 7).unwrap(), [""; 0]);
        for n in 1..=STRETCHES as i64 {
            cues.add(seconds(n * 10)..seconds(n * 10 + 1), Vec::new());
        }
        assert_eq!(texts(&mut cues, 5), None);
        assert_eq!(cues.stretches.len(), STRETCHES);
    }

    #[test]
    fn times_that_make_no_sense_show_nothing() {
        let mut cues = Cues::default();
        cues.add(
            ALWAYS,
            vec![
                cue(f64::NAN, 5., "a"),
                cue(1., f64::NAN, "b"),
                cue(3., 2., "c"),
                cue(1., f64::INFINITY, "d"),
            ],
        );
        assert_eq!(texts(&mut cues, 2).unwrap(), ["d"]);
        assert_eq!(cues.next(seconds(5)), None);
        cues.add(ALWAYS, vec![cue(0., 9., "x"); 100]);
        assert_eq!(texts(&mut cues, 2).unwrap().len(), MOST);
        cues.clear();
        assert_eq!(texts(&mut cues, 2).unwrap(), [""; 0]);
    }
}
