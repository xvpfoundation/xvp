//! One check for each area of the repository, and the borders between them.
use super::{
    Result, android, apple, bindings, bundle, command, execute, lab_test, package, run, suites,
    wasm,
};
use std::{fs, path::Path, process::Command};

pub(super) const AREAS: [&str; 6] = ["core", "web", "apple", "android", "lab", "site"];

/// Files that may not mention some paths or names, and the exceptions.
struct Border {
    files: &'static [&'static str],
    kinds: &'static [&'static str],
    forbidden: &'static [&'static str],
    allowed: &'static [&'static str],
    reason: &'static str,
}

const BORDERS: &[Border] = &[
    Border {
        files: &["apps/web", "apps/xvp-app"],
        kinds: &["ts", "html", "css"],
        forbidden: &["packages/", "crates/", "lab/", "../site/"],
        // They share one font file with the site until it moves out.
        allowed: &["../site/src/fonts/mona-sans.woff2"],
        reason: "The web players use only the public SDK. Import from 'xvp-web', and add what is missing to packages/xvp-web/src/sdk.ts.",
    },
    Border {
        files: &["apps/ios", "apps/macos", "apps/tvos"],
        kinds: &["swift"],
        forbidden: &[
            "@testable import XVP\n",
            "import XVPBridge",
            "xvp_apple_v1_",
        ],
        allowed: &[],
        reason: "The Apple players use only the public API of the XVP module.",
    },
    Border {
        files: &["apps/android"],
        kinds: &["kt", "kts", "xml"],
        forbidden: &["InternalXvpApi", "../packages/", "../crates/", "../lab/"],
        allowed: &[],
        reason: "The Android player uses only the public API of the SDK.",
    },
    Border {
        files: &["packages/xvp-web/src", "packages/xvp-apple/Sources"],
        kinds: &["ts", "swift"],
        forbidden: &["../apps/", "../lab/", "../site/"],
        allowed: &[],
        reason: "An SDK never depends on an app or the lab.",
    },
    Border {
        files: &["packages/xvp-android"],
        kinds: &["kt", "kts", "xml", "pro"],
        forbidden: &["../apps/", "../lab/", "../site/"],
        // One build makes the SDK and the player.
        allowed: &["project(\":player\").projectDir = file(\"../../apps/android\")"],
        reason: "An SDK never depends on an app or the lab.",
    },
    Border {
        files: &["crates/xvp-core"],
        kinds: &["toml"],
        forbidden: &["path = \"../"],
        allowed: &[],
        reason: "The engine depends on no other crate of the workspace.",
    },
    Border {
        files: &["crates"],
        kinds: &["toml"],
        forbidden: &["\"rlib\""],
        allowed: &[],
        reason: "Cargo leaves out link-time optimization for a library that is also an rlib, and says nothing. The web modules get an eighth larger by it.",
    },
    Border {
        files: &["crates"],
        kinds: &["rs"],
        forbidden: &["../packages/", "../apps/", "../lab/"],
        allowed: &[],
        reason: "Rust code reads shared clips from testdata/ and nothing from the packages, apps or lab.",
    },
];

fn visit(path: &Path, act: &mut impl FnMut(&Path) -> Result) -> Result {
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name();
            // Build products and links lead out of the sources.
            let skipped = ["node_modules", "build", "target", "generated"];
            let name = name.to_string_lossy();
            if !entry.file_type()?.is_symlink()
                && !name.starts_with('.')
                && !skipped.contains(&name.as_ref())
            {
                visit(&entry.path(), act)?;
            }
        }
        return Ok(());
    }
    act(path)
}

fn crossings(text: &str, border: &Border) -> Vec<usize> {
    text.split_inclusive('\n')
        .enumerate()
        .filter(|(_, line)| {
            // A name that ends its line can have a comment after it.
            let code = line.split(" //").next().unwrap_or_default();
            let mut line = code.trim_end().to_owned() + "\n";
            for allowed in border.allowed {
                line = line.replace(allowed, "");
            }
            border.forbidden.iter().any(|name| line.contains(name))
        })
        .map(|(index, _)| index + 1)
        .collect()
}

