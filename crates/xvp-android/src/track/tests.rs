use super::*;
use xvp_core::file::{Opening, Step};

const CLIP: &[u8] = include_bytes!("../../../../testdata/Clip.mp4");
const DEEP: &[u8] = include_bytes!("../../../../testdata/Deep.mkv");
const AV1: &[u8] = include_bytes!("../../../../testdata/AV1.mp4");

/// Bytes from their digits.
fn hex(digits: &str) -> Vec<u8> {
    let digits = digits.as_bytes().chunks(2);
    let digits = digits.map(|two| std::str::from_utf8(two).unwrap());
    digits
        .map(|two| u8::from_str_radix(two, 16).unwrap())
        .collect()
}

fn made_up(kind: Kind, codec: &'static str, config: &[u8]) -> Track {
    Track {
        kind,
        codec,
        language: String::new(),
        title: String::new(),
        enabled: true,
        forced: false,
        description: false,
        hearing_impaired: false,
        commentary: false,
        scale: 1000,
        grain: 1,
        width: 1920,
        height: 1080,
        rotation: 0,
        mirrored: false,
        aspect: (1, 1),
        rate: 25.,
        bitrate: 0,
        profile: -99,
        level: -99,
        color: None,
        dolby: false,
        sample_rate: 48_000,
        channels: 2,
        config: config.to_vec(),
        records: Vec::new(),
        packing: Packing::Plain,
    }
}

pub(crate) fn film(codec: &'static str, config: &[u8]) -> Track {
    made_up(Kind::Video, codec, config)
}

pub(crate) fn song(codec: &'static str, config: &[u8]) -> Track {
    made_up(Kind::Audio, codec, config)
}

fn setup(track: &Track, packet: &[u8]) -> Setup {
    Setup::new(track, packet, 36).unwrap()
}

