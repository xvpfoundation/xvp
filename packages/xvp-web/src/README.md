# Following a frame through XVP

See the [architecture guide](../../../ARCHITECTURE.md) for the shared design.
Start with [Player.seek](player.ts) for a file or [StreamPlayer](streams.ts)
for a stream. The useful distinction is which clock drives playback. Files
and MPEG-TS broadcasts use Web Audio. Browser-managed streams
use the video element.

The [SDK](sdk.ts) defines the public types. Its [session](session.ts) owns the
active source, the [queue](queue.ts) and the [display](display.ts). Replacing a
source cancels pending reads, exits Picture in Picture and clears its text tracks.
A channel list retains the origin policy of the original request when the
viewer moves to the next item. See [request handling](requests.ts).
[ahead.ts](ahead.ts) loads the start of the next item while the last seconds of this
one play. For a stream it runs the engine without an output, so that the engine
chooses what to load.
Its groups of controls, such as [sound](sound-controls.ts) and
[picture](picture-controls.ts), see the session only as a [stage](stage.ts).
The interface that people see is a [layer of its own](#the-finished-player).

## Open a file

1. [session.ts](session.ts) takes a file or URL, chooses a player and requests a
   repaint. [source.ts](source.ts) asks for the [first 8 MiB](start.ts) and passes
   the response headers to [Rust](../../../crates/xvp-core/src/source.rs) to
   select range reads or a bounded download. The [window](remote.ts) that all
   readers share takes the start of the file from this answer, so that the first
   picture needs a single request. Once no reader follows it, the answer ends.
   Every other request asks for as much as a reader is about to need, and the
   reader goes on as soon as its own bytes are here. The window checks each
   answer against the size of the file and counts the bytes received. Full
   downloads, playlists and adaptive responses share a [bounded reader](response.ts).
   It combines tiny chunks into blocks and caps the initial allocation hint
   at 1 MiB, even if the server advertises a larger body.
2. [inspect](media.ts) reads the header and returns a decoder plan. Check
   audio and video independently. A browser can play H.264 while XVP decodes
   the accompanying AC-3 track in [a worker of its own](sound.ts), or FFmpeg a
   DTS track. MPEG-4 video has [another worker](pictures.ts), so that sound
   never waits for pictures. Before that, XVP's decoder looks at what the file
   says about the pictures. A stream that it does not know goes to FFmpeg.
3. [Player.open](player.ts) creates a Rust transport and seeks to zero.
   Its abort signal covers inspection only. The probe reader closes as
   soon as it returns metadata. The player retains the Rust decoder plan
   until the source closes, including across seeks.

A partial response must identify the total file size. If the browser cannot
read it from Content-Range, XVP tries HEAD once. A server without usable
ranges and a known size requires a bounded download of at most 64 MiB.
Workers read at most 256 KiB per chunk and each has a 256 MiB WASM ceiling.
The small FFmpeg reader supplies packets to WebCodecs. The full module
loads on demand for software decoding and inputs requiring a decoder to
discover dimensions or timestamps. See the [build configuration](../../../codecs/configure.sh).

An application can turn FFmpeg off for the page. [codecs.ts](codecs.ts) is the
only place that starts its modules, so the setting is checked there and in the
worker that converts segments, not by those who ask for them. They get a
`NeedsFFmpeg` error at once. [media.ts](media.ts) then plans with the decoders
that are left, and [file.ts](file.ts) tells the Rust reader that no other one
can help. A sound or a subtitle that it does not know is then listed and cannot
be played, instead of handing over the whole file.

## Seek and decode

A [Segment](segment.ts) owns the readers, queues and cancellation signal
for one seek. It also remembers the seek epoch returned by
[the Rust transport](../../../crates/xvp-core/src/lib.rs). A new seek disposes
the old segment before creating another one, even when seeking to the same
time. A late error from an aborted segment must never restart the new one.

- [decode.ts](decode.ts) feeds encoded chunks to WebCodecs. Each track can
  wait for room independently. A decoder can consume packets before emitting
  its first frame, so its dequeue event must also wake the reader.
- [codecs.ts](codecs.ts) requests packets or decoded output from
  [codec-worker.ts](codec-worker.ts). The worker calls the
  [FFmpeg bridge](../../../codecs/worker.c). Keep reads and allocations bounded
  here, including when a file header is corrupt.
- [worker.ts](worker.ts) starts every worker, also when the package comes from
  another origin than the page.
- [pictures.ts](pictures.ts) hands packets to [picture-worker.ts](picture-worker.ts),
  which has XVP's own decoder. At most four packets and pictures are on their
  way at a time, so a paused player stops the worker and loses nothing. On the way
  to a seek target there are up to 16, for their pictures are not kept. A picture that
  nobody took has to be closed. The worker takes one packet per turn. That way a
  seek does not wait for those that it makes useless.
- Track end and an empty queue mean different things. If audio ends early,
  video must continue. If the audio reader is still running and falls
  behind, pause the clock until it catches up.

Decoder timestamps are in microseconds. The transport and Web Audio use
seconds. Subtract the file origin after converting a timestamp to seconds.
Add the origin back when seeking a reader. For example, with a source origin
of 5 seconds, a seek to 2 seconds requests source time 7 seconds.

On a software file seek, the worker decodes forward from a random access
point. It holds the last picture before the target until it sees the next
timestamp or drains the decoder. Older frames never need a pixel conversion
or a cross-thread transfer. Keep the preceding timestamp with the held
picture so Rust can step backward to the previous frame on a variable-rate
timeline. A decoded preroll picture ends consecutive damage. The worker
reports progress at most once per second without completing the pending
read. The overall seek deadline still applies.

The worker maps the output planes' range and matrix and the source
primaries and transfer to [WebCodecs color fields](https://www.w3.org/TR/webcodecs/#video-color-space-interface).
Pixel conversion to limited-range I420 must describe that new range.
Browsers can normalize or ignore fields. The [color test](../tests/color.spec.mjs)
compares a seek against a directly constructed frame in the same engine.
Display calibration, HDR tone mapping and physical panel output need separate tests.

If a decoder fails after accepting its configuration, [nextDecoder](media.ts)
asks the [Rust plan](../../../crates/xvp-web-files/src/media.rs) to retire that decoder and the player seeks again at the current position.
Keep this progression one-way so a corrupt track cannot cause a retry loop.
The last decoder of a track is not retired at once, because the media is often fine:
a browser takes decoders back from a page in the background, or its graphics process
ends. [decodeTrack](decode.ts) then starts a new one behind the last output, without a
seek. If that one fails at the same place, `Renewals` in [media.rs](../../../crates/xvp-core/src/media.rs)
leaves out a longer and longer part, up to the next independent sample, and gives up
after a few tries.
The [WebCodecs adapter](decode.ts) also detects a device that keeps accepting
packets without delivering a picture or sound block. Each track allows 64
consecutive submissions without output before switching decoders. This is
independent of `decodeQueueSize`, which can return to zero without any output.
Pausing the player does not consume that allowance.

## Drive the clock

[Playback](../../../crates/xvp-core/src/playback.rs) owns playback intent and
transitions between loading, paused, playing, buffering and ended. A file
and a broadcast use the same Rust engine. The [presentation queue](../../../crates/xvp-core/src/output.rs) holds the
pictures and audio buffers, including scheduled clips. It uses opaque
handles so it can also run against a native renderer or a test device.

1. `prepare` checks startup watermarks and allows a short final segment
   to start even if it ends before those thresholds.
2. `frame` chooses a picture. After a seek it allows one preview through
   a timestamp gap, while still discarding pictures from an old epoch.
3. `advance` checks the remaining queues and output availability. Underflow
   freezes the clock without losing the user's play request.
4. `audio_offset` limits how far ahead the host schedules audio. Positive
   offsets are seconds of waiting on the output device. Negative offsets
   tell the host how much source audio to trim at the current speed.

## Present and release

A hidden document can stop receiving animation callbacks. While the player
needs work, it requests a timer every 50 ms instead, so seeks can finish and
audio can be scheduled. The browser can still throttle or suspend timers.
Returning to the foreground cancels the timer and resumes animation callbacks.
The engine plays on while its page is hidden. Pausing is up to the interface, and
the [finished player](#the-finished-player) does it on phones.

[Picture in Picture](floating.ts) uses the system's video window. The
[standard API](presentation.ts) takes precedence. WebKit also reports changes of
presentation mode when the browser opens the window itself. A refusal by the
browser ends the request. A stream already has a video element. For a canvas,
a [second video](drawn-video.ts)
receives a copy of each picture while the window is open, with the
[subtitles painted into it](painted-captions.ts), as the window shows nothing of
the page. The page behind it is often hidden, so a [worker](ticker.ts) sets the
pace of the pictures as long as the window is open. macOS does not give the window
every new shape, and Safari then cuts the picture off. In Safari, that video keeps the
shape that it opens with, and other pictures get bars. Chromium and Firefox follow
each shape. Safari treats a captured canvas as a live broadcast. To keep the
timeline and skip buttons for a movie, the [session](session.ts) gives Safari
the file while the window is open when it can play the same tracks without
XVP's processing. Otherwise the canvas keeps the selected tracks and effects.

A video element shows its pictures by itself. While it plays, the
[session](session.ts) looks at a stream only when something is due: the next
subtitle, the end of a repeated section, a subscriber or a `timeupdate`, and
at least four times a second. A subscriber without an interval, sound that
XVP decodes and a floating window still need a look at each refresh.

[Player.tick](player.ts) samples the audio clock once per refresh. Rust
decides which pictures to discard, hold or display. Drawing twice would
overwrite the first picture before the browser paints. The
[WASM output adapter](../../../crates/xvp-web-files/src/output.rs) closes queued frames
on drop and cancels scheduled sources when their handles are released.
Late callbacks after a seek still have to close newly arriving frames before
touching the old queue, which has already been freed.

Pausing stops scheduled audio while retaining decoded buffers. A rate change
also cancels scheduled audio so it can be scheduled at the new speed. A seek
releases both queues and wakes blocked readers. When a software video pull is
outstanding, the player drains its final transferred frame through a separate
shutdown listener. The next seek starts immediately. At most one previous
reader can wait for acknowledgement per player, for up to 150 ms. Another
seek or a source close terminates it immediately. Closing the source also
frees the Rust transport.

## Follow a live broadcast

[The Rust session](../../../crates/xvp-core/src/stream.rs) handles play requests,
underflow, clean ends, connection errors and retry timers. Each transition
returns a command for [streams.ts](streams.ts) to execute. The host checks
the connection signal before forwarding an asynchronous event so a closed
connection cannot affect the next one.

For MPEG-TS the host hands playback to [Player.openBroadcast](player.ts). The worker waits
for the host to select a video decoder before reading the next packet.
Both decoder paths read both tracks from one response. Waiting for an audio queue to fill
would stall a silent broadcast, so only video controls the reader's pace.
[Recovery policy](../../../crates/xvp-core/src/recovery.rs) limits XVP to five restarts in ten minutes.
Monitoring starts when the player issues a live play command, even if the
first frame never advances. Rewinding resets the baseline. A live end, a
network failure or five seconds without progress can trigger a restart. Backoff is 1, 2, 4, 8 and 15 seconds. Ten
seconds of progress reset the delay. Pause and source changes cancel pending
restarts. The limit excludes internal HTTP retries.

Once live HLS or DASH has buffered media, a transport error or HTTP 408, 500,
502, 503 or 504 can retry the same resource after 150 ms and again after
400 ms. Both attempts share the original request deadline. A visible
`Retry-After` header skips these quick retries. Source replacement cancels
the wait. A failed transfer never appends partial bytes to the decoder.

Initial connection failures and finite files fall outside this live recovery policy.
The watchdog measures the playhead, which can advance even when video freezes.

A live TS worker decodes audio in software and sends supported video to
WebCodecs. A late video decoder failure allows one fresh software connection.
Closing playback cancels an outstanding read.

## Adaptive streams

[HLS](../../../crates/xvp-core/src/adaptive/hls.rs) and [DASH](../../../crates/xvp-core/src/adaptive/dash.rs)
turn bounded text into ordered segments with relative URLs. The [engine](../../../crates/xvp-core/src/engine/mod.rs)
decides what to load, from which server and in which quality, where each recording
lies on the timeline, and what to do when something fails. It performs no I/O.
[Its binding](../../../crates/xvp-web/src/engine.rs) turns each command into one call
on the [host](engine-host.ts), which reports back what happened. The host decides
nothing. [MediaOutput](media-source.ts) sends the requests and appends to Media
Source. Media bytes stay in browser buffers except for bounded header and index
reads, transport-stream remuxing and clear AAC decoding in the
[WebKit audio path](stream-sound.ts). [Temporary media key sessions](eme.ts)
belong to the current connection.

The engine loads up to 16 seconds ahead, twice that at 2x, and lets go of media
that the viewer has long seen. A segment can reach the decoder while it still
arrives. A seek within loaded media costs no request. Any other seek keeps what is
still useful, including a transfer that is on its way. Of a film also stays what
lies further away, up to about 32 MB, so a viewer who goes back and forth loads it
once. For live streams the replay window is the part that both sound and picture
have. Playback starts at the distance from the live edge that the service asks
for. A low-latency HLS stream starts at the last key picture before that, because
every part between the two would delay the start by a request. Two complete DASH
periods of the same length in a row can mean that whole periods are published at
once. When each lasts at most twice the suggested delay, the engine stays one
period plus one reload interval behind, so that the next batch comes in time.

Every rule has a test in a [simulated player](../../../crates/xvp-core/src/engine/tests.rs)
with a clock, a network and an output of its own. It also plays thousands of random
sessions with failing servers and restless viewers, and checks after every step that
nothing is skipped, repeated or out of sync.

HLS handles on-demand and rolling live playlists, fragmented MP4, transport
streams, byte ranges and AES-128 segments. Low-latency playback can use
published fMP4 parts, part hold-back and blocking reloads. A live switch
must match sequence, discontinuity and part. A browser without Media Source
can use native HLS where available.

Each adaptive connection can keep one worker warm between HLS transport
segments. The browser shares the compiled Rust module with a new worker,
which instantiates it with separate memory. When sharing fails, the worker
can still use FFmpeg. The [Rust converter](../../../crates/xvp-core/src/transmux/mod.rs)
accepts independent 188-byte packet streams up to 8 MiB with AVC, AAC-LC in
ADTS or both. Each PES holds one whole AVC picture, in any number of slices,
and the first one is an IDR picture.
It retains the original timestamps, moves SPS and PPS into the MP4
initialization data and carries SEI in the video samples. While FFmpeg is
off, the converter also takes what FFmpeg used to decide: gaps, pictures
at irregular times, tracks of different length, segments up to 64 MiB and
tracks that it leaves out, such as timed ID3 tags. The clock of a transport
stream starts over every 26.5 hours. The engine moves such segments on.
The [worker](codec-worker.ts) sends only a complete fragment to the host.
If the segment falls outside that subset, it gives FFmpeg the original
Blob. The next segment gets a fresh decision. Without FFmpeg the stream
skips such a segment, or ends if none before the second one fits. WebKit's separate audio
worker may still load FFmpeg to decode AAC. Each remuxed segment supplies
its own initialization data. A successful append retires any previous
initialization map on that track.

FFmpeg closes the input and output contexts, bitstream filter and custom
I/O after each successful conversion. A failed or interrupted job discards
the worker. Closing the connection or leaving the worker idle for 15 seconds
releases its WebAssembly memory.

DASH supports SegmentTemplate, SegmentTimeline and SegmentList.
If the number of supported video qualities changes across periods, Rust
retains a common set before loading indexes. It matches bitrate, label
and codec without copying segment timelines. If those sets are disjoint,
it preserves relative bitrate ranks in a common codec family. Audio selection
follows the language across reordered tracks. Static SegmentBase supports
nested sidx boxes. Rust verifies child timing and byte ranges and shares
a budget of 512 requests and 8 MiB of index data across all periods. Each
box can be at most 1 MiB and nesting stops after eight levels. The [SDK](../docs/network.md#protected-streams)
supports temporary encrypted media sessions for DASH and fMP4 HLS.
The host supplies the license exchange.

## Store a download

[Rust](../../../crates/xvp-core/src/download) knows what belongs to a film or a stream, in which
ranges and under which names. The page only shows it.

1. [downloads.ts](downloads.ts) is the side of the page. It starts
   [a worker](download-worker.ts) with the first `openDownloads()` and keeps what the worker tells.
   What the worker did before the last request of the page does not count any more.
2. The worker keeps a folder for each download in the private file system of the origin. A lock for
   each folder lets a single page load it. What the application asked for can change in every page.
   So it is only on the disk, a page reads it again before it loads, and whoever changes it tells
   the others. The module of the worker has nothing but the plan, so
   that a page that only plays loads neither.
3. [transfer.ts](transfer.ts) carries out the plan with up to four requests at a time, which
   follow the [rules](requests.ts) of the application.
4. [folder.ts](folder.ts) writes under a temporary name, and gives a file its own name when all of
   it is on the disk. A page can end at any moment, and at most the files on their way are lost.

To play one, [requests.ts](requests.ts) puts the disk in the place of every server. Streams ask it
for each file. A film becomes a single Blob out of its pieces. Nothing else in the player knows
about downloads.

The Cache API was the other choice. In Chrome both give out 256 KiB of a 16 MiB piece in half a
millisecond, but WebKit took 14 ms from the cache and 1 ms from a file.

## Format and playback limits

The core reads MP4, QuickTime, Matroska, WebM and AVI files. It takes an AVI file with
MPEG-4 Part 2, H.264, VP8 or VP9 pictures and MP3, MP2, AC-3, E-AC-3, AAC or PCM sound, if
an index says where they are. H.264 also has to say how many pictures a decoder holds back,
because AVI has no times for them. The worker reads every other AVI file, ASF/WMV, FLV,
MPEG program streams, MXF, NUT and Y4M.
Software options include MPEG-4 Part 2, MPEG-1/2, H.264, HEVC, VP8, VP9, AV1, WMV,
ProRes, DNxHR, MJPEG and FFV1, plus AAC, MP3, AC-3, E-AC-3, DTS, TrueHD,
WMA, FLAC, ALAC, Opus, Vorbis, PCM and ADPCM audio. Use the [playback lab](../../../lab/README.md) to check a particular combination.

AV1 files use WebCodecs where available and dav1d in the software worker.
The worker uses a single decoding thread and needs no shared browser memory.
The [optional SDK checks](../../../lab/README.md#optional-decoder-samples) exercise
VVC in MP4 and Monkey’s Audio in APE. Raw H.266 elementary streams lack the
finite timeline required by the file player.

Browsers mix mono, stereo, quadraphonic sound and 5.1 for the speakers of the
device. Of other layouts, such as 5.0 and 7.1, they drop the center, and the dialogue
with it. XVP turns those into 5.1 first, whichever decoder they come from.

Audio files use the same Rust clock, seek epochs and Web Audio scheduling as
video. The required queue is audio. A file with an actual video track still has
to decode a picture. The demuxer excludes attached cover art from that decision.
The player connects a spectrum analyser only for audio files.

Some QuickTime indexes mark every RPZA delta frame as a keyframe.
For a long seek the worker starts three seconds before the target.
[RPZA history](../../../crates/xvp-web/src/decode/rpza.rs) tracks each 4×4 block.
The worker releases a picture only after successful decoding has replaced
all inherited blocks. The scan stops at 256 video packets, 1,024 total
packets or 32 MiB. On incomplete coverage it discards speculative pixels
and reopens from the beginning. This fallback can still time out.
QuickTime Graphics (SMC) can reuse unchanged blocks across indexed sync
samples. The worker decodes from the start to recover the palette and those
pixels, retaining only the latest earlier picture for the seek. This makes
late seeks linear in the number of preceding frames. The usual seek timeout
still applies.

A late decoder failure can re-prime the player at the current position. Each
track goes from the browser's decoder to XVP's own and then to FFmpeg, as far as
they support it, and never back. A crashed FFmpeg worker or a pending read
that stops responding for 20 seconds gets one restart shared by both file tracks.
The restart keeps the current decoder and playhead. A worker of XVP's own
decoders gets none, for FFmpeg can go on. [The same 20 seconds](watchdog.ts) count
for it, since a module can also fail to arrive. Opening and initial seek
deadlines still apply. A paused queue with no outstanding read has no deadline.
If audio remains unavailable, XVP warns and keeps playing the picture. Stats
shows the active decoder combination: `XVP video` and `XVP audio` for XVP's own
decoders, `WASM video` and `WASM audio` for FFmpeg's, `FFmpeg · WASM` for both of
those, and `WebCodecs` for the browser's.

The player and SDK share the [caption overlay](captions.ts). It combines a
sidecar with an optional embedded track. Selecting an embedded track starts
a separate reader paced by video timestamps. Rust [parses text](../../../crates/xvp-core/src/captions.rs)
and [tracks the active intervals](../../../crates/xvp-web/src/captions.rs). The browser
[caption layout](caption-layout.ts) builds text nodes and a fixed set of formatting
elements only when visible cues change. WebVTT coordinates use a separate
picture rectangle so letterboxing and viewport resizes preserve placement.
Rust resolves a subset of [WebVTT cue and region settings](https://www.w3.org/TR/webvtt1/#webvtt-region-settings-list)
into picture coordinates and a track-local region index. The DOM groups
active cues by region and clips overflow using the current line height.
A resize observer measures the shaped text and the visible picture together.
Rust [places each group](../../../crates/xvp-core/src/captions/layout.rs)
around ordinary dialogue and earlier groups. The renderer translates them
without changing their measured sizes. Replacing the cue set disconnects
the observer. A playback tick with unchanged geometry needs no layout reads.

Software video output requires browser VideoFrame support. Planar 8-bit
4:2:0 passes through. For odd dimensions, the worker repeats the last luma
row or column to fill an even coded surface. The visible rectangle retains
the original dimensions. On the first 10-bit picture the worker tests whether
the browser accepts planar 10-bit frames. If needed, the worker rounds samples
to 8 bits as it packs the three planes. This preserves playback without providing
HDR tone mapping or certifying display color accuracy.
Packed RGB24 and BGR24 frames up to 8,388,608 pixels transfer as full-range
RGBA. This avoids an unnecessary chroma conversion but uses four bytes
per pixel. Larger frames retain the 32 MiB transfer limit. Other pixel
layouts, including ProRes 4:2:2, convert to 8-bit 4:2:0 for
display. This can discard precision, chroma detail and alpha. HLS and DASH
require browser codec support. Codec profiles, multichannel layouts, orientation
and color handling need broader device testing. The fixture tests do not certify
physical A/V sync, battery use, HDR, or sustained 4K performance.

The [archive checks](../../../lab/web/archive.test.mjs) exercise MPEG-2 in
GXF with mono PCM and WTV with AC-3. Both indexes can point inside a group
of pictures. The worker starts decoding up to five seconds early. For GXF
with missing presentation timestamps, the worker preserves field numbering
through the final delayed MPEG-2 picture. Other recording variants, longer
groups of pictures and other codecs in these containers need separate tests.

## The finished player

[ui/player.ts](ui/player.ts) defines `<xvp-player>`. It uses the engine through the
types of [sdk.ts](sdk.ts) like any other page, and [loads it](ui/engine.ts) when a title
opens. Everything visible is in a shadow root, with [styles](ui/player.css) of its own.

| Module                                                                                | Part                                                            |
| ------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| [media.ts](ui/media.ts)                                                               | Titles, sizes, failures and what the viewer asked for           |
| [sources.ts](ui/sources.ts)                                                           | The titles that the markup describes                            |
| [interface.ts](ui/interface.ts)                                                       | Shows the state of the media and connects the parts below       |
| [view.ts](ui/view.ts)                                                                 | The elements                                                    |
| [surface.ts](ui/surface.ts), [keys.ts](ui/keys.ts), [idle.ts](ui/idle.ts)             | Presses on the picture, keys, and when the controls hide        |
| [timeline.ts](ui/timeline.ts), [edge.ts](ui/edge.ts), [pictures.ts](ui/pictures.ts)   | The timeline, the edge of a live stream, and the small pictures |
| [menu.ts](ui/menu.ts), [settings.ts](ui/settings.ts), [subtitles.ts](ui/subtitles.ts) | The menu and its pages                                          |
| [fullscreen.ts](ui/fullscreen.ts)                                                     | The whole screen, or the whole page on an iPhone                |
| [words.ts](ui/words.ts)                                                               | The words in each language                                      |

A tap is the hard part. The browser sends a click after it, and by then the
controls lie under the finger, so the surface ends the touch itself. A menu
that opens takes the focus a moment later. Until then a key still goes to the
player.

## Test a change

Run `npm test` from the repository root. The finished player has
[specs of its own](../tests/element.spec.mjs). Add file and seek regressions to
[player.spec.mjs](../tests/player.spec.mjs) and remote playback cases to
[the network suite](../tests/network.spec.mjs). For codec work, add a
reproducible sample to [the fixture generator](../../../crates/xvp-lab/src/fixtures.rs) and
follow the [lab guide](../../../lab/README.md). Check moving pictures, an
audio signal where expected and playback after a seek. A successful header
probe alone cannot tell you whether the last two stages work.

## Manifest performance

Run `npm run bench:streams` to measure the release WASM path through the first
media request. The script starts a fresh instance per workload, warms it up,
then reports 30 samples and the growth of its linear memory. This measures
reserved WASM pages, excluding JS buffers, decoder allocations and GPU memory.
DASH retains integer interval runs and expands one URL per request. A live MPD
with duration-based addressing needs `availabilityStartTime`, and the right time:
from the server it names, or else from the device. Explicit finite timelines can advance by MPD updates
alone. If a pause outlasts the server window, the next available video segment
follows the locally buffered edge. Audio shifts by the same amount. Playback
keeps the paused position and skips the interval the server no longer offers.
