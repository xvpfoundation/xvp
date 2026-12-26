use super::random::{Dice, Made, Parts, Pen, describe, head, make};
use super::*;

#[test]
fn a_stream_can_name_its_colors() {
    let colors = |object: &[u8]| {
        let mut decoder = Decoder::default();
        let config = [&[0, 0, 1, 0xb5], object].concat();
        assert_eq!(decoder.configure(&config), Ok(()));
        decoder.colors()
    };
    // The second version and first priority, video, and a full range with three names.
    let named = colors(&[
        0b1001_0001,
        0b0001_1101,
        0b1100_0000,
        0b0100_0001,
        0b1000_0001,
        0x40,
    ]);
    let names = Some([1, 6, 5]);
    assert_eq!(named, Some(Colors { full: true, names }));
    // Neither a version nor names.
    let plain = Colors {
        full: false,
        names: None,
    };
    assert_eq!(colors(&[0b0000_1110, 0b1000_0000]), Some(plain));
    // Nothing to say, and not even that.
    assert_eq!(colors(&[0b1001_0001, 0b0001_0011]), None);
    assert_eq!(colors(&[0b1001_0001]), None);
}

#[test]
fn a_made_up_stream_decodes_to_the_same_pictures() {
    // One decoder for all of them. Nothing of a stream may stay for the next one.
    let mut decoder = Decoder::default();
    for seed in 0..200 {
        let made = make(seed, Parts::ALL, 8);
        assert_eq!(decoder.configure(&made.config), Ok(()), "{seed}");
        // Some viewers keep every picture. Without one, its memory is used again.
        let mut kept = Vec::new();
        let mut count = 0;
        for time in 0..=made.packets.len() {
            match made.packets.get(time) {
                Some(packet) => assert_eq!(decoder.decode(packet, time as i64), Ok(()), "{seed}"),
                None => decoder.finish(),
            }
            while let Some(shown) = decoder.shown() {
                assert!(!shown.damaged, "{seed} {count}");
                let same = shown.picture == made.pictures[count];
                assert!(same, "{seed} {count} {:?}", made.parts);
                count += 1;
                if seed % 2 == 0 {
                    kept.push(shown.picture);
                }
            }
        }
        assert_eq!(count, made.pictures.len(), "{seed} {:?}", made.parts);
        for (at, (kept, made_up)) in kept.iter().zip(&made.pictures).enumerate() {
            assert!(kept == made_up, "{seed}: picture {at} changed later");
        }
    }
}

#[test]
fn memory_that_nobody_needs_is_used_again() {
    let layer = Layer::simple(16, 16);
    let place = |picture: &Picture| picture.planes[0].samples.as_ptr();
    let [seen, free] = [(); 2].map(|()| Arc::new(Picture::new(16, 16)));
    let free_place = place(&free);
    let mut made = vec![Arc::clone(&seen), free];
    assert_eq!(place(&canvas(&mut made, &layer)), free_place);
    // Somebody still looks at the other one.
    let new = canvas(&mut made, &layer);
    assert!(place(&new) != place(&seen) && made.len() == 1);
}

/// The head of a picture that says nothing special.
fn started_picture(kind: Kind, ticks: u32, layer: &Layer) -> Pen {
    let mut pen = Pen::start(0xb6);
    let head_of = Head {
        ticks,
        threshold: 32,
        ..Head::new(kind)
    };
    head(&mut pen, &head_of, layer, &Tables::default());
    pen
}

/// A picture of one macroblock, all in one gray. Between two others there is no choice: it
/// is the middle of both.
fn gray(kind: Kind, ticks: u32, level: i32) -> Vec<u8> {
    let mut pen = started_picture(kind, ticks, &Layer::simple(16, 16));
    let tables = Tables::default();
    match kind {
        Kind::Between => pen.write(1, 1), // like the macroblock in the later picture
        _ => {
            if kind == Kind::Predicted {
                pen.write(0b0_00011, 6); // a macroblock of its own
            } else {
                pen.write(1, 1);
            }
            pen.write(0b0_0011, 5); // no frequencies
            // The difference of the first block from the usual average, and none after it.
            let steps = level - 128;
            let length = steps.unsigned_abs().ilog2() + 1;
            let lengths = &tables.averages[0].list;
            let (code, bits, _) = lengths[length as usize];
            pen.write(code, bits);
            let below = if steps < 0 { (1 << length) - 1 } else { 0 };
            pen.write((steps + below) as u32, length);
            for (code, length) in [(3, 3), (3, 3), (3, 3), (3, 2), (3, 2)] {
                pen.write(code, length);
            }
        }
    }
    pen.fill();
    pen.bytes
}

