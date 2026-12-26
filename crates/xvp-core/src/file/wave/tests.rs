use super::*;
use crate::file::id3::tests as id3;
use crate::file::{self, File, Opening, Part, damage};

fn word(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut all = [&name[..], &word(body.len() as u32), body].concat();
    all.resize(all.len().next_multiple_of(2), 0);
    all
}

/// The same with the highest byte first.
fn first(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut all = chunk(name, body);
    all[4..8].reverse();
    all
}

fn wav(chunks: &[Vec<u8>]) -> Vec<u8> {
    chunk(b"RIFF", &[b"WAVE", &chunks.concat()[..]].concat())
}

fn aiff(kind: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
    first(b"FORM", &[kind, &chunks.concat()[..]].concat())
}

/// A WAVEFORMATEX with a block of this many bytes.
fn blocks(tag: u16, channels: u16, rate: u32, block: u16, bits: u16) -> Vec<u8> {
    let half = |value: u16| value.to_le_bytes();
    let speed = word(rate * u32::from(block));
    let numbers = [&half(tag)[..], &half(channels), &word(rate), &speed];
    [&numbers.concat()[..], &half(block), &half(bits)].concat()
}

fn format(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    blocks(tag, channels, rate, channels * bits.div_ceil(8), bits)
}

/// The long form, with a mask for the speakers and a name for the codec.
fn extensible(tag: u16, channels: u16, bits: u16, mask: u32) -> Vec<u8> {
    let name = b"\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71";
    let mut all = format(0xfffe, channels, 48_000, bits);
    all.extend([22, 0, bits as u8, 0]);
    all.extend([&word(mask)[..], &tag.to_le_bytes(), name].concat());
    all
}

/// The chunk `COMM` for a rate that is a multiple of 125 Hz.
fn common(channels: u16, count: u32, bits: u16, rate: u32, codec: &[u8]) -> Vec<u8> {
    let zeros = rate.leading_zeros();
    let exponent = (16_383 + 31 - zeros) as u16;
    let numbers = [&channels.to_be_bytes()[..], &count.to_be_bytes()];
    let rate = [&(rate << zeros).to_be_bytes()[..], &[0; 4]].concat();
    let rest = [&bits.to_be_bytes()[..], &exponent.to_be_bytes(), &rate];
    first(
        b"COMM",
        &[&numbers.concat()[..], &rest.concat(), codec].concat(),
    )
}

/// The chunk `SSND` for sound that begins somewhat later.
fn sound(skip: usize, data: &[u8]) -> Vec<u8> {
    let numbers = [&(skip as u32).to_be_bytes()[..], &[0; 4]].concat();
    first(b"SSND", &[&numbers[..], &vec![9; skip], data].concat())
}

/// Bytes that differ from their neighbours.
fn noise(count: usize) -> Vec<u8> {
    (0..count as u32).map(|at| (at * 7 / 3) as u8).collect()
}

fn open(bytes: &[u8]) -> File {
    file::open_only(bytes).expect("a file that this reader understands")
}

fn read(file: &File, bytes: &[u8], seconds: f64) -> Vec<Sample> {
    file::samples(file, bytes, 0, seconds)
}

/// All bytes of the packets.
fn joined(samples: &[Sample], bytes: &[u8]) -> Vec<u8> {
    let part = |sample: &Sample| &bytes[sample.offset as usize..][..sample.size as usize];
    samples.iter().map(part).collect::<Vec<_>>().concat()
}

/// Open a file as a host does, and tell what it had to read. `bytes` holds the parts of
/// the file that are not zero.
fn follow(size: u64, bytes: &[(u64, &[u8])]) -> (Option<File>, Vec<(u64, usize)>) {
    let mut opening = Opening::new(size);
    opening.equipped();
    opening.alone();
    let mut reads = Vec::new();
    let mut step = opening.start();
    loop {
        let (offset, count) = match step {
            Step::Done(file) => return (file, reads),
            Step::Read { offset, count } => (offset, count),
        };
        assert!(offset + count as u64 <= size, "{offset} {count}");
        assert!(count > 0 && reads.len() < 2000);
        reads.push((offset, count));
        let mut here = vec![0; count];
        for &(at, part) in bytes {
            for (at, &byte) in (at..).zip(part) {
                let place = at.checked_sub(offset);
                if let Some(place) = place.and_then(|place| here.get_mut(place as usize)) {
                    *place = byte;
                }
            }
        }
        step = opening.provide(&here);
    }
}

#[test]
fn plain_sound_comes_in_packets_of_25_milliseconds() {
    let data = noise(4 * 3000);
    let bytes = wav(&[
        chunk(b"fmt ", &format(1, 2, 44_100, 16)),
        chunk(b"data", &data),
    ]);
    let file = open(&bytes);
    assert_eq!(file.format(), "wav");
    let about = file.about();
    assert_eq!((about.origin, about.duration), (0., 3000. / 44_100.));
    let [track] = &about.tracks[..] else {
        panic!("one track");
    };
    assert_eq!((track.codec, track.kind), ("pcm_s16le", file::Kind::Audio));
    assert_eq!((track.sample_rate, track.channels), (44_100, 2));
    assert_eq!((track.scale, track.grain), (44_100, 1));
    assert!(track.config.is_empty() && track.records.is_empty());
    let samples = read(&file, &bytes, 0.);
    let shape = |sample: &Sample| (sample.time, sample.duration, sample.size);
    let shapes: Vec<_> = samples.iter().map(shape).collect();
    // Always whole samples, so a little less than 25 ms.
    let expected = [(0, 1102, 4408), (1102, 1102, 4408), (2204, 796, 3184)];
    assert_eq!(shapes, expected);
    assert!(samples.iter().all(|sample| sample.key && !sample.more));
    assert_eq!(joined(&samples, &bytes), data);
}