impl Setup {
    fn says(&self, name: &CStr) -> Option<&Value> {
        let mut values = self.values.iter();
        values
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value)
    }

    fn number(&self, name: &CStr) -> Option<i32> {
        match self.says(name)? {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }

    fn part(&self, name: &CStr) -> Option<&[u8]> {
        match self.says(name)? {
            Value::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    /// What the decoder gets, and that it is as long as promised.
    fn written(&self, packet: &[u8], begins: bool) -> Vec<u8> {
        let mut out = vec![0xaa; self.size(packet, begins)];
        let size = self.write(packet, begins, &mut out);
        assert_eq!(size, Some(out.len()));
        if !out.is_empty() {
            let short = out.len() - 1;
            assert_eq!(self.write(packet, begins, &mut vec![0; short]), None);
        }
        out
    }
}

/// The first track of a kind in a file, with the first packets of it.
pub(crate) fn read(bytes: &[u8], kind: Kind, count: usize) -> (Track, Vec<Vec<u8>>) {
    let part = |offset: u64, count| &bytes[usize::try_from(offset).unwrap()..][..count];
    let mut opening = Opening::new(bytes.len() as u64);
    opening.equipped();
    let mut step = opening.start();
    let file = loop {
        match step {
            Step::Read { offset, count } => step = opening.provide(part(offset, count)),
            Step::Done(file) => break file.unwrap(),
        }
    };
    let tracks = &file.about().tracks;
    let index = tracks.iter().position(|track| track.kind == kind);
    let index = index.unwrap();
    let mut cursor = file.seek(index, 0.).unwrap();
    let mut packets = Vec::new();
    while packets.len() < count {
        match file.next(&mut cursor) {
            Step::Read { offset, count } => cursor.provide(part(offset, count)),
            Step::Done(None) => break,
            Step::Done(Some(sample)) => {
                packets.push(part(sample.offset, sample.size as usize).to_vec());
            }
        }
    }
    (tracks[index].clone(), packets)
}

/// Two parameter sets of H.264 in a record that states lengths with so many bytes.
fn record(width: u8) -> Vec<u8> {
    let mut record = vec![1, 0x64, 0, 0x1f, 0xfc | (width - 1), 0xe1];
    record.extend([0, 4, 0x67, 0x64, 0, 0x1f]);
    record.extend([1, 0, 3, 0x68, 0xee, 0x3c]);
    record
}

const SETS: &str = "000000016764001f0000000168ee3c";

#[test]
fn lengths_become_start_codes() {
    for (width, packet) in [
        (4, "00000003658801000000024199"),
        (2, "000365880100024199"),
        (1, "03658801024199"),
        // An empty unit in between is left out.
        (2, "0003658801000000024199"),
    ] {
        let setup = setup(&film("h264", &record(width)), &[]);
        assert_eq!(setup.part(c"csd-0"), Some(&hex("000000016764001f")[..]));
        assert_eq!(setup.part(c"csd-1"), Some(&hex("0000000168ee3c")[..]));
        assert_eq!(setup.part(c"csd-2"), None);
        let units = "00000001658801000000014199";
        assert_eq!(setup.written(&hex(packet), false), hex(units));
        // A decoder that begins, or that forgot everything, hears the parameters again.
        let all = [SETS, units].concat();
        assert_eq!(setup.written(&hex(packet), true), hex(&all));
    }
}

#[test]
fn pictures_with_their_own_parameters_need_no_others() {
    let setup = setup(&film("h264", &record(4)), &[]);
    let packet = hex("00000004674d00280000000368ee38000000026588");
    let units = hex("00000001674d00280000000168ee38000000016588");
    assert_eq!(setup.written(&packet, true), units);
    // Parameters behind the picture belong to the next one.
    let packet = hex("00000002658800000004674d0028");
    let units = [&hex(SETS)[..], &hex("00000001658800000001674d0028")].concat();
    assert_eq!(setup.written(&packet, true), units);
}

#[test]
fn a_track_without_parameters_takes_them_from_its_first_picture() {
    let (first, second) = (hex("00000001674d0028"), hex("0000000168ee38"));
    // Start codes of both lengths, and a zero that belongs to none of the units.
    let marked = hex("000001674d0028000000000168ee38000001658801");
    for config in [&[][..], &[0, 0, 0, 1, 9, 0x10]] {
        let setup = setup(&film("h264", config), &marked);
        assert_eq!(setup.part(c"csd-0"), Some(&first[..]));
        assert_eq!(setup.part(c"csd-1"), Some(&second[..]));
        // It has start codes already.
        assert_eq!(setup.written(&marked, true), marked);
        assert_eq!(setup.written(&hex("0000014199"), false), hex("0000014199"));
    }
    // A record without any says at least how long the lengths are.
    let empty = [1, 0x4d, 0, 0x28, 0xfd, 0xe0, 0];
    let packet = hex("0004674d0028000368ee3800036588ff");
    let setup = setup(&film("h264", &empty), &packet);
    assert_eq!(setup.part(c"csd-0"), Some(&first[..]));
    assert_eq!(setup.part(c"csd-1"), Some(&second[..]));
    assert_eq!(setup.written(&hex("0002419a"), false), hex("00000001419a"));
    assert!(setup.written(&[], false).is_empty());
}

const HEVC: &str = "0102200000009000000000001ef000fcfdfafa00000f04a00001001840010c01ffff0220000003\
    0090000003000003001e928090a10001002b42010102200000030090000003000003001ea0208104d964a924caf016\
    a122012080000003008000000c84a2000100074401c172b4224027000200094e01900403e8019080001e4e01891833\
    c286c41d4c0bb884d03e803d13404200989680000003000180";
const HEVC_PICTURE: &str = "0000000d2801af1d800850d45d1dd8aa9b";

#[test]
fn hevc_has_all_its_parameters_in_one_part() {
    let mut track = film("hevc", &hex(HEVC));
    let set = setup(&track, &[]);
    assert_eq!(set.part(c"csd-1"), None);
    let sets = set.part(c"csd-0").unwrap().to_vec();
    let kinds: Vec<_> = marks(&sets).map(|unit| unit[0] >> 1).collect();
    // The last two say how bright the pictures are.
    assert_eq!(kinds, [32, 33, 34, 39, 39]);
    let picture = hex(HEVC_PICTURE);
    let units = [&START[..], &picture[4..]].concat();
    assert_eq!(set.written(&picture, false), units);
    assert_eq!(set.written(&picture, true), [&sets[..], &units].concat());
    // A small picture can still be a large packet.
    (track.width, track.height) = (64, 64);
    assert_eq!(setup(&track, &[]).number(c"max-input-size"), Some(2 << 20));
}

#[test]
fn the_files_of_the_repository_are_understood() {
    let (track, packets) = read(CLIP, Kind::Video, 5);
    let clip = setup(&track, &packets[0]);
    let size = [c"width", c"height"].map(|name| clip.number(name));
    assert_eq!(size, [Some(320), Some(180)]);
    for (at, packet) in packets.iter().enumerate() {
        let written = clip.written(packet, at == 0);
        // Whoever reads the start codes finds the same units, behind the parameters.
        let sets = if at == 0 { 2 } else { 0 };
        let units: Vec<_> = lengths(packet, 4).collect();
        let found: Vec<_> = marks(&written).skip(sets).collect();
        assert_eq!(found, units, "packet {at}");
    }
    let (track, packets) = read(CLIP, Kind::Audio, 2);
    let sound = setup(&track, &packets[0]);
    assert_eq!(sound.part(c"csd-0"), Some(&track.config[..]));
    assert_eq!(sound.parts().collect::<Vec<_>>(), [&track.config[..]]);
    assert_eq!(sound.written(&packets[1], true), packets[1]);

    let (track, packets) = read(DEEP, Kind::Audio, 1);
    let deep = setup(&track, &packets[0]);
    assert_eq!(deep.part(c"csd-0").map(<[u8]>::len), Some(42));
    let room = deep.number(c"max-input-size").unwrap();
    assert!(packets.iter().all(|packet| packet.len() <= room as usize));
    // No device has a decoder for its pictures.
    let (track, packets) = read(DEEP, Kind::Video, 1);
    assert_eq!(Setup::new(&track, &packets[0], 36), None);

    let (track, packets) = read(AV1, Kind::Video, 1);
    let av1 = setup(&track, &packets[0]);
    assert_eq!(av1.form, Form::Plain(&[]));
    assert_eq!(av1.written(&packets[0], true), packets[0]);
}

#[test]
fn a_stream_can_change_its_parameters_in_a_picture() {
    let track = film("h264", &record(4));
    let known = setup(&track, &[]);
    let same = hex("000000046764001f0000000368ee3c000000026588");
    let other = hex("00000004674d00280000000368ee38000000026588");
    assert!(!known.is_outdated(&same));
    assert!(!known.is_outdated(&hex("000000026588")));
    assert!(known.is_outdated(&other));
    // Whoever begins with such a picture believes it and not the container.
    let begun = setup(&track, &other);
    assert_eq!(begun.part(c"csd-0"), Some(&hex("00000001674d0028")[..]));
    assert!(!begun.is_outdated(&other));
    // Parameters of the other kind are not repeated on their own.
    assert_eq!(known.parts().count(), 0);
    assert!(!setup(&film("vp9", &[]), &[]).is_outdated(&other));
}

#[test]
fn larger_pictures_can_follow() {
    let mut track = film("h264", &record(4));
    (track.width, track.height) = (640, 360);
    let mut small = setup(&track, &[]);
    let before = small.number(c"max-input-size").unwrap();
    small.expect(&track, (1920, 1080));
    assert_eq!(small.number(c"max-width"), Some(1920));
    assert_eq!(small.number(c"width"), Some(640));
    let after = small.number(c"max-input-size").unwrap();
    assert!(after > 4 * before);
    small.expect(&track, (16, 16));
    assert_eq!(small.number(c"max-input-size"), Some(after));
}

#[test]
fn bytes_that_the_file_leaves_out_come_back_first() {
    // The length of the first unit is one of them.
    let mut track = film("h264", &record(4));
    track.packing = Packing::Prefix(vec![0, 0, 0, 3]);
    let whole = unpacked(&track, &[0x65, 0x88, 1]).unwrap();
    let set = setup(&track, &whole);
    assert_eq!(set.written(&whole, false), hex("00000001658801"));
    track.packing = Packing::Zlib;
    assert_eq!(unpacked(&track, &[1]), None);
    // The player gives out what was in these.
    for packing in [Packing::Transport(188), Packing::Latm] {
        track.packing = packing;
        assert_eq!(
            unpacked(&track, &[0, 0, 1, 9]).as_deref(),
            Some(&[0, 0, 1, 9][..])
        );
    }
}

#[test]
fn sound_says_what_the_decoder_has_to_know() {
    let aac = setup(&song("aac", &[0x11, 0x90]), &[]);
    assert_eq!(aac.part(c"csd-0"), Some(&[0x11, 0x90][..]));
    assert_eq!(aac.number(c"sample-rate"), Some(48_000));
    assert_eq!(aac.number(c"channel-count"), Some(2));
    assert_eq!(aac.number(c"width"), None);
    assert_eq!(Setup::new(&song("aac", &[]), &[], 36), None);
    // Some files leave out how much sound there is in a second.
    let mut silent = song("dts", &[]);
    (silent.sample_rate, silent.channels) = (0, 0);
    assert_eq!(Setup::new(&silent, &[], 36), None);
    silent.codec = "amr_nb";
    assert_eq!(setup(&silent, &[]).number(c"sample-rate"), Some(8_000));

    // The times of the packets leave the start out already, so the decoder must not.
    let head = [
        b"OpusHead\x01\x02\x38\x01",
        &[0x80, 0xbb, 0, 0, 0, 0, 0][..],
    ]
    .concat();
    let opus = setup(&song("opus", &head), &[]);
    let quiet = [b"OpusHead\x01\x02\0\0", &[0x80, 0xbb, 0, 0, 0, 0, 0][..]].concat();
    assert_eq!(opus.part(c"csd-0"), Some(&quiet[..]));
    assert_eq!(opus.part(c"csd-1"), Some(&[0; 8][..]));
    assert_eq!(opus.part(c"csd-2"), Some(&[0; 8][..]));
    assert_eq!(Setup::new(&song("opus", b"OpusHead"), &[], 36), None);

    // Three headers, the first two with their sizes. One is longer than a byte can say.
    let comments = vec![7; 260];
    let headers = [&[2, 3, 255, 5][..], b"one", &comments, b"three"].concat();
    let vorbis = setup(&song("vorbis", &headers), &[]);
    assert_eq!(vorbis.part(c"csd-0"), Some(&b"one"[..]));
    assert_eq!(vorbis.part(c"csd-1"), Some(&b"three"[..]));
    assert_eq!(vorbis.written(&[1, 2], true), [1, 2, 255, 255, 255, 255]);
    assert_eq!(Setup::new(&song("vorbis", &[2, 9, 9, 1]), &[], 36), None);

    let mut info = vec![0; 34];
    // 48,000 samples a second, two channels, 24 bits.
    info[10..14].copy_from_slice(&[0x0b, 0xb8, 0x03, 0x70]);
    let flac = setup(&song("flac", &info), &[]);
    let head = flac.part(c"csd-0").unwrap();
    assert_eq!((&head[..8], head.len()), (&b"fLaC\x80\0\0\x22"[..], 42));
    assert_eq!(flac.number(c"pcm-encoding"), Some(4));
    info[12..14].copy_from_slice(&[0x02, 0xf0]);
    let flac = setup(&song("flac", &info), &[]);
    assert_eq!(flac.number(c"pcm-encoding"), None);
    assert_eq!(Setup::new(&song("flac", &info[1..]), &[], 36), None);

    let mut alac = song("alac", &[]);
    assert_eq!(Setup::new(&alac, &[], 36), None);
    alac.records = vec![(*b"alac", [&[0; 4][..], &[9; 24]].concat())];
    assert_eq!(setup(&alac, &[]).part(c"csd-0"), Some(&[9; 24][..]));
}

#[test]
fn colors_and_brightness_come_from_the_file() {
    let color = |setup: &Setup| {
        [c"color-standard", c"color-transfer", c"color-range"].map(|name| setup.number(name))
    };
    let mut track = film("vp9", &[]);
    assert_eq!(color(&setup(&track, &[])), [None; 3]);
    track.records = vec![(*b"vpcC", hex("010000000200a20910090000"))];
    assert_eq!(color(&setup(&track, &[])), [Some(6), Some(6), Some(2)]);
    // What the file says counts more.
    track.color = Some([1, 1, 1, 1]);
    assert_eq!(color(&setup(&track, &[])), [Some(1), Some(3), Some(1)]);
    // Half of an answer is none.
    track.color = Some([9, 2, 9, 0]);
    assert_eq!(color(&setup(&track, &[])), [None; 3]);

    let display = hex("33c286c41d4c0bb884d03e803d1340420098968000000001");
    track.records = vec![(*b"mdcv", display), (*b"clli", hex("03e80190"))];
    let info = "00d084803ec233c4864c1db80b133d4240e8030100e8039001";
    let set = setup(&track, &[]);
    assert_eq!(set.part(c"hdr-static-info"), Some(&hex(info)[..]));
    track.records.remove(0);
    let info = [&[0; 21][..], &hex("e8039001")].concat();
    let set = setup(&track, &[]);
    assert_eq!(set.part(c"hdr-static-info"), Some(&info[..]));
}

#[test]
fn a_turn_goes_the_other_way_round() {
    let mut track = film("vp8", &[]);
    for (turn, other) in [
        (0, None),
        (-90, Some(90)),
        (90, Some(270)),
        (180, Some(180)),
    ] {
        track.rotation = turn;
        assert_eq!(setup(&track, &[]).number(c"rotation-degrees"), other);
    }
    // Nobody knows its size yet.
    (track.width, track.height) = (0, 0);
    assert_eq!(setup(&track, &[]).number(c"width"), Some(1280));
}

#[test]
fn dolby_vision_states_its_profile_and_level() {
    let mut track = film("hevc", &hex(HEVC));
    track.dolby = true;
    // Profile 5, level 6, with everything in one layer.
    let record = [1, 0, 5 << 1, 6 << 3 | 5, 0];
    track.records = vec![(*b"dvcC", record.to_vec())];
    let set = setup(&track, &[]);
    let numbers = [c"profile", c"level"].map(|name| set.number(name));
    assert_eq!(numbers, [Some(32), Some(32)]);
    assert!(set.part(c"csd-0").is_some());
}

#[test]
fn only_messages_about_brightness_reach_an_old_decoder() {
    let track = film("av1", &hex("81004c000a0e0200000519bfc700be1424402410"));
    // A time, two messages of the same form, and one of another.
    let time = "1200";
    let bright = "2a0904b5003c0001040102";
    let other = "2a0604b5003b0009";
    let light = "2a0601000a00ff80";
    // With a layer, and without a size because it is the last one.
    let last = "2c0004b5003b";
    let packet = hex(&[time, bright, other, light, last].concat());
    let quiet = "2a061fb5003b0009";
    let quiet = hex(&[time, bright, quiet, light, "2c001fb5003b"].concat());
    assert_eq!(setup(&track, &[]).written(&packet, true), quiet);
    // Newer ones know the difference, and a picture with 8 bits has no such messages.
    let new = Setup::new(&track, &[], 37).unwrap();
    assert_eq!(new.written(&packet, true), packet);
    let flat = film("av1", &hex("81000c00"));
    assert_eq!(setup(&flat, &[]).written(&packet, true), packet);
}

#[test]
fn damaged_media_does_no_harm() {
    let mut seed = 7_u64;
    let mut roll = |sides: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % sides
    };
    let codecs = [
        "h264", "hevc", "av1", "vp9", "vp8", "mpeg4", "aac", "opus", "vorbis", "flac", "alac",
        "mp3", "", "theora",
    ];
    let starts = [
        record(4),
        hex(HEVC),
        b"OpusHead".to_vec(),
        vec![2, 255, 255],
        vec![0, 0, 0, 1],
        hex("81004c000a0e"),
    ];
    for n in 0..20_000 {
        let codec = codecs[n % codecs.len()];
        let mut bytes = |most: u64| -> Vec<u8> {
            let count = roll(most);
            // Small numbers and zeros are more likely, as in real headers.
            (0..count).map(|_| (roll(256) >> roll(9)) as u8).collect()
        };
        let (mut config, packet) = (bytes(60), bytes(80));
        if n % 2 == 0 {
            config = [&starts[n / 2 % starts.len()][..], &config].concat();
            config.truncate(40 + n % 100);
        }
        let mut track = if n % 3 == 0 {
            song(codec, &config)
        } else {
            film(codec, &config)
        };
        for name in [b"vpcC", b"mdcv", b"clli", b"dvcC", b"alac"] {
            track.records.push((*name, bytes(30)));
        }
        track.dolby = n % 5 == 0;
        if let Some(setup) = Setup::new(&track, &packet, 30) {
            setup.written(&packet, n % 2 == 0);
        }
    }
}
