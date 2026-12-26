# How XVP is compared with Media3 on Android

This method was fixed before the first result that counts. Single trial runs came before that, to find faults of the test, so we had seen how the players behave.

## Questions

1. How long does a viewer wait for the first picture, and until it moves?
2. How long does a seek take, and the next item of a queue?
3. Does every picture reach the display, in an even rhythm?
4. What does playing cost in memory, processor time and wakings, and what does a paused film cost?
5. How much larger does an app get?

There is no overall score. Its weights would be our opinion. What Media3 does better is published like the rest.

## What the results say, and what they do not

The harness runs in the same way on a phone, a TV and an emulator, and its output begins with the device. **On an emulator the decoders run on the processor of the computer, and so do the display and the sound.** Such a result shows that the harness works, and it finds what our own code wastes. It is never published as a result about phones.

## Contestants

One app, three times. [Stage.kt](app/src/main/kotlin/com/xvpfoundation/compare/Stage.kt) and [Eye.kt](app/src/main/kotlin/com/xvpfoundation/compare/Eye.kt) are the same in all of them. Only one small file differs, which makes the player as its documentation shows: [XVP](app/src/xvp/kotlin/com/xvpfoundation/compare/Casting.kt), [Media3](app/src/media3/kotlin/com/xvpfoundation/compare/Casting.kt), and [none](app/src/none/kotlin/com/xvpfoundation/compare/Casting.kt) for the size.

| Contestant    | Setup                                                                                                                                                                                                                                                                                                                                                         |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| XVP           | `XvpPlayer(context)` in an `XvpVideoView`, without any setting. Without the FFmpeg add-on                                                                                                                                                                                                                                                                     |
| Media3        | `ExoPlayer.Builder(context).build()` in a `PlayerView`, with the artifacts `exoplayer`, `-hls`, `-dash` and `-ui`                                                                                                                                                                                                                                             |
| Media3, tuned | The same with every switch that its documentation and its source name for this: it begins with half a second of media and not with one, asynchronous codecs on every Android, wake-ups by the length of a picture, a second decoder for the next item, cheaper exact seeks, the start of the next item loaded early, and `HttpEngine` where the device has it |

- Media3 is the newest stable version that the version catalog of the SDK names. The report says which one it was.
- On an emulator, both setups of Media3 leave out the decoder `c2.goldfish.h264.decoder`, which fails there with every film. XVP finds that out by itself, which takes it about 0.1 seconds. On any other device both take what they like.
- Neither has controls, because `XvpVideoView` has none. `PlayerView` builds them even when they are off, and that time counts, as it does in an app.
- XVP asks for the audio focus and Media3 does not, both by default. That is a small cost for XVP.
- All apps are release builds: R8 with `optimization { enable = true }`, for `arm64-v8a` only, signed with the debug key.
- After the installation `cmd package compile -m speed` translates the whole app. A phone does the same with the code that is used, over night. Without it, the first runs would be interpreted, which costs the player with more code of Android more: Media3. So this is a choice in favor of Media3.

## Films

Made by [films.mjs](films.mjs) with FFmpeg: 30 pictures a second, H.264 High with two B-frames and a key picture every two seconds, and stereo AAC with 128 kbit/s. Noise in the picture gives the decoder as much to do as a real film of that rate.

- The long film: 120 seconds, 1920 by 1080 with 5 Mbit/s. For HLS and DASH also 1280 by 720 with 2.5 and 640 by 360 with 0.8 Mbit/s, in fragments of four seconds, the sound as a track of its own. Both kinds of streams use the same fragments.
- Three short ones for the queue, of 8, 20 and 20 seconds, in 1080p.

Each picture carries its number, its film and its quality as black and white columns in its lowest twelfth.

## Connection

[link.mjs](link.mjs) on the computer gives the same files to all. Each answer waits for **40 ms**, and all answers together get **20 Mbit/s**, four times the rate of the film. It is HTTP/1.1 without encryption, through `adb reverse`. The local film lies in a folder that all apps can read.

## A run

One run is one contestant in one scene, in a new process: the runner stops all apps, starts one, and 1.5 seconds after its window is there the steps of the scene begin. [plan.mjs](plan.mjs) has the scenes and their steps.

There are **six rounds**, a number fixed before the first one. A round has each contestant once in each scene, except that the tuned Media3 is not in `play` and `pause`. It was tuned for starts, seeks and the queue, so this comparison does not say what that costs in processor time and wakings, or how even its rhythm is. The six orders of three contestants take turns, so each one is equally often first, and equally often after each other one.

The runner can stop between two runs and goes on where it was. It refuses a file that was begun with another app or on another device. The computer and the device have to be quiet: the runner does not begin while the computer uses more than 15% of its processors, and each result says how busy it was. The device is charged, cool, and shows the app in landscape.

