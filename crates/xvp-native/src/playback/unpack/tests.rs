use super::*;
use crate::playback::{
    testing::Dice,
    tests::clip::{self, Shape, piece, transport},
};

const BOTH: Shape = Shape {
    pictures: Some(400),
    sound: true,
    captions: false,
    mark: 1,
};

fn ms(milliseconds: i64) -> Time {
    Time::from_millis(milliseconds)
}

fn place(from: i64) -> Placement {
    Placement {
        quality: 0,
        recording: 1,
        shift: ms(-10_000),
        from: ms(from),
        last: false,
    }
}

struct Bench {
    setup: Setup,
    tails: [Option<Tail>; 2],
}

impl Bench {
    fn new(shape: Shape) -> Self {
        Self::with(&clip::setup(shape))
    }

    fn with(setup: &[u8]) -> Self {
        let header = Header::read(setup).unwrap();
        Self {
            setup: Formats::default().setup(header, &mut Outbox::default()),
            tails: [None; 2],
        }
    }

    /// The packets for both outputs of a stretch of the media, in milliseconds.
    fn take(&mut self, media: Vec<u8>, at: Placement) -> [Vec<Packet>; 2] {
        let samples = self.setup.header.samples(&media).unwrap();
        let media = Arc::new(media);
        let mut tails = self.tails.iter_mut();
        Lane::ALL.map(|lane| {
            let tail = tails.next().unwrap();
            packets(lane, &self.setup, &media, &samples, at, tail)
        })
    }
}

fn fresh(packets: &[Packet]) -> Vec<Time> {
    let fresh = packets.iter().filter(|packet| packet.fresh);
    fresh.map(|packet| packet.present).collect()
}

#[test]
fn a_segment_with_both_is_taken_apart() {
    let mut bench = Bench::new(BOTH);
    let [pictures, sound] = bench.take(piece(BOTH, 10_000, 12_000, true), place(0));
    assert_eq!((pictures.len(), sound.len()), (50, 94));
    for packet in pictures.iter().chain(&sound) {
        let label = clip::read(packet.data.bytes().unwrap());
        assert!((label.at - ms(10_000)).is_near(packet.present, ms(1)));
        assert!(packet.shown);
    }
    assert_ne!(pictures[0].format.number, sound[0].format.number);
    assert_eq!((fresh(&pictures).len(), fresh(&sound).len()), (1, 1));
}

#[test]
fn the_decoders_begin_anew_only_when_they_have_to() {
    let mut bench = Bench::new(BOTH);
    bench.take(piece(BOTH, 10_000, 12_000, true), place(0));
    let next = bench.take(piece(BOTH, 12_000, 14_000, true), place(2_000));
    assert!(next.iter().all(|packets| fresh(packets).is_empty()));
    // Another recording, although its time goes on.
    let other = Placement {
        recording: 2,
        shift: ms(-26_000),
        ..place(4_000)
    };
    let next = bench.take(piece(BOTH, 30_000, 32_000, true), other);
    assert!(next.iter().all(|packets| fresh(packets).len() == 1));
    // Another quality goes on in the same recording.
    let better = Placement {
        quality: 1,
        from: ms(6_000),
        ..other
    };
    let next = bench.take(piece(BOTH, 32_000, 34_000, true), better);
    assert!(next.iter().all(|packets| fresh(packets).is_empty()));
    // It goes back, so the decoder has to begin again.
    let again = Placement {
        quality: 0,
        from: ms(6_000),
        ..other
    };
    let [pictures, _] = bench.take(piece(BOTH, 32_000, 34_000, true), again);
    assert_eq!(fresh(&pictures), [ms(6_000)]);
}

#[test]
fn what_is_before_the_place_is_for_the_decoder_only() {
    let mut bench = Bench::new(BOTH);
    let [pictures, sound] = bench.take(piece(BOTH, 10_000, 12_000, true), place(1_000));
    assert!(pictures[0].key && !pictures[0].shown);
    let shown = pictures.iter().find(|packet| packet.shown).unwrap();
    assert_eq!(shown.present, ms(1_000));
    // Of the sound, the block that lasts until then is the first one to hear.
    assert!(sound[0].fresh && !sound[0].shown);
    let heard = sound.iter().find(|packet| packet.shown).unwrap();
    assert!(heard.present > ms(970) && heard.present <= ms(1_000));
}