#[test]
fn a_seek_begins_shortly_before_the_moment() {
    let data = noise(2 * 80_000);
    let bytes = wav(&[
        chunk(b"fmt ", &format(1, 1, 8000, 16)),
        chunk(b"data", &data),
    ]);
    let file = open(&bytes);
    for (seconds, first) in [
        (f64::MIN, 0),
        (0., 0),
        (0.1, 0),
        (0.124, 0),
        (0.126, 200),
        (5., 39_200),
        (9.99, 79_000),
        (10., 79_200),
    ] {
        let samples = read(&file, &bytes, seconds);
        assert_eq!(samples[0].time, first, "{seconds}");
        assert_eq!(joined(&samples, &bytes), data[2 * first as usize..]);
    }
    assert!(read(&file, &bytes, 10.2).is_empty());
    assert!(read(&file, &bytes, f64::MAX).is_empty());
}

#[test]
fn a_packet_has_whole_samples_and_is_never_large() {
    // The rate, how many channels of 64 bits, and how many samples a packet has.
    for (rate, channels, count) in [(1, 1, 1), (39, 1, 1), (81, 2, 2), (768_000, 64, 2048)] {
        let data = vec![0; 8 * usize::from(channels) * 5000];
        let bytes = wav(&[
            chunk(b"fmt ", &format(3, channels, rate, 64)),
            chunk(b"data", &data),
        ]);
        let first = read(&open(&bytes), &bytes, 0.)[0];
        assert_eq!(first.duration, count, "{rate}");
        assert_eq!(u64::from(first.size), 8 * u64::from(channels) * count);
    }
}

#[test]
fn every_kind_of_plain_sound_has_the_name_that_others_give_it() {
    let codec = |format: &[u8]| {
        let bytes = wav(&[chunk(b"fmt ", format), chunk(b"data", &[0; 1200])]);
        let file = file::open_only(&bytes)?;
        Some(file.about().tracks[0].codec)
    };
    for (tag, bits, name) in [
        (1, 8, "pcm_u8"),
        (1, 12, "pcm_s16le"),
        (1, 16, "pcm_s16le"),
        (1, 20, "pcm_s24le"),
        (1, 24, "pcm_s24le"),
        (1, 32, "pcm_s32le"),
        (3, 32, "pcm_f32le"),
        (3, 64, "pcm_f64le"),
        (6, 8, "pcm_alaw"),
        (7, 8, "pcm_mulaw"),
    ] {
        assert_eq!(codec(&format(tag, 2, 48_000, bits)), Some(name));
        assert_eq!(codec(&extensible(tag, 2, bits, 3)), Some(name));
    }
    for unknown in [
        // Floating point with 16 bits, no bits at all, and too many of them.
        format(3, 1, 48_000, 16),
        format(1, 1, 48_000, 0),
        format(1, 1, 48_000, 40),
        // Samples of 24 bits in 32 can have them at either end.
        blocks(1, 1, 48_000, 4, 24),
        // No channels, more than there are, and no rate.
        format(1, 0, 48_000, 16),
        format(1, 65, 48_000, 16),
        format(1, 1, 0, 16),
        format(1, 1, 800_000, 16),
        // Another codec, and names that stand for none.
        format(0x161, 2, 48_000, 16),
        extensible(0x161, 2, 16, 3),
        format(0xfffe, 2, 48_000, 16),
        format(1, 1, 48_000, 16)[..14].to_vec(),
        // Cool Edit has floating point under the name of whole numbers.
        [&format(1, 2, 48_000, 32)[..], &[2, 0, 1, 0]].concat(),
    ] {
        assert_eq!(codec(&unknown), None);
    }
    let mut name = extensible(1, 2, 16, 3);
    *name.last_mut().unwrap() = 0;
    assert_eq!(codec(&name), None);
}

#[test]
fn something_packed_that_calls_itself_plain_is_declined() {
    // The first words of DTS with 16 and with 14 bits, and of a burst for a receiver.
    let kinds = [
        [0x7ffe, 0x8001, 0xfc3c],
        [0x1fff, 0xe800, 0x07f1],
        [0xf872, 0x4e1f, 0x0001],
    ];
    // How far apart they are, where the first one is, and how many of them there are.
    let opens = |words: [u16; 3], apart: usize, first: usize, count: usize| {
        let packed = |write: fn(u16) -> [u8; 2]| {
            let mut data = noise(60_000);
            for number in 0..count {
                let at = first + number * apart;
                data[at..at + 6].copy_from_slice(&words.map(write).concat());
            }
            data
        };
        let format = chunk(b"fmt ", &format(1, 2, 48_000, 16));
        let wav = wav(&[format, chunk(b"data", &packed(u16::to_le_bytes))]);
        let common = common(2, 0, 16, 48_000, b"");
        let aiff = aiff(b"AIFF", &[common, sound(0, &packed(u16::to_be_bytes))]);
        let opens = file::open_only(&wav).is_some();
        assert_eq!(file::open_only(&aiff).is_some(), opens);
        opens
    };
    for words in kinds {
        assert!(!opens(words, 2048, 0, 20));
        assert!(!opens(words, 6144, 1002, 5));
        // One of them can be there by chance.
        assert!(opens(words, 2048, 600, 1));
    }
    // A tone of full loudness jumps like that too, but it stays there.
    assert!(opens([0x7ffe, 0x8001, 0x8001], 100, 0, 200));
}

