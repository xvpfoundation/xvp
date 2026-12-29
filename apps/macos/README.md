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

## Watching a film

Open a file, folder or address from Welcome. Search Recents and press Return to resume. Control-click an item to start over or remove it. Choose a private window to keep a film out of Recents, saved positions and bookmarks. To start a private instance from Terminal, run `open -n target/macos/XVP.app --args --private`.

Drag the controls to move them. Control-click them or open **Settings › Controls** to choose which tools to show. The menu at the end holds the tools that don't fit. The side panel floats over the film without resizing the picture. In smaller windows it fits above the controls.

- Open **Audio** to adjust sync by up to five seconds for local files. Negative values play sound earlier and positive values play it later. Use the arrows for 10 ms steps or click the value to reset it.
- Drop subtitles on a film or drop the film and subtitles together. The Subtitles panel also accepts direct HTTPS links to subtitle files up to 2 MiB, or 32 MiB for Blu-ray subtitles (`.sup`).
- Search a text track to jump to a line, repeat it or synchronize it with the picture. Search covers the whole external file and lines already received from an embedded text track. Choose a subtitle track, then open **Subtitles › Second language** to add another embedded track, subtitle file or stream language. The engine can also show two bitmap tracks together. Adjust its delay separately in Subtitle Settings.
- Press <kbd>⌘B</kbd> to name a bookmark. Find it again under Playback or in the Chapters panel.
- Save a local playlist as a session to reopen the same item at the same time. Export an M3U playlist to share the order alone. Both formats contain file paths.
- Picture in Picture uses the system window. Text drawn by the app stays in the main window.

## Keys

Change the letter shortcuts in Settings. The menus show their own keys. These work in the window of a film too, and **Help › Keyboard Shortcuts** lists them:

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

The look follows macOS. Use its text styles, `.primary`, `.secondary` and `.tint`, and no colors or sizes of your own. What several views share is in [`Style.swift`](Sources/Views/Style.swift). `AccentColor` in `Assets.xcassets` fills switches and selected rows, so white words have to be readable on it. Use the same ultra thick material for the controls, sidebar and notices over video. Keep the opaque fallback for Reduce Transparency and Increase Contrast. Check labels over white video, saturated colors and a dark frame, both in front and in an inactive window.

A tap from the trackpad always goes with something that the viewer sees, such as a mark that the pointer rests on. [`Detents`](Sources/Model/Detents.swift) decides where a drag rests. Do not add taps for buttons, errors or anything that happens by itself.

Buttons, menus, keys and gestures all call the same methods of `Session`. Models are plain `@Observable` classes and take their storage as a parameter. Rules that another player needs too belong in the [engine](../../crates/CONTRIBUTING.md).

## Check it

```sh
cargo xtask macos-check
```

For playback stress tests, use a landscape movie followed by a portrait movie. Choose local, seekable clips longer than 15 seconds with silent audio. Add more paths to test switching codecs. Run these tests on a Mac with a display and no other Picture in Picture window open.

```sh
export XVP_STRESS_FILES="$(printf '%s\n' /path/to/landscape.mp4 /path/to/portrait.mp4)"
xcrun swift test --package-path apps/macos --no-parallel --filter PlaybackStressTests
XVP_PIP_PORTRAIT=/path/to/portrait.mp4 xcrun swift test --package-path apps/macos --no-parallel --filter NativePresentationTests
XVP_PIP_STRESS=1 xcrun swift test --package-path apps/macos --no-parallel --filter nativePictureInPicture
```

The last command repeats the landscape resize and return test 20 times.

To capture the system window during `PlaybackStressTests`, set `XVP_PIP_CAPTURE` to an existing folder. Add `XVP_INSPECT_PIP=1` to pause the first movie and compare its edges while resizing Picture in Picture. To capture the app's windows and side panels, run `PlaybackAppearanceTests` with `XVP_MOVIE` set to a local movie and `XVP_CAPTURE` set to an existing folder. Both kinds of capture require screen recording permission.
