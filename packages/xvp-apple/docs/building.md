# Building the package

## Build from the XVP repository

Install Xcode with a Swift 6.2 or newer compiler, an iOS simulator and rustup.
Also install Meson, Ninja, pkg-config and NASM. The initial build downloads
and checks the pinned codec and subtitle sources and builds two slices.
The bridge omits debug sections from staging copies of the text libraries.
Original archives remain under `target/xvp-apple/<target>/text/lib`.
The sanitizer build uses those original archives.
Run from the repository root with the pinned Rust toolchain.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cargo xtask ios
open apps/ios/XVPIOS.xcodeproj
```

This generates the local `XVPBridge.xcframework` and preserves any macOS
and tvOS slices already built. `cargo xtask apple` builds all of them.
Use `cargo xtask ios` for local edits and modified dependency relinking.
Rebuild after Rust or header changes. The app project lives in the
repository and uses the shared Night Signal video. Run **XVPIOS** on a
simulator, or select a signing team to run it on an iPhone or iPad.

### Build or relink on macOS

For a Mac-only build, install the same tools and Xcode. No simulator is required. In a source ZIP, run these commands from the extracted directory that contains `Cargo.toml`.

```sh
rustup target add aarch64-apple-darwin
cargo xtask macos
xcrun swift build --package-path packages/xvp-apple -c release
```

XVP is built for Apple silicon. To relink your own codec, extract its archived source under `.tools/`, apply your changes, remove the host codec recipe stamp under `target/xvp-apple/<target>/` (or the specific text library's `text/<library>/recipe`) and repeat the local build. The host package then contains the modified library.

After `cargo xtask macos`, run `cargo xtask macos-relink` to test a
modified FFmpeg version object without changing the Swift package.
The host opens H.264 with the original library. XVP must report the
modified version and deliver audio and video from the bundled clip.
The probe and private archive stay under `target/xvp-apple/<target>/relink`.

### Build or relink for Apple TV

Use Xcode and the same build tools on an Apple Silicon Mac. From an extracted source ZIP or the repository root run

```sh
rustup target add aarch64-apple-tvos aarch64-apple-tvos-sim
cargo xtask tvos
(cd packages/xvp-apple && xcodebuild -scheme XVP -destination 'generic/platform=tvOS' -configuration Release CODE_SIGNING_ALLOWED=NO build)
```

This builds the arm64 device and simulator slices. To relink modified codec sources, follow the local Mac procedure for each tvOS target and repeat `cargo xtask tvos`. The separate remote-control player and loopback lab live in the full repository.

With a booted simulator, set `XVP_TV_SIMULATOR=id=<UDID>` to target that device. Run `cargo xtask tvos-relink` to exercise a private, modified FFmpeg build alongside the original on that simulator. In the full checkout, `cargo xtask tvos-check` builds the player, runs checks and compares its unsigned device Release module with `packages/xvp-apple/public-api-tvos.txt`. Rerun just the comparison with `cargo xtask tvos-api` after that build. Review each difference before changing the baseline.

## Make the package

`XVP-Apple.zip` holds one Swift package for iOS, macOS and tvOS, with their simulators. Install Python 3.11 or later, then run:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin aarch64-apple-tvos aarch64-apple-tvos-sim
XVP_APPLE_ARTIFACTS=artifacts/apple cargo xtask apple-pack
```

It builds in a clean extraction of the source ZIP from the pinned upstream archives, so neither your framework nor changed codecs get into it. Keep the files together, and run `shasum -a 256 -c XVP-Apple.sha256` in their folder before you use them. Extract `XVP-Apple.zip` and add its folder as a local Swift package.

`XVPBridge.xcframework.zip` holds the engine and its notices without the Swift part. `Package.swift` at the root of the repository takes it from the release, for apps that add the repository as a package. The command writes its address and checksum into that file. [Releasing](../../../docs/releasing.md) explains the rest.

Check it from the same revision. With `--repeat`, the audit also compares a second, independent build. Both are the same to the last byte with the same compiler, SDK, Python and zlib.

```sh
python3 script/check-apple-package.py "$first" --repeat "$second"
python3 script/test-apple-package.py "$first"
```

## Codec sources and rebuilding

`XVP-Apple.zip` includes native dependency notices under `Licenses/`.
The index lists the archive and relative path for each native notice.
`Licenses/Rust/` contains the Cargo dependency notices for each
device and simulator, including build dependencies. Keep
`XVP-Apple-sources.zip` alongside it. That archive includes the
FFmpeg 9.0.3, dav1d 1.5.4, libass 0.17.5, FreeType 2.15.0, HarfBuzz 15.2.0 and FriBidi 1.0.18 source archives under `.tools/`, the Rust
workspace, Swift sources and the build recipe. Unzip into a fresh directory
and run the Rust commands above to rebuild the package. The player app is
in the main repository.

