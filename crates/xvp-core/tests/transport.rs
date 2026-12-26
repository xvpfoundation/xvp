//! Compare what the converter makes of real segments with what FFmpeg reads in them.
//!
//! FFmpeg makes these segments too. So this needs one with x264, x265 and LAME, and runs
//! only when asked: `cargo test -p xvp-core --test transport -- --ignored`
#![cfg(not(target_family = "wasm"))]

use roxmltree as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use xvp_core::fragment::Header;
use xvp_core::transmux::{Accepts, Fragment, Past, packed_audio, transport_stream_with};

/// Seconds until the clock of a transport stream starts over.
const WRAP: f64 = (1_u64 << 33) as f64 / 90_000.;

/// What it prints. It must succeed.
fn run(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).output().unwrap();
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{program} {args:?}: {errors}");
    String::from_utf8(out.stdout).unwrap()
}

/// Make a clip of some seconds with a moving picture and a tone. The arguments follow the
/// inputs, and each word stands alone.
fn make(name: &str, seconds: &str, args: &str) -> PathBuf {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut all = "-y -v error -nostdin -f lavfi -i testsrc2=size=320x180:rate=25 \
                   -f lavfi -i sine=frequency=440:sample_rate=48000 -t"
        .split_whitespace()
        .collect::<Vec<_>>();
    all.push(seconds);
    all.extend(args.split_whitespace());
    all.push(file.to_str().unwrap());
    run("ffmpeg", &all);
    file
}

/// Time to show, time to decode, and whether playback can start here.
type Packet = (f64, f64, bool);

fn packets(file: &Path, kind: &str) -> Vec<Packet> {
    let entries = "packet=pts_time,dts_time,flags";
    let file = file.to_str().unwrap();
    let list = [
        "-v",
        "quiet",
        "-select_streams",
        kind,
        "-show_entries",
        entries,
        "-of",
        "csv=p=0",
        file,
    ];
    let packet = |line: &str| {
        let mut parts = line.split(',');
        let mut time = || parts.next().unwrap().parse().unwrap();
        (time(), time(), parts.next().unwrap().starts_with('K'))
    };
    let list = run("ffprobe", &list);
    list.lines()
        .filter(|line| !line.is_empty())
        .map(packet)
        .collect()
}

/// What FFmpeg says about the tracks, without what only the container knows.
fn about(file: &Path, kind: &str) -> String {
    let entries = "stream=codec_name,profile,width,height,has_b_frames,sample_aspect_ratio,\
                   pix_fmt,color_range,color_space,color_transfer,color_primaries,sample_rate,\
                   channels,channel_layout";
    let file = file.to_str().unwrap();
    let args = [
        "-v",
        "quiet",
        "-select_streams",
        kind,
        "-show_entries",
        entries,
        file,
    ];
    let all = run("ffprobe", &args).replace("aac_latm", "aac");
    // A transport stream lists its tracks once more for each program.
    let last = all.rfind("[STREAM]").unwrap();
    let lines = all[last..].lines().filter(|line| line.contains('='));
    lines.collect::<Vec<_>>().join("\n")
}

/// A checksum of every picture or piece of sound after decoding.
fn decoded(file: &Path, kind: &str) -> Vec<String> {
    let map = format!("0:{kind}");
    let file = file.to_str().unwrap();
    let args = [
        "-v",
        "quiet",
        "-i",
        file,
        "-map",
        &map,
        "-fps_mode",
        "passthrough",
        "-f",
        "framemd5",
        "-",
    ];
    let args: Vec<_> = args
        .into_iter()
        .filter(|arg| kind == "v" || !matches!(*arg, "-fps_mode" | "passthrough"))
        .collect();
    let list = run("ffmpeg", &args);
    let lines = list.lines().filter(|line| !line.starts_with('#'));
    lines
        .map(|line| line.rsplit(',').next().unwrap().trim().to_owned())
        .collect()
}

