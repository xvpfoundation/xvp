use super::random::{Dice, Parts, Pen, describe as config, group, head, make};
use super::tables::Distance;
use super::*;
use crate::bits::Codes;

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
                let (picture, fields) = &made.pictures[count];
                assert!(!shown.damaged, "{seed} {count}");
                assert_eq!(shown.fields, *fields, "{seed} {count}");
                let expected = match made.parts.tall {
                    true => Arc::new(halved(picture, fields.apart)),
                    false => Arc::clone(picture),
                };
                let same = shown.picture == expected;
                assert!(same, "{seed} {count} {:?}", made.parts);
                count += 1;
                if seed % 2 == 0 {
                    kept.push((shown.picture, expected));
                }
            }
        }
        assert_eq!(count, made.pictures.len(), "{seed} {:?}", made.parts);
        for (at, (kept, made_up)) in kept.iter().enumerate() {
            assert!(kept == made_up, "{seed}: picture {at} changed later");
        }
    }
}

#[test]
fn fields_that_come_one_by_one_make_the_same_pictures() {
    let parts = Parts {
        fields: true,
        between: true,
        interlaced: true,
        ..NONE
    };
    let mut split = 0;
    for seed in 0..60 {
        let made = make(seed, parts, 8);
        let mut decoder = Decoder::default();
        assert_eq!(decoder.configure(&made.config), Ok(()));
        let mut shown = Vec::new();
        for (time, packet) in (0..).step_by(2).zip(&made.packets) {
            let heads = units(packet).filter(|(kind, _)| *kind == PICTURE);
            let second = heads.map(|(_, data)| place(packet, data)).nth(1);
            let (first, second) = packet.split_at(second.unwrap_or(packet.len()));
            assert_eq!(decoder.decode(first, time), Ok(()));
            if !second.is_empty() {
                split += 1;
                assert_eq!(decoder.decode(second, time + 1), Ok(()));
            }
            shown.extend(std::iter::from_fn(|| decoder.shown()));
        }
        decoder.finish();
        shown.extend(std::iter::from_fn(|| decoder.shown()));
        assert_eq!(shown.len(), made.pictures.len(), "{seed}");
        for (at, (shown, (picture, _))) in shown.iter().zip(&made.pictures).enumerate() {
            assert!(shown.picture == *picture && !shown.damaged, "{seed} {at}");
            assert_eq!(shown.time, 2 * at as i64, "the first field has the time");
        }
    }
    assert!(split > 50, "{split}");
}

/// Where the start code of a unit begins.
fn place(packet: &[u8], data: &[u8]) -> usize {
    data.as_ptr() as usize - packet.as_ptr() as usize - 4
}

const NONE: Parts = Parts {
    old: false,
    interlaced: false,
    fields: false,
    tall: false,
    between: false,
    matrices: false,
    frequencies: false,
};

#[test]
fn memory_that_nobody_needs_is_used_again() {
    let sequence = stream(1);
    let place = |picture: &Picture| picture.planes[0].samples.as_ptr();
    let [seen, free] = [(); 2].map(|()| Arc::new(canvas(&mut Vec::new(), &sequence)));
    let free_place = place(&free);
    let mut made = vec![Arc::clone(&seen), free];
    assert_eq!(place(&canvas(&mut made, &sequence)), free_place);
    // Somebody still looks at the other one.
    let new = canvas(&mut made, &sequence);
    assert!(place(&new) != place(&seen) && made.len() == 1);
    // It does not fit into a larger stream.
    canvas(&mut made, &stream(2));
    assert_eq!(made.len(), 0);

    // A viewer that keeps nothing never needs more than a few.
    let mut decoder = started(&sequence);
    for time in 0..100 {
        let kind = if time % 3 == 0 {
            Kind::Predicted
        } else {
            Kind::Between
        };
        let kind = if time == 0 { Kind::Intra } else { kind };
        assert_eq!(decoder.decode(&gray(kind, 100), time), Ok(()));
        while decoder.shown().is_some() {}
        assert!(decoder.made.len() <= 4, "{}", decoder.made.len());
    }
}

/// A stream of pictures that are one macroblock wide, with so many rows of them.
fn stream(rows: usize) -> Sequence {
    Sequence {
        width: 16,
        height: 16 * rows,
        ratio: 1,
        window: None,
        old: false,
        progressive: true,
        tall: false,
        prompt: false,
        matrices: [[0; 64]; 4],
    }
}

fn started(sequence: &Sequence) -> Decoder {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.configure(&config(sequence, [None; 2])), Ok(()));
    decoder
}

/// The head of an MPEG-2 frame.
fn usual(kind: Kind) -> Head {
    Head {
        extended: true,
        ..Head::new(kind)
    }
}

/// Write the code of the first value that is right.
fn put<T: Copy>(pen: &mut Pen, codes: &Codes<T>, right: impl Fn(T) -> bool) {
    let code = codes.list.iter().find(|(.., value)| right(*value));
    let &(code, length, _) = code.unwrap();
    pen.write(code, length);
}

/// The beginning of a part.
fn begun(row: u8) -> Pen {
    let mut pen = Pen::start(row + 1);
    pen.write(1, 5); // as fine as it gets
    pen.write(0, 1);
    pen
}

