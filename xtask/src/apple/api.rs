//! Compare declarations from the compiled Swift module, avoiding SDK paths,
//! compiler-specific symbol hashes and inherited protocol implementations.
use super::{Result, command, execute};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Deserialize)]
struct Graph {
    symbols: Vec<Symbol>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Symbol {
    path_components: Vec<String>,
    declaration_fragments: Option<Vec<Fragment>>,
    identifier: Identifier,
}

#[derive(Deserialize)]
struct Identifier {
    precise: String,
}

#[derive(Deserialize)]
struct Fragment {
    spelling: String,
}

pub(super) fn compare() -> Result {
    compare_module(
        "aarch64-apple-ios",
        Path::new("target/ios-api"),
        "target/ios-release/Build/Products/Release-iphoneos",
        Path::new("packages/xvp-apple/public-api.txt"),
    )
}

pub(super) fn macos() -> Result {
    compare_module(
        super::desktop_target()?,
        Path::new("target/macos-api"),
        "apps/macos/.build/release",
        Path::new("packages/xvp-apple/public-api-macos.txt"),
    )
}

pub(super) fn television() -> Result {
    compare_module(
        "aarch64-apple-tvos",
        Path::new("target/tvos-api"),
        "target/tvos-app/Build/Products/Release-appletvos",
        Path::new("packages/xvp-apple/public-api-tvos.txt"),
    )
}

fn compare_module(platform: &str, folder: &Path, product: &str, baseline: &Path) -> Result {
    fs::create_dir_all(folder)?;
    inventory(folder, platform)?;
    super::codecs::notices()?;
    let (sdk_name, target) = super::codecs::toolchain(platform)?;
    let sdk = command("xcrun")
        .args(["--sdk", sdk_name, "--show-sdk-path"])
        .output()?;
    if !sdk.status.success() {
        return Err(format!("Could not locate the {sdk_name} SDK").into());
    }
    execute(
        command("xcrun")
            .args([
                "swift-symbolgraph-extract",
                "-module-name",
                "XVP",
                "-target",
                &target,
                "-sdk",
                std::str::from_utf8(&sdk.stdout)?.trim(),
                "-I",
                product,
                "-I",
                &format!("{product}/Modules"),
                "-I",
                "crates/xvp-apple/include",
                "-minimum-access-level",
                "public",
                "-output-dir",
            ])
            .arg(folder),
    )?;
    let graph: Graph = serde_json::from_slice(&fs::read(folder.join("XVP.symbols.json"))?)?;
    let mut lines = BTreeSet::new();
    for symbol in graph.symbols {
        // Swift identifiers begin with the length-prefixed defining module.
        // Inherited View methods are declared by SwiftUI and change across SDKs.
        if !symbol.identifier.precise.starts_with("s:3XVP") {
            continue;
        }
        let Some(fragments) = symbol.declaration_fragments else {
            continue;
        };
        let declaration: String = fragments.into_iter().map(|f| f.spelling).collect();
        let name = symbol.path_components.join(".");
        lines.insert(format!("{name}    {declaration}\n"));
    }
    if lines.is_empty() {
        return Err("No public XVP declarations found".into());
    }
    let snapshot = lines.into_iter().collect::<String>();
    fs::write(folder.join("public-api.txt"), &snapshot)?;
    if fs::read_to_string(baseline).as_deref().ok() != Some(&snapshot) {
        return Err(format!(
            "Review the Swift API changes in {}/public-api.txt against {}",
            folder.display(),
            baseline.display()
        )
        .into());
    }
    Ok(())
}

/// A local review aid including build dependencies. Cargo package labels
/// do not include the externally compiled codec and subtitle libraries.
fn inventory(folder: &Path, platform: &str) -> Result {
    let tree = command("cargo")
        .args([
            "tree",
            "--locked",
            "--target",
            platform,
            "-p",
            "xvp-apple",
            "--prefix",
            "none",
            "--edges",
            "normal,build",
            "--format",
            "{p}\t{l}",
        ])
        .output()?;
    if !tree.status.success() {
        return Err(format!("Unable to inventory {platform} dependencies").into());
    }
    let mut rows = BTreeSet::new();
    for line in std::str::from_utf8(&tree.stdout)?.lines() {
        let line = line.strip_suffix(" (*)").unwrap_or(line);
        let (package, license) = line.split_once('\t').ok_or("unexpected dependency line")?;
        let label = package
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ");
        let declared = if license.is_empty() {
            "unspecified"
        } else {
            license
        };
        rows.insert(format!("{label}\t{declared}\n"));
    }
    fs::write(
        folder.join("rust-dependencies.txt"),
        rows.into_iter().collect::<String>(),
    )?;
    Ok(())
}
