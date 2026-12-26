//! The linker of the NDK, for a library without the backtraces of the standard library.
//!
//! What writes them reads the symbols of the whole process, and was a tenth of the library.
//! Nobody would ever see one: `catch_breaks` in `xvp-android` puts a hook of our own in the
//! place of the only code that asks for them. The compiler cannot know that, and a stable one
//! brings a standard library that was built with them.
use super::{TARGETS, toolchain};
use crate::{Result, command, execute};
use std::{env, fs, path::Path};

/// Cargo runs this program as the linker while this is set.
pub(crate) const LINK: &str = "XVP_LINK_ANDROID";

/// A function that only returns `Ok(())`, in the machine code of each of our targets.
const FINE: [&[u8]; 2] = [
    // mov w0, #0; ret
    &[0x00, 0x00, 0x80, 0x52, 0xc0, 0x03, 0x5f, 0xd6],
    // xor eax, eax; ret
    &[0x31, 0xc0, 0xc3],
];

pub(crate) fn link() -> Result {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let output = arguments.iter().skip_while(|text| *text != "-o").nth(1);
    let output = Path::new(output.ok_or("The linker does not know what to write")?);
    let ours = |(target, _): &(&str, &str)| output.iter().any(|folder| folder == *target);
    let at = TARGETS.iter().position(ours).ok_or("Not for Android")?;
    let mut objects = arguments.iter().filter(|text| text.ends_with(".o"));
    // All of the Rust code is in one, because of `lto` and `codegen-units`.
    let object = objects.next().ok_or("There is no code to link")?;
    let mut bytes = fs::read(object)?;
    silence(&mut bytes, FINE[at]).ok_or(
        "The standard library writes its backtraces in another way now. \
         Look for their Display::fmt in xtask/src/android/link.rs",
    )?;
    fs::write(object, bytes)?;
    let linker = toolchain()?.join(format!("{}26-clang", TARGETS[at].0));
    execute(command(linker.to_str().ok_or("Invalid NDK path")?).args(arguments))
}

/// Let `<BacktraceLock::print::DisplayBacktrace as Display>::fmt` write nothing. The linker
/// then leaves out all that only it needs.
///
/// Each function has a section of its own in an object file, and a second one with what it
/// refers to. The code keeps its size, so that whoever unwinds finds the others.
fn silence(object: &mut [u8], fine: &[u8]) -> Option<()> {
    const HEADER: usize = 64;
    let is_writer = |name: &str| {
        let parts = ["13BacktraceLock5print", "16DisplayBacktrace"];
        parts.iter().all(|part| name.contains(part)) && name.ends_with("7Display3fmt")
    };
    let (sections, count) = (number(object, 0x28, 8)?, number(object, 0x3c, 2)?);
    let names = sections + number(object, 0x3e, 2)? * HEADER;
    let names = number(object, names + 0x18, 8)?;
    let find = |start: &str| {
        let mut headers = (0..count).map(|at| sections + at * HEADER);
        headers.find(|header| {
            let name = number(object, *header, 4).and_then(|at| object.get(names + at..));
            let name = name.and_then(|rest| rest.split(|byte| *byte == 0).next());
            let name = name.and_then(|name| str::from_utf8(name).ok()?.strip_prefix(start));
            name.is_some_and(is_writer)
        })
    };
    let (code, links) = (find(".text.")?, find(".rela.text.")?);
    let (from, size) = (
        number(object, code + 0x18, 8)?,
        number(object, code + 0x20, 8)?,
    );
    let code = object.get_mut(from..from.checked_add(size)?)?;
    code.fill(0);
    code.get_mut(..fine.len())?.copy_from_slice(fine);
    object.get_mut(links + 0x20..links + 0x28)?.fill(0);
    Some(())
}

/// A number with its smallest byte first.
fn number(bytes: &[u8], at: usize, len: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(len)?)?;
    let add = |number, byte: &u8| number << 8 | usize::from(*byte);
    Some(bytes.iter().rev().fold(0, add))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRITER: &str = "_RNvXNvMNtNtCs47gRzeTOkXd_3std3sys9backtraceNtB5_13BacktraceLock5print\
                          NtB2_16DisplayBacktraceNtNtCslYaP4xqmMcT_4core3fmt7Display3fmt";

    /// An object file with these sections, and one more for their names.
    fn object(sections: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut bytes, mut names, mut headers) = (vec![0; 64], vec![0], Vec::new());
        for (name, content) in sections {
            headers.push((names.len(), bytes.len(), content.len()));
            names.extend(name.bytes().chain([0]));
            bytes.extend(*content);
        }
        headers.push((0, bytes.len(), names.len()));
        bytes.extend(names);
        let table = bytes.len() as u64;
        for (name, from, size) in &headers {
            let mut header = [0; 64];
            header[..4].copy_from_slice(&(*name as u32).to_le_bytes());
            header[0x18..0x20].copy_from_slice(&(*from as u64).to_le_bytes());
            header[0x20..0x28].copy_from_slice(&(*size as u64).to_le_bytes());
            bytes.extend(header);
        }
        bytes[0x28..0x30].copy_from_slice(&table.to_le_bytes());
        bytes[0x3c] = headers.len() as u8;
        bytes[0x3e] = headers.len() as u8 - 1;
        bytes
    }

    #[test]
    fn only_the_writer_of_backtraces_changes() {
        let (code, links) = (format!(".text.{WRITER}"), format!(".rela.text.{WRITER}"));
        let with = |code_of_it: &[u8], links_of_it: &[u8]| {
            object(&[
                (".text.main", b"main"),
                (&code, code_of_it),
                (&links, links_of_it),
                (".rela.text.main", b"more"),
            ])
        };
        let mut bytes = with(b"prints a lot", b"links");
        silence(&mut bytes, b"fine").unwrap();
        let expected = with(b"fine\0\0\0\0\0\0\0\0", b"links");
        // Only the size of the links is different.
        let changed: Vec<_> = (0..bytes.len())
            .filter(|at| bytes[*at] != expected[*at])
            .collect();
        let table = number(&bytes, 0x28, 8).unwrap();
        assert_eq!(changed, [table + 2 * 64 + 0x20]);
        assert_eq!(bytes[changed[0]], 0);
    }

    #[test]
    fn another_standard_library_is_not_changed_in_silence() {
        let other = format!(".text.{}", WRITER.replace("7Display", "5Debug"));
        let mut bytes = object(&[(&other, b"prints a lot"), (".text.main", b"main")]);
        assert_eq!(silence(&mut bytes, b"fine"), None);
        assert_eq!(silence(&mut [], b"fine"), None);
    }
}
