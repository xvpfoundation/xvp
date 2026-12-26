//! What a native library for Android has to be. Most of it is what the NDK asks of everybody
//! who does not build with its own tools:
//! <https://android.googlesource.com/platform/ndk/+/refs/heads/main/docs/BuildSystemMaintainers.md>
use super::{sdk, toolchain};
use crate::{Result, command};
use std::{collections::BTreeSet, fs, path::Path};

/// Pages of memory can have this size, and Google Play takes no app that cannot live with it.
const PAGE: u64 = 0x4000;

pub(super) struct Library {
    /// The artifact that brings it to an app.
    pub(super) artifact: &'static str,
    pub(super) name: &'static str,
    /// Where Gradle puts it when it has built it, in a folder for each ABI.
    pub(super) built: &'static str,
    /// All that it shows to others. What it shows can clash with the libraries of an app.
    pub(super) exports: &'static [&'static str],
    /// Whether some of it is C. Then its compiler has to guard the stack. Rust has no stable
    /// option for that, and guards the memory in its own way.
    pub(super) has_c: bool,
    /// The most bytes of it that an app gets for each ABI, about 1 % above what it has now.
    /// Every app grows by them. A feature may need more, and then somebody raises this on
    /// purpose. What it stops are those that come by themselves, with a crate, another profile
    /// or a new compiler.
    pub(super) limits: [(&'static str, u64); 2],
}

/// The engine. Kotlin finds its other functions through the one that it shows.
pub(super) const ENGINE: Library = Library {
    artifact: "xvp-android",
    name: "libxvp_android.so",
    built: "packages/xvp-android/core/build/generated/jniLibs/nativeLibraries",
    exports: &["JNI_OnLoad"],
    has_c: false,
    limits: [("arm64-v8a", 2_715_000), ("x86_64", 3_175_000)],
};

/// The add-on. The engine looks for the one that it shows.
pub(super) const FFMPEG: Library = Library {
    artifact: "xvp-android-ffmpeg",
    name: "libxvp_ffmpeg.so",
    built: "packages/xvp-android/ffmpeg/build/generated/jniLibs/nativeLibraries",
    exports: &["xvp_ffmpeg"],
    has_c: true,
    limits: [("arm64-v8a", 9_330_000), ("x86_64", 13_340_000)],
};

/// What every version of Android since 8 has for apps.
const SYSTEM: [&str; 9] = [
    "libandroid.so",
    "libc.so",
    "libdl.so",
    "liblog.so",
    "libm.so",
    "libmediandk.so",
    "libnativewindow.so",
    "libaaudio.so",
    "libz.so",
];

impl Library {
    /// Refuse a library that has just been built and does not do.
    pub(super) fn check(&self, file: &Path, abi: &str) -> Result {
        let mut mistakes = self.mistakes(&dump(file)?, abi);
        mistakes.extend(places(&fs::read(file)?, &computers()?));
        report(file, &mistakes)
    }

    /// The same for one that apps get, where it is without all that only we need.
    pub(super) fn check_published(&self, file: &Path, abi: &str) -> Result {
        self.check(file, abi)?;
        let mut mistakes = leftovers(&dump(file)?);
        let size = fs::metadata(file)?.len();
        println!("{} for {abi}: {size} bytes", self.name);
        mistakes.extend(self.too_large(size, abi));
        report(file, &mistakes)
    }

    /// Say what to do about a library that every app would notice.
    fn too_large(&self, size: u64, abi: &str) -> Option<String> {
        let (_, limit) = self.limits.iter().find(|(name, _)| *name == abi)?;
        (size > *limit).then(|| {
            format!(
                "It has {size} bytes and may have {limit}. Look for what made it larger, such as \
                 a new crate or another level in Cargo.toml. If that is worth it for every app, \
                 raise the limit for {abi} in xtask/src/android/library.rs to 1 % above the size"
            )
        })
    }

    /// What is wrong with a library, by what `llvm-readelf` says about it.
    fn mistakes(&self, dump: &str, abi: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut need = |is_fine: bool, mistake: String| {
            if !is_fine {
                found.push(mistake);
            }
        };
        let machine = if abi == "arm64-v8a" {
            "AArch64"
        } else {
            "X86-64"
        };
        need(
            dump.lines()
                .any(|line| line.contains("Machine:") && line.contains(machine)),
            format!("It is not for {machine}"),
        );

        let exports = exports(dump);
        need(
            exports == self.exports.iter().copied().collect(),
            format!("It shows {exports:?} and not {:?}", self.exports),
        );
        need(
            entries(dump, "(SONAME)").eq([self.name]),
            "Android would load it once for each folder: it has no SONAME".into(),
        );
        for name in entries(dump, "(NEEDED)") {
            need(
                SYSTEM.contains(&name),
                format!("Not every device has {name}"),
            );
        }
        need(
            dump.contains("Build ID: "),
            "Nobody finds the symbols of a crash: it has no build ID".into(),
        );
        need(
            !dump.contains("(TEXTREL)"),
            "Android refuses it: it has relocations in its code".into(),
        );
        need(
            !dump.contains("RELR)"),
            "Android 8 cannot read RELR relocations".into(),
        );

        need(
            !self.has_c || dump.contains(" UND __stack_chk_fail"),
            "Nothing guards its stack: compile it with -fstack-protector-strong".into(),
        );

        // What the loader has written is read-only from then on, so that nobody can bend it.
        need(
            dump.contains("BIND_NOW"),
            "Its table of functions stays writable: link it with -z now".into(),
        );
        let parts = parts(dump);
        let loads: Vec<_> = parts.iter().filter(|part| part.kind == "LOAD").collect();
        need(!loads.is_empty(), "It has nothing to load".into());
        for load in &loads {
            need(
                load.alignment >= PAGE && load.alignment.is_power_of_two(),
                format!("A part begins at a multiple of {:#x}", load.alignment),
            );
            need(
                !(load.flags.contains('W') && load.flags.contains('E')),
                "A part is both code and writable".into(),
            );
        }
        let stack = parts.iter().find(|part| part.kind == "GNU_STACK");
        need(
            stack.is_some_and(|part| !part.flags.contains('E')),
            "Its stack can be run as code".into(),
        );
        // Android protects whole pages. Whatever shares the last one would become read-only too.
        let guarded = parts.iter().find(|part| part.kind == "GNU_RELRO");
        need(
            guarded.is_some_and(|part| {
                part.end.is_multiple_of(PAGE) || loads.iter().any(|load| load.end == part.end)
            }),
            "What is read-only after loading does not end with its page".into(),
        );
        found
    }
}

/// The name of exactly this build. A crash report has it, and it stays when the symbols go.
pub(super) fn build_id(file: &Path) -> Result<String> {
    let dump = dump(file)?;
    let id = dump
        .lines()
        .find_map(|line| line.split("Build ID: ").nth(1));
    Ok(id.ok_or("There is no build ID")?.to_owned())
}

fn report(file: &Path, mistakes: &[String]) -> Result {
    if mistakes.is_empty() {
        return Ok(());
    }
    Err(format!("{}:\n  {}", file.display(), mistakes.join("\n  ")).into())
}

/// Refuse an engine whose decoders calculate one sample after the other. They give the same
/// pictures then and take half as long again, so nothing else shows it. It comes back if the last
/// crate is built for size.
pub(super) fn check_speed(file: &Path) -> Result {
    let symbols = ask("llvm-nm", &[], file)?;
    let name = transform(&symbols).ok_or("The transform of JPEG has another name now")?;
    let option = format!("--disassemble-symbols={name}");
    if wide(&ask("llvm-objdump", &["-d", &option], file)?) < 100 {
        let mistake =
            "Its decoders take one sample at a time. Build xvp-android-library at level 3";
        return report(file, &[mistake.into()]);
    }
    Ok(())
}

/// The function of a decoder that gains the most.
fn transform(symbols: &str) -> Option<&str> {
    let mut names = symbols
        .lines()
        .filter_map(|line| line.split(' ').next_back());
    names.find(|name| name.ends_with("11xvp_picture4jpeg9transform6invert"))
}

/// How many instructions calculate four or eight numbers at once.
fn wide(code: &str) -> usize {
    let marks = [".4s", ".8h", "paddw", "paddd", "pmaddwd"];
    code.lines()
        .filter(|line| marks.iter().any(|mark| line.contains(mark)))
        .count()
}

fn dump(file: &Path) -> Result<String> {
    let options = ["-W", "-h", "-l", "-d", "-n", "-S", "--dyn-syms"];
    ask("llvm-readelf", &options, file)
}

/// What a tool of the NDK says about a library.
fn ask(tool: &str, options: &[&str], file: &Path) -> Result<String> {
    let tool = toolchain()?.join(tool);
    let output = command(tool.to_str().ok_or("Invalid NDK path")?)
        .args(options)
        .arg(file)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// A part of the file that Android treats in its own way.
struct Part<'a> {
    kind: &'a str,
    flags: String,
    end: u64,
    alignment: u64,
}

/// Lines such as `LOAD 0x20ac10 0x20ec10 0x20ec10 0x007dc8 0x0083f0 RW  0x4000`.
fn parts(dump: &str) -> Vec<Part<'_>> {
    let number = |text: &str| u64::from_str_radix(text.strip_prefix("0x")?, 16).ok();
    dump.lines()
        .filter_map(|line| {
            let words: Vec<_> = line.split_whitespace().collect();
            let [kind, _, address, _, _, size, flags @ .., alignment] = &words[..] else {
                return None;
            };
            Some(Part {
                kind,
                flags: flags.concat(),
                end: number(address)? + number(size)?,
                alignment: number(alignment)?,
            })
        })
        .collect()
}

