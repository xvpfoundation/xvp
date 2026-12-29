//! Print one line per file in a local copy of the WebVTT or IMSC tests.
//! cargo run -p xvp-core --example subtitles -- path/to/webvtt path/to/imsc-tests

use roxmltree as _;
use std::{fs, io, path::Path};
use xvp_core::captions;

fn main() -> io::Result<()> {
    for name in std::env::args_os().skip(1) {
        visit(Path::new(&name))?;
    }
    Ok(())
}

fn visit(path: &Path) -> io::Result<()> {
    let kind = path.symlink_metadata()?.file_type();
    if kind.is_dir() {
        let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            visit(&entry.path())?;
        }
    } else if kind.is_file()
        && let Some("vtt" | "ttml" | "dfxp" | "xml") = path.extension().and_then(|ext| ext.to_str())
    {
        println!("{}\t{}", path.display(), inspect(path)?);
    }
    Ok(())
}

// The generated WebVTT harnesses live one directory above their inputs.
// Read only the assertion. A test may also check things XVP does not expose.
fn expected(script: &str) -> Option<usize> {
    let (_, count) = script
        .split_once("assert_equals(cues.length,")
        .or_else(|| script.split_once("assert_equals(track.cues.length,"))?;
    count.split_once([',', ')'])?.0.trim().parse().ok()
}

fn verdict(path: &Path, read: usize) -> Option<String> {
    let folder = path.parent()?;
    if !folder.ends_with("support") || path.extension()? != "vtt" {
        return None;
    }
    let dir = folder.parent()?;
    let file = path.file_name()?.to_str()?;
    let harness = dir.join(file).with_extension("html");
    if let Ok(script) = fs::read_to_string(harness)
        && let Some(n) = expected(&script)
    {
        return Some(if n == read {
            "count matched".into()
        } else {
            format!("expected {n}")
        });
    }
    // The invalid signatures share one harness listing all rejected inputs.
    let script = fs::read_to_string(dir.join("signature-invalid.html")).ok()?;
    script.contains(&format!("'{file}'")).then(|| {
        if read == 0 {
            "declined as expected".into()
        } else {
            "expected rejection".into()
        }
    })
}

fn inspect(path: &Path) -> io::Result<String> {
    if path.metadata()?.len() > 2 << 20 {
        return Ok("too large".into());
    }
    let bytes = fs::read(path)?;
    let Ok(input) = std::str::from_utf8(&bytes) else {
        return Ok("invalid UTF-8".into());
    };
    let cues = captions::parse(input);
    let read = cues.as_ref().map_or(0, Vec::len);
    let status = verdict(path, read).unwrap_or_else(|| {
        if cues.is_none() {
            "declined".into()
        } else {
            "read".into()
        }
    });
    let mut line = format!("{status}\t{read}");
    for cue in cues.into_iter().flatten() {
        use std::fmt::Write;
        write!(line, "\t{}..{} {:?}", cue.start, cue.end, cue.text).unwrap();
    }
    Ok(line)
}

#[test]
fn only_compare_literal_counts() {
    assert_eq!(expected("assert_equals(cues.length, 7, cues);"), Some(7));
    assert_eq!(expected("assert_equals(cues.length, 0);"), Some(0));
    assert_eq!(expected("assert_equals(track.cues.length, 10);"), Some(10));
    assert_eq!(expected("assert_equals(cues.length, 2 * n);"), None);
}