#[test]
fn a_mask_says_which_speakers_the_channels_are_for() {
    let layout = |channels, mask| {
        let bytes = wav(&[
            chunk(b"fmt ", &extensible(1, channels, 16, mask)),
            chunk(b"data", &[0; 960]),
        ]);
        open(&bytes).about().tracks[0].records.clone()
    };
    // The way in which QuickTime says it: a map of bits, and no list.
    let expected = b"\0\0\0\0\0\x01\0\0\0\0\x06\x0f\0\0\0\0".to_vec();
    assert_eq!(layout(6, 0x60f), [(*b"chan", expected)]);
    assert_eq!(layout(1, 4).len(), 1);
    // Too few speakers, too many, none, and one that has no other name.
    for (channels, mask) in [(6, 0x3), (2, 0x3f), (2, 0), (2, 0x4_0001)] {
        assert_eq!(layout(channels, mask), [], "{mask:x}");
    }
}

#[test]
fn aiff_has_the_highest_byte_first() {
    let data = noise(4 * 2000);
    let bytes = aiff(
        b"AIFF",
        &[common(2, 2000, 16, 44_100, b""), sound(0, &data)],
    );
    let file = open(&bytes);
    assert_eq!(file.format(), "aiff");
    let track = &file.about().tracks[0];
    assert_eq!((track.codec, track.channels), ("pcm_s16be", 2));
    assert_eq!((track.sample_rate, track.scale), (44_100, 44_100));
    assert_eq!(file.about().duration, 2000. / 44_100.);
    assert_eq!(joined(&read(&file, &bytes, 0.), &bytes), data);
    // The chunks can have any order, and the sound can begin later. Only so much of it
    // counts as the file says.
    let bytes = aiff(b"AIFF", &[sound(10, &data), common(2, 1500, 16, 8000, b"")]);
    let file = open(&bytes);
    assert_eq!(file.about().duration, 1500. / 8000.);
    assert_eq!(joined(&read(&file, &bytes, 0.), &bytes), data[..6000]);
}

#[test]
fn aiff_can_name_its_codec() {
    let codec = |kind: &[u8; 4], bits: u16, name: &[u8]| {
        let data = vec![0; 1200];
        let bytes = aiff(kind, &[common(2, 0, bits, 48_000, name), sound(0, &data)]);
        let file = file::open_only(&bytes)?;
        let samples = read(&file, &bytes, 0.);
        assert_eq!(joined(&samples, &bytes), data);
        Some(file.about().tracks[0].codec)
    };
    for (bits, name) in [
        (8, "pcm_s8"),
        (16, "pcm_s16be"),
        (20, "pcm_s24be"),
        (24, "pcm_s24be"),
        (32, "pcm_s32be"),
    ] {
        assert_eq!(codec(b"AIFF", bits, b""), Some(name));
        // The name also has a longer form for people.
        assert_eq!(
            codec(b"AIFC", bits, b"NONE\x0enot compressed\0"),
            Some(name)
        );
        assert_eq!(codec(b"AIFC", bits, b"twos\0\0"), Some(name));
    }
    for (bits, short, name) in [
        (8, b"sowt", "pcm_s8"),
        (16, b"sowt", "pcm_s16le"),
        (24, b"sowt", "pcm_s24le"),
        (32, b"sowt", "pcm_s32le"),
        (8, b"raw ", "pcm_u8"),
        (24, b"in24", "pcm_s24be"),
        (32, b"in32", "pcm_s32be"),
        (32, b"fl32", "pcm_f32be"),
        (32, b"FL32", "pcm_f32be"),
        (64, b"fl64", "pcm_f64be"),
        (64, b"FL64", "pcm_f64be"),
        // These say how many bits the sound had before.
        (16, b"alaw", "pcm_alaw"),
        (16, b"ALAW", "pcm_alaw"),
        (16, b"ulaw", "pcm_mulaw"),
        (16, b"ULAW", "pcm_mulaw"),
    ] {
        assert_eq!(codec(b"AIFC", bits, short), Some(name));
    }
    for (bits, short) in [(16, b"ima4"), (16, b"raw "), (0, b"NONE"), (40, b"NONE")] {
        assert_eq!(codec(b"AIFC", bits, short), None);
    }
    assert_eq!(codec(b"AIFC", 16, b"NO"), None);
}

#[test]
fn aiff_has_a_chunk_for_the_speakers() {
    let layout = b"\0\x79\0\x06\0\0\0\0\0\0\0\0";
    let bytes = aiff(
        b"AIFF",
        &[
            common(6, 100, 16, 48_000, b""),
            first(b"CHAN", layout),
            sound(0, &[0; 1200]),
        ],
    );
    let expected = [&[0; 4], &layout[..]].concat();
    let file = open(&bytes);
    assert_eq!(file.about().tracks[0].records, [(*b"chan", expected)]);
}

