//! Cross-compile the web worker's codec selection with native SIMD and dav1d.
use super::{Result, command, execute};
use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::codecs::{self, DAV1D};
pub(super) use crate::codecs::{FFMPEG, ffmpeg_archives, source};

pub(super) fn notices() -> Result<PathBuf> {
    let stage = PathBuf::from("target/xvp-apple/notices");
    let dir = stage.join("Licenses");
    // Keep the upstream paths so distinct notices with the same filename
    // (including HarfBuzz's Microsoft shaping data) cannot overwrite each other.
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    let mut inventory = String::from("source archive\tnotice path\n");
    for (name, file) in [
        (FFMPEG, "COPYING.LGPLv2.1"),
        (FFMPEG, "LICENSE.md"),
        (DAV1D, "COPYING"),
    ]
    .into_iter()
    .chain(super::text::notices())
    {
        let relative = Path::new(name).join(file);
        let target = dir.join(&relative);
        fs::create_dir_all(target.parent().ok_or("Invalid notice path")?)?;
        fs::copy(Path::new(".tools").join(&relative), target)?;
        inventory.push_str(&format!("{name}.tar.xz\t{name}/{file}\n"));
    }
    fs::write(dir.join("index.tsv"), inventory)?;
    Ok(stage)
}

/// Include the pinned upstream archives and the source needed to rebuild and
/// relink the static bridge without checking out the entire web project.
pub(super) fn bundle_sources(artifacts: &Path) -> Result {
    // zip -r otherwise follows links outside the tree, including private
    // files a developer may have linked in while testing.
    let inputs = [
        "LICENSE",
        ".cargo/config.toml",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "crates",
        "xtask",
        "codecs/configure.sh",
        "script/build-codecs.sh",
        "packages/xvp-apple/Package.swift",
        "packages/xvp-apple/README.md",
        "packages/xvp-apple/docs",
        "packages/xvp-apple/Sources",
        "packages/xvp-apple/Tests",
        "testdata",
        &format!(".tools/{FFMPEG}.tar.xz"),
        &format!(".tools/{DAV1D}.tar.xz"),
    ];
    let text = super::text::archives().collect::<Vec<_>>();
    for path in inputs.into_iter().chain(text.iter().map(String::as_str)) {
        check_tree(Path::new(path))?;
    }
    let temp = artifacts.join(".XVP-Apple-sources.tmp.zip");
    if temp.exists() {
        fs::remove_file(&temp)?;
    }
    execute(
        command("zip")
            .args(["-q", "-r", "-X", "-MM"])
            .arg(&temp)
            .args(inputs)
            .args(text)
            .args(["-x", "*/.DS_Store"]),
    )?;
    fs::rename(temp, artifacts.join(super::SOURCES))?;
    Ok(())
}

/// The Swift tests read the clips that every platform shares through one link.
pub(super) const FIXTURES: &str = "packages/xvp-apple/Tests/XVPTests/Fixtures";

fn check_tree(path: &Path) -> Result {
    let kind = path.symlink_metadata()?.file_type();
    // Its files are checked themselves, as testdata.
    if path == Path::new(FIXTURES)
        && kind.is_symlink()
        && fs::canonicalize(path)? == fs::canonicalize("testdata")?
    {
        return Ok(());
    }
    if kind.is_dir() {
        for entry in fs::read_dir(path)? {
            check_tree(&entry?.path())?;
        }
    } else if !kind.is_file() {
        return Err(format!(
            "Refusing to package link or special file {}",
            path.display()
        )
        .into());
    }
    Ok(())
}

pub(super) fn stage_sources() -> Result {
    codecs::sources()?;
    super::text::sources()
}

pub(super) const TVOS: [&str; 2] = ["aarch64-apple-tvos", "aarch64-apple-tvos-sim"];

pub(super) const IOS: [&str; 2] = ["aarch64-apple-ios-sim", "aarch64-apple-ios"];

pub(super) fn toolchain(target: &str) -> Result<(&'static str, String)> {
    use super::{IOS_MIN, MACOS_MIN, TVOS_MIN};
    let (sdk, triple) = match target {
        "aarch64-apple-ios" => ("iphoneos", format!("arm64-apple-ios{IOS_MIN}")),
        "aarch64-apple-ios-sim" => (
            "iphonesimulator",
            format!("arm64-apple-ios{IOS_MIN}-simulator"),
        ),
        "aarch64-apple-tvos" => ("appletvos", format!("arm64-apple-tvos{TVOS_MIN}")),
        "aarch64-apple-tvos-sim" => (
            "appletvsimulator",
            format!("arm64-apple-tvos{TVOS_MIN}-simulator"),
        ),
        "aarch64-apple-darwin" => ("macosx", format!("arm64-apple-macos{MACOS_MIN}")),
        _ => return Err("Unexpected Apple target".into()),
    };
    Ok((sdk, triple))
}

