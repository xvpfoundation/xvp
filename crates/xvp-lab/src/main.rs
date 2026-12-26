//! Native Playback Lab tools. The browser build has no dependency on this crate.

mod compare;
mod fixtures;
mod hammer;
mod matrix;
mod probe;
mod report;
mod sustained;
mod sync;
mod verify;

use compare::Limits;
use std::ffi::OsString;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::process::ExitCode;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<ExitCode> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, seed, steps] if cmd == "hammer" => {
            let summary = hammer::run(
                seed.to_string_lossy().parse()?,
                steps.to_string_lossy().parse()?,
            )?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
            Ok(ExitCode::SUCCESS)
        }
        [cmd, dir] if cmd == "generate" => {
            fixtures::generate(Path::new(dir))?;
            Ok(ExitCode::SUCCESS)
        }
        [cmd, dir] if cmd == "verify" => {
            verify::verify(Path::new(dir))?;
            Ok(ExitCode::SUCCESS)
        }
        [cmd, dir] if cmd == "sustained-clip" => {
            sustained::generate(Path::new(dir))?;
            Ok(ExitCode::SUCCESS)
        }
        [cmd, dir] if cmd == "sync-hd-clip" => {
            sync::generate_hd(Path::new(dir))?;
            Ok(ExitCode::SUCCESS)
        }
        [cmd, dir, seconds] if cmd == "sync-clip" => {
            sync::generate(Path::new(dir), seconds.to_string_lossy().parse()?)?;
            Ok(ExitCode::SUCCESS)
        }
        [cmd, seconds, delay] if cmd == "sync-check" => {
            let markers = serde_json::from_reader(std::io::stdin().lock())?;
            let result = sync::evaluate(
                markers,
                seconds.to_string_lossy().parse()?,
                delay.to_string_lossy().parse()?,
            )?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            Ok(if result.passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        [cmd, args @ ..] if cmd == "compare" => compare_reports(args),
        _ => Err(concat!(
            "Usage: xvp-lab hammer <seed> <steps> | generate <new directory> | verify <directory> | ",
            "sustained-clip <new directory> | sync-clip <new directory> <seconds> | ",
            "sync-hd-clip <new directory> | sync-check <seconds> <delay-ms> | ",
            "compare <baseline.json> <candidate.json> [budgets]"
        )
        .into()),
    }
}

fn compare_reports(args: &[OsString]) -> Result<ExitCode> {
    let mut paths = Vec::new();
    let mut limits = Limits::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let Some(option) = arg.to_str().filter(|s| s.starts_with("--")) else {
            paths.push(arg);
            continue;
        };
        let (key, value) = match option.split_once('=') {
            Some(pair) => pair,
            None => (
                option,
                args.next()
                    .and_then(|v| v.to_str())
                    .ok_or("Missing budget")?,
            ),
        };
        let target = match key {
            "--motion-gap-ms" => &mut limits.motion_gap_ms,
            "--sound-gap-ms" => &mut limits.sound_gap_ms,
            "--buffering-events" => &mut limits.buffering_events,
            "--first-frame" => &mut limits.first_frame_ms,
            "--ready" => &mut limits.ready_ms,
            "--seek" => &mut limits.seek_ms,
            "--drop-percent" => &mut limits.drop_percent,
            _ => return Err(format!("Unknown option {key}").into()),
        };
        *target = Some(value.parse()?);
    }
    let [before, after] = paths.as_slice() else {
        return Err("Supply baseline.json and candidate.json".into());
    };
    let load = |path: &OsString| -> Result<report::Report> {
        Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
    };
    let comparison = compare::compare(&load(before)?, &load(after)?, &limits)?;
    println!("{}", serde_json::to_string_pretty(&comparison)?);
    Ok(if comparison.regressions.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