#[test]
fn a_long_file_has_its_lengths_in_a_chunk_of_its_own() {
    for name in [b"RF64", b"BW64"] {
        let long = 5_000_000_000_u64;
        let sizes = [long + 72, long, long / 4, 0].map(u64::to_le_bytes);
        let head = [
            &name[..],
            &[0xff; 4],
            b"WAVE",
            &chunk(b"ds64", &sizes.concat()[..28]),
            &chunk(b"fmt ", &format(1, 2, 48_000, 16)),
            b"data\xff\xff\xff\xff",
        ]
        .concat();
        // A chunk with tags lies behind the sound.
        let start = head.len() as u64;
        let list = chunk(b"LIST", &[&b"INFO"[..], &chunk(b"INAM", b"One")].concat());
        let size = start + long + list.len() as u64;
        let (file, reads) = follow(size, &[(0, &head), (start + long, &list)]);
        let file = file.unwrap();
        assert_eq!(file.about().duration, long as f64 / 192_000.);
        assert_eq!(file.about().tags.text, [("title", "One".to_owned())]);
        assert_eq!(reads.len(), 2);
        let mut cursor = file.seek(0, 26_000.1).unwrap();
        let Step::Done(Some(sample)) = file.next(&mut cursor) else {
            panic!("a packet without a look at the file");
        };
        assert_eq!(sample.time, 26_000 * 48_000);
        assert_eq!(sample.offset, start + 26_000 * 192_000);
        // Whatever stands in the place that is too small for it does not count.
        for other in [0_u32, 1000] {
            let mut head = head.clone();
            head.truncate(start as usize - 4);
            head.extend(other.to_le_bytes());
            let (file, _) = follow(size, &[(0, &head), (start + long, &list)]);
            let file = file.unwrap();
            assert_eq!(file.about().duration, long as f64 / 192_000.);
            assert_eq!(file.about().tags.text.len(), 1);
        }
        // Without its length, the sound has all of the rest.
        let mut unknown = head.clone();
        unknown[28..36].fill(0);
        let (file, _) = follow(size, &[(0, &unknown)]);
        let samples = (size - start) / 4;
        assert_eq!(file.unwrap().about().duration, samples as f64 / 48_000.);
    }
}

#[test]
fn sound_of_an_unknown_length_goes_on_to_the_end() {
    let data = noise(2 * 5000);
    // The lengths of the file and of the sound, as programs write them that cannot go back.
    for (whole, size) in [
        (0, 0),
        (36, 0),
        (u32::MAX, 0),
        (0, u32::MAX),
        (u32::MAX, u32::MAX),
        (0x7fff_ffff, 0x7fff_ffff),
    ] {
        let mut bytes = wav(&[
            chunk(b"fmt ", &format(1, 1, 8000, 16)),
            chunk(b"data", &data),
        ]);
        bytes[4..8].copy_from_slice(&word(whole));
        bytes[40..44].copy_from_slice(&word(size));
        let file = open(&bytes);
        assert_eq!(file.about().duration, 5000. / 8000., "{whole:x} {size:x}");
        assert_eq!(joined(&read(&file, &bytes, 0.), &bytes), data);
    }
    for size in [0, u32::MAX] {
        let mut bytes = aiff(b"AIFF", &[common(1, 0, 16, 8000, b""), sound(0, &data)]);
        let at = bytes.windows(4).position(|name| name == b"SSND").unwrap() + 4;
        bytes[4..8].copy_from_slice(&size.to_be_bytes());
        bytes[at..at + 4].copy_from_slice(&size.to_be_bytes());
        let file = open(&bytes);
        assert_eq!(file.about().duration, 5000. / 8000.);
        assert_eq!(joined(&read(&file, &bytes, 0.), &bytes), data);
    }
}

