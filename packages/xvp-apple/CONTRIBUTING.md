# Apple SDK

A Swift package for iOS, macOS and tvOS. `Sources/XVP` is Swift, and `XVPBridge.xcframework` is built from `crates/xvp-apple`.

- `Player/` has the public player and its routes, `Pipeline/` connects the engine in Rust with Apple's renderers, `View/` has the views, and `Downloads/` stores films and streams. `XVPPlayer` and the files beside it are the older player, which two of the routes still use.
- Decisions belong in Rust. `Pipeline` only carries out orders, and all of it runs on one queue. A new kind of news needs its key in `crates/xvp-apple/src/player.rs` and in `News.swift` in the same change.
- Rust also decides what belongs to a download (`xvp_core::download`). `DownloadWorker` loads it with a background session of the system, on one queue. A file gets its name only when all of it is there.
- Test against `MediaServer` with streams of `StreamMaker`. They need no network and no files in git.
- `cargo xtask macos` builds the bridge for this Mac. Build it again after a change to the Rust crate or its header.
- `public-api*.txt` records the public interface. `cargo xtask macos-api`, `ios-api` and `tvos-api` compare it.
- `Tests/XVPTests/Fixtures` is a link to `testdata/`. The packages for release hold copies of the files.
- `lab/apple/compat` holds fixed clients of the SDK. Do not edit them to make a check pass.

Check with `npm run check -- apple`. For the simulators, use `cargo xtask ios-sim-check` and `tvos-sim-check`. The [guide to building](docs/building.md#test) has the rest.
