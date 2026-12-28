pub mod decoder;
mod turned;

use super::{system::*, *};
use decoder::*;
use std::sync::{Arc, PoisonError};
use xvp_core::{file::Track, time::Timescale};

const CLIP: &[u8] = include_bytes!("../../../../testdata/Clip.mp4");
const SIGNS: &[u8] = include_bytes!("../../../../testdata/Signs.mp4");
const VARIABLE: &[u8] = include_bytes!("../../../../testdata/Variable.mp4");
const TRACKS: &[u8] = include_bytes!("../../../../testdata/Tracks.mkv");
const DEEP: &[u8] = include_bytes!("../../../../testdata/Deep.mkv");
const AV1: &[u8] = include_bytes!("../../../../testdata/AV1.mp4");

fn ms(time: i64) -> Time {
    Time::from_millis(time)
}

/// Bytes from their digits.
fn hex(digits: &str) -> Vec<u8> {
    let digits = digits.as_bytes().chunks(2);
    let digits = digits.map(|two| std::str::from_utf8(two).unwrap());
    digits
        .map(|two| u8::from_str_radix(two, 16).unwrap())
        .collect()
}

/// A track that is made up, with packets that each last so many samples or, for
/// pictures, 40 ms.
fn made_up(change: impl FnOnce(&mut Track), samples: i64, media: &[&str]) -> Vec<Packet> {
    let kind = if samples == 0 {
        Kind::Video
    } else {
        Kind::Audio
    };
    let one = first(CLIP.to_vec(), kind).swap_remove(0);
    let mut length = ms(40);
    let mut packets = as_track(&vec![one; media.len()], |track| {
        track.config.clear();
        track.records.clear();
        (track.width, track.height) = if samples == 0 { (64, 64) } else { (0, 0) };
        track.color = None;
        change(track);
        if samples > 0 {
            length = Timescale::new(track.sample_rate).unwrap().time(samples);
        }
    });
    let mut time = Time::ZERO;
    for (at, (packet, media)) in packets.iter_mut().zip(media).enumerate() {
        packet.data = Piece::all(hex(media));
        (packet.decode, packet.present, packet.duration) = (time, time, length);
        (packet.key, packet.fresh) = (at == 0, at == 0);
        time += length;
    }
    packets
}

fn close(one: f64, other: f64) -> bool {
    (one - other).abs() < 1e-6
}

/// The sound has no hole and no overlap between its buffers.
fn is_continuous(made: &[Made]) -> bool {
    let spans: Vec<_> = made.iter().map(Made::span).collect();
    spans.windows(2).all(|two| close(two[0].1, two[1].0))
}

#[test]
fn pictures_that_refer_ahead_come_out_complete_and_on_time() {
    let packets = first(VARIABLE.to_vec(), Kind::Video);
    let mut shown = pictures(&wrap(&packets)).unwrap();
    shown.sort_by(|a, b| a.time.total_cmp(&b.time));
    // As ffprobe has them.
    let times = [0., 0.04, 0.16, 0.24, 0.4, 0.44, 0.68, 0.92];
    assert_eq!(shown.len(), times.len());
    for (picture, time) in shown.iter().zip(times) {
        assert!(close(picture.time, time), "{} is not {time}", picture.time);
        assert_eq!(picture.size, (64, 48));
    }
}

#[test]
fn a_decoder_can_do_without_pictures_that_nobody_refers_to() {
    let packets = first(SIGNS.to_vec(), Kind::Video);
    let all = pictures(&wrap(&packets)).unwrap();
    let mut buffers = Buffers::default();
    let mut rest = Vec::new();
    for packet in &packets {
        assert!(!buffers.is_spare(packet), "a viewer needs it");
        let hidden = Packet {
            shown: false,
            ..packet.clone()
        };
        if !buffers.is_spare(&hidden) {
            rest.extend(buffers.wrap(std::slice::from_ref(packet)).map(Made));
        }
    }
    // Nearly a third of them are like that.
    assert!(rest.len() * 4 < packets.len() * 3, "{}", rest.len());
    let others = pictures(&rest).unwrap();
    assert_eq!(others.len(), rest.len());
    assert!(others.iter().all(|picture| all.contains(picture)));
}

#[test]
fn a_file_with_pictures_and_sound_plays_to_its_end() {
    let made = wrap(&first(CLIP.to_vec(), Kind::Video));
    let shown = pictures(&made).unwrap();
    assert_eq!((made.len(), shown.len()), (96, 96));
    assert!(shown.is_sorted_by(|a, b| a.time < b.time));

    let packets = first(CLIP.to_vec(), Kind::Audio);
    let made = wrap(&packets);
    let counts: Vec<_> = made.iter().map(Made::count).collect();
    assert_eq!(counts.iter().sum::<usize>(), 189);
    // Half a second is 23 packets and a bit.
    assert!(counts.iter().all(|&count| count <= 23) && made.len() == 9);
    assert!(is_continuous(&made));
    let sound = sound(&made).unwrap();
    assert_eq!((sound.rate, sound.channels), (48_000., 1));
    assert_eq!(sound.frames(), 189 * 1024);
}

#[test]
fn aac_uses_the_same_clock_with_and_without_an_equalizer() {
    let packets = first(CLIP.to_vec(), Kind::Audio);
    let mut buffers = Buffers::default();
    let mut made = Vec::new();
    for (index, group) in packets.chunks(10).enumerate() {
        let gains = if (2..12).contains(&index) {
            [4; 10]
        } else {
            [0; 10]
        };
        buffers.equalize(gains);
        let sample = Made(buffers.wrap(group).unwrap());
        let expected = if (2..=12).contains(&index) {
            *b"lpcm"
        } else {
            *b"aac "
        };
        assert_eq!(sample.codec(), expected, "buffer {index}");
        if expected == *b"lpcm" {
            assert_eq!(sample.count(), group.len() * 1024);
        }
        made.push(sample);
    }
    assert!(is_continuous(&made));
    let heard = sound(&made[2..13]).unwrap();
    assert_eq!(heard.frames(), 110 * 1024);
    assert!(heard.samples.iter().any(|sample| sample.abs() > 0.01));
}

