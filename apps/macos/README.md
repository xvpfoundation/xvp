# XVP on Mac

**Drop a film, a song or a folder into a window.**

Every film has a window of its own, in the shape of its picture. The controls leave when nobody needs them. Subtitles next to a film show up by themselves, a film goes on where it stopped, and the episodes of a series follow each other.

The app is a Swift package on top of the [Apple SDK](../../packages/xvp-apple/README.md), so it also shows how to use the SDK without an Xcode project.

## Run it

You need macOS 15 or later and the [tools for Apple platforms](../../docs/development.md#apple-platforms). Run this in the root of the repository:

```sh
./script/build_and_run.sh
```

It builds the engine for this Mac, puts the app at `target/macos/XVP.app` and opens it. Add `--verify` to check that the app keeps running.

## Keys

The menus show their own keys. These work in the window of a film too, and **Help › Keyboard Shortcuts** lists them:

| Key                                     | What it does                      |
| --------------------------------------- | --------------------------------- |
| <kbd>Space</kbd>, <kbd>K</kbd>          | Play or pause                     |
| <kbd>←</kbd> <kbd>→</kbd>               | Go back or forward five seconds   |
| <kbd>J</kbd> <kbd>L</kbd>               | Skip as far as the buttons do     |
| <kbd>,</kbd> <kbd>.</kbd>               | One picture back or forward       |
| <kbd>⌥←</kbd> <kbd>⌥→</kbd>             | To the beginning or the end       |
| <kbd>0</kbd> to <kbd>9</kbd>            | To that tenth of the film         |
| <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>M</kbd> | Change the volume, or turn it off |
| <kbd>[</kbd> <kbd>]</kbd> <kbd>=</kbd>  | Slower, faster, normal speed      |
| <kbd>C</kbd>, <kbd>F</kbd>              | Subtitles, full screen            |
| <kbd>Page Up</kbd> <kbd>Page Down</kbd> | The file before or after this one |

On a trackpad, two fingers change the volume or move through the film. A pinch changes the size of the window, and a double tap with two fingers makes it as large as the screen. In full screen, a pinch enlarges the picture instead, and a drag moves it. Hold the forward button to play fast, and press harder to play faster.

A drag on the timeline rests at chapters, and a pinch at round sizes. The trackpad taps your finger when that happens. Hold <kbd>⌘</kbd> to move without these stops, or turn the taps off in the settings.

You can select and copy the words in a paused picture, and **Subtitles › Translate Subtitle** translates what is on the screen.

A window never shows a password from an address, so such addresses are refused. Finder offers the app under **Open With** for films, songs, playlists and subtitles. After a restart, no film opens by itself.

## How it is built

| Folder           | What it has                                                    |
| ---------------- | -------------------------------------------------------------- |
| `Sources/App`    | The application, its windows and its menus                     |
| `Sources/Model`  | `Session`, which is one window's film, and what the app stores |
| `Sources/Window` | The window, its size, its keys and its gestures                |
| `Sources/Views`  | What is drawn in a window                                      |

The look follows macOS. Use its text styles, `.primary`, `.secondary` and `.tint`, and no colors or sizes of your own. What several views share is in [`Style.swift`](Sources/Views/Style.swift). `AccentColor` in `Assets.xcassets` fills switches and selected rows, so white words have to be readable on it. Only controls and short notes lie on glass, with `.onGlass()`. Panels with a lot to read use `.onPane()`. Look at a change over a white film, and also in a window that is not in front, where glass is brighter.

A tap from the trackpad always goes with something that the viewer sees, such as a mark that the pointer rests on. [`Detents`](Sources/Model/Detents.swift) decides where a drag rests. Do not add taps for buttons, errors or anything that happens by itself.

Buttons, menus, keys and gestures all call the same methods of `Session`. Models are plain `@Observable` classes and take their storage as a parameter. Rules that another player needs too belong in the [engine](../../crates/CONTRIBUTING.md).

## Check it

```sh
cargo xtask macos-check
```
