# Streams

Radio, live shows, ad breaks, backups and receivers. `player` comes from [`createPlayer`](../README.md#the-engine-alone).

## MP3 radio

Select **MP3 radio (ICY)** in the player or open a station explicitly. The
example reads the latest title whose audio has reached the playhead. Refresh
it as playback advances. An empty title clears the previous one.

```js
await player.open(stationURL, { protocol: 'icy' })
function updateStation(label) {
  const now = player.playback.currentTime
  const titles = player.metadataBetween(0, now + 0.000001)
  label.textContent = titles.at(-1)?.title ?? ''
}
```

The HTTP server must send a continuous `audio/mpeg` response and support
[ICY metadata](https://cast.readme.io/docs/icy). For cross-origin playback,
allow the `Icy-MetaData` request header in preflight and expose `icy-metaint`
to JavaScript. Valid intervals are 512 through 1,048,576 compressed bytes.
The initial join can skip up to 64 KiB before two consecutive frame headers.
The decoder requires [WebCodecs MP3](https://www.w3.org/TR/webcodecs-mp3-codec-registration/)
and MPEG-1 Layer III with a stable channel count and sample rate. The
bitrate can vary. A paused player stops feeding its bounded audio queue.
The station can disconnect during a long pause. Reconnecting starts a
new live timeline and clears retained metadata.

Each complete `StreamTitle` up to 512 bytes becomes an event with scheme
`icy`, its bytes and the title as plain text. Titles that are not UTF-8 are
read as Latin-1, which many stations send. The timestamp
counts complete audio frames preceding the metadata boundary. Station
updates can be sparse or delayed. XVP ignores station links and retains
at most 128 events per connection. Never interpret a title as markup.

## In-band metadata

After opening a clear fragmented MP4 stream through Media Source, query
events by **start time** in media seconds. The beginning is inclusive and
the end is exclusive. For example, to refresh a recent track list after
a seek or when the timeline advances, call this from your UI update:

```js
function recentTitles(player, list) {
  const now = player.playback.currentTime
  const events = player.metadataBetween(Math.max(0, now - 30), now + 0.001)
  const rows = []
  for (const event of events) {
    if (event.start > now || !event.title) continue
    const row = document.createElement('li')
    row.textContent = event.title
    rows.push(row)
  }
  list.replaceChildren(...rows)
}
```

Each result contains `start`, optional `duration` in seconds, `scheme`,
`value`, numeric `id` and an independent `Uint8Array` named `data`. Treat
everything as untrusted. Never fetch a scheme URI, insert a title as HTML
or put payloads into analytics. For the
[HLS ID3 scheme](https://developer.apple.com/documentation/http-live-streaming/about-the-common-media-application-format-with-http-live-streaming-hls)
the optional `title` covers an unmodified UTF-8 TIT2 frame in an
[ID3v2.4 tag](https://id3.org/id3v2.4.0-structure), up to 512 bytes.
Other payloads remain opaque.

The parser accepts top-level version-one `emsg` boxes and applies the
same timestamp offset as the media fragment, including period changes
and HLS discontinuities. See [DASH-IF timing guidance](https://dashif.org/docs/IOP-Guidelines/DASH-IF-IOP-Part10-v5.0.0.pdf#page=9).
A zero timescale prevents timing an event and can cause the browser to
reject the whole fragment. XVP marks that bounded box as padding in the
clear append buffer without moving any samples. No metadata is returned
for native HLS or transport-stream ID3. Of a stream with DRM, only the
events of its playlist or manifest appear, not those inside its media.

XVP inspects at most 128 top-level headers and 16 message bodies up to
8 KiB per append. The current connection retains at most 128 events
ordered by onset. Duplicate scheme, value, ID and onset share one entry.
Only a successful append can publish events. Removing media retires
the corresponding onsets, and reconnecting or replacing a source starts
a new collection. Queries return the retained data at that instant.
They do not load missing fragments or guarantee delivery of every event.

## Program dates, date ranges and ad breaks

`playback.programTime` is the wall-clock time of the current picture, in
milliseconds since 1970, when an HLS playlist has `EXT-X-PROGRAM-DATE-TIME`.

`EXT-X-DATERANGE` entries appear in `metadataBetween()` with the scheme
`EXT-X-DATERANGE`. `value` holds the `CLASS`, and `data` the complete attribute
list as UTF-8 text. A playlist can add an end to a range later. The new version
then replaces the earlier one.

The events of a DASH manifest, its `EventStream` elements, appear there too, on demand and
live. `scheme` and `value` are those of the stream, and `data` holds the message: decoded
from Base64 if the event says so, the bytes of the `Binary` element for
`urn:scte:scte35:2014:xml+bin`, or else the text or the XML inside the event. So one loop
finds the splice messages of the manifest and those of `emsg` boxes:

```js
const now = player.playback.currentTime
for (const event of player.metadataBetween(now, now + 30))
  if (event.scheme.startsWith('urn:scte:scte35')) prepareBreak(event.start, event.data)
```

A manifest announces its events ahead of time, up to 64 that are still to come, and those of
the last minute after a seek. The same event in the next version of a live manifest does not appear
twice. XVP reads up to 1024 of them from a manifest, and ignores messages over 8 KiB.

HLS interstitials play over the stream in a second player:

```js
const breaks = player.playInterstitials((current) => {
  skipButton.hidden = !current?.skippable
  label.textContent = current ? `Ad ${current.index + 1} of ${current.count}` : ''
})
skipButton.onclick = () => breaks.skip()
```

XVP plays date ranges of the class `com.apple.hls.interstitial` with an
`X-ASSET-URI` or `X-ASSET-LIST`, before the stream (`CUE="PRE"`), at their start
time or after it (`CUE="POST"`). It respects `X-RESUME-OFFSET`, `X-PLAYOUT-LIMIT`,
`X-RESTRICT` and `CUE="ONCE"`. A break before the stream loads together with it, and
any other one up to 15 seconds ahead. A break that cannot load, or that stands still for
8 seconds, is passed over. With `SKIP-CONTROL` in its list, `current.offered` says when the
service wants a button to skip. During a break, the play and pause controls of
the player act on the break. A live stream continues after what the break
replaced, and a queue waits for a break after the current item. Opening another
source ends the break. Nothing plays until you call `playInterstitials()`.

## Data for the whole stream

An HLS master playlist can say more about a film with `EXT-X-SESSION-DATA`, such as its
title in several languages. It is there once `open()` resolves:

```js
const titles = player.sessionData.filter(({ id }) => id === 'com.example.title')
const title = titles.find(({ language }) => language === navigator.language) ?? titles[0]
if (title?.value) heading.textContent = title.value
```

An entry has a `value`, or a `url` with the `format` `json` or `raw`. XVP never loads the URL.
Decide yourself whether you trust it. XVP keeps up to 256 entries, and the first one of each
`id` and `language`.

## Alternate stream URLs

For a public HLS or DASH service with equivalent manifests at different
addresses, provide one or two backups in priority order.

```ts
await player.open('https://primary.example/live.m3u8', {
  protocol: 'hls',
  alternateURLs: ['https://backup.example/news.m3u8'],
})
playButton.onclick = () => player.play()
```

All endpoints must use the same protocol and content. For a finite
presentation they must share the same timeline. Use absolute HTTPS
addresses without query strings. HTTP loopback is available for tests.
Each endpoint must serve its own segments and keys on its own origin.
The player omits cookies and denies redirects. Custom request settings,
DRM, channel lists and native HLS are excluded. Queue entries can set the
same options individually.

XVP monitors live playhead progress every half second during playback.
A five-second stall or a reported HTTP 408, 500, 502–504 or 506–599 can
advance to the next URL after resource retries. So can a server that takes a
request and never answers. While there is another URL, XVP waits four seconds
for the first byte of each answer, and at most 20 seconds for a stream to open.
These checks cannot detect
black pictures or missing sound if time still advances. XVP never switches on
an access denial, rate limit or visible `Retry-After` response. Expose that
header through CORS when needed. A client cannot distinguish every network
failure from a local access restriction. A connection that fails at startup
without a status does not authorize a new endpoint.

`playback.endpointIndex` is zero on the primary. Switching opens a new
connection, counts against the same five starts per ten minutes and can
cause a visible gap. Watch `playback.retries` for actual connection
restarts. An initial switch still opens paused. A live replacement joins
its edge and a finite replacement resumes at the stored position.
Reopen the original source to reset the endpoint order.

### Backups and steering inside a manifest

XVP uses backups that the manifest itself lists, without any option:

- Repeated HLS variants with the same bandwidth and resolution, with their own
  audio groups.
- HLS `PATHWAY-ID` and `EXT-X-CONTENT-STEERING`, including pathway clones.
- Several `BaseURL` elements in a DASH manifest, with `serviceLocation` and
  `ContentSteering`.

When a server fails, every track moves to the next one from the same position and
playback continues from the buffer. The failed server is avoided for five minutes.
With a backup available, a server that does not answer within about four seconds
counts as failed. An unreachable steering server leaves the current order in place.

### Data use and analytics

```js
await player.open(url, {
  adaptive: {
    limitToPlayerSize: true,
    analytics: { contentId: 'episode-7' },
  },
})
```

`limitToPlayerSize` never chooses a quality with more pixels than the player covers
on screen. XVP also avoids a picture size for five minutes after the device dropped
more than a quarter of its pictures.

`analytics` adds [Common Media Client Data](https://cta.tech/standards/cta-5004/)
to every request: as the `CMCD` query parameter, or as request headers with
`headers: true` if the server allows them. The session ID is a random UUID unless
you set one. Nothing is sent without this option.

## Live replay

For Rust-managed HLS and DASH, use local replay when the viewer needs
to rewind without retrieving old segments from the origin.

```ts
await player.open(url, { protocol: 'hls', adaptive: { historySeconds: 45 } })
replayButton.onclick = () => {
  if (!player.instantReplay(5)) showMessage('Five seconds of local history are unavailable')
}
```

`playback.localHistory` reports the contiguous buffered range ending at
the playhead. Replay keeps play or pause intent. It returns false when the
whole interval is unavailable, including during seeks and on finite media.
It never requests remote history as a fallback. Normal downloads and playlist
refreshes continue. The XVP web player offers **Replay 5s** in Stats.

Choose 5 to 120 whole seconds. The default is 25. This sets a target,
not a storage guarantee. XVP can retain additional media for decoding and
batches removals. The browser may evict data earlier. Longer settings
increase buffer pressure at high bitrates. Replacing the source, losing the
connection or seeking outside the buffer can discard history. No replay data
is written to the disk.

For Rust-managed live HLS and DASH, opt into gentle catch-up with
`await player.open(url, { adaptive: { liveTargetSeconds: 4 } })`.
Choose 1.5 to 60 seconds. The target guides `goLive()` and recovery from
lag. It does not force an initial seek or add delay to a closer stream.
DASH can raise the target to account for batched updates.

At normal speed, XVP temporarily requests 1.05× after a second at least
one second beyond the target with two seconds buffered. It restores 1×
within 250 ms of the target or when headroom falls below one second.
An explicit seek or `goLive(offset)` keeps the chosen position. Use
`goLive()` to follow again. A manual speed takes precedence. Check
`playback.catchingUp` and `playback.liveOffset` in seconds while a live
window exists. The offset uses the known media edge and can jump as
manifests refresh. It cannot measure camera-to-screen latency.

Check `playback.liveWindow` for the latest contiguous replay range in seconds.
Dynamic DASH and live HLS can retrieve history from the origin. DASH goes back as far
as `timeShiftBufferDepth` says. Without it, a viewer can go back to the first segment
that a `SegmentTimeline` lists, or an hour if the segments are only numbered. With
separate audio, the range covers history available to both selected tracks.
Startup still joins near live. A seek outside the local buffer fetches the
requested media and decoder preroll. Low-latency HLS can start at a full
segment or a part marked `INDEPENDENT=YES`. Without a random access point
XVP uses the [buffered interval](https://developer.mozilla.org/en-US/docs/Web/API/HTMLMediaElement/buffered).
Native HLS uses the browser's [seekable interval](https://developer.mozilla.org/en-US/docs/Web/API/HTMLMediaElement/seekable).
The range can shrink or disappear as segments expire or the connection changes.
Raw live TS has no replay window.

Use `skip(-5)` to rewind, `seek(player.playback.liveWindow.start)` to return to the oldest
available point or `goLive()` to return to live. Without `liveTargetSeconds` that is as far
from the edge as the service wants its viewers: the suggested delay of a DASH
manifest, the hold-back of an HLS playlist, or three HLS segments. When a live
DASH service publishes several segments at a time, the player can leave more in
reserve to avoid a stall before the next update. Pass a nonnegative offset to
`goLive(secondsBehind)` to override that choice. These operations
preserve pause state and clamp to the current range. The edge reflects the latest known
availability. It can lag the broadcaster, especially after a long pause.
If the next DASH segment has expired, playback continues from the buffered
picture into the earliest available segment. The missing interval is skipped.

## Contribution feeds through a gateway

For RTSP, RTP, UDP multicast, SRT and RIST, a host service receives the
original transport. XVP plays its HTTP output. The browser has no access to
the ingest socket or its credentials. For example, a broadcaster can expose
one authorized low-latency transport stream at a fixed application route.

```ts
const gateway: MediaGateway = (feed, signal) => {
  if (feed.transport !== 'srt' || feed.id !== 'studio-1') throw Error('Unknown feed')
  signal.throwIfAborted()
  return {
    url: new URL('/media/studio-1.ts', location.origin),
    protocol: 'ts',
    requests: { credentials: 'same-origin' },
  }
}
await player.open({ feed: { id: 'studio-1', transport: 'srt' }, gateway })
playButton.onclick = () => player.play()
```

The service must authorize the viewer and map a catalogue ID to a fixed
ingest configuration. Keep passphrases on the server. Never pass an
untrusted address to a receiver or shell. Use 1–128 ASCII letters, digits,
underscores or hyphens for the ID, starting with a letter or digit. The
resolver can return a promise. Pass the supplied signal to setup requests
and release leases when it aborts. A replacement, setup failure, terminal
playback error or shutdown releases the feed. A pause keeps it open.
Limit lease lifetimes on the server too, in case the tab disappears. A
resolver that fails or takes too long rejects `open` with an `XvpError` whose
code is `network` or `timeout`. Its own message stays out of it.

Return an absolute HTTPS URL without embedded credentials. Loopback HTTP
is available on local HTTP test pages. The output protocol can be `ts`,
`ts-wasm`, `hls` or `dash`. Each uses the existing codec and playback
limits for that route. Supply `adaptive` for HLS or DASH settings.
By default XVP omits cookies, restricts requests to the output origin and
rejects redirects. Explicitly list any additional origins in
`requests.allowedOrigins`. Native HLS cannot enforce this request policy.
`timeoutMs` beside `gateway` bounds resolver time in milliseconds
(1–60000, default 15000). Media requests have separate deadlines.
Reconnects reuse the same endpoint. For a different endpoint reopen the
feed. Pause and playback controls affect presentation only.

The repository includes a loopback service exercising all five input
transports in `lab/web/web-gateway.mjs`.

## WebRTC receiver playback

Pass an active `MediaStream` to `open()`. For a peer with a
single program, add each remote track to the same stream. The app owns
signaling, connection health and reconnection. XVP does not request
camera or microphone access.

```ts
const remote = new MediaStream()
let opening: Promise<void> | undefined
peer.ontrack = ({ track }) => {
  remote.addTrack(track)
  if (!opening) {
    opening = player.open(remote)
    opening.then(() => {
      playButton.onclick = () => player.play()
    }, showPlaybackError)
  }
}
```

The [track event](https://developer.mozilla.org/en-US/docs/Web/API/RTCPeerConnection/track_event)
provides the receiver track. XVP assigns the stream to the browser's
[srcObject](https://developer.mozilla.org/en-US/docs/Web/API/HTMLMediaElement/srcObject).
Opening waits for media data and starts paused. Use a user gesture to
play. Pause affects local presentation only. The peer may keep receiving
data. Resuming follows the source. Seeking, rate changes, track menus,
managed audio effects and DVR replay are unavailable for this source.

Replacing the source or shutting down detaches the element. XVP leaves
the tracks and connection open for other consumers. Remove ended tracks
from the stream and handle disconnection in your app. A stream that
becomes inactive ends playback. A stalled stream can fail and must be
replaced by the host. A call to
[`track.stop()`](https://developer.mozilla.org/en-US/docs/Web/API/MediaStreamTrack/ended_event)
does not itself emit the track's ended event. Explicitly close the player
when leaving a call.
