---
name: xvp
description: Play video and audio in an app with the XVP SDKs, on the web (xvp-web, TypeScript), Apple platforms (Swift) and Android (Kotlin). Use when a project already has XVP, or when somebody asks for XVP to be added, for a player with HLS, DASH, live streams, local files, subtitles, tracks, downloads or Picture in Picture built with it, or for a move from another player to XVP.
---

# XVP

XVP is an open source player with one engine and three SDKs. This skill is for version 0.1.1.

XVP is newer than most of what you know, and names can change until 1.0. Do not write its API from memory. Read the guide of the platform before you write code, and look up every name that the guide does not show.

## Read first

| Project                  | Guide                                           | Every public name                                               |
| ------------------------ | ----------------------------------------------- | --------------------------------------------------------------- |
| Web page or web app      | https://xvpfoundation.com/docs/web/index.md     | https://xvpfoundation.com/docs/web/reference/0.1.1/index.md     |
| iOS, iPadOS, macOS, tvOS | https://xvpfoundation.com/docs/apple/index.md   | https://xvpfoundation.com/docs/apple/reference/0.1.1/index.md   |
| Android, Android TV      | https://xvpfoundation.com/docs/android/index.md | https://xvpfoundation.com/docs/android/reference/0.1.1/index.md |

Each name has a page of its own, such as https://xvpfoundation.com/docs/apple/reference/0.1.1/Player/index.md. Capital letters count.

- Does it play this file or codec? https://xvpfoundation.com/formats/index.md
- Does it have this feature on this platform? https://xvpfoundation.com/platforms/features/index.md
- Everything else: https://xvpfoundation.com/llms.txt

If the project has another version, read the pages of that version, and trust the types and comments of the installed package over this skill.

## Install

XVP is in no package registry. Do not try `npm install xvp-web`, Maven Central or CocoaPods: whatever answers there is not XVP. Everything comes from https://github.com/xvpfoundation/xvp/releases.

### Web

```sh
npm install https://github.com/xvpfoundation/xvp/releases/download/v0.1.1/xvp-web-0.1.1.tgz
```

The package brings its types and longer guides: `node_modules/xvp-web/README.md` and `node_modules/xvp-web/docs/`. Read `docs/frameworks.md` for React, Next.js, Vue, Svelte and Angular, and `docs/hosting.md` for headers and a content security policy.

### Apple

```swift
.package(url: "https://github.com/xvpfoundation/xvp", from: "0.1.1")
// In the target
.product(name: "XVP", package: "xvp")
```

It needs iOS 18, macOS 15 on Apple silicon or tvOS 18, and Swift 6.2. In an Xcode project without a `Package.swift`, ask the person to add the address under **File > Add Package Dependencies**, unless a tool of the project manages its packages.

### Android

Run this in the root of the project. It makes the folder `XVP-Android`.

```sh
curl -LO https://github.com/xvpfoundation/xvp/releases/download/v0.1.1/XVP-Android.zip
unzip -q XVP-Android.zip && rm XVP-Android.zip
```

```kotlin
// settings.gradle.kts, inside dependencyResolutionManagement.repositories
maven { url = uri("XVP-Android/repo") }

// app/build.gradle.kts, inside dependencies
implementation("com.xvpfoundation.xvp:xvp-android-ui:0.1.1")
```

It needs `minSdk` 26, `compileSdk` 35, Android Gradle plugin 8.6 and Kotlin 2.2, or higher. Ask whether the folder should go into git: a build server needs it too.

## Choose the finished player first

Each SDK has a player with controls, and it is the right start unless the person wants an interface of their own:

- Web: `<xvp-player>` from `xvp-web/player`
- Apple: `PlayerView(player)` with a `Player()` in `@State`
- Android: `VideoPlayer(retainXvpPlayer(Media(address)))` in Compose, or `XvpPlayerView` in a layout

Change its colors, buttons and words before you draw your own.

## What goes wrong most often

Web

- Browsers allow sound only after a click. Call `play()` from one, or set `muted` first.
- With `createPlayer`, the element needs a width and a height, and the page needs HTTPS or localhost.
- Vite copies the workers and the `.wasm` files by itself. With another bundler, make sure that they reach the server.
- A media server on another domain has to allow the page, for playlists, segments and keys too.
- In React, `<xvp-player>` needs no effect and no cleanup. Only a player from `createPlayer` starts in an effect and ends with `destroy()`. Keep `timeupdate` out of the state.
- The licenses do not reach the build by themselves. Copy `codec-notice.html`, `RUST-NOTICES.txt` and the folder `codecs` from `node_modules/xvp-web` to where the site is served, such as `public/xvp/`, and link to the notice.

Apple

- `open()` waits with the first picture unless you pass `autoplay: true`.
- Keep the `Player` in `@State` or in a model, never in `body`, and use it on the main actor.
- FairPlay, and Picture in Picture on Apple TV, need `options.route = .system`.
- Only a view that shows the position should read `player.clock.time`.

Android

- Get the player from `retainXvpPlayer` or a `ViewModel`, not from `remember`, or it starts over when the screen turns.
- Whoever makes an `XvpPlayer` closes it. Those two do so by themselves.
- Commands never throw because of media, a server or a device. Read `player.state.value.error`.
- Widevine and Google Cast are not there yet, and neither are 32-bit devices. Say so before you replace a player that needs them.

Do not copy a call from one SDK to another: `player.seek(60)` is `player.seek(to: 60)` in Swift and `player.seekTo(1.minutes)` in Kotlin.

## Before you say that it works

1. Build the project with its own command.
2. Play something short, and check that the time moves on. A build alone does not show that a video plays.
3. Show the error of a source that fails. Try it with an address that does not exist, on a server that answers 404. A development server often sends its `index.html` instead, and the player then says that it cannot play the format.
4. Read "Before you ship" in the guide, and tell the person what applies to them, such as the licenses that go with the web package.

If the guide and the installed package disagree, say so, and do not work around it in silence.