/// A picture without content.
fn empty(ticks: u32) -> Vec<u8> {
    let mut pen = Pen::start(0xb6);
    let head_of = Head {
        ticks,
        coded: false,
        ..Head::new(Kind::Predicted)
    };
    head(
        &mut pen,
        &head_of,
        &Layer::simple(16, 16),
        &Tables::default(),
    );
    pen.fill();
    pen.bytes
}

fn config(layer: &Layer) -> Vec<u8> {
    describe(layer, &mut Dice(0))
}

fn started(layer: &Layer) -> Decoder {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.configure(&config(layer)), Ok(()));
    decoder
}

/// The times and grays of the pictures that are out.
fn out(decoder: &mut Decoder) -> Vec<(i64, u8)> {
    let shown = std::iter::from_fn(|| decoder.shown());
    let shown = shown.map(|shown| {
        assert!(!shown.damaged);
        let packed = shown.picture.packed();
        let luma = &packed[..shown.picture.width * shown.picture.height];
        assert!(luma.iter().all(|sample| *sample == luma[0]), "{luma:?}");
        (shown.time, luma[0])
    });
    shown.collect()
}

fn play(decoder: &mut Decoder, packets: &[(i64, Vec<u8>)]) -> Vec<(i64, u8)> {
    for (time, packet) in packets {
        assert_eq!(decoder.decode(packet, *time), Ok(()), "{time}");
    }
    decoder.finish();
    out(decoder)
}

use Kind::{Between as B, Intra as I, Predicted as P};

#[test]
fn pictures_come_out_in_the_order_in_which_they_are_shown() {
    let all = [
        gray(I, 0, 100),
        gray(P, 3, 140),
        gray(B, 1, 0),
        gray(B, 2, 0),
        gray(P, 5, 180),
        gray(B, 4, 0),
    ];
    let expected = [(0, 100), (1, 120), (2, 120), (3, 140), (4, 160), (5, 180)];
    // Some files say when each picture is shown, and some only count packets.
    for times in [[0, 3, 1, 2, 5, 4], [0, 1, 2, 3, 4, 5]] {
        let mut decoder = started(&Layer::simple(16, 16));
        let packets: Vec<_> = times.into_iter().zip(all.clone()).collect();
        assert_eq!(play(&mut decoder, &packets), expected);
    }
}

#[test]
fn a_picture_waits_only_while_an_earlier_one_can_come() {
    let mut decoder = started(&Layer {
        prompt: Some(true),
        ..Layer::simple(16, 16)
    });
    assert_eq!(decoder.decode(&gray(I, 0, 100), 0), Ok(()));
    assert_eq!(out(&mut decoder), [(0, 100)]);
    // The stream said that nothing has to wait, and is wrong.
    assert_eq!(decoder.decode(&gray(P, 2, 140), 2), Ok(()));
    assert_eq!(decoder.decode(&gray(B, 1, 0), 1), Ok(()));
    out(&mut decoder);
    assert_eq!(decoder.decode(&gray(P, 4, 180), 4), Ok(()));
    assert_eq!(out(&mut decoder), []);
    assert_eq!(decoder.decode(&gray(B, 3, 0), 3), Ok(()));
    decoder.finish();
    assert_eq!(out(&mut decoder), [(3, 160), (4, 180)]);
}

