# How XVP is tested

A player meets networks that fail, servers that lie and files that are damaged. These tests produce all of that on purpose. Every random test follows from a number, so a failure on one machine is the same failure on every other.

## The engine alone

The [engine](../crates/xvp-core/src/engine/mod.rs) opens no connection and reads no clock. Tests play an hour of video in milliseconds.

| Test                                                           | What it does                                                                                                                                                                                                               | Run it                                        |
| -------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------- |
| [Simulated player](../crates/xvp-core/src/engine/tests.rs)     | Plays films and live shows against a simulated network, output and viewer. It checks every command: nothing overlaps, nothing is skipped in silence, sound and picture of one moment stay together, and each session ends. | `cargo test -p xvp-core`                      |
| [Damaged input](../crates/xvp-core/tests/damaged.rs)           | Changes manifests, subtitles and media at random, and hands them to every reader. A reader may refuse an input. It may not crash, hang or return a time that makes no sense.                                               | `cargo test -p xvp-core --test damaged`       |
| [Hostile service](../crates/xvp-core/tests/damaged/service.rs) | Answers a whole engine with lies. The engine may give up. It may not flood the server, open an address outside the web or go on after it reported a failure.                                                               | The same command                              |
| [Damaged pictures](../crates/xvp-picture/tests/damaged.rs)     | Hands damaged video, packets in any order and noise to the picture decoders. They show what is left. After each of them, a good stream has to look as if it was the first one.                                             | `cargo test -p xvp-picture --test 'damaged*'` |
| [Damaged sound](../crates/xvp-sound/tests/damaged.rs)          | Hands damaged packets, packets in any order and noise to the decoders for FLAC, ALAC and ADPCM. A good stream after them has to sound as if nothing had happened.                                                          | `cargo test -p xvp-sound --test damaged`      |
| Long run                                                       | The five above with many more sessions and inputs.                                                                                                                                                                         | `npm run lab:prove`                           |
| [Same decisions](../xtask/src/same.rs)                         | Plays the same random sessions with the engine built for this computer, for WebAssembly, and for an iPhone simulator and an Android device if one is running. Every command has to be the same.                            | `npm run lab:same`                            |
| [Planted mistakes](../xtask/planted.txt)                       | Makes one mistake at a time in a copy of the engine, the file readers or the decoders for sound and pictures. A test has to notice each.                                                                                   | `npm run lab:plant`                           |

A failure names its number. To see one again, set it.

```sh
XVP_INPUT=20978 cargo test -p xvp-core --test damaged hostile
XVP_SHOW=2914 cargo test -p xvp-core --lib random_sessions -- --nocapture
XVP_BUG='clock of a service' npm run lab:plant
XVP_BUG=xvp-sound npm run lab:plant
XVP_BUG=xvp-picture npm run lab:plant
```

`XVP_SESSIONS` and `XVP_INPUTS` change how much the long run tries. `XVP_PART=2/6` makes only every sixth of the planted mistakes, so that several computers can share them. The long run and the planted mistakes leave a report in `.lab/proof`.

## The player for Android

Android has no renderer that keeps the clock, so [ours](../crates/xvp-native/src/render/mod.rs) does. Its tests need no device. They give it [decoders, displays and sound devices](../crates/xvp-native/src/render/testing.rs) with the habits of the real ones: they are late, get stuck, break, or lie about their delay. Then random trouble comes, and afterwards the right picture has to be there at the right time. The rules in Kotlin are tested in the same way, with [thousands of random stories](../packages/xvp-android/core/src/test/kotlin/com/xvpfoundation/xvp/StoriesTest.kt) and an engine that hears and answers late.

```sh
cargo test -p xvp-native -p xvp-android
XVP_SEED=17 cargo test -p xvp-native --lib after_any_trouble
gradle -p packages/xvp-android testDebugUnitTest
```

