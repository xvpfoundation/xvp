# XVPPlayer

`XVPPlayer` is the older player of this package. [`Player`](../README.md) uses it for media that Apple's player or the reader has to play, and hands it to you as `player.classic`. Use it directly only for what `Player` does not have yet: effects for sound and picture, reverse playback, players in step, a cache for single files, contribution feeds and WebRTC.

## Play a video

```swift
import SwiftUI
import XVP

struct MovieView: View {
  let url: URL
  @State private var player = XVPPlayer()
  @State private var message: String?

  var body: some View {
    VStack {
      XVPPlayerView(player)
        .aspectRatio(16 / 9, contentMode: .fit)
      if let error = message ?? player.error?.localizedDescription {
        Text(error)
      }
    }
    .task(id: url) {
      message = nil
      do {
        try await player.open(url, autoplay: true)
      } catch is CancellationError {
        return
      } catch {
        message = error.localizedDescription
      }
    }
  }
}
```

Keep one player per independent session on the main actor. A new valid
`open` cancels an outstanding load. The call completes at readiness and
defaults to paused. Observe `state`, `currentTime` (seconds), `duration`,
`isLive`, `wantsPlayback`, `reconnectAttempts` and `error` for subsequent
changes. Use `play()`, `pause()`, `try await seek(to: seconds)`, `isMuted`
and `setRate(_:)` (0.5 to 2). Read `preferredRate` for the chosen speed and `playbackRate` for the current renderer clock rate. A paused clock reads zero. Seek clamps to the available range.
`close()` releases the item, observers and timers. Keep security-scoped file
access open until playback ends and the item is released.

To supply custom controls, initialize `XVPPlayerView(player, showsControls: false)`.

### WebRTC receiver on iOS and macOS

Retain an `XVPWebRTCReceiver` for one incoming offer. The app supplies
authenticated signaling. WebKit handles the peer connection, decoding,
timing and inline rendering in a dedicated view. It uses no camera,
microphone, capture permission or remote page. This route has no DVR,
reader filters or AVPlayer controls.

```swift
let receiver = XVPWebRTCReceiver()
receiver.view.frame = container.bounds
#if os(macOS)
receiver.view.autoresizingMask = [.width, .height]
#else
receiver.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
#endif
container.addSubview(receiver.view)
let answer = try await receiver.answer(offer: offerSDP)
try await signal.sendAnswer(answer)
// Repeat as candidates arrive. Apply remote messages in order.
for json in try await receiver.takeCandidates() {
    try await signal.sendCandidate(json)
}
try await receiver.addCandidate(remoteCandidateJSON)
try await receiver.play() // muted by default
```

Here `signal` stands for your signaling client. Pass trusted STUN or
TURN configuration with `servers:` if needed. Forward candidates during
gathering, including after playback starts. Keep signaling data and relay
credentials out of logs. A successful offer and answer alone do not guarantee media delivery. Check the connection state, apply a deadline and close a stalled receiver.

Limit each offer to one audio and one video
section and 128 KiB total. Do not send data channels. Each incoming
candidate must fit in 4 KiB, up to 128 per connection.

Serialize commands. Call `try await receiver.status()` for connection,
track and video state. Use `pause()` for local presentation, leaving
the transport connected. Call `play(muted: false)` on a user action for
sound. Use `try await receiver.shutdown()` and remove its view on
replacement. `close()` immediately detaches without waiting for a peer
acknowledgment. An in-flight script timeout or cancellation discards
the receiver. The [local sender](../../../lab/apple/ios-rtc/PeerTests.swift)
shows both sides of the exchange.

### App-managed HLS assets

Use the same `AVURLAsset` you configured with your provider. For a
content key session, the host must attach its delegate, register a fresh
asset before starting any loads, and keep both the delegate and session
valid while XVP uses it. For example, with a registered asset and a
session your app already owns

```swift
try await player.openManagedAsset(asset, using: session, autoplay: true)
// Keep the recipient registered across retries and replay.
try await player.shutdown()
session.removeContentKeyRecipient(asset)
```

Also retire the recipient on errors or replacement. Remove it only when
all users have finished. For an asset with an app resource loader delegate,
omit `using:`. An optional `onClose` closure can cancel host requests
after the accepted item detaches. Handle rejected opens separately.
Retain the delegate, avoid capturing the player, and finish each loading
request once. See the [hosted tests](../../../lab/apple/ios-keys/KeyRotationTests.swift).

XVP keeps these assets on AVPlayer across retries, disables snapshots,
frame stepping and automatic local preview decoding, and leaves key
delivery, renewal, persistence and expiry with the host. A registered
asset can also contain clear media. Check `player.isOutputObscured` to
show an external protection warning. False gives no HDCP guarantee.

