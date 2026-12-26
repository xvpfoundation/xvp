//! Build the Swift package's binary dependency from the pinned Rust toolchain.
mod api;
mod codecs;
mod lab;
pub(super) mod macos;
mod relink;
mod symbols;
mod text;

use super::{Result, command, execute, run};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

// Keep Cargo, Clang and the Swift API check on the same deployment targets.
const IOS_MIN: &str = "18.0";
const TVOS_MIN: &str = "18.0";
const MACOS_MIN: &str = "15.0";

fn developer_target() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), PathBuf::from)
}

fn slice(target: &str, sanitize: bool) -> Result<PathBuf> {
    slice_in(target, sanitize, &developer_target())
}

fn slice_in(target: &str, sanitize: bool, root: &Path) -> Result<PathBuf> {
    execute(
        command("cargo")
            .args([
                "build",
                "--locked",
                "--release",
                "-p",
                "xvp-apple",
                "--target",
                target,
            ])
            .arg("--target-dir")
            .arg(root)
            .env("IPHONEOS_DEPLOYMENT_TARGET", IOS_MIN)
            .env("TVOS_DEPLOYMENT_TARGET", TVOS_MIN)
            .env("MACOSX_DEPLOYMENT_TARGET", MACOS_MIN),
    )?;
    codecs::link(
        target,
        &fs::canonicalize(root.join(target).join("release/libxvp_apple.a"))?,
        sanitize,
    )
}

fn mobile_libraries(root: &Path) -> Result<Vec<PathBuf>> {
    codecs::prepare(&codecs::IOS)?;
    let device = slice_in("aarch64-apple-ios", false, root)?;
    let simulator = slice_in("aarch64-apple-ios-sim", false, root)?;
    Ok(vec![device, simulator])
}

fn desktop_target() -> Result<&'static str> {
    match env::consts::ARCH {
        "aarch64" => Ok("aarch64-apple-darwin"),
        _ => Err("Building for Apple platforms takes a Mac with Apple silicon.".into()),
    }
}

fn desktop_library(sanitize: bool) -> Result<PathBuf> {
    let target = desktop_target()?;
    codecs::prepare(&[target])?;
    slice(target, sanitize)
}

const BRIDGE: &str = "packages/xvp-apple/XVPBridge.xcframework";

// What a release has for Apple platforms.
const PACKAGE: &str = "XVP-Apple.zip";
const SOURCES: &str = "XVP-Apple-sources.zip";
const SUMS: &str = "XVP-Apple.sha256";
/// What Xcode takes for an app that adds the repository, as `Package.swift` at its root says.
const ENGINE: &str = "XVPBridge.xcframework.zip";

pub(super) fn ios() -> Result {
    framework(mobile_libraries(&developer_target())?, &["macos-", "tvos-"])
}

pub(super) fn desktop() -> Result {
    framework(vec![desktop_library(false)?], &["ios-", "tvos-"])
}

fn television_libraries(root: &Path) -> Result<Vec<PathBuf>> {
    codecs::prepare(&codecs::TVOS)?;
    codecs::TVOS
        .iter()
        .map(|target| slice_in(target, false, root))
        .collect()
}

pub(super) fn television() -> Result {
    framework(
        television_libraries(&developer_target())?,
        &["ios-", "macos-"],
    )
}

pub(super) fn check_television_relink() -> Result {
    relink::check_television()
}

pub(super) fn check_television_api() -> Result {
    api::television()
}

/// One library for each device and simulator that the package runs on.
fn every_library(root: &Path) -> Result<Vec<PathBuf>> {
    let desktop = desktop_target()?;
    let mut libraries = mobile_libraries(root)?;
    codecs::prepare(&[desktop])?;
    libraries.push(slice_in(desktop, false, root)?);
    libraries.extend(television_libraries(root)?);
    Ok(libraries)
}

pub(super) fn all() -> Result {
    framework(every_library(&developer_target())?, &[])
}

/// A platform-only rebuild keeps the other platforms' existing libraries
/// paired with their own headers. The combined build refreshes every slice.
fn framework(libraries: Vec<PathBuf>, preserve: &[&str]) -> Result {
    let _lock = build_lock(Path::new("target/xvp-apple/framework.lock"))?;
    let next = stage_framework(libraries, preserve)?;
    install_directory(&next, Path::new(BRIDGE))
}

