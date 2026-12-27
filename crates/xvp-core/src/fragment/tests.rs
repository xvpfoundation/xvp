use super::*;
use crate::file::movie::tests::{Sketch, aac, atom, audio, avc, sound, turned, video, words};
use crate::file::movie::tests_fragments::{
    OWN, PICTURE, empty, fragment, media, movie, part, pictures,
};
use std::cell::Cell;

const SOUND: [u32; 6] = [0, 2, 1, 1024, 5, 0];

fn millis(value: i64) -> Time {
    Time::from_millis(value)
}

/// A header with pictures and sound.
fn both() -> Header {
    let tracks = [pictures(&[]), empty(audio(aac(&[0x12, 0x10])))];
    Header::read(&movie(&tracks, &[PICTURE, SOUND])).unwrap()
}

/// A header with one track.
fn single(track: Sketch<'_>) -> Option<Header> {
    Header::read(&movie(&[empty(track)], &[PICTURE, SOUND]))
}

/// Where the samples of a segment are.
fn places(samples: &[Sample]) -> Vec<(usize, usize, usize)> {
    samples
        .iter()
        .map(|s| (s.track, s.offset, s.size))
        .collect()
}

/// A box in front of the 78 bytes that begin the description of a picture.
fn picture(name: &[u8; 4], boxes: &[&[u8]]) -> Vec<u8> {
    let mut entry = vec![0; 78];
    entry[24..28].copy_from_slice(&[2, 128, 1, 224]);
    atom(name, &[&entry, &boxes.concat()])
}

/// The contents of a description that has one track in the header.
fn config(name: &[u8; 4], entry: &[u8]) -> Vec<u8> {
    let entry = child(entry, b"avc1").unwrap();
    atom(name, &[child(&entry[78..], name).unwrap()])
}

const HEVC: [u8; 23] = [
    1, 2, 0x20, 0, 0, 0, 0xb0, 0, 0, 0, 0, 0, 150, 0xf0, 0, 0xfc, 0xfd, 0xfa, 0xfa, 0, 0, 0xf, 0,
];

#[test]
fn a_muxed_segment_lists_the_samples_of_both_tracks() {
    let header = both();
    let start = 24;
    let run = [0xa05, 3, 200, 0x200_0000, 10, 80, 11, 120, 12, 40];
    let first = fragment(&[
        part(&[OWN, 1], Some(9000), &[&run]),
        part(&[OWN, 2], Some(480_000), &[&[1, 2, 300], &[0, 1]]),
    ]);
    let mut bytes = atom(b"styp", &[&[0; 16]]);
    bytes.extend(&first);
    bytes.extend(media(400));
    let samples = header.samples(&bytes).unwrap();
    let (a, b) = (start + 200, start + 300);
    assert_eq!(
        places(&samples),
        [
            (0, a, 10),
            (0, a + 10, 11),
            (0, a + 21, 12),
            (1, b, 5),
            (1, b + 5, 5),
            (1, b + 10, 5),
        ]
    );
    let times = |s: &Sample| (s.decode, s.present, s.duration);
    assert_eq!(times(&samples[1]), (millis(9040), millis(9160), millis(40)));
    let block = Timescale::new(48_000).unwrap();
    assert_eq!(samples[4].present, block.time(481_024));
    assert_eq!(samples[3].present + samples[3].duration, samples[4].present);
    let keys: Vec<_> = samples.iter().map(|s| s.key).collect();
    assert_eq!(keys, [true, false, false, true, true, true]);
    // The engine places the segment by the pictures.
    assert_eq!(header.clock().start(&bytes), Some(millis(9000)));
}

