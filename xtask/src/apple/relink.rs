//! Use a private copy of libavutil to exercise a modified-object relink.
//! The host gets the unmodified library and the probe compares both at runtime.
use super::{Result, codecs, command, execute, symbols};
use std::{env, fs, path::Path};

pub(super) fn check() -> Result {
    check_target("aarch64-apple-ios-sim")
}

pub(super) fn check_macos() -> Result {
    check_target(super::desktop_target()?)
}

pub(super) fn check_television() -> Result {
    check_target("aarch64-apple-tvos-sim")
}

fn check_target(triple: &str) -> Result {
    let (sdk, platform) = codecs::toolchain(triple)?;
    let compiler = || {
        let mut cc = command("xcrun");
        cc.args(["--sdk", sdk, "clang", "-target", &platform]);
        cc
    };
    let root = fs::canonicalize(Path::new("target/xvp-apple").join(triple))?;
    let out = root.join("relink");
    fs::create_dir_all(&out)?;
    let source = Path::new(".tools").join(codecs::FFMPEG);
    let version = fs::read_to_string(source.join("libavutil/version.c"))?;
    let patched = version.replace("return FFMPEG_VERSION;", "return \"xvp-relink-test\";");
    if patched == version {
        return Err("Review the FFmpeg version probe after upgrading".into());
    }
    fs::write(out.join("version.c"), patched)?;
    execute(
        compiler()
            .arg("-I")
            .arg(root.join("ffmpeg"))
            .arg("-I")
            .arg(&source)
            .arg("-I")
            .arg(source.join("libavutil"))
            .arg("-c")
            .arg(out.join("version.c"))
            .arg("-o")
            .arg(out.join("version.o")),
    )?;

    let mut libraries = codecs::ffmpeg_archives(&root.join("ffmpeg"));
    let host = libraries
        .iter_mut()
        .find(|p| p.ends_with("libavutil.a"))
        .ok_or("Missing libavutil")?;
    let original = std::mem::replace(host, out.join("libavutil.a"));
    fs::copy(&original, &*host)?;
    execute(
        command("xcrun")
            .args(["ar", "rs"])
            .arg(&*host)
            .arg(out.join("version.o")),
    )?;
    for name in codecs::TEXT {
        libraries.push(root.join(format!("lib{name}.a")));
    }
    libraries.push(root.join("lib/libdav1d.a"));
    let target = env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
    let rust = Path::new(&target)
        .join(triple)
        .join("release/libxvp_apple.a");
    let bridge = symbols::isolate(&out, &rust, &root.join("decoder.o"), &libraries)?;
    let probe = out.join("probe");
    let mut cc = compiler();
    cc.arg("-I")
        .arg(&source)
        .arg("-I")
        .arg(root.join("ffmpeg"))
        .args(["-I", "crates/xvp-apple/include", "xtask/src/apple/relink.c"])
        .arg(bridge)
        .arg(root.join("ffmpeg/libavcodec/libavcodec.a"))
        .arg(root.join("ffmpeg/libswresample/libswresample.a"))
        .arg(root.join("lib/libdav1d.a"))
        .arg(original);
    for framework in [
        "AVFoundation",
        "VideoToolbox",
        "CoreFoundation",
        "CoreMedia",
        "CoreVideo",
        "CoreText",
        "CoreGraphics",
        "Foundation",
        "Security",
        "AudioToolbox",
    ] {
        cc.args(["-framework", framework]);
    }
    execute(cc.args(["-liconv", "-lc++", "-o"]).arg(&probe))?;
    let clip = fs::canonicalize("testdata/Clip.mp4")?;
    let path = clip
        .to_str()
        .ok_or("Invalid fixture path")?
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F");
    if sdk == "macosx" {
        return execute(
            command(probe.to_str().ok_or("Invalid probe path")?).arg(format!("file://{path}")),
        );
    }
    let destination;
    let selector;
    let simulator = if sdk == "appletvsimulator" {
        // A phone can be booted alongside the TV. Never let simctl choose
        // another platform when both are running.
        destination = super::Simulator::Television.destination()?;
        destination
            .split_once(",id=")
            .map(|(_, id)| id)
            .ok_or("Select a booted TV with XVP_TV_SIMULATOR=id=<UUID>")?
    } else {
        selector = env::var("XVP_SIMULATOR").unwrap_or_default();
        selector.strip_prefix("id=").unwrap_or("booted")
    };
    execute(
        command("xcrun")
            .args(["simctl", "spawn", simulator])
            .arg(probe)
            .arg(format!("file://{path}")),
    )
}
