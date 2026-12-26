//! Build the add-on: FFmpeg and dav1d in one library that shows a single function.
use super::{TARGETS, library, toolchain};
use crate::{Result, codecs, command, execute, hidden_folders};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// What stands between them and the engine.
const OWN: &str = "crates/xvp-android/ffmpeg";
/// What FFmpeg says about itself if nothing in it asks for more than that.
const LICENSE: &str = "#define FFMPEG_LICENSE \"LGPL version 2.1 or later\"";

/// Build the library for every ABI, each into a folder of its own that has the name of the
/// ABI. The first time takes some minutes, because it compiles all of FFmpeg.
pub(crate) fn build(output: Option<&str>) -> Result {
    let tools = toolchain()?;
    let output = PathBuf::from(output.unwrap_or("target/xvp-android/ffmpeg"));
    for (target, abi) in TARGETS {
        let parts = prepare(&tools, target, abi)?;
        let folder = output.join(abi);
        let file = folder.join(library::FFMPEG.name);
        fs::create_dir_all(&folder)?;
        link(&tools, target, &parts, &file)?;
        library::FFMPEG.check(&file, abi)?;
    }
    Ok(())
}

/// What the compiler does with all of the C code, ours and theirs. It reads files that anybody
/// can have made, so it guards its stack. And it does not tell in which folder it was built.
fn guards() -> Result<Vec<String>> {
    let mut flags = vec![
        "-fstack-protector-strong".to_owned(),
        "-D_FORTIFY_SOURCE=2".to_owned(),
    ];
    for (folder, name) in hidden_folders()? {
        flags.push(format!("-ffile-prefix-map={}={name}", folder.display()));
    }
    Ok(flags)
}

fn link(tools: &Path, target: &str, parts: &Path, file: &Path) -> Result {
    let config = fs::read_to_string(parts.join("ffmpeg/config.h"))?;
    if !config.lines().any(|line| line == LICENSE) {
        return Err("This FFmpeg is not under the LGPL".into());
    }
    let compiler = tools.join(format!("{target}26-clang"));
    let headers = [parts.join("ffmpeg"), parts.join("ffmpeg/src")];
    execute(
        command(compiler.to_str().ok_or("Invalid NDK path")?)
            .args(["-std=c11", "-O2", "-g0", "-Wall", "-Wextra", "-Werror"])
            .args(["-fPIC", "-fvisibility=hidden"])
            .args(["-ffunction-sections", "-fdata-sections"])
            .args(guards()?)
            .args(
                headers
                    .iter()
                    .flat_map(|folder| ["-I".as_ref(), folder.as_os_str()]),
            )
            // FFmpeg opens decoders in the middle of others, and these have limits as well.
            .args(["-DXVP_FFMPEG_WRAP", "-Wl,--wrap=avcodec_open2"])
            .arg("-shared")
            .arg(format!("-Wl,-soname,{}", library::FFMPEG.name))
            .arg(format!("-Wl,--version-script={OWN}/xvp_ffmpeg.map"))
            // Its own functions call each other, whatever else the app has loaded.
            .args(["-Wl,-Bsymbolic", "-Wl,--no-undefined", "-Wl,--gc-sections"])
            .args(["-Wl,-z,max-page-size=16384", "-Wl,-z,text"])
            .args(["-Wl,-z,now", "-Wl,-z,relro", "-Wl,-z,noexecstack"])
            // Android 8 reads these small relocations, and not yet the smallest ones.
            .args(["-Wl,--build-id=sha1", "-Wl,--pack-dyn-relocs=android"])
            .arg("-o")
            .arg(file)
            .arg(format!("{OWN}/xvp_ffmpeg.c"))
            .arg("-Wl,--start-group")
            .args(codecs::ffmpeg_archives(&parts.join("ffmpeg")))
            .arg(parts.join("lib/libdav1d.a"))
            .args(["-Wl,--end-group", "-lm", "-lz"]),
    )
}

/// Compile FFmpeg and dav1d for a target, unless that has happened already. Returns the folder
/// with both.
fn prepare(tools: &Path, target: &str, abi: &str) -> Result<PathBuf> {
    let (ffmpeg, dav1d) = codecs::sources()?;
    let selection = codecs::selection();
    let arch = target
        .split('-')
        .next()
        .ok_or("Missing Android architecture")?;
    let dir = PathBuf::from("target/xvp-android").join(abi);
    fs::create_dir_all(&dir)?;
    let dir = fs::canonicalize(dir)?;
    let bin = fs::canonicalize(tools)?;
    let bin = bin.to_str().ok_or("Invalid NDK path")?;
    let cc = format!("{bin}/{target}26-clang");
    let guards = guards()?;
    let settings = format!(
        "[binaries]
c = '{cc}'
ar = '{bin}/llvm-ar'
strip = '{bin}/llvm-strip'
[built-in options]
c_args = ['{}']
[host_machine]
system = 'android'
cpu_family = '{arch}'
cpu = '{arch}'
endian = 'little'
",
        guards.join("', '")
    );
    let stamp = dir.join("recipe");
    let recipe = format!(
        "{settings}{}{}{:?}{selection:?}v1",
        codecs::FFMPEG,
        codecs::DAV1D,
        codecs::EXTRA
    );
    let build = dir.join("ffmpeg");
    if fs::read_to_string(&stamp).ok().as_ref() == Some(&recipe)
        && codecs::ffmpeg_archives(&build).iter().all(|p| p.is_file())
        && dir.join("lib/libdav1d.a").is_file()
    {
        codecs::verify(&dir, &selection, &[])?;
        return Ok(dir);
    }
    let cross = dir.join("cross.ini");
    fs::write(&cross, settings)?;
    execute(
        command("meson")
            .args(["setup", "--wipe", "--cross-file"])
            .arg(cross)
            .arg("--prefix")
            .arg(&dir)
            .args([
                "--libdir=lib",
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
    execute(
        command(ffmpeg.join("configure").to_str().ok_or("Invalid path")?)
            .current_dir(&build)
            .env_remove("PKG_CONFIG_PATH")
            .env_remove("PKG_CONFIG_SYSROOT_DIR")
            .env("PKG_CONFIG_LIBDIR", dir.join("lib/pkgconfig"))
            .args([
                "--target-os=android",
                "--enable-cross-compile",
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
                "--enable-swresample",
                "--enable-libdav1d",
                "--optflags=-O2",
            ])
            .arg(format!("--arch={arch}"))
            .arg(format!("--cc={cc}"))
            .arg(format!("--ar={bin}/llvm-ar"))
            .arg(format!("--nm={bin}/llvm-nm"))
            .arg(format!("--ranlib={bin}/llvm-ranlib"))
            .arg(format!("--strip={bin}/llvm-strip"))
            .arg(format!("--extra-cflags={}", guards.join(" ")))
            .args(&selection)
            .args(codecs::EXTRA),
    )?;
    codecs::verify(&dir, &selection, &[])?;
    execute(command("make").current_dir(&build).arg(codecs::jobs()?))?;
    fs::write(stamp, recipe)?;
    Ok(dir)
}