fn build_lock(path: &Path) -> Result<fs::File> {
    let file = fs::File::options().create(true).append(true).open(path)?;
    file.try_lock()?;
    Ok(file)
}

// A build or failed rename must not leave the developer without a working
// app or other platform's XCFramework slices. Call under the output lock.
fn install_directory(stage: &Path, out: &Path) -> Result {
    if !out.try_exists()? {
        return Ok(fs::rename(stage, out)?);
    }
    if !out.symlink_metadata()?.is_dir() {
        return Err(format!("Expected directory at {}", out.display()).into());
    }
    let previous = out.with_extension(format!("previous-{}", std::process::id()));
    if previous.try_exists()? {
        return Err(format!("Previous output remains at {}", previous.display()).into());
    }
    fs::rename(out, &previous)?;
    if let Err(error) = fs::rename(stage, out) {
        fs::rename(previous, out)?;
        return Err(error.into());
    }
    fs::remove_dir_all(previous)?;
    Ok(())
}

fn stage_framework(libraries: Vec<PathBuf>, preserve: &[&str]) -> Result<PathBuf> {
    let out = Path::new(BRIDGE);
    let staging = Path::new("target/xvp-apple");
    let next = fs::canonicalize(staging)?.join("XVPBridge.xcframework");
    if next.exists() {
        fs::remove_dir_all(&next)?;
    }
    let headers = fs::canonicalize("crates/xvp-apple/include")?;
    let mut build = command("xcodebuild");
    build.arg("-create-xcframework");
    for path in libraries {
        build
            .arg("-library")
            .arg(path)
            .arg("-headers")
            .arg(&headers);
    }
    if !preserve.is_empty() && out.is_dir() {
        for entry in fs::read_dir(out)? {
            let entry = entry?;
            if preserve
                .iter()
                .any(|prefix| entry.file_name().to_string_lossy().starts_with(prefix))
                && entry.file_type()?.is_dir()
            {
                let dir = fs::canonicalize(entry.path())?;
                let library = dir.join("libxvp_apple.a");
                // A slice from before the crate got its name has another library.
                if !library.is_file() {
                    println!("Left out the outdated {}", dir.display());
                    continue;
                }
                build
                    .arg("-library")
                    .arg(library)
                    .arg("-headers")
                    .arg(dir.join("Headers"));
            }
        }
    }
    execute(build.arg("-output").arg(&next))?;
    Ok(next)
}

fn artifact_directory() -> Result<PathBuf> {
    let artifacts = env::var_os("XVP_APPLE_ARTIFACTS").unwrap_or_else(|| "artifacts".into());
    fs::create_dir_all(&artifacts)?;
    Ok(fs::canonicalize(artifacts)?)
}

fn normalize_package_zip(path: &Path) -> Result {
    execute(
        command("python3")
            .args(["-I", "-c", include_str!("apple/normalize.py")])
            .arg(path),
    )
}

/// Point the package at the root of the repository to a new engine.
fn point_to_engine(manifest: &str, checksum: &str) -> Result<String> {
    let address = format!(
        "https://github.com/xvpfoundation/xvp/releases/download/v{}/{ENGINE}",
        env!("CARGO_PKG_VERSION")
    );
    let mut text = manifest.to_owned();
    for (key, value) in [("url", address.as_str()), ("checksum", checksum)] {
        let start = format!("{key}: \"");
        let (before, rest) = text
            .split_once(&start)
            .ok_or_else(|| format!("Package.swift has no {key}"))?;
        let (_, after) = rest
            .split_once('"')
            .ok_or("Unfinished text in Package.swift")?;
        text = format!("{before}{start}{value}\"{after}");
    }
    Ok(text)
}

