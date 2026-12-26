//! Try to break the shared engine, and then check that breaking it is noticed.
//!
//! `prove` runs far more random sessions and damaged inputs than the usual tests.
//! `plant` makes one mistake at a time in a copy of the repository and expects a
//! test to fail. Both leave a report in `.lab/proof`.

use crate::{Result, command, execute};
use serde::Serialize;
use std::{
    collections::VecDeque,
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

const REPORT: &str = ".lab/proof";
const PLANTED: &str = "xtask/planted.txt";
/// A mistake that keeps a test from ending counts as noticed after this.
const PATIENCE: Duration = Duration::from_secs(240);

/// How many of something to try, unless the environment asks for another number.
pub fn amount(name: &str, usual: u32) -> String {
    env::var(name).unwrap_or_else(|_| usual.to_string())
}

pub fn report(name: &str, report: &impl Serialize) -> Result {
    fs::create_dir_all(REPORT)?;
    let path = Path::new(REPORT).join(name);
    fs::write(&path, serde_json::to_string_pretty(report)? + "\n")?;
    println!("Report: {}", path.display());
    Ok(())
}

#[derive(Serialize)]
struct Proof {
    sessions: String,
    inputs: String,
    seconds: u64,
}

/// Simulate long runs of random sessions and feed damaged data to every reader.
pub fn prove() -> Result {
    let begin = Instant::now();
    let (sessions, inputs) = (amount("XVP_SESSIONS", 10_000), amount("XVP_INPUTS", 20_000));
    let of = |package| ["test", "--locked", "--profile", "prove", "-p", package];
    let test = of("xvp-core");
    execute(command("cargo").args(test).args(["--no-run"]))?;
    execute(
        command("cargo")
            .args(test)
            .args(["--lib", "random_"])
            .env("XVP_SESSIONS", &sessions),
    )?;
    // Each of these decodes three short films, so a tenth takes about as long.
    let fewer = (inputs.parse::<u64>()? / 10).to_string();
    for (package, test, inputs) in [
        ("xvp-core", "damaged", &inputs),
        ("xvp-picture", "damaged", &fewer),
        ("xvp-picture", "damaged_mpeg2", &fewer),
        ("xvp-sound", "damaged", &inputs),
    ] {
        execute(
            command("cargo")
                .args(of(package))
                .args(["--test", test])
                .env("XVP_INPUTS", inputs),
        )?;
    }
    let seconds = begin.elapsed().as_secs();
    report(
        "random.json",
        &Proof {
            sessions,
            inputs,
            seconds,
        },
    )
}

/// One mistake.
#[derive(Clone, Debug, PartialEq)]
struct Bug {
    name: String,
    file: String,
    right: String,
    wrong: String,
}

fn read(list: &str) -> Result<Vec<Bug>> {
    let lines = list.lines().filter(|line| !line.starts_with('#'));
    let lines: Vec<_> = lines.collect();
    let entries = lines.split(|line| line.is_empty());
    let entries = entries.filter(|entry| !entry.is_empty());
    let bugs = entries.map(|entry| {
        let [name, file, right, wrong] = entry else {
            return Err(format!("{PLANTED}: {entry:?} is not a complete entry").into());
        };
        let after = |line: &str, mark: &str| {
            let rest = line.strip_prefix(mark).map(|rest| rest.trim().to_owned());
            rest.ok_or(format!(
                "{PLANTED}: {name}: a line should start with {mark}"
            ))
        };
        Ok(Bug {
            name: (*name).to_owned(),
            file: after(file, "@")?,
            right: after(right, "-")?,
            wrong: after(wrong, "+")?,
        })
    });
    bugs.collect()
}

/// Replace some code however it is wrapped. It has to be there exactly once.
fn plant(source: &str, bug: &Bug) -> std::result::Result<String, String> {
    let solid = |text: &str| -> Vec<(usize, char)> {
        text.char_indices()
            .filter(|(_, letter)| !letter.is_whitespace())
            .collect()
    };
    let (all, part) = (solid(source), solid(&bug.right));
    let same = |window: &&[(usize, char)]| window.iter().map(|w| w.1).eq(part.iter().map(|p| p.1));
    let mut found = all.windows(part.len().max(1)).filter(same);
    let (Some(place), None) = (found.next(), found.next()) else {
        return Err("the code it changes is not there exactly once".to_owned());
    };
    let (first, last) = (place[0].0, place[place.len() - 1]);
    let end = last.0 + last.1.len_utf8();
    Ok([&source[..first], &bug.wrong, &source[end..]].concat())
}

#[derive(Serialize)]
struct Outcome {
    bug: String,
    file: String,
    noticed: bool,
    by: Vec<String>,
}

/// Copy what Cargo needs, and leave files alone that did not change.
fn copy(files: &[String], to: &Path) -> Result {
    for file in files {
        let (from, to) = (Path::new(file), to.join(file));
        let Ok(new) = fs::read(from) else {
            continue; // Deleted but not committed yet, or a link to a folder that is copied itself.
        };
        if fs::read(&to).is_ok_and(|old| old == new) {
            continue;
        }
        fs::create_dir_all(to.parent().ok_or("a file without a folder")?)?;
        fs::write(&to, new)?;
    }
    Ok(())
}

/// The tests that should notice a mistake.
struct Tests {
    /// What Cargo tests, before and after the names of the tests.
    package: &'static [&'static str],
    names: &'static [&'static str],
    /// Random sessions show what only an odd moment does.
    long: bool,
}

