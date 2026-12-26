//! Segments of a transport stream that go to the outputs while they arrive.

use super::clip::{Shape, transport, uneven};
use crate::playback::{
    Lane, News, Packet, Response, index,
    source::{Act, Feed, Input, Outbox},
    stream::Stream,
    testing::Dice,
    unpack::{Past, unpack},
};
use std::time::Duration;
use xvp_core::{file::Kind, fragment::Header, time::Time};

const FILM: &[u8] = include_bytes!("../../../../xvp-core/tests/damaged/samples/broadcast.ts");

/// What the outputs got.
#[derive(Default)]
struct Got {
    packets: [Vec<Packet>; 2],
    /// How much of the segment was here when the first of it came.
    after: Option<usize>,
    /// The output by which a viewer chooses the quality.
    chosen: Option<Lane>,
}

impl Got {
    fn take(&mut self, out: &mut Outbox, here: usize) -> Vec<Act> {
        let mut others = Vec::new();
        while let Some(act) = out.next() {
            match act {
                Act::Append { lane, packets, .. } => {
                    self.after.get_or_insert(here);
                    self.packets[index(lane)].extend(packets);
                }
                Act::Tell(News::Chosen { lane, .. }) => {
                    self.chosen.get_or_insert(lane);
                }
                act => others.push(act),
            }
        }
        others
    }
}

/// Play a list with one segment, which arrives in pieces of these sizes.
fn arrive(film: &[u8], mut size: impl FnMut() -> usize) -> Got {
    let mut now = Duration::from_secs(1);
    let mut stream = Stream::new("https://a.test/main.m3u8", Time::ZERO, &[], false);
    let (mut out, mut got) = (Outbox::default(), Got::default());
    stream.handle(Input::Play, now, &mut out);
    stream.handle(Input::Tick, now, &mut out);
    let list = "#EXTM3U\n#EXT-X-TARGETDURATION:60\n#EXTINF:60,\n0.ts\n#EXT-X-ENDLIST\n";
    loop {
        let acts = got.take(&mut out, 0);
        if acts.is_empty() {
            return got;
        }
        for act in acts {
            let fetch = match act {
                Act::Fetch(fetch) => fetch,
                Act::Inspect(formats) => {
                    let answers = &vec![true; formats.len()];
                    stream.handle(Input::Inspected(answers), now, &mut out);
                    continue;
                }
                Act::Fail(error) => panic!("{error:?}"),
                _ => continue,
            };
            let is_list = fetch.address.ends_with(".m3u8");
            let body = if is_list { list.as_bytes() } else { film };
            let (id, response) = (
                fetch.id,
                Response {
                    status: 200,
                    length: Some(body.len() as u64),
                    address: &fetch.address,
                    ..Response::default()
                },
            );
            stream.handle(Input::Responded { id, response }, now, &mut out);
            let mut here = 0;
            while here < body.len() {
                let bytes = &body[here..(here + size()).min(body.len())];
                here += bytes.len();
                now += Duration::from_millis(1);
                stream.handle(Input::Received { id, bytes }, now, &mut out);
                if !is_list {
                    got.take(&mut out, here);
                }
            }
            stream.handle(Input::Finished(id), now, &mut out);
        }
    }
}

/// The bytes of the samples for an output, when to decode and to show them after the first
/// moment, and how long, if all of the film is converted at once.
fn whole(film: &[u8], lane: Lane) -> Vec<(Vec<u8>, Time, Time, bool)> {
    let whole = unpack(film.to_vec(), None, &Past::default()).unwrap();
    let origin = whole.origin.unwrap();
    let mut all = Vec::new();
    for media in std::iter::once(whole.bytes).chain(whole.more) {
        let header = Header::read(&media).unwrap();
        let kind = [Kind::Video, Kind::Audio][index(lane)];
        for sample in header.samples(&media).unwrap() {
            if header.tracks()[sample.track].kind == kind {
                let bytes = media[sample.offset..sample.offset + sample.size].to_vec();
                let (decode, present) = (sample.decode - origin, sample.present - origin);
                all.push((bytes, decode, present, sample.key));
            }
        }
    }
    all
}

