<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/svg/lockup-on-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="brand/svg/lockup-on-light.svg">
    <img alt="XVP" src="brand/png/lockup-on-light.png" width="232">
  </picture>
</h1>

<p align="center"><strong>An open source video player for the web, Apple platforms and Android.</strong></p>

<p align="center">
  <a href="https://github.com/xvpfoundation/xvp/actions/workflows/check.yml?query=branch%3Amain"><img alt="Check" src="https://github.com/xvpfoundation/xvp/actions/workflows/check.yml/badge.svg?branch=main"></a>
  <a href="https://app.codecov.io/gh/xvpfoundation/xvp"><img alt="Engine coverage" src="https://img.shields.io/codecov/c/github/xvpfoundation/xvp?label=engine%20coverage"></a>
  <a href="https://github.com/xvpfoundation/xvp/releases"><img alt="Release" src="https://img.shields.io/github/v/release/xvpfoundation/xvp"></a>
  <a href="https://www.npmjs.com/package/xvp-web"><img alt="npm" src="https://img.shields.io/npm/v/xvp-web"></a>
  <a href="https://central.sonatype.com/namespace/com.xvpfoundation.xvp"><img alt="Maven Central" src="https://img.shields.io/maven-central/v/com.xvpfoundation.xvp/xvp-android"></a>
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/xvpfoundation/xvp"></a>
</p>

XVP plays local files and network streams. One engine, written in Rust, runs in five players and in three SDKs that put the same playback into your own app.

**[Get the apps and SDKs](https://github.com/xvpfoundation/xvp/releases)** or [try it in your browser](https://xvp.app/).

| Platform | Needs                        | Player                   | SDK                                      |
| -------- | ---------------------------- | ------------------------ | ---------------------------------------- |
| Web      | A browser with WebAssembly   | [Web](apps/web/)         | [TypeScript](packages/xvp-web/README.md) |
| iOS      | iOS 18                       | [iOS](apps/ios/)         | [Swift](packages/xvp-apple/README.md)    |
| macOS    | macOS 15, Apple silicon      | [macOS](apps/macos/)     | [Swift](packages/xvp-apple/README.md)    |
| tvOS     | tvOS 18                      | [tvOS](apps/tvos/)       | [Swift](packages/xvp-apple/README.md)    |
| Android  | Android 8.0, ARM64 or x86-64 | [Android](apps/android/) | [Kotlin](packages/xvp-android/README.md) |

It plays HLS, DASH, Smooth Streaming, MP4, MOV, Matroska, WebM and AVI with its own readers. FFmpeg covers rarer formats. What decodes depends on the platform and the device, and each SDK guide lists the limits. Interfaces can change before 1.0, so pin the exact version.

## Build from source

Install the [tools](docs/development.md), then start a player from the root of the repository:

| Player       | Command                                                                       |
| ------------ | ----------------------------------------------------------------------------- |
| Web          | `npm ci && bash script/fetch-codecs.sh && npm run dev`                        |
| macOS        | `./script/build_and_run.sh`                                                   |
| iOS and tvOS | `cargo xtask apple`, then open the Xcode project in `apps/ios` or `apps/tvos` |
| Android      | `gradle -p packages/xvp-android :player:installDebug`                         |

## Read more

- [Documentation](docs/README.md): guides for the SDKs, development and testing
- [Architecture](ARCHITECTURE.md): how the platforms share one engine
- [Contributing](CONTRIBUTING.md): report a problem or send a change

## License

XVP is under the [MIT License](LICENSE) unless a file says otherwise. The [codec worker](codecs/worker.c) is under the [LGPL 2.1 or later](LICENSES/LGPL-2.1-or-later.txt). Third-party components keep their own licenses. Before you distribute a browser build, read the [codec checklist](codecs/DISTRIBUTION.md).
