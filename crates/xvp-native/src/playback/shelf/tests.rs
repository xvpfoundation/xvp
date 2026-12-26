use super::*;
use crate::playback::{
    Format,
    testing::{self, Dice, format, packet},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::Range,
    sync::Arc,
};

/// The length of a picture and of a packet of sound.
const PICTURE: i64 = 40;
const SOUND: i64 = 21;

fn ms(milliseconds: i64) -> Time {
    Time::from_millis(milliseconds)
}

fn millis(time: Time) -> i64 {
    time.units() / ms(1).units()
}

/// Pictures at these places, in units of [`PICTURE`]. The first is a key picture.
fn group(format: &Arc<Format>, start: i64, places: &[i64]) -> Vec<Packet> {
    let picture = |(at, place): (usize, &i64)| {
        let present = ms(start + place * PICTURE);
        packet(format, present, ms(PICTURE), at == 0)
    };
    places.iter().enumerate().map(picture).collect()
}

/// Groups of ten pictures, 400 ms each, with two pictures between those they refer to.
fn pictures(format: &Arc<Format>, from: i64, until: i64) -> Vec<Packet> {
    let starts = (from..until).step_by(10 * PICTURE as usize);
    let groups = starts.map(|start| group(format, start, &[0, 3, 1, 2, 6, 4, 5, 9, 7, 8]));
    groups.flatten().collect()
}

/// The same, but the last two pictures of each group come after the next key picture and
/// refer to it.
fn open(format: &Arc<Format>, from: i64, until: i64) -> Vec<Packet> {
    let mut all = group(format, from, &[0, 3, 1, 2, 6, 4, 5, 7]);
    for start in (from + 400..until).step_by(400) {
        all.extend(group(format, start, &[0, -2, -1, 3, 1, 2, 6, 4, 5, 7]));
    }
    all
}

fn sounds(format: &Arc<Format>, from: i64, until: i64) -> Vec<Packet> {
    let starts = (from..until).step_by(SOUND as usize);
    let all = starts.map(|start| packet(format, ms(start), ms(SOUND), true));
    all.collect()
}

fn hidden_before(mut packets: Vec<Packet>, from: i64) -> Vec<Packet> {
    for packet in &mut packets {
        packet.shown = packet.present + packet.duration > ms(from);
    }
    packets
}

fn take(shelf: &mut Shelf, count: usize) -> Vec<Packet> {
    (0..count).map_while(|_| shelf.next()).collect()
}

/// All that there is. One that never ends must not fill the memory.
fn all(shelf: &mut Shelf) -> Vec<Packet> {
    let given = take(shelf, 10_000);
    assert!(given.len() < 10_000, "there is no end");
    given
}

/// What is shown, in milliseconds and in the order of presentation.
fn shown(packets: &[Packet]) -> Vec<i64> {
    let shown = packets.iter().filter(|packet| packet.shown);
    let mut times: Vec<_> = shown.map(|packet| millis(packet.present)).collect();
    times.sort_unstable();
    times
}

fn steps(from: i64, until: i64, step: i64) -> Vec<i64> {
    (from..until).step_by(step as usize).collect()
}

fn times(packets: &[Packet]) -> Vec<i64> {
    packets
        .iter()
        .map(|packet| millis(packet.present))
        .collect()
}

fn filled(lane: Lane, packets: Vec<Packet>) -> Shelf {
    let mut shelf = Shelf::new(lane);
    shelf.append(1, packets);
    shelf
}

fn held(shelf: &Shelf) -> Vec<(i64, i64)> {
    let held = shelf.held().into_iter();
    held.map(|(from, until)| (millis(from), millis(until)))
        .collect()
}

#[test]
fn an_output_gets_every_packet_once_and_in_decoding_order() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 400));
    let first = take(&mut shelf, 4);
    assert_eq!(times(&first), [0, 120, 40, 80]);
    assert!(first[0].fresh && !first[1].fresh);
    shelf.append(1, pictures(&format, 400, 800));
    shelf.append(2, pictures(&format, 800, 1200));
    let rest = all(&mut shelf);
    assert_eq!(rest.len(), 26);
    assert!(rest.iter().all(|packet| packet.shown && !packet.fresh));
    assert!(!shelf.has_more());
    assert_eq!(shelf.next(), None);
    assert_eq!(held(&shelf), [(0, 1200)]);
    assert_eq!(shelf.bytes(), 300);
}

#[test]
fn an_empty_shelf_has_nothing() {
    for lane in Lane::ALL {
        let mut shelf = Shelf::new(lane);
        shelf.append(1, Vec::new());
        shelf.release(ms(100));
        shelf.keep(ms(0), ms(100));
        shelf.skip(ms(50));
        shelf.forget(1);
        assert!(!shelf.rewind(ms(0)) && !shelf.has_more());
        assert_eq!((shelf.next(), shelf.bytes()), (None, 0));
        assert_eq!(shelf.reaches(ms(7)), ms(7));
        assert_eq!(shelf.next_start(ms(0)), None);
    }
}

#[test]
fn a_rewind_decodes_from_the_key_picture_and_shows_from_the_position() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 1200));
    all(&mut shelf);
    // The picture at 640 lasts until 680.
    assert!(shelf.rewind(ms(650)));
    let again = all(&mut shelf);
    assert_eq!(times(&again)[..4], [400, 520, 440, 480]);
    assert!(again[0].fresh && again[0].key && !again[0].shown);
    assert_eq!(again.iter().filter(|packet| packet.fresh).count(), 1);
    assert_eq!(shown(&again), steps(640, 1200, 40));
}

#[test]
fn a_rewind_to_the_start_of_a_picture_differs_from_one_a_tick_before() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 1200));
    let tick = Time::from_micros(1);
    for (to, first, key) in [
        (ms(520), 520, 400),
        (ms(520) - tick, 480, 400),
        (ms(800), 800, 800),
        (ms(800) - tick, 760, 400),
        (ms(0), 0, 0),
    ] {
        assert!(shelf.rewind(to));
        let again = all(&mut shelf);
        assert_eq!(shown(&again), steps(first, 1200, 40), "{to:?}");
        assert_eq!(millis(again[0].present), key, "{to:?}");
    }
}

#[test]
fn the_last_picture_is_shown_at_the_end_and_just_behind_it() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 400));
    for to in [399, 400, 402] {
        assert!(shelf.rewind(ms(to)), "{to}");
        assert_eq!(shown(&all(&mut shelf)), [360], "{to}");
    }
    assert!(!shelf.rewind(ms(403)));
    assert_eq!(shelf.next(), None);
}

#[test]
fn pictures_in_front_of_the_first_key_picture_are_left_out() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, open(&format, 0, 1200));
    // One after the other, all of them can be decoded.
    assert_eq!(shown(&all(&mut shelf)), steps(0, 1120, 40));
    // The two before the key picture refer to the group before it.
    assert!(shelf.rewind(ms(400)));
    let again = all(&mut shelf);
    assert_eq!(times(&again)[..3], [400, 520, 440]);
    assert_eq!(shown(&again), steps(400, 1120, 40));
    // A little earlier, that group is decoded as well.
    assert!(shelf.rewind(ms(330)));
    let again = all(&mut shelf);
    assert_eq!(times(&again)[0], 0);
    assert_eq!(shown(&again), steps(320, 1120, 40));
}

#[test]
fn pictures_in_front_of_a_key_picture_can_come_after_the_output_took_it() {
    let format = format(1, Lane::Picture);
    // Four pictures lie in front of the second key picture and refer to both groups.
    let first = group(&format, 0, &[0, 4, 2, 1, 3]);
    let mut second = group(&format, 200, &[4, 2, 0, 1, 3, 8, 6, 5, 7]);
    second[0].decode = ms(200);
    let (key, leading) = second.split_at(1);
    // A film goes on in the same media, a stream with the next segment.
    for media in [1, 2] {
        let mut shelf = filled(Lane::Picture, first.clone());
        let mut given = all(&mut shelf);
        shelf.append(media, key.to_vec());
        given.extend(all(&mut shelf));
        shelf.append(media, leading.to_vec());
        given.extend(all(&mut shelf));
        assert_eq!(shown(&given), steps(0, 560, 40));
        assert!(given[1..].iter().all(|packet| !packet.fresh));
    }
    // They are there behind a gap as well that is too small to begin anew.
    let mut late = second.clone();
    for packet in &mut late {
        packet.present += ms(60);
        packet.decode += ms(60);
    }
    let mut shelf = filled(Lane::Picture, first.clone());
    shelf.append(1, late);
    assert_eq!(held(&shelf), [(0, 200), (260, 620)]);
    assert!(shelf.rewind(ms(270)));
    let given = all(&mut shelf);
    assert_eq!(shown(&given), steps(260, 620, 40));
    assert_eq!(times(&given)[..2], [0, 160]);
    // Without what they refer to, they are not there.
    let mut shelf = filled(Lane::Picture, second.clone());
    assert_eq!(held(&shelf), [(360, 560)]);
    assert!(!shelf.rewind(ms(210)));
    // One file can have a hole, and what follows still refers to what was before that.
    let mut late = second.clone();
    for packet in &mut late {
        packet.present += ms(600);
        packet.decode += ms(600);
    }
    let mut shelf = filled(Lane::Picture, first.clone());
    shelf.append(1, late);
    let given = all(&mut shelf);
    assert_eq!(shown(&given)[5..], steps(800, 1160, 40));
    assert!(given[1..].iter().all(|packet| !packet.fresh));
    assert_eq!(held(&shelf), [(0, 200), (800, 1160)]);
    assert!(shelf.rewind(ms(810)));
    assert_eq!(times(&all(&mut shelf))[..2], [0, 160]);
    // Behind a hole between two downloads, the decoder begins anew.
    let mut shelf = filled(Lane::Picture, first);
    all(&mut shelf);
    shelf.append(2, pictures(&format, 400, 800));
    let given = all(&mut shelf);
    assert!(given[0].fresh && given.len() == 10);
}

