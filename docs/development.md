# Building and testing XVP

Run these commands from the repository root. For a native build, follow the [player guides](../apps/README.md). The [Rust toolchain file](../rust-toolchain.toml) pins the compiler, formatting tools and WebAssembly target. Install Rust through rustup. If you have a local Rust installation under `.tools/`, run `. script/rust-env.sh` in your shell first.

## Web build

Use Node.js 24 or 26 with npm. Install Bash, Git, Python 3, a native C compiler, GNU Make, Meson, Ninja, pkg-config, tar, curl and shasum. Install the CLI version that matches the Rust bindings.

```sh
cargo install wasm-bindgen-cli --version 0.2.130 --locked --bin wasm-bindgen
npm ci
bash script/fetch-codecs.sh
npm run dev -- --host 127.0.0.1 --port 5173 --strictPort
```

`fetch-codecs.sh` downloads the published [codec modules](../codecs/README.md) and checks each against its digest. Leave it out to compile them yourself, which you have to after changing one of their sources. That build downloads Emscripten into `.tools/emsdk` if `emcc` is missing, and takes several GiB.

Open [the web player](http://127.0.0.1:5173/). Run `npm run wasm` after changing Rust code. Use `npm run build` to generate `dist/` and `npm run preview` to serve it locally. Use HTTP on loopback or HTTPS so the browser can load workers and WebAssembly.

## Apple platforms

Use a Mac with Apple silicon, Xcode 26 or later, Meson, Ninja, pkg-config and NASM. For iPhone and Apple TV, install a simulator in Xcode and add the Rust targets:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-tvos aarch64-apple-tvos-sim
```

Then build the engine. Do it again after each change to Rust code.

| Command             | Builds the engine for          |
| ------------------- | ------------------------------ |
| `cargo xtask macos` | This Mac                       |
| `cargo xtask ios`   | iPhone, iPad and the simulator |
| `cargo xtask tvos`  | Apple TV and the simulator     |
| `cargo xtask apple` | All of them                    |

The players have guides of their own: [iPhone and iPad](../apps/ios/README.md), [Mac](../apps/macos/README.md) and [Apple TV](../apps/tvos/README.md).

## Android

Use a Mac, or Linux on x86-64. Install the Android SDK with platform 37, build tools 36.0.0 and NDK 29.0.14206865, JDK 21, and Gradle 9.9.3 or later. Set `ANDROID_HOME`, add the Rust targets, and run the player on a device or an emulator:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
gradle -p packages/xvp-android :player:installDebug
```

Gradle builds the engine again whenever Rust code has changed. [Building the package](../packages/xvp-android/docs/building.md) explains the rest, such as the artifacts and the add-on with FFmpeg.

## Try a stream

With FFmpeg on your PATH, run `npm run streams` in a second terminal. Press **U** in the web player and enter one of these URLs.

| Stream                | URL                                 |
| --------------------- | ----------------------------------- |
| HLS on demand         | `http://127.0.0.1:5184/master.m3u8` |
| Live HLS              | `http://127.0.0.1:5184/live.m3u8`   |
| MPEG transport stream | `http://127.0.0.1:5184/channel.ts`  |

The server listens on the local machine. Stop it with Ctrl+C. For network faults or codec-specific inputs, use the [playback lab](../lab/README.md).

## Verify

GitHub runs one short Linux job for each pull request that is ready for review. It checks the formatting and the links in the guides, and tests the Rust crates and web adapters that the change can affect. Longer jobs build and test the site and the Android SDK, and build the Apple SDK with the Mac player. They run when a maintainer adds the label `check site`, `check android` or `check apple` to a pull request, or starts all three with `gh workflow run platforms.yml --ref <branch>`. Do that before a release and after a change that could break them. Playback on devices, the browser tests and the lab run on a computer, so check before you push.

`npm run check` runs the checks for whatever differs from the main branch. Name an area to choose it yourself: `npm run check -- core`, `web`, `apple`, `android`, `lab` or `site`. The table lists the separate steps.

| Change                         | Check                                                                                                                                |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| Shared engine                  | `cargo test --workspace --locked` and `cargo clippy --workspace --locked --all-targets -- -D warnings`                               |
| Streaming engine               | `npm run lab:prove` for a [long random run](testing.md)                                                                              |
| Repository formatting and lint | `npm run lint`, or `npm run check:style` for the formatting alone. `npm run format` repairs it                                       |
| Documentation                  | `node --test lab/shared/docs.test.mjs`                                                                                               |
| Public API of an SDK           | `npm run reference -- web`, `apple` or `android`, then commit the [reference](../apps/site/README.md#api-reference)                  |
| Web adapters                   | `npm run build` followed by `npm run test:wasm`                                                                                      |
| Web player                     | Install Chrome, then run `npm run test:browser -- showcase.spec.mjs`                                                                 |
| Web SDK archive                | `npm run test:package`, which packs and tests it, and the [distribution checks](../codecs/DISTRIBUTION.md#check-a-local-sdk-archive) |
| Apple SDK                      | [Swift tests](../packages/xvp-apple/docs/building.md#test)                                                                           |
| Android SDK                    | [Tests with and without a device](../packages/xvp-android/docs/building.md#test)                                                     |

The web player build and the SDK archive have different entry points. Test an embedded player against the packed module when changing the public interface.
