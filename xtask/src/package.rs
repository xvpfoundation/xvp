//! Assemble a standalone npm tarball without installing or publishing it.
use super::{Result, command, execute, run};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: BTreeSet<String>,
    resolve: Graph,
}

#[derive(Deserialize)]
struct Graph {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    dependencies: Vec<String>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    manifest_path: PathBuf,
}

// Follow the locked graph from the requested library crate. Include build-time
// crates that contribute generated code, excluding local lab and tool deps.
fn reachable(graph: &Graph, root: &str) -> Result<BTreeSet<String>> {
    let edges: BTreeMap<_, _> = graph
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), &n.dependencies))
        .collect();
    let mut visited = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if visited.insert(id.to_owned()) {
            let deps = edges.get(id).ok_or("Missing dependency metadata")?;
            stack.extend(deps.iter().map(String::as_str));
        }
    }
    Ok(visited)
}

pub(super) fn notices(package: &str, target: &str) -> Result<String> {
    let output = command("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            target,
        ])
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    let root = metadata
        .packages
        .iter()
        .find(|p| p.name == package && metadata.workspace_members.contains(&p.id))
        .ok_or_else(|| format!("Missing {package} package"))?;
    let ids = reachable(&metadata.resolve, &root.id)?;
    let mut notices = Vec::new();
    let packages: BTreeMap<_, _> = metadata.packages.iter().map(|p| (&p.id, p)).collect();
    for id in ids.difference(&metadata.workspace_members) {
        let package = packages.get(id).ok_or("Missing package metadata")?;
        let dir = package
            .manifest_path
            .parent()
            .ok_or("Invalid Cargo manifest path")?;
        let mut files = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("LICENSE") || name.starts_with("NOTICE") {
                files.push(entry.path());
            }
        }
        if files.is_empty() {
            return Err(format!("Review missing license for {}", package.name).into());
        }
        files.sort();
        notices.push(format!(
            "{} {} ({})",
            package.name,
            package.version,
            package.license.as_deref().unwrap_or("see license file")
        ));
        for file in files {
            notices.push(fs::read_to_string(file)?);
        }
    }
    Ok(notices.join("\n\n"))
}

pub(super) fn pack() -> Result {
    let out = Path::new("dist-web");
    run("node", &["packages/xvp-web/scripts/bundle-sdk.mjs"])?;
    run(
        "tsc",
        &[
            "--project",
            "packages/xvp-web/tsconfig.json",
            "--declaration",
            "--emitDeclarationOnly",
            "--noEmit",
            "false",
            "--rootDir",
            "packages/xvp-web",
            "--outDir",
            "dist-web/types",
        ],
    )?;
    fs::copy(out.join("types/src/sdk.d.ts"), out.join("index.d.ts"))?;
    fs::copy(out.join("types/src/errors.d.ts"), out.join("errors.d.ts"))?;
    // In the package, the player stands beside the SDK.
    for name in ["player.d.ts", "words.d.ts"] {
        let types = fs::read_to_string(out.join("types/src/ui").join(name))?;
        fs::write(out.join(name), types.replace("'../sdk.js'", "'./index.js'"))?;
    }
    fs::copy("packages/xvp-web/src/ui/react.d.ts", out.join("react.d.ts"))?;
    fs::remove_dir_all(out.join("types"))?;
    fs::copy("LICENSE", out.join("LICENSE"))?;
    fs::create_dir_all(out.join("docs"))?;
    for name in [
        "package.json",
        "README.md",
        "docs/controls.md",
        "docs/files.md",
        "docs/frameworks.md",
        "docs/hosting.md",
        "docs/network.md",
        "docs/picture.md",
        "docs/sound.md",
        "docs/streams.md",
        "docs/xvp-player.md",
    ] {
        fs::copy(Path::new("packages/xvp-web").join(name), out.join(name))?;
    }
    fs::create_dir_all(out.join("codecs"))?;
    for name in [
        "license.txt",
        "ffmpeg-9.0.3.tar.xz",
        "source.tar.gz",
        "dav1d.txt",
        "dav1d-1.5.4.tar.xz",
        "extra.txt",
        "libgme-0.6.6.tar.gz",
        "codec2-1.2.0.tar.gz",
        "av2.txt",
    ] {
        fs::copy(
            Path::new("packages/xvp-web/public/codecs").join(name),
            out.join("codecs").join(name),
        )?;
    }
    // Keep the notice portable when an app copies only the notice and
    // codecs directory alongside its bundled player.
    let public = Path::new("packages/xvp-web/public");
    for (asset, file) in [("assets/xvp-ui.css", "xvp-ui.css"), ("xvp.svg", "xvp.svg")] {
        fs::copy(public.join(asset), out.join("codecs").join(file))?;
    }
    let notice = fs::read_to_string(public.join("codec-notice.html"))?;
    fs::write(
        out.join("codec-notice.html"),
        notice
            .replace("/THIRD-PARTY-NOTICES.txt", "./RUST-NOTICES.txt")
            .replace("href=\"/codecs/", "href=\"./codecs/")
            .replace("\"/assets/xvp-ui.css\"", "\"./codecs/xvp-ui.css\"")
            .replace("\"/xvp.svg\"", "\"./codecs/xvp.svg\""),
    )?;
    fs::write(
        out.join("RUST-NOTICES.txt"),
        notices("xvp-web", "wasm32-unknown-unknown")?,
    )?;
    let destination = std::env::var_os("XVP_PACK_DIR").unwrap_or_else(|| "artifacts".into());
    fs::create_dir_all(&destination)?;
    execute(
        command("npm")
            .args(["pack", "./dist-web", "--pack-destination"])
            .arg(destination),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn includes_only_reachable_dependencies_once() {
        let data = r#"{"nodes":[
            {"id":"web","dependencies":["a","b"]},
            {"id":"a","dependencies":["b"]},
            {"id":"b","dependencies":[]},
            {"id":"lab","dependencies":["other"]}
        ]}"#;
        let graph: Graph = serde_json::from_str(data).unwrap();
        assert_eq!(
            reachable(&graph, "web").unwrap(),
            BTreeSet::from(["web".into(), "a".into(), "b".into()])
        );
        assert!(reachable(&graph, "lab").is_err());
    }
}