#[test]
fn rapid_equalizer_changes_keep_the_signal_in_step() {
    let packets = first(CLIP.to_vec(), Kind::Audio);
    let reference = sound(&wrap(&packets)).unwrap();
    let mut buffers = Buffers::default();
    let mut made = Vec::new();
    for (index, packet) in packets.iter().enumerate() {
        // Every fourth packet goes to the renderer still compressed.
        let active = matches!(index % 4, 1 | 2);
        buffers.equalize(if active { [-6; 10] } else { [0; 10] });
        let sample = Made(buffers.wrap(std::slice::from_ref(packet)).unwrap());
        if index % 4 == 0 {
            assert_eq!(sample.codec(), *b"aac ");
        } else {
            assert_eq!(sample.codec(), *b"lpcm");
            let pcm = sound(std::slice::from_ref(&sample)).unwrap();
            assert_eq!(pcm.frames(), 1024);
            let start = index * 1024;
            let source = &reference.samples[start..start + 1024];
            let energy = |samples: &[f32]| samples[512..].iter().map(|x| x * x).sum::<f32>();
            let plain = energy(source);
            if plain > 0.1 {
                let ratio = energy(&pcm.samples) / plain;
                if active {
                    assert!((0.01..0.7).contains(&ratio), "{index}: {ratio}");
                } else {
                    assert!((0.97..1.03).contains(&ratio), "{index}: {ratio}");
                    let error = pcm.samples[512..]
                        .iter()
                        .zip(&source[512..])
                        .map(|(a, b)| (a - b).powi(2))
                        .sum::<f32>();
                    assert!(error < plain * 0.001, "{index}: {error}");
                }
            }
        }
        made.push(sample);
    }
    assert!(is_continuous(&made));
}

#[test]
fn the_same_works_for_matroska() {
    let shown = pictures(&wrap(&first(TRACKS.to_vec(), Kind::Video))).unwrap();
    assert_eq!(shown.len(), 48);
    let made = wrap(&first(TRACKS.to_vec(), Kind::Audio));
    assert!(is_continuous(&made));
    let heard = sound(&made).unwrap();
    assert_eq!((heard.rate, heard.frames()), (44_100., 174 * 1024));
    // It is a tone of 330 Hz.
    assert!(heard.tone(0, 330.) > 0.1 && heard.tone(0, 440.) < 0.01);

    // Lossless sound for six speakers, in the order of WAV.
    let made = wrap(&first(DEEP.to_vec(), Kind::Audio));
    assert_eq!(made[0].layers()[0], (*b"flac", 48_000, 6, 121));
    let packets = made.iter().map(Made::count).sum::<usize>();
    let heard = sound(&made).unwrap();
    assert_eq!((packets, heard.channels), (47, 6));
    let (_, end) = made[made.len() - 1].span();
    assert!(close(
        heard.frames() as f64 / 48_000.,
        end - made[0].span().0
    ));
}

#[test]
fn media_stays_where_it_is_and_goes_with_its_last_buffer() {
    let whole = Arc::new(CLIP.to_vec());
    let file = open(&whole).unwrap();
    for index in 0..2 {
        let packets = packets(&whole, &file, index);
        assert_eq!(Arc::strong_count(&whole), 1 + packets.len());
        let made = wrap(&packets);
        let first = packets[0].data.bytes().unwrap();
        assert_eq!(made[0].place(), (first.as_ptr(), first.len()));
        drop(packets);
        assert!(Arc::strong_count(&whole) > made.len());
        if index == 0 {
            pictures(&made).unwrap();
        }
        drop(made);
        assert_eq!(Arc::strong_count(&whole), 1);
    }
}

#[test]
fn a_buffer_outlives_the_player_and_can_be_released_anywhere() {
    let mut buffers = Buffers::default();
    let packets = first(CLIP.to_vec(), Kind::Video);
    let whole = Arc::downgrade(&packets[0].data.whole);
    let made = Made(buffers.wrap(&packets[..1]).unwrap());
    drop((buffers, packets));
    assert!(!made.bytes().is_empty());
    std::thread::scope(|scope| scope.spawn(move || drop(made.0)).join()).unwrap();
    assert!(whole.upgrade().is_none());
}

#[test]
fn each_picture_says_what_the_decoder_may_do_with_it() {
    let mut packets = first(VARIABLE.to_vec(), Kind::Video);
    packets[1].shown = false;
    let made = wrap(&packets[..3]);
    let marks = |made: &Made| {
        [
            made.is_marked(kCMSampleAttachmentKey_NotSync, kCFBooleanTrue),
            made.is_marked(kCMSampleAttachmentKey_DependsOnOthers, kCFBooleanTrue),
            made.is_marked(kCMSampleAttachmentKey_DependsOnOthers, kCFBooleanFalse),
            made.is_marked(kCMSampleAttachmentKey_DoNotDisplay, kCFBooleanTrue),
            made.resets(),
        ]
    };
    assert_eq!(marks(&made[0]), [false, false, true, false, true]);
    assert_eq!(marks(&made[1]), [true, true, false, true, false]);
    assert_eq!(marks(&made[2]), [true, true, false, false, false]);
}

#[test]
fn sound_for_the_decoder_alone_is_not_heard() {
    let mut packets = first(CLIP.to_vec(), Kind::Audio);
    for packet in &mut packets[..3] {
        packet.shown = false;
    }
    let made = wrap(&packets);
    let ((start, end), heard) = (made[0].span(), made[0].heard());
    assert!(close(heard.0, start + 3. * 1024. / 48_000.));
    assert!(close(heard.1, end));
    assert!(made[0].resets() && !made[1].resets());
    // It can only be cut off at the start.
    packets[10].shown = false;
    let mut buffers = Buffers::default();
    assert!(buffers.joins(&packets[..9], &packets[9]));
    assert!(!buffers.joins(&packets[..10], &packets[10]));
}

#[test]
fn nobody_hears_what_comes_before_the_border() {
    let packets = first(CLIP.to_vec(), Kind::Audio);
    let border = packets[2].present + ms(10);
    let buffer = |floor| {
        let mut buffers = Buffers {
            floor,
            ..Buffers::default()
        };
        Made(buffers.wrap(&packets[..4]).unwrap())
    };
    let (all, cut) = (buffer(None), buffer(Some(border)));
    assert_eq!(all.heard(), all.span());
    // Within a packet, to the sample.
    assert!(close(cut.heard().0, border.as_seconds()));
    assert_eq!((cut.span(), cut.heard().1), (all.span(), all.span().1));
}

#[test]
fn a_recording_can_end_within_a_packet() {
    let mut packets = first(CLIP.to_vec(), Kind::Audio);
    packets.truncate(3);
    packets[1].duration = ms(10);
    let made = wrap(&packets);
    assert_eq!(made.len(), 2);
    assert!(close(
        made[0].heard().1,
        made[0].span().1 - 1024. / 48_000. + 0.01
    ));
}