/// Convert a clip and hold the result against the original.
fn compare(file: &Path) -> Fragment {
    let name = file.file_name().unwrap().to_str().unwrap();
    let data = std::fs::read(file).unwrap();
    let (accepts, past) = (Accepts::ALL, Past::default());
    let made = if name.ends_with(".ts") {
        transport_stream_with(&data, accepts, &past).ok()
    } else {
        packed_audio(&data, accepts, &past)
    };
    let (made, _) = made.unwrap_or_else(|| panic!("{name} is declined"));
    assert_eq!(made.changes, [], "{name}");
    let result = file.with_file_name(format!("{name}.mp4"));
    std::fs::write(&result, &made.bytes).unwrap();

    let header = Header::read(&made.bytes).unwrap();
    let samples = header.samples(&made.bytes).unwrap();
    let mut index = 0;
    let mut origin = f64::MAX;
    for kind in ["v", "a"] {
        let (before, after) = (packets(file, kind), packets(&result, kind));
        assert_eq!(before.len(), after.len(), "{name} {kind}");
        if before.is_empty() {
            continue;
        }
        // Sound counts in samples instead of ticks. FFmpeg rounds after every frame.
        let near = if kind == "v" { 2e-6 } else { 60e-6 };
        // One of both can count on where the clock starts over.
        let shift = ((before[0].0 - after[0].0) / WRAP).round() * WRAP;
        for (at, (a, b)) in before.iter().zip(&after).enumerate() {
            let same = (a.0 - b.0 - shift).abs() < near && (a.1 - b.1 - shift).abs() < near;
            assert!(same && a.2 == b.2, "{name} {kind} {at}: {a:?} {b:?}");
            origin = origin.min(b.0);
        }
        assert_eq!(about(file, kind), about(&result, kind), "{name}");
        assert_eq!(decoded(file, kind), decoded(&result, kind), "{name} {kind}");
        // The reader of this library agrees.
        let own: Vec<_> = samples.iter().filter(|s| s.track == index).collect();
        assert_eq!(own.len(), after.len(), "{name} {kind}");
        for (own, packet) in own.iter().zip(&after) {
            let same = (own.present.as_seconds() - packet.0).abs() < 2e-6
                && (own.decode.as_seconds() - packet.1).abs() < 2e-6;
            assert!(same && own.key == packet.2, "{name}: {own:?} {packet:?}");
        }
        index += 1;
    }
    assert_eq!(header.tracks().len(), index, "{name}");
    assert!((made.origin - origin).abs() < 12e-6, "{name}");
    made
}

/// Compare several clips at once.
fn all(clips: &[(&str, &str)]) {
    std::thread::scope(|scope| {
        for (name, args) in clips {
            scope.spawn(|| compare(&make(name, "4", args)));
        }
    });
}