/// A macroblock that is as bright as the last one, and so much more.
fn change(pen: &mut Pen, tables: &Tables, head: &Head, change: i32) {
    put(pen, &tables.distance, |distance| {
        matches!(distance, Distance::Steps(1))
    });
    let shapes = &tables.shapes[head.kind as usize];
    put(pen, shapes, |shape| shape.intra && !shape.changes);
    if head.lower.is_none() && !head.plain {
        pen.write(0, 1);
    }
    for i in 0..6 {
        let change = if i == 0 { change } else { 0 };
        let length = 32 - change.unsigned_abs().leading_zeros();
        let codes = &tables.averages[usize::from(i > 3)];
        put(pen, codes, |own| u32::from(own) == length);
        let negative = if change < 0 { (1 << length) - 1 } else { 0 };
        pen.write((change + negative) as u32, length);
        if head.kind != Kind::Averages {
            let (code, length) = tables.events[0].end;
            pen.write(code, length);
        }
    }
    if head.kind == Kind::Averages {
        pen.write(1, 1);
    }
}

/// A row of gray macroblocks.
fn row(head: &Head, row: u8, levels: &[i32]) -> Vec<u8> {
    let tables = Tables::default();
    let mut pen = begun(row);
    let mut last = 128;
    for &level in levels {
        change(&mut pen, &tables, head, level - last);
        last = level;
    }
    pen.bytes
}

/// A picture that is one macroblock wide. Each row has a part and a gray of its own.
fn rows(head: &Head, levels: &[i32]) -> Vec<u8> {
    let parts = (0..)
        .zip(levels)
        .map(|(at, level)| row(head, at, &[*level]));
    super::random::head(head)
        .into_iter()
        .chain(parts.flatten())
        .collect()
}

fn gray(kind: Kind, level: i32) -> Vec<u8> {
    rows(&usual(kind), &[level])
}

/// The first sample of each row of macroblocks.
fn levels(shown: &Shown) -> Vec<u8> {
    let plane = &shown.picture.planes[0];
    plane
        .samples
        .iter()
        .step_by(16 * plane.stride)
        .copied()
        .collect()
}

/// Everything that can be shown by now: the time and the first sample.
fn out(decoder: &mut Decoder) -> Vec<(i64, u8)> {
    let shown = std::iter::from_fn(|| decoder.shown());
    shown.map(|shown| (shown.time, levels(&shown)[0])).collect()
}

fn play(decoder: &mut Decoder, packets: &[(i64, Vec<u8>)]) -> Vec<(i64, u8)> {
    let mut all = Vec::new();
    for (time, packet) in packets {
        let _ = decoder.decode(packet, *time);
        all.extend(out(decoder));
    }
    decoder.finish();
    all.extend(out(decoder));
    all
}

use Kind::{Averages, Between, Intra, Predicted};

#[test]
fn pictures_come_out_in_the_order_in_which_they_are_shown() {
    let stored = [
        (0, Intra, 10),
        (3, Predicted, 40),
        (1, Between, 20),
        (2, Between, 30),
        (4, Predicted, 50),
    ];
    let shown = vec![(0, 10), (1, 20), (2, 30), (3, 40), (4, 50)];
    // Some files have the times in the order of the pictures, others in that of the packets.
    for by_picture in [true, false] {
        let time = |at: usize, time| if by_picture { time } else { at as i64 };
        let packets = stored.iter().enumerate();
        let packets = packets.map(|(at, &(own, kind, level))| (time(at, own), gray(kind, level)));
        let packets: Vec<_> = packets.collect();
        assert_eq!(play(&mut started(&stream(1)), &packets), shown);
    }
}

#[test]
fn a_picture_waits_only_while_an_earlier_one_can_come() {
    let mut decoder = started(&stream(1));
    assert_eq!(decoder.decode(&gray(Intra, 10), 0), Ok(()));
    assert_eq!(out(&mut decoder), []);
    assert_eq!(decoder.decode(&gray(Predicted, 40), 2), Ok(()));
    assert_eq!(out(&mut decoder), [(0, 10)]);
    assert_eq!(decoder.decode(&gray(Between, 30), 1), Ok(()));
    assert_eq!(out(&mut decoder), [(1, 30)]);
    decoder.finish();
    assert_eq!(out(&mut decoder), [(2, 40)]);

    // A stream can say that nothing comes between.
    let prompt = Sequence {
        prompt: true,
        ..stream(1)
    };
    let mut decoder = started(&prompt);
    assert_eq!(decoder.decode(&gray(Intra, 10), 0), Ok(()));
    assert_eq!(out(&mut decoder), [(0, 10)]);
    assert_eq!(decoder.decode(&gray(Predicted, 40), 3), Ok(()));
    assert_eq!(out(&mut decoder), [(3, 40)]);
    // Once it turns out to be wrong, nobody believes it any more.
    assert_eq!(decoder.decode(&gray(Between, 30), 4), Ok(()));
    assert_eq!(out(&mut decoder), [(4, 30)]);
    assert_eq!(decoder.decode(&gray(Predicted, 60), 6), Ok(()));
    assert_eq!(out(&mut decoder), []);
}