/// Make the package for iOS, macOS and tvOS, the engine alone, and the archive of the sources.
/// The package at the root of the repository then takes that engine.
///
/// Rebuild in a private extraction of the source archive. Neither modified
/// vendor trees nor cached builds from the checkout can enter the binary.
pub(super) fn pack() -> Result {
    let root = env::current_dir()?;
    let out = artifact_directory()?;
    let _lock = build_lock(&out.join(".XVP-Apple.lock"))?;
    let stage = out.join(format!(".XVP-Apple-{}", std::process::id()));
    fs::create_dir(&stage)?;
    let result = (|| -> Result {
        codecs::stage_sources()?;
        codecs::bundle_sources(&stage)?;
        normalize_package_zip(&stage.join(SOURCES))?;
        execute(
            command("unzip")
                .current_dir(&stage)
                .args(["-q", SOURCES, "-d", "build"]),
        )?;
        env::set_current_dir(stage.join("build"))?;
        // Avoid reusing a developer or CI target directory inherited by Cargo.
        let target = env::current_dir()?.join("target");
        archive(every_library(&target)?, &stage)?;
        for file in [PACKAGE, ENGINE] {
            normalize_package_zip(&stage.join(file))?;
        }
        // Publish the manifest last. Interrupted updates cannot verify as
        // a complete set. Keep the last set intact on any build failure.
        execute(
            command("shasum")
                .current_dir(&stage)
                .args(["-a", "256", SOURCES, PACKAGE, ENGINE])
                .stdout(fs::File::create(stage.join(SUMS))?),
        )?;
        let sums = fs::read_to_string(stage.join(SUMS))?;
        let checksum = sums
            .lines()
            .find_map(|line| line.strip_suffix(ENGINE))
            .ok_or("Missing checksum of the engine")?;
        for file in [SOURCES, PACKAGE, ENGINE, SUMS] {
            fs::rename(stage.join(file), out.join(file))?;
        }
        // The source archive has only the package with its own engine.
        let manifest = root.join("Package.swift");
        if manifest.is_file() {
            let text = point_to_engine(&fs::read_to_string(&manifest)?, checksum.trim())?;
            fs::write(&manifest, text)?;
            println!("Package.swift now takes this engine. Commit it before you tag the release.");
        }
        Ok(())
    })();
    env::set_current_dir(root)?;
    fs::remove_dir_all(stage)?;
    result
}

/// Ship a self-contained local Swift package. Always start with a fresh ZIP
/// so removed sources cannot survive an incremental build.
fn archive(libraries: Vec<PathBuf>, artifacts: &Path) -> Result {
    let temp = artifacts.join(".XVP-Apple.tmp.zip");
    if temp.exists() {
        fs::remove_file(&temp)?;
    }
    // Only the new libraries go in, so no stale slice of a developer can enter the distribution.
    let _lock = build_lock(Path::new("target/xvp-apple/framework.lock"))?;
    let staged = stage_framework(libraries, &[])?;
    execute(
        command("zip")
            .current_dir(staged.parent().ok_or("Missing XCFramework parent")?)
            .args(["-q", "-r", "-X", "-MM"])
            .arg(&temp)
            .arg("XVPBridge.xcframework"),
    )?;
    execute(
        command("zip")
            .args(["-q", "-X", "-MM"])
            .arg(&temp)
            .arg("LICENSE"),
    )?;
    let notices = codecs::notices()?;
    let rust = notices.join("Licenses/Rust");
    fs::create_dir_all(&rust)?;
    for target in codecs::IOS
        .into_iter()
        .chain([desktop_target()?])
        .chain(codecs::TVOS)
    {
        fs::write(
            rust.join(format!("{target}.txt")),
            crate::package::notices("xvp-apple", target)?,
        )?;
    }
    execute(
        command("zip")
            .current_dir(notices)
            .args(["-q", "-r", "-X", "-MM"])
            .arg(&temp)
            .arg("Licenses"),
    )?;
    // Up to here it is the engine with its notices. The Swift package comes on top.
    fs::copy(&temp, artifacts.join(ENGINE))?;
    execute(
        command("zip")
            .current_dir("packages/xvp-apple")
            .args(["-q", "-r", "-X", "-MM"])
            .arg(&temp)
            .args([
                "Package.swift",
                "README.md",
                "docs",
                "Sources",
                "Tests",
                "-x",
                "*/.DS_Store",
            ]),
    )?;
    let output = artifacts.join(PACKAGE);
    fs::rename(temp, &output)?;
    execute(command("du").arg("-sh").arg(output))
}