fn assert_same(got: &Got, film: &[u8]) {
    for lane in Lane::ALL {
        let whole = whole(film, lane);
        let packets = &got.packets[index(lane)];
        assert_eq!(packets.len(), whole.len(), "{lane:?}");
        for (at, (packet, (bytes, decode, present, key))) in packets.iter().zip(whole).enumerate() {
            assert_eq!(packet.data.bytes(), Some(&bytes[..]), "{lane:?} {at}");
            // Sound begins with a sample, and that is not where a tick of the stream is.
            let near = |one: Time, other| one.is_near(other, Time::from_micros(200));
            assert!(
                near(packet.decode, decode),
                "{lane:?} {at}: {:?} {decode:?}",
                packet.decode
            );
            assert!(near(packet.present, present), "{lane:?} {at}");
            assert_eq!((packet.key, packet.fresh), (key, at == 0), "{lane:?} {at}");
            assert_eq!(
                packet.format.number, packets[0].format.number,
                "{lane:?} {at}"
            );
        }
    }
}

/// A film from one moment of the clock to another, in milliseconds.
fn film(from: i64, until: i64) -> Vec<u8> {
    let shape = Shape {
        pictures: Some(5_000),
        sound: true,
        captions: false,
        mark: 0,
    };
    transport(shape, from, until)
}

#[test]
fn a_segment_is_the_same_however_it_arrives() {
    let mut dice = Dice(4_711);
    for film in [FILM, &film(10_000, 16_000)] {
        assert_same(&arrive(film, || film.len()), film);
        for _ in 0..20 {
            let most = [200, 2_000, 20_000][dice.roll(3) as usize];
            let got = arrive(film, || 1 + dice.roll(most) as usize);
            assert_same(&got, film);
        }
    }
}

#[test]
fn a_segment_begins_with_its_first_moments() {
    let film = film(10_000, 16_000);
    let got = arrive(&film, || 1_000);
    assert!(got.after.unwrap() < film.len() / 20, "{:?}", got.after);
}

#[test]
fn a_clock_that_begins_anew_within_a_segment_changes_nothing() {
    let round = (1_i64 << 33) / 90;
    for before in [200, 1_000, 5_000] {
        let film = film(round - before, round - before + 6_000);
        assert_same(&arrive(&film, || 1_000), &film);
        // The sound begins after that.
        let is_sound = |packet: &&[u8]| packet[1] & 31 == 1 && packet[2] == 1;
        let packets = film.chunks(188);
        let sound = packets.clone().filter(is_sound).count();
        let share = before as f64 / 6_000. + 0.05;
        let mut early = (sound as f64 * share) as usize;
        let film: Vec<_> = packets
            .filter(|packet| {
                let drop = is_sound(packet) && early > 0;
                early -= usize::from(drop);
                !drop
            })
            .collect();
        let film = film.concat();
        assert_same(&arrive(&film, || 1_000), &film);
    }
}

#[test]
fn pictures_can_last_for_any_time() {
    let shape = Shape {
        pictures: Some(5_000),
        sound: false,
        captions: false,
        mark: 0,
    };
    let mut dice = Dice(815);
    for _ in 0..20 {
        let lengths: Vec<_> = (0..150).map(|_| 900 + dice.roll(9_000) as i64).collect();
        let film = uneven(shape, &lengths);
        assert_same(&arrive(&film, || 1_000), &film);
    }
}

#[test]
fn a_gap_behind_the_last_part_repeats_nothing() {
    let film = [film(10_000, 14_000), film(14_500, 14_540)].concat();
    assert_same(&arrive(&film, || 1_000), &film);
}

#[test]
fn the_first_part_of_a_radio_program_tells_that_it_has_no_pictures() {
    let shape = Shape {
        pictures: None,
        sound: true,
        captions: false,
        mark: 0,
    };
    let film = transport(shape, 10_000, 16_000);
    let got = arrive(&film, || 1_000);
    assert!(got.after.unwrap() < film.len() / 10, "{:?}", got.after);
    assert_eq!(got.chosen, Some(Lane::Sound));
    assert_same(&got, &film);
}