#[test]
fn a_viewer_can_start_in_the_middle() {
    let open = |closed, broken| {
        vec![
            (2, [group(closed, broken), gray(Intra, 30)].concat()),
            (0, gray(Between, 10)),
            (1, gray(Between, 20)),
            (4, gray(Predicted, 50)),
            (3, gray(Between, 40)),
        ]
    };
    // The first ones need a picture from before.
    let mut decoder = started(&stream(1));
    let late = vec![(2, 30), (3, 40), (4, 50)];
    assert_eq!(play(&mut decoder, &open(false, false)), late);
    // Unless the stream says that they do not.
    let all = vec![(0, 10), (1, 20), (2, 30), (3, 40), (4, 50)];
    assert_eq!(play(&mut decoder, &open(true, false)), all);
    // Nothing of that stays for the next place, and what is missing is no error.
    assert_eq!(play(&mut decoder, &open(false, false)), late);
    assert_eq!(decoder.decode(&gray(Intra, 30), 0), Ok(()));
    assert_eq!(decoder.decode(&gray(Between, 30), 1), Ok(()));
    // A picture that builds on another one is an error.
    decoder.finish();
    assert_eq!(decoder.decode(&gray(Predicted, 30), 2), Err(Error::Damaged));
}

#[test]
fn pictures_around_a_cut_are_not_shown() {
    let play = |closed, broken| {
        let packets = [
            (0, [group(true, false), gray(Intra, 10)].concat()),
            (1, gray(Predicted, 20)),
            // Something else was before this group when the pictures were made.
            (3, [group(closed, broken), gray(Intra, 40)].concat()),
            (2, gray(Between, 30)),
        ];
        play(&mut started(&stream(1)), &packets)
    };
    let all = vec![(0, 10), (1, 20), (2, 30), (3, 40)];
    assert_eq!(play(false, false), all);
    assert_eq!(play(true, true), all);
    assert_eq!(play(false, true), [(0, 10), (1, 20), (3, 40)]);
}

#[test]
fn a_stream_can_describe_itself_again_and_change_its_size() {
    let mut decoder = started(&stream(1));
    let again = config(&stream(1), [None; 2]);
    let larger = config(&stream(2), [None; 2]);
    assert_eq!(decoder.decode(&gray(Intra, 10), 0), Ok(()));
    // The same again changes nothing, not even for a picture that builds on the last one.
    let packet = [again, gray(Predicted, 20)].concat();
    assert_eq!(decoder.decode(&packet, 1), Ok(()));
    // One of another size cannot build on it.
    let packet = [larger, rows(&usual(Predicted), &[30, 40])].concat();
    assert_eq!(decoder.decode(&packet, 2), Err(Error::Damaged));
    assert_eq!(decoder.decode(&rows(&usual(Intra), &[50, 60]), 3), Ok(()));
    decoder.finish();
    let shown: Vec<_> = std::iter::from_fn(|| decoder.shown()).collect();
    let sizes = shown.iter().map(|shown| (shown.time, shown.picture.height));
    assert_eq!(sizes.collect::<Vec<_>>(), [(0, 16), (1, 16), (3, 32)]);
    assert_eq!(levels(&shown[2]), [50, 60]);
}

#[test]
fn a_damaged_head_of_the_stream_costs_nothing_if_it_only_says_the_same_again() {
    let again = config(&stream(1), [None, Some([9; 64])]);
    let extension = again.len() - 10;
    // Without its extension, with one that asks for layers or for colors that are too wide.
    let lost = again[..extension].to_vec();
    let [mut layers, mut wide] = [again.clone(), again.clone()];
    layers[extension + 4] = 0x58;
    wide[extension + 5] |= 0b110;
    for (bad, result) in [
        (lost, Ok(())),
        (layers, Err(Error::Damaged)),
        (wide, Err(Error::Damaged)),
    ] {
        let mut decoder = started(&stream(1));
        assert_eq!(decoder.decode(&gray(Intra, 10), 0), Ok(()));
        let packet = [bad.clone(), gray(Predicted, 20)].concat();
        assert_eq!(decoder.decode(&packet, 1), result);
        assert_eq!(decoder.decode(&gray(Predicted, 30), 2), Ok(()));
        assert_eq!(decoder.sequence.as_ref().unwrap().matrices[1], [9; 64]);
        decoder.finish();
        assert_eq!(out(&mut decoder), [(0, 10), (1, 20), (2, 30)]);

        // It says nothing about a stream of another size, or about another film.
        let larger = config(&stream(2), [None; 2]);
        let packet = [&larger[..larger.len() - 10], &*gray(Intra, 20)].concat();
        assert_eq!(decoder.decode(&packet, 3), Err(Error::Damaged));
        assert_eq!(decoder.configure(&bad[..extension]), Ok(()));
        assert_eq!(decoder.decode(&gray(Intra, 20), 4), Err(Error::Damaged));
    }
}

#[test]
fn bits_without_a_meaning_can_be_anything() {
    let named = Sequence {
        window: Some([16, 16]),
        ..stream(1)
    };
    let [mut stream, mut group, mut predicted] = [
        config(&named, [None; 2]),
        group(true, false),
        gray(Predicted, 20),
    ];
    let clear = |bytes: &mut [u8], at: usize, bits: u8| {
        assert_eq!(bytes[at] & bits, bits);
        bytes[at] ^= bits;
    };
    // The ones that only keep zeros apart, in both extensions and in the head of a group.
    clear(&mut stream, 19, 1);
    clear(&mut stream, 31, 2);
    clear(&mut group, 5, 8);
    // How far vectors reach, which MPEG-2 says in the extension.
    clear(&mut predicted, 7, 3);
    clear(&mut predicted, 8, 128);
    let mut decoder = Decoder::default();
    let packet = [stream, group, gray(Intra, 10)].concat();
    assert_eq!(decoder.decode(&packet, 0), Ok(()));
    assert!(decoder.closed && decoder.colors().is_some());
    assert_eq!(decoder.decode(&predicted, 1), Ok(()));
    decoder.finish();
    assert_eq!(out(&mut decoder), [(0, 10), (1, 20)]);
}