#[test]
fn rounded_times_make_no_clicks_and_real_gaps_stay() {
    let mut packets = first(CLIP.to_vec(), Kind::Audio);
    let exact = packets[60].present;
    for packet in &mut packets {
        let rounded = (packet.present.as_seconds() * 1000.).round();
        packet.present = ms(rounded as i64);
        packet.duration = Time::ZERO;
    }
    let made = wrap(&packets);
    assert!(is_continuous(&made) && made.len() < 12);

    for packet in &mut packets[60..] {
        packet.present += ms(100);
    }
    let made = wrap(&packets);
    let after = (exact + ms(100)).as_seconds();
    let gaps = made.windows(2).filter(|two| !is_continuous(two));
    let starts: Vec<_> = gaps.map(|two| two[1].span().0).collect();
    assert!(starts.len() == 1 && (starts[0] - after).abs() < 0.001);
}

#[test]
fn small_differences_do_not_add_up_within_a_buffer() {
    // Each packet comes a millisecond later than the one before it ends.
    let mut packets = first(CLIP.to_vec(), Kind::Audio);
    for (at, packet) in packets.iter_mut().enumerate() {
        packet.present = Time::from_micros(22_333 * at as i64);
        packet.duration = Time::ZERO;
    }
    let made = wrap(&packets);
    let mut stated = packets.iter().map(|packet| packet.present.as_seconds());
    for made in &made {
        let (start, end) = made.span();
        let last = stated.nth(made.count() - 1).unwrap();
        assert!(
            (end - 1024. / 48_000. - last).abs() < 0.005,
            "{start} {end}"
        );
    }
}

#[test]
fn a_new_format_or_a_fresh_start_gets_a_buffer_of_its_own() {
    let packets = first(CLIP.to_vec(), Kind::Audio);
    let mut other = as_track(&packets, |_| {});
    let mut buffers = Buffers::default();
    assert!(buffers.joins(&[], &packets[0]));
    assert!(buffers.joins(&packets[..1], &packets[1]));
    assert!(!buffers.joins(&packets[..1], &other[1]));
    assert!(
        buffers
            .wrap(&[packets[0].clone(), other[1].clone()])
            .is_none()
    );
    other[1].fresh = true;
    assert!(!buffers.joins(&other[..1], &other[1]));

    let pictures = first(CLIP.to_vec(), Kind::Video);
    assert!(!buffers.joins(&pictures[..1], &pictures[1]));
    assert!(buffers.wrap(&pictures[..2]).is_none());
    assert!(buffers.wrap(&[]).is_none());
}

/// The parameters of H.264 that a clip has, for the sequence and for its pictures.
fn parameters(packets: &[Packet]) -> [Vec<u8>; 2] {
    let config = &packets[0].format.track.config;
    let part = |at: usize| {
        let size = u16::from_be_bytes([config[at], config[at + 1]]);
        config[at + 2..][..size.into()].to_vec()
    };
    let one = part(6);
    let two = part(6 + 2 + one.len() + 1);
    [one, two]
}

#[test]
fn start_codes_become_lengths_without_a_copy_of_the_media() {
    let packets = first(CLIP.to_vec(), Kind::Video);
    let expected = pictures(&wrap(&packets)).unwrap();
    // The lengths in this file take as many bytes as a start code.
    let mut whole = packets[0].data.whole.to_vec();
    for packet in &packets {
        let mut at = packet.data.offset;
        let end = at + packet.data.size;
        while at < end {
            let size = u32::from_be_bytes(*whole[at..].first_chunk().unwrap());
            whole[at..][..4].copy_from_slice(&[0, 0, 0, 1]);
            at += 4 + size as usize;
        }
    }
    let [one, two] = parameters(&packets);
    let config = [&[0, 0, 0, 1], &one[..], &[0, 0, 1], &two].concat();
    let mut marked = as_track(&packets, |track| track.config = config);
    let whole = Arc::new(whole);
    for packet in &mut marked {
        packet.data.whole = whole.clone();
    }
    let made = wrap(&marked);
    assert_eq!(made[5].bytes(), packets[5].data.bytes().unwrap());
    assert!(made[0].atom("avcC").is_some());
    assert_eq!(pictures(&made).unwrap(), expected);
}

#[test]
fn bytes_that_a_file_leaves_out_are_put_back() {
    let packets = first(CLIP.to_vec(), Kind::Audio);
    let whole = packets[5].data.bytes().unwrap();
    let mut short = as_track(&packets[5..6], |track| {
        track.packing = Packing::Prefix(whole[..3].to_vec());
    });
    short[0].data.offset += 3;
    short[0].data.size -= 3;
    assert_eq!(wrap(&short)[0].bytes(), whole);
    for packing in [Packing::Zlib, Packing::Lines(2)] {
        let packed = as_track(&packets[..1], |track| track.packing = packing);
        assert!(Buffers::default().wrap(&packed).is_none());
    }
}

const HEVC: &str = "0102200000009000000000001ef000fcfdfafa00000f04a00001001840010c01ffff0220000003\
    0090000003000003001e928090a10001002b42010102200000030090000003000003001ea0208104d964a924caf016\
    a122012080000003008000000c84a2000100074401c172b4224027000200094e01900403e8019080001e4e01891833\
    c286c41d4c0bb884d03e803d13404200989680000003000180";
const HEVC_PICTURES: [&str; 2] = [
    "000000094e01900403e80190800000001e4e01891833c286c41d4c0bb884d03e803d134042009896800000030001\
    800000000d2801af1d800850d45d1dd8aa9b",
    "0000000a0201d0097e10c63bfa84",
];
const LIGHT: &str = "03e80190";
const DISPLAY: &str = "33c286c41d4c0bb884d03e803d1340420098968000000001";

fn hevc(change: impl FnOnce(&mut Track)) -> Vec<Packet> {
    let base = |track: &mut Track| {
        (track.codec, track.config) = ("hevc", hex(HEVC));
        change(track);
    };
    made_up(base, 0, &HEVC_PICTURES)
}

#[test]
fn a_description_of_hdr_has_the_brightness_of_the_display() {
    let bright = |made: &Made| {
        let light = data(&hex(LIGHT)).unwrap();
        let display = data(&hex(DISPLAY)).unwrap();
        let transfer = transfer(16).unwrap();
        made.says(kCMFormatDescriptionExtension_ContentLightLevelInfo, &light)
            && made.says(
                kCMFormatDescriptionExtension_MasteringDisplayColorVolume,
                &display,
            )
            && made.says(kCMFormatDescriptionExtension_TransferFunction, &transfer)
    };
    // The pictures know it themselves.
    let made = wrap(&hevc(|_| {}));
    assert!(bright(&made[0]));
    assert_eq!(made[0].codec(), *b"hvc1");
    let shown = pictures(&made).unwrap();
    assert_eq!((shown.len(), shown[0].size), (2, (64, 64)));

    // Or only the container does.
    let boxes = |track: &mut Track| {
        track.color = Some([9, 16, 9, 0]);
        track.records = vec![(*b"mdcv", hex(DISPLAY)), (*b"clli", hex(LIGHT))];
    };
    let made = wrap(&as_track(&first(CLIP.to_vec(), Kind::Video), boxes));
    assert!(bright(&made[0]));
}

