use super::super::dash;
use super::*;
use crate::file::Kind;
use crate::fragment::{Header, is_whole};
use crate::time::{Time, seconds};

const VIDEO: &str = "000000016764001FACD940500000000168EBE3CB22C0";

fn sample(root: &str, extra: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><SmoothStreamingMedia MajorVersion="2" {root}>
        <StreamIndex Type="video" Chunks="3" QualityLevels="2" Url="QualityLevels({{bitrate}},{{CustomAttributes}})/Fragments(video={{start time}})">
          <QualityLevel Index="0" Bitrate="900000" FourCC="H264" MaxWidth="1280" MaxHeight="720" CodecPrivateData="{VIDEO}"/>
          <QualityLevel Index="1" Bitrate="300000" FourCC="H264" MaxWidth="640" MaxHeight="360" CodecPrivateData="{VIDEO}">
            <CustomAttributes><Attribute Name="angle" Value="2"/></CustomAttributes></QualityLevel>
          <QualityLevel Index="2" Bitrate="100000" FourCC="WVC1" MaxWidth="320" MaxHeight="180" CodecPrivateData="250000010F"/>
          <c t="0" d="20000000" r="2"/><c/><c t="60000000" d="5000000"/>
        </StreamIndex>
        <StreamIndex Type="audio" Language="ar" TimeScale="48000" Url="QualityLevels({{bitrate}})/Fragments(audio={{start time}})">
          <QualityLevel Bitrate="128000" FourCC="AACL" SamplingRate="48000" Channels="2" CodecPrivateData="1190"/>
          <c d="96000" r="3"/><c d="24000"/>
        </StreamIndex>{extra}</SmoothStreamingMedia>"#
    )
}

fn parse(text: &str) -> dash::Presentation {
    let mpd = manifest(text.as_bytes().to_vec()).unwrap();
    dash::parse_at(&mpd, false, |_| None).unwrap()
}