#[test]
fn a_stream_without_a_config_describes_itself() {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.decode(&gray(Intra, 10), 0), Err(Error::Damaged));
    let packet = [config(&stream(1), [None; 2]), gray(Intra, 20)].concat();
    assert_eq!(play(&mut decoder, &[(1, packet)]), [(1, 20)]);
}

#[test]
fn a_lost_picture_does_not_make_the_others_late() {
    for lost in [
        vec![],
        vec![7; 30],
        group(true, false),
        head(&usual(Predicted)),
    ] {
        let packets = [
            (0, gray(Intra, 10)),
            (1, gray(Predicted, 20)),
            (2, lost),
            (3, gray(Predicted, 40)),
            (4, gray(Predicted, 50)),
        ];
        let shown = play(&mut started(&stream(1)), &packets);
        assert_eq!(shown, [(0, 10), (1, 20), (3, 40), (4, 50)]);
    }
}

/// The frame of a stream with two fields, and one of its fields.
fn field(kind: Kind, lower: bool) -> Head {
    Head {
        lower: Some(lower),
        plain: false,
        upper_first: false,
        at_once: false,
        ..usual(kind)
    }
}

#[test]
fn two_fields_are_the_lines_of_one_picture() {
    let sequence = Sequence {
        progressive: false,
        ..stream(2)
    };
    let [upper, lower] = [false, true].map(|lower| field(Intra, lower));
    let show = |packets: &[Vec<u8>]| {
        let mut decoder = started(&sequence);
        for (time, packet) in (0..).zip(packets) {
            assert_eq!(decoder.decode(packet, time), Ok(()));
        }
        decoder.finish();
        let lines = |shown: Shown| {
            let plane = &shown.picture.planes[0];
            let lines = plane.samples.chunks(plane.stride).map(|line| line[0]);
            (
                shown.time,
                shown.damaged,
                shown.fields,
                lines.collect::<Vec<_>>(),
            )
        };
        std::iter::from_fn(|| decoder.shown().map(lines)).collect::<Vec<_>>()
    };
    let fields = |upper_first| Fields {
        apart: true,
        upper_first,
        count: 2,
    };
    let both = [10, 90].repeat(16);
    let shown = show(&[[rows(&upper, &[10]), rows(&lower, &[90])].concat()]);
    assert_eq!(shown, [(0, false, fields(true), both.clone())]);
    let shown = show(&[rows(&lower, &[90]), rows(&upper, &[10])]);
    assert_eq!(shown, [(0, false, fields(false), both.clone())]);

    // Without the other one, the lines are there twice.
    let shown = show(&[
        rows(&lower, &[70]),
        rows(&lower, &[90]),
        rows(&upper, &[10]),
    ]);
    assert_eq!(shown[0], (0, true, fields(false), vec![70; 32]));
    assert_eq!(shown[1], (1, false, fields(false), both));
    // One between two pictures is none, and it is shown earlier.
    let shown = show(&[rows(&upper, &[70]), rows(&field(Between, true), &[90])]);
    assert_eq!(shown, [(1, true, fields(true), vec![70; 32])]);
}

#[test]
fn a_lost_field_costs_nothing_but_its_picture() {
    let sequence = Sequence {
        progressive: false,
        ..stream(2)
    };
    let one = |number, lower, level| {
        let head = Head {
            number,
            ..field(Intra, lower)
        };
        rows(&head, &[level])
    };
    // The upper field of the second picture is missing.
    let packets = [
        one(0, false, 10),
        one(0, true, 20),
        one(1, true, 30),
        one(2, false, 40),
        one(2, true, 50),
    ];
    let show = |packets: &[Vec<u8>]| {
        let mut decoder = started(&sequence);
        for (time, packet) in (0..).zip(packets) {
            assert_eq!(decoder.decode(packet, time), Ok(()));
        }
        decoder.finish();
        let lines = |shown: Shown| {
            let plane = &shown.picture.planes[0];
            let line = |at: usize| plane.samples[at * plane.stride];
            ([line(0), line(1)], shown.damaged)
        };
        std::iter::from_fn(|| decoder.shown().map(lines)).collect::<Vec<_>>()
    };
    let expected = [([10, 20], false), ([30, 30], true), ([40, 50], false)];
    assert_eq!(show(&packets), expected);
    // The numbers begin again with every group.
    for front in [group(true, false), config(&sequence, [None; 2])] {
        let next = [front, one(0, false, 40)].concat();
        let packets = [one(0, true, 30), next, one(0, true, 50)];
        assert_eq!(show(&packets), expected[1..]);
    }
    // Two in one packet belong together, whatever they say.
    let both = [one(0, false, 10), one(1, true, 20)].concat();
    assert_eq!(show(&[both]), expected[..1]);
}

