//! Make the files of a release: a Maven folder with all artifacts, the app, the sources that both
//! were built from, and the libraries with their symbols, for whoever has to read a crash.
use super::{
    TARGETS,
    check::{LIBRARIES, PUBLISHED, REPOSITORY, VERSION, aligned, published},
    library::{ENGINE, FFMPEG, build_id},
    tool,
};
use crate::{Result, codecs, command, execute, package};
use std::{env, fs, io::Write, path::Path, process::Stdio};

const SOURCES: &str = "XVP-Android-sources.zip";
const BINARY: &str = "XVP-Android.zip";
const SYMBOLS: &str = "XVP-Android-symbols.zip";
const APP: &str = "XVP-Android.apk";
/// The app without a signature. No device takes it, and so it has another name.
const UNSIGNED: &str = "XVP-Android-unsigned.apk";
const SUMS: &str = "XVP-Android.sha256";

/// The key for the artifacts, by a name that `gpg` knows.
const KEY: &str = "XVP_SIGNING_KEY";
/// A file with the key for the app, and with no other. Android takes an update only from
/// whoever has signed the version before, so this one has to stay the same for ever.
const KEYSTORE: &str = "XVP_ANDROID_KEYSTORE";
/// What opens that file. Without it, `apksigner` asks for it.
const PASSWORD: &str = "XVP_ANDROID_KEYSTORE_PASSWORD";

/// All that somebody needs to build the same. What git ignores stays out.
const INPUTS: [&str; 14] = [
    "LICENSE",
    "LICENSES",
    ".cargo/config.toml",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "crates",
    "xtask",
    "codecs/configure.sh",
    "script",
    "testdata",
    "samples",
    "packages/xvp-android",
    "apps/android",
];

pub(crate) fn pack() -> Result {
    // Say what is wrong with the keys now, and not after ten minutes.
    if let Some(key) = env::var_os(KEY) {
        execute(
            command("gpg")
                .args(["--batch", "--list-secret-keys"])
                .arg(key),
        )?;
    }
    if let Some(keystore) = env::var_os(KEYSTORE) {
        fs::metadata(&keystore).map_err(|error| format!("{}: {error}", keystore.display()))?;
    }
    let output = env::var_os("XVP_ANDROID_ARTIFACTS").unwrap_or_else(|| "artifacts".into());
    fs::create_dir_all(&output)?;
    let output = fs::canonicalize(output)?;
    let lock = fs::File::create(output.join(".XVP-Android.lock"))?;
    lock.try_lock()?;
    let stage = output.join(format!(".XVP-Android-{}", std::process::id()));
    fs::create_dir(&stage)?;
    let result = assemble(&stage, &output);
    fs::remove_dir_all(&stage)?;
    result
}