const TESTS: [Tests; 4] = [
    Tests {
        package: &["-p", "xvp-core", "--lib"],
        names: &["adaptive::", "engine::", "history::", "stream::"],
        long: true,
    },
    Tests {
        package: &["-p", "xvp-core", "--lib"],
        names: &["file::", "media::", "speakers::", "transmux::"],
        long: false,
    },
    Tests {
        package: &["-p", "xvp-sound"],
        names: &[],
        long: false,
    },
    Tests {
        package: &["-p", "xvp-picture"],
        names: &[],
        long: false,
    },
];

/// The tests for a file, and where it is.
fn place(file: &str) -> (&'static Tests, PathBuf) {
    let crates = Path::new("crates");
    match file.split_once('/').unwrap_or((file, "")) {
        ("xvp-sound", file) => (&TESTS[2], crates.join("xvp-sound/src").join(file)),
        ("xvp-picture", file) => (&TESTS[3], crates.join("xvp-picture/src").join(file)),
        ("file" | "media.rs" | "speakers.rs" | "transmux", _) => {
            (&TESTS[1], crates.join("xvp-core/src").join(file))
        }
        _ => (&TESTS[0], crates.join("xvp-core/src").join(file)),
    }
}

/// End Cargo and the tests that it started. They would go on without it, forever if a
/// mistake made them.
fn stop(tests: &mut Child) -> Result {
    #[cfg(unix)]
    command("pkill")
        .args(["-KILL", "-P", &tests.id().to_string()])
        .status()?;
    tests.kill()?;
    tests.wait()?;
    Ok(())
}

/// Run tests in a copy. Returns the names of those that failed.
fn failures(folder: &Path, tests: &Tests, long: bool) -> Result<Vec<String>> {
    let (profile, names, sessions): (&[&str], _, _) = if long {
        (&["--profile", "prove"], &["random_"][..], "12000")
    } else {
        (&[], tests.names, "80")
    };
    let log = folder.join("log.txt");
    let out = fs::File::create(&log)?;
    let mut tests = command("cargo")
        .args(["test", "--locked"])
        .args(tests.package)
        .args(profile)
        .arg("--")
        .args(names)
        .env("XVP_SESSIONS", sessions)
        .current_dir(folder)
        .env("CARGO_TARGET_DIR", folder.join("target"))
        .stdin(Stdio::null())
        .stderr(out.try_clone()?)
        .stdout(out)
        .spawn()?;
    let begin = Instant::now();
    let status = loop {
        if let Some(status) = tests.try_wait()? {
            break status;
        }
        if begin.elapsed() > PATIENCE {
            stop(&mut tests)?;
            return Ok(vec!["it never ends".to_owned()]);
        }
        thread::sleep(Duration::from_millis(100));
    };
    let log = fs::read_to_string(log)?;
    let failed = log.lines().filter_map(|line| {
        let name = line.strip_prefix("test ")?.strip_suffix(" ... FAILED")?;
        Some(name.to_owned())
    });
    let failed: Vec<_> = failed.collect();
    if failed.is_empty() && !status.success() {
        let error = log.lines().find(|line| line.starts_with("error"));
        return Err(format!("it does not build: {}", error.unwrap_or_default()).into());
    }
    Ok(failed)
}