#[test]
fn pictures_that_refer_to_a_missing_one_are_left_out() {
    let format = format(1, Lane::Picture);
    let mut film = open(&format, 0, 800);
    for (number, packet) in film.iter_mut().enumerate() {
        packet.decode = ms(number as i64 * PICTURE);
    }
    // The two that come right behind the second key picture refer to the last one before it.
    for (missing, late, expected) in [(0, 0, 0), (0, 1, 0), (1, 0, 2), (2, 0, 2)] {
        let (first, mut second) = (film[..8 - missing].to_vec(), film[8..].to_vec());
        second
            .iter_mut()
            .for_each(|packet| packet.decode += ms(late));
        let mut given = Vec::new();
        let mut shelf = Shelf::new(Lane::Picture);
        for some in [first, second] {
            shelf.append(some.len() as u32, some);
            if missing > 0 {
                shelf.skip(shelf.next_start(ms(300)).unwrap_or_default());
            }
            given.extend(all(&mut shelf));
        }
        assert_eq!(
            given.len(),
            film.len() - missing - expected,
            "{missing} {late}"
        );
        // The decoder goes on across so little.
        assert_eq!(given.iter().filter(|packet| packet.fresh).count(), 1);
    }
}

#[test]
fn a_place_right_before_a_key_picture_waits_for_the_pictures_in_front_of_it() {
    let format = format(1, Lane::Picture);
    // The picture at 360 comes after the key picture at 400 and refers to both groups.
    let all_of_it = hidden_before(open(&format, 0, 800), 365);
    for step in 1..all_of_it.len() {
        let mut shelf = Shelf::new(Lane::Picture);
        assert!(!shelf.rewind(ms(365)));
        let mut given = Vec::new();
        for some in all_of_it.chunks(step) {
            shelf.append(1, some.to_vec());
            given.extend(all(&mut shelf));
        }
        assert_eq!(shown(&given), steps(360, 720, 40), "{step} at a time");
    }
}

#[test]
fn better_pictures_count_from_the_first_one_that_is_shown() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let mut shelf = filled(Lane::Picture, pictures(&low, 0, 1200));
    take(&mut shelf, 5);
    // It has to be decoded from 400 on, but is wanted from 600 on.
    shelf.append(2, hidden_before(pictures(&high, 400, 1600), 600));
    let rest = all(&mut shelf);
    let number = |number| {
        let packets = rest.iter().filter(move |packet| packet.shown);
        let packets = packets.filter(move |packet| packet.format.number == number);
        packets.cloned().collect::<Vec<_>>()
    };
    assert_eq!(
        shown(&number(1)),
        [160, 200, 280, 320, 360, 400, 440, 480, 520, 560]
    );
    assert_eq!(shown(&number(2)), steps(600, 1600, 40));
    assert!(
        rest.iter()
            .any(|packet| packet.fresh && packet.format.number == 2)
    );
    assert_eq!(held(&shelf), [(0, 1600)]);
}

#[test]
fn what_comes_behind_new_media_stays() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let mut shelf = filled(Lane::Picture, pictures(&low, 0, 800));
    shelf.append(2, pictures(&low, 800, 1600));
    shelf.append(3, pictures(&low, 1600, 2400));
    // The one in the middle comes again, in two pieces.
    shelf.append(4, pictures(&high, 800, 1200));
    assert_eq!(held(&shelf), [(0, 2400)]);
    shelf.append(4, pictures(&high, 1200, 1600));
    assert_eq!(held(&shelf), [(0, 2400)]);
    let given = all(&mut shelf);
    assert_eq!(shown(&given), steps(0, 2400, 40));
    let better = given.iter().filter(|packet| packet.format.number == 2);
    let better: Vec<_> = better.cloned().collect();
    assert_eq!(shown(&better), steps(800, 1600, 40));
    // Nobody needs what it took the place of.
    assert_eq!(shelf.bytes(), 600);
}

#[test]
fn what_the_source_hides_is_shown_if_nothing_else_is_there() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let mut shelf = filled(Lane::Picture, pictures(&low, 0, 400));
    assert!(shelf.rewind(ms(0)));
    // It is meant to be seen from 800 on, but what the source counted on is gone.
    shelf.append(2, hidden_before(pictures(&high, 400, 1200), 800));
    assert_eq!(held(&shelf), [(0, 1200)]);
    assert_eq!(shown(&all(&mut shelf)), steps(0, 1200, 40));
    // The same if nobody said where the viewer is, also behind a small gap.
    let mut shelf = filled(Lane::Picture, pictures(&low, 0, 400));
    assert_eq!(all(&mut shelf).len(), 10);
    shelf.append(2, hidden_before(pictures(&high, 480, 1280), 880));
    assert_eq!(shown(&all(&mut shelf)), steps(480, 1280, 40));
}

#[test]
fn pictures_that_the_output_has_are_not_shown_again_in_another_quality() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let mut shelf = filled(Lane::Picture, pictures(&low, 0, 800));
    let mut given = take(&mut shelf, 15);
    shelf.append(2, pictures(&high, 400, 1200));
    given.extend(all(&mut shelf));
    assert_eq!(shown(&given), steps(0, 1200, 40));
    // After a rewind the new ones are shown from their beginning.
    assert!(shelf.rewind(ms(400)));
    let again = all(&mut shelf);
    let better = again.iter().filter(|packet| packet.format.number == 2);
    assert_eq!(
        shown(&better.cloned().collect::<Vec<_>>()),
        steps(400, 1200, 40)
    );
    assert_eq!(shown(&again), steps(400, 1200, 40));
}

#[test]
fn a_download_without_a_key_picture_goes_on_in_the_group_that_it_belongs_to() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let (whole, other) = (pictures(&low, 0, 400), pictures(&high, 0, 400));
    let mut shelf = filled(Lane::Picture, whole[..4].to_vec());
    // Later media came before the rest of the group.
    shelf.append(2, pictures(&low, 400, 800));
    shelf.append(3, whole[4..].to_vec());
    let given = all(&mut shelf);
    assert_eq!(times(&given), times(&pictures(&low, 0, 800)));
    assert!(
        given[1..]
            .iter()
            .all(|packet| packet.shown && !packet.fresh)
    );
    // Nobody can decode the rest of another quality.
    let mut shelf = filled(Lane::Picture, whole[..4].to_vec());
    shelf.append(2, other[4..].to_vec());
    assert_eq!(times(&all(&mut shelf)), [0, 120, 40, 80]);
    assert_eq!(held(&shelf), [(0, 160)]);
}

#[test]
fn a_download_can_change_its_format() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let both = [pictures(&low, 0, 400), pictures(&high, 400, 800)].concat();
    let given = all(&mut filled(Lane::Picture, both.clone()));
    assert_eq!(times(&given), times(&both));
    let begins = given.iter().filter(|packet| packet.fresh).cloned();
    assert_eq!(times(&begins.collect::<Vec<_>>()), [0, 400]);
}

#[test]
fn a_step_back_to_a_key_picture_begins_anew() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 400));
    let mut given = all(&mut shelf);
    // The end of a group comes again with all that it refers to, in the same format.
    shelf.append(2, hidden_before(pictures(&format, 0, 800), 360));
    let rest = all(&mut shelf);
    assert!(rest[0].key && rest[0].fresh);
    assert!(rest[1..].iter().all(|packet| !packet.fresh));
    given.extend(rest);
    assert_eq!(shown(&given), steps(0, 800, 40));
}

#[test]
fn sound_that_overlaps_a_little_is_heard_once() {
    let (low, high) = (format(1, Lane::Sound), format(2, Lane::Sound));
    let mut shelf = filled(Lane::Sound, sounds(&low, 0, 1000));
    shelf.append(2, sounds(&high, 500, 1500));
    let given = all(&mut shelf);
    let times = times(&given);
    assert!(
        times
            .windows(2)
            .all(|pair| (10..=SOUND).contains(&(pair[1] - pair[0])))
    );
    let first = given.iter().find(|packet| packet.format.number == 2);
    assert!(first.is_some_and(|packet| packet.present == ms(500) && packet.fresh));
    assert!(given.iter().all(|packet| packet.shown));
}