/// Rehearse a source checkout with no signing identity, archive or upload.
/// Forward the simulator test runner's optional loopback matrix settings.
pub(super) fn check_ios() -> Result {
    run(
        "cargo",
        &[
            "clippy",
            "-p",
            "xvp-apple",
            "--locked",
            "--target",
            "aarch64-apple-ios-sim",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    run(
        "xcrun",
        &[
            "swift-format",
            "lint",
            "--strict",
            "-r",
            "packages/xvp-apple/Sources",
            "packages/xvp-apple/Tests",
            "apps/ios/Sources",
        ],
    )?;
    ios()?;
    test(
        Path::new("packages/xvp-apple"),
        "ios-package",
        false,
        Simulator::Phone,
    )?;
    run(
        "xcodebuild",
        &[
            "-project",
            "apps/ios/XVPIOS.xcodeproj",
            "-scheme",
            "XVPIOS",
            "-configuration",
            "Release",
            "-destination",
            "generic/platform=iOS",
            "-derivedDataPath",
            "target/ios-release",
            "CODE_SIGNING_ALLOWED=NO",
            "SWIFT_TREAT_WARNINGS_AS_ERRORS=YES",
            "build",
        ],
    )?;
    api::compare()
}

pub(super) fn check_relink() -> Result {
    relink::check()
}

pub(super) fn check_api() -> Result {
    api::compare()
}

#[derive(Clone, Copy)]
enum Simulator {
    Phone,
    Television,
}

impl Simulator {
    fn destination(self) -> Result<String> {
        let (key, platform, own) = match self {
            Self::Phone => ("XVP_SIMULATOR", "iOS", "XVP iPhone"),
            Self::Television => ("XVP_TV_SIMULATOR", "tvOS", "XVP Apple TV"),
        };
        let selector = match env::var(key) {
            Ok(value) => value,
            Err(env::VarError::NotPresent) => {
                let result = command("xcrun")
                    .args(["simctl", "list", "-j", "devices", "available"])
                    .output()?;
                if !result.status.success() {
                    return Err("Cannot list simulators with simctl".into());
                }
                let devices = serde_json::from_slice(&result.stdout)?;
                let id = simulator_id(&devices, platform, own)
                    .ok_or_else(|| format!("Install an {platform} simulator or set {key}"))?;
                format!("id={id}")
            }
            Err(error) => return Err(error.into()),
        };
        if !matches!(selector.split_once('='), Some(("name" | "id", value)) if !value.trim().is_empty())
            || selector.contains(',')
        {
            return Err(format!("{key} must be a simulator name= or id= selector").into());
        }
        Ok(format!("platform={platform} Simulator,{selector}"))
    }

    fn lab_enabled(self) -> bool {
        let key = match self {
            Self::Phone => "XVP_IOS_LAB",
            Self::Television => "XVP_TV_LAB",
        };
        env::var(key).as_deref() == Ok("1")
    }
}

// Keep a device that was made for XVP, otherwise prefer a booted one and the
// newest installed runtime. Never create or reset a simulator here.
fn simulator_id<'a>(devices: &'a serde_json::Value, platform: &str, own: &str) -> Option<&'a str> {
    let runtimes = format!("com.apple.CoreSimulator.SimRuntime.{platform}-");
    let mut candidates = Vec::new();
    for (runtime, list) in devices["devices"].as_object()? {
        let Some(version) = runtime.strip_prefix(&runtimes) else {
            continue;
        };
        let version: Vec<u32> = version.split('-').filter_map(|n| n.parse().ok()).collect();
        if version.as_slice() < [18].as_slice() {
            continue;
        }
        for device in list.as_array().into_iter().flatten() {
            if let Some(id) = device["udid"].as_str() {
                let name = device["name"].as_str().unwrap_or_default();
                candidates.push((
                    name == own,
                    device["state"] == "Booted",
                    version.clone(),
                    // A tablet or a small screen shows less of what most people see.
                    !name.contains("1080p") && !name.contains("iPad"),
                    id,
                ));
            }
        }
    }
    candidates.into_iter().max().map(|(_, _, _, _, id)| id)
}

