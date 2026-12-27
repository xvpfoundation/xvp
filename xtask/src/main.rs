//! Local development commands. Keep orchestration out of the web runtime.
//! Each child inherits the terminal and must succeed before the next stage.
mod android;
mod apple;
mod check;
mod codecs;
mod package;
mod prove;
mod same;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    let mut paths = vec![
        env::current_dir()
            .expect("working directory")
            .join("node_modules/.bin"),
    ];
    paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    cmd.env(
        "PATH",
        env::join_paths(paths).expect("executable search path"),
    );
    cmd
}

fn execute(cmd: &mut Command) -> Result {
    let status = cmd.status().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("starting {:?}: {error}", cmd.get_program()),
        )
    })?;
    if !status.success() {
        return Err(format!(
            "{:?} {:?} exited with {status}",
            cmd.get_program(),
            cmd.get_args().collect::<Vec<_>>()
        )
        .into());
    }
    Ok(())
}

fn run(program: &str, args: &[&str]) -> Result {
    execute(command(program).args(args))
}

/// Folders of this computer whose files a compiler names, and what it has to say in their place.
/// Without this, the texts of panics tell who built a program, and equal sources do not give
/// equal programs.
fn hidden_folders() -> Result<Vec<(PathBuf, &'static str)>> {
    let mut folders = vec![(env::current_dir()?, "/xvp")];
    if let Some(home) = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|dir| dir.join(".cargo")))
    {
        // Often it is inside of the checkout, and the last one that fits counts.
        folders.push((std::path::absolute(home)?, "/cargo"));
    }
    let actual: Vec<_> = folders
        .iter()
        .filter_map(|(folder, name)| Some((fs::canonicalize(folder).ok()?, *name)))
        .filter(|place| !folders.contains(place))
        .collect();
    folders.extend(actual);
    Ok(folders)
}

/// Let Cargo build for these targets without the names of our folders, and with more flags.
/// Whatever the caller asks for stays.
fn compile_for(cargo: &mut Command, targets: &[&str], more: &[&str]) -> Result {
    let mut flags: Vec<_> = more.iter().map(|flag| (*flag).to_owned()).collect();
    for (folder, name) in hidden_folders()? {
        flags.push(format!("--remap-path-prefix={}={name}", folder.display()));
    }
    // Cargo prefers environment flags over configuration. Use the same
    // precedence and preserve spaces in paths via the encoded form.
    let supplied = env::var_os("CARGO_ENCODED_RUSTFLAGS").or_else(|| {
        env::var_os("RUSTFLAGS").map(|raw| {
            raw.to_string_lossy()
                .split(' ')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\x1f")
                .into()
        })
    });
    for target in targets {
        cargo.args(["--target", target]);
    }
    if let Some(mut encoded) = supplied {
        if !encoded.is_empty() {
            encoded.push("\x1f");
        }
        encoded.push(flags.join("\x1f"));
        cargo.env("CARGO_ENCODED_RUSTFLAGS", encoded);
        return Ok(());
    }
    let flags = serde_json::to_string(&flags)?;
    for target in targets {
        cargo.args(["--config", &format!("target.{target}.rustflags={flags}")]);
    }
    Ok(())
}

fn wasm_build(package: &str) -> Result<Command> {
    let mut cargo = command("cargo");
    cargo.args(["build", "--locked", "-p", package, "--profile", "web"]);
    // Decodes pictures up to a quarter faster. A browser that can show them has it:
    // Chrome, Firefox and Safari got VideoFrame with it or later.
    let more: &[&str] = match package {
        "xvp-web-decoders" => &["-Ctarget-feature=+simd128"],
        _ => &[],
    };
    compile_for(&mut cargo, &["wasm32-unknown-unknown"], more)?;
    Ok(cargo)
}

