use super::codes::Codes;
use super::random::{Parts, make};
use super::*;

/// Draws pictures of flat blocks with the usual codes. A step in them is one step of a sample.
#[derive(Clone)]
struct Pen {
    /// The marker that begins the picture.
    kind: u8,
    size: [usize; 2],
    /// The name of each component, and how often it occurs in a unit.
    parts: Vec<(u8, [usize; 2])>,
    /// What comes before the picture says something about itself.
    notes: Vec<u8>,
    interval: usize,
    is_late: bool,
}

/// Bytes, and the bits of one that is not full yet, behind a one.
struct Ink(Vec<u8>, u32);

impl Ink {
    fn bits(&mut self, bits: u32, count: u32) {
        for place in (0..count).rev() {
            self.1 = self.1 << 1 | (bits >> place & 1);
            if self.1 > 0xff {
                self.0.push(self.1 as u8);
                if self.1 == 0x1ff {
                    self.0.push(0);
                }
                self.1 = 1;
            }
        }
    }

    fn fill(&mut self) {
        while self.1 > 1 {
            self.bits(1, 1);
        }
    }

    fn code(&mut self, codes: &Codes, symbol: u8) {
        let all = codes.list();
        let (code, length, _) = all.into_iter().find(|code| code.2 == symbol).unwrap();
        self.bits(code, length);
    }

    /// A block that is so much brighter than the last one.
    fn flat(&mut self, table: usize, more: i32) {
        let tables = Tables::default();
        let size = 32 - more.unsigned_abs().leading_zeros();
        self.code(&tables.averages[table], size as u8);
        let bits = if more < 0 {
            more + (1 << size) - 1
        } else {
            more
        };
        self.bits(bits as u32, size);
        self.code(&tables.rest[table], 0);
    }
}

/// A segment with its length.
fn put(name: u8, body: &[u8]) -> Vec<u8> {
    let length = (body.len() as u16 + 2).to_be_bytes();
    [&[0xff, name], &length[..], body].concat()
}

/// Tables in which every frequency has the same step. Eight of them are one step of a sample.
fn steps(step: u8) -> Vec<u8> {
    [
        put(0xdb, &[&[0][..], &[step; 64]].concat()),
        put(0xdb, &[&[1][..], &[step; 64]].concat()),
    ]
    .concat()
}

impl Pen {
    fn new(width: usize, height: usize, often: &[[usize; 2]]) -> Self {
        Self {
            kind: 0xc0,
            size: [width, height],
            parts: (1..).zip(often.iter().copied()).collect(),
            notes: steps(8),
            interval: 0,
            is_late: false,
        }
    }

    fn with(mut self, note: &[u8]) -> Self {
        self.notes.extend(note);
        self
    }

    /// The segment that begins the picture.
    fn head(&self) -> Vec<u8> {
        let [width, height] = self.size.map(|side| (side as u16).to_be_bytes());
        let height = if self.is_late { [0, 0] } else { height };
        let mut body = [&[8], &height[..], &width, &[self.parts.len() as u8]].concat();
        for (at, (name, often)) in self.parts.iter().enumerate() {
            body.extend([*name, (often[0] << 4 | often[1]) as u8, at.min(1) as u8]);
        }
        put(self.kind, &body)
    }

    /// A picture with units of these values, one for each component. Zero is the middle.
    fn draw(&self, units: &[[i32; 3]]) -> Vec<u8> {
        let mut bytes = [&[0xff, 0xd8], &self.notes[..], &self.head()].concat();
        if self.interval > 0 {
            bytes.extend(put(0xdd, &(self.interval as u16).to_be_bytes()));
        }
        let mut body = vec![self.parts.len() as u8];
        for (at, (name, _)) in self.parts.iter().enumerate() {
            body.extend([*name, 0x11 * at.min(1) as u8]);
        }
        bytes.extend(put(0xda, &[&body[..], &[0, 63, 0]].concat()));
        let mut ink = Ink(bytes, 1);
        let mut last = [0; 3];
        for (at, unit) in units.iter().enumerate() {
            if self.interval > 0 && at > 0 && at % self.interval == 0 {
                ink.fill();
                ink.0
                    .extend([0xff, 0xd0 + (at / self.interval - 1) as u8 % 8]);
                last = [0; 3];
            }
            for (part, (_, often)) in self.parts.iter().enumerate() {
                for _ in 0..often[0] * often[1] {
                    ink.flat(part.min(1), unit[part] - last[part]);
                    last[part] = unit[part];
                }
            }
        }
        ink.fill();
        if self.is_late {
            ink.0
                .extend(put(0xdc, &(self.size[1] as u16).to_be_bytes()));
        }
        ink.0.extend([0xff, 0xd9]);
        ink.0
    }
}