A run counts only if the film really played. Android has to name a running sound track of the app. At the end, the film has to have moved on by at least half of the time that has passed since the last command, and at most by a second more. In a pause, the picture at the beginning of the measured minute has to be the one at its end. How well the film moved is in the rows about its rhythm.

A player that shows nothing within 20 seconds, or that breaks one of these rules, has failed. That is a result: each run is done once, and a failure counts as infinitely late in the medians. Only an error of the harness, such as a lost device or a locked screen, ends the measurement and leaves the run to the next call.

## What is measured

Nothing here is what a player says about itself. What it says stands beside the results, to explain them.

**What a viewer sees** comes from the eye of the test app: it copies the surface with `PixelCopy` again and again, with 4 ms between two copies, and reads the number in it. A picture counts once no view covers it any more: both players hide the surface behind black until they say that they have a picture, and the eye looks at that cover too. It sees a picture when it was given to the display, at most one copy late, so the last refresh of the display is missing for all alike.

- **First picture:** from the moment before the player is made until its first picture. It includes loading the code of the player and building its view.
- **On the surface:** the same moment for a picture that a view may still cover. The difference to the first picture is the time that a player hides what it has.
- **It moves:** the same until the second picture. Some players show the first one early and then wait for more.
- **Seek into the buffer:** four seconds after the first picture, from the command to second 12 until a picture of that place, at most one before it and two seconds after it. The film keeps playing.
- **Seek beyond the buffer:** two seconds later, to second 80, which nobody has loaded yet.
- **Seek back:** two seconds later, to second 20, which was loaded before.
- **Next item on request:** in the second film of the queue, five seconds after it began, from `next` until a picture of the third film.
- **Pause between two items:** when the first film ends by itself, from its last picture until the first one of the second film. Without any gap it is 33 ms.

**What the display shows** comes from SurfaceFlinger, `dumpsys SurfaceFlinger --latency`, which has the time of each picture on the display. From second 4 to second 64:

- **Pictures shown** and **missing**, of 1,800.
- **Distance from an even rhythm:** by how much the time between two pictures differs from 33.3 ms, on average. On a display with 60 Hz an even rhythm has 0.
- **Late:** how often that time was more than 50 ms.
- **Speed of the film:** how far it came in that time. The sound device of an emulator on a busy computer is up to a quarter too slow, and all players follow it.

**What it costs** comes from `/proc` and `dumpsys meminfo`:

- **Memory:** PSS and its parts as Android counts them, 30 seconds after the first picture, and the largest resident size until then (`VmHWM`). The programs of Android that decode for the app are a row of their own, because a decoder inside of the app counts there and one outside does not.
- **Memory a minute later,** for MP4 only. A player that keeps what it has played grows for longer than 30 seconds, and one that does not is done by then.
- **Processor time** of all threads of the app from second 4 to second 64, and the same with the helpers: decoders, the media and the audio server.
- **Wakings:** how often the threads of the app went to sleep and were woken up in that time, `voluntary_ctxt_switches`. This is what keeps a phone from sleeping, but it is not its battery.
- **Paused:** both again for a minute that begins 20 seconds after `pause`.
- **Threads:** all threads of the process, 30 seconds after the first picture.

**Size** is the difference to the app without a player: the package on the device, and the download, in which the store compresses every file. An app that uses Kotlin coroutines already pays less for XVP than this says.

## What counts

Every value is a median over the rounds, shown with its smallest and its largest value. For six rounds that range is also the exact interval of the sign test.

XVP is better or worse only if **all six rounds** say so, which luck does in one case of 32, and if somebody could notice it: at least **100 ms** for starts, seeks and the queue, or **10%** for memory, processor time, wakings, threads and size. All else is even. Rows without such a verdict explain others and decide nothing.

These rules make about 25 comparisons with each setup of Media3. By luck alone, about one of them could look clear in each table, if the two players were equal. So a single small difference is no headline.

## Limits

- One film, one connection, one device at a time. No protected film, no HDR, no live stream.
- `PixelCopy` costs some processor time while the eye looks. It does not look while memory, processor time and rhythm are measured.
- `dumpsys` costs time on the device, outside of the app and the same for all.
- A device decides by itself which decoders it offers. The words of the player in the results name the one that was used, as far as it tells.

## Run it

```sh
export ANDROID_HOME=… ANDROID_SERIAL=…
gradle -p lab/android/compare/app assembleRelease
node lab/android/compare/compare.mjs films   # once, about a minute
node lab/android/compare/compare.mjs measure # six rounds, about two hours
node lab/android/compare/compare.mjs report
node lab/android/compare/compare.mjs size
```

`--seconds 110` stops before a run that would end later, for a device that others need too, and the same command goes on. `--scenes`, `--setups` and `--rounds` measure a part. `--trial` measures on a busy computer as well and `--brief` with shorter waits. Neither counts, and their output says so.

The tests of the harness need no device: `node --test lab/android/compare/`.