#[test]
fn a_file_without_sound_is_declined() {
    let head = chunk(b"fmt ", &format(1, 1, 8000, 16));
    let list = chunk(b"LIST", &[&b"INFO"[..], &chunk(b"INAM", b"One")].concat());
    let none = chunk(b"data", &[]);
    for chunks in [
        vec![head.clone()],
        vec![head.clone(), none.clone()],
        // The chunks behind it show that nothing is missing.
        vec![head.clone(), none, list],
        // Less than one sample.
        vec![head.clone(), chunk(b"data", &[1])],
        vec![chunk(b"data", &[0; 100])],
        // Nobody can tell which of them counts.
        vec![head.clone(), head, chunk(b"data", &[0; 100])],
    ] {
        assert!(file::open_only(&wav(&chunks)).is_none());
    }
    let common = common(1, 0, 16, 8000, b"");
    assert!(file::open_only(&aiff(b"AIFF", &[common.clone(), sound(0, &[])])).is_none());
    assert!(file::open_only(&aiff(b"AIFF", &[common.clone(), first(b"SSND", b"ab")])).is_none());
    let mut late = sound(0, &[0; 100]);
    late[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(file::open_only(&aiff(b"AIFF", &[common, late])).is_none());
}

#[test]
fn what_comes_behind_the_sound_does_not_change_it() {
    let data = noise(1000);
    let check = |bytes: &[u8]| {
        let file = open(bytes);
        assert_eq!(file.about().duration, 500. / 8000.);
        assert_eq!(file.about().tags.text.len(), 1);
        assert_eq!(joined(&read(&file, bytes, 0.), bytes), data);
    };
    let head = |rate| chunk(b"fmt ", &format(1, 1, rate, 16));
    let sound = |data: &[u8]| chunk(b"data", data);
    let list = || chunk(b"LIST", &[&b"INFO"[..], &chunk(b"INAM", b"One")].concat());
    check(&wav(&[head(8000), sound(&data), head(16_000), list()]));
    check(&wav(&[head(8000), sound(&data), sound(&data), list()]));
    check(&wav(&[head(8000), sound(&data), sound(b""), list()]));
    // Nor does a chunk of nothing before it.
    check(&wav(&[head(8000), sound(b""), sound(&data), list()]));
    let common = |rate| common(1, 0, 16, rate, b"");
    let sound = || self::sound(0, &data);
    let name = || first(b"NAME", b"One");
    check(&aiff(b"AIFF", &[common(8000), sound(), sound(), name()]));
    let late = [sound(), common(8000), common(16_000), name()];
    check(&aiff(b"AIFF", &late));
    // Here the description comes last, and nobody can tell what it is about.
    let bytes = aiff(b"AIFF", &[sound(), sound(), common(8000)]);
    assert!(file::open_only(&bytes).is_none());
}

#[test]
fn a_file_that_was_cut_off_plays_as_far_as_it_goes() {
    let data = noise(4 * 1000);
    let bytes = wav(&[
        chunk(b"fmt ", &format(1, 2, 8000, 16)),
        chunk(b"data", &data),
    ]);
    for left in [1, 2, 3, 4, 900] {
        let part = &bytes[..bytes.len() - left];
        let file = open(part);
        let samples = (data.len() - left) / 4;
        assert_eq!(file.about().duration, samples as f64 / 8000.);
        assert_eq!(joined(&read(&file, part, 0.), part), data[..samples * 4]);
    }
}

#[test]
fn a_chunk_of_an_odd_length_has_a_byte_behind_it() {
    let data = noise(301);
    let list = [
        &b"INFO"[..],
        &chunk(b"INAM", b"One"),
        &chunk(b"IART", b"Two!"),
    ]
    .concat();
    let bytes = wav(&[
        chunk(b"note", b"odd"),
        chunk(b"fmt ", &format(1, 1, 8000, 8)),
        chunk(b"data", &data),
        chunk(b"LIST", &list),
    ]);
    let file = open(&bytes);
    assert_eq!(joined(&read(&file, &bytes, 0.), &bytes), data);
    let tags = [("title", "One".to_owned()), ("artist", "Two!".to_owned())];
    assert_eq!(file.about().tags.text, tags);
}

#[test]
fn tags_and_a_cover_come_from_every_place() {
    let jpeg = b"\xff\xd8\xff\xe0 a picture";
    let picture = [&b"\0image/jpeg\0\x03\0"[..], jpeg].concat();
    let frames = [
        id3::entry(3, "TIT2", b"\0Other"),
        id3::entry(3, "TALB", b"\0Album"),
        id3::entry(3, "APIC", &picture),
    ];
    let tag = id3::tag(3, 0, &frames);
    let check = |bytes: &[u8], expected: &[(&str, &str)]| {
        let file = open(bytes);
        let about = file.about();
        let text = about.tags.text.iter();
        let text: Vec<_> = text.map(|(field, text)| (*field, &text[..])).collect();
        assert_eq!(text, expected);
        let Part { offset, size } = about.cover.unwrap();
        assert_eq!(&bytes[offset as usize..][..size], jpeg);
    };
    let list = chunk(b"LIST", &[&b"INFO"[..], &chunk(b"INAM", b"One")].concat());
    let head = chunk(b"fmt ", &format(1, 1, 8000, 8));
    let data = chunk(b"data", &noise(1000));
    // The first one counts. Other lists have no tags.
    let other = chunk(b"LIST", b"adtlINAM\x03\0\0\0Two\0");
    let expected = [("title", "One"), ("album", "Album")];
    for name in [b"id3 ", b"ID3 "] {
        let tag = chunk(name, &tag);
        let front = [&other, &list, &tag, &head, &data].map(Clone::clone);
        check(&wav(&front), &expected);
        let back = [&head, &data, &other, &list, &tag].map(Clone::clone);
        check(&wav(&back), &expected);
    }
    let chunks = [
        common(1, 0, 8, 8000, b""),
        sound(0, &noise(1000)),
        first(b"NAME", b"One"),
        first(b"AUTH", b"Two"),
        first(b"(c) ", b"Three\0"),
        first(b"ANNO", b"Four"),
        first(b"ID3 ", &tag),
    ];
    let expected = [
        ("title", "One"),
        ("artist", "Two"),
        ("copyright", "Three"),
        ("album", "Album"),
    ];
    check(&aiff(b"AIFF", &chunks), &expected);
}

#[test]
fn a_file_opens_with_one_read_and_one_more_for_what_is_behind_the_sound() {
    let head = chunk(b"fmt ", &format(1, 2, 48_000, 16));
    let mut bytes = wav(&[head, chunk(b"data", &noise(2_000_000))]);
    let size = bytes.len() as u64;
    let (file, reads) = follow(size, &[(0, &bytes[..100])]);
    assert!(file.is_some());
    assert_eq!(reads, [(0, 256 * 1024)]);
    // A large cover takes a look at its start, and one at what follows.
    let picture = [&b"\0image/jpeg\0\x03\0\xff\xd8\xff"[..], &[7; 100_000]].concat();
    let frames = [
        id3::entry(3, "APIC", &picture),
        id3::entry(3, "TIT2", b"\0One"),
    ];
    bytes.extend(chunk(b"id3 ", &id3::tag(3, 0, &frames)));
    let (file, reads) = follow(bytes.len() as u64, &[(0, &bytes)]);
    let file = file.unwrap();
    assert_eq!(file.about().tags.text.len(), 1);
    assert_eq!(file.about().cover.unwrap().size, 100_003);
    assert_eq!(reads.len(), 3, "{reads:?}");
    assert!(reads[1..].iter().all(|&(_, count)| count <= 16 * 1024));
    // The end of the file would be the last to arrive from a server that cannot seek.
    let mut opening = Opening::new(bytes.len() as u64);
    opening.equipped();
    opening.alone();
    opening.in_order();
    let Step::Done(Some(file)) = opening.provide(&bytes[..256 * 1024]) else {
        panic!("a file that opens with one read");
    };
    assert!(file.about().tags.text.is_empty());
    // Nobody waits for the end of a long row of chunks.
    bytes.truncate(size as usize);
    for _ in 0..100 {
        bytes.extend(chunk(b"note", &[0; 40_000]));
    }
    let (file, reads) = follow(bytes.len() as u64, &[(0, &bytes)]);
    assert!(file.is_some());
    assert_eq!(reads.len(), 9);
}

#[test]
fn adpcm_comes_in_the_blocks_that_a_decoder_wants() {
    let extra = |bytes: &[u8]| [&(bytes.len() as u16).to_le_bytes()[..], bytes].concat();
    let coefficients: Vec<_> = (0..30).collect();
    for (tag, name, samples, config) in [
        (0x11, "adpcm_ima_wav", 505, &[0xf9, 1][..]),
        (2, "adpcm_ms", 500, &coefficients[..]),
    ] {
        let format = blocks(tag, 1, 22_050, 256, 4);
        let format = [&format[..], &extra(config), b"more"].concat();
        let data = noise(256 * 10);
        let made = |count: u32, data: &[u8]| {
            wav(&[
                chunk(b"fmt ", &format),
                chunk(b"fact", &word(count)),
                chunk(b"data", data),
            ])
        };
        // The last block is not full.
        let bytes = made(9 * samples + 7, &data);
        let file = open(&bytes);
        let track = &file.about().tracks[0];
        assert_eq!((track.codec, track.sample_rate), (name, 22_050));
        assert_eq!(track.config, config);
        let total = u64::from(9 * samples + 7);
        assert_eq!(file.about().duration, total as f64 / 22_050.);
        let packets = read(&file, &bytes, 0.);
        assert_eq!(packets.len(), 10);
        for (number, packet) in packets.iter().enumerate() {
            assert_eq!(packet.time, number as i64 * i64::from(samples));
            assert_eq!(packet.size, 256);
            let duration = if number < 9 { samples } else { 7 };
            assert_eq!(packet.duration, duration.into());
        }
        assert_eq!(joined(&packets, &bytes), data);
        // 0.2 s are 4410 samples, and 0.1 s less are 2205.
        let from = 2205 / i64::from(samples) * i64::from(samples);
        assert_eq!(read(&file, &bytes, 0.2)[0].time, from);
        // A number that is about something else does not count, nor does a part of a block.
        for count in [0, 9 * samples, 10 * samples + 1, u32::MAX] {
            let bytes = made(count, &data[..256 * 9 + 100]);
            let expected = if count == 9 * samples {
                count
            } else {
                9 * samples
            };
            assert_eq!(open(&bytes).about().duration, f64::from(expected) / 22_050.);
            assert_eq!(read(&open(&bytes), &bytes, 0.).len(), 9);
        }
    }
    let odd = [&blocks(0x11, 1, 22_050, 250, 4)[..], &extra(&[0, 0])].concat();
    let bytes = wav(&[chunk(b"fmt ", &odd), chunk(b"data", &[0; 1000])]);
    assert!(file::open_only(&bytes).is_none());
}

/// Frames of MP3 at 44.1 kHz, for these speeds in turn. Those of 128 kbit/s have a byte
/// more now and then, as from every encoder.
fn frames(speeds: &[u32], count: u32) -> Vec<Vec<u8>> {
    const SPEEDS: [u32; 14] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    let mut left = 0;
    let speeds = speeds.iter().cycle().zip(0..count);
    let made = speeds.map(|(&speed, number)| {
        let bytes = 144_000 * speed;
        left += bytes % 44_100;
        let padding = left / 44_100;
        left %= 44_100;
        let index = SPEEDS.iter().position(|known| *known == speed).unwrap() as u8 + 1;
        let mut frame = vec![number as u8; (bytes / 44_100 + padding) as usize];
        frame[..4].copy_from_slice(&[0xff, 0xfb, index << 4 | (padding as u8) << 1, 0]);
        frame
    });
    made.collect()
}

fn mpeg(frames: &[Vec<u8>], count: u32) -> Vec<u8> {
    let mut format = blocks(0x55, 2, 44_100, 1, 0);
    format[8..12].copy_from_slice(&word(16_000));
    wav(&[
        chunk(b"fmt ", &format),
        chunk(b"fact", &word(count)),
        chunk(b"data", &frames.concat()),
    ])
}

/// How many bytes a seek takes, and the first packet.
fn seek(file: &File, bytes: &[u8], seconds: f64) -> (usize, Sample) {
    let mut cursor = file.seek(0, seconds).unwrap();
    let mut reads = 0;
    loop {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => {
                cursor.provide(&bytes[offset as usize..][..count]);
                reads += count;
            }
            Step::Done(sample) => return (reads, sample.expect("a packet")),
        }
    }
}

