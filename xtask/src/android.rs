//! Build the native libraries of the Android SDK for Gradle, check what comes out, and pack it.
use super::{Result, command, compile_for, execute};
use std::{env, fs, path::PathBuf, process::Command};
mod check;
pub(super) mod ffmpeg;
mod library;
mod link;
mod pack;
pub(super) use check::check;
pub(super) use link::{LINK, link};
pub(super) use pack::pack;

const NDK: &str = "29.0.14206865";
const BUILD_TOOLS: &str = "36.0.0";
const TARGETS: [(&str, &str); 2] = [
    ("aarch64-linux-android", "arm64-v8a"),
    ("x86_64-linux-android", "x86_64"),
];

pub(super) fn sdk() -> Result<PathBuf> {
    let sdk = env::var_os("ANDROID_HOME")
        .or_else(|| env::var_os("ANDROID_SDK_ROOT"))
        .ok_or("Set ANDROID_HOME to the Android SDK directory")?;
    Ok(fs::canonicalize(sdk)?)
}

pub(super) fn toolchain() -> Result<PathBuf> {
    let host = match env::consts::OS {
        "macos" => "darwin-x86_64",
        "linux" => "linux-x86_64",
        _ => return Err("The Android build currently requires a Mac or Linux host".into()),
    };
    Ok(sdk()?
        .join("ndk")
        .join(NDK)
        .join("toolchains/llvm/prebuilt")
        .join(host)
        .join("bin"))
}

/// A program that comes with the build tools.
fn tool(name: &str) -> Result<Command> {
    let file = sdk()?.join("build-tools").join(BUILD_TOOLS).join(name);
    if !file.is_file() {
        let what = file.display();
        return Err(format!("Install Android build tools {BUILD_TOOLS}. Missing {what}").into());
    }
    Ok(command(file.to_str().ok_or("Invalid SDK path")?))
}

/// Build the library for every ABI, each into a folder of its own that has the name of the
/// ABI. Gradle says where, and anybody else finds them in `target/xvp-android/libraries`.
pub(super) fn build(output: Option<&str>) -> Result {
    let tools = toolchain()?;
    let output = PathBuf::from(output.unwrap_or("target/xvp-android/libraries"));
    let target_dir =
        PathBuf::from(env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into()));
    let mut cargo = command("cargo");
    cargo.args(["build", "--locked", "-p", "xvp-android-library"]);
    cargo.args(["--profile", "android"]);
    compile_for(&mut cargo, &TARGETS.map(|(target, _)| target), &[])?;
    for (target, _) in TARGETS {
        let linker = tools.join(format!("{target}26-clang"));
        if !linker.is_file() {
            return Err(format!("Install Android NDK {NDK}. Missing {}", linker.display()).into());
        }
        let key = target.to_ascii_uppercase().replace('-', "_");
        // It takes something out, and then runs the one of the NDK.
        cargo.env(format!("CARGO_TARGET_{key}_LINKER"), env::current_exe()?);
    }
    cargo.env(LINK, "");
    execute(&mut cargo)?;
    for (target, abi) in TARGETS {
        let folder = output.join(abi);
        let file = folder.join(library::ENGINE.name);
        fs::create_dir_all(&folder)?;
        fs::copy(
            target_dir
                .join(target)
                .join("android")
                .join(library::ENGINE.name),
            &file,
        )?;
        library::ENGINE.check(&file, abi)?;
        library::check_speed(&file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_asks_for_the_same_tools() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let read = |file| fs::read_to_string(root.join(file)).unwrap();
        for script in [
            "packages/xvp-android/build-logic/src/main/kotlin/LibraryPlugin.kt",
            "apps/android/build.gradle.kts",
        ] {
            let ndk = format!("ndkVersion = \"{NDK}\"");
            assert!(read(script).contains(&ndk), "{script}");
        }
        let guide = read("docs/development.md");
        for tool in [
            format!("NDK {NDK}"),
            format!("build tools {BUILD_TOOLS}"),
            format!("target add {} {}", TARGETS[0].0, TARGETS[1].0),
        ] {
            assert!(guide.contains(&tool), "{tool}");
        }
    }
}