#[test]
fn brightness_is_found_behind_other_messages() {
    // The record ends before its messages, and the picture has all of them in one unit.
    let record = hex(HEVC);
    let end = record.windows(3).position(|three| three == [39, 0, 2]);
    let message = [
        &hex("4e01"),
        &hex("880140"),
        &[&[137, 24], &hex(DISPLAY)[..]].concat(),
        &[&[144, 4], &hex(LIGHT)[..]].concat(),
        &hex("80"),
    ]
    .map(|part| &part[..])
    .concat();
    let picture = hex(HEVC_PICTURES[0]);
    let slice = &picture[picture.len() - 17..];
    let mut packets = hevc(|track| {
        track.config.truncate(end.unwrap());
        track.config[22] = 3;
    });
    packets.truncate(1);
    let size = (message.len() as u32).to_be_bytes();
    packets[0].data = Piece::all([&size, &message[..], slice].concat());
    let made = wrap(&packets);
    let light = data(&hex(LIGHT)).unwrap();
    let display = data(&hex(DISPLAY)).unwrap();
    assert!(made[0].says(kCMFormatDescriptionExtension_ContentLightLevelInfo, &light));
    assert!(made[0].says(
        kCMFormatDescriptionExtension_MasteringDisplayColorVolume,
        &display
    ));
    // A damaged one does not cost the rest.
    let damaged = [&[0, 0, 0, 4, 78, 1, 5, 255], slice].concat();
    packets[0].data = Piece::all(damaged);
    let transfer = transfer(16).unwrap();
    assert!(wrap(&packets)[0].says(kCMFormatDescriptionExtension_TransferFunction, &transfer));
}

#[test]
fn a_configuration_tells_the_colors_that_the_file_leaves_out() {
    let bright = |made: &Made| {
        made.says(
            kCMFormatDescriptionExtension_ColorPrimaries,
            &primaries(9).unwrap(),
        ) && made.says(
            kCMFormatDescriptionExtension_TransferFunction,
            &transfer(16).unwrap(),
        )
    };
    let vp9 = |color| {
        let change = |track: &mut Track| {
            (track.codec, track.color) = ("vp9", color);
            track.records = vec![(*b"vpcC", hex("010000000200a20910090000"))];
        };
        bright(&wrap(&made_up(change, 0, &VP9_PICTURES[..1]))[0])
    };
    assert!(vp9(None));
    // What the file says counts more.
    assert!(!vp9(Some([1, 1, 1, 0])));
    let av1 = |config| {
        let change = |track: &mut Track| (track.codec, track.config) = ("av1", hex(config));
        wrap(&made_up(change, 0, &["00"])).swap_remove(0)
    };
    assert!(bright(&av1("81004c000a0e0200000519bfc700be1424402410")));
    // Without the configuration, a picture of VP9 at least tells its range.
    let picture = "824983421003f003f60038241c184a00003060000013b818000000";
    let made = wrap(&made_up(|track| track.codec = "vp9", 0, &[picture]));
    assert!(made[0].says(
        kCMFormatDescriptionExtension_FullRangeVideo,
        &kCFBooleanTrue
    ));
}

fn pairs(pairs: &[(Constant, f64)]) -> Owned<Dictionary> {
    let mut list = Owned::<Dictionary>::empty().unwrap();
    for (name, value) in pairs {
        list.set(name, &number(*value).unwrap());
    }
    list
}

fn is_shaped(made: &Made, across: u32, down: u32) -> bool {
    let aspect = pairs(&[
        (
            kCMFormatDescriptionKey_PixelAspectRatioHorizontalSpacing,
            across.into(),
        ),
        (
            kCMFormatDescriptionKey_PixelAspectRatioVerticalSpacing,
            down.into(),
        ),
    ]);
    made.says(kCMFormatDescriptionExtension_PixelAspectRatio, &aspect)
}

#[test]
fn pictures_keep_their_size_and_shape_if_the_file_does_not_know_better() {
    let packets = as_track(&first(CLIP.to_vec(), Kind::Video)[..1], |track| {
        (track.width, track.height) = (640, 90);
    });
    let made = wrap(&packets);
    assert_eq!(made[0].size(), (320, 180));
    assert_eq!(pictures(&made).unwrap()[0].size, (320, 180));
    // The parameters have samples of 16 to 11, and square ones are what a reader assumes.
    let config = "0101600000009000000000003cf000fcfdf8f800000f03a00001001840010c01ffff016000000300\
        90000003000003003c959809a10001002b42010101600000030090000003000003003ca00a080b9f796566924ca\
        f046808000003000800000300c840a2000100074401c172b46240";
    let shaped = |records| {
        let mut packets = hevc(|track| {
            (track.config, track.records) = (hex(config), records);
            track.aspect = (1, 1);
        });
        packets.truncate(1);
        wrap(&packets).swap_remove(0)
    };
    assert!(is_shaped(&shaped(Vec::new()), 16, 11));
    let square = [1_u32, 1].map(u32::to_be_bytes).concat();
    assert!(is_shaped(&shaped(vec![(*b"pasp", square)]), 1, 1));
}

#[test]
fn the_container_corrects_colors_and_shape() {
    let clap = [1280, 1, 700, 1, 0, 1, u32::from_be_bytes([255; 4]), 2];
    let made = wrap(&as_track(&first(CLIP.to_vec(), Kind::Video), |track| {
        track.color = Some([5, 6, 5, 1]);
        track.aspect = (4, 3);
        track.records = vec![(*b"clap", clap.map(u32::to_be_bytes).concat())];
    }));
    let says = |name, value: Option<Constant>| made[0].says(name, &value.unwrap());
    assert!(says(
        kCMFormatDescriptionExtension_ColorPrimaries,
        primaries(5)
    ));
    assert!(says(kCMFormatDescriptionExtension_YCbCrMatrix, matrix(5)));
    assert!(made[0].says(
        kCMFormatDescriptionExtension_FullRangeVideo,
        &kCFBooleanTrue
    ));
    assert!(is_shaped(&made[0], 4, 3));
    let aperture = pairs(&[
        (kCMFormatDescriptionKey_CleanApertureWidth, 1280.),
        (kCMFormatDescriptionKey_CleanApertureHeight, 700.),
        (kCMFormatDescriptionKey_CleanApertureHorizontalOffset, 0.),
        (kCMFormatDescriptionKey_CleanApertureVerticalOffset, -0.5),
    ]);
    assert!(made[0].says(kCMFormatDescriptionExtension_CleanAperture, &aperture));
}

