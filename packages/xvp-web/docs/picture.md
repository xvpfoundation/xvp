# Picture

Color, size, filters, shaders and second displays. `player` comes from [`createPlayer`](../README.md#the-engine-alone).

## Picture and output

Use `picture.setStyle({ fit: 'cover', zoom: 1.2, contrast: 1.1 })` to adjust the display.
Every call replaces the previous settings. Use `{}` to reset. Fit accepts `contain`,
`cover` or `fill`. Rotation accepts quarter turns in degrees. Use `mirror` for a horizontal
flip, zoom from 1 to 8, `panX` and `panY` from −1 to 1 in surface widths and heights,
and brightness, contrast and saturation from 0 to 3. The viewport clips rotated or zoomed content.
For incorrectly tagged files, set `aspectRatio: 4 / 3` or another width-to-height
ratio from 1/16 to 16. The override applies before rotation and works with
`contain` and `cover`. It leaves exported pictures unchanged.

`await player.snapshot()` encodes a PNG Blob from the current picture before CSS
adjustments and overlays. Protected media is excluded. To limit the
longest side, use `await player.snapshot(320)` with an integer from
1 to 2048. XVP preserves the aspect ratio without upscaling. Full-size
snapshots reject pictures above 4096 × 2304 pixels in total. Scaled
snapshots can also draw directly from a larger browser video surface
up to 8192 per side and 8192 × 4320 pixels in total. This bounds the
export canvas. The browser can still allocate internal conversion buffers.

Use `await player.thumbnail(seconds, maxSize, signal)` to preview a different time
without moving the playhead. The returned PNG preserves the file's orientation
and pixel aspect ratio. Its longest side is at most `maxSize` pixels (default
320, range 1–2048). A new request, source change or teardown cancels pending
work. Throttle pointer updates to avoid restarting the decoder on every event.
`player.canThumbnail` tells whether the open source has such pictures.
The browser's own decoder draws the preview if it can, and software otherwise.

For HLS and DASH streams, XVP uses the cheapest pictures the stream offers:

1. Image grids: `EXT-X-IMAGE-STREAM-INF` playlists with `EXT-X-TILES`, or a DASH
   image adaptation set with the DASH-IF `thumbnail_tile` property.
2. Key frames from an `EXT-X-I-FRAME-STREAM-INF` playlist or a clear DASH-IF
   `trickmode` video that the device can decode.
3. One segment of the lowest video quality, decoded by the browser if it can.

These requests run beside playback and never move it. XVP keeps the last segment,
so nearby times need no new download. A live HLS stream needs
`EXT-X-PROGRAM-DATE-TIME` to match its pictures to the timeline.

Each request uses an independent reader and has a ten-second deadline.
Native HLS, encrypted or protected streams and audio-only sources are excluded.

Call `setFullscreen(true)` or `setPictureInPicture(true)` from a user gesture.
Pass false to exit, and handle the browser's refusal.

Picture in Picture is the floating window of the system, for every source. That
window shows only a video element. A stream has one. For what XVP draws itself,
the player makes one as long as the window is open and gives it the pictures and
the subtitles. The window's own button plays and pauses. Another `open()` closes
the window. A [queue](controls.md#queues) can keep the window between titles
when the same element shows both.

Offer it only while `canPictureInPicture` is true. That needs an open source with
a picture, and a browser with such a window for pages. Firefox has one since
version 153, but not on Android. Follow `playback.pictureInPicture`, because
viewers also close the window themselves. Subtitles of a stream appear in it in
Safari and Firefox, but not in Chromium.

Safari can show a timeline and skip through a movie it plays directly. For a
compatible local movie or public MP4 URL, XVP pauses its file reader and gives
Safari the movie while the window is open. The reader resumes at the position
you leave in the window, even if you paused or skipped there.

Some pictures need XVP to draw them, for example when you turn the picture or
add Blu-ray subtitles. Safari treats a captured picture as a live broadcast.
The window then says Live and supports play and pause only. It also keeps its
original shape. If you turn the picture or the next title has another shape,
XVP fits the picture inside that window with black bars.

The screen stays on while a picture plays and can turn off again on pause, at
the end and for audio-only sources. A video element does this by itself. For a
canvas, XVP asks for a
[screen wake lock](https://developer.mozilla.org/en-US/docs/Web/API/Screen_Wake_Lock_API)
and takes it again when a hidden page returns. A browser can refuse it, for
example on a low battery. An embedded frame needs `allow="screen-wake-lock"`.

`await player.sound.setOutput(deviceId)` selects a permitted output on the current
audio context or media element. Pass an empty string for the system default.
The host manages device permissions. Select again after a route or backend change.

To pause if a selected output disappears, use
`await player.sound.setOutput(deviceId, { pauseOnLoss: true })`.
XVP rejects the request when the current output cannot be monitored. For a
specific device, the player checks the permitted outputs after a
[device change](https://www.w3.org/TR/audio-output/#sink-no-longer-available).
If the selected device is missing or enumeration fails, the player pauses.
For a default Web Audio output, the player requires
[sinkchange](https://developer.mozilla.org/en-US/docs/Web/API/AudioContext/sinkchange_event).
It can detect a change of sink ID. A system reroute that keeps the same
default ID can go undetected. Do not rely on this as a privacy guarantee.

Losing the watched route or replacing the renderer sets
`playback.audioOutputLost` and disarms the watch. Re-select the desired
output to clear the flag and arm a new watch. Playback stays paused until
the host or viewer requests Play. Opening another source clears the watch.
Device IDs are absent from playback reports. The SDK never requests
microphone access or changes the system output.

### HDR and wide color

On an HDR display, Chromium shows managed HDR10, HDR10+ and HLG pictures in
their full brightness, 10-bit depth and color. XVP hands each decoded picture
to the browser's compositor without copying it, and the browser maps it to
the display's current brightness and color profile. Wide-color SDR uses the
same path on a P3 display. Other browsers and displays show a tone-mapped
picture in the canvas.

Snapshots, video filters and additional outputs work as usual and receive an
SDR picture. A video filter or an additional output returns the main picture
to the canvas while it is active. To force SDR for a file, open it with
`{ toneMapping: 'sdr' }`.

Dolby Vision profiles 7, 8.1 and 8.4 contain a standard HDR10 or HLG picture,
which XVP plays. Profile 5 has none. XVP decodes it in software and applies
its per-picture metadata to produce HDR10. Expect to need a fast computer
above 1080p. Enhancement layers and display trims are not applied.

`player.picture.setDirect(true)` sends every managed picture through the
compositor, including SDR. In our 4K60 test on an M1 Pro this took about 35%
less processor time than the canvas. Chromium may leave out about one picture
in a hundred on this path, so the canvas remains the default for SDR.

### Display cadence and output timing

During managed file playback, `player.playback.refreshHz` estimates
[animation callback frequency](https://developer.mozilla.org/en-US/docs/Web/API/Window/requestAnimationFrame).
It can change with scheduling load, display migration or browser throttling.
It is unavailable before measurement and on timer ticks. The player
adjusts picture deadlines automatically without changing playback speed.

After 48 decoded pictures in the current seek, `player.playback.contentFps`
identifies a stable source cadence when timestamps support one of the
common 24, 25, 30, 50 and 60 fps rates or their supported fractional
variants. It can disappear on variable-rate input. For an embedded host
that knows its supported modes, pass up to 64 available rates in Hz.

```ts
const hz = player.picture.matchDisplayRate([50, 59.94, 60, 120])
// For 24 fps at normal speed this returns 120. At 1.25× it returns 60.
```

The result is the lowest available integral multiple of the effective
picture rate within 0.05%, or `undefined` when no mode matches. The
[standard Screen interface](https://drafts.csswg.org/cssom-view/#the-screen-interface)
does not switch display modes. The host retains responsibility for mode
selection, user permission and restoring the previous mode.

For a managed file with video and audio, the display pacer normally
uses the browser's [output latency estimate](https://www.w3.org/TR/webaudio-1.1/#dom-audiocontext-outputlatency)
and falls back to the context's processing delay. If the host measured
a total route latency of 120 ms, call `player.sound.setLatency(0.12)`
after selecting the output and before playing. This changes presentation
deadlines for video while leaving the PCM timeline intact. It replaces
the estimate. Avoid adding the same delay with `sound.setDelay`.

The permitted range is 0–0.4 seconds. Zero disables compensation,
and `null` restores automatic estimation. Check `playback.calibratedLatency`
for the active override. Seeking preserves it. A new source, a successful
output selection or a reported sink or device change clears it. Clear it
explicitly after any undetected reroute. Changing compensation while
playing may cause a visible frame hold or skip.

With a positive override, pause freezes the playhead and cancels future
audio immediately. Pictures corresponding to audio already submitted
can still reach the canvas during the measured delay. Wait for that delay
before taking a snapshot of the settled position. Seeking cancels this
drain. A file can reach its duration before reporting `ended` while the
last pictures and audio reach the output.

## Custom video filters

For managed video files, install a synchronous filter after `open()`.
The callback receives a detached 2D context containing the current picture.
Draw on it to change the player output or copy its canvas to an application
renderer. For example, draw the media time on the picture.

```ts
player.picture.setFilter((context, position) => {
  context.fillStyle = 'black'
  context.fillRect(12, 12, 108, 30)
  context.fillStyle = 'white'
  context.font = '16px monospace'
  context.fillText(position.toFixed(3), 18, 33)
})
```

XVP schedules the callback after the decoder releases the output queue
and before the next browser paint. The first call uses the current position.
Subsequent pictures use the frame timestamp in media seconds. Keep callbacks
short. Never resize or retain the scratch canvas. Returning a promise,
throwing or changing its size detaches the filter and sets
`playback.filterFailed`. Stale draws after a seek or replacement are discarded.
Call `player.picture.setFilter(null)` to restore the original picture. The
filter is cleared on source replacement. Snapshots and thumbnails exclude it.

The filter uses two additional full-size canvas surfaces, one for the original
and one for the effect, with up to 4096 × 2304 pixels each. The two RGBA
images alone can require 72 MiB before browser overhead. The default path
skips both copies. This API requires OffscreenCanvas and a managed file.
It cannot process browser MP4 output, adaptive streams or protected media.

## Additional displays

After opening a managed video file, attach up to two dedicated 2D
canvases in the current document or another same-origin window.
The host owns each window and places it on the desired display.
For example, call this from a button after the player is ready.

```ts
function project() {
  const screen = window.open('about:blank', '_blank', 'popup')
  if (!screen) throw new Error('Window unavailable')
  const canvas = screen.document.createElement('canvas')
  screen.document.body.append(canvas)
  canvas.width = 1280
  canvas.height = 720
  const view = player.picture.attach(canvas, 'contain')
  return () => {
    view.close()
    screen.close()
  }
}
```

Choose `contain`, `cover` or `fill` independently on each canvas.
The view follows the same decoded picture and clock. Audio remains with
the primary player. Secondary views omit controls, subtitles, custom
effects and CSS transforms. Call `view.redraw()` after changing the
canvas size while paused. Keep each side within 8192 pixels and the
total within 4096 × 2304 pixels per view. A 4K RGBA target alone needs
about 32 MiB before browser overhead. Each view adds a canvas draw per
presented picture. Closing a view clears its canvas. Page hide, context
loss or source replacement retires the handle and sets `view.active`
to false. External display selection, refresh rate and placement are
outside this API. A second window on the same display can test the view
logic but cannot establish multi-monitor timing.

## Recovering film from 2:3 telecine

Use this only for a known, aligned 2:3 sequence. The first frame must
contain both fields of the first film picture and the second must
contain both fields of the next. Input groups of five frames become
four progressive pictures at 24 or 24000/1001 fps. The file clock
and audio speed stay unchanged.

```ts
await player.open(file, { software: true })
player.picture.setInverseTelecine('top-first')
```

Choose `'bottom-first'` if the first field occupies odd rows. Pass
`null` to restore woven frames. Each change primes the readers again
at the current position. Forward playback, seeking and stepping use
the recovered pictures. Disable the option before reversing. Standalone
thumbnails and raw decoding still use the original timeline.

Use unrotated even-height SDR video with a constant 30 or 30000/1001 fps
rate and a complete number of five-frame groups. The first video frame
must start at the file origin. Reconstruction retains one extra frame and
a scratch canvas. Missing frames, timing changes larger than 1 ms and
incomplete groups fail playback. A wrong phase, field order or edit that
preserves the timestamp cadence can produce visible combing. The player
does not detect cadence from the image. Leave single-field deinterlacing
off when using inverse telecine.

## WebGL scaling, panoramic views and shaders

After opening a managed SDR video file, call `picture.setShader` to replace
the 2D filter. Supply the output canvas size in pixels. The player retains
the original picture for snapshots, paused updates and recovery. Omit
`source` to keep the original colors.

```ts
player.picture.setShader({
  width: 1280,
  height: 720,
  interpolation: 'linear',
  panorama: { yaw: 35, pitch: 10, fieldOfView: 90 },
  source: `vec3 shade(vec3 rgb, vec2 uv, float time) {
    float light = 0.9 + 0.1 * cos(time);
    return rgb * light;
  }`,
})
```

The app projects a 360° equirectangular image onto a flat viewport.
The horizontal field of view accepts 10–150°. Yaw ranges from −180 to
180° and pitch from −90 to 90°. Positive angles turn right and up.
Resubmit the settings to pan while playing or paused. Keeping the same
source reuses the context and compiled program.

For an SDR file with two fields woven into alternating rows, use
`player.picture.setShader({ width: 720, height: 480, deinterlace: 'top' })`
to keep the even rows or choose `'bottom'` to keep the odd rows.
Linear interpolation fills the missing lines from the selected field
and repeats the nearest line at the edges. Set `interpolation: 'nearest'`
to repeat lines throughout. Pick the field in the oriented input canvas
after any decoder processing. This produces one picture per input frame,
discards half the vertical detail and cannot restore a field already
blended by the decoder. Omit the option to preserve all rows.

For a packed stereo image, supply `stereo` with `layout` set to
`'side-by-side'` or `'top-bottom'` and `eye` set to `'left'` or `'right'`.
The left eye occupies the first half. The split dimension must be even.
XVP extracts one eye before projection. Dual display and headset tracking
require separate integration. Set the canvas aspect ratio for the desired
view. Choose `'nearest'` for hard pixel edges or the default `'linear'`
for bilinear scaling.

Only pass trusted, application-owned GLSL ES 3.00 code. Never compile
code from playlists, tags or requests. The function receives sampled SDR
RGB, coordinates within the selected image with origin at the upper left,
and media seconds. The source limit is 16,384 UTF-16 code units. Invalid
settings, unavailable WebGL 2 or compilation failure throw before replacing
the current filter. Context loss restores the unfiltered picture and sets
`playback.filterFailed`. Reapply the settings to retry. Call
`player.picture.setShader(null)` to clear the effect.

The output allows up to 4096 × 2304 pixels in total and 8192 per side,
subject to browser limits. Each draw [uploads the original canvas](https://developer.mozilla.org/en-US/docs/Web/API/WebGLRenderingContext/texImage2D)
and copies the rendered result into the player. Budget for an extra
source canvas, texture and rendering surface. Browser software rendering
is possible. Check cadence and memory on the target device. This path
does not certify HDR or calibrated color.
