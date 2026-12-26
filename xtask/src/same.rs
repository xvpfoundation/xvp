//! Check that the engine decides the same on every platform.
//!
//! `same` plays random sessions with the simulator of the tests on this machine,
//! in the WebAssembly build of the web player, and on an iPhone simulator and an
//! Android device if they are there. Everything the engine asks for has to match.

use crate::{Result, command, execute, prove, wasm_build};
use serde::Serialize;
use std::{env, fs, path::Path, process::Command};

const FOLDER: &str = "target/lab";
const IPHONE: &str = "aarch64-apple-ios-sim";
/// The Android ABIs and the Rust targets for them.
const ANDROID: [(&str, &str); 2] = [
    ("arm64-v8a", "aarch64-linux-android"),
    ("x86_64", "x86_64-linux-android"),
];
const ON_DEVICE: &str = "/data/local/tmp/xvp-decisions";

#[derive(Serialize)]
struct Same {
    sessions: String,
    platforms: Vec<String>,
    /// What could not take part, and why.
    absent: Vec<String>,
}

/// What a program prints, or `None` if it is not there or fails.
fn ask(program: &str, args: &[&str]) -> Option<String> {
    let output = command(program).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    output.status.success().then_some(text)
}

/// The program that prints the decisions, for another target or this machine.
fn program(target: Option<&str>, linker: Option<&Path>) -> Result<String> {
    let mut cargo = command("cargo");
    cargo.args(["build", "--locked", "--release", "-p", "xvp-core"]);
    cargo.args(["--features", "lab", "--example", "decisions"]);
    cargo.args(["--target-dir", FOLDER]);
    let mut folder = FOLDER.to_owned();
    if let Some(target) = target {
        cargo.args(["--target", target]);
        folder += &format!("/{target}");
        if let Some(linker) = linker {
            let key = target.to_ascii_uppercase().replace('-', "_");
            cargo.env(format!("CARGO_TARGET_{key}_LINKER"), linker);
        }
    }
    execute(&mut cargo)?;
    let end = if target.is_none() {
        env::consts::EXE_SUFFIX
    } else {
        ""
    };
    Ok(format!("{folder}/release/examples/decisions{end}"))
}

fn printed(command: &mut Command) -> Result<String> {
    let output = command.output()?;
    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).into_owned();
        return Err(format!("{:?} failed: {reason}", command.get_program()).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn on_the_web(sessions: &str) -> Result<String> {
    execute(wasm_build("xvp-web")?.args(["--features", "xvp-web/lab", "--target-dir", FOLDER]))?;
    let module = format!("{FOLDER}/wasm32-unknown-unknown/web/xvp_web.wasm");
    let out = format!("{FOLDER}/node");
    let bindgen = ["--target", "nodejs", "--out-dir", &out, "--out-name", "xvp"];
    execute(command("wasm-bindgen").args(bindgen).arg(module))?;
    fs::write(format!("{out}/package.json"), r#"{"type":"commonjs"}"#)?;
    let script = format!(
        "const {{ decisions }} = require('./{out}/xvp.js')\n\
         for (let i = 0; i < {sessions}; i++) console.log(decisions(i))"
    );
    printed(command("node").args(["-e", &script]))
}

/// An iPhone simulator that is running, if there is one.
fn on_an_iphone(sessions: &str) -> Result<Option<String>> {
    let running = ask("xcrun", &["simctl", "list", "devices", "booted"]).unwrap_or_default();
    let mut words = running.lines().filter(|line| line.contains("iPhone"));
    let words = words.next().map(|line| line.split(['(', ')']));
    let Some(device) = words.and_then(|mut words| words.find(|word| word.len() == 36)) else {
        return Ok(None);
    };
    let program = fs::canonicalize(program(Some(IPHONE), None)?)?;
    let mut run = command("xcrun");
    run.args(["simctl", "spawn", device]).arg(program);
    printed(run.arg(sessions)).map(Some)
}

/// An Android device or emulator that is connected, if there is one.
fn on_android(sessions: &str) -> Result<Option<String>> {
    let Ok(sdk) = crate::android::sdk() else {
        return Ok(None);
    };
    let adb = sdk.join("platform-tools/adb");
    let adb = adb.to_str().ok_or("Invalid path of adb")?;
    let Some(abi) = ask(adb, &["shell", "getprop", "ro.product.cpu.abi"]) else {
        return Ok(None);
    };
    let known = ANDROID.iter().find(|(name, _)| *name == abi.trim());
    let (_, target) = known.ok_or(format!("Android: unknown processor {abi}"))?;
    let linker = crate::android::toolchain()?.join(format!("{target}26-clang"));
    let program = program(Some(target), Some(&linker))?;
    printed(command(adb).args(["push", &program, ON_DEVICE]))?;
    printed(command(adb).args(["shell", ON_DEVICE, sessions])).map(Some)
}

pub fn same() -> Result {
    let sessions = prove::amount("XVP_SESSIONS", 1_500);
    let here = printed(command(&program(None, None)?).arg(&sessions))?;
    let expected: Vec<_> = here.lines().collect();
    if expected.len().to_string() != sessions {
        return Err("This machine did not finish every session".into());
    }
    let mut report = Same {
        sessions: sessions.clone(),
        platforms: vec![format!("{} {}", env::consts::OS, env::consts::ARCH)],
        absent: Vec::new(),
    };
    let others = [
        ("web", on_the_web(&sessions).map(Some)?),
        ("iPhone simulator", on_an_iphone(&sessions)?),
        ("Android", on_android(&sessions)?),
    ];
    for (name, decisions) in others {
        let Some(decisions) = decisions else {
            println!("{name}: left out, there is no running device or no SDK for it");
            report.absent.push(name.to_owned());
            continue;
        };
        let other: Vec<_> = decisions.lines().map(str::trim).collect();
        let differs = expected.iter().zip(&other).position(|(a, b)| a != b);
        if let Some(number) = differs {
            return Err(format!("{name} decides differently in session {number}").into());
        }
        if other.len() != expected.len() {
            return Err(format!("{name} did not finish every session").into());
        }
        println!("{name}: the same in {sessions} sessions");
        report.platforms.push(name.to_owned());
    }
    prove::report("same.json", &report)
}
