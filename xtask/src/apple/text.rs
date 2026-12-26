//! Cross-build the subtitle rasterizer in its own prefix. Never resolve
//! dependencies from a developer's macOS Homebrew installation.
use super::{Result, codecs, command, execute};
use std::{fs, path::Path};

struct Library {
    name: &'static str,
    base: &'static str,
    sha256: &'static str,
    options: &'static [&'static str],
    notices: &'static [&'static str],
}
const LIBS: &[Library] = &[
    Library {
        name: "freetype-2.15.0",
        base: "https://download.savannah.gnu.org/releases/freetype",
        sha256: "93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5",
        options: &["-Dharfbuzz=disabled", "-Dzlib=internal", "-Dmmap=enabled"],
        notices: &[
            "docs/FTL.TXT",
            "LICENSE.TXT",
            "src/bdf/README",
            "src/pcf/README",
            "src/gzip/README.freetype",
            "src/gzip/zlib.h",
        ],
    },
    Library {
        name: "harfbuzz-15.2.0",
        base: "https://github.com/harfbuzz/harfbuzz/releases/download/15.2.0",
        sha256: "e2ec49090744383cdbe7df808c1cedaafba06a97be8dc4211fe546ba585f12cb",
        options: &[
            "-Dsubset=disabled",
            "-Draster=disabled",
            "-Dgpu=disabled",
            "-Dvector=disabled",
            "-Dtests=disabled",
            "-Dutilities=disabled",
        ],
        notices: &["COPYING", "src/ms-use/COPYING"],
    },
    Library {
        name: "fribidi-1.0.18",
        base: "https://github.com/fribidi/fribidi/releases/download/v1.0.18",
        sha256: "1de5e8073d035388b71d0b2d452b1da1f8caeea8a7702997b401fe1b6250727f",
        options: &["-Dbin=false", "-Ddocs=false", "-Dtests=false"],
        notices: &["COPYING"],
    },
    Library {
        name: "libass-0.17.5",
        base: "https://github.com/libass/libass/releases/download/0.17.5",
        sha256: "2dca25c0e0c837ddf00b52011b3f82cac1e4ddd3ad018227806b0c2288864acc",
        options: &["-Dcoretext=enabled"],
        notices: &["COPYING"],
    },
];

pub(super) fn sources() -> Result {
    for lib in LIBS {
        codecs::source(lib.name, lib.base, lib.sha256)?;
    }
    Ok(())
}

pub(super) fn prepare(dir: &Path, platform: &str, sdk: &str) -> Result {
    let prefix = dir.join("text");
    let settings = format!(
        "[binaries]
c = ['clang', '-target', '{platform}', '-isysroot', '{sdk}']
cpp = ['clang++', '-target', '{platform}', '-isysroot', '{sdk}']
ar = 'ar'
strip = 'strip'
pkg-config = 'pkg-config'
[properties]
pkg_config_libdir = '{}/lib/pkgconfig'
[host_machine]
system = 'darwin'
cpu_family = '{arch}'
cpu = '{arch}'
endian = 'little'
",
        prefix.display(),
        arch = "aarch64",
    );
    fs::create_dir_all(&prefix)?;
    let cross = prefix.join("cross.ini");
    fs::write(&cross, &settings)?;
    for lib in LIBS {
        let src = codecs::source(lib.name, lib.base, lib.sha256)?;
        let build = prefix.join(lib.name);
        let signature = format!("{settings}{}{:?}v1", lib.sha256, lib.options);
        let stamp = build.join("recipe");
        if fs::read_to_string(&stamp).as_ref().ok() == Some(&signature) {
            continue;
        }
        execute(
            command("meson")
                .args(["setup", "--wipe", "--wrap-mode=nodownload", "--cross-file"])
                .arg(&cross)
                .arg("--prefix")
                .arg(&prefix)
                .args([
                    "--libdir=lib",
                    "--default-library=static",
                    "--buildtype=minsize",
                    "-Dauto_features=disabled",
                ])
                .args(lib.options)
                .arg(&build)
                .arg(src),
        )?;
        execute(
            command("ninja")
                .arg("-C")
                .arg(&build)
                .args(["-j4", "install"]),
        )?;
        fs::write(stamp, signature)?;
    }
    Ok(())
}
pub(super) fn notices() -> impl Iterator<Item = (&'static str, &'static str)> {
    LIBS.iter()
        .flat_map(|lib| lib.notices.iter().map(move |&file| (lib.name, file)))
}
pub(super) fn archives() -> impl Iterator<Item = String> {
    LIBS.iter().map(|lib| format!(".tools/{}.tar.xz", lib.name))
}