#[test]
fn pictures_begin_with_the_last_key_picture_before_the_place() {
    let shape = Shape {
        sound: false,
        ..BOTH
    };
    let mut media = piece(shape, 10_000, 12_000, true);
    media.extend(piece(shape, 12_000, 14_000, true));
    let [pictures, _] = Bench::new(shape).take(media.clone(), place(2_500));
    assert_eq!(pictures[0].present, ms(2_000));
    assert!(pictures[0].fresh);
    // Before the first one there is none.
    let [pictures, _] = Bench::new(shape).take(media, place(-5_000));
    assert_eq!(pictures.len(), 100);
}

#[test]
fn a_segment_goes_on_behind_what_the_output_has_of_it() {
    let mut bench = Bench::new(BOTH);
    let beginning = piece(BOTH, 10_000, 11_000, true);
    let [pictures, sound] = bench.take(beginning.clone(), place(0));
    let had = [
        pictures.last().unwrap().decode,
        sound.last().unwrap().decode,
    ];
    let whole = [beginning, piece(BOTH, 11_000, 12_000, false)].concat();
    let [pictures, sound] = bench.take(whole, place(0));
    assert!(pictures[0].decode > had[0] && sound[0].decode > had[1]);
    assert_eq!((pictures.len(), sound.len()), (25, 47));
    assert!(fresh(&pictures).is_empty() && fresh(&sound).is_empty());
}

/// What tells one packet from another, and its bytes.
fn content(packet: &Packet) -> (Time, Time, [bool; 3], Vec<u8>) {
    let marks = [packet.key, packet.shown, packet.fresh];
    let bytes = packet.data.bytes().unwrap().to_vec();
    (packet.decode, packet.present, marks, bytes)
}

#[test]
fn a_fragment_gives_the_same_packets_while_it_arrives_as_when_it_is_here() {
    let mut dice = Dice(5);
    // From the beginning, from the middle, and for the last picture only.
    for (from, last) in [(0, false), (1_300, false), (5_000, true)] {
        let media = [
            piece(BOTH, 10_000, 11_000, true),
            piece(BOTH, 11_000, 12_000, true),
        ];
        let at = Placement {
            last,
            ..place(from)
        };
        let (mut whole, mut parts) = (Bench::new(BOTH), Bench::new(BOTH));
        for media in media {
            let expected = whole.take(media.clone(), at);
            let samples = whole.setup.header.samples(&media).unwrap();
            let mut here = samples.iter().map(|sample| sample.offset).min().unwrap();
            // Without the end of its list, nobody knows what comes.
            let end = media.len();
            let read = |parts: &mut Bench, here: usize| {
                let begun = (&media[..here], end);
                Coming::read(&parts.setup, begun, at, &Lane::ALL, &mut parts.tails)
            };
            assert!(read(&mut parts, here - 9).is_none());
            let mut coming = read(&mut parts, here).unwrap();
            assert_eq!(coming.take(&media[..here]).len(), 0);
            let mut given = [Vec::new(), Vec::new()];
            while here < end {
                here = end.min(here + 1 + dice.roll(1_500) as usize);
                for (lane, packets) in coming.take(&media[..here]) {
                    // Nobody keeps more bytes than these packets have.
                    let bytes = packets[0].data.whole.len();
                    assert!(bytes < 1_500 + 500, "{bytes}");
                    given[index(lane)].extend(packets);
                }
            }
            assert!(coming.is_over());
            for (given, expected) in given.iter().zip(&expected) {
                let [given, expected] = [given, expected].map(|p| p.iter().map(content));
                assert!(given.eq(expected), "{from}");
            }
            assert_eq!(parts.tails, whole.tails);
        }
    }
}

/// A second of pictures with each of two descriptions.
fn changing(number: u32, key: bool) -> Vec<u8> {
    [
        clip::piece_with(number, BOTH, 10_000, 11_000, true),
        clip::piece_with(number + 1, BOTH, 11_000, 12_000, key),
    ]
    .concat()
}