#[test]
fn any_number_of_fragments_can_be_in_a_segment() {
    let header = both();
    // Each track in a fragment of its own, and then more pictures without a time.
    let mut bytes = fragment(&[part(&[OWN, 2], Some(0), &[&[1, 1, 120]])]);
    bytes.extend(media(30));
    let second = bytes.len();
    bytes.extend(fragment(&[part(
        &[OWN, 1],
        Some(400),
        &[&[0x201, 1, 120, 7]],
    )]));
    bytes.extend(media(30));
    let third = bytes.len();
    bytes.extend(fragment(&[part(&[OWN, 1], None, &[&[0x201, 1, 100, 8]])]));
    bytes.extend(media(30));
    let samples = header.samples(&bytes).unwrap();
    assert_eq!(
        places(&samples),
        [(1, 120, 5), (0, second + 120, 7), (0, third + 100, 8)]
    );
    assert_eq!(samples[2].decode, millis(440));
    // None of the pictures is one to start with, and that is for the caller to judge.
    assert!(!samples[1].key && !samples[2].key);
    // The first fragment has no pictures. The segment starts with the ones that follow.
    assert_eq!(header.clock().start(&bytes), Some(millis(400)));
    assert_eq!(header.clock().start(&bytes[..second]), None);
    // A segment without a fragment has no samples, and is not damaged.
    assert_eq!(header.samples(&media(30)), Some(vec![]));
    assert_eq!(header.samples(&[]), Some(vec![]));
    // Nobody ever said when this one starts.
    let mut bytes = fragment(&[part(&[OWN, 1], None, &[&[0x201, 1, 100, 8]])]);
    bytes.extend(media(30));
    assert_eq!(header.samples(&bytes), None);
}

#[test]
fn data_is_found_where_each_kind_of_fragment_says() {
    let header = both();
    let two: &[u32] = &[0x205, 2, 300, 0, 10, 11];
    let sound = |flags, base: &[u32]| {
        let head = [&[flags, 2], base].concat();
        part(&head, Some(0), &[&[0, 2], &[0, 1]])
    };
    let offsets = |sound: Vec<u8>| {
        let mut bytes = media(8);
        bytes.extend(fragment(&[part(&[0, 1], Some(0), &[two]), sound]));
        bytes.extend(media(600));
        let samples = header.samples(&bytes)?;
        Some(samples.iter().map(|s| s.offset).collect::<Vec<_>>())
    };
    // Behind the track before, from the fragment on, or at a place in the segment.
    let expected = |sounds: [usize; 3]| Some([&[316, 326][..], &sounds].concat());
    assert_eq!(offsets(sound(0, &[])), expected([337, 342, 347]));
    assert_eq!(offsets(sound(OWN, &[])), expected([16, 21, 26]));
    assert_eq!(offsets(sound(1, &[0, 700])), expected([700, 705, 710]));
    assert_eq!(offsets(sound(1, &[1, 700])), None);
    assert_eq!(offsets(sound(1, &[u32::MAX, u32::MAX])), None);
}

#[test]
fn a_text_track_is_left_out_and_still_moves_the_data() {
    let text = Sketch {
        id: 1,
        handler: b"text",
        ..audio(atom(b"wvtt", &[&[0; 8]]))
    };
    let tracks = [empty(text), empty(audio(aac(&[0x12, 0x10])))];
    let header = Header::read(&movie(&tracks, &[PICTURE, SOUND])).unwrap();
    assert_eq!(header.tracks().len(), 1);
    let parts = |id| {
        let text = part(&[0, id], Some(0), &[&[0x201, 2, 200, 10, 11]]);
        let mut bytes = fragment(&[text, part(&[0, 2], Some(0), &[&[0, 1]])]);
        bytes.extend(media(300));
        places(&header.samples(&bytes).unwrap())
    };
    assert_eq!(parts(1), [(0, 221, 5)]);
    // A track that the header does not have at all.
    assert_eq!(parts(7), [(0, 221, 5)]);
}

#[test]
fn an_edit_moves_what_is_shown_and_not_the_clock() {
    let run = [0xa01, 2, 150, 10, 80, 11, -40_i32 as u32];
    let mut bytes = fragment(&[part(&[OWN, 1], Some(4000), &[&run])]);
    bytes.extend(media(300));
    let read = |edits: &[(u32, i32)]| {
        let header = Header::read(&movie(&[pictures(edits)], &[PICTURE])).unwrap();
        assert_eq!(header.clock().start(&bytes), Some(millis(4000)));
        let samples = header.samples(&bytes).unwrap();
        assert_eq!(samples[1].decode, millis(4040));
        [samples[0].present, samples[1].present]
    };
    assert_eq!(read(&[]), [millis(4080), millis(4000)]);
    assert_eq!(read(&[(0, 80)]), [millis(4000), millis(3920)]);
    // All of this is as in a browser. The length does not matter.
    assert_eq!(read(&[(240, 80)]), [millis(4000), millis(3920)]);
    // A pause delays the media, whether or not an edit follows.
    assert_eq!(read(&[(500, -1), (0, 80)]), [millis(4500), millis(4420)]);
    assert_eq!(read(&[(500, -1)]), [millis(4580), millis(4500)]);
    // What comes behind the first edit or a second pause does not count.
    assert_eq!(read(&[(9, 0), (9, 80)]), [millis(4080), millis(4000)]);
    assert_eq!(read(&[(9, 80), (9, 0)]), [millis(4000), millis(3920)]);
    let pauses = [(500, -1), (500, -1), (0, 80)];
    assert_eq!(read(&pauses), [millis(4580), millis(4500)]);
}