const USUAL: [[usize; 2]; 3] = [[2, 2], [1, 1], [1, 1]];
const GRAY: [[usize; 2]; 1] = [[1, 1]];

/// The note of an AVI file that says which lines a field has.
fn polarity(odd_or_even: u8) -> Vec<u8> {
    put(0xe0, &[b"AVI1", &[odd_or_even][..], &[0; 9]].concat())
}

/// Where the first segment of a name begins.
fn place(packet: &[u8], name: u8) -> usize {
    let mut pairs = packet.windows(2);
    pairs.position(|two| two == [0xff, name]).unwrap()
}

/// Decode one packet, and take its picture.
fn show(decoder: &mut Decoder, packet: &[u8]) -> Shown {
    assert_eq!(decoder.decode(packet, 7), Ok(()));
    let shown = decoder.shown().unwrap();
    assert_eq!((shown.time, decoder.shown().is_none()), (7, true));
    shown
}

/// The first sample of each plane.
fn first(shown: &Shown) -> [u8; 3] {
    shown
        .picture
        .planes
        .each_ref()
        .map(|plane| plane.samples[0])
}

/// The brightness in the middle of each block of 8 by 8 in the first line of them.
fn row(shown: &Shown) -> Vec<u8> {
    let plane = &shown.picture.planes[0];
    let blocks = shown.picture.width.div_ceil(8);
    (0..blocks).map(|at| plane.samples[8 * at + 3]).collect()
}

/// The part of a picture that somebody sees.
fn same(one: &Picture, other: &Picture) -> bool {
    (one.width, one.height) == (other.width, other.height) && one.packed() == other.packed()
}

#[test]
fn a_made_up_film_decodes_to_the_same_pictures() {
    let mut decoder = Decoder::default();
    for seed in 0..200 {
        let made = make(seed, Parts::ALL, 4);
        // Nothing but tables stays from the last film.
        decoder.configure(&[]).unwrap();
        decoder.finish();
        for (packet, picture) in made.packets.iter().zip(&made.pictures) {
            let size = [picture.width, picture.height];
            assert_eq!(examine(packet), Ok(Some((size, (1, 1)))), "{seed}");
            let shown = show(&mut decoder, packet);
            assert!(!shown.damaged, "{seed}");
            assert!(same(&shown.picture, picture), "{seed} {:?}", made.parts);
        }
    }
}

#[test]
fn a_picture_is_as_bright_and_as_colorful_as_it_says() {
    let packet = Pen::new(20, 10, &USUAL).draw(&[[50, -20, 30], [-60, 0, 7]]);
    assert_eq!(describe(&packet), Some(([20, 10], (1, 1))));
    let shown = show(&mut Decoder::default(), &packet);
    assert!(!shown.damaged);
    assert_eq!((shown.picture.width, shown.picture.height), (20, 10));
    assert_eq!(row(&shown), [178, 178, 68]);
    assert_eq!(first(&shown), [178, 108, 158]);
    let [_, blue, red] = &shown.picture.planes;
    assert_eq!((blue.samples[8], red.samples[8]), (128, 135));
}