#[test]
fn mp3_comes_in_whole_frames_and_a_seek_is_one_look() {
    let frames = frames(&[128], 3000);
    let bytes = mpeg(&frames, 3000 * 1152 - 500);
    let file = open(&bytes);
    let track = &file.about().tracks[0];
    assert_eq!((track.codec, track.channels), ("mp3", 2));
    assert_eq!((track.scale, track.sample_rate), (44_100, 44_100));
    assert!(track.config.is_empty());
    let count = 3000 * 1152 - 500;
    assert_eq!(file.about().duration, f64::from(count) / 44_100.);
    let packets = read(&file, &bytes, 0.);
    assert_eq!(packets.len(), 3000);
    for (number, (packet, frame)) in packets.iter().zip(&frames).enumerate() {
        assert_eq!(packet.time, number as i64 * 1152);
        assert_eq!((packet.duration, packet.key), (1152, true));
        assert_eq!(joined(&[*packet], &bytes), *frame);
    }
    for seconds in [0., 0.05, 0.11, 0.2, 1., 13.37, 40., 78.2, 78.36] {
        let (reads, first) = seek(&file, &bytes, seconds);
        assert!(reads <= 32 * 1024, "{reads}");
        let goal = ((seconds - 0.1_f64).max(0.) * 44_100.) as i64;
        assert_eq!(first, packets[(goal / 1152) as usize], "{seconds}");
    }
}

