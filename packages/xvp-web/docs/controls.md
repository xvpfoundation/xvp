# Queues and controls

Several titles, keys, system controls, receivers, and players in step. `player` comes from [`createPlayer`](../README.md#the-engine-alone).

## Queues

Opening an unprotected M3U or PLS list fills `player.queue` and selects the first
accepted HTTP or HTTPS entry. XSPF, ASX, WPL, QuickTime links, RealMedia lists and podcast feeds
work the same way. Nested playlists and self-references are skipped.
If that entry fails to load or decode, the app decides whether to advance.
Read `queue.labels` and `queue.index` to build a picker. You can
also build a queue from up to 2,000 files, URLs and [downloads](network.md#watch-without-a-network). A
download plays from the disk if it is complete when it has its turn.

To let people choose before anything plays, `await readPlaylist(url)` returns the entries
of an M3U list. Each has a `url`, a `label` and the `protocol` to open it with.
`detectProtocol(url)` tells what `open()` makes of an address.

```ts
const { queue } = player
await queue.replace([{ source: intro }, { source: film, label: 'Feature' }])
queue.append({ source: extras })
queue.repeat = 'all'
await queue.next()
```

Replacement opens paused. `next()`, `previous()` and `goTo(index)` keep the current
play intent. Pass a second boolean to `goTo` to override it. The player advances
automatically at the end of a finite item. Repeat accepts `off`, `one` or `all`.
Explicit navigation overrides repeat-one. `shuffle()` randomizes upcoming items.
`move(from, to)` preserves the active item. Removing the active entry with
`remove(index)` detaches it from the queue and lets playback continue. Opening
another source clears the queue. Persist lists in the host app if needed.

In the last 20 seconds of a title, once everything of it is here, the player loads the start
of the next one: the index and first pictures of a file, or the manifest and first segments
of HLS and DASH. The next title then starts without waiting for the network. That does not
happen while the browser asks to save data, for live streams, for entries with
`alternateURLs` or `analytics`, for readers of your own, and while a section repeats. What is
ready stays for a minute, as a signed address can expire.

### Preloaded audio transitions

For short local clips, prepare one continuous audio item while the
current player stays available. Set `crossfade` to zero (the default)
for a sample-contiguous join. A positive duration overlaps the outgoing
and incoming intervals using complementary linear gains.

```ts
import { prepareAudioSequence } from 'xvp-web'

const controller = new AbortController()
const program = await prepareAudioSequence(
  [
    { source: firstFile, start: 1, end: 9 },
    { source: secondFile, end: 12 },
  ],
  { crossfade: 0.5, signal: controller.signal },
)
await player.queue.replace([{ source: program.source, label: 'Two excerpts' }])
player.seek(program.starts[1]!) // Start of the overlap, 7.5 seconds
```

Use a Play button to begin. Each source must be a clear local `Blob` or
`File` with a decodable mono or stereo track. All clips must have the same
layout and rate (8–96 kHz). Choose sample-aligned bounds in seconds, up to
300 seconds per clip. The end is exclusive. Incoming audio starts at the
corresponding time in `starts`. No silence removal or codec padding
detection is applied. Select audible boundaries explicitly.

Use 2–32 clips. An overlap must be at least two samples and at most
five seconds. Each interior clip must accommodate both overlaps. Preparation
shares the two-job limit with `decodeFile`, has a five-minute deadline
and rejects gaps, duplicate samples, short reads or oversized output.
Call `controller.abort()` to cancel. A failed operation leaves the queue
alone. The returned 32-bit float WAVE blob is limited to 32 MiB including
its header. Allow additional memory for decoder buffers, temporary output
and the final blob. Release it and its queue item when done.

Pass the original `program.source` to the same SDK instance to reserve
50 ms for submitting audio when starting or resuming. This adds 40 ms
over normal managed file playback and reduces the chance of overlapping
the first two buffers when the page is busy. A copy of the blob, including
one restored from storage, uses ordinary file timing. Longer stalls can
still interrupt playback.

This prepares a single audio item. Ordinary queue changes, remote sources
and video still open separate playback sessions.

## Localized transport controls

`controlLabels(language, overrides)` returns a frozen set of labels for a
host's buttons, screen reader descriptions, status text and seek controls.
It works before player creation. English is the default and fallback for
unknown or malformed language tags. Arabic includes regional tags such
as `ar-EG` and `ar-SA`. Pass a complete set of overrides with
its own `language` for another translation. Formatters handle full phrases.

```ts
import { controlLabels } from 'xvp-web'

const labels = controlLabels('ar-EG', { replay: 'إعادة التشغيل' })
toolbar.lang = labels.language
toolbar.setAttribute('aria-label', labels.group)
player.subscribe(({ state }) => {
  const action = state === 'playing' ? 'pause' : state === 'ended' ? 'replay' : 'play'
  playButton.setAttribute('aria-label', labels[action])
})
```

`<xvp-player>` has [words of its own](xvp-player.md#words-and-languages) and uses
these labels, too. Open the test page with `?lang=en` or `?lang=ar` to try them. The
rest of that page remains English.

## Keyboard, pointer and directional controls

Input handling is opt-in. Use a focusable surface around the player and
keep the actions available through native buttons as well. Choose
shortcuts that make sense for your audience and keyboard layouts.

```ts
surface.tabIndex = 0
surface.setAttribute('aria-label', 'Video player')
const detach = player.bindControls(surface, {
  keys: { Space: 'toggle', KeyM: 'mute', ArrowRight: 'forward', ArrowLeft: 'backward' },
  swipes: { left: 'backward', right: 'forward' },
  directionalFocus: true,
})
// Call detach() when removing the host controls.
```

Shortcuts use physical codes for letters, digits, arrows, Space and
MediaPlayPause. Only the focused surface responds. Modifier chords, text
composition, native fields and child elements keep their normal behavior.
Forward and backward seek five seconds on a seekable timeline. The
`louder` and `quieter` actions change gain by five percentage points.
Mute restores the last audible level. Assigning a new map replaces the
previous bindings. Destroying the player removes all listeners.

Swipes use the primary pointer. Move at least 40 CSS pixels within 750 ms
and at least 1.5 times as far along one axis as the other. The browser
retains scrolling and pinch zoom. For a dedicated horizontal swipe area,
consider `touch-action: pan-y pinch-zoom`. Cancelled gestures do nothing.

For arrow navigation, mark up to 128 native buttons inside the surface
with `data-xvp-focus`. Enter or Space activates the focused button as usual.
Focus follows the physical layout, favoring controls in the same row or
column. Hidden, inert and disabled buttons are excluded. There is no
wrapping or focus trap. The host owns focus styles, labels and initial focus.

## System media controls

After opening a source, call `player.setMediaSession({ title: 'Night Signal' })`
to handle play, pause, seek and queue navigation through the browser’s
[Media Session API](https://developer.mozilla.org/en-US/docs/Web/API/Media_Session_API).
A false result means the API is unavailable. Browsers choose which commands to
expose. Finite media reports its position and speed. Live streams omit the timeline.
On macOS, video playing in the visible page uses the player's own timeline to
avoid dropped frames. Background playback and Picture in Picture still report
the position to the system.

One player owns the controls at a time. Enabling another XVP player transfers
ownership. Source changes retain the controls and clear the previous metadata.
Supply new metadata yourself. XVP never copies source URLs or file names into it.
Pass `null` or destroy the player to release its handlers. Apps managing their own
system handlers should keep this feature disabled. Enabling controls does not
grant permission to play in the background.

For managed files, XVP also listens for completed audio buffers. When a
hidden tab has a pending refresh and its timer is late, those completions
can trigger a refill. The audio clock, queue bounds and section endpoints
still apply. This requires a running Web Audio context and delivery of
events to the page. A frozen page, suspended context, device lock or OS
pause can interrupt playback. Returning to the tab never forces a restart.

## Browser receiver controls

For a public, clear MP4 that a receiver can fetch independently, delegate
playback to the browser. Serve the app securely and enable CORS and range
requests on the video server. Use a public HTTPS URL ending in `.mp4`
without credentials or a query. XVP leaves out a fragment. Loopback HTTP is allowed for local
tests. A receiver generally cannot reach a URL on the sender's loopback.

```ts
await player.open(publicURL, { output: 'browser' })
const unsubscribe = player.subscribe(({ castState, castAvailable }) => {
  picker.hidden = !castState || castState === 'unsupported'
  picker.disabled = castAvailable === false && castState === 'disconnected'
  status.textContent = castState ?? ''
})
picker.onclick = () => player.output.promptCast().catch(showPickerError)
discover.onclick = () => player.output.setCastDiscovery(true).catch(showDiscoveryError)
stopDiscovery.onclick = () => player.output.setCastDiscovery(false).catch(showDiscoveryError)
// Call unsubscribe() when removing the controls.
```

Discovery is opt-in. The browser may refuse it or omit availability
events. The picker needs a user gesture and may still work without
discovery. Watch `playback.castState` for connection changes. A resolved
picker request alone does not establish a connection. Use the same picker
to change outputs or return to local playback. The media element remains
responsible for position, pause and seek. Replacing the source retires
the element and its availability watch.

This path uses [Remote Playback](https://www.w3.org/TR/remote-playback/)
where offered by the browser, including [desktop Chrome](https://developer.chrome.com/blog/chrome-121-beta#remote_playback_api_on_desktop).
It also supports [Safari's AirPlay picker](https://developer.apple.com/documentation/webkitjs/adding_an_airplay_button_to_your_safari_media_controls).
Discovery, pairing, supported receivers and actual transfer are browser
decisions. XVP does not load the [Google Cast sender framework](https://developers.google.com/cast/docs/web_sender/integrate)
or select a custom receiver application. Physical AirPlay and Cast
handoff, continuity and remote controls still require device verification.

To cast a file that XVP is already playing, call
`await player.output.useBrowser(publicURL)` and open the picker once it
resolves. The position, rate, volume and play state carry over. After the
receiver disconnects, `await player.output.useManaged()` returns the same
file to XVP at the receiver's position.

Only use trusted, public files and endpoints, including redirect targets.
The browser manages requests, redirects and same-origin cookies. The
receiver can learn the URL. No custom request policy, DRM, local blobs,
sidecar delivery, MSE streams or managed file processing is provided on
this route. Without that setting, `open` never opts a source into these
SDK controls.

## Viewer progress and skip markers

Use a distinct profile ID for each viewer and a stable media ID for each
edition of a finite title. Wait for the paused open before restoring progress.
The host supplies the marker intervals and chooses when to save.

```ts
import { clearViewingHistory } from 'xvp-web'

await player.open(movie)
const nav = player.navigation
nav.setMarkers([
  { kind: 'intro', start: 0, end: 4 },
  { kind: 'credits', start: 49, end: 58 },
])
await nav.restore('viewer7', 'episode3-v2')
const unsubscribe = player.subscribe(({ activeMarker }) => {
  skipButton.hidden = !activeMarker
  skipButton.textContent = activeMarker?.kind === 'intro' ? 'Skip intro' : 'Skip credits'
})
skipButton.onclick = () => nav.skipMarker()
bookmarkButton.onclick = () => nav.bookmark('Watch again')
saveButton.onclick = async () => {
  await nav.save('viewer7', 'episode3-v2')
}
forgetButton.onclick = async () => {
  await clearViewingHistory('viewer7', 'episode3-v2')
}
```

Use up to 32 ordered intervals within the title, in seconds. The start
is included and the end excluded. Skip preserves play intent. Supply
markers again for each new source. Call `unsubscribe()` when removing the UI.

Read `nav.bookmarks` in chronological order. Jump with
`nav.goToBookmark(index)` or delete with `nav.removeBookmark(index)`.
Redraw the list after edits, since indices can change. Marking the same
time updates its label. Each title allows 64 bookmarks with single-line
labels up to 256 UTF-8 bytes. Render labels as plain text.

Saving explicitly writes the IDs, duration, resume position and bookmarks
to IndexedDB on this origin. Use 1 to 96 ASCII letters, digits, periods,
underscores or hyphens per ID. Keep secrets and personal information out
of IDs and labels. Same-origin scripts can read this storage. It can be
blocked or cleared by the browser. At 256 saved titles across all profiles,
new saves reject until space is freed. Updates remain possible. Await writes
before logging out. Omit the media ID from `clearViewingHistory` to remove
all saved titles for that profile. Deletion leaves the current session intact.

Restore returns false for a missing record or duration mismatch. It checks
the declared duration of adaptive presentations to tolerate decoder padding.
A completed title restarts at zero. Success requests a seek. Observe playback
for the resulting picture. A newer seek, play request, bookmark edit, source
change or destruction cancels an outstanding restore with `AbortError`.
Handle storage failures separately so viewers can still play without saving.

To opt into automatic saves, wait for the restored seek to settle, then
attach one observer to the open title. For example, a host can attach
it when the viewer first presses Play.

```ts
const stopSaving = nav.autoSave('viewer7', 'episode3-v2', () => {
  statusLabel.textContent = 'Could not save your place.'
})

async function leaveTitle() {
  stopSaving()
  await nav.save('viewer7', 'episode3-v2')
}
```

Once playback starts, XVP checkpoints every 15 seconds of uninterrupted
playing state, on pause or completion, and when the page becomes hidden.
Opening a title and leaving it paused preserves any prior record. A
checkpoint requires a settled timeline. Page suspension, immediate queue
advancement and tab closure can prevent a write from finishing.

Automatic saves are off by default. A new observer replaces the previous
one. Stopping, replacing the source or shutting down cancels outstanding
automatic writes. Stop before restoring another record, clearing history
or changing profiles. Reopen the title when switching viewers to clear
in-memory bookmarks. Use an explicit, awaited save before leaving if the
host needs confirmation.

## Synchronized players and watch parties

Open the same edition of a finite managed file on each player. Activate audio
with a local user gesture on each device first. Use a fresh session ID for
each leader, title and restart. The host supplies the authenticated room,
membership checks, clock alignment and message transport. A sample carries
only the session ID, sequence, duration, position, rate and play intent.
It contains no source URL. The ID is a routing label, never a credential.

For two players on one page, deliver samples directly. Send on each command
and periodically to correct drift. Mute the second player to avoid echoes.

```ts
const session = crypto.randomUUID()
const sample = primary.sync.lead(session)
secondary.volume = 0
const guest = secondary.sync.follow(session)
function update() {
  const value = sample()
  if (value) guest.apply(value, 0)
}
const timer = setInterval(update, 200)
primary.play()
update()

function leave() {
  clearInterval(timer)
  guest.stop()
}
```

For remote viewing send the same samples with a timestamp on the room clock.
After authenticating a message, call
`guest.apply(message.sample, (roomNowMs() - message.sentMs) / 1000)`.
The receiver ignores other sessions, non-increasing sequence numbers,
invalid times and rates, durations mismatched by more than 1 ms and ages
outside 0–2 seconds. It returns null on rejection. Duration alone cannot
identify a title. Rate-limit incoming commands at the transport boundary.

A primed, synchronized player starts its media clock as part of the play
request when the audio context is running. A late display callback can
still delay visible motion. The follower projects the leader's position by
transit time at the leader's
rate. During playback it preserves scheduled audio within 120 ms of the
target, and allows one second for an earlier corrective seek to settle.
Jumps over 500 ms and exact pauses take priority. Inspect the returned
`drift` (seconds before correction) and `seek` to monitor recovery.
At a running join, XVP also projects up to two seconds of preparation
time through continuously buffered media before the first draw. Readers
can refill for up to 300 ms after initial priming. After 120 ms without
progress, XVP normally stops refilling. If a refresh arrives at least
40 ms late while waiting on video, it allows one 35 ms recheck within
that 300 ms budget. When a software video reader falls behind during
priming, a refill can transfer up to seven pictures in two messages of
at most four and three pictures. Rust permits that request only with two
or fewer retained pictures. After the first split transfer, the reader
can request the next four pictures while waiting for three, or vice
versa. FFmpeg still decodes in sequence. The reader stops at six queued
pictures and owns at most nine including transfers. A picture larger
than 1280 × 720 pixels ends its batch. Pictures discarded to catch
up count as drops. Send fresh samples to correct residual drift after a
slow start.
Samples are unavailable while the leader is loading or buffering. If
updates stop, the guest continues independently. Local play, pause,
stepping, seeking or rate changes detach it. Replacing the source, starting
reverse or section repeat, changing roles and shutdown retire the old link.
Call `follow` again to rejoin. This route does not lock hardware clocks.