What is left for a device are its decoders, its surfaces, its sound and the system around the app. [Building the package](../packages/xvp-android/docs/building.md#test) covers emulators and devices.

## The sound decoders

XVP has decoders of its own in [xvp-sound](../crates/xvp-sound/src/lib.rs), written from the published standards. Real files use a small part of a format, so a mistake in the rest would go unnoticed for years. These tests turn the decoder around: it answers its own questions with random values and writes them down. The result is a valid stream that uses everything the format has.

[FFmpeg](../lab/shared/sound.mjs) decodes the same streams, and every sample has to be the same up to rounding:

```sh
npm run lab:sound -- --count 40
```

Where the two disagree, Apple's decoder and the text of the standard decide. So far that found mistakes in both. The streams leave out what FFmpeg reads differently than the standard says, and [the generator](../crates/xvp-sound/src/ac3/block.rs) lists it. A few streams and what FFmpeg makes of them are in [the repository](../crates/xvp-sound/tests/alike.rs), so `cargo test` compares them too.

Layers I and II of MPEG audio are the sound of old films and of television over the air. [Their decoder](../crates/xvp-sound/src/mpeg.rs) makes up streams in the same way, and FFmpeg has to hear the same:

```sh
cargo run -r -p xvp-sound --features lab --example layers -- 1 1000
cargo run -r -p xvp-sound --features lab --example layers -- song.mp2
```

The first number is the stream to start with, and the second how many. `XVP_KEEP` names a folder for the streams that differ. With a path, it compares that stream. The made-up ones keep to the standard. What it forbids and files have anyway, such as two channels with 32 kbit/s, has to play as well. For checksums in joint stereo of layer I, FFmpeg counts more bits than the frame stores, and ours follow the standard. FFmpeg does not read frames that do not say how fast they are. mpg123 does, but at 44.1 and 32 kHz it takes another table for them than the standard, and in layer I it misses the frame behind one with another length. ISO/IEC 11172-4 says how exact a decoder has to be. [A test](../crates/xvp-sound/src/mpeg/tests.rs) sends the sweep of that standard through ours, and allows a hundredth of its limits.

FLAC, ALAC and ADPCM have to be the same to the last bit. Their streams begin with some sound that the decoder is meant to find, and [an example](../crates/xvp-sound/examples/exact.rs) compares them with FFmpeg, or with Apple's `afconvert` if `XVP_APPLE=1` is set:

```sh
cargo run -r -p xvp-sound --features lab --example exact -- flac 1 1000
```

The kinds are `flac`, `alac`, `alac-odd`, `ima`, `ms` and `qt`. With the names of files instead, it compares recordings and measures how long they take. What only one of the two others reads is listed at [`Reader`](../crates/xvp-sound/src/alac/random.rs) and [`Kind`](../crates/xvp-sound/src/adpcm/random.rs). [Some streams](../crates/xvp-sound/tests/exact.rs) are in the repository, and [another test](../crates/xvp-sound/tests/damaged.rs) damages them: nothing may change in the packets after a broken one.

## The picture decoders

[xvp-picture](../crates/xvp-picture/src/lib.rs) decodes [MPEG-4 video](../crates/xvp-picture/src/mpeg4.rs), as Xvid and DivX files have it, and [JPEG pictures](../crates/xvp-picture/src/jpeg.rs), as films of cameras have them. The tests of the first work like those of the sound decoders. The decoder makes up short films that use everything the format has, with clocks of any speed, pictures that last longer than others and sizes that end within a block. FFmpeg decodes the same films, and every sample has to be the same up to rounding:

```sh
cargo run -r -p xvp-picture --features lab --example sketch -- 1 1000
```

The first number is the film to start with, and the second how many. With a third argument, the films use only some parts of the format, such as `between,quarters`. `XVP_KEEP` names a folder for the films that differ.

What FFmpeg reads in a way of its own is listed at [`Parts::odd`](../crates/xvp-picture/src/mpeg4/random.rs). Most entries were found by imitating it until all films were the same. A made-up film gets its times from the same clock as the decoder, so a mistake there could hide. Real clips with uneven times and two fields have to be compared as well when the [clock](../crates/xvp-picture/src/mpeg4/clock.rs) changes.

[A few films](../crates/xvp-picture/tests/alike.rs) that FFmpeg agreed with are in the repository, so `cargo test` needs no FFmpeg.

The JPEG decoder is turned around in the same way. Its films use every table, order of scans and restart that the standard allows, also what no camera does:

```sh
cargo run -r -p xvp-picture --features lab --example sketch_jpeg -- 1 1000
```

FFmpeg knows six ways to store colors, and [`Parts::odd`](../crates/xvp-picture/src/jpeg/random.rs) lists what else it reads in a way of its own. The decoder makes the colors of all others as coarse as a picture has them. A made-up film cannot find a mistake there, because both ways go through the same code, so [their tests](../crates/xvp-picture/src/jpeg/paint.rs) are calculated by hand. `djpeg` of libjpeg-turbo sees the same in each component, if a note of Adobe tells it to leave the colors alone. [A few films](../crates/xvp-picture/tests/alike_jpeg.rs) are in the repository here as well. A made-up film is never damaged, so the tests of [the decoder](../crates/xvp-picture/src/jpeg/tests.rs) draw simple pictures of their own, break them and say what has to be left.

MPEG-1 and MPEG-2 video, as DVDs, recordings of television and old films have it, has [a decoder of its own](../crates/xvp-picture/src/mpeg2.rs) and is checked in the same way. Its films are frames and single fields with every kind of prediction. In half of them, all samples of a block change by the same. That leaves nothing to round, so FFmpeg has to give the same pictures bit for bit:

```sh
cargo run -r -p xvp-picture --features lab --example sketch_mpeg2 -- 1 1000
```

The films avoid two places where FFmpeg does not follow the standard. It moves a macroblock that is left out only half as far if vectors count whole samples, and it takes a macroblock without any block for damage if the colors have all lines. [Tests](../crates/xvp-picture/src/mpeg2/tests.rs) hold our decoder to the standard there. They also cover the pictures without details that MPEG-1 has for searching, which FFmpeg refuses, and what a lost field or a damaged head costs.

## The web player without FFmpeg

An application can [turn FFmpeg off](../packages/xvp-web/docs/files.md#play-without-ffmpeg) and leave its files out. [One suite](../packages/xvp-web/tests/test-without-ffmpeg.mjs) serves the finished package without them and fails if the page asks for one. It plays the 24 files of the format comparison and compares each with a list of what has to come out: pictures and sound, pictures alone, or an error that names the reason. The same goes for streams, captions and previews. [Another test](../lab/web/transmux.test.mjs) converts HLS segments of many recorders and decodes them before and after, which has to give the same pictures and samples at the same times. The [unit tests](../packages/xvp-web/tests/without-ffmpeg.test.mjs) ask for every kind of work and then remove the check from one place after the other, which they have to notice.

```sh
node --test packages/xvp-web/tests/without-ffmpeg.test.mjs lab/web/transmux.test.mjs
npm run pack:web
XVP_TEST_MODE=production XVP_TEST_ONLY=checkWithoutFFmpeg node packages/xvp-web/tests/test-package.mjs
```

## The whole player in a storm

The [storm](../lab/shared/storm.mjs) plays films and live shows in real [browsers](../lab/web/storm.mjs), on [Android](../lab/android/storm.mjs) and in a window on the [Mac](../lab/apple/storm.mjs). The servers refuse, stall, cut off and damage what they send, and the network changes its speed, all at random. In a third of the films, two seconds are lost or broken on every server. Meanwhile a random viewer seeks, pauses, and changes speed and quality. On Android the viewer also leaves the app and comes back.

Every picture of these streams carries its number. The storm reads it from the screen and compares it with the time that the player reports, so a wrong picture cannot go unnoticed. A session also fails if the player stands still while it says that it plays, waits although it has enough, or does not reach the end.

```sh
npm run lab:storm -- --browser chrome,webkit,firefox --sessions 27 --seed 1
node lab/android/storm.mjs --device emulator-5554 --sessions 27 --seed 1
node lab/apple/storm.mjs --sessions 27 --seed 1
```

All of them need FFmpeg. After a change of the Rust code, the browsers need `npm run build` and the Mac needs `cargo xtask macos`. Android needs [its tests](../packages/xvp-android/docs/building.md). A session follows from its seed, but the time that a browser takes does not, so a failure can need a few tries to come back. The trace of every failure is in `.lab/proof/storm`.

## Every title of the lab on Android

The [catalogue](../lab/android/catalogue.py) plays each title of the playback lab through the public API of the Android SDK. It reads the time from the pictures, listens to what the device puts out, seeks, goes on, and waits for the end. What cannot play without FFmpeg has to say so.

```sh
node lab/shared/server.mjs --media-only
lab/android/catalogue.py emulator-5554
```

## Compare with other players

The [comparison](../lab/compare/compare.mjs) plays the same film under the same trouble in XVP and in other streaming players, for the benchmark page. [Its method](../lab/compare/METHOD.md) says what it measures and what decides. A full run takes hours on an idle computer. `--trial --rounds 1 --conditions outage --jobs 1` tries one condition on a busy one, and the site refuses such results.

## What a viewer of a film notices on a Mac

[This comparison](../lab/apple/mac-films.mjs) plays films with a number in each picture in a window, with XVP and with AVPlayer in turn. It reads from the screen how long the first picture and the picture of a seek take, which other pictures appear on the way, and how far the picture is behind a finger that drags along the timeline. It also counts dropped pictures, processor time, energy and memory.

```sh
node lab/apple/mac-films.mjs --rounds 3 seeks drag
node lab/apple/mac-films.mjs --sdk before=../other/packages/xvp-apple --sdk after=packages/xvp-apple --films uhd play
```

It needs FFmpeg, and a Mac with its screen on. Numbers from a busy Mac only compare the players of one run.

## How much the tests run

GitHub counts which lines the Rust tests run. [coverage.txt](../script/coverage.txt) says how many percent they have to run of a crate, and `check` fails if it is less. So nobody can take tests away, or add much code without any, unless the pull request lowers the number where everybody sees it. When the tests run more than before, raise it.

```sh
cargo install --locked cargo-llvm-cov cargo-nextest
bash script/coverage.sh -p xvp-picture -p xvp-web -p xvp-web-files -p xvp-web-decoders -p xvp-android -p xvp-android-library
```

Name the crates that build on yours as well, because their tests count for it. Use the Rust of [rust-toolchain.toml](../rust-toolchain.toml), because another one counts lines differently. A line that runs is not a line that is checked. For that there are the [planted mistakes](../xtask/planted.txt).

The sound decoders are left out, because counting makes their tests many times slower. So is what the Android SDK does with FFmpeg, because GitHub's computers do not have it. The Swift tests and those in a browser are not counted either.

The check of Android does the same for each Kotlin module, with [a list of its own](../packages/xvp-android/coverage.txt). Only the tests on the JVM count. What needs a device, such as the sound, looks as if nobody tested it. This checks one module, and `index.html` in its folder `build/reports/coverage/test/debug` shows the lines:

```sh
gradle -p packages/xvp-android :ui:checkCoverage
```

## When you fix a mistake

1. Write a test that fails without the fix.
2. If the random tests should have found it, teach the simulator to do what they were missing.
3. Add the mistake to the [planted ones](../xtask/planted.txt), so that nobody can remove its test unnoticed.

The [playback lab](../lab/README.md) covers real files, browsers and devices.