#[test]
fn frames_of_one_size_come_at_an_even_pace_too() {
    // Without the byte that keeps the speed, one second takes a little less.
    let frames: Vec<_> = (0..3000).map(|_| frames(&[128], 1).concat()).collect();
    assert!(frames.iter().all(|frame| frame.len() == 417));
    let bytes = mpeg(&frames, 3000 * 1152);
    let file = open(&bytes);
    assert_eq!(file.about().duration, 3000. * 1152. / 44_100.);
    let packets = read(&file, &bytes, 0.);
    assert_eq!(packets.len(), 3000);
    let (reads, first) = seek(&file, &bytes, 60.1);
    assert!(reads <= 32 * 1024, "{reads}");
    assert_eq!(first, packets[60 * 44_100 / 1152]);
}

#[test]
fn the_time_of_a_frame_is_right_even_if_the_header_is_not() {
    // At one speed until far behind the first read, and at others.
    let mut later = frames(&[128], 1000);
    later.extend(frames(&[320], 1000));
    let mixed = frames(&[128, 64, 128, 192], 2000);
    // No count, one that does not fit, and one that fits by chance.
    let even = frames(&[128], 2000);
    let fits = mixed.concat().len() as u64 * 44_100 / 16_000;
    for (frames, count) in [
        (&later, 2000 * 1152),
        (&later, 0),
        (&mixed, 2000 * 1152),
        (&mixed, fits as u32),
        (&even, 0),
        (&even, 4000 * 1152),
    ] {
        let bytes = mpeg(frames, count);
        let file = open(&bytes);
        let packets = read(&file, &bytes, 0.);
        assert_eq!(packets.len(), 2000);
        for seconds in [0., 7., 33.3, 52.] {
            let (_, first) = seek(&file, &bytes, seconds);
            let goal = ((seconds - 0.1_f64).max(0.) * 44_100.) as i64;
            assert_eq!(first, packets[(goal / 1152) as usize], "{seconds}");
            assert_eq!(first.time, goal / 1152 * 1152);
        }
    }
}

#[test]
fn a_count_of_the_samples_of_all_channels_is_no_longer_than_the_sound() {
    let frames = frames(&[128], 3000);
    let bytes = mpeg(&frames, 2 * (3000 * 1152 - 500));
    let file = open(&bytes);
    let count = 3000 * 1152 - 500;
    assert_eq!(file.about().duration, f64::from(count) / 44_100.);
    let (reads, _) = seek(&file, &bytes, 60.);
    assert!(reads <= 32 * 1024, "{reads}");
}