#[test]
fn a_packet_can_hold_two_pictures() {
    // AVI has no times, so there are as many packets as pictures. Those without content
    // only make up for the second picture in another packet.
    let packets = [
        (0, gray(I, 0, 100)),
        (1, [gray(P, 2, 140), gray(B, 1, 0)].concat()),
        (2, empty(2)),
        (3, [gray(P, 5, 180), gray(B, 3, 0)].concat()),
        (4, gray(B, 4, 0)),
        (5, empty(5)),
        (6, gray(P, 6, 100)),
    ];
    let expected = [
        (0, 100),
        (1, 120),
        (2, 140),
        (3, 160),
        (4, 160),
        (5, 180),
        (6, 100),
    ];
    let mut decoder = started(&Layer::simple(16, 16));
    assert_eq!(play(&mut decoder, &packets), expected);
    // One that is missing takes its own time with it and nothing else.
    let mut decoder = started(&Layer::simple(16, 16));
    let some = [&packets[..2], &packets[3..]].concat();
    let shown = play(&mut decoder, &some);
    assert_eq!(shown.last(), Some(&(6, 100)));
    assert!(shown.is_sorted_by_key(|(time, _)| *time), "{shown:?}");
}

#[test]
fn a_picture_without_content_lets_the_last_one_stay() {
    let packets = [
        (0, gray(I, 0, 100)),
        (1, empty(1)),
        (2, gray(P, 2, 140)),
        (3, empty(3)),
        (4, empty(4)),
        // Halfway between the last one, which is shown once more, and a new one.
        (6, gray(P, 6, 180)),
        (5, gray(B, 5, 0)),
    ];
    let mut decoder = started(&Layer::simple(16, 16));
    let expected = [(0, 100), (2, 140), (5, 160), (6, 180)];
    assert_eq!(play(&mut decoder, &packets), expected);
}

#[test]
fn a_viewer_can_start_in_the_middle() {
    let packets = [
        (4, gray(P, 4, 140)),
        (3, gray(B, 3, 0)),
        (7, gray(I, 7, 100)),
        // They need a picture from before the start.
        (5, gray(B, 5, 0)),
        (6, gray(B, 6, 0)),
        (9, gray(P, 9, 140)),
        (8, gray(B, 8, 0)),
    ];
    let mut decoder = started(&Layer::simple(16, 16));
    assert_eq!(decoder.decode(&packets[0].1, 4), Err(Error::Damaged));
    assert_eq!(decoder.decode(&packets[1].1, 3), Ok(()));
    assert_eq!(out(&mut decoder), []);
    let expected = [(7, 100), (8, 120), (9, 140)];
    assert_eq!(play(&mut decoder, &packets[2..]), expected);
    // And jump back.
    assert_eq!(play(&mut decoder, &packets[2..]), expected);
}

#[test]
fn a_stream_can_describe_itself_again_and_change_its_size() {
    let small = Layer::simple(16, 16);
    let packets = [
        (0, [config(&small), gray(I, 0, 100)].concat()),
        (1, gray(P, 1, 140)),
        (3, [config(&small), gray(I, 3, 180)].concat()),
        (2, gray(B, 2, 0)),
    ];
    let mut decoder = Decoder::default();
    for (time, packet) in &packets {
        assert_eq!(decoder.decode(packet, *time), Ok(()));
    }
    // Pictures of another size need a new start. What waited is still shown.
    let wide = config(&Layer::simple(32, 16));
    assert_eq!(
        decoder.decode(&[wide.clone(), gray(P, 4, 100)].concat(), 4),
        Err(Error::Damaged)
    );
    let expected = [(0, 100), (1, 140), (2, 160), (3, 180)];
    assert_eq!(out(&mut decoder), expected);
    assert_eq!(decoder.decode(&gray(I, 5, 100), 5), Ok(()));
    decoder.finish();
    let shown = decoder.shown().unwrap();
    assert_eq!((shown.time, shown.picture.width), (5, 32));
    assert!(shown.damaged, "the second macroblock is missing");
}

#[test]
fn a_lost_picture_does_not_make_the_others_late() {
    let layer = Layer::simple(16, 16);
    let cut = gray(P, 1, 0)[..5].to_vec();
    for bad in [
        vec![],
        cut,
        config(&layer),
        vec![0; 40],
        vec![0, 0, 1, 0xb6],
    ] {
        let mut decoder = started(&layer);
        assert_eq!(decoder.decode(&gray(I, 0, 100), 0), Ok(()));
        let _ = decoder.decode(&bad, 1);
        let rest = [(2, gray(P, 2, 140)), (3, gray(P, 3, 180))];
        assert_eq!(
            play(&mut decoder, &rest),
            [(0, 100), (2, 140), (3, 180)],
            "{bad:?}"
        );
    }
}

