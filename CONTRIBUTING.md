# Contributing to XVP

One Rust engine does the work, each platform has an SDK around it, and the players in `apps/` are built on the SDKs. [ARCHITECTURE.md](ARCHITECTURE.md) explains the design, and [Building and testing](docs/development.md) lists the tools you need.

## Report a problem

Open an issue with the app or SDK and its version, the device and system, the format, the steps, and what you saw or heard. For a seek or a track switch, add the playback time. Share only media that you may publish, and remove tokens, signed addresses and private host names from logs and screenshots.

Report a vulnerability [in private](SECURITY.md).

## Find your area

Read the guide of an area before you change it.

| Area    | Folders                                                           | Guide                                               | Check                      |
| ------- | ----------------------------------------------------------------- | --------------------------------------------------- | -------------------------- |
| Core    | `crates/xvp-{core,native,sound,picture,cipher}`, `xtask`          | [Crates](crates/CONTRIBUTING.md)                    | `npm run check -- core`    |
| Web     | `packages/xvp-web`, `crates/xvp-web*`, `apps/{web,xvp-app}`       | [Web SDK](packages/xvp-web/CONTRIBUTING.md)         | `npm run check -- web`     |
| Apple   | `packages/xvp-apple`, `crates/xvp-apple`, `apps/{ios,macos,tvos}` | [Apple SDK](packages/xvp-apple/CONTRIBUTING.md)     | `npm run check -- apple`   |
| Android | `packages/xvp-android`, `crates/xvp-android*`, `apps/android`     | [Android SDK](packages/xvp-android/CONTRIBUTING.md) | `npm run check -- android` |
| Lab     | `lab`, `crates/xvp-lab`                                           | [Lab](lab/CONTRIBUTING.md)                          | `npm run check -- lab`     |
| Site    | `apps/site`, `brand`                                              | [Site](apps/site/CONTRIBUTING.md)                   | `npm run check -- site`    |

The [players](apps/CONTRIBUTING.md) have a guide of their own.

## Borders

Code points one way: apps → SDKs → bridges → core. Only tests and the lab may read across areas. `cargo xtask borders` finds imports that break this, by the rules in [`check.rs`](xtask/src/check.rs).

- The core knows no platform, and no other crate of the workspace.
- An app uses only the public API of its SDK. If something is missing, add it to the SDK.
- An SDK never reads from an app or the lab.
- Test clips that more than one area needs are in `testdata/`.

## Send a change

1. Keep it focused, and finish it across all areas it touches: engine, bridge, SDKs and players.
2. Add a test that fails without a fix.
3. Update the guide when an API, a build command or a supported behavior changes. Document everything public in the code, and run `npm run reference` for the [API reference](apps/site/README.md#api-reference).
4. Run `npm run check`. It checks each area that differs from the main branch. GitHub tests no playback on devices or in browsers, so say in the pull request what you checked and on which platforms.

`packages/xvp-web/generated`, `packages/xvp-web/public/codecs` and `XVPBridge.xcframework` are built. Never edit them. Add no large media to git.

Contributions are under the [license](LICENSE) of the files they change.