#[test]
fn a_picture_says_how_long_it_stays() {
    let head = |repeated, upper_first, at_once| Head {
        repeated,
        upper_first,
        at_once,
        ..usual(Intra)
    };
    let count = |head: Head, progressive| {
        let sequence = Sequence {
            progressive,
            ..stream(2)
        };
        let mut decoder = started(&sequence);
        assert_eq!(decoder.decode(&rows(&head, &[10, 20]), 0), Ok(()));
        decoder.finish();
        let fields = decoder.shown().unwrap().fields;
        assert_eq!(
            (fields.apart, fields.upper_first),
            (!head.at_once, head.upper_first)
        );
        fields.count
    };
    // Films that were stretched for television, where some fields come twice.
    assert_eq!(count(head(false, true, true), false), 2);
    assert_eq!(count(head(true, true, true), false), 3);
    assert_eq!(count(head(true, false, true), false), 3);
    assert_eq!(count(head(false, false, false), false), 2);
    // Without fields, whole pictures come two or three times.
    assert_eq!(count(head(false, false, true), true), 2);
    assert_eq!(count(head(true, false, true), true), 4);
    assert_eq!(count(head(true, true, true), true), 6);
}

#[test]
fn a_search_stream_has_only_averages() {
    let sequence = Sequence {
        old: true,
        ..stream(2)
    };
    let packets = [10, 40].map(|level| (level.into(), rows(&Head::new(Averages), &[level, 90])));
    let mut decoder = started(&sequence);
    for (time, packet) in &packets {
        assert_eq!(decoder.decode(packet, *time), Ok(()));
        // Nothing waits, because nothing comes between.
        let shown = decoder.shown().unwrap();
        assert_eq!((shown.time, shown.damaged), (*time, false));
        assert_eq!(levels(&shown), [*time as u8, 90]);
    }
    // MPEG-2 has no such pictures.
    let mut decoder = started(&stream(2));
    let head = Head {
        extended: true,
        ..Head::new(Averages)
    };
    assert_eq!(
        decoder.decode(&rows(&head, &[10, 90]), 0),
        Err(Error::Damaged)
    );
}

/// Go so many samples to the right.
fn right(pen: &mut Pen, tables: &Tables, steps: i8, rest: u32) {
    put(pen, &tables.motion, |own| own == steps);
    pen.write(rest, 1);
    put(pen, &tables.motion, |own| own == 0);
}

/// FFmpeg forgets here that such a vector counts whole samples.
#[test]
fn a_macroblock_that_is_left_out_moves_like_the_last_one() {
    let sequence = Sequence {
        old: true,
        width: 80,
        ..stream(1)
    };
    let tables = Tables::default();
    for whole in [false, true] {
        let mut decoder = started(&sequence);
        let first = Head::new(Intra);
        let content = row(&first, 0, &[10, 50, 90, 130, 170]);
        let packet = [head(&first), content].concat();
        assert_eq!(decoder.decode(&packet, 0), Ok(()));
        assert_eq!(decoder.decode(&packet, 2), Ok(()));
        // 16 steps to the right, twice nothing, and then 16 steps back.
        let between = Head {
            reach: [[2; 2]; 2],
            whole: [whole; 2],
            ..Head::new(Between)
        };
        let mut pen = begun(0);
        let forward = |shape: super::tables::Shape| shape.sides == [true, false] && !shape.coded;
        let shapes = &tables.shapes[Between as usize];
        put(&mut pen, &tables.distance, |distance| {
            matches!(distance, Distance::Steps(1))
        });
        put(&mut pen, shapes, forward);
        right(&mut pen, &tables, 8, 1);
        put(&mut pen, &tables.distance, |distance| {
            matches!(distance, Distance::Steps(4))
        });
        put(&mut pen, shapes, forward);
        right(&mut pen, &tables, -8, 1);
        let packet = [head(&between), pen.bytes].concat();
        assert_eq!(decoder.decode(&packet, 1), Ok(()));
        let shown: Vec<_> = std::iter::from_fn(|| decoder.shown()).collect();
        let samples = &shown[1].picture.planes[0].samples;
        let seen: Vec<_> = samples[..80].iter().step_by(8).copied().collect();
        if whole {
            assert_eq!(seen, [50, 50, 90, 90, 130, 130, 170, 170, 170, 170]);
        } else {
            assert_eq!(seen, [10, 50, 50, 90, 90, 130, 130, 170, 170, 170]);
        }
    }
}

/// FFmpeg takes it for damage. The standard only forbids it if the colors are not tall.
#[test]
fn a_macroblock_with_tall_colors_can_say_that_no_block_is_different() {
    let tables = Tables::default();
    for tall in [false, true] {
        let sequence = Sequence { tall, ..stream(1) };
        let mut decoder = started(&sequence);
        let gray = |pen: &mut Pen| {
            change(pen, &tables, &usual(Intra), -28);
            if tall {
                // Two more blocks of color.
                for _ in 0..2 {
                    put(pen, &tables.averages[1], |own| own == 0);
                    let (code, length) = tables.events[0].end;
                    pen.write(code, length);
                }
            }
        };
        let mut pen = begun(0);
        gray(&mut pen);
        let packet = [head(&usual(Intra)), pen.bytes].concat();
        assert_eq!(decoder.decode(&packet, 0), Ok(()));
        let mut pen = begun(0);
        put(&mut pen, &tables.distance, |distance| {
            matches!(distance, Distance::Steps(1))
        });
        let shapes = &tables.shapes[Predicted as usize];
        put(&mut pen, shapes, |shape| {
            shape.coded && shape.sides == [false; 2] && !shape.intra
        });
        put(&mut pen, &tables.blocks, |blocks| blocks == 0);
        if tall {
            pen.write(0, 2);
        }
        let packet = [head(&usual(Predicted)), pen.bytes].concat();
        assert_eq!(decoder.decode(&packet, 1), Ok(()));
        decoder.finish();
        assert!(!decoder.shown().unwrap().damaged);
        let shown = decoder.shown().unwrap();
        assert_eq!((levels(&shown), shown.damaged), (vec![100], false));
        assert_eq!(shown.picture.planes[1].samples, [128; 64]);
    }
}

