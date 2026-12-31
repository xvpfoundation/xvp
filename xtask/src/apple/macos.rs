//! Host-native checks and a local, unsigned SwiftPM app bundle.
use super::{Result, codecs, command, desktop, desktop_target, execute, lab, run};
use std::{env, fs, path::Path};

const APP: &str = "apps/macos";
/// The oldest system that runs the application, as in its package.
const OLDEST: &str = "15.0";

const PACKAGE: &str = "XVP-macOS.dmg";
const SUMS: &str = "XVP-macOS.sha256";
/// The name of a Developer ID certificate in the keychain, or the start of it.
const IDENTITY: &str = "XVP_MAC_IDENTITY";
/// What `notarytool store-credentials` has saved, for a release from your own Mac.
const PROFILE: &str = "XVP_NOTARY_PROFILE";
/// Or an App Store Connect key: the file, its ID, and the ID of its issuer.
const NOTARY_KEY: [(&str, &str); 3] = [
    ("--key", "XVP_NOTARY_KEY"),
    ("--key-id", "XVP_NOTARY_KEY_ID"),
    ("--issuer", "XVP_NOTARY_ISSUER"),
];

pub(crate) fn sanitize() -> Result {
    let package = Path::new("target/xvp-apple/macos-asan-package");
    super::isolated_package(package, super::desktop_library(true)?)?;
    execute(
        command("xcrun")
            .args([
                "swift",
                "test",
                "--no-parallel",
                "--sanitize",
                "address",
                "--package-path",
            ])
            .arg(package)
            .args(["-Xswiftc", "-warnings-as-errors"]),
    )
}

