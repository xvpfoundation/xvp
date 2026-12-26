//! Isolate static native dependencies even when the host links another copy.
//! Rewrite both definitions and references, including libass calls from Rust.
//! The original vendor archives remain available for local relinking.
use super::{Result, command, execute};
use std::{
    collections::BTreeSet,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn defined(files: &[PathBuf]) -> Result<BTreeSet<String>> {
    let output = command("xcrun")
        .args(["nm", "--no-llvm-bc", "-gjU"])
        .args(files)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(std::str::from_utf8(&output.stdout)?
        .lines()
        .filter(|name| !name.is_empty() && !name.ends_with(':'))
        .map(str::to_owned)
        .collect())
}

fn rustc(property: &str) -> Result<String> {
    let output = command("rustc").args(["--print", property]).output()?;
    if !output.status.success() {
        return Err(format!("Could not determine Rust {property}").into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

pub(super) fn isolate(
    dir: &Path,
    rust: &Path,
    adapter: &Path,
    libraries: &[PathBuf],
) -> Result<PathBuf> {
    let names = defined(libraries)?;
    for required in [
        "_avcodec_version",
        "_ass_library_init",
        "_dav1d_open",
        "_FT_Init_FreeType",
        "_hb_shape",
        "_fribidi_log2vis",
    ] {
        if !names.contains(required) {
            return Err(format!("Missing vendor symbol {required}").into());
        }
    }
    let mut rules = String::new();
    for name in &names {
        if !name.starts_with('_') || name.starts_with("_xvp_") || name.contains(char::is_whitespace)
        {
            return Err(format!("Unexpected vendor symbol {name}").into());
        }
        writeln!(rules, "{name} _xvp_private{name}")?;
    }
    let map = dir.join("vendor-symbols.txt");
    fs::write(&map, rules)?;
    let combined = dir.join("unprefixed.a");
    execute(
        command("xcrun")
            .args(["libtool", "-static", "-no_warning_for_no_symbols", "-o"])
            .arg(&combined)
            .arg(rust)
            .arg(adapter)
            .args(libraries),
    )?;

    let lib = PathBuf::from(rustc("sysroot")?).join("lib");
    let objcopy = lib
        .join("rustlib")
        .join(rustc("host-tuple")?)
        .join("bin/rust-objcopy");
    let archive = dir.join("libxvp_apple.a");
    execute(
        Command::new(objcopy)
            .env("DYLD_LIBRARY_PATH", lib)
            .arg(format!("--redefine-syms={}", map.display()))
            .arg(&combined)
            .arg(&archive),
    )?;
    fs::remove_file(combined)?;
    let exports = defined(std::slice::from_ref(&archive))?;
    if let Some(name) = names
        .iter()
        .find(|name| exports.contains(*name) || !exports.contains(&format!("_xvp_private{name}")))
    {
        return Err(format!("Failed to isolate vendor symbol {name}").into());
    }
    Ok(archive)
}