#[test]
fn tall_colors_become_as_low_as_others() {
    let plane = |stride: usize, lines: &[u8]| Plane {
        stride,
        samples: lines.iter().flat_map(|line| vec![*line; stride]).collect(),
    };
    let tall = plane(
        8,
        &[0, 10, 21, 30, 100, 110, 120, 131, 0, 0, 0, 0, 0, 0, 0, 255],
    );
    let picture = Picture {
        width: 16,
        height: 16,
        planes: [plane(16, &[7; 16]), tall.clone(), tall],
    };
    let together = halved(&picture, false);
    assert_eq!(together.planes[0], picture.planes[0]);
    assert_eq!(
        together.planes[1],
        plane(8, &[5, 26, 105, 126, 0, 0, 0, 128])
    );
    assert_eq!(together.planes[2], together.planes[1]);
    // The lines of two moments must not mix.
    let apart = halved(&picture, true);
    assert_eq!(apart.planes[1], plane(8, &[11, 20, 110, 121, 0, 0, 0, 128]));
}

/// The parts of a picture with four rows, each as bright as its number.
fn four(kind: Kind, levels: [i32; 4]) -> [Vec<u8>; 5] {
    let head = usual(kind);
    let part = |at: usize| row(&head, at as u8, &[levels[at]]);
    let first = super::random::head(&head);
    [first, part(0), part(1), part(2), part(3)]
}

#[test]
fn a_damaged_part_shows_the_last_picture_and_costs_nothing_but_itself() {
    for kind in [Intra, Predicted] {
        let mut good = four(kind, [50, 60, 70, 80]);
        let whole = good.concat();
        // A code that does not exist, one part that is not there, and one that is nowhere.
        good[2].truncate(5);
        good[2].extend([0, 0, 2]);
        let broken = good.concat();
        good[2].clear();
        let missing = good.concat();
        good[2] = row(&usual(kind), 5, &[60]);
        let outside = good.concat();
        for packet in [broken, missing, outside] {
            let mut decoder = started(&stream(4));
            let first = four(Intra, [10, 20, 30, 40]).concat();
            assert_eq!(decoder.decode(&first, 0), Ok(()));
            assert_eq!(decoder.decode(&packet, 1), Ok(()));
            assert_eq!(decoder.decode(&whole, 2), Ok(()));
            decoder.finish();
            let shown: Vec<_> = std::iter::from_fn(|| decoder.shown()).collect();
            let seen = shown.iter().map(|shown| (levels(shown), shown.damaged));
            let expected = [
                (vec![10, 20, 30, 40], false),
                (vec![50, 20, 70, 80], true),
                (vec![50, 60, 70, 80], false),
            ];
            assert!(seen.eq(expected), "{kind:?}");
        }
    }
}

#[test]
fn a_damaged_part_shows_another_picture_if_there_is_none_before() {
    // The second field of the first picture takes the lines of the first one.
    let sequence = Sequence {
        progressive: false,
        ..stream(4)
    };
    let mut decoder = started(&sequence);
    let [upper, lower] = [false, true].map(|lower| field(Intra, lower));
    let packet = [rows(&upper, &[10, 20]), rows(&lower, &[30])].concat();
    assert_eq!(decoder.decode(&packet, 0), Ok(()));
    decoder.finish();
    let shown = decoder.shown().unwrap();
    let plane = &shown.picture.planes[0];
    let line = |at: usize| plane.samples[at * plane.stride];
    assert_eq!([line(0), line(1), line(32), line(33)], [10, 30, 20, 20]);
    assert!(shown.damaged);

    // One between two others takes that of the later one.
    let mut decoder = started(&stream(2));
    let first = [group(true, false), rows(&usual(Intra), &[10, 20])].concat();
    assert_eq!(decoder.decode(&first, 1), Ok(()));
    assert_eq!(decoder.decode(&rows(&usual(Between), &[30]), 0), Ok(()));
    let shown = decoder.shown().unwrap();
    assert_eq!((levels(&shown), shown.damaged), (vec![30, 20], true));
}

#[test]
fn a_row_that_nobody_sees_can_be_missing() {
    // Three rows are enough for it, but a stream with fields has an even number.
    for (height, damaged) in [(48, false), (49, true)] {
        let sequence = Sequence {
            height,
            progressive: false,
            ..stream(1)
        };
        let mut decoder = started(&sequence);
        let packet = rows(&usual(Intra), &[10, 20, 30]);
        assert_eq!(decoder.decode(&packet, 0), Ok(()));
        decoder.finish();
        let shown = decoder.shown().unwrap();
        assert_eq!(
            (levels(&shown), shown.damaged),
            (vec![10, 20, 30, 128], damaged)
        );
    }
}

#[test]
fn a_damaged_first_picture_is_gray_where_it_is_missing() {
    let mut decoder = started(&stream(4));
    let mut packet = four(Intra, [50, 60, 70, 80]);
    packet[3].truncate(4);
    assert_eq!(decoder.decode(&packet.concat(), 0), Ok(()));
    decoder.finish();
    let shown = decoder.shown().unwrap();
    assert_eq!(
        (levels(&shown), shown.damaged),
        (vec![50, 60, 128, 80], true)
    );
}