fn assemble(stage: &Path, output: &Path) -> Result {
    sources(&stage.join(SOURCES))?;
    // From here on only the archive counts, so that nothing of this checkout can be missing in it.
    execute(
        command("unzip")
            .current_dir(stage)
            .args(["-q", SOURCES, "-d", "build"]),
    )?;
    let root = stage.join("build");
    execute(
        command("gradle")
            .env("CARGO_TARGET_DIR", root.join("target"))
            // Finished libraries would not be those of these sources.
            .env_remove("ORG_GRADLE_PROJECT_xvpLibraries")
            .env_remove("ORG_GRADLE_PROJECT_xvpFfmpegLibraries")
            .arg("-p")
            .arg(root.join("packages/xvp-android"))
            .args(["--no-build-cache", "publish", ":player:assembleRelease"]),
    )?;
    published(&root)?;

    let dist = stage.join("XVP-Android");
    fs::create_dir(&dist)?;
    fs::copy(root.join("LICENSE"), dist.join("LICENSE"))?;
    fs::copy(
        root.join("packages/xvp-android/README.md"),
        dist.join("README.md"),
    )?;
    licenses(&root, &dist.join("Licenses"))?;
    symbols(&root, &stage.join("symbols"))?;
    fs::rename(root.join(REPOSITORY), dist.join("repo"))?;
    let mut missing = Vec::new();
    if let Some(key) = env::var_os(KEY) {
        sign(&dist.join("repo"), &key)?;
    } else {
        missing.push(format!(
            "The artifacts have no signatures, and Maven Central wants them. \
             Set {KEY} to the name of a key that gpg has."
        ));
    }
    let app = root.join("apps/android/build/outputs/apk/release/player-release-unsigned.apk");
    let app = if let Some(keystore) = env::var_os(KEYSTORE) {
        sign_app(&app, Path::new(&keystore), &stage.join(APP))?;
        APP
    } else {
        fs::rename(app, stage.join(UNSIGNED))?;
        missing.push(format!(
            "{UNSIGNED} has no signature, so no device installs it, and there is no {APP}. \
             Set {KEYSTORE} to the file with the key of the app."
        ));
        UNSIGNED
    };
    check_version(&stage.join(app))?;

    for (folder, archive, content) in [
        (stage.to_owned(), BINARY, "XVP-Android"),
        (stage.join("symbols"), SYMBOLS, "."),
    ] {
        execute(
            command("zip")
                .current_dir(folder)
                .arg("-qrX")
                .arg(stage.join(archive))
                .arg(content),
        )?;
    }
    let files = [app, BINARY, SOURCES, SYMBOLS];
    execute(
        command("shasum")
            .current_dir(stage)
            .args(["-a", "256"])
            .args(files)
            .stdout(fs::File::create(stage.join(SUMS))?),
    )?;
    // What an earlier run has left here does not belong to these checksums.
    for old in [APP, UNSIGNED] {
        if output.join(old).exists() {
            fs::remove_file(output.join(old))?;
        }
    }
    for file in files.into_iter().chain([SUMS]) {
        fs::rename(stage.join(file), output.join(file))?;
        println!("{}", output.join(file).display());
    }
    if !missing.is_empty() {
        println!("\nNot ready for a release:\n- {}", missing.join("\n- "));
    }
    Ok(())
}

/// Bring the texts of all whose code is in our libraries, in a folder for each artifact.
fn licenses(root: &Path, folder: &Path) -> Result {
    let engine = folder.join(ENGINE.artifact);
    let ffmpeg = folder.join(FFMPEG.artifact);
    fs::create_dir_all(&engine)?;
    fs::create_dir_all(&ffmpeg)?;
    for (target, abi) in TARGETS {
        fs::write(
            engine.join(format!("crates-{abi}.txt")),
            package::notices("xvp-android", target)?,
        )?;
    }
    let rust = command("rustc").args(["--print", "sysroot"]).output()?;
    let rust = Path::new(str::from_utf8(&rust.stdout)?.trim()).join("share/doc/rust");
    let about = "packages/xvp-android/ffmpeg/src/main/resources/META-INF";
    for (from, to) in [
        (
            rust.join("COPYRIGHT-library.html"),
            engine.join("rust.html"),
        ),
        (
            root.join(about).join(FFMPEG.artifact).join("README.txt"),
            ffmpeg.join("README.txt"),
        ),
        (
            root.join("LICENSES/LGPL-2.1-or-later.txt"),
            ffmpeg.join("LGPL-2.1-or-later.txt"),
        ),
        (
            root.join("LICENSES/BSD-2-Clause-dav1d.txt"),
            ffmpeg.join("BSD-2-Clause-dav1d.txt"),
        ),
        // It names the files that came from somebody else.
        (
            root.join(".tools").join(codecs::FFMPEG).join("LICENSE.md"),
            ffmpeg.join("LICENSE-FFmpeg.md"),
        ),
    ] {
        fs::copy(&from, to).map_err(|error| format!("{}: {error}", from.display()))?;
    }
    Ok(())
}