/// What stands in brackets behind each entry of a kind, such as the name of a library.
fn entries<'a>(dump: &'a str, kind: &'a str) -> impl Iterator<Item = &'a str> {
    dump.lines()
        .filter(move |line| line.contains(kind))
        .filter_map(|line| Some(line.split_once('[')?.1.trim_end().trim_end_matches(']')))
}

/// Lines such as `108: 000000000005728c  2064 FUNC    GLOBAL DEFAULT    14 JNI_OnLoad`.
fn exports(dump: &str) -> BTreeSet<&str> {
    dump.lines()
        .filter_map(|line| {
            let words: Vec<_> = line.split_whitespace().collect();
            let [_, _, _, _, "GLOBAL" | "WEAK", _, section, name] = words[..] else {
                return None;
            };
            (section != "UND").then_some(name)
        })
        .collect()
}

/// Sections that are of use only to whoever looks for a mistake.
fn leftovers(dump: &str) -> Vec<String> {
    dump.lines()
        .filter_map(|line| line.split_once(']')?.1.split_whitespace().next())
        .filter(|name| name.starts_with(".debug_") || *name == ".symtab")
        .map(|name| format!("It still has {name}"))
        .collect()
}

/// The folders that would tell on whose computer a library was built.
fn computers() -> Result<Vec<String>> {
    let mut folders = vec!["/Users/".to_owned(), "/home/".to_owned()];
    for folder in [std::env::current_dir()?, sdk()?] {
        folders.push(folder.display().to_string());
    }
    Ok(folders)
}