#[test]
fn another_recording_in_a_download_begins_where_the_one_before_it_ends() {
    let format = format(1, Lane::Sound);
    let recording = |from: i64, length: i64| {
        let packets = (0..20).map(|n| packet(&format, ms(from + n * length), ms(length), true));
        packets.collect::<Vec<_>>()
    };
    // The sound that settles the decoder is a part of a packet or several of them, and the
    // recording before it ends with a whole packet or with a short one.
    for (settle, length, last) in [
        (7, 20, 20),
        (7, 20, 3),
        (7, 10, 20),
        (80, 20, 20),
        (75, 10, 8),
    ] {
        let mut packets = recording(0, 20);
        packets[19].duration = ms(last);
        let end = 380 + last;
        packets.extend(recording(end - settle, length));
        packets[20].fresh = true;
        let heard = |packet: &&Packet| millis(packet.present + packet.duration) > end;
        let (first, second) = packets.split_at(20);
        let second = second.iter().filter(heard);
        let mut wanted: Vec<_> = first.iter().chain(second).cloned().collect();
        wanted.sort_by_key(|packet| packet.present);
        // It is the same if all comes at once or in pieces, and for a viewer who comes back.
        for (size, weight) in [(1, 10), (3, 9), (20, 10), (40, 9)] {
            packets[20..].iter_mut().for_each(|p| p.data.size = weight);
            let mut shelf = Shelf::new(Lane::Sound);
            for some in packets.chunks(size) {
                shelf.append(1, some.to_vec());
            }
            for round in 0..2 {
                let given = all(&mut shelf);
                let what = format!("{settle} {length} {last} {size} {round}");
                // The decoder gets everything.
                assert_eq!(times(&given), times(&packets), "{what}");
                assert_eq!(shown(&given), times(&wanted), "{what}");
                let fresh = |(at, packet): (usize, &Packet)| packet.fresh.then_some(at);
                let fresh: Vec<_> = given.iter().enumerate().filter_map(fresh).collect();
                assert_eq!(fresh, [0, 20], "{what}");
                assert_eq!(held(&shelf), [(0, end - settle + 20 * length)]);
                assert!(shelf.rewind(ms(0)));
            }
        }
    }
}

#[test]
fn a_decoder_goes_on_within_a_recording_that_overlaps_the_one_before_it() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 800));
    // Nobody sees the beginning of the next recording, but what follows refers to it.
    let mut hidden = hidden_before(group(&format, 680, &[0, 1]), 800);
    hidden[0].fresh = true;
    let mut seen = group(&format, 840, &[0, -1, 1, 2]);
    for (at, packet) in hidden.iter_mut().chain(&mut seen).enumerate() {
        packet.decode = ms(675 + at as i64 * PICTURE);
    }
    shelf.append(2, hidden);
    shelf.append(3, seen);
    let given = all(&mut shelf);
    let fresh: Vec<_> = given
        .iter()
        .filter(|packet| packet.fresh)
        .cloned()
        .collect();
    assert_eq!(times(&fresh), [0, 680]);
    assert_eq!(times(&given[20..]), [680, 720, 840, 800, 880, 920]);
    assert_eq!(shown(&given), steps(0, 960, 40));
}

#[test]
fn another_track_starts_where_the_old_one_was_replaced() {
    let (one, two) = (format(1, Lane::Sound), format(2, Lane::Sound));
    let mut shelf = filled(Lane::Sound, sounds(&one, 0, 1000));
    take(&mut shelf, 20);
    shelf.clear();
    assert_eq!((shelf.bytes(), shelf.has_more()), (0, false));
    shelf.append(1, sounds(&two, 300, 1000));
    let given = all(&mut shelf);
    assert_eq!(times(&given), steps(300, 1000, SOUND));
    assert!(given[0].fresh);
}

#[test]
fn an_output_waits_at_a_hole_until_the_clock_skips_it() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 400));
    assert!(shelf.rewind(ms(0)));
    shelf.append(2, pictures(&format, 2000, 2400));
    assert_eq!(held(&shelf), [(0, 400), (2000, 2400)]);
    assert_eq!(shelf.reaches(ms(100)), ms(400));
    assert_eq!(shelf.next_start(ms(100)), Some(ms(2000)));
    assert_eq!(shelf.next_start(ms(2000)), None);
    let given = all(&mut shelf);
    // The source went on behind the hole itself, so nothing comes to fill it.
    assert_eq!(given.len(), 20);
    assert!(given[10].fresh && given[10].key);
}

#[test]
fn media_from_before_a_seek_waits_for_what_belongs_in_front_of_it() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 4000, 6000));
    all(&mut shelf);
    shelf.keep(ms(2000), ms(9000));
    assert!(!shelf.rewind(ms(2000)));
    assert!(!shelf.has_more());
    shelf.append(2, pictures(&format, 2000, 2800));
    assert_eq!(shown(&all(&mut shelf)), steps(2000, 2800, 40));
    shelf.append(3, pictures(&format, 2800, 4000));
    assert_eq!(shown(&all(&mut shelf)), steps(2800, 6000, 40));
    assert_eq!(held(&shelf), [(2000, 6000)]);
}

#[test]
fn an_output_waits_for_the_last_moment_in_front_of_other_media_while_that_arrives() {
    for (lane, step) in [(Lane::Picture, PICTURE), (Lane::Sound, SOUND)] {
        let format = format(1, lane);
        let media = |from: i64| -> Vec<_> {
            let present = |at: i64| ms(from + at * step);
            let is_key = |at: i64| lane == Lane::Sound || at == 0;
            let one = |at| packet(&format, present(at), ms(step), is_key(at));
            (0..20).map(one).collect()
        };
        let end = 2000 + 20 * step;
        // It comes, there never was any, or it is too late to wait for it.
        for fate in ["comes", "is whole", "is late"] {
            let mut shelf = filled(lane, media(end));
            shelf.keep(ms(2000), ms(9000));
            shelf.rewind(ms(2000));
            shelf.follow(ms(end) - PATIENCE - ms(1));
            shelf.grows(2, true);
            // An output plays across so little.
            let mut front = media(2000);
            let last = front.split_off(18);
            shelf.append(2, front);
            assert_eq!(shown(&all(&mut shelf)).len(), 18, "{lane:?} {fate}");
            assert!(!shelf.has_more());
            match fate {
                "comes" => shelf.append(2, last),
                "is whole" => shelf.grows(2, false),
                _ => shelf.follow(ms(end) - PATIENCE),
            }
            let from = if fate == "comes" { end - 2 * step } else { end };
            let rest = steps(from, end + 20 * step, step);
            assert_eq!(shown(&all(&mut shelf)), rest, "{lane:?} {fate}");
        }
    }
}

#[test]
fn a_hole_that_a_download_has_itself_needs_no_skip() {
    let format = format(1, Lane::Picture);
    let film = |from: i64| {
        let mut film = pictures(&format, 0, 800);
        film.extend(pictures(&format, 2000, 2800));
        hidden_before(film, from)
    };
    // The film goes on where the media from before ends, which is right at the hole or in
    // front of it. The decoder needs some again to get there.
    for (known, turns) in [(800, 0), (800, 1), (800, 3), (400, 2)] {
        let mut shelf = filled(Lane::Picture, pictures(&format, 0, known));
        for _ in 0..turns {
            shelf.rewind(ms(100));
        }
        all(&mut shelf);
        shelf.append(2, film(known));
        shelf.rewind(ms(100));
        let mut expected = steps(80, 800, 40);
        expected.extend(steps(2000, 2800, 40));
        assert_eq!(shown(&all(&mut shelf)), expected, "{known} {turns}");
    }
    // That is so as well if better media that ends a moment earlier comes in front of it.
    let mut better = pictures(&testing::format(2, Lane::Picture), 0, 800);
    better
        .iter_mut()
        .for_each(|packet| packet.duration = ms(PICTURE - 15));
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 800));
    assert!(shelf.rewind(ms(0)));
    shelf.append(2, pictures(&format, 2000, 2800));
    shelf.append(3, better);
    assert_eq!(all(&mut shelf).len(), 40);
}

#[test]
fn a_hole_that_was_left_out_can_be_filled_after_a_seek() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let mut shelf = Shelf::new(Lane::Picture);
    shelf.rewind(ms(0));
    shelf.append(1, pictures(&low, 0, 400));
    // What belongs in between could not be loaded.
    shelf.append(2, pictures(&low, 800, 1200));
    assert_eq!(shown(&all(&mut shelf)).len(), 20);
    // An output that lost its packets does not send the source anywhere.
    assert!(shelf.rewind(ms(200)));
    let around = [steps(200, 400, 40), steps(800, 1200, 40)].concat();
    assert_eq!(shown(&all(&mut shelf)), around);
    // A viewer who goes back does, and now it can come.
    shelf.keep(ms(0), ms(2000));
    assert!(shelf.rewind(ms(200)));
    assert_eq!(shown(&all(&mut shelf)), steps(200, 400, 40));
    shelf.append(3, pictures(&high, 400, 800));
    assert_eq!(shown(&all(&mut shelf)), steps(400, 1200, 40));
}

#[test]
fn an_output_goes_on_behind_a_hole_although_the_first_pictures_there_need_what_is_lost() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 400));
    shelf.append(2, group(&format, 1200, &[0, -2, -1, 3, 1, 2]));
    let around = [steps(0, 400, 40), steps(1200, 1360, 40)].concat();
    assert_eq!(shown(&all(&mut shelf)), around);
}

