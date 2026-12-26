# XVP playback lab

Use the lab to reproduce a codec problem, test a seek or interrupt a live stream. The [generator](../crates/xvp-lab/src/fixtures.rs) creates local media from [Night Signal](../samples/showcase/README.md). The web dashboard uses the player built in `dist/`.

## Run

Complete the [web setup](../docs/development.md#web-build). Install Chrome and put FFmpeg and FFprobe on PATH. The [codec matrix](../crates/xvp-lab/src/matrix.rs) requires encoders including libx264, libx265, libvpx, libsvtav1, libopus and libmp3lame.

```sh
npm run lab:generate
npm run lab
```

Open [the dashboard](http://127.0.0.1:5185/) to select a case. Use [the player](http://127.0.0.1:5185/player) to try the film without test markers. Stop the server with Ctrl+C when finished.

For native tests that only need the media server, run `node lab/shared/server.mjs --media-only`. Follow the [Apple](../packages/xvp-apple/docs/building.md#test) or [Android](../packages/xvp-android/docs/building.md#test) guide to connect a simulator or device.

## Automated checks

| Command                                                 | Purpose                                                                           |
| ------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `npm run lab:test`                                      | Verify fixtures and test the server, dashboard and player interactions            |
| `npm run lab:run`                                       | Run the default playback and recovery checks                                      |
| `npm run lab:run -- --case 1080p60 --jobs 1 --repeat 5` | Repeat one case sequentially                                                      |
| `npm run lab:run -- --full`                             | Run the full catalogue                                                            |
| `npm run lab:installed -- --case live-hls`              | Check playback in an installed browser                                            |
| `npm run lab:sync -- --seconds 60 --browser chrome`     | Measure whether picture and sound stay together                                   |
| `npm run lab:hammer -- 1 100000`                        | Send events in a wrong order to a session, from a seed and with a number of steps |
| `npm run lab:compare -- before.json after.json`         | Compare two reports of `lab:run`. It fails if a result got worse                  |

For installed browsers, open the printed URL, click **Start checks** and keep the tab visible. Leave the player volume on. The audio probe measures the signal before a silent output.

## Android

Start the media server as above, and [build the tests](../packages/xvp-android/docs/building.md) of the SDK. Several devices share the work.

| Command                                                   | Purpose                                                    |
| --------------------------------------------------------- | ---------------------------------------------------------- |
| `lab/android/catalogue.py emulator-5554 emulator-5556`    | Play the full catalogue through the public API of the SDK  |
| `lab/android/catalogue.py emulator-5554 --titles 1080p60` | Play one case                                              |
| `node lab/android/storm.mjs --device emulator-5554`       | Play films and live shows while the servers fail at random |

## Reading results

Most video fixtures have five squares in the upper left. They encode playback time in quarter-second steps so a probe can check the decoded picture after a seek. A changing clock alone cannot establish that the video advanced.

Generated media and reports stay in `.lab/`. The cache key includes the sample, generator source and FFmpeg build. To verify a cached set, run `sh script/lab.sh verify .lab/<key>` with the directory printed by `npm run lab:generate`.

## Optional decoder samples

After `npm run build`, run `node --test lab/web/extra-codecs.mjs`. The test checks FFprobe metadata and forces software playback in an isolated browser for each case. It measures the marked picture or sound after seeking. Missing encoders cause the affected checks to skip.
