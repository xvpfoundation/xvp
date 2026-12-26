# XVP on iPhone and iPad

**Open a file or an address and watch it.**

The app is small on purpose. [`PlayerScreen.swift`](Sources/PlayerScreen.swift) shows everything that an app needs: a `Player`, a `PlayerView`, and one call to open something. The controls, the lock screen and Picture in Picture come from the [Apple SDK](../../packages/xvp-apple/README.md).

## Run it

You need a Mac with Apple silicon and the [tools for Apple platforms](../../docs/development.md#apple-platforms). Run this in the root of the repository:

```sh
cargo xtask ios
open apps/ios/XVPIOS.xcodeproj
```

Choose the scheme **XVPIOS** and a simulator or your device. A device also needs your signing team in the project settings.

## What is in it

| File                                               | What it does                                                 |
| -------------------------------------------------- | ------------------------------------------------------------ |
| [`XVPIOSApp.swift`](Sources/XVPIOSApp.swift)       | Starts the app                                               |
| [`HomeScreen.swift`](Sources/HomeScreen.swift)     | Opens a file or an address, and lists what was played lately |
| [`DownloadRow.swift`](Sources/DownloadRow.swift)   | Shows a download, and stops or continues it                  |
| [`Library.swift`](Sources/Library.swift)           | Remembers those films and where each of them stopped         |
| [`MediaAddress.swift`](Sources/MediaAddress.swift) | Reads an address, or says why it is refused                  |
| [`PlayerScreen.swift`](Sources/PlayerScreen.swift) | Plays one film, with a button for subtitles from a file      |

Other apps can share a film or a song with it. Files stay where they are. The app keeps a bookmark, so it finds a file again after it was moved. It refuses addresses with a password, because they would end up in the list.

Swipe an address in the list to the right to download it. It then plays without a network, and iOS goes on with the download while the app is in the background.

## Check it

```sh
cargo xtask ios-check
```