#[test]
fn a_gray_picture_has_no_colors() {
    // It says that it has four blocks in a unit, but that only counts next to others.
    let packet = Pen::new(16, 8, &[[2, 2]]).draw(&[[40, 0, 0], [-40, 0, 0]]);
    let packet = packet.as_slice();
    let mut decoder = Decoder::default();
    // A colorful one was here before.
    show(&mut decoder, &Pen::new(16, 8, &USUAL).draw(&[[0, 90, 90]]));
    let once = Pen::new(16, 8, &GRAY).draw(&[[40, 0, 0], [-40, 0, 0]]);
    let shown = show(&mut decoder, &once);
    assert_eq!(row(&shown), [168, 88]);
    assert_eq!(first(&shown), [168, 128, 128]);
    assert_eq!(examine(packet), Ok(Some(([16, 8], (1, 1)))));
}

#[test]
fn colors_use_all_values_unless_a_picture_says_otherwise() {
    let names = Some([2, 2, 5]);
    let mut decoder = Decoder::default();
    assert_eq!(decoder.colors(), Some(Colors { full: true, names }));
    let pen = Pen::new(8, 8, &GRAY);
    show(
        &mut decoder,
        &pen.clone().with(&put(0xfe, b"CS=ITU601")).draw(&[[0; 3]]),
    );
    assert_eq!(decoder.colors(), Some(Colors { full: false, names }));
    show(
        &mut decoder,
        &pen.with(&put(0xfe, b"a comment")).draw(&[[0; 3]]),
    );
    assert_eq!(decoder.colors(), Some(Colors { full: true, names }));
}

#[test]
fn tables_that_are_missing_are_the_usual_ones() {
    let mut pen = Pen::new(8, 8, &GRAY);
    pen.notes.clear();
    // The first number of table K.1 is 16, which makes two steps of a sample.
    let shown = show(&mut Decoder::default(), &pen.draw(&[[10, 0, 0]]));
    assert_eq!((row(&shown), shown.damaged), (vec![148], false));
}

#[test]
fn tables_count_until_there_are_others() {
    let mut decoder = Decoder::default();
    let with = Pen::new(8, 8, &GRAY);
    let mut without = with.clone();
    without.notes.clear();
    let without = without.draw(&[[10, 0, 0]]);
    assert_eq!(row(&show(&mut decoder, &with.draw(&[[10, 0, 0]]))), [138]);
    assert_eq!(row(&show(&mut decoder, &without)), [138]);
    // The file can have them for all pictures.
    decoder.configure(&steps(24)).unwrap();
    assert_eq!(row(&show(&mut decoder, &without)), [158]);
    decoder.configure(&[]).unwrap();
    assert_eq!(row(&show(&mut decoder, &without)), [148]);
}

#[test]
fn what_is_around_a_picture_does_not_matter() {
    let pen = Pen::new(8, 8, &GRAY);
    let small = Pen::new(32, 32, &GRAY).draw(&[[0; 3]; 16]);
    let notes = [
        put(0xe1, &small),
        put(0xe5, &[]),
        vec![0xff, 0xff, 0xff],
        put(0xef, &[0xff; 9]),
    ];
    let packet = pen.with(&notes.concat()).draw(&[[33, 0, 0]]);
    let packet = [
        &[0, 0xff, 0, 0xc0, 1],
        &packet[..],
        &[0, 0, 0xff, 0xff, 0xff, 0],
    ]
    .concat();
    assert_eq!(describe(&packet), Some(([8, 8], (1, 1))));
    let shown = show(&mut Decoder::default(), &packet);
    assert_eq!((row(&shown), shown.damaged), (vec![161], false));
}

#[test]
fn a_height_can_come_behind_the_first_scan() {
    let mut pen = Pen::new(8, 24, &GRAY);
    pen.is_late = true;
    let packet = pen.draw(&[[0; 3], [0; 3], [9, 0, 0]]);
    assert_eq!(describe(&packet), Some(([8, 24], (1, 1))));
    let shown = show(&mut Decoder::default(), &packet);
    assert_eq!((shown.picture.height, shown.damaged), (24, false));
    let plane = &shown.picture.planes[0];
    assert_eq!(plane.samples[20 * plane.stride], 137);
    // It never comes.
    let end = packet.len() - 8;
    assert_eq!(examine(&packet[..end]), Err(Error::Damaged));
    assert_eq!(
        Decoder::default().decode(&packet[..end], 0),
        Err(Error::Damaged)
    );
}