#[test]
fn sound_that_begins_later_stays_later() {
    // This is how FFmpeg writes HLS. The clocks of both tracks begin with zero.
    let heard = Sketch {
        edits: &[(559, -1), (0, 0)],
        ..audio(aac(&[0x12, 0x10]))
    };
    let tracks = [pictures(&[(80, -1), (0, 80)]), empty(heard)];
    let header = Header::read(&movie(&tracks, &[PICTURE, SOUND])).unwrap();
    let parts = [
        part(&[OWN, 1], Some(0), &[&[0xa01, 1, 200, 10, 80]]),
        part(&[OWN, 2], Some(0), &[&[1, 1, 210]]),
    ];
    let bytes = [fragment(&parts), media(300)].concat();
    let samples = header.samples(&bytes).unwrap();
    assert_eq!(
        (samples[0].decode, samples[1].decode),
        (millis(0), millis(0))
    );
    assert_eq!(samples[0].present, millis(80));
    assert_eq!(samples[1].present, millis(559));
}

#[test]
fn an_edit_with_long_fields_or_another_speed_is_understood() {
    let read = |elst: &[u32]| {
        let edit = atom(
            b"trak",
            &[&atom(b"edts", &[&atom(b"elst", &[&words(elst)])])],
        );
        let mut track = pictures(&[]);
        track.extend_from_slice(&edit[8..]);
        let size = (track.len() as u32).to_be_bytes();
        track[..4].copy_from_slice(&size);
        let header = Header::read(&movie(&[track], &[PICTURE])).unwrap();
        let mut bytes = fragment(&[part(&[OWN, 1], Some(4000), &[&[0x201, 1, 150, 9]])]);
        bytes.extend(media(300));
        header.samples(&bytes).unwrap()[0].present
    };
    let long = 1 << 24;
    assert_eq!(read(&[long, 1, 0, 0, 0, 80, 1 << 16]), millis(3920));
    assert_eq!(
        read(&[long, 1, 0, 0, u32::MAX, u32::MAX, 1 << 16]),
        millis(4000)
    );
    assert_eq!(
        read(&[long, 1, 0, 0, 0x7fff_ffff, 0, 1 << 16]),
        millis(4000)
    );
    let none = u32::MAX;
    let pause = [long, 2, 0, 500, none, none, 0, 0, 0, 0, 80, 1 << 16];
    assert_eq!(read(&pause), millis(4420));
    // Browsers do not look at the speed.
    assert_eq!(read(&[0, 1, 0, 80, 2 << 16]), millis(3920));
    // Longer than any stream, a second row that is missing or not meant, no row at all,
    // and a version that nobody knows.
    let endless = [long, 1, 1 << 20, 0, none, none, 0];
    assert_eq!(read(&endless), millis(4000));
    assert_eq!(read(&[0, 2, 500, none, 0]), millis(4500));
    assert_eq!(read(&[0, 1, 500, none, 0, 0, 80, 0]), millis(4500));
    assert_eq!(read(&[0, 0, 500, 80, 1 << 16]), millis(4000));
    assert_eq!(read(&[2 << 24, 1, 0, 80, 1 << 16]), millis(4000));
    assert_eq!(read(&[0, 1, 0]), millis(4000));
    assert_eq!(read(&[]), millis(4000));
}