#[test]
fn a_track_goes_on_with_another_description() {
    let bench = || Bench::with(&clip::setup_with(2, BOTH));
    let formats = |packets: &[Packet]| {
        let mut all: Vec<_> = packets.iter().map(|packet| packet.format.number).collect();
        all.dedup();
        all
    };
    let mut whole = bench();
    let [pictures, sound] = whole.take(changing(1, true), place(0));
    assert_eq!((pictures.len(), sound.len()), (50, 94));
    assert_eq!((formats(&pictures).len(), formats(&sound).len()), (2, 1));
    assert_eq!(fresh(&pictures), [ms(0)]);
    let levels = [0, 49].map(|at: usize| pictures[at].format.track.config[3]);
    assert_eq!(levels, [clip::SPS[3], clip::SPS[3] + 1]);

    // In pieces, and then all of it once more: nothing comes twice.
    let mut apart = bench();
    let [first, _] = apart.take(piece(BOTH, 10_000, 11_000, true), place(0));
    let next = clip::piece_with(2, BOTH, 11_000, 11_480, true);
    let [second, _] = apart.take(next, place(0));
    let [rest, _] = apart.take(changing(1, true), place(0));
    assert_eq!((first.len(), second.len(), rest.len()), (25, 12, 13));
    assert!(fresh(&second).is_empty() && fresh(&rest).is_empty());

    // Whoever begins behind the change needs nothing from before it.
    let [pictures, _] = bench().take(changing(1, true), place(1_200));
    assert_eq!((pictures.len(), formats(&pictures).len()), (25, 1));
    assert_eq!(fresh(&pictures), [ms(1_000)]);

    // A decoder cannot change in the middle of a group.
    let [pictures, sound] = bench().take(changing(1, false), place(0));
    assert_eq!((pictures.len(), sound.len()), (25, 94));

    // There is no third description, so the first one counts.
    let [pictures, _] = bench().take(changing(3, true), place(0));
    assert_eq!((pictures.len(), formats(&pictures).len()), (50, 1));
}

#[test]
fn sound_without_a_time_goes_on_where_it_ended() {
    let mut bench = Bench::new(BOTH);
    bench.take(piece(BOTH, 10_000, 12_000, true), place(0));
    let [_, sound] = &mut bench.tails;
    let end = sound.unwrap().decode;
    assert!(end > ms(2_000));
    // Too far away, or recorded apart: the list is right.
    for (recording, at) in [(1, 2_500), (1, 1_500), (2, 2_000)] {
        assert_eq!(Tail::follow(sound.as_mut(), recording, ms(at)), ms(at));
    }
    assert_eq!(Tail::follow(None, 1, ms(2_000)), ms(2_000));
    let shift = Tail::follow(sound.as_mut(), 1, ms(2_000));
    assert_eq!(shift, end);
    let next = Placement {
        shift,
        ..place(2_000)
    };
    let [_, sound] = bench.take(piece(BOTH, 0, 2_000, true), next);
    assert_eq!((sound[0].decode, sound[0].fresh), (end, false));
}

#[test]
fn pictures_that_belong_before_their_key_picture_are_shown() {
    let shape = Shape {
        sound: false,
        ..BOTH
    };
    let mut bench = Bench::new(shape);
    bench.take(piece(shape, 10_000, 12_000, true), place(0));
    // The list says that the segment begins with its key picture, after these.
    let [pictures, _] = bench.take(piece(shape, 12_000, 14_000, true), place(2_120));
    assert!(pictures.iter().all(|packet| packet.shown));
    // Nobody has to see what is before the place of a seek, whatever follows it.
    let mut bench = Bench::new(shape);
    bench.take(piece(shape, 10_000, 11_000, true), place(1_500));
    let [pictures, _] = bench.take(piece(shape, 11_000, 12_000, false), place(1_500));
    let shown = pictures.iter().filter(|packet| packet.shown);
    assert_eq!(shown.count(), 13);
}

#[test]
fn the_last_picture_of_a_film_stays_for_whoever_goes_to_its_end() {
    let mut bench = Bench::new(BOTH);
    let end = Placement {
        last: true,
        ..place(2_000)
    };
    let [pictures, _] = bench.take(piece(BOTH, 10_000, 12_000, true), end);
    let shown: Vec<_> = pictures.iter().filter(|packet| packet.shown).collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].present, ms(1_960));
}

#[test]
fn a_setup_that_comes_again_keeps_its_formats() {
    let mut formats = Formats::default();
    let mut out = Outbox::default();
    let mut numbers = |shape: Shape| {
        let header = Header::read(&clip::setup(shape)).unwrap();
        let setup = formats.setup(header, &mut out);
        assert!(setup.has(Lane::Picture) == shape.pictures.is_some());
        let numbers = setup.formats.iter().map(|format| format.number);
        numbers.collect::<Vec<_>>()
    };
    let first = numbers(BOTH);
    assert_eq!(first.len(), 2);
    assert_eq!(numbers(BOTH), first);
    let alone = Shape {
        pictures: None,
        ..BOTH
    };
    assert_eq!(numbers(alone), first[1..]);
}