#[test]
fn two_fields_are_woven_by_what_they_say() {
    let field = |note: &[u8], value| Pen::new(8, 8, &GRAY).with(note).draw(&[[value, 0, 0]]);
    let [odd, even] = [1, 2].map(polarity);
    for (notes, lines) in [
        ([&odd[..], &even], [138, 148]),
        ([&even[..], &odd], [148, 138]),
        // The first one has the first line if nobody says so.
        ([&[][..], &[]], [138, 148]),
        ([&polarity(0)[..], &[]], [138, 148]),
        // One is enough.
        ([&even[..], &[]], [148, 138]),
        ([&[][..], &odd], [148, 138]),
        ([&[][..], &even], [138, 148]),
    ] {
        let packet = [field(notes[0], 10), field(notes[1], 20)].concat();
        assert_eq!(describe(&packet), Some(([8, 16], (1, 1))));
        let shown = show(&mut Decoder::default(), &packet);
        assert_eq!((shown.picture.height, shown.damaged), (16, false));
        let plane = &shown.picture.planes[0];
        let seen: Vec<_> = (0..16)
            .map(|line| plane.samples[line * plane.stride])
            .collect();
        assert_eq!(seen, lines.repeat(8), "{notes:?}");
    }
}

#[test]
fn a_smaller_picture_behind_the_first_is_not_a_field() {
    let large = Pen::new(16, 16, &GRAY).draw(&[[5, 0, 0]; 4]);
    let packet = [large, Pen::new(8, 8, &GRAY).draw(&[[0; 3]])].concat();
    assert_eq!(describe(&packet), Some(([16, 16], (1, 1))));
    let shown = show(&mut Decoder::default(), &packet);
    assert_eq!((shown.picture.height, first(&shown)[0]), (16, 133));
}

#[test]
fn a_lost_field_leaves_the_lines_of_the_last_picture() {
    let field = |note, value| {
        Pen::new(8, 8, &GRAY)
            .with(&polarity(note))
            .draw(&[[value, 0, 0]])
    };
    let mut decoder = Decoder::default();
    show(&mut decoder, &[field(1, 10), field(2, 20)].concat());
    let shown = show(&mut decoder, &field(2, 40));
    let plane = &shown.picture.planes[0];
    let seen = [0, 1, 2, 3].map(|line| plane.samples[line * plane.stride]);
    assert_eq!(
        (shown.picture.height, shown.damaged, seen),
        (16, true, [138, 168, 138, 168])
    );
    // The next whole one is right again.
    let shown = show(&mut decoder, &[field(1, 50), field(2, 60)].concat());
    assert_eq!((shown.damaged, first(&shown)[0]), (false, 178));
}

#[test]
fn a_field_that_breaks_off_at_once_does_not_make_the_picture_smaller() {
    let field = |note, value: i32| {
        let pen = Pen::new(64, 64, &GRAY).with(&polarity(note));
        pen.draw(&[[value, 0, 0]; 64])
    };
    let second = field(2, 20);
    let scan = place(&second, 0xda);
    let packet = [&field(1, 10)[..], &second[..scan]].concat();
    assert_eq!(describe(&packet), Some(([64, 128], (1, 1))));
    let shown = show(&mut Decoder::default(), &packet);
    assert_eq!((shown.picture.height, shown.damaged), (128, true));
    // Nothing was there before, so the other lines are the best guess.
    let plane = &shown.picture.planes[0];
    assert_eq!(
        [0, 1].map(|line| plane.samples[line * plane.stride]),
        [138, 138]
    );
}

#[test]
fn a_hole_in_a_field_shows_what_the_same_field_had_before() {
    let field = |note, values: [i32; 2]| {
        let mut pen = Pen::new(8, 16, &GRAY).with(&polarity(note));
        pen.interval = 1;
        pen.draw(&values.map(|value| [value, 0, 0]))
    };
    let mut decoder = Decoder::default();
    show(
        &mut decoder,
        &[field(1, [10, 20]), field(2, [30, 40])].concat(),
    );
    let mut broken = field(2, [70, 80]);
    broken.truncate(place(&broken, 0xd0));
    let shown = show(&mut decoder, &[field(1, [50, 60]), broken].concat());
    let plane = &shown.picture.planes[0];
    let seen = [0, 1, 30, 31].map(|line| plane.samples[line * plane.stride]);
    assert_eq!((seen, shown.damaged), ([178, 198, 188, 168], true));
}