#[test]
fn dolby_vision_gets_its_own_type_only_if_nothing_else_can_show_it() {
    // Version, then profile and level, then which layers there are.
    let record = |profile: u8| vec![1, 0, profile << 1, 0x35, 0, 0, 0, 0];
    let layer = [0, 0, 0, 5, 62 << 1, 1, 25, 8, 9];
    let made = |dolby, name, profile, layer: &[u8]| {
        let mut packets = hevc(|track| {
            track.dolby = dolby;
            track.records = vec![(name, record(profile))];
        });
        for packet in &mut packets {
            packet.data = Piece::all([packet.data.bytes().unwrap(), layer].concat());
        }
        wrap(&packets)
    };
    let kind = |dolby, name, profile, layer| {
        let made = made(dolby, name, profile, layer);
        let atoms = ["hvcC", "dvcC", "dvvC"].map(|name| made[0].atom(name).is_some());
        (made[0].codec(), atoms)
    };
    let (dvcc, dvvc) = (*b"dvcC", *b"dvvC");
    assert_eq!(kind(true, dvcc, 5, &layer), (*b"dvh1", [true, true, false]));
    assert_eq!(
        kind(false, dvvc, 8, &layer),
        (*b"hvc1", [true, false, true])
    );
    assert_eq!(
        kind(false, dvcc, 7, &layer),
        (*b"hvc1", [true, false, false])
    );
    // The system refuses pictures that were stripped of what the record promises.
    let stripped = made(false, dvvc, 8, &[]);
    assert_eq!(stripped[0].atom("dvvC"), None);
    assert_eq!(pictures(&stripped).unwrap().len(), 2);
}

#[test]
fn parameters_can_be_in_the_pictures_alone() {
    // A record without parameters, as `avc3` has it.
    let packets = first(CLIP.to_vec(), Kind::Video);
    let media = with_parameters(&packets);
    let empty = [&packets[0].format.track.config[..5], &[0xe0, 0]].concat();
    let mut packets = as_track(&packets[..1], |track| track.config = empty);
    packets[0].data = Piece::all(media);
    let made = wrap(&packets);
    assert!(made[0].atom("avcC").unwrap().len() > 30);
    assert_eq!(pictures(&made).unwrap().len(), 1);
}

/// The parameters of a clip in front of its first picture, with the lengths that packets
/// have.
fn with_parameters(packets: &[Packet]) -> Vec<u8> {
    let mut media = Vec::new();
    for unit in parameters(packets) {
        media.extend((unit.len() as u32).to_be_bytes());
        media.extend(unit);
    }
    media.extend(packets[0].data.bytes().unwrap());
    media
}

#[test]
fn pictures_can_change_their_size_without_a_new_format() {
    let large = first(CLIP.to_vec(), Kind::Video);
    let mut small = first(VARIABLE.to_vec(), Kind::Video);
    small[0].data = Piece::all(with_parameters(&small));
    // The same ones again are no change.
    let mut again = large[0].clone();
    again.data = Piece::all(with_parameters(&large));
    let mut packets = vec![large[0].clone(), again];
    packets.extend(small);
    for packet in &mut packets {
        packet.format = large[0].format.clone();
    }
    let made = wrap(&packets);
    assert_eq!(made[0].size(), made[1].size());
    let sizes = [&made[..2], &made[2..]].map(|made| {
        let shown = pictures(made).unwrap();
        (shown.len(), shown[0].size)
    });
    assert_eq!(sizes, [(2, made[0].size()), (8, (64, 48))]);
    // Back at the start, the ones of the file count again.
    packets.push(large[0].clone());
    let made = wrap(&packets);
    assert_eq!(made[10].size(), made[0].size());
    assert_eq!(pictures(&made[10..]).unwrap().len(), 1);
}

#[test]
fn the_parameters_of_the_pictures_count_if_the_file_has_others() {
    let start = [0, 0, 0, 1];
    let mark = |units: &[Vec<u8>]| {
        let units = units.iter().map(|unit| [&start, &unit[..]].concat());
        units.collect::<Vec<_>>().concat()
    };
    let other = mark(&parameters(&first(CLIP.to_vec(), Kind::Video)));
    let packets = first(VARIABLE.to_vec(), Kind::Video);
    let mut marked = as_track(&packets[..1], |track| track.config = other);
    let picture = packets[0].data.bytes().unwrap();
    let mut media = mark(&parameters(&packets));
    let mut rest = picture;
    while let Some(size) = rest.split_off(..4) {
        let size = u32::from_be_bytes(*size.first_chunk().unwrap()) as usize;
        media.extend(mark(&[rest.split_off(..size).unwrap().to_vec()]));
    }
    marked[0].data = Piece::all(media);
    let shown = pictures(&wrap(&marked)).unwrap();
    assert_eq!((shown.len(), shown[0].size), (1, (64, 48)));
    // Damaged ones do not replace good ones.
    let mut damaged = as_track(&packets[..1], |_| {});
    damaged[0].data = Piece::all([&[0, 0, 0, 2, 0x67, 1], picture].concat());
    assert_eq!(wrap(&damaged)[0].size(), (64, 48));
    // Without any that make sense, there is nothing to describe.
    let nonsense = as_track(&packets[..1], |track| track.config = mark(&[vec![0x67, 1]]));
    assert!(Buffers::default().wrap(&nonsense).is_none());
}

const VP9_PICTURES: [&str; 2] = [
    "824983420003f003f60038241c184a00003060000013b818000000",
    "860040929c00500000032000005470",
];

#[test]
fn vp9_and_av1_decode_wherever_the_device_says_so() {
    let _alone = ALONE.write().unwrap_or_else(PoisonError::into_inner);
    let bare = wrap(&made_up(|track| track.codec = "vp9", 0, &VP9_PICTURES));
    assert_eq!(bare[0].atom("vpcC"), Some(hex("010000000000820202020000")));
    let record = hex("01000000000a820202020000");
    let boxed = wrap(&made_up(
        |track| {
            track.codec = "vp9";
            track.records = vec![(*b"vpcC", record.clone())];
        },
        0,
        &VP9_PICTURES,
    ));
    assert_eq!(boxed[0].atom("vpcC"), Some(record));
    for made in [bare, boxed] {
        let shown = decode(&made).map_or(0, |shown| shown.len());
        assert_eq!(shown, if decodes("vp09.00.10.08") { 2 } else { 0 });
    }

    let made = wrap(&first(AV1.to_vec(), Kind::Video));
    assert_eq!((made.len(), made[0].codec()), (10, *b"av01"));
    let shown = decode(&made).map_or(0, |shown| shown.len());
    assert_eq!(shown, if decodes("av01.0.00M.08") { 10 } else { 0 });
}

