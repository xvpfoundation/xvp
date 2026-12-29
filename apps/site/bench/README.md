# Playback comparison

These optional local runners produce the rows in `src/playback.csv`. The site builds from the recorded data without a browser, network access or native toolchains. Run from `apps/site` on an Apple Silicon Mac with the repository's Playwright dependency, Chrome, Swift 6.2+, VLC 3.0.24, Gradle and the native XVP builds available.

Build the [Web SDK](../README.md) with `npm run pack:web` from the repository root before running the browser comparison. Start the lab server with `node lab/shared/server.mjs --media-only` from the repository root if it isn't already running. Use the same marked file for each SDK. The recorded file has SHA-256 `e39a53b7dfe6be5ee556d605b73c98db9fbfa06590455c8a4ffde260a671d0e4`. We used this clip on an Apple M4 Pro. We recorded `src/playback.csv`, `src/motion.csv` and `src/downloads.csv` on 2026-12-29 with XVP Apple 0.3.1 and XVP Web 0.3.1. The web runtime ID in `sdk/runtime.json` is `501d06b70aa2677a7c76b5e9f9d17c598cb23648d22b4019d94a50e95549ab7f`.

```sh
mkdir -p .cache/bench
curl -fsS http://127.0.0.1:5185/media/1080p60.mp4 -o .cache/bench/clip.mp4
shasum -a 256 .cache/bench/clip.mp4
curl -fsSL https://registry.npmjs.org/shaka-player/-/shaka-player-5.3.9.tgz | tar -xzO package/dist/shaka-player.compiled.js > .cache/bench/shaka.js
curl -fsSL https://registry.npmjs.org/video.js/-/video.js-8.24.2.tgz | tar -xzO package/dist/video.min.js > .cache/bench/video.js
node playback.bench.mjs .cache/bench/clip.mp4 > .cache/bench/web.csv
mkdir -p .cache/bench/hls .cache/bench/dash .cache/bench/stream
curl -fsSL https://registry.npmjs.org/hls.js/-/hls.js-1.7.5.tgz | tar -xzO package/dist/hls.min.js > .cache/bench/hls/hls.js
curl -fsSL https://registry.npmjs.org/dashjs/-/dashjs-5.3.0.tgz | tar -xzO package/dist/modern/umd/dash.all.min.js > .cache/bench/dash/dash.js
ffmpeg -i .cache/bench/clip.mp4 -c copy -f dash -seg_duration 0.8 -use_template 1 -use_timeline 0 -hls_playlist 1 -adaptation_sets "id=0,streams=v id=1,streams=a" .cache/bench/stream/manifest.mpd
node playback.bench.mjs .cache/bench/clip.mp4 6 hls >> .cache/bench/web.csv
node playback.bench.mjs .cache/bench/clip.mp4 6 dash >> .cache/bench/web.csv
python3 bench/apple.py .cache/bench/clip.mp4 > .cache/bench/apple.csv
python3 bench/apple.py .cache/bench/stream hls >> .cache/bench/apple.csv
```

The Mac runs need the screen on and unlocked, because they wait for the picture that the system has on display. The start counts until that picture is there, even if the player still loads what it needs to play on. Shut simulators down a few minutes before. Right after that, AVPlayer took 390 ms to start instead of 240.

There are no Android rows yet. The harness in [`lab/android/compare`](../../../lab/android/compare/METHOD.md) compares the SDK with Media3, with films, scenes and rows of its own. For the page to show its results, add the platform in `benchmark.mjs` and its rows here.

```sh
head -1 src/playback.csv > .cache/bench/results.csv
cat .cache/bench/{web,apple}.csv >> .cache/bench/results.csv
```

The `hls` and `dash` modes serve the same clip, repackaged without re-encoding, as one rendition with separate video and audio tracks. The runner delays each stream request by 40 ms and limits all stream responses together to 50 Mbps. Their rows use the platforms `web-hls` and `web-dash`. `apple.py` serves the same stream over the same link, and its rows use the platform `apple-hls`.

The page takes the middle of the six runs, and for seeking first the middle of the four jumps of a run. The interval is the exact one of the sign test, which for six runs is their whole range. A difference from another player counts only if it points the same way in every round, and if it is at least 100 ms for startup and seeking or 10% for memory and size.

Review all 102 data rows before replacing the published CSV. Run each platform separately, alternate player order, and keep the machine idle. Each row represents one fresh process. Four seeks alternate direction and land in the middle of different 250 ms picture markers. Times include observation and polling. They do not measure display refresh, except that the Mac runs of XVP and AVPlayer end with the picture on display. Memory is a single process snapshot per run, including harness costs. See `benchmark.mjs` for platform-specific measurements and limits. For a new environment or ranking, update the chart text, version labels and tests with the data.

## Seeking during playback

With the same files in place, install the WebKit build for the repository’s Playwright version. Run this separately from all other tests.

```sh
../../node_modules/.bin/playwright install webkit
node playback.bench.mjs .cache/bench/clip.mp4 6 motion > .cache/bench/motion.csv
```

Check all 24 rows before copying the file to `src/motion.csv`. XVP plays muted HLS and DASH in fresh Chrome and Playwright WebKit processes, reversing the order every round. The clip, link and four targets are the same as for paused seeks. After the first change of marker we jump and poll the picture every 5 ms. Both times start at the jump. The first ends at the target marker and the second when the next marker appears in the playing state. That marker is 125 ms of video past the target. A missed marker fails the run. Jumps may be buffered.

Take the median of the four times in each run, then the median of the six runs. Sum the browser’s `droppedVideoFrames` and `totalVideoFrames` across the six sessions, from startup through the last marker. These counters vary by browser and cannot see every missed display refresh. The runs measure XVP alone and do not enter the player comparisons.