/// Refuse imports that cross from one area into the insides of another.
pub(super) fn borders() -> Result {
    let mut found = Vec::new();
    for border in BORDERS {
        for root in border.files {
            visit(Path::new(root), &mut |file| {
                let kind = file.extension().and_then(|kind| kind.to_str());
                if kind.is_some_and(|kind| border.kinds.contains(&kind)) {
                    for line in crossings(&fs::read_to_string(file)?, border) {
                        found.push(format!("{}:{line}: {}", file.display(), border.reason));
                    }
                }
                Ok(())
            })?;
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    Err(format!("Imports cross a border:\n{}", found.join("\n")).into())
}

fn node_tests(dirs: &[&str]) -> Result {
    let mut tests = Vec::new();
    for dir in dirs {
        tests.extend(suites(dir, ".test.mjs")?);
    }
    execute(
        command("node")
            .args(["--test", "--test-timeout=60000"])
            .args(tests),
    )
}

fn rust(packages: &[&str]) -> Result {
    let named = packages.iter().flat_map(|name| ["-p", name]);
    execute(
        command("cargo")
            .args(["test", "--locked"])
            .args(named.clone()),
    )?;
    execute(
        command("cargo")
            .args(["clippy", "--locked", "--all-targets"])
            .args(named)
            .args(["--", "-D", "warnings"]),
    )
}

/// Read the public API of the SDKs out of the code, for the reference on the website.
pub(super) fn reference(words: &[String]) -> Result {
    // It needs the API of the TypeScript compiler, which version 7 does not have yet.
    if !Path::new("script/reference/node_modules/typescript").exists() {
        run(
            "npm",
            &["ci", "--prefix", "script/reference", "--ignore-scripts"],
        )?;
    }
    execute(
        command("node")
            .arg("script/reference/reference.mjs")
            .args(words),
    )
}

/// Fail if the reference differs from the code, or if something public has no documentation.
fn check_reference(sdk: &str) -> Result {
    reference(&[sdk.into(), "--check".into()])
}

fn area(name: &str) -> Result {
    match name {
        "core" => rust(&[
            "xvp-core",
            "xvp-native",
            "xvp-sound",
            "xvp-picture",
            "xvp-cipher",
            "xtask",
        ]),
        "web" => {
            rust(&[
                "xvp-web",
                "xvp-web-files",
                "xvp-web-decoders",
                "xvp-web-downloads",
            ])?;
            bindings()?;
            run("tsc", &["--noEmit"])?;
            check_reference("web")?;
            run(
                "oxlint",
                &[
                    "--deny-warnings",
                    "packages/xvp-web/src",
                    "packages/xvp-web/tests",
                    "apps/web",
                    "apps/xvp-app",
                ],
            )?;
            bundle()?;
            run("vite", &["build", "apps/xvp-app"])?;
            node_tests(&["packages/xvp-web/tests", "apps/xvp-app/tests"])?;
            run(
                "playwright",
                &["test", "element.spec.mjs", "showcase.spec.mjs"],
            )
        }
        "apple" => {
            rust(&["xvp-apple"])?;
            node_tests(&["lab/apple"])?;
            if cfg!(target_os = "macos") {
                check_reference("apple")?;
                apple::macos::check()?;
                println!(
                    "Did not build the iOS and tvOS players: cargo xtask ios-check, tvos-check"
                );
                return Ok(());
            }
            println!("Skipped the Swift tests, which need macOS.");
            Ok(())
        }
        "android" => {
            rust(&["xvp-android", "xvp-android-library"])?;
            node_tests(&["lab/android/compare"])?;
            check_reference("android")?;
            android::check()
        }
        "lab" => lab_test(),
        "site" => {
            // The homepage plays with the packed SDK.
            wasm()?;
            package::pack()?;
            execute(
                command("npm")
                    .args(["run", "check"])
                    .current_dir("apps/site"),
            )
        }
        _ => Err(format!("Unknown area {name}. Choose from {}.", AREAS.join(", ")).into()),
    }
}

/// Check the named areas, or those that differ from the main branch.
pub(super) fn check(names: &[String]) -> Result {
    let mut names = names.to_vec();
    if names.is_empty() {
        let output = Command::new("node").arg("script/affected.mjs").output()?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
        }
        let text = String::from_utf8(output.stdout)?;
        names = text.split_whitespace().map(Into::into).collect();
        // Whoever changes the engine for another platform may not have the tools of Android.
        if let Err(error) = android::sdk()
            && names.iter().any(|name| name == "android")
        {
            println!("Does not check Android here. {error}");
            names.retain(|name| name != "android");
        }
        println!(
            "Affected areas: {}",
            if names.is_empty() {
                "none".into()
            } else {
                names.join(" ")
            }
        );
    }
    if let Some(name) = names.iter().find(|name| !AREAS.contains(&name.as_str())) {
        return area(name);
    }
    borders()?;
    super::style(false)?;
    run(
        "node",
        &[
            "--test",
            "lab/shared/docs.test.mjs",
            "script/affected.test.mjs",
            "script/size.test.mjs",
        ],
    )?;
    for name in &names {
        println!("\nChecking {name}");
        area(name)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::LAB;
    use super::*;

    #[test]
    fn a_border_names_the_line_that_crosses_it() {
        let player = &BORDERS[0];
        let text = "import { createPlayer } from 'xvp-web'\nimport { Player } from '../../packages/xvp-web/src/player'\n";
        assert_eq!(crossings(text, player), [2]);
        assert!(crossings("href=\"../site/src/fonts/mona-sans.woff2\"\n", player).is_empty());
        let apple = &BORDERS[1];
        assert!(crossings("import XVP\n@testable import XVPMac\n", apple).is_empty());
        for line in ["@testable import XVP\n", "@testable import XVP // why"] {
            assert_eq!(crossings(line, apple), [1]);
        }
        let android = &BORDERS[2];
        let text = "import com.xvpfoundation.xvp.InternalXvpApi\nimport com.xvpfoundation.xvp.XvpPlayer\nfiles.from(\"../../samples/night-signal.mp4\")\n";
        assert_eq!(crossings(text, android), [1]);
        let sdk = &BORDERS[4];
        let text = "project(\":player\").projectDir = file(\"../../apps/android\")\nassets.directories += \"../../../apps/android/src\"\n";
        assert_eq!(crossings(text, sdk), [2]);
        let library = &BORDERS[6];
        let text = "[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n";
        assert_eq!(crossings(text, library), [2]);
    }

    #[test]
    fn every_border_guards_files_that_exist() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for file in BORDERS.iter().flat_map(|border| border.files) {
            assert!(root.join(file).exists(), "{file}");
        }
        assert_eq!(
            LAB.iter()
                .filter(|name| root.join("lab").join(name).is_dir())
                .count(),
            LAB.len()
        );
    }
}