#[test]
fn a_decoder_is_on_its_way_before_the_place_is_here() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 800));
    let far = hidden_before(
        group(&format, 4_000, &[0, 3, 1, 2, 6, 4, 5, 9, 7, 8]),
        4_300,
    );
    assert!(!shelf.rewind(ms(4_300)));
    let mut given = Vec::new();
    for (some, count) in far.chunks(2).zip([2, 2, 2, 2, 2]) {
        shelf.append(2, some.to_vec());
        let now = all(&mut shelf);
        assert_eq!(now.len(), count);
        given.extend(now);
    }
    assert_eq!(times(&given), times(&far));
    assert_eq!(shown(&given), [4_280, 4_320, 4_360]);
    assert_eq!(given.iter().filter(|packet| packet.fresh).count(), 1);
    // What came for another place is of no use.
    assert!(!shelf.rewind(ms(9_000)));
    assert!(!shelf.has_more());
}

#[test]
fn a_skip_goes_on_with_what_is_behind_the_hole() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 4000, 6000));
    shelf.keep(ms(2000), ms(9000));
    assert!(!shelf.rewind(ms(2000)));
    shelf.append(2, pictures(&format, 2000, 2800));
    all(&mut shelf);
    assert!(!shelf.has_more());
    shelf.skip(ms(4100));
    let given = all(&mut shelf);
    assert!(given[0].key && given[0].fresh);
    assert_eq!(shown(&given), steps(4080, 6000, 40));
}

#[test]
fn a_rewind_to_somewhere_else_gives_nothing_until_its_media_comes() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 2000));
    assert!(!shelf.rewind(ms(5000)));
    assert_eq!(shelf.next(), None);
    shelf.append(2, hidden_before(pictures(&format, 4800, 5600), 5000));
    assert_eq!(shown(&all(&mut shelf)), steps(5000 - 40, 5600, 40)[1..]);
}

#[test]
fn sound_begins_with_a_little_that_only_settles_the_decoder() {
    let format = format(1, Lane::Sound);
    let mut shelf = filled(Lane::Sound, sounds(&format, 0, 2000));
    assert!(shelf.rewind(ms(1000)));
    let again = all(&mut shelf);
    let quiet = again.iter().take_while(|packet| !packet.shown).count();
    assert!((4..=6).contains(&quiet), "{quiet}");
    // The one at 987 lasts beyond the position.
    assert_eq!(shown(&again), steps(987, 2000, SOUND));
    assert!(again[0].fresh);
    // There is nothing in front of the beginning.
    assert!(shelf.rewind(ms(0)));
    assert!(shelf.next().is_some_and(|packet| packet.shown));
    // The last one is over at the end.
    let end = shelf.reaches(ms(0));
    assert!(shelf.rewind(end));
    assert_eq!(shown(&all(&mut shelf)), []);
}

#[test]
fn sound_and_pictures_can_start_a_moment_after_the_position() {
    let (picture, sound) = (format(1, Lane::Picture), format(2, Lane::Sound));
    let mut seen = filled(Lane::Picture, pictures(&picture, 80, 480));
    let mut heard = filled(Lane::Sound, sounds(&sound, 60, 480));
    assert!(seen.rewind(ms(0)) && heard.rewind(ms(0)));
    assert_eq!(shown(&all(&mut seen))[0], 80);
    assert_eq!(shown(&all(&mut heard))[0], 60);
    let mut late = filled(Lane::Picture, pictures(&picture, 400, 800));
    assert!(!late.rewind(ms(0)));
    // What was long over does not come back for that moment.
    late.append(2, pictures(&picture, 2000, 2400));
    assert!(late.rewind(ms(1950)));
    assert_eq!(shown(&all(&mut late)), steps(2000, 2400, 40));
}

/// The pictures that go on the screen as soon as they are decoded.
fn at_once(packets: &[Packet]) -> Vec<i64> {
    let at_once = packets.iter().filter(|packet| packet.at_once);
    at_once.map(|packet| millis(packet.present)).collect()
}

#[test]
fn the_picture_of_a_place_is_shown_at_once_if_none_gets_lost_by_that() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 1_200));
    // The pictures at 40 and 80 ms come after the one at 120 ms, which they refer to.
    for (to, expected) in [(0, vec![0]), (125, vec![120]), (40, vec![]), (90, vec![])] {
        assert!(shelf.rewind(ms(to)));
        let given = all(&mut shelf);
        assert_eq!(at_once(&given), expected, "{to}");
        assert!(given.iter().all(|packet| packet.shown || !packet.at_once));
    }
    // One that lasts a moment too long, as files round, is not the picture of the place.
    let mut rounded = group(&format, 0, &[0, 1, 2, 3]);
    rounded[1].duration = ms(PICTURE + 1);
    let mut shelf = filled(Lane::Picture, rounded);
    assert!(shelf.rewind(ms(80)));
    assert_eq!(at_once(&all(&mut shelf)), [80]);
    // Nothing comes before a first picture that is a moment late, but that is not true
    // for one that comes after a hole.
    for (start, expected) in [(21, vec![21]), (99, vec![99]), (400, vec![])] {
        let mut shelf = Shelf::new(Lane::Picture);
        shelf.rewind(ms(0));
        shelf.append(1, group(&format, start, &[0, 1, 2]));
        shelf.skip(ms(0));
        assert_eq!(at_once(&all(&mut shelf)), expected, "{start}");
    }
    let sound = testing::format(1, Lane::Sound);
    let mut shelf = filled(Lane::Sound, sounds(&sound, 0, 400));
    assert!(shelf.rewind(ms(0)));
    assert_eq!(at_once(&all(&mut shelf)), []);
}

#[test]
fn keeping_a_stretch_keeps_whole_groups() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 2000));
    all(&mut shelf);
    shelf.keep(ms(500), ms(900));
    assert_eq!(held(&shelf), [(400, 1200)]);
    assert_eq!(shelf.bytes(), 200);
    assert!(shelf.rewind(ms(500)));
    assert_eq!(shown(&all(&mut shelf)), steps(480, 1200, 40));
}

#[test]
fn a_download_goes_on_after_a_seek_with_what_the_decoder_needs_of_it() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 1000));
    let mut more = hidden_before(pictures(&format, 800, 1600), 1000);
    let rest = more.split_off(3);
    shelf.append(2, more);
    shelf.keep(ms(0), ms(1000));
    assert!(shelf.rewind(ms(500)));
    shelf.append(2, rest);
    let given = all(&mut shelf);
    // The decoder begins anew with the key picture that came before the seek.
    let begins = given.iter().filter(|packet| packet.fresh).cloned();
    assert_eq!(times(&begins.collect::<Vec<_>>()), [400, 800]);
    assert_eq!(shown(&given), steps(480, 1600, 40));
}

#[test]
fn the_key_picture_of_the_position_is_not_released() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 2000));
    let mut given = take(&mut shelf, 30);
    shelf.release(ms(1190));
    assert_eq!(held(&shelf), [(800, 2000)]);
    given.extend(all(&mut shelf));
    assert_eq!(shown(&given), steps(0, 2000, 40));
    assert!(shelf.rewind(ms(1190)));
    assert_eq!(shown(&all(&mut shelf))[0], 1160);
    // Time before all media releases nothing.
    shelf.release(ms(-5));
    assert_eq!(held(&shelf), [(800, 2000)]);
}

#[test]
fn a_release_does_not_say_where_the_viewer_is() {
    let format = format(1, Lane::Picture);
    for goes in [false, true] {
        // The viewer is at 2600, and chose another quality or went there.
        let mut shelf = Shelf::new(Lane::Picture);
        assert!(!goes || !shelf.rewind(ms(2600)));
        let mut packets = hidden_before(pictures(&format, 2400, 3200), 2600);
        let rest = packets.split_off(3);
        shelf.release(ms(1000));
        shelf.append(1, packets);
        assert_eq!(shown(&all(&mut shelf)), []);
        shelf.release(ms(1100));
        shelf.append(1, rest);
        assert_eq!(shown(&all(&mut shelf)), steps(2600, 3200, 40));
    }
}

#[test]
fn a_film_with_a_single_key_picture_does_not_stay_whole() {
    const SIZE: usize = 1024 * 1024;
    let format = format(1, Lane::Picture);
    let mut film = pictures(&format, 0, 60_000);
    for (number, packet) in film.iter_mut().enumerate() {
        packet.data.size = SIZE;
        packet.key = number == 0 || number == 1_200;
    }
    let second = film[1_200].present;
    let mut shelf = Shelf::new(Lane::Picture);
    let mut seen = Vec::new();
    for (packets, position) in film.chunks(10).zip((0..).step_by(400)) {
        shelf.append(1, packets.to_vec());
        seen.extend(take(&mut shelf, 7));
        shelf.release(ms(position - 1_000));
        assert!(shelf.bytes() < 120 * SIZE as u64, "{position}");
        // The output goes on with what is here, but nobody can go back to it.
        assert_eq!(shelf.reaches(ms(position)), ms(position + 400));
        let begins = if ms(position) < second { 0 } else { 48_000 };
        let over = (position - 1_000 - begins) / PICTURE;
        let expected = (over <= 64).then_some((begins, position + 400));
        if !(65..70).contains(&over) {
            assert_eq!(held(&shelf).last().copied(), expected, "{position}");
        }
        seen.extend(all(&mut shelf));
    }
    assert_eq!(times(&seen), times(&film));
    assert!(seen[1..].iter().all(|packet| packet.shown && !packet.fresh));
    // Without the key picture, everything has to come again.
    assert!(!shelf.rewind(ms(59_000)));
    assert!(!shelf.has_more());
    shelf.append(2, film[1_200..].to_vec());
    assert_eq!(all(&mut shelf).len(), 300);
}