/// Take the libraries as they were before Gradle made them small, one folder for each ABI.
fn symbols(root: &Path, folder: &Path) -> Result {
    for library in LIBRARIES {
        for (_, abi) in TARGETS {
            let file = Path::new(abi).join(library.name);
            let from = root.join(library.built).join(&file);
            let published = Path::new(PUBLISHED).join(library.artifact).join("jni");
            if build_id(&from)? != build_id(&published.join(&file))? {
                return Err(format!("{} is not the one that we publish", from.display()).into());
            }
            fs::create_dir_all(folder.join(abi))?;
            fs::copy(from, folder.join(file))?;
        }
    }
    Ok(())
}

fn sources(archive: &Path) -> Result {
    let listed = command("git")
        .args(["ls-files", "-z", "-co", "--exclude-standard", "--"])
        .args(INPUTS)
        .output()?;
    if !listed.status.success() {
        return Err(String::from_utf8_lossy(&listed.stderr).into_owned().into());
    }
    let text = String::from_utf8(listed.stdout)?;
    // Git still lists what somebody has deleted and not yet committed.
    let mut names: Vec<_> = text
        .split_terminator('\0')
        .filter(|name| Path::new(name).symlink_metadata().is_ok())
        .collect();
    // Whoever gets the add-on can ask for the sources of what is in it, also when nobody else
    // has them any more. Git ignores this folder.
    codecs::sources()?;
    let theirs = [codecs::FFMPEG, codecs::DAV1D].map(|name| format!(".tools/{name}.tar.xz"));
    names.extend(theirs.iter().map(String::as_str));
    for name in &names {
        check_input(Path::new(name))?;
    }
    let mut zip = command("zip")
        .args(["-q", "-X", "-@"])
        .arg(archive)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut input = zip.stdin.take().ok_or("zip takes no names")?;
    input.write_all(names.join("\n").as_bytes())?;
    drop(input);
    if !zip.wait()?.success() {
        return Err("Could not pack the sources".into());
    }
    Ok(())
}

/// zip follows links. What they lead to is not in the sources of anybody else.
fn check_input(path: &Path) -> Result {
    let is_linked = path
        .ancestors()
        .filter(|part| !part.as_os_str().is_empty())
        .any(Path::is_symlink);
    if is_linked || !path.is_file() {
        return Err(format!("Not a file of our own: {}", path.display()).into());
    }
    Ok(())
}

/// Put the signature of each file next to it. The key stays with the program that has it.
fn sign(folder: &Path, key: &std::ffi::OsStr) -> Result {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            sign(&path, key)?;
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // Maven Central asks for none of a checksum, and makes the list of versions itself.
        let ends = [".md5", ".sha1", ".sha256", ".sha512"];
        if name.starts_with("maven-metadata") || ends.iter().any(|end| name.ends_with(end)) {
            continue;
        }
        execute(
            command("gpg")
                .args(["--batch", "--yes", "--armor", "--detach-sign"])
                .arg("--local-user")
                .arg(key)
                .arg(&path),
        )?;
    }
    Ok(())
}

fn sign_app(app: &Path, keystore: &Path, signed: &Path) -> Result {
    let mut signer = tool("apksigner")?;
    // The oldest kind is for Android 6 and before, and shows the name that the key has here.
    signer.args(["sign", "--v1-signing-enabled", "false", "--ks"]);
    signer.arg(keystore);
    if env::var_os(PASSWORD).is_some() {
        signer.args(["--ks-pass", &format!("env:{PASSWORD}")]);
    }
    execute(signer.arg("--out").arg(signed).arg(app))?;
    execute(
        tool("apksigner")?
            .args(["verify", "--print-certs"])
            .arg(signed),
    )?;
    aligned(signed)
}

/// The app writes its version down itself, and somebody can forget that.
fn check_version(app: &Path) -> Result {
    let about = tool("aapt2")?.args(["dump", "badging"]).arg(app).output()?;
    let about = String::from_utf8_lossy(&about.stdout);
    if about.contains(&format!(" versionName='{VERSION}'")) {
        return Ok(());
    }
    Err(format!("apps/android/build.gradle.kts has another version than {VERSION}").into())
}