/// Gray pictures of 32 by 32.
const PRORES: &str = "000000c069637066009400004c6176630020002080000202020000030407090b0d0e0f3f07070\
    b0c0e0f3f3f090b0d0e0f3f3f3f0b0b0d0e3f3f3f3f0b0d0e3f3f3f3f3f0d0e3f3f3f3f3f3f0d3f3f3f3f3f3f3f3f3f\
    3f3f3f3f3f3f0407090b0d0e0f3f07070b0c0e0f3f3f090b0d0e0f3f3f3f0b0b0d0e3f3f3f3f0b0d0e3f3f3f3f3f0d0\
    e3f3f3f3f3f3f0d3f3f3f3f3f3f3f3f3f3f3f3f3f3f3f4000000024000230000c000c300800020002be3f8230823030\
    0800020002be3f82308230";
const JPEG: &str = "ffd8ffe000104a46494600010100000100010000ffdb004300100b0c0e0c0a100e0d0e121110131\
    8281a181616183123251d283a333d3c3933383740485c4e404457453738506d51575f626768673e4d71797064785c65\
    6763ffdb0043011112121815182f1a1a2f6342384263636363636363636363636363636363636363636363636363636\
    36363636363636363636363636363636363636363636363ffc00011080020002003012200021101031101ffc4001400\
    0100000000000000000000000000000000ffc40014100100000000000000000000000000000000ffc40014010100000\
    000000000000000000000000000ffc40014110100000000000000000000000000000000ffda000c0301000211031100\
    3f00000000000000ffd9";
const GRAY_JPEG: &str = "ffd8ffe000104a46494600010100000100010000ffdb004300100b0c0e0c0a100e0d0e1211\
    101318281a181616183123251d283a333d3c3933383740485c4e404457453738506d51575f626768673e4d717970647\
    85c656763ffc0000b080020002001011100ffc40014000100000000000000000000000000000000ffc4001410010000\
    0000000000000000000000000000ffda0008010100003f0000000000ffd9";
const MPEG4: &str = "000001b001000001b58913000001000000012000c48d8800cd0104041443";
const MPEG4_PICTURE: &str = "000001b6106051cb6fe36dbf7f0000c2472dbf8db6fd";

#[test]
fn pictures_that_editors_and_cameras_make_decode_as_they_are() {
    let shown = |codec, config: &[u8], media: &str| {
        let change = |track: &mut Track| {
            (track.codec, track.config) = (codec, config.to_vec());
            (track.width, track.height) = (32, 32);
        };
        let made = wrap(&made_up(change, 0, &[media; 3]));
        let shown = pictures(&made).unwrap();
        let sizes = shown.iter().all(|picture| picture.size == (32, 32));
        let times = shown.iter().map(|picture| picture.time);
        assert!(sizes && times.eq([0., 0.04, 0.08]), "{codec} {shown:?}");
        made[0].codec()
    };
    // Matroska leaves out the length and the name of the frame.
    for media in [PRORES, &PRORES[16..]] {
        assert_eq!(shown("prores", b"apco", media), *b"apco");
    }
    for name in [b"apcs", b"apcn", b"apch"] {
        assert_eq!(shown("prores", name, PRORES), *name);
    }
    for media in [JPEG, GRAY_JPEG] {
        assert_eq!(shown("mjpeg", &[], media), *b"jpeg");
    }
    assert_eq!(shown("mpeg4", &hex(MPEG4), MPEG4_PICTURE), *b"mp4v");
}

const AC3: &str = "0b7796b900402f842903fe757cf9f3e7cf9f3e7cf9f3e7cf9f3e7cf9f3e7cf8cbfba90000036b5ad\
    6b5ad6b5ad6b5a94000000dad6b5ad6b5ad6b5ad6a500000036b5ad6b5ad6b5ad6b5a94000000dad6b5ad6b5ad6b5a\
    d6a500000036b5ad6b5ad6b5ad6b5a94000000dad6b5ad6b5ad6b5ad6a40000000000000000000b2b0";
const EAC3: &str = "0b77003f3287c00000075001ff3abe7cf9f3e7cf9f3e7cf9f3e7cf9f3e7cf9f3e7c00000dad6b5a\
    d6b5ad6b5ad6a400001b5ad6b5ad6b5ad6b5ad48000036b5ad6b5ad6b5ad6b5a9000006d6b5ad6b5ad6b5ad6b52000\
    00dad6b5ad6b5ad6b5ad6a400001b5ad6b5ad6b5ad6b5ad48000000000000000000000000000000c921";
/// Noise for 5.1 without bass, and a further frame with the sides and the rear.
const EIGHT: &str = "0b7700473f87c000000000004000000000000000001400c7cf9f1f3e7cf9f3e7cf9f3e7cf9f3e7\
    cf9f3e7c7cb0013e7cf9c1f3e7cf9f3e7cf9f3e7cf9f3e7cf9f1fec00001f3e7cf4f9f3e7cf9f3e7cf9f3e7cf9f3e7c\
    7fce60000031f3e7c7cf9f3e7cf9f3e7cf9f3e7cf9f1ff3abe0000004f9f3e707cf9f3e7cf9f3e7cf9f3e7c13e7c000\
    0000000000000000a5bc0b7740393c87d1a0000000000000000000003fe757c0000009f3e7ce0f9f3e7cf9f3e7cf9f3\
    e7cf8ff9d5f3e7cf99000003e7cf9e9f3e7cf9f3e7cf9f3e3f9800063e7cf8f9f3e7cf9f3e7cf9f3e7cf9f3e7cf8ff9\
    d5f3e7cf9f3e7cf00000063e7cf8f9f3e7cf9f3e000000000000000000a6a7";
const MP3: &str = "fffb14c40003c00001a400000020000034800000044c414d45342e30";
const FLAC: &str = "0400040000000e0000100bb802f0000012c0281d1df6a4cae29b127dd617fe461ce4";

#[test]
fn a_packet_can_have_only_some_of_the_blocks_of_a_frame() {
    // Three in place of six, as some files have them that are no MP4.
    let packet = EAC3.replacen("0b77003f32", "0b77003f22", 1);
    let made = wrap(&made_up(
        |track| (track.codec, track.sample_rate) = ("eac3", 48_000),
        768,
        &[&packet[..]; 4],
    ));
    assert_eq!(made.len(), 1);
    assert!(close(made[0].span().1, 4. * 768. / 48_000.));
}