#[test]
fn the_sound_that_settles_the_decoder_is_not_released() {
    let format = format(1, Lane::Sound);
    let mut shelf = filled(Lane::Sound, sounds(&format, 0, 2000));
    all(&mut shelf);
    shelf.release(ms(1000));
    let from = shelf.held()[0].0;
    assert!(from <= ms(900) && from > ms(850), "{from:?}");
    assert!(shelf.rewind(ms(1000)));
    assert!(all(&mut shelf).iter().take(4).all(|packet| !packet.shown));
}

#[test]
fn an_output_that_takes_nothing_does_not_keep_all_media() {
    let format = format(1, Lane::Picture);
    let mut shelf = Shelf::new(Lane::Picture);
    for at in 0..50 {
        shelf.append(
            at,
            pictures(&format, i64::from(at) * 400, i64::from(at + 1) * 400),
        );
        shelf.release(ms(i64::from(at) * 400));
    }
    assert!(shelf.bytes() <= 200);
    let given = all(&mut shelf);
    assert!(given[0].key && given[0].fresh);
}

#[test]
fn media_that_does_not_count_makes_room_and_is_not_shown_twice() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 800));
    let mut given = take(&mut shelf, 20);
    shelf.append(2, pictures(&format, 800, 1600));
    given.extend(take(&mut shelf, 13));
    shelf.forget(2);
    assert_eq!(held(&shelf), [(0, 800)]);
    assert!(!shelf.has_more());
    // The same packets again: the decoder goes on where it was.
    shelf.append(3, pictures(&format, 800, 1600));
    let rest = all(&mut shelf);
    assert!(rest.iter().all(|packet| !packet.fresh));
    given.extend(rest);
    assert_eq!(times(&given), times(&pictures(&format, 0, 1600)));
}

#[test]
fn newer_media_that_begins_before_what_the_decoder_had_is_decoded_anew() {
    let format = format(1, Lane::Picture);
    let mut shelf = filled(Lane::Picture, pictures(&format, 0, 800));
    let mut given = take(&mut shelf, 15);
    // It begins with a key picture that the decoder is behind.
    shelf.append(2, hidden_before(pictures(&format, 400, 1200), 600));
    let rest = all(&mut shelf);
    let again = rest.iter().filter(|packet| packet.fresh);
    assert_eq!(times(&again.cloned().collect::<Vec<_>>()), [400]);
    given.extend(rest);
    assert_eq!(shown(&given), steps(0, 1200, 40));
}

#[test]
fn other_media_after_some_that_does_not_count_is_decoded_from_its_key_picture() {
    let (low, high) = (format(1, Lane::Picture), format(2, Lane::Picture));
    let mut shelf = filled(Lane::Picture, pictures(&low, 0, 800));
    let mut given = take(&mut shelf, 14);
    shelf.forget(1);
    shelf.append(2, pictures(&high, 0, 800));
    let rest = all(&mut shelf);
    assert!(rest[0].fresh && rest[0].key);
    given.extend(rest);
    assert_eq!(shown(&given), steps(0, 800, 40));
}

#[test]
fn a_packet_without_a_length_lasts_until_the_next() {
    let format = format(1, Lane::Picture);
    let mut packets = pictures(&format, 0, 800);
    for packet in &mut packets {
        packet.duration = Time::ZERO;
    }
    let mut shelf = filled(Lane::Picture, packets);
    assert_eq!(held(&shelf), [(0, 800)]);
    assert_eq!(shelf.reaches(ms(0)), ms(800));
    assert_eq!(shown(&all(&mut shelf)), steps(0, 800, 40));
    assert!(shelf.rewind(ms(410)));
    assert_eq!(shown(&all(&mut shelf)), steps(400, 800, 40));
    // A single one is there, although nobody knows for how long.
    let mut one = filled(
        Lane::Picture,
        vec![packet(&format, ms(0), Time::ZERO, true)],
    );
    assert!(one.rewind(ms(0)) && one.next().is_some_and(|packet| packet.shown));
}

#[test]
fn media_that_comes_behind_later_media_finds_its_place_with_a_rewind() {
    for lane in Lane::ALL {
        let format = format(1, lane);
        let (length, count) = [(PICTURE, 50), (SOUND, 100)][lane as usize];
        let fill = |from, until| match lane {
            Lane::Picture => pictures(&format, from * length, until * length),
            Lane::Sound => sounds(&format, from * length, until * length),
        };
        // The first media came without its beginning, and the output has begun with the
        // second one already. Then the viewer goes back a little, so the first one comes
        // again, whole or in a better quality.
        let mut shelf = Shelf::new(lane);
        shelf.append(1, fill(20, count));
        shelf.append(2, fill(count, 2 * count));
        assert!(shelf.rewind(ms(20 * length)));
        let given = take(&mut shelf, count as usize - 15);
        assert!(given.last().unwrap().present > ms(count * length));
        shelf.append(3, fill(0, count));
        for from in [3, count / 2, count - 1, count, count + 3, count + 20] {
            assert!(shelf.rewind(ms(from * length)));
            let shown = shown(&all(&mut shelf));
            assert_eq!(shown, steps(from * length, 2 * count * length, length));
        }
    }
}

#[test]
fn media_that_comes_too_late_for_an_output_takes_nothing_away_from_it() {
    for lane in Lane::ALL {
        let format = format(1, lane);
        let length = [PICTURE, SOUND][lane as usize];
        let fill = |from, until| match lane {
            Lane::Picture => pictures(&format, from * length, until * length),
            Lane::Sound => sounds(&format, from * length, until * length),
        };
        // The viewer goes to a place right before some media. An output does not wait for
        // so little, so it is in the middle of that media when the rest arrives.
        let mut shelf = filled(lane, fill(20, 60));
        let to = 20 * length - 15;
        assert!(shelf.rewind(ms(to)));
        for count in [1, 5, 8, 15] {
            let mut given = take(&mut shelf, count);
            shelf.append(2, hidden_before(fill(0, 20), to));
            given.extend(all(&mut shelf));
            assert_eq!(shown(&given), steps(20 * length, 60 * length, length));
            // It is there for a viewer who goes back.
            assert!(shelf.rewind(ms(0)));
            assert_eq!(shown(&all(&mut shelf)), steps(0, 60 * length, length));
            shelf.forget(2);
            assert!(shelf.rewind(ms(to)));
        }
    }
}

#[test]
fn small_gaps_are_part_of_a_stretch() {
    let format = format(1, Lane::Sound);
    let mut shelf = filled(Lane::Sound, sounds(&format, 0, 210));
    shelf.append(2, sounds(&format, 250, 460));
    shelf.append(3, sounds(&format, 530, 740));
    assert_eq!(held(&shelf), [(0, 460), (530, 740)]);
    let given = all(&mut shelf);
    assert_eq!(given.len(), 30);
    // The decoder goes on across them.
    assert!(given[1..].iter().all(|packet| !packet.fresh));
}

#[test]
fn a_length_that_makes_no_sense_hides_nothing_that_comes_later() {
    let format = format(1, Lane::Sound);
    let mut first = sounds(&format, 0, 210);
    first[9].duration = ms(60_000);
    let mut shelf = filled(Lane::Sound, first);
    all(&mut shelf);
    shelf.append(2, sounds(&format, 310, 520));
    assert_eq!(shown(&all(&mut shelf)), steps(310, 520, SOUND));
}

#[test]
fn packets_share_the_download() {
    let format = format(1, Lane::Sound);
    let mut packets = sounds(&format, 0, 210);
    let whole = Arc::clone(&packets[0].data.whole);
    for packet in &mut packets {
        packet.data.whole = Arc::clone(&whole);
    }
    let mut shelf = filled(Lane::Sound, packets);
    let given = all(&mut shelf);
    assert!(
        given
            .iter()
            .all(|packet| Arc::ptr_eq(&packet.data.whole, &whole))
    );
    shelf.clear();
    drop(given);
    assert_eq!(Arc::strong_count(&whole), 1);
}