#[test]
fn a_part_can_begin_inside_the_last_one() {
    let parts: Vec<_> = units(&[9, 0, 0, 1, 0, 0, 1, 0xb6, 7, 0, 0, 1, 0xb6, 5, 0, 0, 1]).collect();
    let expected: [(u8, &[u8]); 2] = [(0, &[0, 1, 0xb6, 7]), (0xb6, &[5, 0, 0, 1])];
    assert_eq!(parts, expected);
    for end in 0..9 {
        let _ = units(&[0, 0, 1, 0, 0, 1, 0, 0, 1][..end]).count();
    }
}

#[test]
fn a_packet_cannot_ask_for_any_number_of_pictures() {
    let mut decoder = started(&Layer::simple(16, 16));
    assert_eq!(decoder.decode(&gray(I, 0, 100), 0), Ok(()));
    let many = |count| {
        (0..count)
            .flat_map(|at| gray(P, at % 25, 100))
            .collect::<Vec<_>>()
    };
    assert_eq!(decoder.decode(&many(2), 1), Ok(()));
    assert_eq!(decoder.decode(&many(1000), 2), Err(Error::Damaged));
    decoder.finish();
    // And each packet has one time only.
    assert_eq!(std::iter::from_fn(|| decoder.shown()).count(), 3);
}

/// Every macroblock but the last one is a copy, which the picture between leaves out. So
/// each marker makes it start over with all of them.
#[test]
fn a_picture_cannot_ask_for_any_amount_of_work() {
    let layer = Layer {
        parts: true,
        ..Layer::simple(1024, 1024)
    };
    let total = 64 * 64;
    let mut decoder = started(&layer);
    let start = |kind, ticks| started_picture(kind, ticks, &layer);
    let first = start(I, 0);
    assert_eq!(decoder.decode(&first.bytes, 0), Ok(()));
    let mut copies = start(P, 2);
    for _ in 1..total {
        copies.write(1, 1);
    }
    copies.write(0b01_1111, 6); // moved by nothing
    copies.fill();
    assert_eq!(decoder.decode(&copies.bytes, 2), Ok(()));
    let mut again = start(B, 1);
    for _ in 0..6_000 {
        again.fill();
        again.write(1, 18);
        again.write(0, 12);
        again.write(1, 5);
        again.write(0, 1);
    }
    let begin = std::time::Instant::now();
    assert_eq!(decoder.decode(&again.bytes, 1), Ok(()));
    let took = begin.elapsed();
    assert!(took.as_secs() < 2, "{took:?}");
    decoder.finish();
    let shown: Vec<_> = std::iter::from_fn(|| decoder.shown()).collect();
    let damaged: Vec<_> = shown.iter().map(|shown| shown.damaged).collect();
    assert_eq!(damaged, [true, true, false]);
    assert!(
        shown[1]
            .picture
            .packed()
            .iter()
            .all(|sample| *sample == 128)
    );
}

#[test]
fn what_is_missing_shows_the_last_picture() {
    // Three macroblocks, but the packets have only the first one, or none.
    let mut decoder = started(&Layer::simple(16, 48));
    let nothing = |kind, ticks| {
        let mut pen = started_picture(kind, ticks, &Layer::simple(16, 48));
        pen.write(0, 16); // no macroblock begins like this
        pen.bytes
    };
    let packets = [
        (0, gray(I, 0, 100)),
        (1, gray(P, 1, 140)),
        (4, gray(P, 4, 180)),
        (3, nothing(B, 3)),
        (5, nothing(P, 5)),
    ];
    for (time, packet) in &packets {
        assert_eq!(decoder.decode(packet, *time), Ok(()));
    }
    decoder.finish();
    let mut all = Vec::new();
    while let Some(shown) = decoder.shown() {
        assert!(shown.damaged);
        let luma = &shown.picture.planes[0].samples;
        all.push((shown.time, [0, 16, 32].map(|line| luma[16 * line])));
    }
    let expected = [
        (0, [100, 128, 128]),
        (1, [140, 128, 128]),
        (3, [140, 128, 128]),
        (4, [180, 128, 128]),
        (5, [180, 128, 128]),
    ];
    assert_eq!(all, expected);
}

