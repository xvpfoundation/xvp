# The player element

`<xvp-player>` is a complete player for a page: the engine, the picture and the controls for a mouse, a finger, the keyboard and a screen reader. For controls of your own, use the engine alone, as the [SDK guide](../README.md) describes, or keep parts of this player, see [your own controls](#your-own-controls).

```html
<script type="module">
  import 'xvp-web/player'
</script>

<xvp-player src="/film.mp4" poster="/film.jpg" heading="A film">
  <track kind="subtitles" src="/film.en.vtt" srclang="en" label="English" />
  <track kind="subtitles" src="/film.fr.vtt" srclang="fr" label="Français" />
  <track kind="chapters" src="/film.chapters.vtt" />
  <track kind="metadata" label="thumbnails" src="/film.pictures.vtt" />
  <a href="/film.mp4">Download the film</a>
</xvp-player>
```

The import is small. The engine and the decoders load when a title opens. The element takes the width that it gets and is 16:9 until your styles say otherwise. What stands inside it, such as the link above, shows only in a browser without the player and on a page without scripts.

The player works in Chrome and Edge 114, Firefox 125, Safari 17 and later. [Hosting](hosting.md#hosting) has the content security policy that a page with one needs.

### Keep room for it

Until the script is there, the browser does not know the element and gives it no height. When the player appears, everything below it would jump. This rule keeps the room free from the start:

```css
xvp-player {
  display: block;
  aspect-ratio: 16 / 9;
}
```

Put it in the page or in a stylesheet that the page links, because styles that a script brings come too late. For a video of another shape, write its width and height, such as `9 / 16` for a tall one. If only one player differs, `style="aspect-ratio: 4 / 3"` on that element is enough beside the rule.

## What it plays

| Attribute  | Meaning                                                                                                       |
| ---------- | ------------------------------------------------------------------------------------------------------------- |
| `src`      | The address of a file, a stream or a playlist                                                                 |
| `protocol` | What the address is, if its ending does not tell. The [SDK guide](../README.md#open-a-source) lists the names |
| `start`    | Where to begin, in seconds                                                                                    |
| `heading`  | The title. Without one, files show their name and songs what their tags say                                   |
| `poster`   | A picture until the first start, or the cover of a song                                                       |
| `autoplay` | Start by itself, without sound if the browser asks for that                                                   |
| `muted`    | Start without sound                                                                                           |
| `loop`     | Play again at the end                                                                                         |
| `preload`  | `none`, `metadata` or `auto`, see below                                                                       |

Each attribute here, and `keys`, `remember` and `nocontrols` further down, is also a property with the same name, also before the player has loaded. `null` or `undefined` removes the attribute. Only `muted` differs, as on a video element: the attribute says how the player starts, and the property what it does now.

Inside it, `<source src type height>` gives several places or sizes, and `<track>` the files beside the title:

| `kind`                  | What it is                                                                                                                                                                       |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `subtitles`, `captions` | Subtitles in WebVTT, SRT, ASS, TTML or any [other format](files.md#external-subtitles). `default` shows them from the start                                                      |
| `chapters`              | A WebVTT file with a cue for each chapter. Without it, the chapters of the file show                                                                                             |
| `metadata`              | With `label="thumbnails"`, a WebVTT file whose cues name a picture for each part of the timeline, such as `sheet.jpg#xywh=0,0,160,90`. Without it, XVP makes the pictures itself |

Subtitles and chapters that are inside a file or a stream need no element. Of those subtitles, only the ones that everybody should read are on from the start, such as the words of an alien. The key `C` leaves them on when it turns the others off. The menu can hide them, too, until the next title.

Choose a subtitle, then **Second language** to read two at once. Pair text or image tracks, including two HLS or DASH renditions. The second language appears a little smaller above ordinary dialogue. The key `C` switches both together. When reading aloud is on, a screen reader reads only the first language.

The subtitle menu offers size, text and background colors, background strength, font, shadow and outline. **Reset** restores the original look, including any speaker colors. For an ASS or SSA track, **Look of the file** starts on. Turn it off to stop animations and use your own lettering while keeping signs in place. The player does not load fonts attached to the video.

### When it loads

With `preload="metadata"`, the default, the title opens as soon as the player comes near the window. Then it has a first picture and a duration. If there is a `poster`, or if the visitor saves data, it waits for the first press, and only the engine loads as soon as someone reaches for the player. `auto` opens the title in every case, and `none` in no case before the first press.

The file or the manifest of a single title loads beside the engine, if its ending or `protocol` says what it is. Lists, [downloads](network.md#watch-without-a-network) and titles with `requests`, `alternateURLs` or `analytics` in their options wait for the engine.

On a page that nobody has used yet, browsers let a video start only without sound. Safari even wants a press each time, and a file that somebody drops is none. With `autoplay`, and with `play()` from a script, the player then starts without sound and shows a button that turns it on. A song waits for a press.

### Several sizes

A `<source>` with a `height` is one size of the same title. The player opens the smallest one that fills it, and less on a slow connection. The settings list all of them, and the picture stays while another size opens. A player that becomes at least twice as large, such as in fullscreen, takes a larger size by itself.

```html
<xvp-player poster="/film.jpg">
  <source src="/film-1080.mp4" height="1080" />
  <source src="/film-720.mp4" height="720" />
  <source src="/film-360.mp4" height="360" />
</xvp-player>
```

Without heights, the sources are alternatives: if one does not play, the next one does. An HLS or DASH stream brings its own sizes and needs only a `src`.

## What viewers can do

A mouse plays and pauses with a click on the picture, and a double click fills the screen. A tap shows or hides the controls. Two taps at a side skip ten seconds, and every further tap ten more. Holding the picture plays at twice the speed. On the whole screen, a pinch fills it with the picture and a swipe down leaves it.

Someone who turns a phone sideways while a video plays gets the whole screen. An iPhone has no fullscreen for pages, so the player fills the window there.

A button of the page can fill the screen too, with the method that every element has. The button of the player, Escape and `F` leave it again. `requestFullscreen()` does not exist on an iPhone, so hide your button there:

```js
const player = document.querySelector('xvp-player')
button.hidden = !player.requestFullscreen
button.onclick = () => player.requestFullscreen()
```

| Key      | Does                         | Key | Does                 |
| -------- | ---------------------------- | --- | -------------------- |
| Space, K | Play or pause                | M   | Mute                 |
| ← →      | Skip five seconds            | ↑ ↓ | Volume               |
| J L      | Skip ten seconds             | C   | Subtitles on or off  |
| 0 to 9   | Jump to a tenth of the video | F   | Fullscreen           |
| , .      | Previous or next picture     | I   | Picture in Picture   |
| < >      | Slower or faster             | P N | Previous, next title |
| ?        | List all keys                |     |                      |

The keys work while the focus is inside the player. With `keys="page"` they work everywhere on the page, except in fields and in elements that use the same keys. `keys="none"` turns them off.

The settings hold the quality, camera angle, speed, sound tracks, subtitles and their look, chapters, repeat, the picture and its colors, and statistics. Only what the title offers is there. With the attribute `remember`, the player keeps the volume, subtitle appearance and preferred subtitle language (or Off) in this browser for the next visit. A title without that language uses its usual defaults. Players inside frames store nothing.

**Picture in Picture** is the floating window of the system, the same as for every other video. The button is there only if the browser can open that window for this title. Firefox can since version 153, but not on Android. An older one opens it only with a button of its own, which it shows on streams.

**Live streams** show the word LIVE. If the stream keeps enough of its past, there is a timeline, and LIVE becomes a button that brings someone who is behind back to now.

If a page has several players, only one of them has sound at a time. The buttons of a keyboard, a headset or the lock screen control the one that plays.

## From a script

```js
const video = document.querySelector('xvp-player')
video.addEventListener('ended', () => showNextFilm())
document.querySelector('#trailer').onclick = () => {
  video.open('/trailer.mp4')
  video.play()
}
```

| Member                                      | Meaning                                                              |
| ------------------------------------------- | -------------------------------------------------------------------- |
| `open(source, options?)`                    | Open an address, a file, an item or a list of items. It stays paused |
| `load()`                                    | Go back to the title of the markup                                   |
| `play()`, `pause()`                         | Can follow `open()` at once. `play()` returns a promise, see below   |
| `state`, `paused`, `ended`, `duration`      | What it does now                                                     |
| `seeking`, `buffered`, `seekable`           | As on a video element, see below                                     |
| `currentTime`, `volume`, `muted`            | Read or change them, also before the title is open                   |
| `playbackRate`                              | The speed, from 0.25 to 3. The settings show it, too                 |
| `addSubtitles({ source, label, language })` | Add subtitles to the open title, and show them                       |
| `showMessage(text)`                         | Show a short message on the picture. Screen readers read it, too     |
| `focus()`                                   | Give the keys to the player                                          |
| `ready`                                     | A promise of the SDK's player. Asking for it loads the engine        |
| `player`                                    | The same player, once it is there, for everything without a control  |

`player` is the whole [SDK](../README.md). Open titles through the element, so that its controls know them.

`buffered` and `seekable` are empty until the title is open. For a file, `buffered` is only what XVP has decoded ahead, and not all that has loaded. `seekable` is also empty for a live stream that keeps little of its past.

The promise of `play()` resolves once the title plays. It rejects as on a video element: with an `AbortError` after `pause()` or another title, and with a `NotAllowedError` for a song that the browser does not let start without a press. A video starts without its sound then. A title that does not play rejects it with its error. You can leave the promise alone.

| Event                                                                              | `event.detail`                                         |
| ---------------------------------------------------------------------------------- | ------------------------------------------------------ |
| `statechange`                                                                      | `state` and `previous`                                 |
| `titlechange`                                                                      | `index`, `count`, `title`, `artist` and `album`        |
| `error`                                                                            | The error, for a title that plays in no way            |
| `retry`                                                                            | None. The viewer pressed “Try again”                   |
| `timeupdate`, `durationchange`, `cuechange`, `volumechange`, `ratechange`, `ended` | The same as [in the SDK](../README.md#follow-playback) |
| `seeking`, `seeked`, `trackschange`, `subtitleschange`                             | The same as in the SDK                                 |
| `play`, `playing`, `pause`, `waiting`, `loadedmetadata`, `progress`                | None. They come when a video element would send them   |

### Items and lists

An item says more about a title than an address does. Several of them play one after the other.

```js
video.open([
  { source: '/one.mp4', title: 'The first one', poster: '/one.jpg' },
  {
    source: '/two.mp4',
    title: 'The second one',
    subtitles: [{ source: '/two.srt', label: 'English', language: 'en' }],
    chapters: [
      { start: 0, title: 'Opening' },
      { start: 95, title: 'The sea' },
    ],
    thumbnails: '/two.pictures.vtt',
  },
])
```

The source of an item can also be a list of `{ source, height, options }`, the same as several `<source>` elements. In a list of titles, only the first of them counts. A title that does not play is left out, and the next one follows. An M3U file with several entries becomes such a list by itself.

A source can be a [download](network.md#watch-without-a-network) of the SDK too. Once it is complete, it plays without a network. The player has no button that stores a title, because only your page knows which ones it may offer:

```js
import { openDownloads } from 'xvp-web'

const downloads = await openDownloads()
video.open({ source: downloads.get('film-7'), title: 'The seventh film' })
```

### Signed addresses, keys and headers

`options` holds what `open()` of the SDK takes, for the title of the markup. `prepare` runs right before a title opens, each time, so an address can be signed at the last moment.

```js
video.options = { drm: { systems: { 'com.widevine.alpha': { license: '/widevine' } } } }
video.prepare = async (choice, signal) => {
  const answer = await fetch('/sign?file=' + encodeURIComponent(choice.source), { signal })
  return { ...choice, source: (await answer.json()).address }
}
```

A list opens without `prepare`, and takes neither protected titles nor playlists.

### Errors

The player tells viewers in plain words what went wrong, and offers to try again. The exact message goes to the console and into the `error` event, with the [`code`](../README.md#handle-errors) of the SDK. Listen to `retry` to do something else than open the title again:

```js
video.labels = { retry: 'Sign in' }
video.addEventListener('retry', (event) => {
  event.preventDefault()
  signIn()
})
```

## Its look

```css
xvp-player {
  aspect-ratio: 21 / 9;
  --xvp-accent: tomato;
  --xvp-on-accent: white;
  --xvp-font: 'Inter', sans-serif;
  --xvp-radius: 12px;
}
xvp-player::part(pip) {
  display: none;
}
```

| Variable              | What it changes                                            |
| --------------------- | ---------------------------------------------------------- |
| `--xvp-accent`        | The timeline, the large button and the choices in the menu |
| `--xvp-on-accent`     | What stands on that color                                  |
| `--xvp-font`          | The font of the controls                                   |
| `--xvp-radius`        | Rounded corners, except in fullscreen                      |
| `--xvp-caption-inset` | How far subtitles stay away from the edges                 |

Everything visible is a [part](https://developer.mozilla.org/docs/Web/CSS/::part), so your styles can reach it:

- Buttons, all of which are also a `button`: `start`, `play`, `previous`, `next`, `back-ten`, `forward-ten`, `mute`, `cc`, `settings`, `pip`, `full`
- Other controls: `controls`, `time`, `live`, `chapter`, `heading`, `skip`, `unmute`, `timeline`, `track`, `loaded`, `played`, `thumb`, `preview`
- The rest: `stage`, `screen`, `poster`, `shade`, `song`, `cover`, `notice`, `spinner`, `retry`, `bump`, `away`, `tip`, `menu`, `statistics`, `dialog`

A button that you hide also loses its key.

Your own elements can go into three slots. The controls make room for them, and hide and show them with the rest.

```html
<xvp-player src="/film.mp4">
  <img slot="poster" src="/film.avif" alt="" />
  <img slot="top" src="/logo.svg" alt="Our cinema" />
  <button slot="controls" type="button">Share</button>
</xvp-player>
```

### The settings menu

`settings` gets the rows of the menu each time before it shows, and returns the ones to show. The player's own rows have the ids `playlist`, `quality`, `speed`, `sound`, `subtitles`, `chapters` and `more`.

```js
video.settings = (rows) => [
  ...rows.filter(({ id }) => id !== 'speed'),
  { label: 'Report a problem', run: () => report(video.currentTime) },
]
```

A row can also have a `value` beside its name, further rows behind it with `items()`, a `checked` state, or `step()` for a value between two buttons.

### Words and languages

The controls speak English and Arabic. They follow the `lang` of the player or of the page around it, or else the language of the browser. `labels` replaces single words or, with a `language`, all of them. TypeScript knows their names as `PlayerLabels`.

```js
video.labels = { more: 'Even more', skipIntro: 'Skip the opening' }
```

## Your own controls

- **Hide what you do not want.** `::part(mute) { display: none }` takes a button away, and the others move together.
- **Keep the player, bring all controls.** With `nocontrols` the element shows only the picture, the subtitles, the poster and the title of a song. It has no keys, gestures or messages, so listen to `error`. Sizes, lists and loading stay the same.
- **Use the engine alone.** `createPlayer(element)` from `xvp-web` draws into any element of yours and has no interface at all. Continue with the [SDK guide](../README.md).

```html
<xvp-player id="video" src="/film.mp4" nocontrols></xvp-player>
<button id="toggle">Play</button>
<script type="module">
  import 'xvp-web/player'

  const video = document.querySelector('#video')
  const button = document.querySelector('#toggle')
  button.onclick = () => (video.paused ? video.play() : video.pause())
  video.addEventListener('statechange', () => {
    button.textContent = video.paused ? 'Play' : 'Pause'
  })
</script>
```

## On the page

- An element that moves within the page plays on. One that is removed stops and releases everything. When it comes back, it starts anew.
- On a phone, a video pauses while its page is hidden, and a song plays on. On a computer both play on. A video without sound pauses everywhere, and goes on when the page shows again.
- A server can import `xvp-web/player`. It does nothing there.
- With TypeScript, `document.querySelector('xvp-player')` has the type `XvpPlayerElement`, and its events know their details. [React and other frameworks](frameworks.md) need little more.