#[test]
fn a_track_that_changes_is_listed_once_for_each_description() {
    let entries = [avc(640, 480), avc(1280, 720)].concat();
    let mut track = empty(Sketch {
        entry: entries,
        ..video()
    });
    let at = track.windows(4).position(|name| name == b"stsd").unwrap();
    track[at + 11] = 2;
    let tracks = [track, empty(audio(aac(&[0x12, 0x10])))];
    let usual = [0, 1, 2, 40, 10, 0];
    let header = Header::read(&movie(&tracks, &[usual, SOUND])).unwrap();
    let sizes: Vec<_> = header.tracks().iter().map(|t| t.width).collect();
    assert_eq!(sizes, [640, 1280, 0]);
    let same = [0, 1, 2, 3, usize::MAX].map(|track| header.descriptions(track));
    assert_eq!(same, [0..2, 0..2, 2..3, 3..3, usize::MAX..usize::MAX]);
    // The type names the first one, as browsers want it.
    assert_eq!(
        header.mime(),
        "video/mp4; codecs=\"avc1.64001E, mp4a.40.2\""
    );
    let track = |head: &[u32]| {
        let mut bytes = fragment(&[part(head, Some(0), &[&[1, 1, 100]])]);
        bytes.extend(media(300));
        Some(header.samples(&bytes)?[0].track)
    };
    assert_eq!(track(&[OWN, 1]), Some(1));
    assert_eq!(track(&[OWN | 2, 1, 1]), Some(0));
    assert_eq!(track(&[OWN | 2, 1, 2]), Some(1));
    assert_eq!(track(&[OWN, 2]), Some(2));
    // There are none with these numbers. Browsers take the first one then, and the sound
    // behind them is not meant.
    for index in [0, 3, u32::MAX] {
        assert_eq!(track(&[OWN | 2, 1, index]), Some(0));
        assert_eq!(track(&[OWN | 2, 2, index]), Some(2));
    }
}

#[test]
fn a_stream_says_how_to_hold_its_pictures() {
    let shown = |numbers| {
        let track = turned(pictures(&[]), numbers);
        let header = Header::read(&movie(&[track], &[PICTURE])).unwrap();
        let track = &header.tracks()[0];
        (track.rotation, track.mirrored)
    };
    assert_eq!(shown([1, 0, 0, 1]), (0, false));
    assert_eq!(shown([0, 1, -1, 0]), (-90, false));
    assert_eq!(shown([-1, 0, 0, 1]), (0, true));
    assert_eq!(shown([0, 1, 1, 0]), (90, true));
    // Nobody shows this one as it is meant, and it plays all the same.
    assert_eq!(shown([1, 1, -1, 1]), (0, false));
}

#[test]
fn each_codec_has_its_name_and_what_a_decoder_needs() {
    let avcc = config(b"avcC", &avc(640, 480));
    let hvcc = atom(b"hvcC", &[&HEVC]);
    // Profile 8.1 at level 6, and profile 5, whose colors only Dolby decoders know.
    let dvvc = atom(b"dvvC", &[&[1, 0, 16, 0x35, 0x10, 0, 0, 0]]);
    let dvcc = atom(b"dvcC", &[&[1, 0, 10, 0x35, 0, 0, 0, 0]]);
    let vpcc = atom(b"vpcC", &[&[1, 0, 0, 0, 2, 41, 0xa2, 9, 16, 9, 0, 0]]);
    let av1c = atom(b"av1C", &[&[0x81, 8, 0x4c, 0]]);
    let cases = [
        (picture(b"avc1", &[&avcc]), "avc1.64001E", "h264"),
        (picture(b"avc3", &[&avcc]), "avc1.64001E", "h264"),
        (
            picture(b"hvc1", &[&hvcc, &dvvc]),
            "hvc1.2.4.L150.B0",
            "hevc",
        ),
        (picture(b"hev1", &[&hvcc]), "hvc1.2.4.L150.B0", "hevc"),
        (picture(b"dvh1", &[&hvcc, &dvcc]), "dvh1.05.06", "hevc"),
        (picture(b"dvhe", &[&hvcc, &dvcc]), "dvh1.05.06", "hevc"),
        (picture(b"vp09", &[&vpcc]), "vp09.00.10.08", "vp9"),
        (picture(b"av01", &[&av1c]), "av01.0.08M.10", "av1"),
    ];
    for (entry, name, codec) in cases {
        let header = single(Sketch { entry, ..video() }).unwrap();
        assert_eq!(header.mime(), format!("video/mp4; codecs=\"{name}\""));
        let track = &header.tracks()[0];
        assert_eq!((track.codec, track.width), (codec, 640), "{name}");
        assert_eq!(track.config.is_empty(), codec == "vp9");
        assert_eq!(track.dolby, name.starts_with("dvh1"));
        assert!(!header.is_protected());
    }
    let header = single(Sketch {
        entry: picture(b"hvc1", &[&hvcc, &dvvc]),
        ..video()
    });
    let header = header.unwrap();
    assert_eq!(header.tracks()[0].records, [(*b"dvvC", dvvc[8..].to_vec())]);
}

