# XVP apps

Five players, one for each platform. Each owns its interface and settings, and plays with the same SDK that other apps get. The finished ones are on the [releases page](https://github.com/xvpfoundation/xvp/releases).

To build one, run its command from the repository root. Each uses the SDK in this checkout and the same [Night Signal](../samples/showcase/README.md) film.

| App                 | Start here                                                                                                                                   | SDK                                         |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- |
| [Web](web/)         | [Install the web prerequisites](../docs/development.md#web-build), then run `npm ci` and `npm run dev`.                                      | [TypeScript and WASM](../packages/xvp-web/) |
| [iOS](ios/)         | Run `cargo xtask ios` and open [XVPIOS](ios/XVPIOS.xcodeproj/).                                                                              | [Swift](../packages/xvp-apple/)             |
| [macOS](macos/)     | Run `./script/build_and_run.sh`.                                                                                                             | [Swift](../packages/xvp-apple/)             |
| [tvOS](tvos/)       | Run `cargo xtask tvos` and open [XVPTV](tvos/XVPTV.xcodeproj/).                                                                              | [Swift](../packages/xvp-apple/)             |
| [Android](android/) | [Install the tools](../packages/xvp-android/docs/building.md#what-you-need), then run `gradle -p packages/xvp-android :player:installDebug`. | [Kotlin](../packages/xvp-android/)          |

[xvp.app](xvp-app/) is a sixth, much simpler player for browsers. It plays the files that people drop on it, with the player that the web SDK brings.

Vite serves shared assets from the web SDK. The Android Gradle project includes `apps/android` as its `:player` module, so Android Studio opens [packages/xvp-android](../packages/xvp-android/).
