# Android SDK

Kotlin holds what belongs to an app on Android. The engine, the renderer and the decoders are Rust, and `crates/xvp-android` is the bridge between the two.

| Folder         | Holds                                                                                                         |
| -------------- | ------------------------------------------------------------------------------------------------------------- |
| `core/`        | `xvp-android`: the player with its state and queue, the network, and `XvpVideoView`                           |
| `ui/`          | `xvp-android-ui`: `VideoPlayer` and its parts for Compose, and `XvpPlayerView`                                |
| `session/`     | `xvp-android-session`: background sound, the notification, the lock screen, headsets and cars, without Media3 |
| `media3/`      | `xvp-android-media3`: a player as a `Player` of Media3, for media sessions                                    |
| `downloads/`   | `xvp-android-downloads`: films and streams on the disk, with the job and the service that load them           |
| `test/`        | `xvp-android-test`: a player on a simulated engine, for the tests of apps                                     |
| `ffmpeg/`      | `xvp-android-ffmpeg`: FFmpeg and dav1d. It has no code, and the bridge finds it by itself                     |
| `build-logic/` | What all modules share, such as the versions that an app needs and the publishing                             |
| `consumer/`    | An app with old tools that sees only what `gradle publish` puts into `build/repo`. Leave its versions old     |

The example app in `apps/android` is the module `:player` here.

- A command returns at once and never throws because of media, a server or a device. What goes wrong is a state.
- The position is no part of the state. Read it while drawing, or everything composes again for each picture.
- Kotlin and Rust change together: `Messages.kt` and `crates/xvp-android/src/wire.rs`. Both are tested with `crates/xvp-android/samples/messages.txt`.
- The public API is recorded in the `api/` folders. After a change on purpose run `gradle -p packages/xvp-android updateApi`, and read what is different.
- The Kotlin code in the [README](README.md) is in the tests of the modules, word for word. Change both.
- Gradle builds the native libraries before the Kotlin code. It needs `ANDROID_HOME` and the NDK, or finished ones with `-PxvpLibraries`.
- Everything has to work from Android 8.0 on. Do not install test builds on a device or emulator that someone else uses.

Check with `npm run check -- android`, which needs no device. [Building the package](docs/building.md) covers the tools, emulators and devices.