#[test]
#[ignore = "needs FFmpeg"]
fn pictures_in_h264_stay_the_same() {
    all(&[
        ("groups.ts", "-c:v libx264 -g 25 -c:a aac"),
        ("plain.ts", "-c:v libx264 -bf 0 -an"),
        ("slices.ts", "-c:v libx264 -x264-params slices=4 -an"),
        ("deep.ts", "-c:v libx264 -pix_fmt yuv420p10le -an"),
        ("fine.ts", "-c:v libx264 -pix_fmt yuv422p -an"),
        ("wide.ts", "-c:v libx264 -vf setsar=4/3 -an"),
        (
            "lines.ts",
            "-c:v libx264 -x264-params tff=1 -vf crop=320:160 -an",
        ),
        (
            "refresh.ts",
            "-c:v libx264 -x264-params intra-refresh=1:keyint=25:bframes=0 -an",
        ),
        (
            "colors.ts",
            "-c:v libx264 -color_primaries bt709 -color_trc bt709 -colorspace bt709 \
             -color_range pc -an",
        ),
        (
            "timing.ts",
            "-c:v libx264 -x264-params nal-hrd=cbr -b:v 300k -minrate 300k -maxrate 300k \
             -bufsize 300k -an",
        ),
        (
            "open.ts",
            "-c:v libx264 -x264-params open-gop=1:keyint=25:min-keyint=1:scenecut=0 -c:a aac",
        ),
        (
            "wrap.ts",
            "-c:v libx264 -c:a aac -output_ts_offset 95441.7 -muxdelay 0",
        ),
        (
            "uneven.ts",
            "-c:v libx264 -vf select=not(eq(mod(n\\,5)\\,3)) -fps_mode vfr -c:a aac",
        ),
    ]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn pictures_in_h265_stay_the_same() {
    all(&[
        (
            "h265.ts",
            "-c:v libx265 -x265-params log-level=error:keyint=50 -c:a aac",
        ),
        (
            "h265-open.ts",
            "-c:v libx265 -x265-params log-level=error:open-gop=1:keyint=25:bframes=4 -c:a ac3",
        ),
        (
            "h265-slices.ts",
            "-c:v libx265 -x265-params log-level=error:slices=4:keyint=25 -c:a eac3",
        ),
        (
            "h265-timing.ts",
            "-c:v libx265 -x265-params \
             log-level=error:aud=1:hrd=1:vbv-maxrate=500:vbv-bufsize=500:keyint=25 -an",
        ),
        (
            "h265-fine.ts",
            "-c:v libx265 -pix_fmt yuv444p12le -x265-params log-level=error -an",
        ),
        (
            "h265-hdr.ts",
            "-c:v libx265 -pix_fmt yuv420p10le -vf setsar=4/3 -an -x265-params \
             log-level=error:keyint=25:hdr10=1:repeat-headers=1:colorprim=bt2020:\
             transfer=smpte2084:colormatrix=bt2020nc:max-cll=1000,400:\
             master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,50)",
        ),
    ]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn sound_stays_the_same() {
    all(&[
        ("aac-mono.ts", "-vn -c:a aac -ar 44100"),
        ("aac-surround.ts", "-vn -c:a aac -ac 6"),
        ("aac-low.ts", "-vn -c:a aac -ar 24000 -ac 2"),
        ("latm.ts", "-vn -c:a aac -ac 2 -mpegts_flags latm"),
        ("ac3.ts", "-vn -c:a ac3 -ac 6"),
        ("ac3-uneven.ts", "-vn -c:a ac3 -ar 44100"),
        ("eac3.ts", "-vn -c:a eac3 -ac 6"),
        ("eac3-europe.ts", "-vn -c:a eac3 -mpegts_flags system_b"),
        ("ac3-europe.ts", "-vn -c:a ac3 -mpegts_flags system_b"),
        ("mp3.ts", "-vn -c:a libmp3lame -ac 2 -write_xing 0"),
        ("mp3-low.ts", "-vn -c:a libmp3lame -ar 22050 -write_xing 0"),
        ("both.ts", "-c:v libx264 -c:a libmp3lame"),
    ]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn segments_stay_the_same() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let hls = "-f hls -hls_time 2 -hls_playlist_type vod -hls_flags temp_file";
    let clips = [
        (
            "h264-list",
            "-c:v libx264 -x264-params keyint=50:repeat-headers=1 -c:a aac",
        ),
        (
            "h265-list",
            "-c:v libx265 -c:a eac3 -x265-params \
             log-level=error:open-gop=1:keyint=50:bframes=4:repeat-headers=1",
        ),
    ];
    for (name, args) in clips {
        make(&format!("{name}.m3u8"), "6", &format!("{args} {hls}"));
        let tracks = |part| {
            let made = compare(&folder.join(format!("{name}{part}.ts")));
            Header::read(&made.bytes).unwrap().tracks().to_vec()
        };
        // Whoever feeds decoders would start new ones for another description.
        let first = tracks(0);
        assert!(tracks(1) == first && tracks(2) == first, "{name}");
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn plain_sound_stays_the_same() {
    all(&[
        ("plain.aac", "-vn -c:a aac"),
        ("plain.ac3", "-vn -c:a ac3"),
        ("plain.eac3", "-vn -c:a eac3 -ac 6"),
        ("plain.mp3", "-vn -c:a libmp3lame -write_xing 0"),
        ("low.mp3", "-vn -c:a libmp3lame -ar 22050 -write_xing 0"),
    ]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_change_of_size_makes_another_part() {
    let small = make("small.ts", "2", "-c:v libx264 -c:a aac -muxdelay 0");
    // The sound of the first one goes on for a little longer than its pictures.
    let large = make(
        "large.ts",
        "2",
        "-c:v libx264 -c:a aac -vf scale=640:360 -muxdelay 0 -output_ts_offset 2.2",
    );
    let count = |kind| packets(&small, kind).len() + packets(&large, kind).len();
    let both = [&small, &large].map(|file| std::fs::read(file).unwrap());
    let made = transport_stream_with(&both.concat(), Accepts::ALL, &Past::default());
    let (made, _) = made.unwrap();
    let [change] = made.changes[..] else {
        panic!("{:?}", made.changes)
    };
    let (first, second) = made.bytes.split_at(change);
    let mut samples = 0;
    for (part, width) in [(first, 320), (second, 640)] {
        let header = Header::read(part).unwrap();
        assert_eq!(header.tracks()[0].width, width);
        samples += header.samples(part).unwrap().len();
        let file = small.with_file_name(format!("{width}.mp4"));
        std::fs::write(&file, part).unwrap();
        // Everything can be decoded, and nothing is missing.
        assert_eq!(decoded(&file, "v").len(), 50);
    }
    assert_eq!(samples, count("v") + count("a"));
}