#[test]
fn each_kind_of_sound_has_its_name_and_what_a_decoder_needs() {
    let mut info = [0; 34];
    info[10..14].copy_from_slice(&(48_000_u32 << 12 | 1 << 9 | 15 << 4).to_be_bytes());
    let flac = atom(b"dfLa", &[&[0; 4], &[0x80, 0, 0, 34], &info]);
    let opus = atom(b"dOps", &[&[0, 2, 1, 56, 0, 0, 0xbb, 0x80, 0, 0, 0]]);
    let ac3 = atom(b"dac3", &[&[0x10, 0x3d, 0xc0]]);
    let eac3 = atom(b"dec3", &[&[0x18, 0, 0x20, 0x0f, 0]]);
    // The same with four more channels in a further substream.
    let more = atom(b"dec3", &[&[0x18, 0, 0x20, 0x0f, 2, 0x80]]);
    let mut cookie = [0; 28];
    cookie[13] = 2;
    cookie[24..].copy_from_slice(&48_000_u32.to_be_bytes());
    let alac = atom(b"alac", &[&cookie]);
    let cases = [
        (sound(b"ac-3", 2, 48_000, &ac3), "ac-3", "ac3", 6),
        (sound(b"ec-3", 2, 48_000, &eac3), "ec-3", "eac3", 6),
        (sound(b"ec-3", 2, 48_000, &more), "ec-3", "eac3", 6),
        (sound(b"Opus", 2, 48_000, &opus), "opus", "opus", 2),
        (sound(b"fLaC", 2, 48_000, &flac), "flac", "flac", 2),
        (sound(b"alac", 2, 48_000, &alac), "alac", "alac", 2),
    ];
    for (entry, name, codec, channels) in cases {
        let record = entry[36..].to_vec();
        let header = single(audio(entry)).unwrap();
        assert_eq!(header.mime(), format!("audio/mp4; codecs=\"{name}\""));
        let track = &header.tracks()[0];
        assert_eq!((track.codec, track.channels), (codec, channels), "{name}");
        assert_eq!(track.sample_rate, 48_000);
        let expected = (record[4..8].try_into().unwrap(), record[8..].to_vec());
        assert_eq!(track.records, [expected]);
    }
    let header = single(audio(aac(&[0x12, 0x10]))).unwrap();
    let track = &header.tracks()[0];
    assert_eq!((&*track.config, track.profile), (&[0x12, 0x10][..], 1));
    // Eight channels that only the configuration lists. The entry counts them too.
    let header = single(audio(aac(&[0x12, 0x00]))).unwrap();
    let track = &header.tracks()[0];
    assert_eq!((track.codec, track.sample_rate), ("aac", 44_100));
    assert_eq!((&*track.config, track.channels), (&[0x12, 0][..], 2));
}

#[test]
fn an_encrypted_track_is_named_by_what_it_was() {
    let sinf = atom(b"sinf", &[&atom(b"frma", &[b"avc1"])]);
    let locked = picture(b"encv", &[&config(b"avcC", &avc(640, 480)), &sinf]);
    let header = single(Sketch {
        entry: locked.clone(),
        ..video()
    });
    let header = header.unwrap();
    assert!(header.is_protected());
    assert_eq!(header.mime(), "video/mp4; codecs=\"avc1.64001E\"");
    assert_eq!(header.tracks()[0].codec, "h264");
    // A clear beginning, and then an encrypted rest.
    let mut track = empty(Sketch {
        entry: [avc(640, 480), locked].concat(),
        ..video()
    });
    let at = track.windows(4).position(|name| name == b"stsd").unwrap();
    track[at + 11] = 2;
    let header = Header::read(&movie(&[track], &[PICTURE])).unwrap();
    assert!(header.is_protected() && header.tracks().len() == 2);
    // The sound in a stream, and one that does not say what it is.
    let sinf = atom(b"sinf", &[&atom(b"frma", &[b"mp4a"])]);
    let entry = aac(&[0x12, 0x10]);
    let entry = sound(b"enca", 2, 44_100, &[&entry[36..], &sinf].concat());
    let header = single(audio(entry)).unwrap();
    assert!(header.is_protected());
    assert_eq!(header.mime(), "audio/mp4; codecs=\"mp4a.40.2\"");
    assert!(single(audio(sound(b"enca", 2, 44_100, &[]))).is_none());
}