/// Six blocks in a line, with a restart after every two, and the place of each stretch.
fn stretches(values: [i32; 6]) -> (Vec<u8>, [usize; 4]) {
    let mut pen = Pen::new(48, 8, &GRAY);
    pen.interval = 2;
    let packet = pen.draw(&values.map(|value| [value, 0, 0]));
    let marks = packet
        .windows(2)
        .enumerate()
        .filter(|(_, two)| two[0] == 0xff && (0xd0..0xd8).contains(&two[1]));
    let marks: Vec<_> = marks.map(|(at, _)| at).collect();
    let begin = place(&packet, 0xda) + 10;
    let end = packet.len() - 2;
    (packet, [begin, marks[0], marks[1], end])
}

#[test]
fn a_broken_stretch_costs_the_part_until_the_next_restart() {
    let (good, _) = stretches([1, 2, 3, 4, 5, 6]);
    let (mut bad, places) = stretches([11, 12, 13, 14, 15, 16]);
    // Nothing is left of the second one.
    bad.drain(places[1] + 2..places[2]);
    let mut decoder = Decoder::default();
    let shown = show(&mut decoder, &bad);
    assert_eq!(
        (row(&shown), shown.damaged),
        (vec![139, 140, 128, 128, 143, 144], true)
    );
    // What was there before is better than gray.
    let shown = show(&mut decoder, &good);
    assert_eq!(
        (row(&shown), shown.damaged),
        (vec![129, 130, 131, 132, 133, 134], false)
    );
    let shown = show(&mut decoder, &bad);
    assert_eq!(
        (row(&shown), shown.damaged),
        (vec![139, 140, 131, 132, 143, 144], true)
    );
    // But not after a jump.
    decoder.finish();
    assert_eq!(
        row(&show(&mut decoder, &bad)),
        [139, 140, 128, 128, 143, 144]
    );
}

#[test]
fn a_lost_stretch_does_not_move_those_behind_it() {
    let (good, _) = stretches([1, 2, 3, 4, 5, 6]);
    let (mut bad, places) = stretches([11, 12, 13, 14, 15, 16]);
    // The second one is missing with its marker.
    bad.drain(places[1]..places[2]);
    let mut decoder = Decoder::default();
    show(&mut decoder, &good);
    let shown = show(&mut decoder, &bad);
    assert_eq!(
        (row(&shown), shown.damaged),
        (vec![139, 140, 131, 132, 143, 144], true)
    );
}

#[test]
fn a_packet_that_is_cut_shows_what_is_there() {
    let (bad, places) = stretches([11, 12, 13, 14, 15, 16]);
    let shown = show(&mut Decoder::default(), &bad[..places[1]]);
    assert_eq!(
        (row(&shown), shown.damaged),
        (vec![139, 140, 128, 128, 128, 128], true)
    );
    // There is not even a scan.
    assert_eq!(
        Decoder::default().decode(&bad[..40], 0),
        Err(Error::Damaged)
    );
}

#[test]
fn a_component_without_a_scan_is_a_hole() {
    // The first scan has only one of three.
    let mut packet = Pen::new(16, 16, &USUAL).draw(&[[9, 9, 9]]);
    packet.truncate(place(&packet, 0xda));
    packet.extend(put(0xda, &[1, 1, 0, 0, 63, 0]));
    let mut ink = Ink(packet, 1);
    [9, 0, 0, 0].iter().for_each(|more| ink.flat(0, *more));
    ink.fill();
    let shown = show(&mut Decoder::default(), &ink.0);
    assert_eq!((first(&shown), shown.damaged), ([137, 128, 128], true));
}