#[test]
fn whatever_a_file_says_nobody_gets_the_same_packets_without_end() {
    for seed in 1..4_000 {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(seed));
        let lane = Lane::ALL[(seed % 4 == 0) as usize];
        let formats = [format(1, lane), format(2, lane)];
        let mut shelf = Shelf::new(lane);
        let mut count = 0;
        for media in 0..=dice.roll(4) as u32 {
            let mut decode = dice.roll(1_000) as i64;
            let packets = (0..=dice.roll(12)).map(|at| {
                decode += [40, 40, 0, -40, 300][dice.roll(5) as usize];
                let present = decode + [0, 40, 80, -120, 900][dice.roll(5) as usize];
                let format = &formats[(dice.roll(9) == 0) as usize];
                let key = at == 0 || dice.roll(3) == 0;
                let lasts = ms([0, 40, 40, 500][dice.roll(4) as usize]);
                Packet {
                    decode: ms(decode),
                    fresh: dice.roll(9) == 0,
                    ..packet(format, ms(present), lasts, key)
                }
            });
            let packets: Vec<_> = packets.collect();
            count += packets.len();
            shelf.append(media, packets);
            match dice.roll(4) {
                0 => _ = shelf.rewind(ms(dice.roll(1_500) as i64)),
                1 => shelf.skip(ms(dice.roll(1_500) as i64)),
                2 => shelf.release(ms(dice.roll(1_500) as i64)),
                _ => {}
            }
            // A decoder can have to begin anew for a few of them.
            let most = 10 * count + 10;
            let given = take(&mut shelf, most);
            assert!(given.len() < most, "{seed} {lane:?} {:?}", times(&given));
        }
    }
}

#[test]
fn absurd_times_do_no_harm() {
    let format = format(1, Lane::Picture);
    let odd = [
        ms(i64::MIN),
        ms(-1),
        Time::ZERO,
        ms(1),
        ms(1 << 40),
        Time::MAX,
    ];
    for lane in Lane::ALL {
        let mut shelf = Shelf::new(lane);
        let mut media = 0;
        for &present in &odd {
            for &duration in &odd {
                media += 1;
                let key = media % 3 != 0;
                shelf.append(media, vec![packet(&format, present, duration, key)]);
                shelf.rewind(present);
                shelf.next();
                shelf.skip(duration);
                shelf.next();
                shelf.release(present);
                shelf.keep(present, duration);
                shelf.reaches(present);
                shelf.next_start(duration);
            }
        }
        assert!(all(&mut shelf).len() <= odd.len() * odd.len());
    }
}

/// The length of a segment and of a group of pictures.
const SEGMENT: i64 = 400;

/// A stream in two qualities.
struct Stream {
    lane: Lane,
    formats: [Arc<Format>; 2],
    /// Whether the last pictures of a group come behind the next key picture.
    open: [bool; 2],
    /// Whether the packets say how long they last.
    timed: bool,
    /// The factor of their sizes. The beginning of a group that takes too much goes.
    weight: usize,
    /// Segments that are missing in both.
    hole: Range<i64>,
}

impl Stream {
    fn length(&self) -> i64 {
        [PICTURE, SOUND][self.lane as usize]
    }

    /// Whether a viewer who is at a time sees or hears a packet.
    fn shows(packet: &Packet, from: i64) -> bool {
        packet.present + packet.duration > ms(from) || packet.present >= ms(from)
    }

    /// The packets of a segment in decoding order.
    fn segment(&self, quality: usize, at: i64) -> Vec<Packet> {
        let (format, from) = (&self.formats[quality], at * SEGMENT);
        let until = from + SEGMENT;
        // Nothing refers to pictures that are missing.
        let begins = at == 0 || self.hole.contains(&(at - 1));
        let mut packets = match self.lane {
            _ if self.hole.contains(&at) => Vec::new(),
            Lane::Picture if self.open[quality] && !begins => {
                open(format, from - SEGMENT, until).split_off(8)
            }
            Lane::Picture if self.open[quality] => open(format, from, until),
            Lane::Picture => pictures(format, from, until),
            // The packets of the two qualities do not begin together.
            Lane::Sound => {
                let shift = 7 * quality as i64;
                let first = (from - shift + SOUND - 1) / SOUND * SOUND + shift;
                sounds(format, first, until)
            }
        };
        let missing = 10 - packets.len() as i64;
        for (packet, number) in packets.iter_mut().zip(missing - 3..) {
            if self.lane == Lane::Picture {
                packet.decode = ms(from + number * PICTURE);
            }
            packet.data.size = (10 + (millis(packet.present) % 97) as usize) * self.weight;
            if !self.timed {
                packet.duration = Time::ZERO;
            }
        }
        packets
    }

    /// The pictures that a picture refers to.
    fn references(&self, quality: usize, present: i64) -> Vec<i64> {
        let place = present / PICTURE % 10;
        let places: &[i64] = match (place, self.open[quality]) {
            _ if self.lane == Lane::Sound => &[],
            (0, _) => &[],
            (3, _) => &[0],
            (6, _) => &[3],
            (7, true) => &[6],
            (8 | 9, true) => &[7, 10],
            (9, false) => &[6],
            (1 | 2, _) => &[0, 3],
            (4 | 5, _) => &[3, 6],
            _ => &[6, 9],
        };
        let start = present - place * PICTURE;
        places.iter().map(|at| start + at * PICTURE).collect()
    }
}

/// Where a source goes on: behind the last packet that it gave.
#[derive(Clone, Copy, Debug)]
struct Tail {
    quality: usize,
    /// The segment, and the number of the next packet in it.
    next: (i64, usize),
    /// Where that is by the list of the stream.
    edge: i64,
    /// What ends before this is there for the decoder only.
    from: i64,
    /// Pictures before this refer to some that nobody has.
    lead: i64,
    /// A decoder goes on from one packet to the next in the same run.
    run: usize,
}

/// Some packets of a download that is on its way.
struct Coming {
    media: u32,
    packets: Vec<Packet>,
    /// Where it begins by the list of the stream.
    begins: i64,
    /// Where the source goes on behind it.
    tail: Tail,
}

/// How things were before the newest download.
struct Before {
    tail: Option<Tail>,
    edge: i64,
    needed: BTreeMap<i64, usize>,
}

/// A source that does what those of the player do, in any order: it loads what follows in
/// pieces, gives some of it up, and seeks back and forth. And an output that takes some.
struct Viewing {
    dice: Dice,
    stream: Stream,
    /// A film goes on where the shelf ends, as one download. A stream loads segments in two
    /// qualities.
    film: bool,
    shelf: Shelf,
    media: u32,
    run: usize,
    quality: usize,
    /// Where the viewer went.
    goal: i64,
    /// Where the viewer is, or a little before.
    start: i64,
    /// What the source has to do is done until here.
    edge: i64,
    tail: Option<Tail>,
    coming: VecDeque<Coming>,
    before: Option<Before>,
    /// When everything is presented that the viewer has to get, and its run.
    needed: BTreeMap<i64, usize>,
    /// What came when the output was past it.
    late: BTreeSet<i64>,
    /// The last packet that the output has.
    last: Option<Packet>,
    /// When everything is presented that the decoder has since it began.
    decoded: BTreeSet<i64>,
    shown: BTreeSet<i64>,
    /// The picture that went on the screen before the clock ran.
    at_once: Option<i64>,
}

impl Viewing {
    fn new(seed: u64) -> Self {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let lane = Lane::ALL[dice.roll(2) as usize];
        let mut coin = || dice.roll(3) == 0;
        let (open, film) = ([coin(), coin()], coin());
        let timed = film || !coin();
        let weight = if coin() { 1 << 18 } else { 1 };
        let from = 2 + dice.roll(30) as i64;
        let hole = from..from + dice.roll(4) as i64;
        Self {
            dice,
            stream: Stream {
                lane,
                formats: [format(1, lane), format(2, lane)],
                open,
                timed,
                weight,
                hole,
            },
            film,
            shelf: Shelf::new(lane),
            media: 0,
            run: 0,
            quality: 0,
            goal: 0,
            start: 0,
            edge: 0,
            tail: None,
            coming: VecDeque::new(),
            before: None,
            needed: BTreeMap::new(),
            late: BTreeSet::new(),
            last: None,
            decoded: BTreeSet::new(),
            shown: BTreeSet::new(),
            at_once: None,
        }
    }

    fn roll(&mut self, sides: i64) -> i64 {
        self.dice.roll(sides as u64) as i64
    }

    fn act(&mut self) {
        match self.roll(16) {
            0..=2 if self.coming.is_empty() => self.load(),
            0..=5 => self.receive(),
            6 => self.seek(),
            7 => self.forget(),
            8 => self.release(),
            9 => self.skip(),
            10 | 11 => self.check(),
            12 if self.roll(4) == 0 => self.lose(),
            12 if self.roll(4) == 0 => self.replace(),
            _ => {
                let count = self.roll(40);
                self.take(count);
            }
        }
        let items = self.shelf.parts.iter().flat_map(|part| &part.items);
        let bytes: u64 = items.map(|item| size(&item.packet)).sum();
        assert_eq!(self.shelf.bytes(), bytes);
    }

    /// The next segment to load. One that lacks less than a hole counts as complete.
    fn segment(&self) -> i64 {
        let next = (self.edge + 100) / SEGMENT;
        if self.stream.hole.contains(&next) {
            self.stream.hole.end
        } else {
            next
        }
    }