/// Four packets of silence decode to as many samples as they say.
#[track_caller]
fn decodes_to(
    change: impl FnOnce(&mut Track),
    samples: i64,
    packet: &str,
    layer: ([u8; 4], u32, u32, u32),
) {
    let made = wrap(&made_up(
        |track| {
            (track.sample_rate, track.channels) = (48_000, layer.2);
            change(track);
        },
        samples,
        &[packet; 4],
    ));
    assert_eq!(made[0].layers().first(), Some(&layer));
    assert!(is_continuous(&made));
    let (_, end) = made[made.len() - 1].span();
    assert!(close(end, 4. * samples as f64 / 48_000.));
    let heard = sound(&made).unwrap();
    let expected = samples as usize * 4;
    // Some decoders keep a little for what follows.
    let missing = expected.abs_diff(heard.frames());
    assert!(missing < 1200, "{} of {expected}", heard.frames());
}

#[test]
fn every_codec_of_sound_decodes_from_what_a_container_keeps() {
    let named = |codec| move |track: &mut Track| track.codec = codec;
    decodes_to(named("ac3"), 1536, AC3, (*b"ac-3", 48_000, 1, 100));
    decodes_to(named("eac3"), 1536, EAC3, (*b"ec-3", 48_000, 1, 100));
    let mp3 = MP3.to_owned() + &"55".repeat(68);
    decodes_to(named("mp3"), 1152, &mp3, (*b".mp3", 48_000, 1, 100));
    decodes_to(
        |track| (track.codec, track.config) = ("flac", hex(FLAC)),
        1024,
        "fff8aa1800ba00000000000060aa",
        (*b"flac", 48_000, 2, 101),
    );
    let alac = "00000000000010000010280a0e02000000004004001770000000bb80";
    for (config, records) in [("", alac), (&alac[8..], "")] {
        decodes_to(
            |track| {
                (track.codec, track.config) = ("alac", hex(config));
                track.records = vec![(*b"alac", hex(records))];
            },
            4096,
            "20000000000f0801000000000000000f080100000000000000ff87ffbfe1fffc",
            (*b"alac", 48_000, 2, 101),
        );
    }
    let head = "4f707573486561640102380180bb0000000000";
    decodes_to(
        |track| (track.codec, track.config) = ("opus", hex(head)),
        960,
        "0808acb30ec6",
        (*b"opus", 48_000, 2, 101),
    );
    for (codec, size) in [
        ("pcm_u8", 1),
        ("pcm_s8", 1),
        ("pcm_s16le", 2),
        ("pcm_s24be", 3),
        ("pcm_s32le", 4),
        ("pcm_f32le", 4),
        ("pcm_f32be", 4),
        ("pcm_f64le", 8),
        ("pcm_f64be", 8),
        ("pcm_alaw", 1),
        ("pcm_mulaw", 1),
    ] {
        let name = match codec {
            "pcm_alaw" => *b"alaw",
            "pcm_mulaw" => *b"ulaw",
            _ => *b"lpcm",
        };
        let packet = "00".repeat(8 * size * 480);
        decodes_to(named(codec), 480, &packet, (name, 48_000, 8, 189));
    }
}

#[test]
fn further_channels_of_dolby_are_where_the_frame_says() {
    let made = |record: &str| {
        let change = |track: &mut Track| {
            (track.codec, track.sample_rate, track.channels) = ("eac3", 48_000, 8);
            if !record.is_empty() {
                track.records = vec![(*b"dec3", hex(record))];
            }
        };
        wrap(&made_up(change, 1536, &[EIGHT; 8]))
    };
    // Without a record, with the right one, and with the one of FFmpeg.
    for record in ["", "1400200f0202", "1400200f0210"] {
        let made = made(record);
        assert_eq!(made[0].layers()[0], (*b"ec-3", 48_000, 8, 160));
        let heard = sound(&made).unwrap();
        assert_eq!(heard.channels, 8);
        // The further frame has the sides and the rear. Only the bass is silent.
        for channel in 0..8 {
            let one = heard.samples.iter().skip(channel).step_by(8);
            let loud = one.fold(0_f32, |most, value| most.max(value.abs()));
            assert!((loud > 0.05) == (channel != 5), "{record} {channel} {loud}");
        }
    }
    // Objects stay if the record is right.
    let atmos = made("1400200f02020110");
    assert!(atmos[0].layers().iter().any(|layer| layer.0 == *b"ec+3"));
}

#[test]
fn plain_sound_goes_to_the_speakers_that_the_file_names() {
    let tag = |channels: usize, name: &[u8; 4], body: &str| {
        let change = |track: &mut Track| {
            (track.codec, track.sample_rate) = ("pcm_s16le", 48_000);
            track.channels = channels as u32;
            track.records = vec![(*name, hex(body))];
        };
        let made = wrap(&made_up(
            change,
            480,
            &[&"00".repeat(2 * channels * 480)[..]],
        ));
        assert_eq!(sound(&made).unwrap().frames(), 480);
        made[0].layers()[0].3
    };
    // Left, center, right, the sides and bass, as films have them.
    let film = "00000000007c00060000000000000000";
    assert_eq!(tag(6, b"chan", film), 124);
    // Without sense, it is the usual order.
    assert_eq!(tag(6, b"chan", "00000000006500020000000000000000"), 121);
    assert_eq!(tag(6, b"chnl", "0000"), 121);
    // The left one of two tracks, as cameras and editors write them, is for both ears.
    let left = format!("{}0000000100000001{}", "00".repeat(12), "00".repeat(16));
    assert_eq!(tag(1, b"chan", &left), 100);
}

#[test]
fn layers_of_aac_play_even_if_only_the_packets_have_them() {
    let high = "21100340681b77870084000000000d18000c00368000000000000000000000000070";
    let parametric = "00d02006cde2000200000000070950400de0e0000000000000000000000000000000000000000\
        01c";
    for (config, channels, packet, best) in [
        ("131056e598", 2, high, (*b"aach", 48_000, 2, 101)),
        ("1310", 2, high, (*b"aach", 48_000, 2, 101)),
        ("130856e59d4880", 1, parametric, (*b"aacp", 48_000, 2, 101)),
        ("1308", 1, parametric, (*b"aacp", 48_000, 2, 101)),
    ] {
        let made = wrap(&made_up(
            |track| {
                (track.codec, track.config) = ("aac", hex(config));
                (track.sample_rate, track.channels) = (48_000, channels);
            },
            2048,
            &[packet; 4],
        ));
        assert_eq!(made[0].layers()[0], best, "{config}");
        assert!(close(made[made.len() - 1].span().1, 4. * 2048. / 48_000.));
        assert_eq!(sound(&made).unwrap().rate, 48_000.);
    }
    // The plain kind stays as it is.
    let made = wrap(&first(CLIP.to_vec(), Kind::Audio));
    assert_eq!(made[0].layers().len(), 1);
}

