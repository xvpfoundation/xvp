//! Pinned native codec inputs. Each target checks the generated FFmpeg configuration.
use super::{Result, command, execute};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const FFMPEG: &str = "ffmpeg-9.0.3";
pub(super) const DAV1D: &str = "dav1d-1.5.4";

pub(super) fn source(name: &str, base: &str, digest: &str) -> Result<PathBuf> {
    fs::create_dir_all(".tools")?;
    let archive = format!(".tools/{name}.tar.xz");
    if !Path::new(&archive).exists() {
        execute(command("curl").args([
            "-fsSL",
            "--retry",
            "3",
            &format!("{base}/{name}.tar.xz"),
            "-o",
            &format!("{archive}.tmp"),
        ]))?;
        fs::rename(format!("{archive}.tmp"), &archive)?;
    }
    let check = command("shasum").args(["-a", "256", &archive]).output()?;
    if !check.status.success() || !check.stdout.starts_with(digest.as_bytes()) {
        return Err(format!("Unexpected {name} archive hash").into());
    }
    let dir = Path::new(".tools").join(name);
    if !dir.exists() {
        execute(command("tar").args(["-xf", &archive, "-C", ".tools"]))?;
    }
    Ok(fs::canonicalize(dir)?)
}

pub(super) fn sources() -> Result<(PathBuf, PathBuf)> {
    let ffmpeg = source(
        FFMPEG,
        "https://ffmpeg.org/releases",
        "ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da",
    )?;
    let dav1d = source(
        DAV1D,
        "https://downloads.videolan.org/pub/videolan/dav1d/1.5.4",
        "686616b7c69eb88d44459391ab25cac13b6647a3b288835c5784e71c1514a5c5",
    )?;
    Ok((ffmpeg, dav1d))
}

pub(super) const EXTRA: [&str; 3] = [
    "--enable-decoder=libdav1d,pgssub,dvdsub,dvbsub",
    "--enable-parser=av1",
    "--enable-demuxer=flac,wav,aiff,tta,wv,au",
];

/// Honor the same build parallelism limit as the WebAssembly recipe.
pub(super) fn jobs() -> Result<String> {
    let count = std::env::var("XVP_JOBS").unwrap_or_else(|_| "6".into());
    let count: std::num::NonZeroUsize = count
        .parse()
        .map_err(|_| "XVP_JOBS must be a positive integer")?;
    Ok(format!("-j{count}"))
}

pub(super) fn selection() -> Vec<&'static str> {
    let mut selection: Vec<_> = include_str!("../../codecs/configure.sh")
        .split_whitespace()
        .filter(|s| {
            ["--enable-demuxer=", "--enable-parser=", "--enable-decoder="]
                .iter()
                .any(|key| s.starts_with(key))
        })
        .collect();
    // These extensions live outside the base reader configuration
    // in script/build-codecs.sh. Include them in each slice's cache
    // identity and verify their generated switches on cache hits.
    selection.extend([
        "--enable-demuxer=w64,caf,ape,ivf,oma,amr,vc1t",
        "--enable-parser=vvc,amr",
        "--enable-decoder=cfhd,utvideo,magicyuv,avrp,r10k,smc",
        "--enable-decoder=adpcm_g722,amrnb,amrwb,gsm,gsm_ms,speex,vvc,ape",
    ]);
    selection
}

/// Configure can accept an unavailable codec and silently omit it. Check the
/// generated switches on every slice, including cached builds.
pub(super) fn verify(root: &Path, selection: &[&str], extra: &[&str]) -> Result {
    let config = fs::read_to_string(root.join("ffmpeg/config_components.h"))?;
    let enabled: std::collections::BTreeSet<_> = config.lines().collect();
    for flag in selection
        .iter()
        .copied()
        .chain(EXTRA)
        .chain(extra.iter().copied())
    {
        let (kind, names) = flag
            .trim_start_matches("--enable-")
            .split_once('=')
            .ok_or("invalid codec list")?;
        for name in names.split(',') {
            let key = format!("{name}_{kind}").to_ascii_uppercase();
            if !enabled.contains(format!("#define CONFIG_{key} 1").as_str()) {
                return Err(format!("Missing {key} in {}", root.display()).into());
            }
        }
    }
    Ok(())
}

pub(super) fn ffmpeg_archives(root: &Path) -> Vec<PathBuf> {
    ["avformat", "avcodec", "swresample", "swscale", "avutil"]
        .map(|library| root.join(format!("lib{library}/lib{library}.a")))
        .into()
}

#[cfg(test)]
mod tests {
    use super::{EXTRA, selection};
    use std::{collections::BTreeSet, fs, path::Path};

    fn components<'a>(flags: impl IntoIterator<Item = &'a str>) -> BTreeSet<(&'a str, &'a str)> {
        flags
            .into_iter()
            .filter_map(|arg| arg.strip_prefix("--enable-")?.split_once('='))
            .filter(|(kind, _)| matches!(*kind, "demuxer" | "parser" | "decoder"))
            .flat_map(|(kind, names)| names.split(',').map(move |name| (kind, name)))
            .collect()
    }

    #[test]
    fn all_native_targets_include_web_codec_additions() {
        // Read the checkout only during tests. The standalone native source
        // archive can still build xtask without the web toolchain or script.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../script/build-codecs.sh");
        let script = fs::read_to_string(path).expect("web codec recipe");
        // Both the Bash formats array and the ffmpeg call use literal options.
        let web = components(script.lines().flat_map(|line| {
            let code = line.split_once('#').map_or(line, |(code, _)| code);
            code.split(|c: char| c.is_whitespace() || "()'\"".contains(c))
        }));
        for kind in ["demuxer", "parser", "decoder"] {
            assert!(
                web.iter().any(|&(k, _)| k == kind),
                "No literal {kind} additions found. Check the web recipe syntax."
            );
        }
        // Native builds can add their own codecs, including bitmap subtitles.
        let native = components(selection().into_iter().chain(EXTRA));
        let missing: Vec<_> = web.difference(&native).collect();
        assert!(
            missing.is_empty(),
            "Native build missing web codecs: {missing:?}"
        );
    }
}