## Format comparison

`src/formats.csv` holds one row per platform, file, player and round. `formats.bench.mjs` produces the `web` rows and `formats.native.mjs` the rows for the other platforms. Both need an FFmpeg build with the encoders named in `formats.bench.mjs`. On first use they write 24 three-second files to `.cache/bench/formats`. Each file shows a red, a green and a blue block for one second each over a 1 kHz tone.

```sh
node formats.bench.mjs 3 > .cache/bench/formats-web.csv
node formats.native.mjs macos 3 > .cache/bench/formats-macos.csv
node formats.native.mjs ios "$IPHONE_SIMULATOR" 3 > .cache/bench/formats-ios.csv
node formats.native.mjs tvos "$TV_SIMULATOR" 3 > .cache/bench/formats-tvos.csv
ANDROID_SERIAL=emulator-5580 node formats.native.mjs android 3 > .cache/bench/formats-android.csv
head -1 .cache/bench/formats-web.csv > .cache/bench/formats.csv
tail -n +2 .cache/bench/formats-web.csv >> .cache/bench/formats.csv
cat .cache/bench/formats-{macos,ios,tvos,android}.csv >> .cache/bench/formats.csv
grep '^android,.*,ExoPlayer,' src/formats.csv >> .cache/bench/formats.csv
```

`picture` is 1 when the player's output showed the three colors in order. `sound` is 1 when its sound carried the tone. The site counts a file for a player only when every round has both. The platforms and their method text are in `platforms` in `formats.mjs`. Update that text when a device, system or SDK version changes.

The browser run needs the packed Web SDK, the pinned `shaka.js` and `video.js` from above and Chrome. Each row is one file in one player in a fresh Chrome process. XVP is heard at the node it connects to the speakers, the other players through a media element source. The tone counts when the loudest frequency is within 60 Hz of 1 kHz in five readings. Pass file names after the round count to run a subset. Set `XVP_FFMPEG=off` to see what XVP plays [without FFmpeg](../../../packages/xvp-web/README.md#play-without-ffmpeg). Those rows name the player `XVP without FFmpeg` and leave the other players out.

The native runs use one test process per round, with a new player for each file. The tone counts when five windows of 2048 samples are louder than -60 dBFS with at least half of their energy at 1 kHz. The runner copies the files to a temporary folder first, because test hosts and simulators cannot read every folder. If a file takes the process down, the runner tries the remaining files again and counts a file with no result as not playing.

The Apple runs use the opt-in `formatSupport` test in `packages/xvp-apple`. XVP opens the file with automatic decoding. When it uses its own reader, the test looks at the pictures and the PCM that XVP submits to the display layer and the audio renderer. When XVP uses the system player, and for AVPlayer itself, the test reads `AVPlayerItemVideoOutput` and an audio processing tap on the item. Run `cargo xtask macos` before the macOS run. Run `cargo xtask ios-sim-check` and `cargo xtask tvos-sim-check` before the simulator runs, with `XVP_SIMULATOR` or `XVP_TV_SIMULATOR` set to `id=` and the same simulator. They build the SDK for that simulator and leave the test package that the runner reuses. Boot the simulator and let it settle before recording.

The Android run uses `FormatSupport.kt` in `packages/xvp-android/core` on a disposable arm64 emulator. Build the test app first with `gradle -p packages/xvp-android :core:assembleDebugAndroidTest` and set `ANDROID_HOME`. The runner installs it and copies the files into the test app's own storage. The test reads the picture with `PixelCopy` from the video surface, and the sound from all that the device plays. It plays the files only with XVP. The rows of ExoPlayer were recorded separately, through a `TeeAudioProcessor` in front of the audio track and with the system's software video decoders, because the emulator's hardware H.264 decoder failed on real input.

Simulators and the emulator use this Mac's decoders, not a device's. Record on hardware before making a claim about a phone, tablet or television.

### Without FFmpeg

`src/formats-without-ffmpeg.csv` has the same columns as `formats.csv` and only rows of the player `XVP`, with FFmpeg switched off. A platform may be missing. For the web, run `XVP_FFMPEG=off node formats.bench.mjs 3`. The Apple runs record both at once. In both cases the rows of the player `XVP without FFmpeg` belong in this file under the name `XVP`. The page adds a line "XVP without FFmpeg" to each platform in the file.

## Code downloads

`src/downloads.csv` says how much code each player loads for each of the test files. It counts bytes and no time, so a busy computer does not matter. Record it again whenever the Web SDK changes.

```sh
node formats.bench.mjs downloads > src/downloads.csv
```

## Streaming under network trouble

[The method](../../../lab/compare/METHOD.md) was fixed before the first result. The comparison needs the packed Web SDK, the four other players from above and an idle computer with its power supply connected. Close all other programs, simulators included, and keep the lid open. The program refuses to start while other work takes 15% of the processors.

```sh
npm run pack:web
node lab/compare/compare.mjs --out .lab/proof/network.csv
node lab/compare/report.mjs .lab/proof/network.csv
```

It writes how long is left. After a stop, the same command goes on where it was. It refuses to add to a file that was begun with another version of a player, the browser or the program itself. Before you trust the results, look at `network.json` and the CSV:

- `wrong` is 0 in every row. Otherwise the test did not read the pictures well.
- `busy` is below 0.35, and `repeated` is short. A row with a higher value was tried three times.
- `load` stays low from the first round to the last.
- The versions, the commit of XVP and the date are the ones that you want to publish, and `trial` is false.

Then copy `network.csv` and `network.json` to `src/`. `network.raw` keeps every picture and request of each session. It is too large for the repository.