#[test]
fn an_unknown_codec_does_not_hide_the_others() {
    let odd = empty(Sketch {
        id: 1,
        ..audio(sound(b"mha1", 2, 48_000, &[]))
    });
    let tracks = [odd.clone(), empty(audio(aac(&[0x12, 0x10])))];
    let bytes = movie(&tracks, &[PICTURE, SOUND]);
    let header = Header::read(&bytes).unwrap();
    assert_eq!(header.mime(), "audio/mp4; codecs=\"mha1, mp4a.40.2\"");
    assert_eq!(header.tracks()[1].codec, "aac");
    assert_eq!(header.tracks()[0].config, []);
    // A browser would refuse the whole segment.
    assert_eq!(inspect(&bytes), None);
    assert!(Header::read(&movie(&[odd], &[PICTURE])).is_none());
    assert!(Header::read(&movie(&[], &[])).is_none());
}

#[test]
fn pictures_play_beside_sound_that_only_has_a_number() {
    // FFmpeg writes DTS like this. The entry has the name of AAC.
    let mut entry = aac(&[0x12, 0x10]);
    let at = entry.windows(2).position(|pair| pair == [0x40, 0]).unwrap();
    entry[at] = 0xa9;
    let odd = empty(audio(entry));
    let header = Header::read(&movie(&[pictures(&[]), odd.clone()], &[PICTURE, SOUND])).unwrap();
    let codecs: Vec<_> = header.tracks().iter().map(|track| track.codec).collect();
    assert_eq!(codecs, ["h264", ""]);
    assert!(Header::read(&movie(&[odd], &[SOUND])).is_none());
}

#[test]
fn a_browser_and_other_hosts_read_the_same_name_and_clock() {
    let heard = empty(audio(aac(&[0x12, 0x10])));
    for tracks in [
        vec![pictures(&[])],
        vec![heard.clone()],
        vec![heard, pictures(&[])],
    ] {
        let bytes = movie(&tracks, &[PICTURE, SOUND]);
        let header = Header::read(&bytes).unwrap();
        let (mime, clock) = inspect(&bytes).unwrap();
        assert_eq!((header.mime(), header.clock()), (&*mime, clock));
        // Pictures decide, wherever they are.
        assert_eq!(clock.track, if mime.starts_with("video") { 1 } else { 2 });
        for end in 0..bytes.len() {
            assert_eq!(inspect(&bytes[..end]), None);
            assert_eq!(Header::read(&bytes[..end]), None);
        }
    }
}

#[test]
fn a_damaged_segment_is_refused() {
    let header = both();
    let segment = |parts: &[Vec<u8>]| [fragment(parts), media(300)].concat();
    let run = [0x205, 2, 200, 0, 10, 11];
    let whole = segment(&[part(&[OWN, 1], Some(0), &[&run])]);
    assert_eq!(header.samples(&whole).unwrap().len(), 2);
    for end in 1..whole.len() {
        assert_eq!(header.samples(&whole[..end]), None, "{end}");
    }
    let refused = |head: &[u32], time, runs: &[&[u32]]| {
        let bytes = segment(&[part(head, time, runs)]);
        assert_eq!(header.samples(&bytes), None, "{head:x?} {time:?} {runs:x?}");
    };
    let own = [OWN, 1];
    // More samples than the list has, more than any list has, and none of its fields.
    refused(&own, Some(0), &[&[0x201, 3, 200, 10, 11]]);
    refused(&own, Some(0), &[&[0x201, u32::MAX, 200, 10, 11]]);
    refused(&own, Some(0), &[&[0, u32::MAX]]);
    refused(&own, Some(0), &[&[1, 1]]);
    refused(&own, Some(0), &[&[4, 1]]);
    refused(&own, Some(0), &[&[0]]);
    refused(&own, Some(0), &[&[]]);
    // Data in front of the segment, behind it, and longer than all of it.
    refused(&own, Some(0), &[&[0x201, 1, u32::MAX, 10]]);
    refused(&own, Some(0), &[&[0x201, 1, 0x7fff_ffff, 10]]);
    refused(&own, Some(0), &[&[0x201, 1, 0, u32::MAX]]);
    // Fields of the track that are not there.
    refused(&[OWN | 0x3b, 1, 0], Some(0), &[&run]);
    refused(&[OWN], Some(0), &[&run]);
    refused(&[], Some(0), &[&run]);
    // Between them, the runs cannot list more than a segment can have.
    let many: &[u32] = &[0, MAX_SAMPLES / 2 + 1];
    refused(&own, Some(0), &[many, many]);
}