/// Make one mistake in a copy, run the tests there and put the copy right again.
fn try_one(folder: &Path, bug: &Bug) -> Result<Vec<String>> {
    let (tests, path) = place(&bug.file);
    let path = folder.join(path);
    let source = fs::read_to_string(&path)?;
    fs::write(&path, plant(&source, bug)?)?;
    let by = failures(folder, tests, false).and_then(|by| match &by[..] {
        [] if tests.long => failures(folder, tests, true),
        _ => Ok(by),
    });
    fs::write(&path, source)?;
    by
}

/// Every so many entries of a list, from one like `2/6`, so that several machines can
/// share the work.
fn share<T>(list: Vec<T>, part: &str) -> Result<Vec<T>> {
    let numbers = part.split_once('/').and_then(|(which, of)| {
        let (which, of): (usize, usize) = (which.parse().ok()?, of.parse().ok()?);
        (1..=of).contains(&which).then_some((which, of))
    });
    let (which, of) = numbers.ok_or(format!("XVP_PART={part} is not a part like 2/6"))?;
    Ok(list.into_iter().skip(which - 1).step_by(of).collect())
}

/// Make every mistake of the list and see whether a test notices.
pub fn check_planted() -> Result {
    let bugs = read(&fs::read_to_string(PLANTED)?)?;
    let only = env::var("XVP_BUG").unwrap_or_default();
    let bugs = bugs.into_iter();
    let bugs = bugs.filter(|b| b.name.contains(&only) || b.file.starts_with(&only));
    let part = env::var("XVP_PART").unwrap_or_else(|_| "1/1".to_owned());
    let bugs = VecDeque::from(share(bugs.collect(), &part)?);
    let total = bugs.len();
    let listed = command("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .args([
            "Cargo.toml",
            "Cargo.lock",
            "crates",
            "xtask",
            "codecs",
            "script",
        ])
        .args(["packages", "samples", "testdata"])
        .output()?;
    let files: Vec<_> = String::from_utf8(listed.stdout)?
        .lines()
        .map(str::to_owned)
        .collect();
    let cores = thread::available_parallelism()?.get();
    let (queue, outcomes) = (Mutex::new(bugs), Mutex::new(Vec::new()));
    let troubles = Mutex::new(Vec::new());
    let work = |worker: usize| -> std::result::Result<(), String> {
        let folder = PathBuf::from(format!("target/planted/{worker}"));
        let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
        copy(&files, &folder).map_err(|e| e.to_string())?;
        // Tests that fail anyway would notice every mistake.
        for tests in &TESTS {
            let before = failures(&folder, tests, false).map_err(|e| e.to_string())?;
            if !before.is_empty() {
                return Err(format!("Without a mistake these fail: {before:?}"));
            }
        }
        loop {
            let Some(bug) = queue.lock().expect("no worker panics").pop_front() else {
                return Ok(());
            };
            let by = match try_one(&folder, &bug) {
                Ok(by) => by,
                Err(error) => {
                    let trouble = format!("{}: {error}", bug.name);
                    troubles.lock().expect("no worker panics").push(trouble);
                    continue;
                }
            };
            println!(
                "{} {}",
                if by.is_empty() { "MISSED " } else { "noticed" },
                bug.name
            );
            outcomes.lock().expect("no worker panics").push(Outcome {
                bug: bug.name,
                file: bug.file,
                noticed: !by.is_empty(),
                by,
            });
        }
    };
    let stopped: Vec<_> = thread::scope(|scope| {
        let workers = (0..(cores / 3).clamp(1, 4)).map(|worker| scope.spawn(move || work(worker)));
        let workers: Vec<_> = workers.collect();
        let ends = workers
            .into_iter()
            .map(|w| w.join().expect("no worker panics"));
        ends.filter_map(std::result::Result::err).collect()
    });
    let mut troubles = troubles.into_inner()?;
    troubles.extend(stopped);
    let mut outcomes = outcomes.into_inner()?;
    outcomes.sort_by(|a, b| (a.noticed, &a.bug).cmp(&(b.noticed, &b.bug)));
    report("planted.json", &outcomes)?;
    if !troubles.is_empty() {
        return Err(troubles.join("\n").into());
    }
    let missed = outcomes.iter().filter(|outcome| !outcome.noticed).count();
    println!("{} of {total} mistakes noticed", total - missed);
    if missed > 0 {
        return Err(format!("No test notices {missed} mistakes").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bug(right: &str, wrong: &str) -> Bug {
        let [name, file] = ["it is wrong", "a.rs"].map(str::to_owned);
        let [right, wrong] = [right, wrong].map(str::to_owned);
        Bug {
            name,
            file,
            right,
            wrong,
        }
    }

    #[test]
    fn a_list_names_what_to_change() {
        let list = "# Notes\n\nit is wrong\n@ a.rs\n- a + b\n+ a - b\n\n";
        assert_eq!(read(list).unwrap(), [bug("a + b", "a - b")]);
        assert!(read("it is wrong\n@ a.rs\n- a + b\n").is_err());
        assert!(read("it is wrong\na.rs\n- a\n+ b\n").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn tests_that_never_end_stop_with_cargo() {
        use std::io::{BufRead, BufReader};
        let mut cargo = command("sh")
            .args(["-c", "sleep 300 & echo $!; wait"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut id = String::new();
        let mut out = BufReader::new(cargo.stdout.take().unwrap());
        out.read_line(&mut id).unwrap();
        stop(&mut cargo).unwrap();
        // The output closes once nobody can write to it any more.
        assert_eq!(out.read_line(&mut String::new()).unwrap(), 0);
        let alive = command("kill")
            .args(["-0", id.trim()])
            .stderr(Stdio::null())
            .status();
        assert!(!alive.unwrap().success());
    }

    #[test]
    fn the_parts_of_a_list_make_the_whole() {
        let list: Vec<_> = (0..10).collect();
        assert_eq!(share(list.clone(), "1/1").unwrap(), list);
        assert_eq!(share(list.clone(), "2/4").unwrap(), [1, 5, 9]);
        let parts = ["1/4", "2/4", "3/4", "4/4"];
        let mut all: Vec<_> = parts
            .iter()
            .flat_map(|part| share(list.clone(), part).unwrap())
            .collect();
        all.sort_unstable();
        assert_eq!(all, list);
        for wrong in ["", "3", "0/2", "3/2", "1/0", "a/b"] {
            assert!(share(list.clone(), wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_mistake_fits_however_the_code_is_wrapped() {
        let source = "let x = a\n    + b;\nlet y = c;";
        assert_eq!(
            plant(source, &bug("a + b;", "a;")).unwrap(),
            "let x = a;\nlet y = c;"
        );
        assert!(plant(source, &bug("let", "")).is_err());
        assert!(plant(source, &bug("z", "")).is_err());
    }

    #[test]
    fn every_listed_mistake_still_fits_the_code() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for bug in read(&fs::read_to_string(root.join(PLANTED)).unwrap()).unwrap() {
            let path = root.join(place(&bug.file).1);
            let source = fs::read_to_string(path).unwrap();
            assert!(plant(&source, &bug).is_ok(), "{}", bug.name);
        }
    }
}
