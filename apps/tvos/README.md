# XVP on Apple TV

**A player for a remote.**

[`PlayerScreen.swift`](Sources/PlayerScreen.swift) is the whole player: a `PlayerView` that fills the screen. How it reacts to the remote is part of the [Apple SDK](../../packages/xvp-apple/README.md), so your app gets the same.

## Run it

You need a Mac with Apple silicon and the [tools for Apple platforms](../../docs/development.md#apple-platforms). Run this in the root of the repository:

```sh
cargo xtask tvos
open apps/tvos/XVPTV.xcodeproj
```

Choose the scheme **XVPTV** and an Apple TV simulator. **Play** opens the film that comes with the app, and **Open address** plays a file or a stream from the network.

## The remote

| Press         | What it does                                                      |
| ------------- | ----------------------------------------------------------------- |
| Play/Pause    | Play or pause, with or without controls on the screen             |
| Select        | The same, and shows the controls                                  |
| Left or right | Go back or forward. Several presses in a row go further each time |
| Swipe         | While paused, look for a place. A slow finger is more exact       |
| Down          | From the timeline to subtitles, sound, quality and speed          |
| Back          | Hide the controls, and leave the film with the next press         |

While the film is paused, left and right look for a place as well, with a small picture of it above the timeline. Select or Play/Pause plays from there, and Back goes back to where the film stands.

## Match the television

`matchesDisplayMode()` asks the Apple TV to switch the television to the frame rate and the range of a film. It happens only if **Match Content** is on in the settings of the Apple TV. No simulator can show it.

## Check it

```sh
cargo xtask tvos-check
```

It picks a simulator by itself. Set `XVP_TV_SIMULATOR="id=…"` to choose one from `xcrun simctl list devices available`.