fn places(bytes: &[u8], folders: &[String]) -> Vec<String> {
    // Texts that no zero ends are short, and a path begins somewhere in one of them.
    let texts = bytes.split(|byte| !(b' '..=b'~').contains(byte));
    let found: BTreeSet<_> = texts
        .filter_map(|text| std::str::from_utf8(text).ok())
        .flat_map(|text| {
            folders.iter().filter_map(|folder| {
                let path = &text[text.find(folder.as_str())?..];
                Some(path.chars().take(120).collect::<String>())
            })
        })
        .collect();
    found
        .into_iter()
        .map(|path| format!("It names a place on this computer: {path}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `llvm-readelf` says about a good one, without the lines that nobody looks at.
    const GOOD: &str = "\
  Machine:                           AArch64
  [ 0]                   NULL            0000000000000000 000000 000000 00      0   0  0
  [ 3] .dynsym           DYNSYM          00000000000002f8 0002f8 000a38 18   A  7   1  8
  [14] .text             PROGBITS        0000000000044000 044000 1bd010 00  AX  0   0 64
  LOAD           0x000000 0x0000000000000000 0x0000000000000000 0x20ac10 0x20ac10 R E 0x4000
  LOAD           0x20ac10 0x000000000020ec10 0x000000000020ec10 0x007dc8 0x0083f0 RW  0x4000
  LOAD           0x2129d8 0x000000000021a9d8 0x000000000021a9d8 0x000ce8 0x001600 RW  0x4000
  GNU_RELRO      0x20ac10 0x000000000020ec10 0x000000000020ec10 0x007dc8 0x0083f0 R   0x1
  GNU_STACK      0x000000 0x0000000000000000 0x0000000000000000 0x000000 0x000000 RW  0x0
  0x0000000000000001 (NEEDED)         Shared library: [liblog.so]
  0x0000000000000001 (NEEDED)         Shared library: [libmediandk.so]
  0x000000000000000e (SONAME)         Library soname: [libxvp_android.so]
  0x000000000000001e (FLAGS)          BIND_NOW 
  0x0000000060000011 (ANDROID_RELA)   0x15b8
     3: 0000000000000000     0 FUNC    GLOBAL DEFAULT   UND malloc@LIBC (2)
     4: 0000000000000000     0 FUNC    WEAK   DEFAULT   UND getrandom
   108: 000000000005728c  2064 FUNC    GLOBAL DEFAULT    14 JNI_OnLoad
    Build ID: 6b2c0bbd5b1f9a8c
";

    fn mistakes(from: &str, to: &str) -> Vec<String> {
        assert!(GOOD.contains(from), "{from}");
        ENGINE.mistakes(&GOOD.replacen(from, to, 1), "arm64-v8a")
    }

    #[test]
    fn a_good_library_has_no_mistakes() {
        assert_eq!(ENGINE.mistakes(GOOD, "arm64-v8a"), [""; 0]);
        assert_eq!(leftovers(GOOD), [""; 0]);
    }

    #[test]
    fn each_mistake_is_found() {
        for (from, to, mistake) in [
            ("AArch64", "X86-64", "not for AArch64"),
            (
                "UND malloc@LIBC (2)",
                "14 malloc",
                r#"shows {"JNI_OnLoad", "malloc"}"#,
            ),
            ("JNI_OnLoad", "", "shows {}"),
            ("(SONAME)", "(OTHER)", "no SONAME"),
            ("libmediandk.so", "libc++_shared.so", "libc++_shared.so"),
            ("Build ID: ", "", "no build ID"),
            ("(FLAGS) ", "(TEXTREL) ", "relocations in its code"),
            ("(ANDROID_RELA)", "(ANDROID_RELR)", "RELR"),
            ("BIND_NOW", "", "stays writable"),
            ("R E 0x4000", "R E 0x1000", "multiple of 0x1000"),
            ("R E 0x4000", "RWE 0x4000", "both code and writable"),
            ("RW  0x0", "RWE 0x0", "stack can be run"),
            ("GNU_STACK", "OTHER", "stack can be run"),
            ("GNU_RELRO", "OTHER", "does not end with its page"),
            ("0x0083f0 R ", "0x0073f0 R ", "does not end with its page"),
        ] {
            let found = mistakes(from, to);
            assert!(
                found.len() == 1 && found[0].contains(mistake),
                "{from} to {to}: {found:?}"
            );
        }
    }

    #[test]
    fn c_code_needs_a_guarded_stack() {
        let library = Library {
            has_c: true,
            ..ENGINE
        };
        let found = library.mistakes(GOOD, "arm64-v8a");
        assert!(found.len() == 1 && found[0].contains("guards"), "{found:?}");
        let guarded = GOOD.replace("UND getrandom", "UND __stack_chk_fail@LIBC (2)");
        assert_eq!(library.mistakes(&guarded, "arm64-v8a"), [""; 0]);
    }

    #[test]
    fn a_library_that_grows_by_itself_says_what_to_do() {
        for library in [ENGINE, FFMPEG] {
            for ((_, abi), (name, limit)) in super::super::TARGETS.iter().zip(library.limits) {
                assert_eq!(*abi, name);
                assert_eq!(library.too_large(limit, abi), None);
                let mistake = library.too_large(limit + 1, abi).unwrap();
                assert!(mistake.contains(&format!("raise the limit for {abi}")));
            }
        }
    }

    #[test]
    fn decoders_that_take_one_sample_at_a_time_are_noticed() {
        let symbols = "\
000000000020aff0 t _RNvNtNtCscf_11xvp_picture5mpeg29transform6invert
000000000020b024 t _RNvNtNtCscf_11xvp_picture4jpeg9transform6invert
";
        let name = "_RNvNtNtCscf_11xvp_picture4jpeg9transform6invert";
        assert_eq!(transform(symbols), Some(name));
        let code = "\
  20b0a0: 4ea18400      add     v0.4s, v0.4s, v1.4s
  20b0a4: 1b017c00      mul     w0, w0, w1
  269cd9: 66 0f fe c1   paddd   %xmm1, %xmm0
  269cdd: 41 0f af c9   imull   %r9d, %ecx
";
        assert_eq!(wide(code), 2);
    }

    #[test]
    fn what_only_we_need_stays_here() {
        let dump = "  [27] .debug_line PROGBITS\n  [31] .symtab SYMTAB\n  [ 4] .dynsym DYNSYM\n";
        assert_eq!(
            leftovers(dump),
            ["It still has .debug_line", "It still has .symtab"]
        );
    }

    #[test]
    fn a_library_does_not_tell_who_built_it() {
        let folders = ["/Users/".to_owned(), "/work/xvp".to_owned()];
        let bytes = b"\0/xvp/crates/a.rs\0at /Users/me/.cargo/b.rs\0\x01/work/xvp/c.rs\0";
        assert_eq!(
            places(bytes, &folders),
            [
                "It names a place on this computer: /Users/me/.cargo/b.rs",
                "It names a place on this computer: /work/xvp/c.rs",
            ]
        );
    }
}
