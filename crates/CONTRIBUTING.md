# Crates

`xvp-core` decides: timing, buffering, stream selection, containers and captions. It does no input or output and knows no platform. The others connect it.

| Crate                      | Owns                                                                                           |
| -------------------------- | ---------------------------------------------------------------------------------------------- |
| `xvp-core`                 | Every playback decision. Depends on no other crate here                                        |
| `xvp-native`               | The player outside of a browser, and a renderer for systems that have none. No input or output |
| `xvp-sound`, `xvp-picture` | Decoders written for XVP                                                                       |
| `xvp-cipher`               | Opens segments that are locked with AES-128                                                    |
| `xvp-web`, `xvp-web-*`     | WebAssembly bindings of the web SDK, in modules that a page loads when it needs them           |
| `xvp-apple`                | C interface for iOS, macOS and tvOS (`xvp_apple_v1_*`)                                         |
| `xvp-android`              | The decoders, surfaces and sound devices of Android, and the messages to Kotlin                |
| `xvp-android-library`      | `xvp-android` as the library that an app loads. It has no code, only a level                   |
| `xvp-lab`                  | Command-line tools of the lab                                                                  |

- Put a rule that two platforms need into `xvp-core`, with a test beside it.
- After a change to a bridge, change its SDK too: Swift, Kotlin or TypeScript.
- What is no question of Android belongs in `xvp-core` or `xvp-native`, where a test needs no device, and not in `xvp-android`.
- `include/XVPBridge.h` is written by hand. Keep it equal to the Rust functions.
- Tests read shared clips from `testdata/`.
- Sort with `xvp_core::order`. The sort of the standard library adds about 3 KB for every type.
- What goes through every byte, sample or pixel belongs into a decoder or into `xvp-cipher`. The Android library builds `xvp-core` and `xvp-native` for size.
- The last crate of a library decides for all others whether loops work on several samples at once. Keep `xvp-android-library` at level 3.

Check with `npm run check -- core`. For a single crate, use `cargo test -p xvp-core`.
