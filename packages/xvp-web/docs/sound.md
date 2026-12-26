# Speed and sound

Speed, pitch, separate sound files, channels and dialogue. `player` comes from [`createPlayer`](../README.md#the-engine-alone).

## Timing and audio controls

- `stepFrame(1)` pauses a file and advances to the next distinct decoded timestamp.
  `stepFrame(-1)` seeks back to the preceding picture. If the preceding timestamp
  is unknown, the player requests the instant before the current frame. The method
  returns false when a step is unavailable. Wait for the paused state after a backward step.
- `setLoop({ start: 5, end: 12 })` repeats a section of a finite source.
  `setLoop(null)` clears it. Repeat uses the normal seek path and can incur a short refill.
- `sound.setDelay(0.1)` plays file audio 100 ms later. The range is ±200 ms.
  A change primes both readers at the current position.
- `sound.setEqualizer('voice')` adjusts Web Audio playback. Presets include `flat`, `voice`,
  `bass` and `treble`. Custom settings take ten gains in dB from −12 to +12.
  Bands run from 31.25 Hz through 16 kHz at octave intervals. The player reserves
  headroom for positive gains. Browser-managed audio cannot use these filters.
- `sound.openAnalyser({ fftSize: 64 })` returns an `AnalyserNode` with the sound that XVP
  plays, after the volume, to draw a level or a spectrum. Call `close()` on the result when
  you stop drawing. It stays silent while the browser plays the sound itself.

### Independent pitch

Voices and music keep their pitch at every playback speed, for files,
radio, live streams and adaptive streams. For a managed file with one to
eight channels at 8–192 kHz, you can also choose a shift from −12 to +12
semitones relative to the original recording.

```ts
player.playbackRate = 1.5 // Faster, at the original pitch
player.sound.setPitch(-3)
player.sound.setPitch(0) // Restore the default
player.sound.setPitch(null) // Let the pitch rise and fall with the speed
```

A new speed or pitch processes the decoded sound still ahead of the
playhead again and crossfades to it, without a seek or a new request. The
setting survives seeks and resets with the audio track or source. Reverse
playback is silent. The processor resamples overlapping grains with one
alignment for all channels and retains about 72 ms of future audio plus one
grain before draining. It keeps the sample count, including a short final
block. It can soften transients and does not preserve vocal formants. At
normal speed the samples pass through untouched. `sound.setPitch` excludes live
and browser-managed sources, where the browser corrects the pitch itself.

### Separate audio files

Use a finite soundtrack for the same edit of a managed video. The player
maps the start of each file to the same media time and schedules the new
audio on the video playback clock. Volume, equalization, seeking, rate
and delay apply to the replacement. The primary video determines duration.
A shorter soundtrack ends in silence. Excess audio stops at the video end.

```ts
const choice = new AbortController()
await player.sound.setExternal(audioFile, { signal: choice.signal })
player.sound.setDelay(0.125)
// Restore the original selection, keeping the current playhead.
await player.sound.setExternal(null)
player.sound.setDelay(0)
```

The promise resolves after selection. Observe `playback.state` for the
first new output. While probing, the existing soundtrack continues.
Aborting selection or failing to open the alternate leaves it in place.
A later selection, a source change or shutdown cancels a pending probe.
An alternate URL takes its own `requests` settings. Source credentials
are never copied. The first playable default audio stream is used.
The switch resets track-specific gain and mixing.

While `playback.externalAudio` is true the embedded audio tracks are
unselected. Select one to return to embedded sound. An unrecoverable
alternate reader error returns to the previous embedded track at the
current position and sets `playback.externalAudioLost`. No second player,
additional audio clock or automatic time stretching is involved.

### Silent reverse playback

```ts
// Start from the current file position. Observe playback.reversing while active.
const completed = await player.playReverse()
```

Open a managed video file first and turn off section repeat. The promise
resolves true when reverse traversal reaches the beginning. Pause, Play,
seek, replacement or shutdown interrupt the traversal and return false.
Pause primes the forward decoder at the last reverse timestamp. Play
continues forward with audio. Decode errors reject the promise and request
a paused seek at the last position. Wait for the paused state before stepping.

Reverse decodes in software and requires a seekable input. It uses
the requested playback rate, including variable frame durations. It favors
individual pictures over maintaining speed when decoding falls behind.
It decodes forward into at most two windows, each retaining up to 60
pictures and 32 MiB estimated at four bytes per coded pixel. Decoder memory,
a picture under inspection and rendered surfaces are additional. A long
keyframe interval or a high resolution can require frequent reads and cause
buffering. Playback is silent. Embedded text uses a ten-second lookbehind.

### Skip a quiet passage

Call `await player.sound.skipSilence({ thresholdDb: -50, minimum: 0.5, signal })`
for a single forward jump in a managed file. All options are optional.
The selected audio track must stay below the threshold on **every**
channel for at least the minimum duration. XVP seeks to 80 ms before the
first louder sample and preserves play or pause intent. True means the seek
was requested. False means no safe forward target was found. A new seek,
source, scan or playback toggle can cancel the request. Section repeat and
streaming sources are unsupported.

This inspects decoded samples before mixing, volume or filters. Choose a
peak threshold from −90 to −30 dBFS and a minimum from 0.25 to 10 seconds.
Low-level sound below the chosen threshold can be skipped. An independent
software reader stops after 30 seconds of media, 4096 blocks, 32 MiB of
inspected PCM or ten seconds of wall time, whichever comes first. The reader
needs access to the file and can issue additional range requests. Missing
data, a discontinuity or silence to the end of the scan yields no jump.

### File channel routing and measured gain

After opening a managed file, map the selected audio track to two speakers.
Use **decoded input order**. Confirm the layout before assigning channels.
For example, for left, right, center, LFE, left surround and right surround,
this mix omits LFE and shares the center between the two speakers.

```ts
player.sound.setMix({
  left: [0.5, 0, 0.25, 0, 0.25, 0],
  right: [0, 0.5, 0.25, 0, 0, 0.25],
})
// Supply a ReplayGain adjustment and measured linear peak from the host.
const applied = player.sound.setLevel({ gainDb: -3, peak: 0.95 })
// Alternatively, set a target using an existing integrated loudness measurement.
player.sound.setLevel({ integratedLufs: -21, targetLufs: -18, peak: 0.8 })
```

Each row needs one finite gain for each of 1–8 input channels. The sum of
absolute gains in each row must be at most one. A zero row silences that
speaker. Call `sound.setMix(null)` to restore the browser's default mapping.
Routing changes replace the connections immediately. For click-sensitive
material, change the routing while paused.

Track level is independent of the volume slider. It precedes the equalizer
and returns the applied linear gain. Supply a gain or loudness difference
within ±60 dB and a positive peak up to 16. The player caps boosts at 12 dB
and limits the target gain to the reciprocal of the supplied peak. Changes
during playback ramp toward the target. This assumes accurate host metadata.
XVP does not scan the file, read tags automatically or provide true-peak
limiting. Call `sound.setLevel(null)` for unity. Both settings survive seeks
and reset on a successful audio track change or a new file. Browser-managed
output and streams do not support either method.

### Centered dialogue and dynamic range

On managed stereo files, `player.sound.setDialogueBoost(6)` reduces the difference
between left and right by 6 dB while preserving their common signal. This
can help when speech is mixed in the center. Centered music remains just
as prominent, and off-center voices can become quieter. The accepted range
is 0–12 dB. This replaces any stereo matrix or spatial scene. Use
`player.sound.setDialogueBoost(null)` for the default mapping.

For peaks above −24 dBFS, the following setting converts each additional
4 dB of input to 1 dB of output.

```ts
player.sound.setDynamicRange({ thresholdDb: -24, ratio: 4, releaseMs: 150 })
```

Compression supports managed files with 1–8 channels at 8–192 kHz. A
single peak detector acts on every channel after pitch processing and
before routing or track gain. Attack is immediate. The detector holds a
peak for 8 ms before releasing toward unity. Release is the exponential
time constant in media milliseconds. There is no lookahead or makeup gain.
Instant attack can color transients. Subsequent mixing and EQ can still
raise peaks.

Choose a threshold from −60 to 0 dBFS, ratio from 1 to 20 and release from
20 to 2,000 ms. Pass `null` to bypass. A curve change rebuilds the queue
at the current position, preserving play intent. A seek clears detector
history. Changing the audio track or opening a new file clears both settings.

### Spatial audio for decoded channels

A host can position one mono object per selected channel on the same managed
file route. The stereo output uses the browser's
[Web Audio spatializer](https://www.w3.org/TR/webaudio-1.1/#spatialization).
For example, place the first two channels to the left and ahead.

```ts
player.sound.setSpatial({
  model: 'HRTF',
  objects: [
    { channel: 0, x: -1, y: 0, z: 0, gain: 0.4 },
    { channel: 1, x: 0, y: 0, z: -1, gain: 0.6 },
  ],
})
```

Indices start at zero in decoded order. Omitted channels are silent. Use
1–8 distinct channels with nonnegative linear gains totaling at most one.
The listener faces negative Z with positive Y up. Coordinates are metres
within ±1000 per axis. Inverse distance attenuation starts beyond one metre.
The default `equalpower` model pans by azimuth. `HRTF` uses browser-supplied
binaural filters that can change peaks. Leave headroom for those filters.
Read `player.sound.spatialModel` for the effective route. It returns
`undefined` when no scene is active. When HRTF is requested, equal-power
panning remains active until a muted test tone produces distinct left and
right outputs. Then a 10 ms fade introduces the binaural mix. If the
browser takes more than two seconds of audio time, the player retains
equal-power panning. Clear and reapply the scene to retry.

Send the complete scene again to move the objects. Keeping the model and
ordered channels preserves the panner nodes. A new scene replaces any stereo
matrix and vice versa. Passing `null` to either method restores default
routing. Opening another file or changing audio tracks also resets the
scene. The app supplies positions. The SDK does not extract proprietary
object metadata or control head tracking.