To relink a modified codec, extract its pinned archive into `.tools/`, edit
the extracted source, remove the corresponding `target/xvp-apple/<target>/recipe`
stamp for every target and rerun `cargo xtask ios`. The individual static
libraries stay under each target directory. Review redistribution, notices
and relinking for the final signed application before public distribution.

The Rust build gives native codec and font symbols an XVP prefix. The original vendor archives remain available. Run `cargo xtask ios-relink` with an arm64 simulator booted to check a modified library against a separate FFmpeg consumer. Use `XVP_SIMULATOR=id=<UUID>` if multiple simulators are running. The probe builds a separate executable under `target/` and leaves the Swift package unchanged.

## Test

Use `cargo xtask ios-sim-check` for local iteration. This builds just the host simulator slice and tests an isolated package in `target/xvp-apple/sim-package`. It leaves the universal framework in the checkout unchanged.

Run `cargo xtask ios-check` to lint the Swift and target-specific Rust code, build the bridge, run simulator tests and compile the unsigned device player. Set `XVP_SIMULATOR` to a selector such as `name=iPhone 17` or `id=<simulator UUID>`. The manual GitHub workflow uses the same command without publishing artifacts.

On a Mac, run the tests through built-in or wired speakers. Bluetooth headphones start sound late, and the tests that measure how fast playback goes on then fail.

The default suite plays a short bundled H.264/AAC excerpt of Night Signal. Two generated test patterns exercise dual-language audio, chapters, text cues, 10-bit color tags and six-channel PCM.
Choose an installed simulator name in the command below.

```sh
cd packages/xvp-apple
xcodebuild -scheme XVP -destination 'platform=iOS Simulator,name=iPhone 17' test
xcrun swift-format lint --strict -r Sources Tests ../../apps/ios/Sources
```

Install Node and FFmpeg for loopback tests. With port 5185 free, `XVP_IOS_LAB=1 cargo xtask ios-check` starts the media server, runs both matrix modes and closes the server afterward. It works without a web build.

To explore manually, start `node lab/shared/server.mjs --media-only` or run `npm run lab` after web setup. The simulator player includes **Codec browser**, **Adaptive DASH**, **Live DASH** and **Live HLS**. Use Playback options to select video quality or audio language, open a subtitle file or adjust its delay. From the package directory, run the full matrix
once with automatic decoder selection and once with software decoding.

```sh
export TEST_RUNNER_XVP_HARNESS=1 TEST_RUNNER_XVP_MATRIX=all
TEST_RUNNER_XVP_AUTO=1 xcodebuild -scheme XVP -destination 'platform=iOS Simulator,name=iPhone 17' test
xcodebuild -scheme XVP -destination 'platform=iOS Simulator,name=iPhone 17' test
```

The tests look for the server on port 5185 of this computer. If it runs elsewhere, set `TEST_RUNNER_XVP_LAB` to its address, such as `http://127.0.0.1:5199`. A device needs that too.

For a subset use comma-separated case IDs such as
`TEST_RUNNER_XVP_MATRIX=mkv-av1-opus,dash,live-ts`. On iOS, macOS and tvOS the debug matrix samples pixels and PCM submitted to the renderers, checks for a changing picture and non-silent audio, and verifies a paused seek on marked files. The frozen and silent fixtures must trigger the matching detectors. Native AVPlayer cases check enabled tracks and clock movement. The two signal controls also run through the Rust reader. Interrupted streams must resume and the four invalid, missing or excessive inputs must fail. See the [matrix audit](../../../lab/README.md) to check a log against the catalogue. Test the screen, speakers, battery cost and sustained frame rate separately.

## Updating an app

### Updating an iOS integration

Interfaces can change before 1.0. Pin the exact version and both package ZIP
digests. Keep the previous pair for rollback. Never combine Swift
sources from one revision with a bridge or headers from another.
The bridge symbol prefix identifies the private calling convention.
It does not specify a public release or guarantee binary compatibility.

For an update, review the [public API snapshot](../public-api.txt) in the
source checkout and rebuild the app. Keep existing call sites working
when adding options. If an API needs to change, introduce a replacement
and document the old and new calls before deprecation. Treat removal,
changed defaults, new cases in existing public enums and incompatible
persisted data as migration risks. Verify saved queues and bookmarks
on copies before switching. Test the previous client and your own
client on the new package. If either fails, restore the previous package
and saved data together.

### Updating a Mac integration

Use the same revision pinning, source compatibility and rollback procedure
on macOS. Compare [Mac declarations](../public-api-macos.txt) separately.
From a matching checkout run `cargo xtask macos-app` followed by
`cargo xtask macos-api`. Inspect the generated declaration list and
dependency inventory under `target/macos-api` before accepting a change.
Rebuild any Swift client with the matching XCFramework. Neither a matching
declaration list nor a successful rebuild proves saved data compatibility.
Test a copy of the user's queue and bookmarks on both versions.