#[test]
fn a_picture_cannot_ask_for_any_amount_of_work() {
    let intra = usual(Intra);
    let mut packet = head(&intra);
    for level in 0..100 {
        packet.extend(row(&intra, 0, &[level]));
    }
    // Some files have a part twice. After that, nobody listens any more.
    let shown = play(&mut started(&stream(1)), &[(0, packet)]);
    assert_eq!(shown, [(0, 1)]);
}

#[test]
fn a_packet_cannot_ask_for_any_number_of_pictures() {
    let packet = gray(Intra, 10).repeat(1000);
    let mut decoder = started(&stream(1));
    assert_eq!(decoder.decode(&packet, 0), Err(Error::Damaged));
    decoder.finish();
    assert_eq!(out(&mut decoder), [(0, 10)]);
    assert!(decoder.made.len() < 9);
}

#[test]
fn a_very_high_picture_counts_its_rows_with_more_bits() {
    let intra = usual(Intra);
    let tables = Tables::default();
    // One number is enough for up to 2800 lines.
    for (rows, has_more) in [(175, false), (176, true), (180, true)] {
        let mut packet = head(&intra);
        for at in 0..rows {
            let mut pen = if has_more {
                let mut pen = Pen::start(at % 128 + 1);
                pen.write((at / 128).into(), 3);
                pen
            } else {
                Pen::start(at + 1)
            };
            pen.write(1, 5);
            pen.write(0, 1);
            change(&mut pen, &tables, &intra, i32::from(at) - 128);
            packet.extend(pen.bytes);
        }
        let mut decoder = started(&stream(rows.into()));
        assert_eq!(decoder.decode(&packet, 0), Ok(()));
        decoder.finish();
        let shown = decoder.shown().unwrap();
        assert!(!shown.damaged && levels(&shown).into_iter().eq(0..rows));
    }
}

#[test]
fn a_part_can_leave_out_more_macroblocks_than_a_code_can_say() {
    let sequence = Sequence {
        width: 16 * 35,
        ..stream(1)
    };
    let tables = Tables::default();
    let mut decoder = started(&sequence);
    let first = [head(&usual(Intra)), row(&usual(Intra), 0, &[10; 35])].concat();
    assert_eq!(decoder.decode(&first, 0), Ok(()));
    // The first macroblock, 33 that are left out, and the last one.
    let predicted = usual(Predicted);
    let mut pen = begun(0);
    change(&mut pen, &tables, &predicted, 50 - 128);
    put(&mut pen, &tables.distance, |distance| {
        distance == Distance::Far
    });
    change(&mut pen, &tables, &predicted, 90 - 128);
    let packet = [head(&predicted), pen.bytes].concat();
    assert_eq!(decoder.decode(&packet, 1), Ok(()));
    decoder.finish();
    let shown: Vec<_> = std::iter::from_fn(|| decoder.shown()).collect();
    let samples = shown[1].picture.planes[0].samples[..16 * 35].iter();
    let mut expected = [10; 35];
    (expected[0], expected[34]) = (50, 90);
    assert!(samples.step_by(16).eq(&expected) && !shown[1].damaged);
}

#[test]
fn a_part_of_an_old_stream_can_go_on_in_the_next_row() {
    for old in [true, false] {
        let sequence = Sequence { old, ..stream(3) };
        let intra = Head {
            extended: !old,
            ..Head::new(Intra)
        };
        let packet = [head(&intra), row(&intra, 0, &[10, 20, 30])].concat();
        let mut decoder = started(&sequence);
        assert_eq!(decoder.decode(&packet, 0), Ok(()));
        decoder.finish();
        let shown = decoder.shown().unwrap();
        let expected = if old {
            vec![10, 20, 30]
        } else {
            vec![10, 128, 128]
        };
        assert_eq!((levels(&shown), shown.damaged), (expected, !old));
    }
}

#[test]
fn a_stream_says_how_large_it_is() {
    let size = |width, height| {
        let sequence = Sequence {
            width,
            height,
            ..stream(1)
        };
        describe(&config(&sequence, [None; 2])).map(|(size, _)| size)
    };
    assert_eq!(size(720, 576), Some([720, 576]));
    assert_eq!(size(1919, 1080), Some([1919, 1080]));
    // Two bits more than the head has room for.
    assert_eq!(size(4100, 2200), Some([4100, 2200]));
    // More than any level allows, which would only cost memory.
    assert_eq!(size(8000, 8000), None);
    assert_eq!(size(0, 576), None);
    assert_eq!(describe(&[]), None);
    assert_eq!(describe(&gray(Intra, 10)), None);
    // What follows the first picture is not about it.
    let first = [config(&stream(1), [None; 2]), gray(Intra, 10)].concat();
    let both = [first, config(&stream(2), [None; 2])].concat();
    assert_eq!(describe(&both), Some(([16, 16], (1, 1))));
}

