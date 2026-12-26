# XVP documentation

## Play a file or stream

Get a player from the [releases](https://github.com/xvpfoundation/xvp/releases) or [open the web player](https://xvp.app/). To build one, choose the [web](../apps/web/README.md), [iOS](../apps/ios/README.md), [macOS](../apps/macos/README.md), [tvOS](../apps/tvos/README.md) or [Android](../apps/android/README.md) guide. Then use the bundled film or [start a local stream](development.md#try-a-stream).

## Add playback to an app

| SDK     | Start here                                                               | Source                                  |
| ------- | ------------------------------------------------------------------------ | --------------------------------------- |
| Web     | [Put a player on a page](../packages/xvp-web/README.md)                  | [TypeScript](../packages/xvp-web/src/)  |
| Apple   | [Play a video in SwiftUI](../packages/xvp-apple/README.md#play-a-video)  | [Swift](../packages/xvp-apple/Sources/) |
| Android | [Play a video in Kotlin](../packages/xvp-android/README.md#play-a-video) | [Kotlin](../packages/xvp-android/)      |

A coding agent finds the same as Markdown, and [a skill](../skills/xvp/SKILL.md) that says where to look. The [website](https://xvpfoundation.com/docs/agents/) shows how to add it to a project.

## Build and test XVP

- [Development setup](development.md) covers build tools, local servers and checks.
- [Testing](testing.md) explains how the engine is tested against bad networks, lying servers and damaged files.
- [Contributing](../CONTRIBUTING.md) says how to send a change, and [Maintaining](maintaining.md) how we handle it.
- [Releasing](releasing.md) lists what goes into a version and how to make it.
- [Architecture](../ARCHITECTURE.md) maps the Rust engine to the platform code.
- [Playback lab](../lab/README.md) explains how to reproduce a playback problem.
- [Codec builds](../codecs/README.md) and [distribution](../codecs/DISTRIBUTION.md) cover the browser worker, source archives and notices.
- [Night Signal](../samples/showcase/README.md) describes how to rebuild the sample film.
- [Website](../apps/site/README.md) covers the local preview and [brand guide](../brand/README.md).