fn bindings() -> Result {
    let modules = [
        ("xvp", "xvp-web"),
        ("files", "xvp-web-files"),
        ("decoders", "xvp-web-decoders"),
        ("downloads", "xvp-web-downloads"),
    ];
    for (_, package) in modules {
        execute(&mut wasm_build(package)?)?;
    }
    let target = env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
    let built = Path::new(&target).join("wasm32-unknown-unknown/web");
    for (name, package) in modules {
        execute(
            command("wasm-bindgen")
                .args([
                    "--target",
                    "web",
                    "--out-dir",
                    "packages/xvp-web/generated",
                    "--out-name",
                    name,
                    // Function names are a third of a module and unused at runtime.
                    "--remove-name-section",
                    "--remove-producers-section",
                ])
                .arg(built.join(package.replace('-', "_")).with_extension("wasm")),
        )?;
    }
    Ok(())
}

// Emscripten needs its SDK environment and the same configure/link recipes
// shipped with the relinkable codec sources.
fn codecs() -> Result {
    run("bash", &["script/build-codecs.sh"])
}

fn wasm() -> Result {
    bindings()?;
    codecs()
}

fn style(write: bool) -> Result {
    let mut rust = command("cargo");
    rust.args(["fmt", "--all"]);
    let mut clang = command("clang-format");
    if write {
        clang.arg("-i");
    } else {
        rust.arg("--check");
        clang.args(["--dry-run", "--Werror"]);
    }
    execute(&mut rust)?;
    let c = execute(clang.args([
        "codecs/av2.c",
        "codecs/dovi.c",
        "codecs/ivf.c",
        "codecs/midi.c",
        "codecs/worker.c",
        "lab/apple/apple-metadata.c",
        "lab/apple/apple-pictures.c",
        "lab/web/browser-usage.c",
        "crates/xvp-android/ffmpeg/xvp_ffmpeg.c",
        "crates/xvp-android/ffmpeg/xvp_ffmpeg.h",
        "crates/xvp-apple/decoder.c",
        "crates/xvp-apple/include/XVPBridge.h",
        "xtask/src/apple/relink.c",
    ]));
    // Restrict writes to maintained sources. Generated bindings
    // and downloaded dependencies must remain untouched.
    let rest = run(
        "prettier",
        &[
            if write { "--write" } else { "--check" },
            ".prettierrc",
            ".oxlintrc.json",
            "package.json",
            "tsconfig.json",
            "playwright.config.mjs",
            "README.md",
            "ARCHITECTURE.md",
            "AGENTS.md",
            "packages/xvp-apple/README.md",
            "packages/xvp-apple/docs/*.md",
            "packages/xvp-android/README.md",
            "packages/xvp-android/docs/*.md",
            "docs/*.md",
            "packages/xvp-web/*.{json,md}",
            "packages/xvp-web/docs/*.md",
            "apps/README.md",
            "apps/*/README.md",
            "SECURITY.md",
            "CODE_OF_CONDUCT.md",
            ".github/**/*.{md,yml}",
            "**/CONTRIBUTING.md",
            "codecs/*.{md,sh}",
            "script/*.{mjs,sh}",
            "script/reference/*.{json,mjs}",
            "packages/xvp-web/src/**/*.{css,md,ts}",
            "apps/{web,xvp-app}/*.{css,html,mjs,ts}",
            "apps/site/*.{js,json,jsonc,md,mjs}",
            "apps/site/{bench,content,data,lib,pages,scripts,src,styles}/**/*.{css,html,js,json,md,mjs}",
            // Its inline drawings are laid out by hand. Prettier would give each shape many lines.
            "!apps/site/content/articles/how-video-works.html",
            "{packages/xvp-web/{tests,scripts},apps/xvp-app/tests}/*.mjs",
            "packages/xvp-web/public/codec-notice.html",
            "lab/**/*.{css,html,js,md,mjs}",
        ],
    );
    if is_missing(&rest) {
        return Err("prettier is missing, so only Rust was looked at. Run npm ci".into());
    }
    rest?;
    if is_missing(&c) {
        println!("Nobody looked at the C code: clang-format is missing. Run npm ci");
        return Ok(());
    }
    c
}