pub(crate) fn check() -> Result {
    run(
        "cargo",
        &[
            "clippy",
            "-p",
            "xvp-apple",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    run(
        "cargo",
        &[
            "test",
            "--locked",
            "-p",
            "xvp-core",
            "-p",
            "xvp-native",
            "-p",
            "xvp-apple",
        ],
    )?;
    desktop()?;
    run(
        "xcrun",
        &[
            "swift-format",
            "lint",
            "--strict",
            "-r",
            "packages/xvp-apple/Sources",
            "packages/xvp-apple/Tests",
            "apps/macos/Sources",
            "apps/macos/Tests",
        ],
    )?;
    let mut tests = command("xcrun");
    tests.args([
        "swift",
        "test",
        "--no-parallel",
        "--package-path",
        "packages/xvp-apple",
        "-Xswiftc",
        "-warnings-as-errors",
    ]);
    let _server = if env::var("XVP_MACOS_LAB").as_deref() == Ok("1") {
        tests
            .env("XVP_HARNESS", "1")
            .env("XVP_AUTO", "1")
            .env("XVP_MATRIX", "all");
        Some(lab::Server::start(
            env::var("XVP_MACOS_4K60").as_deref() == Ok("1"),
        )?)
    } else {
        None
    };
    execute(&mut tests)?;
    run(
        "xcrun",
        &[
            "swift",
            "test",
            "--package-path",
            APP,
            "-Xswiftc",
            "-warnings-as-errors",
        ],
    )?;
    bundle()?;
    check_api()
}

pub(crate) fn check_relink() -> Result {
    super::relink::check_macos()
}

pub(crate) fn check_api() -> Result {
    super::api::macos()
}

pub(crate) fn app() -> Result {
    desktop()?;
    bundle()
}

/// How `notarytool` signs in.
fn notary(read: impl Fn(&str) -> Option<String>) -> Result<Vec<String>> {
    let read = |name| read(name).filter(|value| !value.is_empty());
    if let Some(profile) = read(PROFILE) {
        return Ok(vec!["--keychain-profile".into(), profile]);
    }
    let mut words = Vec::new();
    for (option, name) in NOTARY_KEY {
        let value = read(name).ok_or_else(|| format!("Set {PROFILE}, or {name}"))?;
        words.extend([option.into(), value]);
    }
    Ok(words)
}

/// Sign the player for the Macs of other people, have Apple check it, and put it into a disk image.
pub(crate) fn pack() -> Result {
    // Say what is missing now, and not after the build.
    let identity = env::var(IDENTITY)
        .map_err(|_| format!("Set {IDENTITY} to the name of a Developer ID certificate"))?;
    let notary = notary(|name| env::var(name).ok())?;
    let out = super::artifact_directory()?;
    app()?;
    let root = Path::new("target/macos");
    let app = root.join("XVP.app");
    sign_extensions(&app.join("Contents"), &identity)?;
    sign(&app, &identity)?;
    // Apple takes an app only in an archive. Its answer goes into the app and into the image, so
    // that both also open without a connection.
    let upload = root.join("notarize.zip");
    execute(
        command("ditto")
            .args(["-c", "-k", "--keepParent"])
            .args([&app, &upload]),
    )?;
    notarize(&upload, &app, &notary)?;
    fs::remove_file(&upload)?;
    execute(
        command("spctl")
            .args(["--assess", "--type", "execute", "--verbose"])
            .arg(&app),
    )?;
    let made = root.join(PACKAGE);
    image(&app, &made)?;
    sign(&made, &identity)?;
    notarize(&made, &made, &notary)?;
    execute(
        command("spctl")
            .args(["--assess", "--type", "open", "--verbose"])
            .args(["--context", "context:primary-signature"])
            .arg(&made),
    )?;
    fs::copy(&made, out.join(PACKAGE))?;
    execute(
        command("shasum")
            .current_dir(&out)
            .args(["-a", "256", PACKAGE])
            .stdout(fs::File::create(out.join(SUMS))?),
    )
}

/// Bring the texts of all whose code is in the player. FFmpeg asks for its own.
fn licenses(folder: &Path) -> Result {
    codecs::stage_sources()?;
    execute(
        command("ditto")
            .arg(codecs::notices()?.join("Licenses"))
            .arg(folder),
    )?;
    fs::copy("LICENSE", folder.join("XVP.txt"))?;
    let rust = crate::package::notices("xvp-apple", desktop_target()?)?;
    Ok(fs::write(folder.join("Rust.txt"), rust)?)
}

fn sign(path: &Path, identity: &str) -> Result {
    execute(
        command("codesign")
            .args(["--force", "--options", "runtime", "--timestamp", "--sign"])
            .arg(identity)
            .arg(path),
    )
}

/// Have Apple check a file, and put the answer into what it is about. That fails if Apple refused.
fn notarize(upload: &Path, about: &Path, notary: &[String]) -> Result {
    execute(
        command("xcrun")
            .args(["notarytool", "submit"])
            .arg(upload)
            .args(["--wait", "--timeout", "30m"])
            .args(notary),
    )?;
    execute(command("xcrun").args(["stapler", "staple"]).arg(about))
}

/// A disk with the player, the folder to drag it to, and the licenses.
fn image(app: &Path, to: &Path) -> Result {
    let stage = to.with_extension("image");
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    fs::create_dir(&stage)?;
    execute(command("ditto").arg(app).arg(stage.join("XVP.app")))?;
    execute(
        command("ditto")
            .arg(app.join("Contents/Resources/Licenses"))
            .arg(stage.join("Licenses")),
    )?;
    std::os::unix::fs::symlink("/Applications", stage.join("Applications"))?;
    execute(
        command("hdiutil")
            .args(["create", "-quiet", "-ov", "-volname", "XVP"])
            .args(["-format", "ULMO", "-srcfolder"])
            .args([&stage, to]),
    )?;
    Ok(fs::remove_dir_all(stage)?)
}

/// Say which SDK the program was made with. SwiftPM writes the oldest system instead, and then
/// macOS gives the program the controls of that system.
fn name_sdk(program: &Path) -> Result {
    let sdk = command("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-version"])
        .output()?;
    let sdk = String::from_utf8(sdk.stdout)?;
    let program = program.to_string_lossy();
    run(
        "xcrun",
        &[
            "vtool",
            "-set-build-version",
            "macos",
            OLDEST,
            sdk.trim(),
            "-replace",
            "-output",
            &program,
            &program,
        ],
    )
}

/// SwiftPM copies an asset catalog, but only the compiled one gives an application its accent
/// color.
fn compile_assets(resources: &Path) -> Result {
    let resources = resources.to_string_lossy();
    let catalog = Path::new(APP).join("Assets.xcassets");
    let icon = Path::new(APP).join("XVP.icon");
    for name in ["InfoPlist.xcstrings", "ServicesMenu.xcstrings"] {
        let metadata = Path::new(APP).join(name);
        run(
            "xcrun",
            &[
                "xcstringstool",
                "compile",
                &metadata.to_string_lossy(),
                "--output-directory",
                &resources,
            ],
        )?;
    }
    run(
        "xcrun",
        &[
            "actool",
            &catalog.to_string_lossy(),
            &icon.to_string_lossy(),
            "--app-icon",
            "XVP",
            "--target-device",
            "mac",
            "--output-partial-info-plist",
            &format!("{resources}/icon.plist"),
            "--compile",
            &resources,
            "--platform",
            "macosx",
            "--minimum-deployment-target",
            OLDEST,
        ],
    )?;
    run(
        "xcrun",
        &[
            "swift",
            "-warnings-as-errors",
            "apps/macos/DocumentIcons.swift",
            &resources,
        ],
    )
}

const EXTENSIONS: [&str; 2] = ["FilmPreview", "FilmThumbnail"];

fn extensions(contents: &Path) -> Result {
    let source = Path::new(APP);
    for name in EXTENSIONS {
        let bundle = contents
            .join("PlugIns")
            .join(format!("{name}.appex"))
            .join("Contents");
        fs::create_dir_all(bundle.join("MacOS"))?;
        let executable = bundle.join("MacOS").join(name);
        fs::copy(source.join(".build/release").join(name), &executable)?;
        name_sdk(&executable)?;
        let metadata = bundle.join("Info.plist");
        fs::copy(
            source.join("Extensions").join(name).join("Info.plist"),
            &metadata,
        )?;
        for key in ["CFBundleVersion", "CFBundleShortVersionString"] {
            let value = command("plutil")
                .args(["-extract", key, "raw", "-o", "-"])
                .arg(contents.join("Info.plist"))
                .output()?;
            if !value.status.success() {
                return Err(format!("Missing {key} in the app").into());
            }
            execute(
                command("plutil")
                    .args([
                        "-insert",
                        key,
                        "-string",
                        String::from_utf8(value.stdout)?.trim(),
                    ])
                    .arg(&metadata),
            )?;
        }
        let resources = bundle.join("Resources");
        fs::create_dir_all(&resources)?;
        execute(
            command("ditto")
                .arg(contents.join("Resources/XVP_XVP.bundle"))
                .arg(resources.join("XVP_XVP.bundle")),
        )?;
    }
    Ok(())
}

fn sign_extensions(contents: &Path, identity: &str) -> Result {
    for name in EXTENSIONS {
        let mut sign = command("codesign");
        if identity != "-" {
            sign.args(["--options", "runtime", "--timestamp"]);
        }
        execute(
            sign.args(["--force", "--sign", identity, "--entitlements"])
                .arg(Path::new(APP).join("Extensions/Finder.entitlements"))
                .arg(contents.join("PlugIns").join(format!("{name}.appex"))),
        )?;
    }
    Ok(())
}

fn bundle() -> Result {
    run(
        "xcrun",
        &[
            "swift",
            "build",
            "--package-path",
            APP,
            "-c",
            "release",
            "-Xswiftc",
            "-warnings-as-errors",
        ],
    )?;
    let root = Path::new("target/macos");
    fs::create_dir_all(root)?;
    let _lock = super::build_lock(&root.join(".bundle.lock"))?;
    let stage = root.join(format!(".XVP-{}.app", std::process::id()));
    fs::create_dir(&stage)?;
    let contents = stage.join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(contents.join("Resources"))?;
    fs::copy(
        Path::new(APP).join(".build/release/XVPMac"),
        contents.join("MacOS/XVPMac"),
    )?;
    fs::copy(
        Path::new(APP).join("Info.plist"),
        contents.join("Info.plist"),
    )?;
    let resources = contents.join("Resources");
    licenses(&resources.join("Licenses"))?;
    for name in ["XVPMac_MacUI.bundle", "XVP_XVP.bundle"] {
        execute(
            command("ditto")
                .arg(Path::new(APP).join(".build/release").join(name))
                .arg(resources.join(name)),
        )?;
    }
    extensions(&contents)?;
    sign_extensions(&contents, "-")?;
    compile_assets(&resources)?;
    fs::remove_file(resources.join("icon.plist"))?;
    name_sdk(&contents.join("MacOS/XVPMac"))?;
    // The change above breaks the signature, and a Mac does not start a program without one.
    let app = stage.to_string_lossy();
    run("codesign", &["--force", "--sign", "-", &app])?;
    super::install_directory(&stage, &root.join("XVP.app"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notary_takes_a_saved_profile_or_a_whole_key() -> Result {
        let words = notary(|name| (name == PROFILE).then(|| "xvp".into()))?;
        assert_eq!(words, ["--keychain-profile", "xvp"]);
        // GitHub sets a secret that does not exist to nothing.
        let key = |name: &str| Some(if name == PROFILE { "" } else { name }.into());
        assert_eq!(
            notary(key)?,
            [
                "--key",
                "XVP_NOTARY_KEY",
                "--key-id",
                "XVP_NOTARY_KEY_ID",
                "--issuer",
                "XVP_NOTARY_ISSUER"
            ]
        );
        assert!(notary(|name| (name == "XVP_NOTARY_KEY").then(|| "a.p8".into())).is_err());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_image_has_the_player_and_where_it_belongs() -> Result {
        let root = env::temp_dir().join(format!("xvp-image-{}", std::process::id()));
        let app = root.join("Any.app");
        fs::create_dir_all(app.join("Contents/Resources/Licenses"))?;
        fs::write(app.join("Contents/Resources/Licenses/XVP.txt"), "MIT")?;
        let file = root.join(PACKAGE);
        image(&app, &file)?;
        let disk = root.join("disk");
        execute(
            command("hdiutil")
                .args(["attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint"])
                .args([&disk, &file]),
        )?;
        let license = fs::read_to_string(disk.join("Licenses/XVP.txt"));
        let has_app = disk.join("XVP.app/Contents").is_dir();
        let folder = fs::read_link(disk.join("Applications"));
        execute(command("hdiutil").args(["detach", "-quiet"]).arg(&disk))?;
        fs::remove_dir_all(root)?;
        assert_eq!(license?, "MIT");
        assert!(has_app);
        assert_eq!(folder?, Path::new("/Applications"));
        Ok(())
    }
}