#[test]
fn a_stream_says_how_wide_a_sample_is() {
    let shape = |old, ratio, [width, height]: [usize; 2], window| {
        let sequence = Sequence {
            old,
            ratio,
            width,
            height,
            window,
            ..stream(1)
        };
        let (_, shape) = describe(&config(&sequence, [None; 2])).unwrap();
        shape
    };
    // MPEG-1 has a number for samples.
    assert_eq!(shape(true, 1, [320, 240], None), (1, 1));
    assert_eq!(shape(true, 8, [352, 288], None), (10_000, 9157));
    assert_eq!(shape(true, 12, [352, 240], None), (200, 219));
    for forbidden in [0, 15] {
        assert_eq!(shape(true, forbidden, [352, 240], None), (1, 1));
    }
    // MPEG-2 has one for the whole picture.
    assert_eq!(shape(false, 1, [720, 576], None), (1, 1));
    assert_eq!(shape(false, 2, [720, 576], None), (16, 15));
    assert_eq!(shape(false, 3, [720, 576], None), (64, 45));
    assert_eq!(shape(false, 2, [720, 480], None), (8, 9));
    assert_eq!(shape(false, 3, [720, 480], None), (32, 27));
    assert_eq!(shape(false, 4, [1920, 800], None), (221, 240));
    // Or for the part of it that a television shows.
    assert_eq!(shape(false, 2, [720, 576], Some([704, 576])), (12, 11));
    assert_eq!(shape(false, 3, [1920, 1088], Some([1920, 1080])), (1, 1));
    // The sides that a DVD cuts off for narrow televisions belong to the picture.
    assert_eq!(shape(false, 3, [720, 576], Some([540, 576])), (64, 45));
    assert_eq!(shape(false, 3, [720, 480], Some([0, 480])), (32, 27));
}

#[test]
fn streams_that_nobody_can_decode_are_recognized() {
    let good = config(&stream(1), [None; 2]);
    assert_eq!(examine(&good), Ok(Some(([16, 16], (1, 1)))));
    assert_eq!(examine(&[]), Ok(None));
    // Colors as wide as the brightness.
    let mut wide = good.clone();
    wide[17] |= 0b110;
    // Layers that make a picture better. They have an extension of their own.
    let layers = [&*good, &[0, 0, 1, EXTENSION, 0x50, 0]].concat();
    for bad in [wide, layers] {
        assert_eq!(examine(&bad), Err(Error::Unsupported));
        assert_eq!(describe(&bad), None);
        let mut decoder = Decoder::default();
        assert_eq!(decoder.configure(&bad), Err(Error::Unsupported));
        let packet = [bad, gray(Intra, 10)].concat();
        assert_eq!(decoder.decode(&packet, 0), Err(Error::Unsupported));
        decoder.finish();
        assert_eq!(decoder.shown(), None);
    }
}

#[test]
fn a_stream_can_name_its_colors() {
    let mut decoder = started(&stream(1));
    assert_eq!(decoder.colors(), None);
    let named = Sequence {
        window: Some([16, 16]),
        ..stream(1)
    };
    assert_eq!(decoder.configure(&config(&named, [None; 2])), Ok(()));
    let names = Some([5, 6, 7]);
    assert_eq!(decoder.colors(), Some(Colors { full: false, names }));
    // The next one names none.
    assert_eq!(decoder.configure(&config(&stream(1), [None; 2])), Ok(()));
    assert_eq!(decoder.colors(), None);
}

#[test]
fn numbers_for_frequencies_hold_until_the_stream_describes_itself_again() {
    let own = [9; 64];
    let mut decoder = started(&stream(1));
    let standard = decoder.sequence.as_ref().unwrap().matrices;
    assert_eq!(
        (&standard[0][..3], standard[1]),
        (&[8, 16, 19][..], [16; 64])
    );
    assert_eq!(
        decoder.configure(&config(&stream(1), [None, Some(own)])),
        Ok(())
    );
    let matrices = |decoder: &Decoder| decoder.sequence.as_ref().unwrap().matrices;
    assert_eq!(matrices(&decoder), [standard[0], own, standard[0], own]);
    // An extension of a picture changes one of four. That for the brightness holds for the
    // colors as well.
    let mut pen = Pen::start(EXTENSION);
    pen.write(3, 4);
    pen.write(1, 1);
    for _ in 0..64 {
        pen.write(7, 8);
    }
    pen.write(0, 3);
    let packet = [head(&usual(Intra)), pen.bytes].concat();
    assert_eq!(decoder.decode(&packet, 0), Ok(()));
    assert_eq!(matrices(&decoder), [[7; 64], own, [7; 64], own]);
    assert_eq!(decoder.configure(&config(&stream(1), [None; 2])), Ok(()));
    assert_eq!(matrices(&decoder), standard);
}

#[test]
fn units_begin_wherever_a_start_code_is() {
    let dice = &mut Dice(1);
    let mut found = 0;
    for _ in 0..5000 {
        let length = dice.below(40);
        let data: Vec<u8> = (0..length).map(|_| dice.below(3) as u8).collect();
        // The plain way: look at every place.
        let mut expected = Vec::new();
        let mut at = 0;
        while at + 4 <= data.len() {
            if data[at..at + 3] == [0, 0, 1] {
                let from = at + 4;
                let codes = data[from..].windows(4);
                let next = codes.into_iter().position(|bytes| bytes[..3] == [0, 0, 1]);
                at = next.map_or(data.len(), |next| from + next);
                expected.push((data[from - 1], &data[from..at]));
            } else {
                at += 1;
            }
        }
        found += expected.len();
        assert_eq!(units(&data).collect::<Vec<_>>(), expected, "{data:?}");
    }
    assert!(found > 1000, "{found}");
}
