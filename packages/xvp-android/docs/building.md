# Building the package

All commands run from the repository root.

## What you need

| Component   | Requirements                                                          |
| ----------- | --------------------------------------------------------------------- |
| Computer    | A Mac, or Linux on x86-64                                             |
| Android SDK | Platform 37, build tools 36.0.0, NDK 29.0.14206865 and platform tools |
| Build       | Gradle 9.9.3 or later, JDK 21, and Rust through rustup                |
| The add-on  | Meson, Ninja, NASM and pkg-config. The check and a release need them  |

Set `ANDROID_HOME` to the Android SDK, and add two targets to Rust:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
```

If you keep the tools in `.tools/`, `. script/rust-env.sh` finds them.

## Build and run

Open `packages/xvp-android` in Android Studio, or run the [example app](../../../apps/android/README.md) from here:

```sh
gradle -p packages/xvp-android :player:installDebug
adb shell am start -n com.xvpfoundation.xvp.android/.MainActivity
```

The app uses the SDK from source, and Gradle builds the native libraries as well whenever Rust code has changed. If you change only Kotlin, build them once and hand them over. Then Gradle needs neither Rust nor the NDK:

```sh
cargo xtask android --out "$PWD/target/xvp-android/libraries"
gradle -p packages/xvp-android testDebugUnitTest -PxvpLibraries="$PWD/target/xvp-android/libraries"
```

`cargo xtask android-ffmpeg` builds the library of the add-on. It gets the sources of FFmpeg and dav1d, checks them and compiles both, which takes some minutes the first time. Only the module `ffmpeg` needs it, and `-PxvpFfmpegLibraries` hands over a finished one.

## Test

Most of the player needs no device: its rules, the engine, the renderer and the controls all run on your computer.

| What                                                                  | It needs | Run it                                                                             |
| --------------------------------------------------------------------- | -------- | ---------------------------------------------------------------------------------- |
| State, queue, network and controls, on the JVM                        | Nothing  | `gradle -p packages/xvp-android testDebugUnitTest`                                 |
| Engine and renderer, with decoders and sound devices that fail        | Nothing  | `cargo test -p xvp-native -p xvp-android`                                          |
| Everything that needs no device, with lint, the public API and an app | Nothing  | `npm run check -- android`                                                         |
| Decoders, surfaces, sound, sessions, the example app                  | A device | `gradle -p packages/xvp-android connectedDebugAndroidTest`                         |
| The same for `core` after R8                                          | A device | `gradle -p packages/xvp-android -PxvpMinified :core:connectedReleaseAndroidTest`   |
| An app with the published artifacts plays a clip to its end           | A device | `ANDROID_SERIAL=emulator-5554 sh lab/android/android-consumer.sh`, after the check |

A device can be an emulator. Most differs between the oldest version and the newest, so use one with Android 8.0 and one with Android 17. Do not install test builds on a device or emulator that someone else uses.

An emulator decodes on the processor of your computer. It shows that something works and says nothing about the speed of a phone. When the computer is busy, a test that fails once is no proof. From Android 17 on, an app has to ask before it may reach your computer. `adb reverse tcp:5185 tcp:5185` brings the [lab server](../../../lab/README.md) to `http://127.0.0.1:5185` on the device instead.

`npm run check -- android` publishes to `build/repo`, builds the app in [consumer](../consumer/) from it, and looks at the native library: its size, what it shows to others, how it is protected, and whether it names a place on your computer. That app has older tools than we have, on purpose. With `platforms;android-35` installed, it is also built with the oldest SDK that we allow.

## Change the public API

What an app can use is recorded in the `api` folder of each module, and the check fails if the code differs. After a change on purpose, record it and read what is different:

```sh
gradle -p packages/xvp-android updateApi
git diff 'packages/xvp-android/*/api'
```

The Kotlin code of the [README](../README.md) is in the tests, word for word. Change both, or `node --test lab/shared/docs.test.mjs` fails.

## Make the artifacts

With `zip` and `unzip` installed, this builds everything in a folder of its own, from an archive of the sources and not from your checkout:

```sh
XVP_ANDROID_ARTIFACTS="$PWD/artifacts/android" cargo xtask android-pack
cd artifacts/android
shasum -a 256 -c XVP-Android.sha256
unzip XVP-Android.zip
```

| File                      | Holds                                                                                                     |
| ------------------------- | --------------------------------------------------------------------------------------------------------- |
| `XVP-Android.zip`         | A Maven folder with all artifacts, and the licenses of the engine and of the add-on                       |
| `XVP-Android.apk`         | The [example app](../../../apps/android/README.md), without the add-on                                    |
| `XVP-Android-sources.zip` | All that they were built from, with the sources of FFmpeg and dav1d                                       |
| `XVP-Android-symbols.zip` | The native libraries of the engine and of the add-on with the lines of their code, to read a crash report |

The same sources give the same native libraries in any folder. Nothing leaves your computer.

Two keys turn the files into a release:

- `XVP_SIGNING_KEY` is the name of a key that `gpg` knows. It signs each file as Maven Central asks for.
- `XVP_ANDROID_KEYSTORE` is the file with the key of the app, and `XVP_ANDROID_KEYSTORE_PASSWORD` opens it. Android only updates an app whose key stays the same.

Without them, the task still makes everything and names what is missing for a release. The app is then called `XVP-Android-unsigned.apk`, and no device installs it.

To try your checkout in an app of yours without packing it, run `gradle -p packages/xvp-android publish` and name `packages/xvp-android/build/repo` as its Maven folder.