#[test]
fn a_transport_stream_becomes_streamed_mp4() {
    let bytes = transport(BOTH, 10_000, 12_000);
    let unpacked = unpack(bytes.clone(), None, &Past::default()).unwrap();
    assert!(unpacked.origin.unwrap().is_near(ms(10_000), ms(1)));
    let header = Header::read(&unpacked.bytes).unwrap();
    assert_eq!(header.samples(&unpacked.bytes).unwrap().len(), 144);
    // Half of a packet is missing.
    let cut = bytes[..bytes.len() - 90].to_vec();
    assert_eq!(
        unpack(cut, None, &Past::default()).unwrap_err(),
        Trouble::Damaged
    );
}

#[test]
fn what_nobody_reads_is_not_called_damaged() {
    for sound in [
        &[0xff, 0xf1, 0x4c, 0x80][..],
        b"ID3\x04\0\0",
        &[0x0b, 0x77, 1],
    ] {
        assert_eq!(
            unpack(sound.to_vec(), None, &Past::default()).unwrap_err(),
            Trouble::Unknown
        );
    }
    let tables = [vec![0x47], vec![0xff; 187]].concat();
    assert_eq!(
        unpack(tables, None, &Past::default()).unwrap_err(),
        Trouble::Unknown
    );
    for page in [&b""[..], b"<html></html>", &[0; 40]] {
        assert_eq!(
            unpack(page.to_vec(), None, &Past::default()).unwrap_err(),
            Trouble::Damaged
        );
    }
}

#[test]
fn a_view_begins_with_a_key_picture_and_shows_one() {
    let bench = Bench::new(BOTH);
    let media = Arc::new(piece(BOTH, 10_000, 12_000, true));
    let frames = view(&bench.setup, &media, ms(500)).unwrap();
    assert!(frames[0].key);
    let shown: Vec<_> = frames.iter().filter(|packet| packet.shown).collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(frames.last().unwrap().present, ms(10_480));
    assert_eq!(shown[0].present, ms(10_480));
    // Later than all of it, it is the last one.
    let frames = view(&bench.setup, &media, ms(9_000)).unwrap();
    assert_eq!(frames.last().unwrap().present, ms(11_960));
    assert!(view(&bench.setup, &media, ms(-1_000)).is_none());
}

#[test]
fn damaged_media_never_panics() {
    let bench = Bench::new(BOTH);
    let mut dice = Dice(99);
    let samples = [
        piece(BOTH, 10_000, 10_400, true),
        transport(BOTH, 10_000, 10_400),
        clip::setup(BOTH),
    ];
    let mut read = 0;
    for _ in 0..3_000 {
        let mut bytes = samples[dice.roll(3) as usize].clone();
        for _ in 0..=dice.roll(4) {
            // The headers are at the start.
            let end = if dice.roll(3) == 0 { bytes.len() } else { 700 };
            let at = dice.roll(end.min(bytes.len()) as u64) as usize;
            bytes[at] = [0, 0x7f, 0x80, 0xff, dice.roll(256) as u8][dice.roll(5) as usize];
        }
        if dice.roll(4) == 0 {
            bytes.truncate(dice.roll(bytes.len() as u64) as usize);
        }
        let cut = Arc::new(bytes.clone());
        view(&bench.setup, &cut, ms(dice.roll(2_000) as i64));
        let (here, at) = (&cut[..dice.roll(cut.len() as u64 + 1) as usize], place(200));
        let begun = (here, cut.len());
        let mut coming = Coming::read(&bench.setup, begun, at, &Lane::ALL, &mut [None; 2]);
        for packet in coming.iter_mut().flat_map(|coming| coming.take(&cut)) {
            assert!(packet.1.iter().all(|packet| packet.data.bytes().is_some()));
        }
        let Ok(unpacked) = unpack(bytes, None, &Past::default()) else {
            continue;
        };
        let own = Header::read(&unpacked.bytes);
        let own = own.map(|header| Formats::default().setup(header, &mut Outbox::default()));
        let setup = own.unwrap_or_else(|| bench.setup.clone());
        let Some(samples) = setup.header.samples(&unpacked.bytes) else {
            continue;
        };
        let media = Arc::new(unpacked.bytes);
        let mut tail = None;
        for lane in Lane::ALL {
            let packets = packets(lane, &setup, &media, &samples, place(100), &mut tail);
            assert!(packets.iter().all(|packet| packet.data.bytes().is_some()));
            read += packets.len();
        }
    }
    assert!(read > 1_000);
}