/// Whether a program did not run because this computer does not have it.
fn is_missing(run: &Result) -> bool {
    let error = run.as_ref().err().and_then(|error| error.downcast_ref());
    error.is_some_and(|error: &io::Error| error.kind() == io::ErrorKind::NotFound)
}

fn lint() -> Result {
    style(false)?;
    run(
        "cargo",
        &[
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    let flags = env::var("RUSTDOCFLAGS").unwrap_or_default();
    execute(
        command("cargo")
            .args(["doc", "--locked", "--workspace", "--no-deps"])
            .env("RUSTDOCFLAGS", format!("{flags} -Dwarnings -Dmissing-docs")),
    )?;
    run(
        "oxlint",
        &[
            "--deny-warnings",
            "packages/xvp-web/src",
            "apps/web",
            "apps/xvp-app",
            "apps/site",
            "packages/xvp-web/scripts",
            "packages/xvp-web/tests",
            "lab",
            "script",
            "playwright.config.mjs",
        ],
    )?;
    bindings()?;
    run("tsc", &["--noEmit"])
}

// Vite serves the same sample URLs in development and production. Keep
// the canonical film outside the web package for native clients and the lab.
fn player_assets() -> Result {
    let icons: serde_json::Value =
        serde_json::from_slice(&fs::read("node_modules/lucide/package.json")?)?;
    let version = icons["version"].as_str().ok_or("Missing Lucide version")?;
    let license = fs::read_to_string("node_modules/lucide/LICENSE")?;
    let rust = package::notices("xvp-web", "wasm32-unknown-unknown")?;
    fs::write(
        "packages/xvp-web/public/THIRD-PARTY-NOTICES.txt",
        format!(
            "{}\n\nlucide {version}\n\n{license}\n\n{rust}",
            fs::read_to_string("LICENSE")?
        ),
    )?;
    fs::copy(
        "samples/night-signal.mp4",
        "packages/xvp-web/public/night-signal.mp4",
    )?;
    Ok(())
}

fn bundle() -> Result {
    player_assets()?;
    run("vite", &["build", "apps/web"])
}

fn build() -> Result {
    wasm()?;
    run("tsc", &["--noEmit"])?;
    bundle()
}

fn suites(dir: &str, suffix: &str) -> Result<Vec<String>> {
    let mut suites = Vec::new();
    for file in fs::read_dir(dir)? {
        let file = file?;
        if file.file_type()?.is_file() && file.file_name().to_string_lossy().ends_with(suffix) {
            suites.push(file.path().to_string_lossy().into_owned());
        }
    }
    if suites.is_empty() {
        return Err(format!("No {suffix} suites in {dir}").into());
    }
    suites.sort();
    Ok(suites)
}

fn test() -> Result {
    lint()?;
    run("cargo", &["test", "--locked", "--workspace"])?;
    codecs()?;
    bundle()?;
    let tests = "packages/xvp-web/tests";
    execute(
        command("node")
            .args(["--test", "--test-timeout=60000"])
            .args(suites(tests, ".test.mjs")?),
    )?;
    // Give each browser suite a fresh Chrome process on macOS.
    for suite in suites(tests, ".spec.mjs")? {
        run("playwright", &["test", &suite])?;
    }
    Ok(())
}

/// The parts of the lab. Each has tests of its own.
const LAB: [&str; 5] = ["android/compare", "apple", "compare", "shared", "web"];

fn lab_test() -> Result {
    run("cargo", &["test", "--locked", "-p", "xvp-lab"])?;
    build()?;
    let mut tests = Vec::new();
    for area in LAB {
        tests.extend(suites(&format!("lab/{area}"), ".test.mjs")?);
    }
    execute(
        command("node")
            .args(["--test", "--test-concurrency=1"])
            .args(tests),
    )
}

fn main() -> Result {
    env::set_current_dir(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace"),
    )?;
    if env::var_os(android::LINK).is_some() {
        return android::link();
    }
    let mut args = env::args().skip(1);
    let task = args.next().unwrap_or_else(|| "help".into());
    if task == "check" {
        return check::check(&args.collect::<Vec<_>>());
    }
    if task == "reference" {
        return check::reference(&args.collect::<Vec<_>>());
    }
    if task == "android" || task == "android-ffmpeg" {
        let build = if task == "android" {
            android::build
        } else {
            android::ffmpeg::build
        };
        return match &*args.collect::<Vec<_>>() {
            [] => build(None),
            [option, output] if option == "--out" => build(Some(output)),
            _ => Err(format!("Usage: cargo xtask {task} [--out FOLDER]").into()),
        };
    }
    if let Some(extra) = args.next() {
        return Err(format!("Unexpected argument {extra}").into());
    }
    match task.as_str() {
        "tvos-check" => apple::check_television(),
        "tvos-api" => apple::check_television_api(),
        "tvos-relink" => apple::check_television_relink(),
        "tvos-sim-check" => apple::check_television_simulator(false),
        "tvos-sanitize" => apple::check_television_simulator(true),
        "android-check" => android::check(),
        "android-pack" => android::pack(),
        "tvos" => apple::television(),
        "apple" => apple::all(),
        "apple-pack" => apple::pack(),
        "macos" => apple::desktop(),
        "macos-relink" => apple::macos::check_relink(),
        "macos-api" => apple::macos::check_api(),
        "macos-check" => apple::macos::check(),
        "macos-app" => apple::macos::app(),
        "macos-pack" => apple::macos::pack(),
        "macos-sanitize" => apple::macos::sanitize(),
        "ios" => apple::ios(),
        "ios-relink" => apple::check_relink(),
        "ios-check" => apple::check_ios(),
        "ios-api" => apple::check_api(),
        "ios-sim-check" => apple::check_phone_simulator(false),
        "ios-sanitize" => apple::check_phone_simulator(true),
        "bindings" => bindings(),
        "wasm" => wasm(),
        "prepare-web" => {
            wasm()?;
            player_assets()
        }
        "build" => build(),
        "bundle" => bundle(),
        "borders" => check::borders(),
        "format" => style(true),
        "check-style" => style(false),
        "lint" => lint(),
        "test" => test(),
        "lab-test" => lab_test(),
        "prove" => prove::prove(),
        "plant" => prove::check_planted(),
        "same" => same::same(),
        "bench-streams" => {
            bindings()?;
            run("node", &["packages/xvp-web/scripts/bench-streams.mjs"])
        }
        "pack" => {
            wasm()?;
            package::pack()
        }
        "test-package" => {
            wasm()?;
            package::pack()?;
            run("node", &["packages/xvp-web/tests/test-package.mjs"])
        }
        "help" | "--help" | "-h" => {
            println!(
                "cargo xtask check [{}]\nWithout an area, check those that differ from the main branch.\n",
                check::AREAS.join("|")
            );
            println!(
                "cargo xtask <borders|android|android-check|android-ffmpeg|android-pack|apple|apple-pack|tvos|tvos-check|tvos-api|tvos-relink|tvos-sim-check|tvos-sanitize|macos|macos-check|macos-api|macos-relink|macos-app|macos-pack|macos-sanitize|ios|ios-check|ios-sim-check|ios-relink|ios-api|ios-sanitize|bindings|wasm|prepare-web|build|bundle|format|check-style|lint|test|lab-test|prove|plant|same|bench-streams|pack|test-package>"
            );
            Ok(())
        }
        _ => Err(format!("Unknown task {task}. Run cargo xtask help.").into()),
    }
}