#[test]
fn red_green_and_blue_become_brightness_and_colors() {
    let mut pen = Pen::new(8, 8, &[[1, 1]; 3]);
    // Red, with 255 of it and nothing of the others.
    let red = [[127, -128, -128]];
    let adobe = put(0xee, b"Adobe\0\x64\0\0\0\0\0");
    let shown = show(
        &mut Decoder::default(),
        &pen.clone().with(&adobe).draw(&red),
    );
    assert_eq!((first(&shown), shown.damaged), ([76, 85, 255], false));
    pen.parts
        .iter_mut()
        .zip(b"RGB")
        .for_each(|(part, name)| part.0 = *name);
    assert_eq!(
        first(&show(&mut Decoder::default(), &pen.draw(&red))),
        [76, 85, 255]
    );
    // Adobe can say that these names mean nothing.
    let plain = put(0xee, b"Adobe\0\x64\0\0\0\0\x01");
    let shown = show(&mut Decoder::default(), &pen.with(&plain).draw(&red));
    assert_eq!(first(&shown), [255, 0, 0]);
}

#[test]
fn what_this_decoder_does_not_know_is_unsupported() {
    let refused = |packet: &[u8]| {
        assert_eq!(examine(packet), Err(Error::Unsupported));
        assert_eq!(describe(packet), None);
        assert_eq!(
            Decoder::default().decode(packet, 0),
            Err(Error::Unsupported)
        );
        assert_eq!(
            Decoder::default().configure(packet),
            Err(Error::Unsupported)
        );
    };
    let pen = Pen::new(8, 8, &GRAY);
    // Without a loss, in layers, and with arithmetic codes.
    for kind in [
        0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf, 0xf7,
    ] {
        refused(
            &Pen {
                kind,
                ..pen.clone()
            }
            .draw(&[[0; 3]]),
        );
    }
    // Twelve bits.
    let mut packet = pen.draw(&[[0; 3]]);
    let head = place(&packet, 0xc0);
    packet[head + 4] = 12;
    refused(&packet);
    // Four components, as printers have them.
    packet[head + 4] = 8;
    let four = put(
        0xc0,
        &[8, 0, 8, 0, 8, 4, 1, 17, 0, 2, 17, 0, 3, 17, 0, 4, 17, 0],
    );
    refused(&[&packet[..head], &four].concat());
    // Red, green and blue that are not equally fine.
    let adobe = put(0xee, b"Adobe\0\x64\0\0\0\0\0");
    let packet = Pen::new(8, 8, &USUAL).with(&adobe).draw(&[[0; 3]]);
    assert_eq!(examine(&packet), Err(Error::Unsupported));
    assert_eq!(
        Decoder::default().decode(&packet, 0),
        Err(Error::Unsupported)
    );
}

#[test]
fn a_few_bytes_cannot_ask_for_much() {
    let huge = Pen::new(65_535, 65_535, &USUAL).draw(&[]);
    assert_eq!(examine(&huge), Err(Error::Unsupported));
    let mut decoder = Decoder::default();
    assert_eq!(decoder.decode(&huge, 0), Err(Error::Unsupported));
    let large = Pen::new(8192, 4352, &USUAL).draw(&[]);
    assert_eq!(examine(&large), Ok(Some(([8192, 4352], (1, 1)))));
    assert_eq!(decoder.decode(&large, 0), Err(Error::Damaged));
    assert!(decoder.made.is_empty());
}

#[test]
fn a_picture_does_not_have_scans_without_end() {
    let pen = Pen {
        kind: 0xc2,
        ..Pen::new(2048, 2048, &USUAL)
    };
    // An average that is the same takes a bit, and the end of 16384 blocks takes 15.
    let codes = [[0x00, 0x00], [0x10, 0xe0]]
        .map(|[table, symbol]| put(0xc4, &[&[table, 1], &[0; 15][..], &[symbol]].concat()));
    let averages = put(0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 0, 0]);
    let begin = [&[0xff, 0xd8], &codes.concat()[..], &pen.head(), &averages].concat();
    let begin = [begin, vec![0; 2048 * 2048 / 64 / 8 * 3 / 2]].concat();
    // All others only have the brightness.
    let scan = [put(0xda, &[1, 1, 0, 1, 63, 0]), vec![0; 8]].concat();
    let count = |scans: usize| {
        let packet = [&begin[..], &scan.repeat(scans - 1)].concat();
        show(&mut Decoder::default(), &packet).damaged
    };
    assert_eq!([1, 255, 256, 50_000].map(count), [false, false, true, true]);
}