pub(super) fn check_television() -> Result {
    run(
        "cargo",
        &[
            "clippy",
            "-p",
            "xvp-apple",
            "--locked",
            "--target",
            "aarch64-apple-tvos-sim",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    run(
        "xcrun",
        &[
            "swift-format",
            "lint",
            "--strict",
            "-r",
            "packages/xvp-apple/Sources",
            "packages/xvp-apple/Tests",
            "apps/tvos/Sources",
            "apps/tvos/UITests",
        ],
    )?;
    television()?;
    let simulator = Simulator::Television;
    test(
        Path::new("packages/xvp-apple"),
        "tvos-package",
        false,
        simulator,
    )?;
    for (destination, action) in [
        (simulator.destination()?, "test"),
        ("generic/platform=tvOS".to_owned(), "build"),
    ] {
        let mut build = command("xcodebuild");
        build.args([
            "-project",
            "apps/tvos/XVPTV.xcodeproj",
            "-scheme",
            "XVPTV",
            "-destination",
            &destination,
            "-derivedDataPath",
            "target/tvos-app",
            "SWIFT_TREAT_WARNINGS_AS_ERRORS=YES",
        ]);
        if action == "build" {
            build.args(["-configuration", "Release", "CODE_SIGNING_ALLOWED=NO"]);
        } else {
            build.args(["-parallel-testing-enabled", "NO"]);
        }
        execute(build.arg(action))?;
    }
    check_television_api()
}

fn test(package: &Path, derived: &str, sanitize: bool, simulator: Simulator) -> Result {
    let mut runner = command("xcodebuild");
    runner
        .current_dir(package)
        .args([
            "-scheme",
            "XVP",
            "-destination",
            &simulator.destination()?,
            "-derivedDataPath",
        ])
        .arg(fs::canonicalize("target")?.join(derived))
        .arg("SWIFT_TREAT_WARNINGS_AS_ERRORS=YES");
    if sanitize {
        // The staged package is recreated on every run. Incremental Xcode
        // builds can retain an older nested resource bundle inside the xctest.
        runner.args(["-enableAddressSanitizer", "YES", "clean"]);
    }
    runner.env("TEST_RUNNER_XVP_AUDIO_PROBE", "1").args([
        "-parallel-testing-enabled",
        "NO",
        "test",
    ]);
    if simulator.lab_enabled() {
        let probe = match simulator {
            Simulator::Phone => "TEST_RUNNER_XVP_IOS_4K60",
            Simulator::Television => "TEST_RUNNER_XVP_TVOS_4K60",
        };
        let _server = lab::Server::start(env::var(probe).as_deref() == Ok("1"))?;
        runner
            .env("TEST_RUNNER_XVP_HARNESS", "1")
            .env_remove("TEST_RUNNER_XVP_LAB")
            .env_remove("TEST_RUNNER_XVP_AUTO");
        if sanitize {
            runner.env(
                "TEST_RUNNER_XVP_MATRIX",
                "truncated,oversize,garbage,missing,mkv-av1-opus,dash",
            );
        } else {
            runner.env("TEST_RUNNER_XVP_MATRIX", "all");
            execute(&mut runner)?;
            runner.env("TEST_RUNNER_XVP_AUTO", "1");
        }
        return execute(&mut runner);
    }
    execute(&mut runner)
}

/// Exercise just the simulator architecture without replacing the developer's
/// universal framework. A local iteration need not compile codecs for two other
/// architectures before it can verify a playback fix.
pub(super) fn check_phone_simulator(sanitize: bool) -> Result {
    check_simulator(Simulator::Phone, sanitize)
}

pub(super) fn check_television_simulator(sanitize: bool) -> Result {
    check_simulator(Simulator::Television, sanitize)
}

fn check_simulator(simulator: Simulator, sanitize: bool) -> Result {
    let target = match (simulator, env::consts::ARCH, sanitize) {
        (Simulator::Phone, "aarch64", _) => "aarch64-apple-ios-sim",
        (Simulator::Television, "aarch64", _) => "aarch64-apple-tvos-sim",
        _ => return Err("Unsupported simulator host architecture".into()),
    };
    codecs::prepare(&[target])?;
    let library = slice(target, sanitize)?;
    let (package, derived) = match (simulator, sanitize) {
        (Simulator::Phone, true) => ("target/xvp-apple/asan-package", "ios-asan"),
        (Simulator::Phone, false) => ("target/xvp-apple/sim-package", "ios-sim"),
        (Simulator::Television, true) => ("target/xvp-apple/tvos-asan-package", "tvos-asan"),
        (Simulator::Television, false) => ("target/xvp-apple/tvos-sim-package", "tvos-sim"),
    };
    let package = Path::new(package);
    isolated_package(package, library)?;
    test(package, derived, sanitize, simulator)
}

fn isolated_package(package: &Path, library: PathBuf) -> Result {
    if package.exists() {
        fs::remove_dir_all(package)?;
    }
    fs::create_dir_all(package)?;
    for entry in ["Package.swift", "Sources", "Tests"] {
        execute(
            command("ditto")
                .arg(Path::new("packages/xvp-apple").join(entry))
                .arg(package.join(entry)),
        )?;
    }
    // ditto keeps the link to the shared clips, which leads nowhere from here.
    let clips = package.join("Tests/XVPTests/Fixtures");
    if clips.is_symlink() {
        fs::remove_file(&clips)?;
        execute(command("ditto").arg("testdata").arg(&clips))?;
    }
    execute(
        command("xcodebuild")
            .args(["-create-xcframework", "-library"])
            .arg(library)
            .arg("-headers")
            .arg(fs::canonicalize("crates/xvp-apple/include")?)
            .arg("-output")
            .arg(fs::canonicalize(package)?.join("XVPBridge.xcframework")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_packages_describe_the_same_sdk() -> Result {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let read = |path| fs::read_to_string(root.join(path));
        let (released, local) = (
            read("Package.swift")?,
            read("packages/xvp-apple/Package.swift")?,
        );
        let part = |text: &str, from: &str, to: &str| -> Option<String> {
            let rest = &text[text.find(from)?..];
            Some(rest[..rest.find(to)?].to_owned())
        };
        for (from, to) in [
            ("// swift-tools-version", "import"),
            ("    name: \"XVP\"", "    targets: ["),
            ("            resources: [", "        )"),
        ] {
            let expected = part(&local, from, to);
            assert!(expected.is_some(), "{from}");
            assert_eq!(part(&released, from, to), expected);
        }
        Ok(())
    }

    #[test]
    fn a_new_engine_changes_only_its_address_and_checksum() -> Result {
        let text = "url: \"old\",\n checksum: \"1\"\n), path: \"kept\"";
        assert_eq!(
            point_to_engine(text, "2f")?,
            format!(
                "url: \"https://github.com/xvpfoundation/xvp/releases/download/v{}/XVPBridge.xcframework.zip\",\n checksum: \"2f\"\n), path: \"kept\"",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert!(point_to_engine("url: \"old\"", "2f").is_err());
        Ok(())
    }

    #[test]
    fn select_only_compatible_simulators() {
        let mut inventory = serde_json::json!({"devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-27-3": [{"udid":"phone","state":"Booted"}],
            "com.apple.CoreSimulator.SimRuntime.tvOS-17-5": [{"udid":"old","state":"Booted"}]
        }});
        fn television(inventory: &serde_json::Value) -> Option<&str> {
            simulator_id(inventory, "tvOS", "XVP Apple TV")
        }
        assert_eq!(television(&inventory), None);
        assert_eq!(simulator_id(&inventory, "iOS", "XVP iPhone"), Some("phone"));
        let runtime = "com.apple.CoreSimulator.SimRuntime.tvOS-27-3";
        inventory["devices"][runtime] = serde_json::json!([
            {"udid":"full","name":"Apple TV 4K"},
            {"udid":"small","name":"Apple TV 4K (at 1080p)"}
        ]);
        assert_eq!(television(&inventory), Some("full"));
        inventory["devices"][runtime][1]["state"] = "Booted".into();
        assert_eq!(television(&inventory), Some("small"));
        inventory["devices"][runtime][0]["name"] = "XVP Apple TV".into();
        assert_eq!(television(&inventory), Some("full"));
    }

    #[test]
    fn installing_an_incomplete_output_restores_the_original() -> Result {
        let path = env::temp_dir().join(format!(
            "xvp-install-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&path)?;
        let stage = path.join("new");
        let out = path.join("XVP.app");
        fs::create_dir(&out)?;
        fs::write(out.join("test"), b"original")?;
        assert!(install_directory(&stage, &out).is_err());
        assert_eq!(fs::read(out.join("test"))?, b"original");
        fs::create_dir(&stage)?;
        fs::write(stage.join("test"), b"replacement")?;
        install_directory(&stage, &out)?;
        assert_eq!(fs::read(out.join("test"))?, b"replacement");
        assert_eq!(fs::read_dir(&path)?.count(), 1);
        fs::remove_dir_all(path)?;
        Ok(())
    }
}
