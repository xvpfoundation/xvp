<img alt="" src="https://raw.githubusercontent.com/xvpfoundation/xvp/main/brand/png/app.png" width="96">

# XVP for the web

**Put a finished player on your page, or bring your own controls.**

XVP plays files, playlists and live or adaptive streams in the browser. The package has its own types and two entries: `xvp-web/player` is a player with controls, and `xvp-web` is the engine alone.

## Install

```sh
npm install --save-exact xvp-web
```

Interfaces can change before 1.0, so keep the exact version. The [releases](https://github.com/xvpfoundation/xvp/releases) have the same package as `xvp-web-0.4.0.tgz`. To make it from the source, run `npm run pack:web` in the root of the repository. The file lands in `artifacts/`.

## The finished player

One element is the picture with all of its controls, for a mouse, a finger, the keyboard and a screen reader:

```html
<script type="module">
  import 'xvp-web/player'
</script>

<xvp-player src="https://media.example.org/movie.m3u8" poster="/movie.jpg"></xvp-player>
```

[Its guide](docs/xvp-player.md) covers subtitles, lists, colors, buttons, words and what a script can do with it. `document.querySelector('xvp-player').player` is the player that the rest of this page describes. [XVP with a framework](docs/frameworks.md) shows it in React, Vue, Svelte and Angular.

## The engine alone

For an interface of your own, give the engine a container with a width and a height. It draws the picture and the subtitles there and nothing else. Call Play from a user gesture.

```js
import { createPlayer } from 'xvp-web'

const player = await createPlayer(document.querySelector('#stage'))
await player.open('https://media.example.org/movie.m3u8')
document.querySelector('#play').onclick = () => player.play()
document.querySelector('#pause').onclick = () => player.pause()
```

## Open a source

`open(source, options)` takes a URL, a file, a byte buffer or a
[custom reader](docs/files.md#in-memory-media-and-custom-storage). It resolves with
the first picture on screen, and playback stays paused. Call `play()` from a
click or a key press. You need not wait for `open()`: `play()`, `pause()` and
`seek()` right after it count as soon as the source is ready, and
`playback.opening` is true until then.

```ts
const abort = new AbortController()
await player.open('https://media.example.org/movie.m3u8', {
  startTime: 90, // seconds
  signal: abort.signal,
})
```

`startTime` opens a recording in the middle without loading its beginning.
A live stream starts at its live edge instead. Aborting the signal, opening
another source or destroying the player rejects a pending `open()` with an
`AbortError`.

If your page loads the engine because of a click, ask for the start of the file
at the same time and hand over the answer. The film then starts one round trip
earlier:

```js
button.onclick = async () => {
  const response = fetch(url, { headers: { Range: 'bytes=0-8388607' } })
  const { createPlayer } = await import('xvp-web')
  const player = await createPlayer(stage)
  void player.open(url, { response })
  player.play()
}
```

XVP takes the first pictures from this answer, ends it once it brings more than
anybody needs, and requests everything else in smaller ranges. For HLS and DASH, hand
over the answer for the manifest, `fetch(url)`. If the request
fails, XVP makes one of its own. `<xvp-player>` does all of this by itself.

XVP recognizes a source by the ending of its URL path. Set `protocol` for an
address without one: `file`, `hls`, `dash`, `ts`, `ts-wasm`, `icy` or
`playlist`. Use `file` for a finite transport stream and `dash` for Smooth
Streaming, which the same engine plays. A playlist opens its first
accepted URL.

## Control playback

The player has the properties you know from a video element.

```ts
player.currentTime = 42
player.volume = 0.8
player.muted = true
player.playbackRate = 1.5
console.log(player.state, player.duration)
```

A new position keeps the player playing or paused. After the end `play()` starts
over, and a seek plays on from there, unless somebody paused since.

The duration is zero until it is known, and for a live stream. Read
`player.playback.live` to tell them apart.

The volume goes from 0 to 1 and the rate from 0.25 to 3. An invalid value
throws a `RangeError` and changes nothing.

What nearly every application uses is on the player itself. The rest is in
groups named after what they change:

| Group               | What it holds                                                              |
| ------------------- | -------------------------------------------------------------------------- |
| `player.tracks`     | Qualities, camera angles and languages                                     |
| `player.subtitles`  | Subtitle tracks, documents of your own, their delay and style              |
| `player.sound`      | Output device, delay, mix, dialogue, loudness, pitch and equalizer         |
| `player.picture`    | Fit and color, filters, shaders, second views and display rates            |
| `player.output`     | Whether XVP, the browser or a receiver such as a television plays the file |
| `player.navigation` | Markers, bookmarks and where a viewer left off                             |
| `player.queue`      | A list of titles                                                           |
| `player.sync`       | Playing together with other players                                        |

Most of what is in `sound` and `picture` needs a file that XVP plays itself, and
throws for any other source.

### Start without a click

Browsers allow sound only after the viewer has used the page. Muted
playback may start at once, for files and streams alike:

```js
player.muted = true
await player.open('https://media.example.org/trailer.mp4')
player.play()
document.querySelector('#unmute').onclick = () => (player.muted = false)
```

`play()` returns a promise, as on a video element. It resolves once the source plays, also
if it still has to open. If the browser holds the sound of an unmuted player, playback goes
back to `paused` and the promise rejects with a `NotAllowedError`:

```js
player.play().catch((error) => {
  if (error.name === 'NotAllowedError') showPlayButton()
})
```

It rejects with an `AbortError` after `pause()` or another source, and with the error of
a source that fails. You can leave the promise alone. A file that somebody drops on the page
is no gesture in Safari.

Safari lets sound start only in the few seconds after a tap. If your page loads
the SDK because of that tap, make the audio context while you handle it:

```js
button.onclick = async () => {
  const audioContext = new AudioContext()
  void audioContext.resume()
  const { createPlayer } = await import('xvp-web')
  const player = await createPlayer(stage, { audioContext })
  void player.open(url)
  player.play()
}
```

The player owns the context from then on.

## Follow playback

Listen for the events you need with `on()`. It returns a function that removes
the listener. You can also pass a `signal`, or `once` for a single event.

```ts
player.on('statechange', ({ state }) => {
  playButton.textContent = state === 'playing' ? 'Pause' : 'Play'
})
player.on('timeupdate', ({ currentTime }) => {
  seekBar.valueAsNumber = currentTime
})
player.on('ended', () => showNextEpisode(), { once: true })
```

| Event             | Carries                                                    |
| ----------------- | ---------------------------------------------------------- |
| `statechange`     | `state` and `previous`                                     |
| `timeupdate`      | `currentTime` and `duration`, up to four times a second    |
| `durationchange`  | `duration`                                                 |
| `seeking`         | `currentTime`, the place where it goes                     |
| `seeked`          | `currentTime`, once its picture is there                   |
| `trackschange`    | `tracks`, also when automatic adaptation picks another one |
| `subtitleschange` | `tracks` and `selected`                                    |
| `cuechange`       | `cues` on screen                                           |
| `volumechange`    | `volume` and `muted`                                       |
| `ratechange`      | `playbackRate`                                             |
| `ended`           | `currentTime`                                              |
| `error`           | an `XvpError`                                              |

`player.playback` is a snapshot of everything else, such as the live window,
the decoder and dropped pictures. Receive one for every displayed picture with
`player.subscribe(listener)`, or less often with an interval in milliseconds.
Changes of state always arrive at once, and so does Picture in Picture. An
interval of 250 is enough for a clock, and lets the page rest while the browser
plays a stream.

```ts
const unsubscribe = player.subscribe(({ currentTime, dropped }) => draw(currentTime, dropped), {
  interval: 100,
})
```

Use `playback.playing` for a play button. It stays true while a playing source buffers.
To tell people what they watch, show `playback.summary`, the format in one line, and
`playback.reader`, which names how a stream is read. `playback.width` and `playback.height`
give the size of the picture. `playback.managed` is false while the browser's own player
plays the source.

## Handle errors

A source that fails sends an `error` event with an `XvpError`. If it was still
opening, `open()` rejects with the same error. Its `code` is stable, so show
your own text for each code. The message is English and can change.

```ts
import { XvpError } from 'xvp-web'

try {
  await player.open(url)
} catch (error) {
  if (!(error instanceof XvpError)) throw error
  if (error.code === 'http' && error.status === 403) signInAgain()
  else showMessage(texts[error.code])
}
```

| Code          | Meaning                                                           |
| ------------- | ----------------------------------------------------------------- |
| `network`     | The source cannot be reached, or the connection was lost for good |
| `http`        | The server refused a request, see `status`                        |
| `timeout`     | The source or the decoder took too long                           |
| `unsupported` | This browser or XVP cannot play the format                        |
| `media`       | The file, stream or manifest is damaged or incomplete             |
| `drm`         | The key system or a license request failed, see `status`          |

Wrong arguments throw a `TypeError` or a `RangeError` right away.

## Release the player

Call `player.destroy()` when its place in the page goes away. In a scope of
its own, `using` does it for you, in current Chrome, Firefox and Safari
or with a build tool that translates it.

```ts
await using player = await createPlayer(stage)
```

For an orderly teardown, call `await player.shutdown()` instead. Both paths
cancel requests, detach controls and remove the player from its container
synchronously. The first call chooses the shutdown mode. Repeated calls to
`shutdown()` return the same promise.

```ts
const { acknowledgedWorkers, forcedWorkers } = await player.shutdown()
if (forcedWorkers) console.warn('Codec workers stopped without replying', forcedWorkers)
```

The report counts workers still attached to this player when teardown
begins. A worker can acknowledge that it has stopped accepting jobs. XVP
terminates it on receipt of the acknowledgment, on error or after a 1.5 s
timeout. Immediate `destroy()` terminates workers without requesting a
reply. The promise also waits for closing Web Audio, active media key
sessions and Picture in Picture. It rejects on release errors or after
three seconds. These deadlines use browser timers and can be delayed in
suspended tabs. Acknowledgment does not measure OS memory reclamation.
Application callbacks should stop work when their signal aborts.

Read `player.buffered` for a snapshot of local media ranges. Each `{ start, end }`
uses the same seconds as `player.playback.currentTime`, with an exclusive end.
Draw each range separately so gaps stay visible. A live replay window can also
include history the player still needs to download.

HLS and DASH report the media element's buffered ranges, including retained
history. If there are more than 128 ranges, XVP prioritizes the playhead and
the ranges ahead of it. Files and live MPEG-TS report decoded time still in
the playback queue. These intervals can be short even when the entire file is
local. Seeking replaces the file queue and discards its previous ranges.

## More

| Guide                                                | Covers                                                                             |
| ---------------------------------------------------- | ---------------------------------------------------------------------------------- |
| [The player element](docs/xvp-player.md)             | `<xvp-player>`: attributes, colors, words, buttons and events                      |
| [Frameworks](docs/frameworks.md)                     | React, Vue, Svelte, Angular and bundlers                                           |
| [Hosting](docs/hosting.md)                           | Put the files on your server, and see how playback goes.                           |
| [Files, tracks and subtitles](docs/files.md)         | What is in a file, what the viewer can choose from it, and the decoders behind it. |
| [Streams](docs/streams.md)                           | Radio, live shows, ad breaks, backups and receivers.                               |
| [Network, downloads and protection](docs/network.md) | Requests of your own, playback without a network, and streams that need a license. |
| [Picture](docs/picture.md)                           | Color, size, filters, shaders and second displays.                                 |
| [Speed and sound](docs/sound.md)                     | Speed, pitch, separate sound files, channels and dialogue.                         |
| [Queues and controls](docs/controls.md)              | Several titles, keys, system controls, receivers, and players in step.             |

## License

XVP code is provided under the MIT License unless otherwise noted. The C wrapper for the codec worker and FFmpeg are licensed under LGPL-2.1-or-later. Keep the codec notice, license texts, source archives and relinking materials together when deploying the SDK. See `codec-notice.html` in the archive for details. A site that [plays without FFmpeg](docs/files.md#play-without-ffmpeg) can leave out the LGPL modules, and these materials with them.
