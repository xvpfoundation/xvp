<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/svg/lockup-on-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="brand/svg/lockup-on-light.svg">
    <img alt="XVP" src="brand/png/lockup-on-light.png" width="232">
  </picture>
</h1>

[![Check](https://github.com/xvpfoundation/xvp/actions/workflows/check.yml/badge.svg?branch=main)](https://github.com/xvpfoundation/xvp/actions/workflows/check.yml?query=branch%3Amain)
[![Engine coverage](https://img.shields.io/codecov/c/github/xvpfoundation/xvp?label=engine%20coverage)](https://app.codecov.io/gh/xvpfoundation/xvp)
[![Release](https://img.shields.io/github/v/release/xvpfoundation/xvp)](https://github.com/xvpfoundation/xvp/releases)
[![License](https://img.shields.io/github/license/xvpfoundation/xvp)](LICENSE)

**XVP is an open source video player for the web, Apple devices and Android.**

Created by [Omar Albeik](https://omaralbeik.com/). Supported by [Harf Labs](https://harflabs.com/).

Play MP4, MOV, Matroska, WebM and AVI files or stream live and on-demand video over HLS, DASH and Smooth Streaming.

[**Try the demo**](https://xvpfoundation.com/) · [Download XVP](https://xvpfoundation.com/downloads/) · [Documentation](docs/README.md) · [Coding agents](https://xvpfoundation.com/docs/agents/) · [Benchmarks](https://xvpfoundation.com/benchmarks/)

Drop a video and its subtitles into [xvp.app](https://xvp.app/) to play them without uploading anything.

## Add XVP to your app

[![npm](https://img.shields.io/npm/v/xvp-web)](https://www.npmjs.com/package/xvp-web)
[![Maven Central](https://img.shields.io/maven-central/v/com.xvpfoundation.xvp/xvp-android)](https://central.sonatype.com/namespace/com.xvpfoundation.xvp)
[![Swift versions](https://img.shields.io/endpoint?url=https%3A%2F%2Fswiftpackageindex.com%2Fapi%2Fpackages%2Fxvpfoundation%2Fxvp%2Fbadge%3Ftype%3Dswift-versions)](https://swiftpackageindex.com/xvpfoundation/xvp)
[![Swift platforms](https://img.shields.io/endpoint?url=https%3A%2F%2Fswiftpackageindex.com%2Fapi%2Fpackages%2Fxvpfoundation%2Fxvp%2Fbadge%3Ftype%3Dplatforms)](https://swiftpackageindex.com/xvpfoundation/xvp)

The three SDKs and five players share one [Rust engine](ARCHITECTURE.md). Use the built-in controls or bring your own.

| SDK guide                                | Requirements                                  | Example apps                                                 |
| ---------------------------------------- | --------------------------------------------- | ------------------------------------------------------------ |
| [TypeScript](packages/xvp-web/README.md) | Browser with WebAssembly                      | [Web](apps/web/)                                             |
| [Swift](packages/xvp-apple/README.md)    | iOS 18+, macOS 15+ on Apple silicon, tvOS 18+ | [iOS](apps/ios/) · [macOS](apps/macos/) · [tvOS](apps/tvos/) |
| [Kotlin](packages/xvp-android/README.md) | Android 8.0+ on ARM64 or x86-64               | [Android](apps/android/)                                     |

[Features](https://xvpfoundation.com/platforms/features/) and [format support](https://xvpfoundation.com/formats/) vary by platform. APIs can change before 1.0, so pin the exact SDK version.

## Build from source

For the web player, [install the tools](docs/development.md#web-build) and run these commands from the repository root.

```sh
npm ci
bash script/fetch-codecs.sh
npm run dev
```

[Build a native player](apps/README.md) · [Test playback in the lab](lab/README.md) · [Contribute](CONTRIBUTING.md)

## License

XVP uses the [MIT License](LICENSE) unless otherwise noted. The [codec worker](codecs/worker.c) uses [LGPL 2.1 or later](LICENSES/LGPL-2.1-or-later.txt). Third-party licenses still apply. Read the [codec checklist](codecs/DISTRIBUTION.md) before distributing a browser build.