#[test]
fn old_encoders_for_windows_store_a_picture_upside_down() {
    let mut pen = Pen::new(8, 16, &GRAY);
    pen.interval = 1;
    let draw = |text: &[u8], values: [i32; 2]| {
        let pen = pen.clone().with(&put(0xfe, text));
        pen.draw(&values.map(|value| [value, 0, 0]))
    };
    let ends = |shown: &Shown| {
        let plane = &shown.picture.planes[0];
        [0, 15].map(|line| plane.samples[line * plane.stride])
    };
    let mut decoder = Decoder::default();
    for (text, lines) in [
        (
            &b"Intel(R) JPEG Library, version [1.51.12.44]\0"[..],
            [138, 148],
        ),
        (b"Metasoft MJPEG Codec\0", [148, 138]),
        (b"Intel(R) JPEG Library, version 1,5,4,0\0", [148, 138]),
    ] {
        assert_eq!(ends(&show(&mut decoder, &draw(text, [10, 20]))), lines);
    }
    // What is missing comes from the same place of the last picture.
    let mut bad = draw(b"Metasoft MJPEG Codec\0", [30, 40]);
    bad.truncate(place(&bad, 0xd0));
    assert_eq!(ends(&show(&mut decoder, &bad)), [148, 158]);
}

#[test]
fn an_empty_packet_is_no_mistake_and_no_picture() {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.decode(&[], 0), Ok(()));
    assert!(decoder.shown().is_none());
    // One without a picture is.
    for packet in [
        &[0][..],
        &[0xff, 0xd8],
        &[0xff, 0xd8, 0xff, 0xd9],
        &steps(8),
    ] {
        assert_eq!(decoder.decode(packet, 0), Err(Error::Damaged));
        assert_eq!(examine(packet), Ok(None));
        assert!(decoder.shown().is_none());
    }
    let packet = Pen::new(8, 8, &GRAY).draw(&[[1, 0, 0]]);
    assert_eq!(row(&show(&mut decoder, &packet)), [129]);
}

#[test]
fn pictures_that_somebody_looks_at_stay_as_they_are() {
    let mut decoder = Decoder::default();
    let pen = Pen::new(8, 8, &GRAY);
    let kept: Vec<_> = (0..20)
        .map(|value| show(&mut decoder, &pen.draw(&[[value, 0, 0]])))
        .collect();
    assert!(
        (128..)
            .zip(&kept)
            .all(|(value, shown)| row(shown) == [value])
    );
    drop(kept);
    // Later ones use the same memory again.
    let places = |decoder: &mut Decoder| {
        let shown = show(decoder, &pen.draw(&[[0; 3]]));
        shown.picture.planes[0].samples.as_ptr() as usize
    };
    let mut all: Vec<_> = (0..100).map(|_| places(&mut decoder)).collect();
    assert!(decoder.made.len() <= MADE);
    all.sort_unstable();
    all.dedup();
    assert!(all.len() <= MADE, "{}", all.len());
}

#[test]
fn a_component_keeps_the_steps_that_it_began_with() {
    // Another table comes between the averages and their last bit.
    let pen = Pen {
        kind: 0xc2,
        ..Pen::new(8, 8, &GRAY)
    };
    let mut packet = [
        &[0xff, 0xd8],
        &steps(8)[..],
        &pen.head(),
        &put(0xda, &[1, 1, 0, 0, 0, 1]),
    ]
    .concat();
    let mut ink = Ink(std::mem::take(&mut packet), 1);
    ink.code(&Tables::default().averages[0], 3);
    ink.bits(5, 3);
    ink.fill();
    ink.0
        .extend([steps(80), put(0xda, &[1, 1, 0, 0, 0, 0x10])].concat());
    ink.bits(1, 1);
    ink.fill();
    let shown = show(&mut Decoder::default(), &ink.0);
    assert_eq!((row(&shown), shown.damaged), (vec![128 + 11], false));
}