#[test]
fn a_recorded_manifest_becomes_equal_renditions_and_fragments() {
    let presentation = parse(&sample(r#"Duration="65000000""#, ""));
    assert_eq!(presentation.duration, Some(seconds(6.5)));
    let period = &presentation.periods[0];
    // The Windows Media level has no decoder and is left out.
    assert_eq!(period.video.len(), 2);
    let video = &period.video[0];
    assert_eq!(video.bandwidth, 300_000);
    assert_eq!(video.mime, r#"video/mp4; codecs="avc1.64001F""#);
    assert_eq!(video.segments.len(), 4);
    let third = video.segments.get(2).unwrap();
    assert_eq!((third.start, third.duration), (seconds(4.), seconds(2.)));
    assert_eq!(
        third.media.path,
        "QualityLevels(300000,angle=2)/Fragments(video=40000000)#smooth=40000000"
    );
    assert!(is_fragment(&third.media.path));
    let init = embedded(&third.init.unwrap().path).unwrap();
    assert!(init.windows(4).any(|w| w == b"avcC"));
    let audio = &period.audio[0];
    assert_eq!(audio.mime, r#"audio/mp4; codecs="mp4a.40.2""#);
    assert_eq!(audio.language, "ar");
    assert_eq!(audio.segments.end(), seconds(6.5));
    assert_eq!(audio.segments.get(3).unwrap().start, seconds(6.));
}

#[test]
fn a_live_manifest_keeps_its_window_and_large_times() {
    let mut text = sample(
        r#"Duration="0" IsLive="TRUE" DVRWindowLength="40000000""#,
        "",
    );
    let start = 16_000_000_000_000_000_u64;
    text = text
        .replace(r#"t="0""#, &format!(r#"t="{start}""#))
        .replace(r#"t="60000000""#, &format!(r#"t="{}""#, start + 60_000_000));
    text = text.replace(
        r#"<c d="96000" r="3"/>"#,
        r#"<c t="76800000000000" d="96000" r="3"/>"#,
    );
    let presentation = parse(&text);
    assert_eq!(presentation.duration, None);
    let window = presentation.window.unwrap();
    assert_eq!(window.end, seconds(1_600_000_006.5));
    let depth = window.end - window.start;
    assert!((seconds(4.)..=seconds(6.5)).contains(&depth));
}

#[test]
fn encodings_protection_and_other_text_are_told_apart() {
    let text = sample(r#"Duration="65000000""#, "");
    let mut wide = vec![0xff, 0xfe];
    wide.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(manifest(wide), manifest(text.into_bytes()));
    assert_eq!(manifest(b"#EXTM3U".to_vec()), Ok("#EXTM3U".into()));
    assert!(manifest(vec![0x80, 0x81]).is_err());
    let locked = sample(
        r#"Duration="65000000""#,
        "<Protection><ProtectionHeader/></Protection>",
    );
    assert_eq!(
        manifest(locked.into_bytes()),
        Err("Protected Smooth Streaming is not supported.")
    );
    for broken in [
        "<SmoothStreamingMedia",
        r#"<SmoothStreamingMedia Duration="x"/>"#,
    ] {
        assert!(manifest(broken.as_bytes().to_vec()).is_err());
    }
}

#[test]
fn text_and_hevc_levels_carry_their_own_descriptions() {
    let hevc = "0000000140010C01FFFF016000000300900000030000030078959809\
                00000001420101016000000300900000030000030078A00280802D165959A4932BC05A70800000000144\
                01C172B46240";
    let extra = format!(
        r#"<StreamIndex Type="video" Url="h({{start time}})"><QualityLevel Bitrate="5" FourCC="HVC1" MaxWidth="1280" MaxHeight="720" CodecPrivateData="{hevc}"/><c t="0" d="65000000"/></StreamIndex>
        <StreamIndex Type="text" Language="en" Url="t({{bitrate}},{{start time}})"><QualityLevel Bitrate="1000" FourCC="TTML"/><c t="0" d="65000000"/></StreamIndex>"#
    );
    let presentation = parse(&sample(r#"Duration="65000000""#, &extra));
    let period = &presentation.periods[0];
    assert_eq!(
        period.video[0].mime,
        r#"video/mp4; codecs="hvc1.1.6.L120.90""#
    );
    assert_eq!(period.text.len(), 1);
    assert_eq!(period.text[0].mime, "stpp");
    let init = period.text[0].segments.get(0).unwrap().init.unwrap();
    assert!(
        embedded(&init.path)
            .unwrap()
            .windows(4)
            .any(|w| w == b"stpp")
    );
}

#[test]
fn embedded_bytes_survive_every_padding() {
    for length in 0..8_u8 {
        let bytes: Vec<u8> = (0..length).map(|n| n.wrapping_mul(97) ^ 0xa5).collect();
        assert_eq!(
            embedded(&(DATA.to_owned() + &base64::encode(&bytes))),
            Some(bytes)
        );
    }
    assert_eq!(embedded("data:video/mp4;base64,*"), None);
    assert_eq!(embedded("video.mp4"), None);
}

fn atom(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    out
}

#[test]
fn a_fragment_gains_its_time_and_points_at_its_own_data() {
    // An absolute base offset, which Media Source refuses, and no offset in
    // the run itself.
    let tfhd = atom(
        b"tfhd",
        &[0, 0, 0, 9, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 3, 232],
    );
    let trun = atom(b"trun", &[0, 0, 2, 0, 0, 0, 0, 1, 0, 0, 0, 5]);
    let traf = atom(b"traf", &[tfhd, trun].concat());
    let mfhd = atom(b"mfhd", &[0, 0, 0, 0, 0, 0, 0, 1]);
    let moof = atom(b"moof", &[mfhd, traf].concat());
    let data = [moof, atom(b"mdat", b"hello")].concat();
    let time = (5_u64 << 32) + 6;
    let out = fragment(&format!("Fragments(video={time})#smooth={time}"), &data).unwrap();
    let top = boxes(&out).unwrap();
    assert_eq!(top[1].1, b"hello");
    let inner = boxes(top[0].1).unwrap();
    let traf = boxes(inner[1].1).unwrap();
    let words = |body: &[u8]| -> Vec<u32> {
        body.as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_be_bytes(*w))
            .collect()
    };
    assert_eq!(words(traf[0].1), [0x02_0008, 1, 1_000]);
    assert_eq!(traf[1].0, *b"tfdt");
    assert_eq!(words(traf[1].1), [1 << 24, 5, 6]);
    let run = words(traf[2].1);
    assert_eq!((run[0], run[1], run[3]), (0x201, 1, 5));
    assert_eq!(&out[run[2] as usize..][..5], b"hello");
    // Applying it again changes nothing.
    assert_eq!(rebuild(&out, time), Some(out.clone()));
    for bad in [&data[..data.len() - 1], &data[..40], b"\0\0\0\x04moof"] {
        assert!(fragment("x#smooth=1", bad).is_err());
    }
    assert!(fragment("x#smooth=z", &data).is_err());
}

#[test]
fn a_host_finds_the_samples_of_a_rebuilt_fragment() {
    let presentation = parse(&sample(r#"Duration="65000000""#, ""));
    let period = &presentation.periods[0];
    // A server counts tracks by its own numbers, and knows neither a time nor an offset.
    let share = |flags: u32, list: &[u32]| {
        let words = |words: &[u32]| -> Vec<u8> {
            words.iter().flat_map(|word| word.to_be_bytes()).collect()
        };
        let tfhd = atom(b"tfhd", &words(&[0, 7]));
        let trun = atom(b"trun", &words(&[&[flags, 2], list].concat()));
        let traf = atom(b"traf", &[tfhd, trun].concat());
        [atom(b"moof", &traf), atom(b"mdat", b"helloyou")].concat()
    };
    let read = |rendition: &dash::Rendition, media: &[u8]| {
        let segment = rendition.segments.get(1).unwrap();
        let setup = embedded(&segment.init.unwrap().path).unwrap();
        let header = Header::read(&setup).unwrap();
        let media = fragment(&segment.media.path, media).unwrap();
        assert!(is_whole(&media));
        let samples = header.samples(&media).unwrap();
        let bodies = samples.iter().map(|s| &media[s.offset..][..s.size]);
        assert!(bodies.eq([&b"hello"[..], b"you"]));
        let start = header.clock().start(&media).unwrap();
        let [track] = header.tracks() else { panic!() };
        (track.clone(), samples, start)
    };
    let pictures = share(0x700, &[400_000, 5, 0x200_0000, 400_000, 3, 0x101_0000]);
    let (track, samples, start) = read(&period.video[0], &pictures);
    assert_eq!((track.kind, track.codec), (Kind::Video, "h264"));
    assert_eq!((track.width, track.height), (640, 360));
    assert!(!track.config.is_empty());
    assert_eq!((start, samples[0].present), (seconds(2.), seconds(2.)));
    assert_eq!(samples[1].present, Time::from_millis(2040));
    assert_eq!((samples[0].key, samples[1].key), (true, false));
    let (track, samples, start) = read(&period.audio[0], &share(0x300, &[1024, 5, 1024, 3]));
    assert_eq!((track.kind, track.codec), (Kind::Audio, "aac"));
    assert_eq!((track.sample_rate, track.channels), (48_000, 2));
    assert_eq!(track.config, [0x11, 0x90]);
    assert_eq!(
        (start, samples[1].duration),
        (seconds(2.), samples[0].duration)
    );
}

#[test]
fn a_live_manifest_without_a_depth_keeps_everything_that_it_lists() {
    let text = sample(r#"Duration="0" IsLive="TRUE" DVRWindowLength="0""#, "");
    let long = text
        .replace(
            r#"r="2"/><c/><c t="60000000" d="5000000"/>"#,
            r#"r="3000"/>"#,
        )
        .replace(r#"r="3"/><c d="24000"/>"#, r#"r="3000"/>"#);
    let window = parse(&long).window.unwrap();
    assert_eq!(window.end - window.start, seconds(6_000.));
}
