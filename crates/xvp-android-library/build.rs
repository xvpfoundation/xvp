//! Tell the linker what a library for Android needs.
use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    for argument in [
        // Without a name, Android would load the library again for each folder it is in.
        "-soname,libxvp_android.so",
        // Names the build in a crash report, so that somebody can find its symbols.
        "--build-id=sha1",
        // A function that is missing shows up here and not on a phone.
        "--no-undefined",
        // Makes the table of relocations much smaller. Android can read this since 6.
        "--pack-dyn-relocs=android",
        // Functions with the same code become one. They then have the same address, which
        // Rust allows itself anyway.
        "--icf=all",
    ] {
        println!("cargo:rustc-link-arg-cdylib=-Wl,{argument}");
    }
}