#[test]
fn a_clock_that_no_player_can_follow_is_refused() {
    let header = both();
    let read = |time: &[u32]| {
        let boxes = [
            atom(b"tfhd", &[&words(&[OWN, 1])]),
            atom(b"tfdt", &[&words(time)]),
            atom(
                b"trun",
                &[&words(&[0xb01, 2, 100, u32::MAX, 5, 0, 40, 5, 0])],
            ),
        ];
        let bytes = [fragment(&[atom(b"traf", &[&boxes.concat()])]), media(300)].concat();
        Some(
            header
                .samples(&bytes)?
                .iter()
                .map(|s| s.decode)
                .collect::<Vec<_>>(),
        )
    };
    let long = 1 << 24;
    let hour = 3_600_000;
    let end = i64::from(u32::MAX);
    assert_eq!(
        read(&[long, 0, hour]),
        Some(vec![millis(3_600_000), millis(3_600_000 + end)])
    );
    // It stops at the end of what a time can be.
    assert_eq!(read(&[long, 0x3fff_ffff, 0]), Some(vec![Time::MAX; 2]));
    assert_eq!(read(&[long, 0x4000_0000, 0]), None);
    assert_eq!(read(&[long, u32::MAX, u32::MAX]), None);
    assert_eq!(read(&[long, 0]), None);
    assert_eq!(read(&[]), None);
}

#[test]
fn a_sample_without_data_only_takes_time() {
    let header = both();
    let run = [0x301, 3, 100, 40, 10, 100, 0, 40, 12];
    let bytes = [fragment(&[part(&[OWN, 1], Some(0), &[&run])]), media(300)].concat();
    let samples = header.samples(&bytes).unwrap();
    assert_eq!(places(&samples), [(0, 100, 10), (0, 110, 12)]);
    assert_eq!(samples[1].decode, millis(140));
}

/// Bytes that count how many of them were copied.
struct Outside<'a>(&'a [u8], Cell<usize>);

impl Bytes for Outside<'_> {
    fn count(&self) -> usize {
        self.0.len()
    }

    fn part(&self, from: usize, count: usize) -> Cow<'_, [u8]> {
        let part = self.0.part(from, count);
        self.1.set(self.1.get() + part.len());
        part
    }
}

/// Four pieces of 40 ms, each with a megabyte of media.
fn pieces() -> Vec<Vec<u8>> {
    (0..4)
        .map(|i| {
            let part = part(&[OWN, 1], Some(1000 + 40 * i), &[&[0x201, 1, 100, 9]]);
            [fragment(&[part]), media(1 << 20)].concat()
        })
        .collect()
}

#[test]
fn a_piece_of_a_segment_is_found_by_its_time() {
    let clock = both().clock();
    let pieces = pieces();
    let bytes = pieces.concat();
    let size = pieces[0].len();
    let outside = Outside(&bytes, Cell::new(0));
    let find = |time: i64| {
        let found = clock.offset(&bytes, millis(time));
        assert_eq!(clock.offset(&outside, millis(time)), found);
        found
    };
    assert_eq!(find(1000), Some(0));
    assert_eq!(find(1080), Some(2 * size));
    // Clocks round, but not by a whole picture.
    assert_eq!(find(1122), Some(3 * size));
    assert_eq!(find(1118), Some(3 * size));
    for time in [900, 1020, 1123, 5000] {
        assert_eq!(find(time), None);
    }
    // It looks at the lists alone, and at most at a little of the media behind them.
    assert!(outside.1.get() < 8 * 4 * 2 * Clock::LIST);
    assert_eq!(clock.offset(&bytes[..size - 1], millis(1000)), None);
    assert_eq!(clock.offset(&bytes[..12], millis(1000)), None);
    assert_eq!(clock.offset(&[], millis(1000)), None);
}

#[test]
fn a_segment_is_whole_or_it_is_not() {
    let bytes = pieces().concat();
    let outside = Outside(&bytes, Cell::new(0));
    assert!(is_whole(&bytes) && is_whole(&outside));
    // Eight bytes of each box are enough.
    assert_eq!(outside.1.get(), 8 * 8);
    let short = &bytes[..bytes.len() - 1];
    assert!(!is_whole(short) && !is_whole(&bytes[..7]) && !is_whole(&[]));
    assert!(!is_whole(b"<!DOCTYPE html><title>Sign in</title>"));
    // The last box can last to the end, and a long one has its length elsewhere.
    let open = [&bytes[..], &[0, 0, 0, 0], b"mdat", &[1; 9]].concat();
    assert!(is_whole(&open));
    let long = |size: u64| [&[0, 0, 0, 1][..], b"moof", &size.to_be_bytes(), &[0; 4]].concat();
    assert!(is_whole(&long(20)));
    for size in [0, 15, 19, 21, u64::MAX] {
        assert!(!is_whole(&long(size)), "{size}");
    }
}