#[test]
fn without_a_speed_the_first_frames_tell_how_long_the_sound_is() {
    let frames = frames(&[128, 64, 128, 192], 2000);
    let mut bytes = mpeg(&frames, 2000 * 1152);
    // FFmpeg has no speed for frames of many sizes.
    bytes[28..32].fill(0);
    let whole = 2000. * 1152. / 44_100.;
    assert_eq!(open(&bytes).about().duration, whole);
    // The beginning says little about the rest if that is counted.
    let mut loud = self::frames(&[256], 500);
    loud.extend(self::frames(&[64], 1000));
    let mut loud = mpeg(&loud, 1500 * 1152);
    loud[28..32].fill(0);
    assert_eq!(open(&loud).about().duration, 1500. * 1152. / 44_100.);
    // Half of the sound is missing, or nobody knew how much there would be.
    let half = &bytes[..bytes.len() / 2];
    let mut piped = bytes.clone();
    let at = bytes.windows(4).position(|name| name == b"fact").unwrap();
    piped[at + 8..at + 12].fill(0);
    piped[at + 16..at + 20].fill(0xff);
    for (bytes, seconds, count) in [(half, whole / 2., 999), (&piped[..], whole, 2000)] {
        let file = open(bytes);
        let duration = file.about().duration;
        assert!((duration - seconds).abs() < 0.1, "{duration} {seconds}");
        assert_eq!(read(&file, bytes, 0.).len(), count);
    }
    // Something else can come before the first frame, but not too much of it.
    for (much, opens) in [(60_000, true), (70_000, false)] {
        let late = [&vec![vec![0; much]][..], &frames].concat();
        let mut late = mpeg(&late, 0);
        assert_eq!(file::open_only(&late).is_some(), opens);
        late[28..32].fill(0);
        let file = file::open_only(&late);
        assert_eq!(
            file.is_some_and(|file| file.about().duration > whole),
            opens
        );
    }
}

#[test]
fn a_file_with_mp3_can_be_cut_off_or_damaged() {
    let frames = frames(&[128], 2000);
    let bytes = mpeg(&frames, 2000 * 1152);
    // The speed still holds, although a half is missing.
    let half = &bytes[..bytes.len() / 2];
    let file = open(half);
    let packets = read(&file, half, 0.);
    assert_eq!(packets.len(), 999);
    let (reads, first) = seek(&file, half, 20.1);
    assert!(
        reads <= 32 * 1024 && first == packets[20 * 44_100 / 1152],
        "{reads}"
    );
    // A frame that is gone leaves its time empty.
    let at = packets[1500 % 999].offset as usize;
    let mut damaged = bytes.clone();
    damaged[at] = 0;
    let file = open(&damaged);
    let found = read(&file, &damaged, 0.);
    assert_eq!(found.len(), 1999);
    let gap = found
        .windows(2)
        .find(|pair| pair[1].time - pair[0].time != 1152);
    assert_eq!(gap.unwrap()[1].time, (1500 % 999 + 1) * 1152);
    // Behind missing bytes, a frame has the same time after every seek.
    let at = frames[..1000].concat().len() + 100;
    for missing in [100, 300, 1500] {
        let mut damaged = bytes.clone();
        damaged.drain(at..at + missing);
        let file = open(&damaged);
        let found = read(&file, &damaged, 0.);
        for seconds in [20., 30., 50.] {
            let (_, first) = seek(&file, &damaged, seconds);
            assert!(found.contains(&first), "{missing} {seconds}: {first:?}");
        }
    }
    // What is no MPEG audio at all is declined.
    let noise = [
        chunk(b"fmt ", &blocks(0x55, 2, 44_100, 1, 0)),
        chunk(b"data", &noise(200_000)),
    ];
    assert!(file::open_only(&wav(&noise)).is_none());
}

#[test]
fn only_a_host_without_another_reader_gets_these_files() {
    let bytes = wav(&[
        chunk(b"fmt ", &format(1, 1, 8000, 16)),
        chunk(b"data", &[0; 100]),
    ]);
    assert!(file::open_only(&bytes).is_some());
    assert!(file::open(&bytes).is_none());
    assert!(file::open_equipped(&bytes).is_none());
    let mut alone = Opening::new(bytes.len() as u64);
    alone.alone();
    assert!(file::finish(alone, &bytes).is_none());
}

/// Small files of every kind.
fn all() -> Vec<Vec<u8>> {
    let list = chunk(b"LIST", &[&b"INFO"[..], &chunk(b"INAM", b"One")].concat());
    let tag = id3::tag(3, 0, &[id3::entry(3, "TIT2", b"\0Other")]);
    let sizes = [&372_u64.to_le_bytes()[..], &300_u64.to_le_bytes(), &[0; 12]].concat();
    let mut long = wav(&[
        chunk(b"ds64", &sizes),
        chunk(b"fmt ", &extensible(1, 6, 16, 0x3f)),
        chunk(b"data", &noise(300)),
    ]);
    long[..8].copy_from_slice(b"RF64\xff\xff\xff\xff");
    let packed = [&blocks(0x11, 1, 8000, 64, 4)[..], &[2, 0, 0x79, 0]].concat();
    vec![
        wav(&[
            list,
            chunk(b"fmt ", &format(1, 2, 8000, 16)),
            chunk(b"data", &noise(400)),
            chunk(b"id3 ", &tag),
        ]),
        long,
        wav(&[
            chunk(b"fmt ", &packed),
            chunk(b"fact", &word(500)),
            chunk(b"data", &noise(300)),
        ]),
        mpeg(&frames(&[32, 40], 4), 4 * 1152),
        aiff(
            b"AIFC",
            &[
                common(2, 100, 16, 8000, b"sowt\0\0"),
                first(b"NAME", b"One"),
                sound(3, &noise(400)),
                first(b"ID3 ", &tag),
            ],
        ),
    ]
}

#[test]
fn damage_does_no_harm() {
    for good in all() {
        assert!(file::open_only(&good).is_some());
        damage::numbers(&good);
    }
}

#[test]
fn a_length_without_sense_does_no_harm() {
    for bytes in all() {
        damage::lengths(&bytes);
    }
}