#[test]
fn objects_of_dolby_atmos_survive() {
    // Data rate, one program, 5.1, no other channels, and then sixteen objects.
    let record = hex("1400200f000110");
    let made = wrap(&made_up(
        |track| {
            track.codec = "eac3";
            track.records = vec![(*b"dec3", record)];
        },
        1536,
        &[EAC3],
    ));
    let layers = made[0].layers();
    assert_eq!(layers.last().unwrap().0, *b"ec-3");
    assert!(layers.iter().any(|layer| layer.0 == *b"ec+3"), "{layers:?}");
}

#[test]
fn nothing_is_made_of_codecs_without_a_name() {
    let packets = first(DEEP.to_vec(), Kind::Video);
    assert!(Buffers::default().wrap(&packets[..1]).is_none());
    for codec in ["vorbis", "dts", "truehd", "", "h264"] {
        let packets = made_up(|track| track.codec = codec, 1024, &["00112233"]);
        assert!(Buffers::default().wrap(&packets).is_none(), "{codec}");
    }
}

/// Wrap one packet and forget the result. It must not panic.
fn attempt(packet: &Packet) -> bool {
    let mut buffers = Buffers::default();
    buffers.joins(std::slice::from_ref(packet), packet);
    buffers.wrap(std::slice::from_ref(packet)).is_some()
}

#[test]
fn damaged_configurations_and_packets_do_no_harm() {
    let records = [
        ("mdcv", DISPLAY),
        ("clli", LIGHT),
        ("clap", "0000050000000001"),
        ("dvcC", "01000a35"),
    ]
    .map(|(name, body)| (*name.as_bytes().first_chunk().unwrap(), hex(body)));
    let one =
        |change: fn(&mut Track), samples, media| made_up(change, samples, &[media]).swap_remove(0);
    let mut good = vec![
        first(CLIP.to_vec(), Kind::Video).swap_remove(0),
        first(CLIP.to_vec(), Kind::Audio).swap_remove(0),
        hevc(|_| {}).swap_remove(0),
        one(|track| track.codec = "vp9", 0, VP9_PICTURES[0]),
        one(|track| track.codec = "ac3", 1536, AC3),
        one(|track| track.codec = "eac3", 1536, EAC3),
        one(|track| track.codec = "mp3", 1152, MP3),
        one(
            |track| (track.codec, track.config) = ("flac", hex(FLAC)),
            1024,
            "fff8aa1800ba00000000000060aa",
        ),
        one(
            |track| (track.codec, track.config) = ("prores", b"apcn".to_vec()),
            0,
            "00112233",
        ),
        one(
            |track| (track.codec, track.config) = ("mpeg4", hex("000001b001")),
            0,
            "000001b6",
        ),
    ];
    // The parameters are enough for the test, not a megabyte of picture.
    good[0].data.size = good[0].data.size.min(200);
    let mut seed = 1_u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    for packet in good {
        let track = &packet.format.track;
        let media = packet.data.bytes().unwrap().to_vec();
        // Cut off everywhere.
        for size in 0..track.config.len() {
            let cut = |track: &mut Track| track.config.truncate(size);
            attempt(&as_track(std::slice::from_ref(&packet), cut)[0]);
        }
        for size in 0..media.len().min(40) {
            let mut packet = packet.clone();
            packet.data = Piece::all(media[..size].to_vec());
            attempt(&packet);
        }
        // And with wrong bytes.
        for _ in 0..60 {
            let mut changed = as_track(std::slice::from_ref(&packet), |track| {
                for (name, body) in &records {
                    let body = body[..random() % (body.len() + 1)].to_vec();
                    track.records.push((*name, body));
                }
                if !track.config.is_empty() {
                    let at = random() % track.config.len();
                    track.config[at] = random() as u8;
                }
            })
            .swap_remove(0);
            let mut media = media.clone();
            let at = random() % media.len().min(40);
            media[at] = random() as u8;
            changed.data = Piece::all(media);
            attempt(&changed);
        }
    }
}

#[test]
fn impossible_numbers_are_refused() {
    let picture = first(CLIP.to_vec(), Kind::Video).swap_remove(0);
    let sound = first(CLIP.to_vec(), Kind::Audio).swap_remove(0);
    for packet in [&picture, &sound] {
        assert!(attempt(packet));
        for (offset, size) in [
            (0, 0),
            (usize::MAX, 1),
            (1, usize::MAX),
            (CLIP.len(), 1),
            (CLIP.len() - 1, 2),
        ] {
            let mut packet = packet.clone();
            (packet.data.offset, packet.data.size) = (offset, size);
            assert!(!attempt(&packet));
        }
        for time in [i64::MIN, -1, i64::MAX] {
            let mut packet = packet.clone();
            let time = Timescale::new(1).unwrap().time(time);
            (packet.present, packet.decode, packet.duration) = (time, time, time);
            attempt(&packet);
        }
    }
    let changed = |packet: &Packet, change: fn(&mut Track)| {
        attempt(&as_track(std::slice::from_ref(packet), change)[0])
    };
    assert!(!changed(&picture, |track| track.width = u32::MAX));
    assert!(changed(&picture, |track| track.aspect = (0, 5)));
    // The parameters know the size as well.
    assert!(changed(&picture, |track| track.width = 0));
    for (rate, channels) in [(0, 2), (48_000, 0), (48_000, u32::MAX), (u32::MAX, 2)] {
        let packets = made_up(
            |track| (track.codec, track.config) = ("pcm_s16le", Vec::new()),
            1024,
            &["00000000"],
        );
        let packets = as_track(&packets, |track| {
            (track.sample_rate, track.channels) = (rate, channels);
        });
        assert!(!attempt(&packets[0]), "{rate} {channels}");
    }
    // Plain sound has whole samples for all channels.
    let odd = made_up(
        |track| (track.codec, track.channels) = ("pcm_s16le", 2),
        1024,
        &["0000000000"],
    );
    assert!(!attempt(&odd[0]));
}

#[test]
fn vorbis_follows_the_device_decoder() {
    assert_eq!(decodes("vorbis"), sounds().contains(&code(b"vorb")));
}
