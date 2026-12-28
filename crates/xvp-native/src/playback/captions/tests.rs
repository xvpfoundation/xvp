use super::*;
use crate::playback::tests::clip::{self, Shape, piece};
use xvp_core::{
    captions::{broadcast::Service, carried::Given},
    engine::{Formats, Inside, Quality, Subtitle},
    time::Time,
};

const SHAPE: Shape = Shape {
    pictures: Some(200),
    sound: false,
    captions: true,
    mark: 0,
};
const FIRST: Inside = Inside {
    group: 0,
    service: Service::Analog(1),
};

fn quality(captions: Option<usize>) -> Quality {
    Quality {
        bandwidth: 1_000_000,
        mime: "video/mp4".to_owned(),
        label: "360p".to_owned(),
        language: String::new(),
        description: false,
        making: Default::default(),
        formats: Formats::default(),
        captions,
        shape: Default::default(),
    }
}

fn captions() -> Captions {
    let mut captions = reader();
    captions.announce(&[quality(Some(0)), quality(None)]);
    captions.list(&[Subtitle {
        label: "Captions".to_owned(),
        language: "en".to_owned(),
        codec: "cea608",
        forced: false,
        making: Default::default(),
        captions: true,
        inside: Some(FIRST),
    }]);
    captions.setup(1, &Arc::new(clip::setup(SHAPE)));
    captions
}

/// The segment with a number. Each of them lasts for two seconds.
fn media(number: i64) -> Arc<Vec<u8>> {
    let from = 10_000 + number * 2_000;
    Arc::new(piece(SHAPE, from, from + 2_000, true))
}

fn given(number: i64) -> Given {
    let at = |number| Time::from_millis(number * 2_000);
    Given {
        setup: Some(1),
        recording: 1,
        shift: Time::from_millis(-10_000),
        span: (at(number), at(number + 1)),
    }
}

fn lines(captions: &Captions) -> Vec<String> {
    let cues = captions.cues(FIRST).into_iter().map(|cue| cue.text);
    cues.filter(|text| text.len() == 4).collect()
}

#[test]
fn a_segment_can_arrive_before_or_after_its_place_is_known() {
    let mut captions = captions();
    captions.expect(10, 0);
    captions.expect(11, 0);
    assert!(!captions.arrived(10, &media(0)));
    assert!(captions.give(10, given(0)));
    assert!(!captions.give(11, given(1)));
    assert!(captions.arrived(11, &media(1)));
    assert_eq!(lines(&captions), ["0010", "0012"]);
    // Nobody asked for these, or they were read before.
    assert!(!captions.arrived(10, &media(0)));
    assert!(!captions.give(99, given(3)));
}

#[test]
fn a_segment_that_was_cancelled_has_no_captions() {
    let mut captions = captions();
    captions.expect(10, 0);
    captions.arrived(10, &media(0));
    captions.forget(10);
    assert!(!captions.give(10, given(0)));
    assert!(lines(&captions).is_empty());
}

#[test]
fn a_quality_without_captions_ends_those_before() {
    let mut captions = captions();
    for (id, quality) in [(10, 0), (11, 1)] {
        captions.expect(id, quality);
        captions.arrived(id, &media(i64::from(id) - 10));
        assert!(captions.give(id, given(i64::from(id) - 10)));
    }
    assert_eq!(lines(&captions), ["0010"]);
}

#[test]
fn a_seek_forgets_what_was_on_the_screen() {
    let mut captions = captions();
    captions.expect(10, 0);
    captions.arrived(10, &media(0));
    captions.give(10, given(0));
    assert!(captions.flush());
    assert!(lines(&captions).is_empty());
    // A stream without captions has nothing to forget, and keeps no media.
    let mut none = reader();
    none.expect(10, 0);
    assert!(!none.arrived(10, &media(0)) && !none.flush());
}

#[test]
fn damaged_pictures_have_no_captions() {
    let mut captions = captions();
    for (id, bytes) in [
        (10, vec![0; 100]),
        (11, Vec::new()),
        (12, vec![0xff; 5_000]),
    ] {
        captions.expect(id, 0);
        captions.arrived(id, &Arc::new(bytes));
        captions.give(id, given(i64::from(id)));
    }
    assert!(lines(&captions).is_empty());
}