#[test]
fn a_picture_without_its_averages_is_damaged() {
    let pen = Pen {
        kind: 0xc2,
        ..Pen::new(8, 8, &GRAY)
    };
    let begin = [&[0xff, 0xd8], &steps(8)[..], &pen.head()].concat();
    let mut averages = Ink(put(0xda, &[1, 1, 0, 0, 0, 0]), 1);
    averages.code(&Tables::default().averages[0], 0);
    averages.fill();
    // One frequency, and then the end.
    let mut rest = Ink(put(0xda, &[1, 1, 0, 1, 63, 0]), 1);
    rest.code(&Tables::default().rest[0], 1);
    rest.bits(1, 1);
    rest.code(&Tables::default().rest[0], 0);
    rest.fill();
    let mut decoder = Decoder::default();
    show(&mut decoder, &Pen::new(8, 8, &GRAY).draw(&[[50, 0, 0]]));
    // Details on gray are worse than what was there before.
    let shown = show(&mut decoder, &[&begin[..], &rest.0].concat());
    assert_eq!((row(&shown), shown.damaged), (vec![178], true));
    let shown = show(&mut decoder, &[&begin[..], &averages.0, &rest.0].concat());
    assert!(!shown.damaged);
    // Without the details there is still a picture, but not a good one.
    let empty = put(0xda, &[1, 1, 0, 1, 63, 0]);
    let shown = show(&mut decoder, &[&begin[..], &averages.0, &empty].concat());
    assert_eq!((row(&shown), shown.damaged), (vec![128], true));
}

#[test]
fn a_hole_in_a_scan_with_one_component_is_as_large_as_its_blocks() {
    let pen = Pen::new(32, 16, &USUAL);
    let begin = [
        &[0xff, 0xd8],
        &steps(8)[..],
        &pen.head(),
        &put(0xdd, &[0, 2]),
    ]
    .concat();
    // Every two blocks can get lost.
    let scan = |name: u8, blocks: usize, lost: Option<usize>| {
        let mut ink = Ink(put(0xda, &[1, name, 0, 0, 63, 0]), 1);
        for pair in 0..blocks / 2 {
            if pair > 0 {
                ink.0.extend([0xff, 0xcf + pair as u8]);
            }
            if lost != Some(pair) {
                ink.flat(0, 40);
                ink.flat(0, 0);
                ink.fill();
            }
        }
        ink.0
    };
    let mut decoder = Decoder::default();
    show(&mut decoder, &pen.draw(&[[10, 10, 10]; 2]));
    let packet = [
        &begin[..],
        &scan(1, 8, Some(1)),
        &scan(2, 2, None),
        &scan(3, 2, None),
    ];
    let shown = show(&mut decoder, &packet.concat());
    assert!(shown.damaged);
    let [bright, blue, _] = &shown.picture.planes;
    // The last two blocks of the first line of them.
    for (at, sample) in bright.samples.iter().enumerate() {
        let is_lost = at / 32 < 8 && at % 32 >= 16;
        assert_eq!(*sample, if is_lost { 138 } else { 168 }, "{at}");
    }
    assert!(blue.samples.iter().all(|sample| *sample == 168));
}

#[test]
fn a_large_picture_leaves_no_memory_behind() {
    let size = |decoder: &Decoder| {
        let room = &decoder.room;
        let blocks: usize = room.blocks.iter().map(|all| all.capacity() * 128).sum();
        let samples = room.planes.iter().map(|plane| plane.samples.capacity());
        blocks + samples.sum::<usize>()
    };
    let small = Pen::new(8, 8, &[[1, 1]; 3]).draw(&[[0; 3]]);
    let large = Pen {
        kind: 0xc2,
        ..Pen::new(512, 512, &[[1, 1]; 3])
    };
    let large = [large.draw(&[]), vec![0; 2000]].concat();
    let mut decoder = Decoder::default();
    show(&mut decoder, &large);
    assert!(size(&decoder) >= 512 * 512 * 3);
    show(&mut decoder, &small);
    assert!(size(&decoder) <= 1024, "{}", size(&decoder));
}