FairPlay requires a supported device, an authorized service and its own validation.
See Apple's [recipient registration](<https://developer.apple.com/documentation/avfoundation/avcontentkeysession/addcontentkeyrecipient(_:)>),
[output visibility](https://developer.apple.com/documentation/avfoundation/avplayer/isoutputobscuredduetoinsufficientexternalprotection)
and [FairPlay deployment requirements](https://developer.apple.com/streaming/fps/).

## Navigate the current item

Use `try await player.skip(-10)` to jump back ten seconds or `try await player.seek(toFraction: 0.5)` to reach the midpoint of the current seekable window. Signed jumps stop at either edge. Fractions outside 0...1, missing windows and invalid chapter indices throw `XVPError.seekUnavailable`. These operations preserve pause intent. After the end they play on from there, unless somebody paused since. On live DVR, the midpoint moves with the window. Use `goLive()` to rejoin the broadcast.

If a finite item temporarily disconnects, a time, offset or fractional seek records the latest resume point and returns. Read `requestedPosition` to show the pending destination. The disconnected player stays paused or waits for its existing retry timer. It cannot display the new picture until a reader reconnects. A live window expires with its reader. Progressive playback remains nonseekable.

For a finite seekable item, `try await player.repeatSection(10..<15)` moves to 10 seconds and repeats the next five seconds. A paused player stays paused. The range must be inside the item and last at least 100 ms. Each return uses the normal seek path, so decoder preroll or a network read can introduce a gap. A wrap stays in the same playback generation and leaves the queue on its current item.

Read `player.loopRange` to show the active section. Call `player.clearLoop()` to continue through the rest of the item. Seeking outside the section through XVP or replacing the item clears it. In the player, open Playback options → Repeat section, mark the start, then reopen the menu to mark the end.

### Frame stepping

Use `player.canStepForward` to decide when to show a frame advance control. `try await player.stepForward()` pauses a finite seekable video, moves to the next distinct presentation timestamp and returns the position in seconds. It returns nil at the last frame. Live sources, audio-only media and native assets without a usable video cursor do not support this operation. A new seek or source supersedes an unfinished step. The result describes the playhead. Actual screen presentation depends on the display.

The sample path uses a bounded Rust history of timestamps and advances the paused synchronizer without reopening the decoder. If the paused audio queue fills during a long run of steps, playback refills audio at the selected picture on resume. Native playback uses the video sample cursor, maps edit-list timestamps onto the player timeline and seeks to the selected picture. Both paths follow variable frame durations.

Use `player.canStepBackward` to offer a previous-frame action. Calling
`try await player.stepBackward()` pauses and seeks to the start of the
picture before the one covering the playhead. It returns nil at the
beginning. A pause at 800 ms in a picture spanning 680–920 ms moves to
the picture before 680 ms. Native playback uses a presentation-order
sample cursor and edit mappings. The Rust reader uses measured timestamps,
including the last decoded picture discarded during seek preroll. Missing
or extrapolated history can throw `seekUnavailable`, including at some
keyframes. Live and reader-managed DASH presentations are excluded.

### Skip a quiet passage

Pause on a local file with one mono or stereo audio track, then call
`try await player.skipSilence()`. The returned position is 80 ms before
the first sample above the threshold, leaving a short lead-in. The
default threshold is −50 dBFS and the minimum quiet interval is 500 ms.
Use `thresholdDB` from −90 to −30 and `minimum` from 0.25 to 10 seconds.

The reader checks each channel of the decoded stereo PCM before gain
or EQ. It looks ahead at most 30 seconds. A gap, a short quiet interval
or no onset returns nil without seeking. An unsupported input or failed
decode can throw. The scan shares a worker slot with local previews.
Starting another scan, scrubbing, playing or replacing the source
cancels the request. Playback remains paused after a successful skip.

### Silent reverse playback

For a local, finite video with `canStepBackward`, call
`try await player.playReverse(speed: 0.5)`. A speed from 0.5 to 2
scales the interval between consecutive presentation timestamps.
The operation returns at the beginning. Forward transport stays paused,
so use `isReversing` to distinguish reverse motion. A missing predecessor,
an active loop or an unsupported source throws `seekUnavailable`.

Cancel the task or call `pause()` to stop. A submitted seek can finish
before cancellation is observed. A local play or seek takes control.
The Rust reader can reuse up to 60 decoded pictures within 32 MiB of
pixel storage. It drops unused pictures after 250 ms idle. Subtitles
composited by the reader and picture filters use ordinary seeks.
Resuming forward playback refills audio at the chosen position.
The achieved speed can be lower than requested, especially for long
keyframe intervals.

On a local CPU path the same worker can prepare earlier pictures while
serving cached ones. Both groups share the limits above. A new seek can
interrupt preparation. During reverse playback iOS briefly checks for a
ready picture every 2 ms for up to 30 ms per request. Measure power on
your device before choosing a sustained speed.

### Bookmarks, resume and skip markers

Use an app-owned UUID for each edition of a finite item. Keep the same
UUID across launches. Load the archive from your own storage and pass
nil for a new item. The archive contains private labels and viewing
history. Keep it out of analytics, logs and support reports.

```swift
guard let duration = player.duration, !player.isLive else { return }
var points = try XVPBookmarks(mediaID: editionID, duration: duration, restoring: savedData)
try await player.seek(to: points.resumePosition)

// On an explicit save action, store the returned data for this edition.
try points.save(at: player.currentTime, label: "Interview")
let data = try points.archive(resumingAt: player.currentTime)
try data.write(to: archiveURL, options: .atomic)
```

Saving at an existing time renames that entry. The sorted list holds up
to 64 positions before the end, each with a single-line label of up to
256 UTF-8 bytes. Use `remove(_:)` with the entry displayed in the menu.
A completed title resumes at zero. A changed duration or UUID, corrupt
data or unsupported version fails restoration. Discard the archive or
offer a fresh start. The SDK never chooses a storage location.

Use explicit application metadata for skip controls. On source replacement,
replace the marker list too. Supply at most 32 ordered intervals within
the item. Intervals can touch but cannot overlap. Offer the action while
the position is inside the interval and seek only on user activation.

```swift
let markers = try XVPSkipMarkers([
    .init(.intro, start: 0, end: 3),
    .init(.credits, start: duration - 3, end: duration),
], duration: duration) // This example assumes at least six seconds.
if let marker = markers.active(at: player.currentTime) {
    try await player.seek(to: marker.end)
}
```

The iOS player limits saved positions to its bundled sample. Its opening
and closing three seconds illustrate app-provided metadata.

### Follow another player

Open the same finite, seekable edition on both players. Give the group
a new UUID whenever the edition or leader changes. Retain the leader and
follower for the session. For two players in one process, call this from
the main actor and repeat the sampling block as appropriate.

```swift
let group = UUID()
let leader = try primary.lead(group: group)
let follower = try secondary.follow(group: group)
if let sample = leader.sample() {
    let drift = try await follower.apply(sample, age: 0)
    // Positive drift means secondary was behind before correction.
    if let drift { print(drift) }
}
```

For remote viewing, send the Codable sample over your own authenticated
channel. Verify the sender, edition and current group before applying it.
A UUID alone grants no authority. Supply the estimated one-way age in
seconds, including queueing. Serialize calls. A missing sample during
buffering or seeking is normal. Stale sequence numbers, ages outside
0–2 seconds, duration differences above 1 ms and overlapping updates
return nil. Small drift during playback can leave the decoder running.

Calling `stop()` detaches the follower and leaves playback as it is.
A local play, pause, seek or rate command, an interruption or a new source
also detaches it. A seek already submitted may finish. Later remote
transport changes require explicit reattachment. The host chooses how to
handle a missing leader. XVP supplies no room service or clock exchange.

### Transfer playback to another player

Open the same authorized, seekable, finite edition on both players. Leave
the destination paused. Use a fresh shared edition UUID and retain both
handles until completion. This example shows the message order on one
main actor.

```swift
let item = UUID()
let arrival = try destination.prepareHandoff(item: item)
let departure = try source.beginHandoff(item: item, request: arrival.request)
do {
    let receipt = try await arrival.stage(departure.offer)
    let confirmation = try departure.commit(acknowledging: receipt)
    try arrival.activate(confirmation)
} catch {
    arrival.cancel()
    departure.cancel()
    throw error
}
```

Between devices, authenticate the peer, authorize that edition at both
ends and deliver the request, Codable offer, receipt and confirmation
over your app's channel. Bind each message to its phase and transaction.
UUIDs correlate messages and confer no access. Each side has 15 seconds
from reservation. Both clocks stay paused during the exchange.
`stage` applies position and rate. Only `activate` can start the receiver.
Tracks, volume and credentials stay local.

Cancelling a current departure before commit restores its prior play
intent. A local transport command, source change or timeout takes
precedence. After commit, lost confirmation can leave both players
paused. Reconcile with the peer before resuming either player. A cancelled
receiver keeps its last position and rate. This API supplies no discovery
service or media transport.

### Separate audio files

Set `options.externalAudio = soundtrackURL` before opening a local movie.
The Rust reader replaces the embedded audio and keeps both files on one
playback clock. Supply regular local files with the same timeline and
container durations within 50 ms. Keep access to both URLs for the
session. Playlists, remote URLs and live inputs are unsupported.

Use `try await XVPMedia.inspect(movieURL, options: options)` to find
audio IDs in the combined inventory. Choose one with `options.audioTrack`
or call `try await player.select(.audio, id: track.id)` during playback.
A selection restarts the reader at the current position. It may interrupt
sound. Open without `externalAudio` to restore the movie’s own audio.

### Short headphone scenes on iOS and macOS

Render selected channels from a local PCM file as stationary point
sources around the listener. For example, put channels zero and four
of a six-channel recording one metre to the left and right.

```swift
let scene = try await XVPSpatialAudio.prepare(file, objects: [
    .init(channel: 0, x: -1, y: 0, z: 0, gain: 0.4),
    .init(channel: 4, x: 1, y: 0, z: 0, gain: 0.4)
])
try await player.open(scene.source, autoplay: true)
```

The listener faces negative z. Map up to eight distinct channels with a
combined linear gain of at most one. Files must be 44.1 or 48 kHz and
at most 12 seconds. AVAudioEngine renders HRTFHQ into a seekable
stereo source of the original duration. Allow memory for the decoded
file, one mono copy per object and the stereo result. Out-of-range
samples, an unavailable algorithm or a nonzero mix that renders entirely
silent are errors. There is no head tracking or licensed object decoder.

### Audio synchronization

Set `options.audioDelay = 0.075` before opening to select the Rust reader and play sound 75 ms later. A negative value advances sound. The supported range is −200 to +200 ms, half of the renderer's lookahead. AVPlayer and native HLS do not offer this adjustment. In the player choose **Night Signal** with the **Audio sync & EQ** label and open **Playback options → Audio sync**. Pause to reveal the frame advance button beside the volume control.

On iOS and macOS, if a synchronized flash and click test shows that sound on the
current route still arrives 120 ms late, use the measured residual once.
Measure with manual delay at zero. Do not automatically subtract the
system's entire output latency.

```swift
try await player.open(url, decoding: .software)
try await player.setRouteLatency(0.120)
player.play()
```

This requires a finite seekable reader item with selected audio.
The reader subtracts `player.calibratedRouteLatency` (0…200 ms) from
the manual delay. The combined delay must stay within ±200 ms. Route
changes, output resets, replacement or `try await player.setRouteLatency(0)`
clear the correction. The host still owns session activation and routing.

During playback call `try await player.setAudioDelay(-0.05)`. Finite items seek to refill at the current position. Broadcasts keep their connection. Already submitted PCM finishes at the previous timing, so a change can introduce brief silence or skip overlapping audio. Read `player.options.audioDelay` for the requested value. The raw `progress.audioTimestamp` retains the source time base. The corrected `progress.audioPresentationTime` uses the output clock, whose origin may differ.

### Equalizer

Set `options.equalizer = .dialogue` before opening to route playback through the Rust reader. Use `.flat` to start with bit-exact bypass and allow adjustments later. During playback, `player.setEqualizer(.bass)` switches presets and `player.setEqualizer(nil)` disables filtering. Both return false without a ready reader. Native HLS cannot apply these filters.

For custom settings, `XVPEqualizer(gains:)` takes ten whole-decibel values from −12 to +12 in the order of `XVPEqualizer.frequencies`. Positive gains make the whole sound quieter by as much as they raise a tone at most, so that loud audio does not distort. Rust processes stereo or 5.1 channels independently, skips bands at or above the Nyquist frequency and blends changes over 5 ms. Already queued audio plays through unchanged.

### Stereo routing, gain and dynamics

To keep dialogue centered and tame peaks, set a stereo mix before opening.
The iOS player includes this preset under Dialogue & compression.

```swift
var options = XVPOptions()
options.audioMix = try XVPAudioMix(
    dialogueDB: 6,
    compression: .init(thresholdDBFS: -18, ratio: 3, releaseMS: 150)
)
try await player.open(url, options: options)
```

The reader applies the equalizer first, then the channel matrix, track
gain, dialogue enhancement and linked peak compression. It preserves
sample count and timestamps. A seek or rate-format change resets the
compressor. Playback rate and sample rate are independent.

- By default the matrix receives stereo. To swap channels pass
  `left: [0, 1], right: [1, 0]`. For a custom 5.1 downmix give each row six
  weights in L, R, C, LFE, Ls, Rs order. Each row's absolute values must
  sum to at most one. A six-input matrix requires a source with at least
  six channels. Larger layouts are normalized to 5.1 first.
- Pass `level: .replayGain(db: gain, peak: peak)` or
  `level: .loudness(integratedLUFS: measured, targetLUFS: target, peak: peak)`.
  Supply measurements for the selected mix. The reader does not scan the
  file or read tags. Corrections must be within ±60 dB. Gain is capped at
  +12 dB and at the reciprocal of the positive full-scale sample peak.
  A stale measurement, equalization or source change can still cause clipping.
- Dialogue enhancement attenuates the stereo difference by 0 to 12 dB
  without isolating voices. Compression accepts thresholds from −60 to
  0 dBFS, ratios from 1 to 20 and release times from 20 to 2,000 ms.

The mix is fixed for the source, including subsequent track selections.
Reopen to change it. Leave `options.surround` off. AVPlayer and native
HLS cannot use this processor. Supported input rates are 8 to 192 kHz.

### Scrub previews

On iOS and macOS, use `XVPPlaybackScrubber(player: player, range: range)`
with the current `player.seekableRange`. Moving the pointer shows a
timestamp. After a 90 ms hold the control can show a preview from a
separate reader for an eligible local file. Releasing commits one seek.
The iOS player includes the scrubber below native video. The sample
buffer controls already include it.

For a custom control call `try await player.scrubPreview(at: seconds)`.
Only the latest request may publish. Local decoding waits up to 300 ms
for a previous worker to retire and limits the long edge to 240 pixels.
Missing previews leave the timestamp available. The file path excludes
playlists, network inputs, custom byte sources, request headers and
reader subtitles. A native asset must report unprotected content.

Hosts with authorized image tracks can install them after opening a
finite item. Each half-open frame interval uses presentation seconds.

```swift
let track = try XVPPreviewTrack([
    .init(0..<2, image: opening),
    .init(2..<4, image: secondImage),
])
try player.setPreviewTrack(track)
```

The host supplies decoded CGImages. No manifests or sprites are fetched.
Limits are 128 images, 512 pixels per side and a total of 32 MiB at the
supplied row strides. Gaps show only the timestamp. A new source clears
the track. Use `try player.setPreviewTrack(nil)` to return to automatic
local previews. Await `shutdown()` before releasing file access.

### Keyboard shortcuts and holds

For directional keyboard controls, call
`XVPPlayerView(player).directionalSeeking()` on one active iOS or macOS reader.
When the seek bar appears it requests focus. The unmodified left and
right arrows move five seconds at a time within its seekable range.
Choose this behavior where the timeline can take initial keyboard
focus. Leave it off when another control, such as a search field,
should start focused. Hidden controls ignore directional seeks.

On iOS and macOS, bind actions on a single player in the active scene.

```swift
XVPPlayerView(player)
  .playbackInputs(
    playPause: KeyboardShortcut(.space, modifiers: []),
    mute: KeyboardShortcut("m", modifiers: [.command, .shift]),
    longPress: .skip(seconds: 5)
  )
```

All three bindings default to nil. A tap or click toggles the transport. With controls
enabled, a 600 ms hold on the picture can toggle playback, toggle mute or
skip a signed number of seconds inside the seekable range. The hold and
tap are mutually exclusive. The shortcuts apply while the reader transport
is visible. Play takes priority when the same shortcut is assigned twice.
Check for competing shortcuts and text entry in your app. Native playback
continues to use AVKit.

The iOS scrubber uses a white rail. Place a standalone
`XVPPlaybackScrubber` on a dark background. Buffered intervals are
thicker and a dark edge separates the thumb from the played section.
Check the spoken position and swipe adjustments with VoiceOver in your
own layout.

### Language of reader controls

On iOS and macOS the XVP transport and scrubber use the SwiftUI locale.
English, French and Spanish share the [Web player's action labels](../../../packages/xvp-web/src/labels.ts).
The reader also offers Arabic controls. For a right-to-left embedding,
set the SwiftUI layout direction as well as the locale.
Regional variants follow their language. Other languages fall back to
English. Set `XVPPlayerView(player).environment(\.locale, Locale(identifier: "fr-CA"))`
to override just the embedded player. Native AVKit controls follow the
system. Host screens, media titles and captions keep their own language.

### A second picture output

Retain the result of `makePictureOutput` and observe `latest` to draw
your own preview from future reader submissions. For example, a SwiftUI
host can draw `picture.image` and label it with `picture.time`.

```swift
let preview = player.makePictureOutput(
    maximumSize: 640, colorSpace: CGColorSpace(name: CGColorSpace.displayP3)
) { input in
    input.applyingFilter("CIPhotoEffectMono")
}
try await player.open(url, autoplay: true, decoding: .software)
```

The filter runs off the main actor after scaling. Treat the input and
backing buffer as read-only and return promptly. XVP crops the result to
the scaled bounds. The output defaults to 8-bit sRGB and accepts an RGB
output profile. It leaves the player image unchanged.

A slow filter keeps one in-flight picture and only the latest pending
one. Check `rendered`, `superseded` and `failures`. The time can lead the
visible frame by the queue lookahead. Seeks and teardown clear the output
and counters. Creating another output detaches the old one. Releasing
the output ends observation. Native AVPlayer items provide no frames.

### Metal previews on iOS and macOS

For a side-by-side equirectangular movie, choose the right eye and
look up 30 degrees. Keep the output alive to receive pictures.

```swift
let pipeline = try await XVPMetalRenderer.prepare(width: 720, height: 480)
let preview = player.makeMetalPictureOutput(pipeline) {
    XVPProjection(region: .right, yaw: 0, pitch: 30, fieldOfView: 90)
        ?? XVPProjection(region: .right)
}
try await player.open(url, autoplay: true, decoding: .software)
```

The view closure runs on the main actor for each new render. Read current
angles there to pan without rebuilding the pipeline. Yaw accepts −180…180°,
pitch −90…90° and horizontal field of view 10…150°. A region alone scales
a flat image. Select `.top` or `.bottom` for vertically stacked views.
Each split needs an even source dimension. Only one eye renders at a time.

For a custom effect, pass a trusted Metal function to `prepare` as `shader`.
For example, `float3 shade(float3 rgb, float2 uv, float seconds) { return rgb.bgr; }`
swaps red and blue. Coordinates run from the selected region's top left
to bottom right. Time is the submitted timestamp. Never load shader source
from media, network metadata or untrusted users. Compilation can throw and
leaves any installed output attached.

Input and output each allow up to 4096 per side and 4096 × 2304 total
pixels. An invalid input increments `failures`. Budget for two 8-bit RGBA
textures, Core Image working storage and a rasterized sRGB result. This
preview does not replace the main video layer or render HDR.

### Foreground display timing on iOS and macOS

Set `player.prefersMatchingDisplayRate = true` to request Core Animation
callbacks at an integral multiple of the measured picture rate, adjusted
for speed. The Rust reader needs at least 24 measured timestamps. With
no stable cadence it falls back to the usual scheduling policy. The
setting defaults to false. AVPlayer manages its own scheduling.

Poll `player.displayTiming` during foreground playback. Compare
`preferredHz` and `observedHz` and check `longestInterval` in seconds.
The snapshot resets when the active hint or view changes. These are
callback statistics. macOS follows the view’s display when a window moves.
Its reader also recognizes 100, 119.88 and 120 fps sources. The callback
request can exceed what a fixed display delivers. Neither platform changes
the host's display settings.

### Interlaced files and 2:3 film

Set `options.fieldProcessing` before opening a finite seekable file.
Use `.interpolateTop` or `.interpolateBottom` to keep that field and
interpolate the other rows at the original frame rate. For a known
unbroken 2:3 sequence starting at time zero with a complete frame,
use `.filmTop` or `.filmBottom` for the first field order. This recovers
24 or 24000/1001 fps from 30 or 30000/1001 fps. Missing timestamps,
cadence gaps and incomplete final groups can fail playback. The reader
cannot detect a wrong field order or phase from timestamps alone.

These options use software decoding with RGB24, BGR24 or planar 8-bit
YUV 4:2:0, 4:2:2 or 4:4:4 and an even row count on each plane. For
4:2:0 the chroma must also be field-interleaved. Leave the option nil for
progressive content, adaptive streams, HDR conversion or automatic decoding.

### HDR metadata

On the CPU reader’s 10-bit PQ path, XVP carries available mastering-display
and content-light metadata into the pixel buffer and format description.
HDR10+ curves travel with each corresponding sample in
`kCMSampleAttachmentKey_HDR10PlusPerFrameData`. The converted SDR output
omits those tags. Verify the actual display response on a target device.

### HDR to SDR

For software conversion, set `options.toneMapToSDR = true` before opening
the item. This forces CPU decoding and requires even-sized planar 10-bit
4:2:0 video tagged as limited-range BT.2020 non-constant luminance with
PQ or HLG. Other picture formats fail. Leave it off for ordinary SDR
sources and for the normal 10-bit output path.

Rust maps each row into the final BGRA buffer before picture controls
and caption composition. The mapper uses a fixed 1,000 cd/m² reference,
an extended Reinhard shoulder and sRGB output. It does not adapt to
scene metadata, ambient light or the attached display. Measure CPU use
at your target resolution.

### Video sizing, snapshots and statistics

Set `player.videoSizing` to `.fit` (the default), `.fill` (crop) or `.stretch`. For anamorphic footage with missing or incorrect aspect information, `.fourByThree` and `.sixteenByNine` fit a corrected rectangle inside the available space. The selection survives source changes and applies to both inline renderers. The system controls PiP sizing.

On iOS and macOS the inline Rust reader also accepts manual framing. Apply it
before or during playback. Set `player.videoTransform = nil` to reset.

```swift
player.videoTransform = XVPVideoTransform(
  clockwiseQuarterTurns: 1, mirrored: true, zoom: 2, panX: -0.5)
```

Rotation precedes horizontal mirroring. Zoom ranges from 1 to 8. Pan
ranges from −1 to 1 on each display axis, using only the available crop.
Invalid inputs return nil. Controls and separate caption overlays keep
their original positions. Subtitles already embedded in the pixels move
with the picture. Native AVKit layout and decoded samples are unchanged.

Set `options.picture = XVPPicture(brightness: 5, contrast: 110, saturation: 80)` before opening. Brightness shifts luma by a percentage of the nominal signal range (−100 to 100). Contrast and saturation scale from 0 to 200 percent. Invalid inputs return nil. For grayscale, use `XVPPicture(saturation: 0)`.

Non-neutral picture settings select the Rust reader. VideoToolbox keeps decoding, and Rust copies each picture it changes into a private NV12, P010 or BGRA buffer before adjusting it and painting subtitles. The copy costs CPU on high-resolution video, but far less than decoding in software. Thumbnails generated with the same options include the adjustments. The controls work on encoded values and do not provide HDR tone mapping. Native HLS cannot use these settings.

While paused, `await player.snapshot(maximumSize: 1280)` returns a CGImage or nil. When audio arrives first on a finite reader with no separate file thumbnail, capture waits up to two seconds for the selected video. Starting playback, replacing the source or seeking again invalidates that wait. A paused seek can retain one reference to the first composited picture (up to 64 MiB) until playback, a step, a new seek or teardown. When the position falls inside that picture, the snapshot includes its captions. Otherwise the sample renderer requests displayed pixels. If they are unavailable, XVP can decode a local uncaptioned file separately at the paused position. Native finite assets use AVAssetImageGenerator. SwiftUI controls and text overlays are outside the picture. Capture never saves to Photos.

Use `await player.statistics()` for an occasional reading. The sample renderer can report frame totals, drops, corruption and accumulated delay. The current native item's access log may report drops, stalls and transfer size. Unavailable measurements are nil. A replaced renderer or item starts new counters. The player reads them once per second while Playback details is open.

## Inspect and control playback

```swift
let info = try await XVPMedia.inspect(url)
var options = XVPOptions()
options.audioTrack = info.tracks.first { $0.kind == .audio && $0.language == "fra" }?.id
options.subtitleTrack = info.subtitleTrack(preferredLanguages: ["fr-CA", "en"], forcedOnly: true)?.id
try await player.open(url, autoplay: true, options: options)
```

The subtitle helper considers the first 32 preferences in order. Within
one language and writing system it prefers the requested region, then
the container default and finally inventory order. It accepts two- or
three-letter language codes with an optional script and region.
XVP knows the three-letter codes of common languages and the script
that people expect. Parts after the region do not count. For example, French
Canadian can match `fra`. Missing or undetermined languages do not
match. Omit `forcedOnly` to select full captions instead. The two
roles never substitute for each other. A missing match returns nil.
Reevaluate the preferences when the inventory changes.

The example above targets a file with demuxed tracks. Read `player.media` after opening for the current inventory. Use `select(.audio, id:)` or `select(.subtitle, id:)` for changes. A nil subtitle ID turns off the embedded track. IDs are local to a source and track kind. Native playback lists AVFoundation audio and legible selection groups asynchronously. Prefer the current item's IDs over a file probe for native playback. DASH has separate presentation-level controls. Read the available bitrates and language tags from `player.media?.dash`.

For a seekable file with several cameras, set `options.videoTrack` to a video ID from the reader inventory before opening. During playback, call `try await player.select(.video, id: side.id)`. The reader reopens at the playhead with the same playback intent, audio and subtitle choices. Reader-generated scrub previews follow the new angle. Expect a short interruption. Native playback, DASH, live and progressive inputs do not support this operation.

For finite reader playback, set `options.pitchSemitones` before opening.
The range is −12 through +12. Zero bypasses the filter. It shifts stereo
PCM at 8–96 kHz and preserves the sample count and timestamps. The
filter needs about 72–84 ms of decoded audio ahead of its output plus
packet boundaries. Seeks discard that history. Changing speed with
`setRate` remains a separate renderer operation. Live, progressive,
DASH, surround output and changes of sample rate are unsupported.
The filter rejects packets over 65,536 frames or more than 512
pending packets.

For audio description, wait for the active inventory, then offer the audio tracks where `describesVideo == true`. Native playback reads [AVFoundation’s description characteristic](https://developer.apple.com/documentation/avfoundation/avmediacharacteristic/describesvideoforaccessibility). The reader uses [FFmpeg’s visual impairment disposition](https://ffmpeg.org/doxygen/trunk/avformat_8h.html). Missing flags and older inventories cannot establish whether a mix has narration.

```swift
if let track = player.media?.tracks.first(where: { $0.describesVideo == true }) {
    try await player.selectAudioDescription(language: track.language)
}
```

The method uses the first marked audio track with that language tag, ignoring case. Use the spelling from the inventory. For example, `en` and `eng` are distinct. A missing match throws `invalidSource` without changing the mix. For a particular choice among several described tracks, call `select(.audio, id:)`. The same selection limits apply, including the separate DASH controls and the progressive reader’s inability to reopen for a track change.

```swift
var settings = XVPOptions()
settings.maximumBitrate = 3_000_000
settings.audioLanguage = "fra"
try await player.open(manifest, options: settings)
if let dash = player.media?.dash, let level = dash.levels.last {
    try await player.selectDASH(videoBitrate: level.bitrate, audioLanguage: dash.audioLanguage)
    try await player.selectDASH(videoBitrate: 0, audioLanguage: dash.audioLanguage)
}
```

Automatic DASH starts at the lowest video rate. Rust measures media transfers, reserves the selected audio bandwidth and uses 75% of estimated throughput. The reader can fetch one video fragment ahead. It switches at aligned boundaries within one video adaptation set and keeps the audio decoder open. A recoverable transfer failure can select a lower level for the rest of a period or live window. HTTP 401 and 403 remain errors. Track `dash.recoveries` for successful substitutions in the current window.

An explicit selection reopens at the current time within the available window. A missing preferred bitrate falls back to the closest lower one. A ceiling below all available rates still permits the lowest rendition. A missing language falls back to the first audio rendition. The language tags come from the manifest. Consecutive static and dynamic periods are supported.

The iOS CPU reader can switch between H.264 and VP9 across contiguous
static DASH periods with separate initializations and a common ALAC
track. Call `await player.statistics()`
before closing the ended item to read the final renderer counters.

For a clear live DASH `SegmentTemplate` with initialization and
`availabilityTimeComplete="false"`, the reader can submit complete CMAF
fragments before the response ends. A direct un-ranged response uses
one cancellable request per active track with one future fragment. Limits
are 16 MiB per fragment and 64 MiB per segment. Ranged and mirrored
resources use the ordinary complete-response path. The default join
position still follows the MPD. Select a delay that leaves both sound
and pictures available at the requested time.

For live DASH, `player.currentTime` and `player.seekableRange` use seconds on the MPD presentation clock. The window may start above zero and advances when new media arrives. Rust clamps seeks against a fresh manifest. Use `try await player.goLive()` to rejoin at the suggested presentation delay, preserving pause intent. A native live item uses its most recent seekable range. Discontinuous periods with explicit gaps or overlaps are rejected.

For a specific delay, use `try await player.goLive(behind: 5)`. The reference point is the upper end of the last reported seekable window. A delay outside that window throws `XVPError.seekUnavailable`. A new DASH manifest may move the window before the seek lands.

For native live playback at normal speed, `player.setLiveTarget(3)` requests gentle catch-up without seeking. It returns false for unsupported sources or invalid targets. The shared controller waits for at least one second of sustained excess delay of a second or more, with two seconds buffered ahead of the playhead. It temporarily sets [AVPlayer’s rate](https://developer.apple.com/documentation/avfoundation/avplayer/defaultrate) to 1.05×. It returns to 1× when excess drops to 250 ms or less, or contiguous buffer falls below one second. A pause, explicit seek, speed change, disconnect or `player.setLiveTarget(nil)` cancels the request. This measures distance from the seekable edge. It cannot infer camera latency or override the stream’s hold-back policy.

The reader exposes descriptive `tags` for title, artist, album, album_artist,
composer, genre, date, track, disc and copyright. Treat values as untrusted
plain text. It reads at most 512 bytes per value. Only `XVPMedia.inspect`
returns `artwork`. A cover must be an attached JPEG or PNG within 2 MiB,
4096 pixels per side and 8,388,608 pixels total. Check for image decoding
failure and avoid forwarding compressed bytes or tags to other services.
Normal playback leaves the cover behind to keep image data off the main
thread. Native inventories omit both fields.

`XVPMedia.inspect` reads stream information without enqueuing samples. Unknown duration is nil. A chapter has a title and start and end times in seconds. Use `try await player.seek(toChapter: index)` with a zero-based index from the current inventory. The native inventory does not expose chapters. For a finite file, `try await XVPMedia.thumbnail(url, at: 5, maximumSize: 320)` returns a CGImage from a separate decoder. Both requests support Swift task cancellation. Each background request consumes a worker slot.

To show a translation alongside the primary track, call
`try await player.setSecondarySubtitles(data)`. It accepts the same
text formats as the primary file. Set `secondarySubtitleDelay` separately
in seconds (−60 to 60). Pass nil to remove just this track. A custom
view can use `secondaryCues`. The built-in inline view groups this text
at the top and ignores its authored position. Avoid placing primary
cues there. This overlay stays out of the media pixels and does not
travel to PiP or a remote screen.

For clear video with in-band CEA-608 or CEA-708 captions, enable service
discovery at open. The player's **Open with captions**
uses this mode. **Broadcast captions** lists services once text arrives.

```swift
var options = XVPOptions()
options.broadcastCaptions = true
try await player.open(url, autoplay: true, options: options)
// In your menu action, use an ID from player.captionServices.
if player.captionServices.contains("CC1") {
    try player.selectCaptionService("CC1")
}
```

Initially no service is selected. Pass nil to hide captions. Selection
is immediate even while paused. The SwiftUI overlay and accessible text
use the same display memory. An external subtitle file takes precedence.
Selecting a demuxed subtitle track switches off discovery.

This path requires the CPU video decoder to supply A/53 triplets and
does not support native HLS or burn captions into snapshots. The reader
rebuilds up to five seconds of history before a seek. A service silent
for longer may have to wait for its next display command. Layout, window
styling and exact broadcast positioning are outside this plain-text mode.

For external captions call `try await player.setSubtitles(data)` with up to 2 MiB of UTF-8 SRT, WebVTT, ASS or media-time TTML. Pass nil to return to the embedded track. A positive `subtitleDelay` displays captions later. The range is −60 to 60 seconds. Use `player.caption` for accessible text. Image subtitles have no text equivalent.

External timed text accepts a subset of [TTML](https://www.w3.org/TR/ttml2/)
and [IMSC 1.2 text](https://www.w3.org/TR/ttml-imsc1.2/). The SwiftUI
overlay and the finite reader preserve bold, italic, underline and
strike-through runs. The shared parser bounds each cue to 64 such runs.
Accessible text stays plain. Test a file with the intended fonts and
language. Image profiles, full region styling and IMSC conformance have
no verification here.

Use `player.activeCues` for custom caption views. External horizontal WebVTT cues support percentage `position` and `line` values, anchors and text alignment. Each placement gives a point and a text anchor in fractions from 0 to 1. Composited captions use the video frame and SwiftUI overlays use the view bounds.
On iOS and macOS, use `try await player.setSubtitles(data, overlay: true)` for
WebVTT vertical columns, percentage sizes, numbered lines, shared
regions and placement around earlier text boxes. This works over native
and reader video. Deselect a demuxed subtitle track first. The overlay
does not appear in picture-in-picture or snapshots. The standard
single-argument call retains finite reader composition.

The primary overlay lays out at most eight active cues in view bounds.
A scroll-up region clips older lines without animating. Core Text handles
vertical glyphs with the resolved view font on iOS 26 and macOS 26 or later, or a
system headline on earlier systems. Vertical runs use a single style.
The secondary translation layer has its own layout and cannot reserve
space for a primary cue.

On the Rust playback path, libass renders styled ASS/SSA, including Matroska font attachments. SubRip, WebVTT, TTML and MOV text use a default base style. The bitmap decoders cover embedded PGS, DVD and DVB subtitles. When a caption needs compositing, the worker copies a VideoToolbox picture to a private buffer before painting it for display and PiP. Pictures that need no changes can go straight to the renderer. Track changes and external replacements on seekable files restart decoding at the current position. Adjustments during playback affect newly decoded frames.

When seeking with embedded captions, the Rust reader starts five seconds before the target and adds up to five more seconds for positive delay. For negative delay on a seekable input, the reader looks ahead up to two seconds. It holds compressed audio and video packets in decode order and stops reading ahead at 256 packets or when retained data reaches 2 MiB. A single packet can cross the byte threshold. Long cues, large offsets, high bitrates and poorly interleaved streams can exceed those limits. Live and progressive streams use captions as they arrive.

Native and live/progressive external captions use the view's text overlay. Native system captions are controlled separately. Verify font fallback, HDR appearance and actual PiP presentation on hardware.

Style that text overlay on the player view. For example, use a scalable
title font and an opaque background to improve legibility over a bright scene.

```swift
XVPPlayerView(player)
    .captionStyle(font: .title2.bold(), foreground: .yellow, background: .black)
```

By default the view uses a headline and white text over 78% black. The
style applies to positioned and unpositioned external text. It has no
effect on native system subtitles, bitmap subtitles or pixels already
composited by the reader. Test your color pair and longest lines at
accessibility sizes in the smallest supported video area.

On macOS, a host can use `.dynamicTypeSize(.accessibility2)` on the view
to request larger overlay text. Each step above `.large` adds 12.5% of
the original size, up to 2×. On macOS versions before 26, larger sizes
use the system headline because SwiftUI cannot scale a custom font
directly. The default size preserves the selected horizontal font.

### In-band events on clear DASH

Set `options.dashEvents = true` before opening the MPD. The reader keeps
up to 128 distinct event onsets from the selected audio and video fragments
in `player.timedEvents`. The window can lead playback. To present each event
once during forward playback, query `player.timedEvents(in: previous..<now)`
with consecutive playhead observations and reset your cursor after seeking
or replacing the source.

Each event exposes presentation seconds, optional duration, scheme, value,
ID and original message data. The ID3 scheme also exposes a plain UTF-8
TIT2 title from ID3v2.4 when available. Treat all fields as untrusted.
The reader inspects up to 128 top-level headers and 16 small version-one
event boxes per fragment. Bodies over 8192 bytes are ignored.

### Native timed titles

For clear HLS on AVPlayer, install a handler before opening the item.
Attach the video surface and use the interval on the player timeline.

```swift
player.onNativeTitle = { [weak controls] title, interval in
    controls?.showTitle(title, during: interval)
}
```

The callback uses [AVPlayerItemMetadataOutput](https://developer.apple.com/documentation/avfoundation/avplayeritemmetadataoutput).
It delivers the latest current TIT2 string, up to 4096 UTF-8 bytes,
from a group with a finite duration. Treat titles as untrusted text.
Clear the displayed title when the interval ends, the user seeks or
the app changes sources. Set the handler to nil to detach it. The
handler survives a source change until cleared. XVP skips app-managed
assets and the reader. Native delivery depends on the platform and
container. Fragmented MP4 over HLS has been exercised on Mac and in the iOS simulator.

### Decode a local file without presenting it

`probeDecoding` tests the selected reader with actual samples. It stops
when each selected audio and video track has yielded data, at EOF or
after 256 buffers. Check the returned counts for the tracks you need.
The probe cannot predict sustained performance or AVPlayer compatibility.

```swift
let probe = try await XVPMedia.probeDecoding(file)
if probe.videoFrames > 0 {
    let report = try await XVPMedia.decodeSamples(file, from: 1) { sample in
        switch sample {
        case .video(let frame, _):
            print(frame.presentationTimeStamp.seconds)
            return false
        case .audio:
            return true
        }
    }
    print(report.videoFrames)
}
```

Use a local file you can read for the duration of the call. The reader
does not follow manifests or support protected content. The first buffer
can overlap the requested position. Video buffers carry pixel buffers
and the actual VideoToolbox flag. Audio buffers hold interleaved signed
16-bit PCM after any selected processing.

The callback runs serially off the main actor. Treat the buffers as
read-only and limit how many you retain. Returning false ends the scan
early. Throwing propagates the consumer error. Cancellation is checked
between deliveries. The decoder shares the eight-worker budget with
playback and waits up to three seconds for worker exit during cleanup.

### Send samples to a suspending consumer

Use `consumeSamples` when a renderer or analysis service needs to
suspend before accepting more input. The reader waits for the callback
before polling for another sample. The decoder can still fill its
bounded queue. Swift's `sending` parameter lets a single actor receive
the retained sample without making mutable Core Media types Sendable.

```swift
actor Counter {
    private(set) var frames = 0

    func accept(_ item: sending XVPDecodedSample) -> Bool {
        if case .video = item { frames += 1 }
        return frames < 120
    }
}

let counter = Counter()
let report = try await XVPMedia.consumeSamples(file) {
    (item: sending XVPDecodedSample) in
    await counter.accept(item)
}
```

Propagate cancellation in the consumer. Cancel and await the original
task before reusing a receiver for a new position. Flush queued media
and use a fresh playback generation for each seek. This API supplies
decoded samples. The app owns the clock, presentation and teardown.

### Read a clear DASH stream without presenting it

Use an explicit network entry point for a trusted public HTTPS manifest.
For local testing, HTTP is allowed on 127.0.0.1. The URL must have an
MPD path and no credentials, query or fragment. Use automatic mode.
Headers, mirror origins, external audio, timed event capture, ICY and
transport replay are excluded. The local file methods never opt into
manifest loading.

```swift
let prefix = try await XVPMedia.probeDASHDecoding(manifest)
if prefix.videoFrames > 0 && prefix.audioBuffers > 0 {
    let counter = Counter()
    let report = try await XVPMedia.consumeDASHSamples(manifest, limit: 500) {
        (item: sending XVPDecodedSample) in
        await counter.accept(item)
    }
    print(report.videoFrames, report.audioBuffers)
}
```

Each call opens its own connection and joins at the current manifest
position. A probe inspects up to 256 decoded buffers. The stream may
change between calls. A positive limit counts audio and video buffers
together. Reaching it, or returning false, sets `reachedEnd` to false.
The report includes the last complete track inventory. A failed scan
throws and releases its worker. Rejoining is up to the app. Cancel and
await a running scan before reusing its receiver. These counts describe
decoded media and say nothing about display or speaker performance.

## Queues and playback events

`XVPQueue` owns a player, an ordered list of items, and an optional repeat mode. Call `play(at:)` to start. At a natural end, `queue.repeatMode` determines what plays next. The default `.off` advances until the last item, `.all` wraps and `.one` replays the active item. Explicit next and previous commands wrap only in `.all`. Assigning `queue.repeats` switches between `.all` and `.off`.

For a single item, use `player.events()` to subscribe before opening. Each event carries a playback generation, final or current position and reconnect count. Each generation emits one finish event on close, failure or end. Replay starts a fresh generation. Consume the event stream promptly. Read time and frame submissions from observation instead of relying on the event stream for clock ticks.

Use `let items = try await XVPQueue.playlist(url, options: options)` to inspect an M3U or PLS list without opening a channel. Rust pairs PLS files with their titles by number and ignores the declared count. Both formats accept up to 16 MiB and 50,000 entries. Each item has a title, a resolved URL and scoped playback options. The reader filters unsafe links and only copies HTTP headers to children on the original origin. An HLS manifest belongs in `player.open`. Give the resulting array to `XVPQueue(items)`. Use `next()`, `previous()`, `move(from:to:)` and `remove(at:)` to navigate or edit it. Moving the active item preserves playback. Removing it closes the player.

### Local playback report

Call `player.playbackReport()` before closing an item to get a JSON
string. It returns `nil` without a session. The player's Playback
details screen lets the viewer create, inspect and share a snapshot.
The SDK has no upload step. Treat timing data as private.

The version 1 object contains the following fields.

| Field                 | Meaning                                                                                                 |
| --------------------- | ------------------------------------------------------------------------------------------------------- |
| `version`             | Integer schema version                                                                                  |
| `readyMs`             | Milliseconds from opening the source to the first transport ready signal                                |
| `startupMs`           | Milliseconds from an accepted play command to the first playing state                                   |
| `seeks`               | Accepted time, skip and fraction navigation requests, including superseded requests                     |
| `stalls`, `stalledMs` | Interruptions of established playback and total milliseconds waiting, including an ongoing interruption |
| `events`              | Last 128 pairs of elapsed milliseconds and event name, oldest first                                     |
| `discarded`           | Count of older events removed from this trace                                                           |

Missing ready and startup observations are JSON null. Startup excludes
opening time for autoplay. These state changes cannot establish when
the first pixel reached the screen or the first sound reached a speaker.
A seek, pause or explicit output switch stops the stall clock. Repeated
observations of the same state are coalesced. Replay, fallback and
reconnect keep the same source counters. Opening a new item resets them.

Event names are `open`, `ready`, `play`, `playing`, `paused`, `seek`,
`switch`, `buffering`, `reconnecting`, `ended` and `error`. The bridge
accepts fixed codes and relative times. The export excludes addresses,
headers, track labels, subtitles, media positions, file names, session
IDs and wall clock times. A report saved by a host remains its own copy.

### Join short local audio clips

Use `XVPAudioSequence` for one seekable, preloaded program. Pass zero or
omit `crossfade` for a gapless join. For a 100 ms linear overlap, use

```swift
let program = try await XVPAudioSequence.prepare([
    .init(firstURL, frames: 1023..<21023),
    .init(secondURL, frames: 7777..<32777),
], crossfade: 0.1)
try await player.open(program.source, autoplay: true)
```

All clips must be local PCM, FLAC or Apple Lossless with the same sample
rate (8–96 kHz) and one or two channels. Use 2–32 clips and at most
32 MiB of joined float WAVE including its header. Each nonzero overlap
needs two or more whole samples and may last at most five seconds. The
middle clips must fit both fades. `program.offsets` gives the first
frame of each item on the combined timeline, including the fade in.

Preparation runs off the main actor and checks cancellation before each
read. It opens all inputs and retains the joined audio in memory. The
originals can close before playback. The program has a single transport.
Ordinary queue navigation still opens items separately.

### Shuffle and save a queue

`queue.shuffle()` randomizes the entries after the active one. Before the
first selection it shuffles the whole queue. It preserves the player,
history and repeat mode. A random order may match the original.

Use stable, app-owned library UUIDs for persistence. In this example,
`library` is the current authorized `[UUID: XVPQueue.Item]` catalogue.
The host supplies new URLs and request settings when the app restarts.

```swift
let item = XVPQueue.Item(url, title: title, options: options)
let queue = XVPQueue([item])
queue.append(item)
queue.shuffle()
let archive = try queue.archive(libraryIDs: [item.id: libraryID])

// Later, after the host has restored access to the library.
let (restored, selected) = try XVPQueue.restore(archive, library: library)
if let selected {
    try await restored.play(at: selected)
} else {
    try await restored.next()
}
```

The version 1 archive holds up to 4,096 library IDs, a selected index
when present and a repeat mode. It omits titles, addresses and options.
Treat viewing order as private. Restoration rejects data over 192 KiB,
unknown IDs, invalid selections and unsupported versions. It creates a
fresh identity per occurrence, including repeats. It opens no media.
Store playback positions separately using `XVPBookmarks`.

## Providers and lifecycle

### Per-player audio on macOS

On macOS 15 or later, offer a fresh list when the user opens a device menu.
Treat device names as untrusted display text. A choice applies to this
player across item changes, including when switching between AVPlayer and
the reader. It leaves the system default and volume alone.

```swift
if #available(macOS 15, *) {
    let choices = try await XVPMacAudioOutput.choices()
    // Pass a choice from this list after the user selects it.
    if let choice = choices.first(where: { $0.isSystemDefault }) {
        try await player.selectAudioOutput(choice)
    }
    // Follow future changes to the system default again.
    try await player.selectAudioOutput(nil)
}
```

`player.selectedAudioOutput` describes the explicit selection. Verify the
audible destination separately. The default flag is a snapshot. A device switch
can briefly interrupt playback. When a selected device reports a loss,
the player requests a pause and tries to return to the default. If that
fails, the previous selection remains visible. Offer a retry with a fresh
list. No automatic resume follows a loss. Device notifications can arrive
after sound has moved, so this is unsuitable for guaranteeing privacy.

### AirPlay on iOS and macOS

Place `XVPRoutePicker(player)` in a toolbar for Apple's
[media route picker](https://developer.apple.com/documentation/avkit/avroutepickerview).
On macOS, the picker attaches to the native player and hides when the
reader takes over, when external playback is disabled or on disconnect.
Use the separate audio output menu for Mac reader playback. On iOS,
the reader keeps video local and follows the app's audio session.
With AVPlayer, set `player.allowsExternalVideo` to false
to disable external video playback. Observe `player.isVideoPlayingExternally`
for the [native video state](https://developer.apple.com/documentation/avfoundation/avplayer/isexternalplaybackactive).
This flag does not report audio-only routing or screen mirroring. Check
the destination and device behavior before relying on handoff.

On iOS, read `XVPAudioOutput.choices` on the main actor after
the app configures its audio session. Offer only the choices returned.
Call `try choice.select()` for an explicit user selection. Refresh after
a route change and verify `AVAudioSession.sharedInstance().currentRoute`.
A successful request alone cannot confirm audible output.

- With an existing play-and-record session, [speaker](https://developer.apple.com/documentation/avfaudio/avaudiosession/portoverride/speaker)
  temporarily overrides the entire app's output and switches input to
  the built-in microphone. Automatic clears that override.
- [Accessory sources](https://developer.apple.com/documentation/avfaudio/avaudiosession/outputdatasources)
  are outputs on a compatible USB device already on the current route.
  Treat names as untrusted display text.
- The example's playback session can return an empty list. Use the
  system picker for Bluetooth and AirPlay. XVP leaves session category,
  activation and input permissions with your app.

### Discover and control a receiver

Call `try await XVPRoutePicker.detectAlternatives()` only during an explicit
route choice. The three-second probe stops early if it detects an
alternative. Cancel the task if the chooser closes.
[Apple advises turning detection off to conserve power](https://developer.apple.com/documentation/avfoundation/avroutedetector/isroutedetectionenabled).
A false result describes this interval. A disabled detector throws
`DiscoveryError.unavailable`. Neither result identifies or pairs a device.

For a paired receiver, create one `XVPRemoteSession` per selection.
The host supplies an approved HTTPS URL without user info, query or
fragment. Authorize the origin and path before passing it. Keep secrets
out of the path. Do not copy the current player's URL automatically.

```swift
let session = try XVPRemoteSession(url: approvedURL) { url in
    try await receiver.load(url)
} disconnect: {
    receiver.disconnect()
}
let controls = try await session.start()
// Use the receiver's controls, then stop on deselection.
session.stop()
```

The example assumes an app-owned receiver whose load method returns
Sendable controls. Retain the session, apply your connection deadline
and cancel pending work on disconnect. The disconnect callback must
release any waiting load even if it runs before startup completes.
Local playback remains under the app's control.

For [AVSystemRouting](https://developer.apple.com/documentation/avsystemrouting)
on a supported iOS 27 device, declare `MDESupportsUniversalURLPlayback`
in the host, check `XVPRemoteSession<AVSystemRouteMediaSession>.isAvailable`
and register the app's system route observer. In an authorized activation
event, use `try XVPRemoteSession(url: approvedURL, on: event.route)`
and await `start()` to obtain the media session. Stop on deactivation.
Guard this path with `#if canImport(AVSystemRouting)` and the OS availability
check. Other providers still require their own discovery, pairing and SDK.

### System controls on iOS and macOS

For Rust reader playback, an app that exclusively owns the shared
MediaPlayer centers can retain an `XVPNowPlaying` token after opening.
Use a title and optional artist approved for display outside your app.
XVP does not derive these from the source.

```swift
let controls = XVPNowPlaying(player, title: "Night Signal", artist: "XVP")
// Keep controls for the lifetime of the item.
controls?.stop()
```

Initialization returns nil if the information center already has content,
the title is blank, a label exceeds 1024 UTF-8 bytes or the player is
ineligible. Keep using AVKit for native playback. Apple documents how
[AVPlayerViewController owns its session](https://developer.apple.com/documentation/mediaplayer/mpnowplayingsession).
The host configures audio activation and any needed background capabilities.

On macOS, the token also publishes the application playback state to
MediaPlayer. Stopping the token marks that session stopped and removes
the commands without pausing local playback. To request native background
playback, set `player.prefersNativeBackgroundAudio = true` before opening.

On iOS, the player enables the audio background mode, configures its
playback audio session and sets `player.prefersNativeBackgroundAudio = true`
before opening media. This asks AVPlayer to continue audio when the app
leaves the foreground. Setting it to false restores the system policy.
It neither starts playback nor overrides interruptions. The sample-buffer
reader uses the host audio session independently. Verify audible continuity,
lock-screen controls and competing audio on your target devices.

Play, pause and toggle are available while attached. Seekable finite
media also receives position and interval commands. A successful response
means the command entered the 16-entry queue. You can observe actual
seeks and playback transitions through `events()`. Stopping the token,
releasing it, closing the player or replacing the source removes the
[registered handlers](<https://developer.apple.com/documentation/mediaplayer/mpremotecommand/addtarget(handler:)>).
Stop the token before another publisher uses the shared centers.

### Replay a recent broadcast

For a clear, single-program AVC/AAC transport stream at a direct HTTPS
`.ts` URL or loopback test endpoint, opt into in-memory capture. Keep
the live player muted while listening to a clip on another player.

```swift
var options = XVPOptions()
options.mode = .live
options.replayBytes = 4 * 1024 * 1024
try await live.open(url, autoplay: true, options: options)

// Later, when two random-access boundaries have arrived
if let clip = await live.replaySnapshot() {
    live.isMuted = true
    try await replay.open(clip, autoplay: true)
}
```

Zero disables capture. Choose 256 KiB through 8 MiB of compressed data.
The window keeps at most 64 complete groups plus the in-progress group
within that payload budget. Snapshots require repeated program tables
and signalled independent pictures. The strict parser can decline a
clip, including a span over one minute. The snapshot is seekable and
may include received media ahead of presentation. A new connection
starts empty. Copies and temporary validation buffers use additional
memory. Release snapshots when done and restore the live mute state.

### Contribution feeds through a gateway

For RTSP, RTP, UDP multicast, SRT or RIST, a host-managed gateway
terminates the upstream protocol and publishes a live MPEG-TS resource.
On tvOS, use `.webRTC` with that same contract for a gateway that owns
peer negotiation and repackages the received tracks. The TV receives
the gateway stream and does not participate in SDP or ICE. Account for
transcoding latency and loss of end-to-end peer encryption at the gateway.

The app resolves an opaque feed ID and transport against its approved
catalog. For example, with an app-provided catalog and allocation service,

```swift
let camera = try XVPGatewayFeed(id: "studio_3", transport: .srt)
try await player.openGateway(camera, autoplay: true) { feed in
  let allocation = try await catalog.reserve(feed.id, transport: feed.transport)
  return XVPGatewayOutput(url: allocation.url) {
    allocation.release()
  }
}
```

Return an absolute HTTPS URL ending in `.ts` without user information,
query or fragment. Only numeric IPv4 loopback may use HTTP. Rust rejects
redirects. Never turn an arbitrary ID into an upstream address. Keys start
with an ASCII letter or digit and permit up to 128 ASCII letters, digits,
underscores and hyphens.

Resolution has a ten-second deadline by default, configurable up to one
minute. Keep the resolver cancellation-aware and the release callback
nonblocking. A late or invalid output is released without replacing playback.
An adopted output lives across reconnects and is released on close,
replacement or terminal failure. A new gateway request supersedes a pending
one. Avoid capturing the player in a release callback.

### Renewing a bearer token

Use this overload with a trusted HTTPS media origin and the Rust reader.
The callback returns the replacement token without the scheme prefix.
For example, the app can ask its own credential store for a fresh value.

```swift
try await player.open(url, options: options, renewingBearer: {
  try await store.freshAccessToken()
})
```

A direct HTTP 401 on the initial origin can prompt once per opening.
A redirect response, a challenge at a different origin, a 403 or a
`Retry-After` header cannot trigger the prompt. The replacement applies
to subsequent requests at the initial origin, including range reads.
Use a dedicated media origin. Paths on that origin share authorization.
The API accepts [bearer token syntax](https://www.rfc-editor.org/rfc/rfc6750#section-2.1)
up to 4,096 bytes. A thrown error, invalid answer or an expired request
timeout leaves the challenge unresolved and fails playback. The provider
should honor task cancellation. Late answers cannot authorize a new worker.

The original options still contain any credentials the app supplied.
Do not log or persist them. The replacement stays private to this
opening. HLS, license exchange and signed URL rotation are outside this
API. HTTP on `127.0.0.1` is available for local fixtures using test values.

### Session cookies and reverse proxies on iOS and macOS

For a small, single clear file, use one `XVPMediaSession` per origin and
account. A reverse proxy must expose the same paths on a different origin
with the same scheme. Omit it for direct requests. Cookies are off by
default. Enabling them uses the ephemeral URLSession cookie store, scoped
to the host actually contacted. A previous response from that session
can set a cookie for the next file.

```swift
let session = try XVPMediaSession(
  origin: mediaOrigin, sessionCookies: true, reverseProxy: trustedProxyOrigin)
let source = try await session.source(for: clipURL)
await session.close()
try await player.open(source, autoplay: true)
```

Use HTTPS and supply bare origins. HTTP is only accepted on 127.0.0.1.
Avoid secrets in paths. The proxy receives the original path and the
loader rejects queries in proxy mode, redirects and partial responses.
The host supplies the trusted proxy and configures its upstream. There
is no SDK retry at the original host if the proxy fails. System networking
settings still apply. The session accepts one active transfer, with a
16 MiB maximum. Close it on sign-out or cancellation, including error
paths. Closing cancels pending transfers. Release already returned sources
separately. This loader buffers complete files and does not change the
Rust streaming reader or AVPlayer.

For a direct file with an expiring query, the host may provide a fresh URL.
Keep the origin and encoded path identical. Only the query can change.

```swift
let source = try await session.source(for: temporaryURL, renewingURL: {
  try await account.freshMovieURL()
})
```

The callback runs at most once after HTTP 401 or 403 without
`Retry-After`. The app decides whether to renew and sets its own callback
timeout. A retry uses the original size limit. Session closure or task
cancellation discards a late answer. This option is unavailable with a
reverse proxy. Keep complete URLs out of logs and persisted queues.

### Offline files

Use one cache name per account. Choose 1–64 lowercase ASCII letters, digits
or hyphens. Use opaque, nonsecret item keys of up to 256 UTF-8 bytes.
Only download media that the app is authorized to keep.

```swift
let cache = try XVPOfflineCache(name: "training", maxBytes: 128 * 1024 * 1024, maxEntries: 12)
let evicted = try await cache.download(movieURL, for: "lesson-5")
if let copy = try await cache.source(for: "lesson-5") {
  try await player.open(copy, autoplay: true)
}
```

A direct HTTPS GET uses an ephemeral [URLSession byte stream](<https://developer.apple.com/documentation/foundation/urlsession/bytes(for:delegate:)>).
Loopback HTTP on 127.0.0.1 is available for tests. The request has no
app cookies or stored credential provider. Redirects, non-200 responses,
ranges, encoded bodies and `Cache-Control: no-store` are rejected.
A single file must fit both the byte budget and 64 MiB. The reader probes
the selected tracks before committing. This checks only a prefix and does
not validate the whole file.

`entries()` returns the most recently used items first. A successful read
refreshes recency. The byte and entry limits apply to indexed payloads
after each successful write. Allow additional space for the staged download,
index, unlinked open files and failed cleanup. Use consistent quotas when
sharing a name. The oldest entries are evicted first. An open snapshot
remains playable until the app releases it.

The system can purge cached files. An absent key returns nil. Handles
within the same process share one active download per name. Cancel its
task or call `remove(key)` or `removeAll()` to stop a pending write. Clear
the library and release open sources when signing out. This is a foreground
cache for clear files. Background transfers, shared app-group containers,
adaptive playlists and offline licenses are outside this API.

On macOS, processes using this version coordinate index reads, updates and
cleanup with a nonblocking advisory lock on the library directory. Temporary
contention can return `XVPOfflineCache.Failure.busy`. A completed transfer
keeps its staged file for up to seven short retries of the commit, with
254 ms of scheduled delays in total. The lock is released before returning
to the caller. Downloads and cancellation remain process-local. Coordinate
account changes and sign-out across your processes before clearing a shared
library. Avoid sharing it with older clients that ignore the lock.

### Sources, buffering and teardown

- Use `XVPOptions.mode` to distinguish finite media, continuous broadcasts and progressive sequential downloads. Automatic treats a lengthless transport stream as live, and also an internet radio station, by its headers or because its sound comes no faster than it plays. Other lengthless downloads use a bounded buffer. Progressive mode avoids the full download but needs a sequentially readable format and disables seeking.
- For a direct MPEG-1 Layer III station, set `options.mode = .live` and `options.icyMetadata = true`. The reader asks for ICY metadata and requires an `audio/mpeg` response with one decimal `icy-metaint` between 512 and 1,048,576 bytes. Display `player.radioTitle` as untrusted plain text. UTF-8 titles follow the audio clock through pause and resume. An explicit empty title or disconnect clears the label. The reader ignores station links.
- On iOS and macOS, set `player.waitsForNetworkRecovery = true` before opening to monitor the system path during scheduled HTTP(S) retries. A missing path can postpone a retry by up to five extra seconds. A returning path respects the original backoff. The player leaves a working connection alone. Without this, a source that played is still not given up while the system reports no path, and it reopens as soon as there is one. Each new retry reads the current preference.
- On iOS, macOS and tvOS, set `player.prefersLiveDASHReserve = true` and `options.hardware = false` for small live DASH pictures when the host may briefly block the main actor. At normal speed the reader can submit pictures up to 850 ms ahead. It limits extra surfaces to 24, each at most 512 KiB with a duration of 25–50 ms. This can add 12 MiB of pixel storage plus renderer overhead and delay changes that affect future samples. Audio follows available pictures and still respects renderer backpressure. A memory warning disables further reservations. Previously submitted pictures drain normally. The default is off.
- To start live DASH behind the common audio and video edge, set `options.dashJoinDelay` in seconds. A value of 9 gives a nine-second margin on the lab's twelve-second window. A fresh `goLive()` uses the same setting. An explicit seek takes priority. Delays below 1 ms or beyond the window fail. Leave it nil to follow the MPD. This sets the starting position only.
- For two HTTPS origins with identical public DASH content, set `options.adaptiveMirrorOrigin` to the second origin. Use a canonical origin with no path, query or fragment. The MPD must have no query or fragment. Do not configure custom headers or bearer renewal. Only same-origin resources with public, query-free paths are eligible. One transport failure or HTTP 408, 500, 502, 503 or 504 allows one mirror attempt after 150 ms. The next resource starts on the primary again. Check `player.media?.dash?.mirroredResources` for validated, nonempty responses on the current reader, including prefetch.
- To authorize equivalent public broadcasts, call `try await player.openLive(primary, alternatives: [backup], autoplay: true)`. Supply one or two distinct direct HTTPS URLs without credentials, headers, query strings, fragments or playlist indirection. Numeric loopback HTTP is supported for tests. The shared retry budget covers every endpoint. A direct 408, 500, 502, 503 or 504 response or a measured live stall can advance to the next URL. The player rejects redirects and respects Retry-After by ending the attempt. Check `endpointIndex` for the current source, starting at zero. A pending delay does not advance it.
- Continuous HTTP broadcasts start once 1.2 seconds of media are here, which the clock or the frames in the stream tell. They wait no longer than 1.2 seconds from the first bytes, or for 4 MiB. Rust continues reading independently into a bounded queue of 32 blocks of up to 16 KiB each. A depleted live renderer holds the playback clock and reports `.buffering` while it refills. Each underrun within a minute of the last one collects more, up to 3.5 seconds. A broadcast without a window that was paused for more than three seconds joins again at now. Long stalls still use the live reconnect budget. A server that sends no faster than real time has that much startup latency. It tolerates bursty delivery without growing the decoded video queue.
- On multiplexed live HTTP sources the decoder reads ahead for roughly 120 ms of audio while retaining compressed video packets in decode order. It releases video when the queue reaches 24 packets, 250 ms of decode time or a 2 MiB payload threshold. High-frame-rate video uses display callbacks while attached, with a timer fallback when callbacks stop.
- Set `options.headers` for Authorization, Cookie, Referer, User-Agent, Accept, Accept-Language or X- headers. The Rust reader sends them only to the original origin. Header configuration is rejected for native playback and HLS. Use signed URLs or app-managed credentials appropriate to the chosen path. Keep URLs and header values out of logs.
- `options.requestTimeoutMs` configures the Rust connection and read timeout. The default is 6000 ms. Values are clamped to 100–15000 ms. A failed finite range read is repeated up to five times over six seconds for a transport interruption or HTTP 408, 500, 502, 503 and 504. A partial response can resume at the missing byte only with a matching strong ETag. Otherwise the reader discards the partial data and retries the whole range. A changed ETag or byte interval fails playback.
- Use `try await player.open(XVPByteSource(data: bytes))` for memory or provide a finite byte length and a synchronous, thread-safe read closure for a cache or virtual file. The closure receives an offset and maximum count. Short reads are valid. Throw on error and apply a deadline to blocking work. A replacement may overlap a returning read.
- Poll `XVPByteSource.isReadCancelled` within a long synchronous read. This flag belongs to the current Rust worker. Return or throw when cancelled. Set an independent deadline on a blocking system call.
- `close()` cancels immediately. Use `try await player.shutdown()` to wait for Rust worker cleanup before releasing file permissions. There are at most eight concurrent Rust workers per process, including inspection, thumbnail and retiring workers. A blocked provider keeps its slot until its read returns. To bound the caller’s wait, use `try await player.shutdown(timeout: .seconds(2))`. If this throws `XVPError.timedOut`, keep the file permissions and wait for a subsequent successful shutdown before releasing them.
- The app owns AVAudioSession activation, playback category, background capabilities and PiP restoration. `XVPPlayer(handleAudioInterruptions: true)` adds interruption and route-loss handling. Keep the player alive during PiP. Use `player.pictureInPictureController` for custom sample-buffer controls on supported devices. AVKit provides native controls.
- The player activates its audio session when a remote `.ts` URL plays automatically. Tap the video to show or hide the sample controls. Use the top-right button for full screen. The transport shows a live indicator on continuous broadcasts and adds seeking and **Go live** for a DVR window. If PiP is unavailable, the button explains why. The simulator's **Live MPEG-TS** shortcut uses the loopback harness.
- `bufferedRanges` gives disjoint intervals in media seconds. AVPlayer supplies its loaded ranges. On the Rust path, XVP intersects audio and video submissions from the published `currentTime`, using just the selected track for single-track playback. These ranges exclude downloaded bytes awaiting decode. Use `seekableRange` for the whole timeline or DVR window.
- On tvOS, place `XVPPlaybackTimeline(player: player, range: range, preview: preview)` inside a focusable control. Pass the current seekable window and an optional local preview in media seconds. Commit a single seek on Select and clear the preview on cancellation. `XVPPlaybackTimeline.accessibilityText(position:range:spans:)` reports the elapsed time in the window and the buffer up to the first gap. The remote still belongs to the host app when `showsControls` is false.
- Keep an `XVPRemoteScan(interval: .fifteen, accelerates: true)` in view state to vary the step for timeline previews. Pass the last preview or current position to `move(_:from:in:paused:)` and call `reset()` when leaving the timeline. Use `XVPSeekPreview(player: player, range: range, time: time)` for the preview label and optional artwork.
- On a full-screen Apple TV presentation, use `XVPPlayerView(player).matchesTVDisplay()` to opt in before playback. Keep it off for inline previews. Use one matching scene at a time. AVKit handles native assets. On the Rust path, XVP derives a refresh-rate hint from a bounded history of submitted picture timestamps and passes it with the video format to the [key window's display manager](https://developer.apple.com/documentation/avkit/avdisplaymanager). This respects the viewer’s Match Content settings. Inconclusive timestamps produce no new request.
- AVKit can change native audio or subtitle selections while paused. XVP updates `media.tracks` asynchronously when the system changes the selection. Options can include system-generated transcriptions.
- On macOS and tvOS, `player.prefersPictureReserve = true` lets an attached sample renderer queue extra high-rate video at normal speed to tolerate brief main-actor stalls. It is off by default. Eligible pictures have a duration of at least 8,333 and less than 25,000 microseconds and may start up to 225 ms ahead of the renderer. The player admits up to eight extra pictures (24 MiB) until readiness returns or the queue is flushed. A separate cap of twelve (36 MiB) covers extra pixel buffers still held across refills and seeks. These limits exclude the ordinary queue, decoder pools and renderer overhead. Memory pressure disables further admissions and cancels pending scrub previews. Already submitted media drains normally. Budget for higher memory use and measure the latency of changes to queued media on your target display.
- On macOS, put `XVPPlaybackScrubber(player: player, range: range)` in a SwiftUI control bar when `if let range = player.seekableRange` succeeds. It draws loaded intervals, previews a drag locally and seeks on release. The optional `onError` closure receives errors for the current connection.
- For a small, single-video-track MP4 with a single untrimmed edit, the Rust reader can correct a short decode duration from the composition timeline. A paused seek can hold an earlier picture at the requested time. The check uses up to 1 MiB of movie metadata already read during open. Incomplete evidence leaves the demuxer's estimate in place.
- `progress` counts submitted samples and exposes raw audio and video timestamps for the current Rust connection. Display readiness indicates that the layer can show a picture. It cannot establish that the viewer saw a particular frame or heard the corresponding sound. `requestedPosition` is separate from the first landed sample. Native DVR seeking is limited to the latest advertised seekable window.

## Decoder selection

`open(_:autoplay:decoding:options:)` accepts `.automatic` (default), `.native` and
`.software`. Observe `usesSoftwareDecoding` to see which path is active.
Automatic mode prefers AVPlayer for common Apple containers. If a native
open fails or MP4/MOV readiness lacks an enabled audio or video track,
XVP retries through software. This conservative check can also route
single-track movies through software. Use `.native` to require AVKit.
HLS always uses AVPlayer, including when selected through an M3U or PLS list.

| Input                      | Apple playback path                                                                                                                                                                                                      |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Local files, HTTP(S) files | AVPlayer or a Rust reader with validated ranges and a 256 KiB cache. Finite downloads without ranges are limited to 64 MiB.                                                                                              |
| Live TS                    | Streaming Rust reader, FFmpeg demux and synchronized PCM and video output.                                                                                                                                               |
| M3U, PLS                   | Follows the first eligible HTTP(S) entry. Local lists can also reference files inside the parent directory.                                                                                                              |
| DASH                       | Clear segmented streams, separate audio/video, dynamic refresh, SegmentTemplate, SegmentList, static sidx byte ranges, live DVR and consecutive periods. Automatic or manual video quality and preferred audio language. |
| HLS                        | Native adaptive streaming, including live, MPEG-TS and fragmented MP4 playlists.                                                                                                                                         |

The build takes its decoder, demuxer and parser lists from the web codec
recipe and adds dav1d for AV1. Tested inputs include MKV, WebM, TS, MP4,
MOV, AVI, FLV, WMV/ASF, MPEG-PS, 3GP, MXF, NUT and Y4M. Video examples
include H.264, HEVC, VP8/9, AV1, MPEG-1/2/4, ProRes, DNxHD and FFV1.
Audio examples include AAC, MP3, AC-3, E-AC-3, DTS, TrueHD, Opus, Vorbis,
FLAC, ALAC, WavPack, TTA, PCM and ADPCM.

- Prefer HTTPS. Native requests use Apple networking. The Rust path uses
  ureq with rustls, accepts explicit HTTP and rejects embedded credentials,
  non-HTTP redirects and HTTPS downgrades. FFmpeg has no URL protocols.
  Only open trusted sources. Manifest references can contact other hosts.
- Each initial connection has a 20-second deadline. After the first picture,
  a lost source reopens up to five times in ten minutes with an eight-second
  retry deadline, waiting 1, 2, 4, 8 and 15 seconds. A minute of playback
  gives all five back. A live stream rejoins at
  its edge and a finite item resumes at the playhead. HTTP 401, 403, 404 and
  410 and media the decoder rejects end a finite item at once. Pause cancels
  scheduled retries.
- An external VideoToolbox failure after playback starts can trigger a single CPU fallback on the reader. A finite source resumes at the outstanding seek or its previous clock. A live source rejoins at the edge. A running sequential input cannot rewind for this recovery. The host still owns audio session reactivation after a media services reset.
- The sample renderer attaches Core Audio when the first audio sample arrives. If queued media stops advancing for five seconds during playback, Rust requests one output rebuild. Ten seconds of steady progress restores this allowance. A second stall before recovery uses the retry policy above. The application still owns its audio session.
- The custom path uses a four-sample worker queue, a short renderer lookahead and stereo PCM by default. Set `options.surround` for 5.1 PCM from sources with at least six channels. VideoToolbox decodes 4:2:0 H.264 and HEVC on this path, including sources with subtitles or picture adjustments. Set `options.hardware = false` to decode in software. Check `progress.usesVideoToolbox` to see whether it supplied the buffers. A decoder or output failure during open triggers one software retry. For H.264 and HEVC this also covers first-picture failure after PCM has arrived. A retry preserves the current playback intent. The existing `usesSoftwareDecoding` property identifies the Rust pipeline, including its optional VideoToolbox path.
- Regular software output uses NV12 or 10-bit bi-planar buffers with common color tags. Odd dimensions use BGRA. Pictures that a camera took on its side, or as a mirror image, are put upright before subtitles are drawn on them, and tracks report their upright size. HDR appearance, anamorphic content, interlacing, surround routes, sustained performance and PiP require further qualification.
- The app owns commercial DRM authorization and renewal. RTSP requires a host gateway. Network share discovery remains outside the player. Decoder coverage cannot guarantee real-time playback for every profile or damaged file.
