//! Pictures that a camera took on its side.

use super::*;
use std::{sync::PoisonError, time::Duration};

/// The decoder works elsewhere, and says when it is done.
fn wait() {
    std::thread::sleep(Duration::from_millis(1));
}

/// Everything that goes to the screen, in the order in which it does.
fn turned(packets: &[Packet]) -> Vec<Made> {
    let (mut buffers, mut upright) = (Buffers::default(), Upright::default());
    let mut rest = packets.iter();
    let mut shown = Vec::new();
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    loop {
        while upright.wants_more() {
            let Some(packet) = rest.next() else {
                break;
            };
            let sample = buffers.wrap(std::slice::from_ref(packet)).unwrap();
            upright.add(packet, &sample).unwrap();
        }
        match upright.next(rest.len() == 0) {
            Next::Picture(sample, _) => shown.push(Made(sample)),
            Next::Packet if rest.len() == 0 => return shown,
            Next::Packet => {}
            Next::Decoder => wait(),
            Next::Room => panic!("no room behind {} pictures", shown.len()),
            Next::Trouble(trouble) => panic!("{trouble:?}"),
        }
    }
}

fn filmed(clip: &[u8], count: usize, change: impl FnOnce(&mut Track)) -> Vec<Packet> {
    as_track(&first(clip.to_vec(), Kind::Video)[..count], change)
}

// A picture of these many samples in each line, turned by hand.
fn by_hand(light: &[u8], width: usize, turns: usize, mirrored: bool) -> Vec<u8> {
    let mut lines: Vec<Vec<u8>> = light.chunks(width).map(<[u8]>::to_vec).collect();
    if mirrored {
        lines.iter_mut().for_each(|line| line.reverse());
    }
    for _ in 0..turns {
        let line = |x: usize| lines.iter().rev().map(|line| line[x]).collect();
        lines = (0..lines[0].len()).map(line).collect();
    }
    lines.concat()
}

#[test]
fn a_film_from_a_phone_reaches_the_screen_upright() {
    let plain = turned(&filmed(VARIABLE, 8, |_| ()));
    let times = [0., 0.04, 0.16, 0.24, 0.4, 0.44, 0.68, 0.92];
    for (rotation, turns, mirrored) in [
        (0, 0, false),
        (-90, 1, false),
        (180, 2, false),
        (90, 3, false),
        (0, 0, true),
        (180, 2, true),
        (90, 3, true),
        (-90, 1, true),
    ] {
        let shown = turned(&filmed(VARIABLE, 8, |track| {
            (track.rotation, track.mirrored) = (rotation, mirrored);
        }));
        // The file has them in another order.
        let found: Vec<_> = shown.iter().map(|made| made.span().0).collect();
        assert_eq!(found.len(), times.len());
        assert!(
            found
                .iter()
                .zip(times)
                .all(|(one, other)| close(*one, other))
        );
        for (made, plain) in shown.iter().zip(&plain) {
            let size = if turns % 2 == 1 { (48, 64) } else { (64, 48) };
            assert_eq!(made.size(), size);
            let wanted = by_hand(&plain.light().unwrap(), 64, turns, mirrored);
            assert!(made.light().unwrap() == wanted, "{rotation} {mirrored}");
        }
    }
}

#[test]
fn a_turned_picture_keeps_its_colors_and_its_shape() {
    let shown = turned(&filmed(VARIABLE, 3, |track| {
        track.rotation = -90;
        track.aspect = (2, 1);
        track.color = Some([9, 18, 9, 0]);
    }));
    // Samples that were twice as wide as high are square now.
    assert_eq!((shown[0].size(), shown[0].shape()), ((48, 128), (48, 128)));
    for (name, value) in [
        (
            kCMFormatDescriptionExtension_ColorPrimaries,
            primaries(9).unwrap(),
        ),
        (
            kCMFormatDescriptionExtension_TransferFunction,
            transfer(18).unwrap(),
        ),
        (
            kCMFormatDescriptionExtension_YCbCrMatrix,
            matrix(9).unwrap(),
        ),
    ] {
        assert!(shown[0].says(name, &value));
    }
}

#[test]
fn white_paint_is_as_bright_as_paper_in_every_film() {
    // An ordinary film, PQ and HLG.
    for (transfer, white) in [(1, 255), (16, 148), (18, 191)] {
        let shown = turned(&filmed(VARIABLE, 3, |track| {
            track.rotation = 90;
            track.color = Some([9, transfer, 9, 0]);
        }));
        let pixels = shown[0].0.0.pixels().unwrap();
        let mut canvas = pixels.canvas().unwrap();
        let surface = canvas.surface(pixels.matrix()).unwrap();
        assert_eq!((surface.white, surface.matrix), (white, 9));
    }
}

#[test]
fn each_picture_is_turned_as_its_own_clip_says() {
    let clip = |rotation| {
        filmed(VARIABLE, 8, |track| {
            (track.rotation, track.color) = (rotation, None);
        })
    };
    // The second one begins while pictures of the first one wait.
    let shown = turned(&[clip(-90), clip(90)].concat());
    assert_eq!(shown.len(), 16);
    for (both, rotation) in shown.chunks(8).zip([-90, 90]) {
        for (one, alone) in both.iter().zip(turned(&clip(rotation))) {
            assert!(one.light().unwrap() == alone.light().unwrap());
        }
    }
}

#[test]
fn only_pictures_that_a_viewer_wants_leave() {
    let mut packets = filmed(CLIP, 12, |track| track.rotation = 90);
    packets[..5]
        .iter_mut()
        .for_each(|packet| packet.shown = false);
    packets[5].at_once = true;
    let shown = turned(&packets);
    assert_eq!(shown.len(), 7);
    let now =
        |made: &Made| made.is_marked(kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue);
    assert!(now(&shown[0]) && !shown[1..].iter().any(now));
    assert!(close(shown[0].span().0, packets[5].present.as_seconds()));
}