    /// Begin a download of what follows.
    fn load(&mut self) {
        let other = !self.film && self.roll(4) == 0;
        self.quality = if other {
            1 - self.quality
        } else {
            self.quality
        };
        let quality = self.quality;
        // The source goes on behind its last packet, unless other media is there.
        let last = self.tail.filter(|tail| tail.quality == quality);
        let goes_on = |tail: &Tail| (tail.edge..=tail.edge + 100).contains(&self.edge);
        let tail = last.filter(goes_on);
        // The next segment can overlap what is here.
        let from = self.edge - if other { 200 * self.roll(3) } else { 0 };
        let from = tail.map_or(from.max(self.goal), |tail| tail.from);
        let early = if other || self.film { self.roll(2) } else { 0 };
        let first = (from / SEGMENT).min(self.segment()) - early;
        let next = tail.map_or((first.max(0), 0), |tail| tail.next);
        let until = next.0.max(self.segment()) + 1 + self.roll(3);
        self.run += 1;
        let run = tail.map_or(self.run, |tail| tail.run);
        let quiet = self.film || self.stream.lane == Lane::Picture;
        let mut packets = Vec::new();
        for at in next.0..until {
            for (number, mut packet) in self.stream.segment(quality, at).into_iter().enumerate() {
                packet.shown = Stream::shows(&packet, from);
                packet.data.offset = run;
                if (at, number) >= next && (packet.shown || quiet) {
                    packets.push(((at, number + 1), packet));
                }
            }
        }
        let Some((_, first)) = packets.first_mut() else {
            return;
        };
        let back = last.map_or(self.tail.is_none(), |last| next < last.next);
        first.fresh = tail.is_none() && back && !self.film;
        let lead = tail.map_or(millis(first.present), |tail| tail.lead);
        // With low latency, each piece is a download of its own.
        let low = !self.film && self.roll(4) == 0;
        let same = self.film && tail.is_some();
        let mut media = self.media + u32::from(!same);
        let mut begins = tail.map_or(from, |tail| tail.edge);
        while !packets.is_empty() {
            let count = match self.roll(3) {
                0 => packets.len(),
                _ => 1 + self.roll(packets.len() as i64) as usize,
            };
            let rest = packets.split_off(count);
            let (last, packet) = packets.last().unwrap();
            let edge = match self.stream.lane {
                _ if rest.is_empty() => until * SEGMENT,
                Lane::Picture => last.0 * SEGMENT + last.1 as i64 * PICTURE,
                Lane::Sound => millis(packet.present) + SOUND,
            };
            let whole = self.stream.segment(quality, last.0).len() == last.1;
            let next = if whole { (last.0 + 1, 0) } else { *last };
            self.coming.push_back(Coming {
                media,
                packets: packets.into_iter().map(|(_, packet)| packet).collect(),
                begins,
                tail: Tail {
                    quality,
                    next,
                    edge,
                    from,
                    lead,
                    run,
                },
            });
            if low {
                (media, begins) = (media + 1, edge);
            }
            packets = rest;
        }
        self.receive();
    }

    /// Some more of the download arrives.
    fn receive(&mut self) {
        let Some(coming) = self.coming.pop_front() else {
            return;
        };
        let Coming {
            media,
            packets,
            begins,
            tail,
        } = coming;
        let length = self.stream.length();
        if media != self.media {
            self.media = media;
            let (tail, edge) = (self.tail, self.edge.min(begins));
            let needed = self.needed.clone();
            // A film never gives anything up.
            self.before = (!self.film).then_some(Before { tail, edge, needed });
        }
        // The new ones count from the first one that is shown to the last. Nobody can
        // decode those in front of the first key picture of a run.
        let shown = packets.iter().filter(|packet| packet.shown);
        let shown = shown.map(|packet| millis(packet.present));
        let shown: BTreeSet<_> = shown.filter(|present| *present >= tail.lead).collect();
        if let (Some(&first), Some(last)) = (shown.first(), shown.last()) {
            // It fills holes between its pieces itself, and pictures that are presented
            // before its last one can still come.
            let before = self.tail.filter(|before| before.run == tail.run);
            let from = before.map_or(first, |before| first.min(before.edge - 3 * length));
            // What it takes the place of is gone, even if it is forgotten.
            let under = from..last + length;
            let before = self.before.iter_mut().map(|before| &mut before.needed);
            for needed in before.chain([&mut self.needed]) {
                let stays = |present| !under.contains(&(present + length / 2));
                needed.retain(|present, run| *run == tail.run || stays(*present));
            }
        }
        let passed = self.shown.last().copied().unwrap_or(i64::MIN);
        for packet in packets.iter().filter(|packet| packet.shown) {
            let present = millis(packet.present);
            // The decoder can go on to it, if it did not begin behind it.
            let last = self.last.as_ref();
            let last = last.filter(|last| last.data.offset == packet.data.offset);
            let in_time = last.is_some_and(|last| last.decode < packet.decode);
            let begun = self.decoded.first().is_some_and(|first| *first <= present);
            if present < passed && !(in_time && begun) {
                self.late.insert(present);
            }
        }
        self.needed
            .extend(shown.into_iter().map(|present| (present, tail.run)));
        self.shelf.append(media, packets);
        (self.tail, self.edge) = (Some(tail), tail.edge);
        if !self.film {
            self.follow();
        }
    }

    /// The source leaves out what is here.
    fn follow(&mut self) {
        let held = self.shelf.held();
        let held: Vec<_> = held
            .iter()
            .map(|held| (millis(held.0), millis(held.1)))
            .collect();
        let Range { start, end } = self.stream.hole;
        let hole = start * SEGMENT - 100..end * SEGMENT;
        loop {
            let next = if self.film {
                let is_hole = start < end && hole.contains(&self.edge);
                let edge = if is_hole { hole.end } else { self.edge };
                let near = |held: &&(i64, i64)| held.0 <= edge + 100 && self.edge < held.1;
                held.iter().find(near).map(|held| held.1)
            } else {
                let start = self.segment() * SEGMENT;
                let end = start + SEGMENT;
                let covers = |held: &&(i64, i64)| held.0 <= start + 100 && end - 100 <= held.1;
                held.iter().find(covers).map(|_| end)
            };
            let Some(next) = next.filter(|next| *next > self.edge) else {
                return;
            };
            self.edge = next;
        }
    }

    /// The newest download fails, so the source fills the same time again.
    fn forget(&mut self) {
        let Some(Before { tail, edge, needed }) = self.before.take() else {
            return;
        };
        self.coming.clear();
        self.shelf.forget(self.media);
        let again = self.visible(None);
        // What was under it can be too late now, and so can the end of what was there when
        // the viewer came.
        let passed = self.shown.last().copied().unwrap_or(i64::MIN);
        let begun = needed.range(..passed.min(self.start));
        let late = again.range(..passed).chain(begun);
        self.late.extend(late.map(|late| *late.0));
        self.needed = needed;
        self.needed.extend(again);
        if self.stream.lane == Lane::Picture {
            // Pictures in front of a key picture went with the group before it.
            let here: BTreeSet<_> = self.needed.keys().copied().collect();
            let before = |present: i64| present / SEGMENT * SEGMENT + 7 * PICTURE;
            let stays =
                |present: i64| present <= before(present) || here.contains(&before(present));
            self.needed.retain(|present, _| stays(*present));
        }
        (self.tail, self.edge) = (tail, edge);
        self.follow();
    }

    fn seek(&mut self) {
        let held = self.shelf.held();
        let to = match self.roll(3) {
            // Right in front of what is here, or at its beginning.
            0 if !held.is_empty() => {
                let at = self.roll(held.len() as i64) as usize;
                (millis(held[at].0) - self.roll(90)).max(0)
            }
            _ => self.roll(12_000),
        };
        self.go(to);
    }

    fn go(&mut self, to: i64) {
        // A stream gives up what is on its way.
        if !self.coming.is_empty() {
            self.forget();
        }
        let held = self.shelf.held();
        let is_here = held.iter().any(|held| (held.0..held.1).contains(&ms(to)));
        match self.roll(4) {
            _ if self.film && !is_here => self.shelf.clear(),
            0 => self.shelf.clear(),
            1 => {}
            _ => self.shelf.keep(ms(to - 3000), ms(to + 4000)),
        }
        self.shelf.rewind(ms(to));
        self.begin(to);
        let edge = std::mem::replace(&mut self.edge, to);
        (self.goal, self.before) = (to, None);
        self.follow();
        // A film goes on if it was at the end of what is here, and shows all of it.
        let tail = self.tail.take().filter(|_| self.film && self.edge > to);
        if let Some(mut tail) = tail.filter(|_| edge <= self.edge) {
            tail.from = tail.from.min(to);
            for coming in &mut self.coming {
                coming.tail.from = tail.from;
                for packet in &mut coming.packets {
                    packet.shown = Stream::shows(packet, tail.from);
                }
            }
            (self.tail, self.edge) = (Some(tail), edge);
        } else {
            self.coming.clear();
        }
    }