#[test]
fn a_part_that_fails_in_place_of_a_good_one_is_missing() {
    let layer = Layer {
        parts: true,
        ..Layer::simple(32, 16)
    };
    let last = Reference {
        picture: Arc::new(Picture::new(32, 16)),
        traces: Arc::default(),
        time: 0,
    };
    let task = Painter {
        layer: &layer,
        head: &Head::new(P),
        tables: &Tables::default(),
        before: Some(&last),
        after: None,
        time: Between::default(),
    };
    let missing = |pen: &Pen| {
        let painted = task.paint(&mut Bits::new(&pen.bytes), Picture::new(32, 16));
        painted.missing
    };
    let mut pen = Pen::default();
    pen.write(0b01_1111, 6); // the first macroblock, like before
    let mut again = pen.clone();
    pen.write(0, 16);
    assert_eq!(missing(&pen), [1]);
    again.fill();
    again.write(1, 17);
    again.write(0b10, 7); // a part that begins with it once more
    again.write(0, 16);
    assert_eq!(missing(&again), [0, 1]);
}

#[test]
fn a_stream_says_how_wide_a_sample_is() {
    let config = config(&Layer::simple(16, 16));
    let at = config.windows(4).position(|all| all == [0, 0, 1, 0x20]);
    let at = at.unwrap() + 6;
    for (number, expected) in [
        (1, (1, 1)),
        (2, (12, 11)),
        (3, (10, 11)),
        (4, (16, 11)),
        (5, (40, 33)),
    ] {
        let mut config = config.clone();
        config[at] = config[at] & 0b1000_0111 | number << 3;
        assert_eq!(super::describe(&config), Some(([16, 16], expected)));
    }
}

#[test]
fn a_stream_says_how_large_it_is() {
    let config = |width, height| {
        config(&Layer {
            clock: 65_535,
            ..Layer::simple(width, height)
        })
    };
    assert_eq!(describe_size(&config(718, 404)), Some([718, 404]));
    assert_eq!(describe_size(&config(4096, 4096)), Some([4096, 4096]));
    // The format has 13 bits for each, but nobody needs 100 MB for a picture.
    assert_eq!(describe_size(&config(8190, 8190)), None);
    let mut decoder = Decoder::default();
    assert_eq!(
        decoder.configure(&config(8190, 8190)),
        Err(Error::Unsupported)
    );
}

fn describe_size(config: &[u8]) -> Option<[usize; 2]> {
    super::describe(config).map(|(size, _)| size)
}

/// Plays a made-up stream after a change to one of its packets. Tells when each picture
/// begins.
fn times(made: &Made, changed: usize, change: impl Fn(&[u8]) -> Vec<u8>) -> Vec<i64> {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.configure(&made.config), Ok(()));
    let mut times = Vec::new();
    for (at, packet) in made.packets.iter().enumerate() {
        let _ = if at == changed {
            decoder.decode(&change(packet), at as i64)
        } else {
            decoder.decode(packet, at as i64)
        };
        times.extend(std::iter::from_fn(|| decoder.shown()).map(|shown| shown.time));
    }
    decoder.finish();
    times.extend(std::iter::from_fn(|| decoder.shown()).map(|shown| shown.time));
    times
}

#[test]
fn a_lost_picture_does_not_move_the_others() {
    for seed in 0..40 {
        let made = make(seed, Parts::ALL, 8);
        // A packet without content has no picture, so its time is not there to begin with.
        let whole = times(&made, usize::MAX, <[u8]>::to_vec);
        for lost in 1..made.packets.len() {
            // Only the start of its head is left, or nothing that looks like a picture.
            for change in [|packet: &[u8]| packet[..5].to_vec(), |_: &[u8]| vec![0; 9]] {
                let times = times(&made, lost, change);
                assert!(times.is_sorted(), "{seed} {lost} {times:?}");
                assert!(!times.contains(&(lost as i64)), "{seed} {lost} {times:?}");
                let last = whole.iter().rfind(|&&time| time != lost as i64);
                assert_eq!(times.last(), last, "{seed} {lost} {times:?} {whole:?}");
            }
        }
    }
}