#[test]
fn the_screen_gets_no_more_pictures_than_there_is_memory_for() {
    let packets = filmed(CLIP, 60, |track| track.rotation = -90);
    let (mut buffers, mut upright) = (Buffers::default(), Upright::default());
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let (mut screen, mut count) = (std::collections::VecDeque::new(), 0);
    let mut rest = packets.iter();
    loop {
        while upright.wants_more()
            && let Some(packet) = rest.next()
        {
            let sample = buffers.wrap(std::slice::from_ref(packet)).unwrap();
            upright.add(packet, &sample).unwrap();
        }
        match upright.next(rest.len() == 0) {
            Next::Picture(sample, _) => {
                count += 1;
                screen.push_back(sample);
            }
            Next::Packet if rest.len() == 0 => break,
            Next::Packet => {}
            Next::Decoder => wait(),
            Next::Room => {
                assert_eq!(screen.len(), 24);
                let pause = upright.pause(true);
                assert!(!upright.is_empty() && pause == Some(Duration::from_millis(100)));
                screen.pop_front();
            }
            Next::Trouble(trouble) => panic!("{trouble:?}"),
        }
    }
    assert_eq!(count, 60);
}

#[test]
fn a_screen_that_keeps_old_pictures_gets_new_ones_all_the_same() {
    let packets = filmed(CLIP, 60, |track| track.rotation = -90);
    let mut buffers = Buffers::default();
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let mut fill = |upright: &mut Upright| {
        let (mut rest, mut screen) = (packets.iter(), Vec::new());
        loop {
            while upright.wants_more()
                && let Some(packet) = rest.next()
            {
                let sample = buffers.wrap(std::slice::from_ref(packet)).unwrap();
                upright.add(packet, &sample).unwrap();
            }
            match upright.next(rest.len() == 0) {
                Next::Picture(sample, _) => screen.push(sample),
                Next::Packet => {}
                Next::Decoder => wait(),
                Next::Room if upright.pause(false).is_none() => return screen,
                Next::Room => {}
                Next::Trouble(trouble) => panic!("{trouble:?}"),
            }
        }
    };
    let mut upright = Upright::default();
    // Its clock stands still, so it gives nothing back. This does not go on forever.
    let old = fill(&mut upright);
    assert_eq!(old.len(), 2 * 24);
    upright.clear();
    assert_eq!(fill(&mut upright).len(), 24);
}

#[test]
fn a_picture_that_is_never_shown_takes_no_memory() {
    let mut packets = filmed(CLIP, 40, |track| track.rotation = -90);
    // Two pictures for one moment. Only one of them can be on the screen.
    for index in (1..packets.len()).step_by(4) {
        packets[index].present = packets[index - 1].present;
    }
    let (mut buffers, mut upright) = (Buffers::default(), Upright::default());
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let (mut rest, mut count) = (packets.iter(), 0);
    loop {
        while upright.wants_more()
            && let Some(packet) = rest.next()
        {
            let sample = buffers.wrap(std::slice::from_ref(packet)).unwrap();
            upright.add(packet, &sample).unwrap();
        }
        match upright.next(rest.len() == 0) {
            Next::Picture(_, _) => count += 1,
            Next::Packet if rest.len() == 0 => break,
            Next::Packet => {}
            Next::Decoder | Next::Room => wait(),
            Next::Trouble(trouble) => panic!("{trouble:?}"),
        }
    }
    assert!((20..=30).contains(&count), "{count}");
    assert_eq!(upright.kept(), 0);
}

#[test]
fn a_viewer_who_goes_elsewhere_sees_nothing_from_before() {
    let packets = filmed(CLIP, 20, |track| track.rotation = -90);
    let (mut buffers, mut upright) = (Buffers::default(), Upright::default());
    let _others = ALONE.read().unwrap_or_else(PoisonError::into_inner);
    let mut add = |upright: &mut Upright, packet: &Packet| {
        let sample = buffers.wrap(std::slice::from_ref(packet)).unwrap();
        upright.add(packet, &sample).unwrap();
    };
    packets[..6]
        .iter()
        .for_each(|packet| add(&mut upright, packet));
    assert!(!upright.is_empty());
    upright.clear();
    assert!(upright.is_empty());
    assert!(matches!(upright.next(true), Next::Packet));
    // An output that begins anew without that word gets the old ones first.
    packets[..3]
        .iter()
        .for_each(|packet| add(&mut upright, packet));
    packets[..2]
        .iter()
        .for_each(|packet| add(&mut upright, packet));
    let mut times = Vec::new();
    loop {
        match upright.next(true) {
            Next::Picture(sample, _) => times.push((Made(sample).span().0 * 1000.).round()),
            Next::Decoder => wait(),
            _ => break,
        }
    }
    assert_eq!(times.len(), 5);
    assert!(times[..3].is_sorted() && times[3] == times[0]);
}

#[test]
fn text_in_the_small_window_only_changes_the_caption_band() {
    let packets = first(CLIP.to_vec(), Kind::Video);
    let mut frames = turned(&packets[..10]);
    let frame = frames.first_mut().unwrap();
    let before = frame.light().unwrap();
    let time = frame.span();
    frame
        .0
        .caption(&[255; 64 * 8], (64, 8), 0xffffffff, 0xcc000000, false);
    let after = frame.light().unwrap();
    assert_eq!(frame.span(), time);
    assert_eq!(&after[..before.len() / 2], &before[..before.len() / 2]);
    assert_ne!(before, after);
}