    /// The output loses what it has. The source hears nothing of it if the place is here.
    fn lose(&mut self) {
        if !self.shelf.rewind(ms(self.start)) {
            return self.go(self.start);
        }
        self.begin(self.start);
        // If only the newest download still has the place of the viewer, or the group in
        // which the source goes on, it does not fail. The engine would have to seek.
        let needed = self.visible(Some(self.media));
        let length = self.stream.length();
        let until = needed.keys().fold(self.start, |until, present| {
            let is_near = *present <= until + 100;
            if is_near {
                until.max(present + length)
            } else {
                until
            }
        });
        let goes_on = |tail: Tail| needed.values().any(|run| *run == tail.run);
        let whole = |before: &Before| until + 100 >= before.edge && before.tail.is_none_or(goes_on);
        let before = self.before.take().filter(whole);
        self.before = before.map(|before| Before { needed, ..before });
    }

    /// The output is empty, and the viewer is at this place.
    fn begin(&mut self, start: i64) {
        self.start = start;
        self.needed = self.visible(None);
        // A group that takes too much can lack its beginning. Then nobody can decode the
        // pictures in front of the next one.
        let coming = self.coming.iter_mut().map(|coming| &mut coming.tail);
        for tail in coming
            .chain(&mut self.tail)
            .filter(|_| self.stream.weight > 1)
        {
            let first = self.needed.iter().find(|needed| *needed.1 == tail.run);
            tail.lead = first.map_or(tail.lead, |first| tail.lead.max(*first.0));
        }
        self.pass(start);
        self.late.clear();
        self.shown.clear();
        self.decoded.clear();
        (self.last, self.at_once) = (None, None);
    }

    /// Another track comes in place of this one.
    fn replace(&mut self) {
        self.shelf.clear();
        self.coming.clear();
        (self.tail, self.before) = (None, None);
        let position = self.shown.last().map_or(self.start, |last| last - 100);
        self.goal = position.max(self.start);
        self.edge = self.goal;
        self.begin(self.goal);
    }

    /// The viewer went on until a little before what the output has. One that nobody sees
    /// takes nothing meanwhile.
    fn release(&mut self) {
        let mut to = self.shown.last().map_or(0, |last| last - 200);
        let hidden = self.roll(3) == 0;
        if hidden {
            to = self.start + self.roll(self.reach() - self.start + 1);
        }
        // The engine waits much longer. No download fails that began so long ago, and the
        // beginning of the group in which the source goes on is still here.
        let tail = self.before.as_ref().and_then(|before| before.tail);
        let is_early = tail.is_some_and(|tail| tail.next.0 * SEGMENT < to);
        if hidden || is_early || self.stream.weight > 1 {
            self.before = None;
        }
        self.pass(to);
        self.shelf.release(ms(self.start));
    }

    /// The clock comes to a hole that the source does not fill, and leaves it out.
    fn skip(&mut self) {
        self.take(i64::MAX);
        // There can be one that ends later in the other lane.
        let later = self.roll(3) * 50;
        let next = self.shelf.next_start(ms(self.reach()));
        let to = next.map_or(i64::MAX, |next| millis(next) + later);
        if to <= self.edge {
            self.shelf.skip(ms(to));
            self.pass(to);
        }
    }

    /// The viewer does not need what is over at a time.
    fn pass(&mut self, at: i64) {
        self.start = self.start.max(at);
        let (start, length) = (self.start, self.stream.length());
        self.needed.retain(|present, _| present + length > start);
    }

    fn take(&mut self, count: i64) {
        for number in 0..count {
            assert!(number < 10_000, "there is no end");
            let more = self.shelf.has_more();
            let next = self.shelf.next();
            assert_eq!(more, next.is_some());
            let Some(packet) = next else {
                break;
            };
            self.hear(packet);
        }
    }

    /// The output gets a packet.
    fn hear(&mut self, packet: Packet) {
        let (present, number) = (millis(packet.present), packet.format.number);
        if packet.fresh {
            assert!(packet.key, "{present}");
            self.decoded.clear();
        } else {
            let last = self.last.as_ref().expect("a decoder begins anew");
            assert_eq!(last.format.number, number, "{present}");
            assert!(last.decode < packet.decode, "back to {present}");
        }
        for reference in self.stream.references(number as usize - 1, present) {
            assert!(
                self.decoded.contains(&reference),
                "{present} needs {reference}"
            );
        }
        self.decoded.insert(present);
        if packet.shown {
            let again = self.shown.contains(&present);
            assert!(
                !again && !(self.stream.timed && self.has_shown(present)),
                "{present} twice"
            );
            let last = self.shown.last().copied();
            let back = if self.stream.lane == Lane::Picture {
                2 * PICTURE
            } else {
                0
            };
            assert!(
                last.is_none_or(|last| present >= last - back),
                "{last:?} {present}"
            );
            let end = last.map_or(self.start, |last| last + self.stream.length());
            assert!(
                !self.fills(end.max(self.start), present),
                "nobody waits for {present}"
            );
            assert!(self.at_once.is_none_or(|first| first < present));
            if packet.at_once {
                assert!(self.shown.is_empty());
                self.at_once = Some(present);
            }
            self.shown.insert(present);
        }
        self.last = Some(packet);
    }

    /// Whether the source will still give what is between two times.
    fn fills(&self, from: i64, until: i64) -> bool {
        let from = from.max(self.edge);
        let Range { start, end } = self.stream.hole;
        let missing = until.min(end * SEGMENT) - from.max(start * SEGMENT);
        // Pictures from the end of a group belong to the next segment.
        until - from - missing.max(0) > 100 + 2 * PICTURE
    }

    /// What the shelf still has for the viewer, besides what one download brought.
    fn visible(&self, besides: Option<u32>) -> BTreeMap<i64, usize> {
        let seen = self.shelf.seen.iter().map(|place| self.shelf.item(*place));
        let shown = seen.filter(|item| item.packet.shown && Some(item.media) != besides);
        let shown = shown.map(|item| &item.packet);
        shown
            .map(|packet| (millis(packet.present), packet.data.offset))
            .collect()
    }

    /// Whether something was shown in the middle of what is presented at a time. Without
    /// lengths, nobody knows where that is.
    fn has_shown(&self, present: i64) -> bool {
        let length = self.stream.length();
        let covers = |at: i64| {
            let last = self.shown.range(..=at).next_back();
            last.is_some_and(|last| at < last + length)
        };
        covers(present + length / 2) || !self.stream.timed && covers(present)
    }

    /// Where the clock stops for want of media. It runs across a small hole.
    fn reach(&self) -> i64 {
        let mut at = self.start;
        loop {
            at = millis(self.shelf.reaches(ms(at)));
            match self.shelf.next_start(ms(at)).map(millis) {
                Some(next) if next <= at + 100 => at = next,
                _ => return at,
            }
        }
    }

    /// Nothing is missing from the position to where the clock stops.
    fn check(&mut self) {
        self.take(i64::MAX);
        let length = self.stream.length();
        let (mut until, mut joined) = (self.start, self.start);
        let mut needed = self.needed.keys().peekable();
        while let Some(&present) = needed.next() {
            let end = needed
                .peek()
                .map_or(i64::MAX, |next| **next)
                .min(present + length);
            // Files round their times.
            if end <= self.start + 2 {
                continue;
            }
            let shown = self.has_shown(present);
            if present > until + 100 && !shown {
                break;
            }
            assert!(
                shown || self.late.contains(&present),
                "{present} is missing"
            );
            if present <= joined + 40 || joined == self.start && present <= joined + 100 {
                joined = joined.max(present + length);
            }
            until = until.max(present + length);
        }
        let reach = self.reach();
        assert!(reach + length >= joined, "{reach} {joined}");
        // The clock runs until there without a stop. What is only there for the decoder can
        // go on behind the last one, if nobody fills the hole in between. Without lengths,
        // a picture lasts until the next one, and the end of the last one is a guess.
        let (lasts, guess) = if self.stream.timed {
            (0, 0)
        } else {
            (1000, PICTURE)
        };
        let mut until = self.start;
        for present in self
            .shown
            .union(&self.late)
            .filter(|present| **present < reach)
        {
            assert!(*present <= until + 100 + lasts, "nothing behind {until}");
            until = until.max(present + length);
        }
        assert!(until + 100 + guess >= reach, "{until} {reach}");
        // Nobody fills what is missing in front of the place where the source is.
        let next = self.shelf.next_start(ms(reach)).map_or(i64::MAX, millis);
        let missing = next.min(self.edge) - reach;
        let Range { start, end } = self.stream.hole;
        let hole = next.min(end * SEGMENT) - reach.max(start * SEGMENT);
        assert!(
            missing - hole.max(0) <= 100 + 3 * PICTURE,
            "stops at {reach}, not {next}"
        );
    }
}

#[test]
fn an_output_gets_all_that_it_needs_and_nothing_twice() {
    // The last ones have orders of events that hardly any other has.
    let rare = [
        1_441, 2_215, 2_275, 2_595, 3_890, 9_742, 11_130, 21_518, 43_819,
    ];
    let rare = rare.into_iter().map(|seed| (seed, 60));
    let long = [1_459, 3_239, 9_805, 28_431, 49_154]
        .into_iter()
        .map(|seed| (seed, 400));
    for (seed, steps) in (1..1_400).map(|seed| (seed, 60)).chain(rare).chain(long) {
        println!("seed {seed}");
        let mut viewing = Viewing::new(seed);
        for _ in 0..steps {
            viewing.act();
        }
    }
}