#[test]
fn malformed_box_sizes_stop_without_advancing() {
    for size in [1_u32, 2, 7, 9, u32::MAX] {
        let mut data = [0; 8];
        data[..4].copy_from_slice(&size.to_be_bytes());
        let mut boxes = Boxes(&data);
        assert!(boxes.next().is_none());
        assert_eq!(boxes.0.len(), 8);
    }
}

#[test]
fn fragment_clock_matches_track_and_handles_64_bit_ticks() {
    let tfhd = atom(b"tfhd", &[&words(&[0, 2])]);
    let ticks = 9_000_000_000_u64.to_be_bytes();
    let tfdt = atom(b"tfdt", &[&[1, 0, 0, 0], &ticks]);
    let bytes = atom(b"moof", &[&atom(b"traf", &[&tfhd, &tfdt])]);
    let clock = |track| Clock {
        track,
        scale: Timescale::new(90_000).unwrap(),
    };
    assert_eq!(clock(2).start(&bytes), Some(millis(100_000_000)));
    assert_eq!(clock(1).start(&bytes), None);
    for end in 0..bytes.len() {
        assert_eq!(clock(2).start(&bytes[..end]), None);
    }
}

#[test]
fn what_this_library_writes_can_be_read() {
    let film = include_bytes!("../../tests/damaged/samples/broadcast.ts");
    let made = crate::transmux::transport_stream(film, true).unwrap().bytes;
    let header = Header::read(&made).unwrap();
    let samples = header.samples(&made).unwrap();
    for (index, track) in header.tracks().iter().enumerate() {
        let own: Vec<_> = samples.iter().filter(|s| s.track == index).collect();
        assert!(own.len() > 2 && own[0].key, "{}", track.codec);
        assert!(own.is_sorted_by_key(|sample| sample.decode));
    }
    // Pictures have a length in front of each part.
    let first = &made[samples[0].offset..][..samples[0].size];
    let mut rest = first;
    while let Some((length, tail)) = rest.split_first_chunk() {
        rest = &tail[u32::from_be_bytes(*length) as usize..];
    }
    assert!(rest.is_empty());
}

#[test]
fn the_sound_inside_a_film_can_be_hidden() {
    let film = include_bytes!("../../tests/damaged/samples/pieces.mp4");
    let (setup, media) = film.split_at(1239);
    let whole = Header::read(setup).unwrap();
    let is_picture = |s: &Sample| whole.tracks()[s.track].kind == Kind::Video;
    let pictures: Vec<_> = whole.samples(media).unwrap();
    let pictures: Vec<_> = pictures.into_iter().filter(is_picture).collect();
    let hidden = |bytes: &[u8], tracks: &mut Vec<u32>| {
        let mut bytes = bytes.to_vec();
        for at in hide(&bytes, tracks) {
            bytes[at..at + 4].copy_from_slice(b"free");
        }
        bytes
    };
    let mut tracks = Vec::new();
    let setup = hidden(setup, &mut tracks);
    let media = hidden(media, &mut tracks);
    assert_eq!(tracks.len(), 1);
    let header = Header::read(&setup).unwrap();
    assert_eq!(header.tracks().len(), 1);
    assert_eq!(header.samples(&media).unwrap(), pictures);
    assert!(!inspect(&setup).unwrap().0.contains("mp4a"));
    // A segment can bring its own header, and what is hidden stays so.
    let together = [&setup[..], &media].concat();
    assert_eq!(hidden(film, &mut Vec::new())[..], together);
    assert_eq!(hide(&together, &mut Vec::new()), []);
    // Sound without pictures is all there is.
    let sound = movie(&[empty(audio(aac(&[0x12, 0x10])))], &[SOUND]);
    assert_eq!(hide(&sound, &mut Vec::new()), []);
    // Half a film does no harm.
    for end in 0..film.len() {
        hide(&film[..end], &mut Vec::new());
    }
}