pub(super) fn prepare(targets: &[&str]) -> Result {
    let (ffmpeg, dav1d) = codecs::sources()?;
    for &target in targets {
        let selection = codecs::selection();
        let (sdk, platform) = toolchain(target)?;
        let dir = PathBuf::from("target/xvp-apple").join(target);
        fs::create_dir_all(&dir)?;
        let dir = fs::canonicalize(dir)?;
        let arch = target.split('-').next().unwrap();
        let root = command("xcrun")
            .args(["--sdk", sdk, "--show-sdk-path"])
            .output()?;
        let sysroot = String::from_utf8(root.stdout)?;
        let sysroot = sysroot.trim();
        super::text::prepare(&dir, &platform, sysroot)?;
        let flags = format!("-target {platform} -isysroot {sysroot}");
        let cross = dir.join("cross.ini");
        let settings = format!(
            "[binaries]
c = ['clang', '-target', '{platform}', '-isysroot', '{sysroot}']
ar = 'ar'
strip = 'strip'
[host_machine]
system = 'darwin'
cpu_family = '{arch}'
cpu = '{arch}'
endian = 'little'
"
        );
        let hardware = "--enable-hwaccel=h264_videotoolbox,hevc_videotoolbox";
        let recipe = format!(
            "{settings}{FFMPEG}{DAV1D}{selection:?}{:?}{hardware}v3",
            codecs::EXTRA
        );
        let stamp = dir.join("recipe");
        let build = dir.join("ffmpeg");
        if fs::read_to_string(&stamp).ok().as_ref() == Some(&recipe)
            && build.join("config_components.h").is_file()
            && ffmpeg_archives(&build).iter().all(|p| p.is_file())
            && dir.join("lib/libdav1d.a").is_file()
        {
            codecs::verify(&dir, &selection, &[hardware])?;
            continue;
        }
        fs::write(&cross, settings)?;
        execute(
            command("meson")
                .args(["setup", "--wipe", "--cross-file"])
                .arg(cross)
                .arg("--prefix")
                .arg(&dir)
                .args([
                    "--default-library=static",
                    "--buildtype=release",
                    "-Denable_tools=false",
                    "-Denable_tests=false",
                    "-Denable_docs=false",
                ])
                .arg(dir.join("dav1d"))
                .arg(&dav1d),
        )?;
        execute(
            command("ninja")
                .arg("-C")
                .arg(dir.join("dav1d"))
                .arg(codecs::jobs()?)
                .arg("install"),
        )?;
        if build.exists() {
            fs::remove_dir_all(&build)?;
        }
        fs::create_dir_all(&build)?;
        let mut configure = command(ffmpeg.join("configure").to_str().ok_or("invalid path")?);
        configure
            .current_dir(&build)
            .env("PKG_CONFIG_LIBDIR", dir.join("lib/pkgconfig"))
            .args([
                "--target-os=darwin",
                "--enable-cross-compile",
                "--cc=clang",
                "--disable-everything",
                "--disable-autodetect",
                "--disable-programs",
                "--disable-doc",
                "--disable-debug",
                "--disable-network",
                "--disable-avdevice",
                "--disable-avfilter",
                "--disable-gpl",
                "--disable-nonfree",
                "--disable-version3",
                "--disable-shared",
                "--enable-pic",
                "--enable-pthreads",
                "--enable-swscale",
                "--enable-videotoolbox",
                hardware,
                "--enable-swresample",
                "--enable-libdav1d",
                "--optflags=-O2",
            ])
            .args(codecs::EXTRA)
            .args(&selection)
            .arg(format!("--arch={arch}"))
            .arg(format!("--extra-cflags={flags}"))
            .arg(format!("--extra-ldflags={flags}"));
        execute(&mut configure)?;
        codecs::verify(&dir, &selection, &[hardware])?;
        execute(command("make").current_dir(&build).arg(codecs::jobs()?))?;
        fs::write(stamp, recipe)?;
    }
    Ok(())
}

pub(super) const TEXT: [&str; 4] = ["ass", "harfbuzz", "fribidi", "freetype"];

/// Keep the individual archives so a consumer can replace either codec library.
pub(super) fn link(target: &str, rust: &Path, sanitize: bool) -> Result<PathBuf> {
    let (sdk, platform) = toolchain(target)?;
    let root = fs::canonicalize(Path::new("target/xvp-apple").join(target))?;
    let ffmpeg = root.join("ffmpeg");
    let output = if sanitize {
        root.join("asan")
    } else {
        root.clone()
    };
    fs::create_dir_all(&output)?;
    let flags: &[&str] = if sanitize {
        &["-g", "-O1", "-fsanitize=address", "-fno-omit-frame-pointer"]
    } else {
        &["-O2"]
    };
    let object = output.join("decoder.o");
    execute(
        command("xcrun")
            .args([
                "--sdk", sdk, "clang", "-target", &platform, "-Wall", "-Werror", "-I",
            ])
            .arg(&ffmpeg)
            .arg("-I")
            .arg(format!(".tools/{FFMPEG}"))
            .arg("-I")
            .arg(root.join("text/include"))
            .args(flags)
            .args(["-c", "crates/xvp-apple/decoder.c", "-o"])
            .arg(&object),
    )?;
    let mut libraries = ffmpeg_archives(&ffmpeg);
    for name in TEXT {
        let input = root.join(format!("text/lib/lib{name}.a"));
        if sanitize {
            libraries.push(input);
        } else {
            // Meson's minsize builds include DWARF. Strip only the staging
            // copy, preserving the originals and the Rust bitcode members.
            let compact = output.join(format!("lib{name}.a"));
            execute(
                command("xcrun")
                    .args(["strip", "-S", "-o"])
                    .arg(&compact)
                    .arg(input),
            )?;
            libraries.push(compact);
        }
    }
    libraries.push(root.join("lib/libdav1d.a"));
    super::symbols::isolate(&output, rust, &object, &libraries)
}
