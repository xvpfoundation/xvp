// The developer pages: where to start, one guide for each SDK, and the codecs
// that the web player ships with. The three guides share one order, so a reader
// who knows one finds everything in the next.
//
// Every call shown here exists. The names come from packages/xvp-web/src/sdk.ts,
// packages/xvp-apple/public-api*.txt and the api folders of the modules in
// packages/xvp-android. Check them there when a sample changes.
import { latest, releases } from '../data/releases.mjs'
import { code } from '../lib/code.mjs'
import { github } from '../lib/layout.mjs'
import { site } from '../lib/site.mjs'
import { versions } from '../lib/reference.mjs'
import { asMarkdown, link, more } from '../lib/ui.mjs'

const sdkNames = { web: 'Web', apple: 'Apple', android: 'Android' }
const readme = (id) => `${github}/blob/main/packages/xvp-${id}/README.md`

/** A sample whose place says what it is. The label is for screen readers. */
const sample = (language) => (about, source) =>
  code(language, source)
    .replace('class="code"', 'class="code bare"')
    .replace(/aria-label="[^"]*"/, `aria-label="${about} in ${language}"`)
const ts = sample('TypeScript')
const swift = sample('Swift')
const kotlin = sample('Kotlin')

const shell = (label, source) => code(label, source, 'shellscript')

const facts = (rows, className = 'facts') =>
  `<dl class="${className}">${rows
    .map(
      ([name, value, id]) =>
        `<div${id ? ` id="${id}"` : ''}><dt>${name}</dt><dd>${value}</dd></div>`,
    )
    .join('')}</dl>`
const answers = (rows) =>
  `<div class="answers">${rows.map(([name, text]) => more(name, `<p>${text}</p>`)).join('')}</div>`

// The order of every guide. The last name is the short one, for the contents.
const chapters = [
  [
    'Start',
    [
      ['install', 'Install'],
      ['embed', 'Play your first video', 'First video'],
      ['controls', 'Use your own controls', 'Your own controls'],
    ],
  ],
  [
    'Tasks',
    [
      ['play', 'Play and pause'],
      ['position', 'Position'],
      ['seek', 'Seek'],
      ['live', 'Live edge'],
      ['tracks', 'Tracks'],
      ['subtitles', 'Subtitles'],
      ['errors', 'Errors'],
      ['offline', 'Watch without a network', 'Offline'],
      ['close', 'Closing'],
    ],
  ],
  [
    'More',
    [
      ['ship', 'Before you ship'],
      ['troubleshooting', 'Troubleshooting'],
      ['build', 'Build from source'],
    ],
  ],
]

/** A guide can have one chapter of its own. It stands before the last one. */
const chaptersOf = ({ own }) => (own ? [...chapters.slice(0, -1), own, chapters.at(-1)] : chapters)

const reconnects =
  'If the connection drops, XVP opens it again by itself, up to five times in ten minutes. A live stream comes back at its edge, a video where it stopped.'
const source = `You only need this to change XVP itself. Clone <a href="${github}">the repository</a> and run these commands from its root.`

const web = {
  title: 'Web SDK',
  description:
    'Add xvp-web to your page and play a file or a live stream in the browser. Short, exact TypeScript examples for every common task.',
  intro:
    'One package with a finished player for your page. Its engine also runs alone, below controls of your own.',
  own: [
    'The player element',
    [
      ['script', 'Work with it from a script', 'From a script'],
      ['design', 'Colors, buttons and words'],
      ['settings', 'Add to the settings menu', 'Settings menu'],
      ['several', 'Several sizes, several videos', 'Several videos'],
    ],
  ],
  sections: {
    install: {
      say: `<p>Add the package from npm. It has its types with it. The <a href="${releases}">releases on GitHub</a> have it too, as <code>${latest.sdks.web.file}</code>. Vite finds the workers and the WebAssembly files by itself.</p>`,
      show:
        code(latest.sdks.web.shell, latest.sdks.web.install) +
        `<div id="requirements">${facts([
          ['Browser', 'With WebAssembly, WebCodecs and module workers'],
          ['Page', 'On HTTPS or localhost'],
        ])}</div>`,
    },
    embed: {
      say: `<p>One element is the whole player. Its controls suit a mouse, a finger and the keyboard, and a screen reader names each of them.</p>
        <p>It is 16:9 until your CSS gives it another shape. Add <code>xvp-player { display: block; aspect-ratio: 16 / 9 }</code> to your CSS, so that nothing below it jumps when it appears. With a <code>poster</code>, the engine loads only when someone reaches for the player.</p>
        <p>The same element works in <a href="${github}/blob/main/packages/xvp-web/docs/frameworks.md">React, Vue, Svelte and Angular</a>.</p>`,
      show: code(
        'HTML',
        `<script type="module">
  import 'xvp-web/player'
</script>

<xvp-player src="/video.mp4" poster="/video.jpg">
  <track kind="subtitles" src="/video.en.vtt"
    srclang="en" label="English">
</xvp-player>`,
      ),
    },
    controls: {
      say: `<p>The engine alone draws the picture and the subtitles into any element with a size. Your buttons and your slider do the rest.</p>
        <p><code>open()</code> returns once the first picture is on screen, and waits there. Call <code>play()</code> from a click, because browsers allow sound only after one.</p>
        <p><code>on()</code> says when something changes. It returns a function that removes the listener.</p>`,
      show:
        code(
          'index.html',
          `<div id="stage" style="aspect-ratio: 16 / 9"></div>
<button id="play">Play</button>
<script type="module" src="/main.js"></script>`,
        ) +
        code(
          'main.js',
          `import { createPlayer } from 'xvp-web'

const stage = document.querySelector('#stage')
const button = document.querySelector('#play')
const player = await createPlayer(stage)

player.on('statechange', () => {
  button.textContent = player.playback.playing ? 'Pause' : 'Play'
})
button.onclick = () =>
  player.playback.playing ? player.pause() : player.play()

await player.open('/video.mp4')`,
        ),
    },
    play: {
      say: `<p>Speed goes from 0.25 to 3, volume from 0 to 1. To start without a click, set <code>muted</code> first.</p>`,
      show: ts(
        'Play and pause',
        `player.play()
player.pause()

player.playbackRate = 1.5
player.volume = 0.8
player.muted = true`,
      ),
    },
    position: {
      say: `<p>Times are in seconds. The duration is 0 while it is unknown, and for a live stream.</p>
        <p><code>timeupdate</code> comes up to four times a second.</p>`,
      show: ts(
        'Position',
        `player.currentTime // 12.4
player.duration // 125

player.on('timeupdate', ({ currentTime, duration }) => {
  slider.max = String(duration)
  slider.valueAsNumber = currentTime
})`,
      ),
    },
    seek: {
      say: `<p>Go to a time or move from here. If it was playing, it keeps playing. A step to the next picture pauses first.</p>`,
      show: ts(
        'Seek',
        `player.seek(60) // to one minute
player.skip(-10) // back ten seconds
player.stepFrame(1) // one picture on`,
      ),
    },
    live: {
      say: `<p>Return to the live edge, or stay a few seconds behind it. <code>goLive()</code> returns <code>false</code> when the stream keeps nothing to go back to.</p>
        <p>${reconnects}</p>`,
      show: ts(
        'Live edge',
        `if (player.playback.live) {
  player.goLive()
  player.goLive(5) // five seconds behind
}

player.playback.liveOffset // seconds behind the edge`,
      ),
    },
    tracks: {
      say: `<p>Languages, qualities and camera angles are in one list. Select by index, or pass <code>null</code> to let the player choose again.</p>
        <p>The language is what the source calls it. Streams tend to say <code>es</code>, files <code>spa</code>.</p>`,
      show: ts(
        'Tracks',
        `const spanish = player.tracks.list.find(
  ({ kind, language }) => kind === 'audio' && language === 'es',
)
if (spanish) await player.tracks.select('audio', spanish.index)

await player.tracks.select('video', null) // automatic quality`,
      ),
    },
    subtitles: {
      say: `<p>Show a track from the video or load a subtitle file such as SRT, WebVTT, ASS or TTML. For Blu-ray subtitles (<code>.sup</code>), pass the bytes to <code>load()</code> with <code>await file.arrayBuffer()</code>.</p>`,
      show: ts(
        'Subtitles',
        `const english = player.subtitles.list.find(
  ({ language }) => language === 'en',
)
if (english) player.subtitles.select(english.index)
player.subtitles.select(null) // off

const file = await fetch('/video.srt')
player.subtitles.load(await file.text())`,
      ),
    },
    errors: {
      say: `<p>When a source fails to open, <code>open()</code> throws an <code>XvpError</code>. When it fails later, an <code>error</code> event brings the same thing.</p>
        <p>The code is one of <code>network</code>, <code>http</code>, <code>timeout</code>, <code>unsupported</code>, <code>media</code>, <code>drm</code>, <code>live</code> or <code>space</code>. It does not change between versions, so write your own message for each.</p>`,
      show: ts(
        'Errors',
        `import { XvpError } from 'xvp-web'

try {
  await player.open(url)
} catch (error) {
  if (!(error instanceof XvpError)) throw error
  if (error.status === 403) signInAgain()
  else show(messages[error.code])
}

player.on('error', ({ code }) => show(messages[code]))`,
      ),
    },
    offline: {
      say: `<p>Store a file or a stream on demand, and open it like any other source. It takes HLS and DASH, clear or with keys of AES-128, but no live stream and nothing with a license.</p>
        <p>Of a stream, it keeps one quality and the languages that you ask for. A download stops with its page, and the next <code>openDownloads()</code> goes on with it.</p>`,
      show: ts(
        'Store and play',
        `import { openDownloads } from 'xvp-web'

const downloads = await openDownloads()
const film = downloads.add('https://example.com/video.m3u8', {
  maxHeight: 720,
  audioLanguages: ['en', 'fr'],
})
await film.finished()

const video = document.querySelector('xvp-player')
const player = await video.ready
await player.open(film)`,
      ),
    },
    close: {
      say: `<p>Destroy the player when its place on the page goes away. It stops its requests and workers and leaves the element empty.</p>
        <p><code>shutdown()</code> does the same and lets you wait until everything is released.</p>`,
      show:
        ts('Closing', `player.destroy()`) + ts('Closing and waiting', `await player.shutdown()`),
    },
    ship: {
      say: `<p>Four things to know before your page goes live.</p>`,
      show: facts([
        [
          'Server',
          'Send <code>.wasm</code> files as <code>application/wasm</code> and <code>.mjs</code> files as JavaScript.',
        ],
        [
          'Media elsewhere',
          'A media server on another domain must allow yours, for playlists, keys and segments too.',
        ],
        [
          'Licenses',
          'XVP is under the MIT license, its codec files under the LGPL. Keep <code>codec-notice.html</code>, <code>RUST-NOTICES.txt</code> and the <code>codecs</code> folder with them. See <a href="/docs/web/codecs/">Media codecs</a>.',
        ],
        [
          'A smaller site',
          'You can leave FFmpeg out and save about 10 MB, compressed. <a href="/docs/web/codecs/#without">See what still plays.</a>',
        ],
      ]),
    },
    troubleshooting: {
      say: `<p>What people run into first.</p>`,
      show: answers([
        [
          'The player stays blank',
          'Its element probably has no height. If it has one, look in the network panel: the workers and the <code>.wasm</code> files must load.',
        ],
        [
          'A file plays, a stream does not',
          'The stream is probably on another domain that does not allow yours. The browser’s console names the request it blocked.',
        ],
        [
          'There is no sound',
          'Browsers hold the sound until someone clicks. Call <code>play()</code> from a click, or start with <code>player.muted = true</code>. If a file’s sound cannot play at all, <code>player.playback.message</code> says why.',
        ],
      ]),
    },
    script: {
      say: `<p>The element has the basics of a <code>&lt;video&gt;</code>. Everything else in this guide is on its <code>player</code>, which is there once the engine has loaded.</p>`,
      show: ts(
        'The element in a script',
        `const video = document.querySelector('xvp-player')

video.currentTime = 90
video.play()

video.addEventListener('ended', showNextEpisode)
video.addEventListener('error', ({ detail }) => report(detail))

const player = await video.ready // loads the engine
player.playbackRate = 1.5`,
      ),
    },
    design: {
      say: `<p>Three variables set the accent, the font and the corners. Every part of the player has a name for <code>::part()</code>, such as <code>pip</code>, <code>settings</code> or <code>timeline</code>.</p>
        <p>The words follow the language of the page: English and Arabic. <code>labels</code> replaces the ones you choose.</p>`,
      show:
        sample('CSS')(
          'Colors and parts',
          `xvp-player {
  --xvp-accent: #ff8a5c;
  --xvp-font: 'Inter', sans-serif;
  --xvp-radius: 12px;
}
xvp-player::part(pip) {
  display: none;
}`,
        ) +
        sample('HTML')(
          'A button of your own',
          `<xvp-player src="/video.mp4">
  <button slot="controls">Share</button>
</xvp-player>`,
        ),
    },
    settings: {
      say: `<p>The player asks <code>settings</code> for the rows of its menu each time it opens. Add some, change them or leave some out.</p>`,
      show: ts(
        'Rows of the settings menu',
        `video.settings = (rows) => [
  ...rows.filter(({ id }) => id !== 'more'),
  { label: 'Report a problem', run: openReport },
]`,
      ),
    },
    several: {
      say: `<p>Give each size its height. The player picks the one that fits its place on the page, and viewers can choose another.</p>
        <p><code>open()</code> also takes a list. Its videos play one after the other, with a playlist in the menu.</p>`,
      show:
        sample('HTML')(
          'Several sizes',
          `<xvp-player poster="/video.jpg">
  <source src="/video-1080.mp4" height="1080">
  <source src="/video-720.mp4" height="720">
  <source src="/video-360.mp4" height="360">
</xvp-player>`,
        ) +
        ts(
          'Several videos',
          `video.open([
  { source: '/one.mp4', title: 'Part one' },
  { source: '/two.mp4', title: 'Part two' },
])
video.play()`,
        ),
    },
    build: {
      say: `<p>${source}</p>
        <p>You need Node.js 24 or 26, Rust with rustup, Python 3, a C compiler, Make, Meson, Ninja and pkg-config. The first build compiles the codecs and takes several GB of disk space.</p>`,
      show:
        shell(
          'Run the web player',
          `cargo install wasm-bindgen-cli --locked \\
  --version 0.2.130 --bin wasm-bindgen
npm ci
npm run dev`,
        ) +
        shell('Build the package', `npm run pack:web`) +
        `<p>The package lands in <code>artifacts</code>. <a href="${github}/blob/main/docs/development.md">Read the development guide</a></p>`,
    },
  },
}

const apple = {
  title: 'Apple SDK',
  description:
    'Add XVP as a Swift package and play a file or a live stream on iPhone, iPad, Mac and Apple TV. Short, exact Swift examples for every common task.',
  intro:
    'One Swift package for iPhone, iPad, Mac and Apple TV. A SwiftUI view with controls, and a player you can observe.',
  own: [
    'Apple platforms',
    [
      ['sources', 'Sources and options'],
      ['queue', 'Several in a row'],
      ['system', 'Lock screen and small window', 'Lock screen'],
      ['routes', 'Routes'],
      ['inspect', 'Snapshots and statistics'],
    ],
  ],
  sections: {
    install: {
      say: `<p>In Xcode, choose <b>File</b>, then <b>Add Package Dependencies</b>, and enter <code>${github}</code>. In a package of your own, add the address to the dependencies, and the product to your target.</p>
        <p>To keep a copy in your project, take <code>${latest.sdks.apple.file}</code> from the <a href="${releases}">releases</a>, unpack it and choose <b>Add Local</b>.</p>
        <p>The one package serves Mac, iPhone, iPad and Apple TV. An app gets only the part for its device.</p>`,
      show:
        code(latest.sdks.apple.shell, latest.sdks.apple.install) +
        code('Package.swift, in your target', `.product(name: "XVP", package: "xvp")`) +
        `<div id="requirements">${facts([
          ['Mac', 'macOS 15 or later, Apple silicon', 'macos'],
          ['iPhone and iPad', 'iOS 18 or later', 'ios'],
          ['Apple TV', 'tvOS 18 or later', 'tvos'],
          ['Xcode', 'With Swift 6.2 or later'],
        ])}</div>`,
    },
    embed: {
      say: `<p>Keep the player in the state of the view that owns it, and give it to <code>PlayerView</code>. The controls fit the device: touch, a mouse and keys, or the remote of an Apple TV.</p>
        <p><code>open()</code> returns when the video can start. It waits there unless you pass <code>autoplay: true</code>.</p>`,
      show: code(
        'MovieView.swift',
        `import SwiftUI
import XVP

struct MovieView: View {
    let url: URL
    @State private var player = Player()

    var body: some View {
        PlayerView(player)
            .task(id: url) {
                try? await player.open(url, autoplay: true)
            }
    }
}`,
      ),
    },
    controls: {
      say: `<p><code>PlayerView</code> takes any view as its controls, and hides them while the video plays. The player is observable, so SwiftUI updates your view when something changes.</p>
        <p><code>PlayerView(player) {}</code> shows no controls at all.</p>`,
      show:
        swift(
          'Your own controls',
          `PlayerView(player) {
    VStack {
        Spacer()
        Button(player.isPlaying ? "Pause" : "Play") {
            player.togglePlayback()
        }
        PlayerTimeline(player)
    }
}
.videoScaling(.fill) // no bars`,
        ) +
        more(
          'A timeline of your own',
          `<p><code>PlayerTimeline</code> works on every Apple platform and shows small pictures. On Apple TV they come while the player is paused: left, right or a swipe look for a place, Select plays from there, and Back goes back. To draw one yourself, set <code>previewTime</code> while a finger is on it, and <code>previewImage</code> follows. SwiftUI has no <code>Slider</code> on Apple TV.</p>
          ${code(
            'Timeline.swift',
            `struct Timeline: View {
    let player: Player
    @State private var target: Double?

    var body: some View {
        if let range = player.timeline?.seekableRange {
            Slider(value: position, in: range) { isDragging in
                guard !isDragging, let target else { return }
                player.seek(to: target)
                player.previewTime = nil
                self.target = nil
            }
            .overlay(alignment: .top) {
                if let image = player.previewImage {
                    Image(decorative: image, scale: 2)
                        .alignmentGuide(.top) { $0[.bottom] }
                }
            }
        }
    }

    private var position: Binding<Double> {
        Binding {
            target ?? player.clock.time
        } set: { time in
            target = time
            player.previewTime = time
        }
    }
}`,
          )}`,
          { wide: true },
        ) +
        more(
          'Turn, crop and color the picture',
          `<p>These change what the view shows. The subtitles stay as they are, and <code>snapshot()</code> and Picture in Picture keep the colors of the source.</p>
          ${code(
            'Look.swift',
            `PlayerView(player)
    .videoTransform(XVPVideoTransform(clockwiseQuarterTurns: 1))
    .videoAspectRatio(16 / 9)
    .videoColors(VideoColors(brightness: 0.1, saturation: 1.2))`,
          )}`,
        ),
    },
    play: {
      say: `<p>Speed goes from 0.25 to 4, volume from 0 to 1. A repeated section plays again and again until you set it to <code>nil</code>. Use the player on the main actor.</p>
        <p><code>player.status</code> says what it is doing: loading, playing, paused, buffering, reconnecting, ended or failed.</p>`,
      show:
        swift(
          'Play and pause',
          `player.play()
player.pause()

player.rate = 1.5
player.volume = 0.8
player.isMuted = true
player.repeatedSection = 60...75 // in seconds`,
        ) +
        more(
          'Change the sound',
          `<p>The engine can equalize mono or stereo AAC-LC in MP4 and HLS. For other files, the <a href="#routes">reader</a> can take over at the same position. Check <code>canChangeSound</code> for the equalizer and <code>canDelayAudio</code> for the delay.</p>
          <p>Shift audio by up to 200 ms either way. For up to 5 seconds on a local file, set <code>options.processing.allowsExtendedAudioDelay</code> before opening it.</p>
          ${code(
            'Sound.swift',
            `player.equalizer = .dialogue
player.audioDelay = -0.15 // earlier, for slow headphones

// On a Mac, play on another device than the system does
let outputs = try await XVPMacAudioOutput.choices()
try await player.selectAudioOutput(outputs.last)`,
          )}`,
        ),
    },
    position: {
      say: `<p>Times are in seconds. The duration is <code>nil</code> while it is unknown, and for a live stream.</p>
        <p><code>clock.time</code> changes several times a second. Read it in a small view of its own, and SwiftUI draws only that one again. <code>player.currentTime</code> is the exact position at the moment you ask.</p>`,
      show: swift(
        'Position',
        `struct ProgressBar: View {
    let player: Player

    var body: some View {
        if let duration = player.duration {
            ProgressView(
                value: min(player.clock.time, duration),
                total: duration)
        }
    }
}`,
      ),
    },
    seek: {
      say: `<p>With <code>try await</code>, a seek returns when the picture of that time is there. A button does not have to wait. If the video was playing, it keeps playing.</p>
        <p>A step pauses and shows the next picture or the one before, at any frame rate.</p>`,
      show:
        swift(
          'Seek and wait',
          `try await player.seek(to: 60) // to one minute

// The time of the next picture, or nil after the last one
let time = try await player.step(.forward)`,
        ) +
        swift(
          'Seek from a button',
          `Button("Back 10 seconds") { player.skip(by: -10) }
Button("Next picture") { player.step(.forward) }`,
        ),
    },
    live: {
      say: `<p>Return to the live edge. To watch closer to it or further behind, set the distance before you open the stream.</p>
        <p>${reconnects}</p>
        <p>While a radio station plays, <code>player.info.title</code> is the song and <code>player.info.tags["artist"]</code> the station, if the station sends them.</p>`,
      show: swift(
        'Live edge',
        `var options = PlaybackOptions()
options.liveDistance = 5 // seconds behind the newest media
try await player.open(url, options: options)

if player.isLive {
    player.seekToLive()
    player.seekToLive(behind: 30) // the last half minute
}`,
      ),
    },
    tracks: {
      say: `<p>The lists are there after opening. Set a track to <code>nil</code> to let the player choose: the sound follows the preferred language, and the quality follows the network and the size of the view.</p>`,
      show: swift(
        'Tracks',
        `player.selectedAudioTrack = player.audioTracks.first {
    $0.language == "es"
}

player.selectedVideoTrack = player.videoTracks.last // the best
player.selectedVideoTrack = nil // automatic quality

player.currentVideoTrack?.name // the quality that plays now`,
      ),
    },
    subtitles: {
      say: `<p>Show a track from the video or add a file such as SRT, WebVTT, ASS, TTML or Blu-ray subtitles (<code>.sup</code>). Choose a second text file with <code>secondarySubtitleTrack</code> and adjust its timing with <code>secondarySubtitleDelay</code>.</p>
        <p>The first ones follow the caption settings of the device. Some viewers always want captions, others only for a language that they do not speak. Set <code>options.subtitleLanguages</code> before opening to decide it yourself.</p>
        <p>Subtitles look the way the viewer chose in the same settings. Put <code>.subtitleStyle()</code> on the view to set the font and the colors yourself, or only <code>.subtitleSize()</code>.</p>`,
      show:
        swift(
          'Subtitles',
          `player.selectedSubtitleTrack = player.subtitleTracks.first {
    $0.language == "en"
}
player.selectedSubtitleTrack = nil // off
player.subtitleDelay = 0.5 // half a second later`,
        ) +
        swift(
          'Documents of your own',
          `var source = MediaSource(url)
source.subtitles = [
    SubtitleFile(english, language: "en"),
    SubtitleFile(arabic, language: "ar"),
]
try await player.open(source)

// Or while it plays
let track = try await player.addSubtitles(data, label: "Mine")
player.selectedSubtitleTrack = track`,
        ),
    },
    errors: {
      say: `<p>When a source fails to open, <code>open()</code> throws a <code>PlaybackError</code>. When it fails later, <code>player.status</code> holds the same thing.</p>
        <p>The reason is one of <code>invalidSource</code>, <code>network</code>, <code>refused</code>, <code>timedOut</code>, <code>missing</code>, <code>unsupported</code>, <code>damaged</code> or <code>cancelled</code>. <code>localizedDescription</code> has a sentence for the viewer in English and Arabic. <code>error.message</code> says more, in English, for your log.</p>
        <p>To try again, call <code>player.play()</code>. It opens the same source at the last position, or at the live edge. The built-in controls have a button for it.</p>`,
      show: swift(
        'Errors',
        `do {
    try await player.open(url)
} catch {
    switch error.reason {
    case .cancelled: break // another open() took over
    case .refused(status: 403): signInAgain()
    default: message = error.localizedDescription
    }
}

// Later, in your view
if case .failed(let error) = player.status {
    Text(error.localizedDescription)
}`,
      ),
    },
    offline: {
      say: `<p>Store a file or a stream on demand. It takes HLS, DASH and Smooth Streaming, clear or with keys of AES-128, but no live stream and nothing with a license.</p>
        <p>iOS goes on with it while your app is in the background. By itself it waits for a network that costs nothing. Apple TV has no downloads, because the system can delete the files of an app there at any time.</p>`,
      show:
        swift(
          'Store and play',
          `var options = Downloads.Options(maximumHeight: 1080)
options.audioLanguages = ["en", "fr"]
let film = downloads.add(
    url, title: "Launch day", options: options)

// film.state and film.progress can be observed
try await player.open(film.source)`,
        ) +
        more(
          'Let it go on in the background',
          `<p>Make one <code>Downloads</code> when the app starts, and keep it.</p>
          ${code(
            'MovieApp.swift',
            `@main struct MovieApp: App {
    @State private var downloads = Downloads()

    var body: some Scene {
        WindowGroup { Shelf(downloads: downloads) }
            .backgroundTask(
                .urlSession(downloads.sessionIdentifier)
            ) {
                await downloads.handleBackgroundEvents()
            }
    }
}`,
          )}`,
        ),
    },
    close: {
      say: `<p>The player closes by itself when nothing holds it any more, and when you open something else. Close it yourself to let go of the file and the network earlier.</p>
        <p>It can open another source later. Wait for <code>shutdown()</code> before you move the file or give back the permission to read it.</p>`,
      show: swift(
        'Closing',
        `player.close()

await player.shutdown() // nothing reads the file any more
url.stopAccessingSecurityScopedResource()`,
      ),
    },
    sources: {
      say: `<p>An address is enough for most videos. A <code>MediaSource</code> can add other servers with the same video, headers, and a function that signs each request before it is sent. Headers go only to the server of the source.</p>
        <p><code>PlaybackOptions</code> say how to play it.</p>`,
      show:
        swift(
          'A source with a token',
          `var source = MediaSource(
    url, backups: [otherURL],
    headers: ["Authorization": token])
source.prepareRequest = { request, purpose in
    var request = request
    if purpose == .media {
        request.url = try await sign(request.url)
    }
    return request
}`,
        ) +
        swift(
          'Options',
          `var options = PlaybackOptions()
options.start = 90 // seconds
options.audioLanguage = "ar"
options.maximumBitrate = 5_000_000 // bits per second

try await player.open(source, options: options)`,
        ) +
        more(
          'Play bytes from your own storage',
          `<p>Say how long the media is and hand out the parts that the player asks for. It asks on a background thread and waits for the answer.</p>
          ${swift(
            'Your own bytes',
            `let bytes = ByteSource(length: size) { offset, count in
    try storage.read(count, at: offset)
}
try await player.open(MediaSource(bytes))`,
          )}`,
        ) +
        more(
          'Show the ads of an HLS stream',
          `<p>XVP plays the breaks that a stream announces as interstitials, and goes on with the stream after them. The controls count each ad down. If you draw your own controls, <code>player.interstitial</code> says what plays now. Set <code>playsInterstitials</code> to <code>false</code> to leave the breaks out.</p>
          ${swift(
            'Your own ad bar',
            `if let ad = player.interstitial {
    Text("Ad \\(ad.index + 1) of \\(ad.count)")
    if ad.offersSkip {
        Button("Skip") { player.skipInterstitial() }
    }
}`,
          )}`,
        ) +
        more(
          'Tell your CDN how playback goes',
          `<p>Each request can carry the bitrate, how much video is ahead and whether the viewer had to wait. A network that reads this can serve the viewer first who is about to run out. The format is CMCD.</p>
          ${swift(
            'Playback data',
            `options.clientData = ClientData(
    contentID: "launch-day")`,
          )}`,
        ),
    },
    queue: {
      say: `<p>A <code>PlaybackQueue</code> goes on to the next item at the end of each, without a gap. Change <code>items</code> at any time, go back with <code>previous()</code>, or call <code>shuffle()</code>.</p>
        <p>It has a player of its own for your view.</p>`,
      show:
        swift(
          'Several in a row',
          `let queue = PlaybackQueue([
    .init(first, title: "Part one"),
    .init(second, title: "Part two"),
])
queue.repetition = .all
try await queue.next() // starts the first one

// In your view
PlayerView(queue.player)`,
        ) +
        more(
          'What belongs to a file',
          `<p><code>MediaLibrary</code> tells from the names in a folder which episode comes next and which subtitles belong to a film. It opens no files.</p>
          ${code(
            'Folder.swift',
            `let films = MediaLibrary.neighbors(of: film, in: folder)
let texts = MediaLibrary.subtitles(for: film, in: folder)`,
          )}`,
        ),
    },
    system: {
      say: `<p>Say what is playing, and it shows on the lock screen and in Control Center. Their buttons and those of headphones then control this player.</p>
        <p>Start Picture in Picture from a visible <code>PlayerView</code>. On Mac, iPhone and iPad, the engine and reader show text subtitles in the floating window. The engine also shows picture subtitles. Set <code>onReturn</code> to restore your window. On Apple TV, choose the <a href="#routes">route</a> <code>.system</code>.</p>`,
      show:
        swift(
          'What is playing',
          `player.nowPlaying = NowPlaying(
    title: "Launch day", artist: "XVP", artwork: cover)`,
        ) +
        swift(
          'Picture in Picture',
          `Button("Small window") { player.pictureInPicture.toggle() }
    .disabled(!player.pictureInPicture.isPossible)`,
        ),
    },
    routes: {
      say: `<p>The player picks one of three ways to play a source. If one cannot, the next one tries. <code>activeRoute</code> says which one plays now, and <code>routeFailure</code> why the first did not.</p>
        <p>Three things work only with <code>.system</code>: FairPlay, video over AirPlay, and Picture in Picture on Apple TV. Choose it before you open. The player then tries no other.</p>
        <p>On iPhone and iPad, <code>options.playsVideoOverAirPlay = true</code> lets AVPlayer take over only while a TV has the picture. It is off because we have not tried it with a real TV yet.</p>`,
      show:
        facts([
          [
            '<code>.engine</code>',
            'XVP’s engine with the decoders of Apple. It plays HLS, DASH, Smooth Streaming, MP4 and Matroska.',
          ],
          [
            '<code>.reader</code>',
            'XVP’s reader with decoders of its own, for rare formats and for changes to sound and picture.',
          ],
          ['<code>.system</code>', 'AVPlayer, for what only the system can do.'],
        ]) +
        swift(
          'Choose a route',
          `var options = PlaybackOptions()
options.route = .system
try await player.open(url, options: options)`,
        ) +
        more(
          'Play FairPlay media',
          `<p>Your key session gets the license from your service. Add the asset to it, then open both. An asset always plays with <code>.system</code>.</p>
          ${swift(
            'FairPlay',
            `let keys = AVContentKeySession(
    keySystem: .fairPlayStreaming)
keys.setDelegate(licenses, queue: .main)

let asset = AVURLAsset(url: url)
keys.addContentKeyRecipient(asset)
try await player.open(MediaSource(asset, keys: keys))`,
          )}`,
        ) +
        `<p><code>XVPPlayer</code>, the older player of the package, adds effects for sound and picture, reverse playback and several players in step. <a href="${github}/blob/main/packages/xvp-apple/docs/xvp-player.md">Read its guide</a></p>`,
    },
    inspect: {
      say: `<p>A snapshot is the picture on the screen in its full size, without subtitles that are text. The statistics count what was loaded, waited for and dropped.</p>
        <p><code>events</code> tell code outside of a view what happens: another status, track or item, each seek, and where ads and the date ranges of an HLS stream begin.</p>`,
      show:
        swift(
          'Snapshot and statistics',
          `let picture = await player.snapshot() // a CGImage

let statistics = await player.statistics()
statistics.stalls // how often it had to wait
statistics.stalledTime // and for how long
statistics.droppedFrames`,
        ) +
        swift(
          'Events',
          `for await event in player.events {
    switch event {
    case .statusChanged(let status): log("now \\(status)")
    case .seeked(let time): log("went to \\(time)")
    case .dateRangeStarted(let range): log(range.attributes)
    default: break // more can come
    }
}`,
        ),
    },
    ship: {
      say: `<p>Five things to know before your app goes out.</p>`,
      show: facts([
        [
          'Sound in the background',
          'Add the background mode for audio to your app, and set the category of its audio session to <code>.playback</code>.',
        ],
        [
          'Calls and headphones',
          'The player pauses for a call and when headphones are unplugged. Set <code>player.handlesInterruptions</code> to <code>false</code> to do that yourself.',
        ],
        [
          'Picked files',
          'A file from a file picker needs <code>startAccessingSecurityScopedResource()</code> for as long as it plays.',
        ],
        [
          'Addresses without HTTPS',
          'The system blocks <code>http://</code> until your <code>Info.plist</code> allows it. Name the server under <code>NSExceptionDomains</code>, or set <code>NSAllowsArbitraryLoads</code> for a player that opens any address. A server in the viewer’s own network also needs <code>NSLocalNetworkUsageDescription</code>.',
        ],
        [
          'Licenses',
          'XVP is under the MIT license. The libraries inside have their own. The package lists them in its <code>Licenses</code> folder.',
        ],
      ]),
    },
    troubleshooting: {
      say: `<p>What people run into first.</p>`,
      show: answers([
        [
          'The video does not go to the TV over AirPlay',
          'Open it with the <a href="#routes">route</a> <code>.system</code>. It has to be a video that AVPlayer can play, such as HLS or MP4. The option <code>playsVideoOverAirPlay</code> does this by itself, but is not tried with a real TV yet.',
        ],
        [
          'A seek goes nowhere',
          'The source has nothing to seek in, such as a broadcast without a replay window. Check <code>player.timeline</code> before you show one.',
        ],
        [
          'A video on Apple TV does not run smoothly',
          'Put <code>.matchesDisplayMode()</code> on the view. It asks the TV for the frame rate and the brightness range of the video, if the viewer allows that in the settings.',
        ],
        [
          'Two videos stop each other',
          'One player plays one source. Make a <code>Player</code> for each video on the screen.',
        ],
        [
          'The bundled file is missing',
          'Check that the file belongs to your app’s target, and that it is listed under Copy Bundle Resources.',
        ],
      ]),
    },
    build: {
      say: `<p>${source}</p>
        <p>You need Xcode with Swift 6.2, Rust with rustup, Meson, Ninja, pkg-config and NASM. Building for tvOS takes a Mac with Apple silicon.</p>
        <p>If Xcode cannot find <code>XVPBridge.xcframework</code>, run the command for that platform again.</p>`,
      show: `<div id="commands-macos">${shell(
        'Mac',
        './script/build_and_run.sh',
      )}</div><div id="commands-ios">${shell(
        'iPhone and iPad',
        `rustup target add aarch64-apple-ios \\
  aarch64-apple-ios-sim
cargo xtask ios
open apps/ios/XVPIOS.xcodeproj`,
      )}</div><div id="commands-tvos">${shell(
        'Apple TV',
        `rustup target add aarch64-apple-tvos \\
  aarch64-apple-tvos-sim
cargo xtask tvos
open apps/tvos/XVPTV.xcodeproj`,
      )}</div>`,
    },
  },
}

const android = {
  title: 'Android SDK',
  description:
    'Add XVP to your app and play a file or a live stream on Android 8 and later, with Compose or with views. Short, exact Kotlin examples for every common task.',
  intro:
    'A Kotlin player for phones, tablets and TVs. One composable shows it with finished controls, and there is a view for XML layouts.',
  own: [
    'Android',
    [
      ['sources', 'Addresses and servers', 'Addresses'],
      ['queue', 'Several in a row'],
      ['system', 'Small window and lock screen', 'Small window'],
      ['formats', 'Rare formats'],
      ['inspect', 'Snapshots and statistics'],
      ['tests', 'Test your app'],
      ['media3', 'Coming from ExoPlayer', 'From ExoPlayer'],
    ],
  ],
  sections: {
    install: {
      say: `<p>Add one line to the dependencies of your app module. XVP is on Maven Central, where new projects look already. The library has all that R8 needs, so there is no rule to write.</p>`,
      show:
        code(latest.sdks.android.shell, latest.sdks.android.install) +
        `<div id="requirements">${facts([
          ['Device', 'Android 8 or later, on ARM64 or x86-64'],
          [
            'Project',
            '<code>minSdk</code> 26, <code>compileSdk</code> 35, Android Gradle plugin 8.6 and Kotlin 2.2, or higher. <code class="whole">xvp-android-media3</code> takes <code>compileSdk</code> 36 and plugin 8.9.1.',
          ],
          ['Size', `${latest.sdks.android.size} for each type of processor`],
        ])}</div>` +
        more(
          'Keep the files in your project',
          `<p>Take <code>${latest.sdks.android.file}</code> from the <a href="${releases}">releases on GitHub</a>, unpack it in the folder of your project and name its repository.</p>
          ${code(
            'settings.gradle.kts',
            `dependencyResolutionManagement {
    repositories {
        maven { url = uri("XVP-Android/repo") }
    }
}`,
          )}`,
        ) +
        more(
          'Use a version catalog',
          `${code(
            'gradle/libs.versions.toml',
            `[libraries]
xvp-ui = "com.xvpfoundation.xvp:xvp-android-ui:${latest.version}"`,
          )}
          ${code(
            'app/build.gradle.kts',
            `dependencies {
    implementation(libs.xvp.ui)
}`,
          )}`,
        ) +
        more(
          'Which artifacts there are',
          `<p>All of them have the group <code>com.xvpfoundation.xvp</code> and the same version.</p>
          ${facts(latest.sdks.android.artifacts.map(([name, text]) => [`<code>${name}</code>`, text]))}`,
        ),
    },
    embed: {
      say: `<p>Two calls are a whole player, with a timeline, subtitles, languages and qualities. It answers to a finger, a keyboard and the remote of a TV.</p>
        <p><code>retainXvpPlayer</code> keeps the player when the screen turns, and closes it when this place in the composition is gone. Without <code>playing = true</code>, it waits with the first picture.</p>`,
      show:
        code(
          'MovieActivity.kt',
          `class MovieActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            val player = retainXvpPlayer(
                Media("https://example.com/video.mp4"),
                playing = true,
            )
            VideoPlayer(player, Modifier.fillMaxWidth())
        }
    }
}`,
        ) +
        more(
          'With views and a ViewModel',
          `<p><code>XvpPlayerView</code> is the same player for an XML layout. A view model that gets the player also closes it.</p>
          ${code(
            'res/layout/movie.xml',
            `<com.xvpfoundation.xvp.ui.XvpPlayerView
    xmlns:android="http://schemas.android.com/apk/res/android"
    android:id="@+id/video"
    android:layout_width="match_parent"
    android:layout_height="wrap_content" />`,
          )}
          ${code(
            'MovieActivity.kt, with views',
            `class MovieModel(val player: XvpPlayer) : ViewModel(player) {
    init {
        player.play(Media("https://example.com/video.mp4"))
    }
}

class MovieActivity : ComponentActivity(R.layout.movie) {
    private val model by viewModels<MovieModel> {
        viewModelFactory {
            initializer { MovieModel(XvpPlayer(application)) }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val video = findViewById<XvpPlayerView>(R.id.video)
        video.player = model.player
    }
}`,
          )}`,
          { wide: true },
        ),
    },
    controls: {
      say: `<p><code>VideoPlayer</code> takes any composable as its controls. <code>controls.isVisible</code> says when to show them.</p>
        <p><code>player.state</code> is a <code>StateFlow</code> with all that a screen needs: the status, the duration, the tracks, the chapters and the error, always of the same moment. To collect it as here, add <code>androidx.lifecycle:<wbr>lifecycle-runtime-compose</code>.</p>
        <p><code>controls = {}</code> shows none at all.</p>`,
      show:
        kotlin(
          'Your own controls',
          `VideoPlayer(player, Modifier.fillMaxWidth()) { controls ->
    if (controls.isVisible) {
        val state by player.state.collectAsStateWithLifecycle()

        Row(Modifier.align(Alignment.BottomCenter)) {
            Button(onClick = player::togglePlay) {
                Text(if (state.canPause) "Pause" else "Play")
            }
            PlayerTimeline(
                rememberTimelineState(player),
                Modifier.weight(1f).height(48.dp),
            )
        }
    }
}`,
        ) +
        more(
          'Change the finished ones',
          `<p><code>PlayerControls</code> has room for your colors, your buttons and your habits. The window belongs to your app, so you decide what full screen means.</p>
          ${kotlin(
            'The finished controls, changed',
            `VideoPlayer(player, Modifier.fillMaxSize()) { controls ->
    PlayerControls(
        player,
        controls,
        input = PlayerInput(seekStep = 5.seconds),
        colors = PlayerColors(accent = Color.Cyan),
        onFullscreenClick = { isFullscreen = !isFullscreen },
    )
}`,
          )}`,
        ),
    },
    play: {
      say: `<p>A command works from any thread and returns at once. If the media, the server or the device fails, the state says so. Speed goes from 0.25 to 4, and voices keep their pitch. Volume goes from 0 to 1.</p>
        <p><code>state.status</code> says what the player does: <code>Idle</code>, <code>Loading</code>, <code>Playing</code>, <code>Buffering</code>, <code>Reconnecting</code>, <code>Interrupted</code>, <code>Paused</code>, <code>Ended</code> or <code>Failed</code>. For a pause it also says why, such as headphones that were unplugged.</p>`,
      show:
        kotlin(
          'Play and pause',
          `player.play()
player.pause()

player.setSpeed(1.5f)
player.setVolume(0.8f)
player.setMuted(true)
player.setRepeatedRange(60.seconds..75.seconds)`,
        ) +
        more(
          'Pitch and equalizer',
          `<p>The pitch goes from -12 to 12 semitones, at the same speed. The equalizer has ten bands, from -12 to 12 dB each. Both stay for every item until you change them.</p>
          ${kotlin(
            'Pitch and equalizer',
            `player.updateAudioEffects { it.copy(pitch = -2f) }

// From 31 Hz to 16 kHz. AudioEffects.bands names them.
player.updateAudioEffects {
    val bands = listOf(6f, 4f, 2f, 0f, 0f, 0f, 0f, 1f, 2f, 2f)
    it.copy(equalizer = bands)
}`,
          )}`,
        ),
    },
    position: {
      say: `<p>Times are a <code>Duration</code> of Kotlin. <code>state.duration</code> is <code>null</code> while it is unknown, and for a live stream.</p>
        <p><code>position()</code> is exact at the moment you ask. For a bar, collect <code>progress()</code>. It brings the position together with the range and with what is loaded, and is silent while nothing moves.</p>`,
      show: kotlin(
        'Position',
        `player.position() // 12.4s

@Composable
fun ProgressBar(player: XvpPlayer) {
    val flow = remember(player) {
        player.progress(every = 1.seconds)
    }
    val progress by flow.collectAsStateWithLifecycle(null)

    LinearProgressIndicator({ progress?.fraction ?: 0f })
}`,
      ),
    },
    seek: {
      say: `<p>A seek lands on exactly the picture of that time. If the video was playing, it keeps playing. A new seek takes the place of one that is still on its way.</p>
        <p>A step pauses and shows the next picture or the one before, at any frame rate.</p>`,
      show:
        kotlin(
          'Seek',
          `player.seekTo(1.minutes)
player.seekBy(-10.seconds)

player.stepForward()
player.stepBack()`,
        ) +
        kotlin(
          'Seek and wait',
          `player.seekTo(chapter.start)
player.awaitReady() // the picture is on the screen`,
        ),
    },
    live: {
      say: `<p>Return to the live edge. To watch closer to it or further behind, set the distance in the preferences of the player.</p>
        <p>If the connection drops, XVP opens it again by itself. While the device has no network at all, it waits for one, however long that takes. A live stream comes back at its edge, a video where it stopped.</p>`,
      show: kotlin(
        'Live edge',
        `val player = XvpPlayer(
    context,
    PlaybackPreferences(liveDistance = 5.seconds),
)

if (player.state.value.isLive) {
    player.progress().behindLive // 12s
    player.seekToLive()
}`,
      ),
    },
    tracks: {
      say: `<p>The lists are in the state once a video is open. A sound track that you choose also counts for the next videos, by its language.</p>
        <p>Without a choice, the sound follows the languages of the device, and the quality follows the network and the size of the view.</p>`,
      show: kotlin(
        'Tracks',
        `val tracks = player.state.value.tracks

val spanish = tracks.audio.firstOrNull { it.language == "es" }
if (spanish != null) player.selectAudio(spanish)

player.selectVideo(tracks.video.firstOrNull()) // the best
player.selectVideo(null) // automatic quality

// The quality that plays now, such as "1080p HDR"
tracks.currentVideo?.displayName(context)`,
      ),
    },
    subtitles: {
      say: `<p>Show a track from the video or add a file such as SRT, WebVTT, ASS, TTML or Blu-ray subtitles (<code>.sup</code>). You can use a URI from the file picker.</p>
        <p>At first, the caption settings of the device decide what shows, and in which size and colors. Set <code>PlaybackPreferences.subtitles</code> to decide the language yourself, and give <code>VideoSubtitles</code> a <code>SubtitleStyle</code> for a look of your own.</p>`,
      show: kotlin(
        'Subtitles',
        `val english = SubtitleFile(
    "https://example.com/video.en.srt",
    language = "en",
)
player.play(Media(address, subtitles = listOf(english)))
player.awaitReady() // now the tracks are known

val tracks = player.state.value.tracks.subtitles
player.selectSubtitles(tracks.find { it.language == "en" })
player.selectSubtitles(null) // off

player.setSubtitleDelay(500.milliseconds) // later`,
      ),
    },
    errors: {
      say: `<p>What the player cannot solve by itself is in <code>state.error</code>, until <code>play()</code> tries again or something else opens.</p>
        <p>An <code>XvpException</code> is one of <code>Network</code>, <code>Http</code>, <code>Blocked</code>, <code>Unsupported</code>, <code>Damaged</code>, <code>Output</code>, <code>Storage</code>, <code>NativeLibrary</code> or <code>Internal</code>. New ones can come, so a <code>when</code> needs an <code>else</code>.</p>
        <p><code>userMessage()</code> has a sentence for the viewer in English and Arabic. <code>code</code> and <code>attributes</code> are for your log and never name an address.</p>`,
      show: kotlin(
        'Errors',
        `val state by player.state.collectAsStateWithLifecycle()

when (val error = state.error) {
    null -> {}
    is XvpException.Http if error.status == 403 -> SignIn()
    else -> Text(error.userMessage(context))
}`,
      ),
    },
    offline: {
      say: `<p>With <code class="whole">xvp-android-downloads</code>, people take a film along: a file, or a stream on demand with HLS or DASH, clear or with keys of AES-128. A live stream and protected media cannot be stored.</p>
        <p>It goes on when the app is closed. By itself it waits for a network that costs nothing.</p>`,
      show:
        kotlin(
          'Store and play',
          `class FilmApp : Application(), DownloadsHost {
    override val downloads by lazy { Downloads(this) }

    fun newPlayer() = XvpPlayer(this, loader = downloads.loader)
}

// For a button. Later the same media plays from the disk.
downloads.add(media, DownloadOptions(maxHeight = 1080))`,
        ) +
        more(
          'What else it needs',
          `<p>Name the <code>Application</code> in your manifest. The library brings the job, the service and their permissions. From Android 13 on, ask for <code>POST_NOTIFICATIONS</code> when somebody downloads something. Without it, the download goes on unseen.</p>`,
        ),
    },
    close: {
      say: `<p><code>retainXvpPlayer</code> and a view model close their player by themselves. If you keep one elsewhere, close it there.</p>
        <p>A closed player does not open again. Wait for <code>awaitClosed()</code> before you delete a file that it was playing.</p>`,
      show: kotlin(
        'Closing',
        `player.close()

player.awaitClosed() // nothing reads the file any more
file.delete()`,
      ),
    },
    sources: {
      say: `<p>An address can be <code>https</code>, <code>content</code> or <code>file</code>, a resource of your app, or a path. From a file picker, pass <code>uri.toString()</code>.</p>
        <p>A <code>Media</code> can carry a title, headers, and up to two other servers with the same video. The headers go only to the server of its own address. With the same <code>id</code> it is the same video, also at a new address.</p>`,
      show:
        kotlin(
          'A video with a token',
          `val media = Media(
    "https://example.com/video.m3u8",
    id = "launch-day",
    title = "Launch day",
    headers = mapOf("Authorization" to token),
    backups = listOf("https://other.example.com/video.m3u8"),
    start = 90.seconds,
)`,
        ) +
        kotlin(
          'Go on where the viewer stopped',
          `val player = XvpPlayer(
    context,
    resumeStore = ResumeStore.onDisk(context),
)`,
        ) +
        more(
          'Sign each request',
          `<p>A <code>MediaLoader</code> gets every byte that comes from a server. This one adds a token, and gets a new one when the server has refused the last. A playlist can name other servers too, so it looks at the address first.</p>
          ${kotlin(
            'A loader with a token',
            `val home = "https://video.example.com/"

val loader = MediaLoader.System.preparing { request ->
    if (!request.uri.startsWith(home)) return@preparing request
    if (request.wasRefused) tokens.refresh()
    val token = "Authorization" to tokens.current()
    request.copy(headers = request.headers + token)
}
val player = XvpPlayer(context, loader = loader)`,
          )}`,
        ) +
        more(
          'Play bytes from your own storage',
          `<p>Choose a word for the start of the address, and hand out the bytes behind it. For more than fits into memory, write a <code>ByteSource</code> that reads the parts that the player asks for.</p>
          ${kotlin(
            'Your own bytes',
            `val loader = MediaLoader.System.withBytes("vault") { uri ->
    ByteSource(vault.decrypt(uri))
}
val player = XvpPlayer(context, loader = loader)
player.play(Media("vault:launch-day.mp4"))`,
          )}`,
        ) +
        more(
          'Show the ads of an HLS stream',
          `<p>XVP plays the breaks that a stream announces as interstitials, and goes on with the stream after them. The controls count each ad down. If you draw your own controls, <code>state.ad</code> says what plays now. Set <code>playsAds</code> of the <code>Media</code> to <code>false</code> to leave the breaks out.</p>
          ${kotlin(
            'Your own ad bar',
            `state.ad?.let { ad ->
    Text("Ad \${ad.index + 1} of \${ad.count}")
    if (ad.canSkip) {
        Button(onClick = player::skipAd) { Text("Skip") }
    }
}`,
          )}`,
        ) +
        more(
          'Tell your CDN how playback goes',
          `<p>Each request can carry the bitrate, how much video is ahead and whether the viewer had to wait. A network that reads this can serve the viewer first who is about to run out. The format is CMCD.</p>
          ${kotlin('Playback data', `Media(address, cmcd = Cmcd(contentId = "launch-day"))`)}`,
        ),
    },
    queue: {
      say: `<p>Every player has a queue. It goes on to the next video at the end of each, and loads the beginning of that one early.</p>
        <p><code>updateQueue</code> changes the list while it plays. What plays now goes on, as long as it is still in there.</p>
        <p><code>MediaInspector.playlist()</code> makes such a list of an M3U file or the feed of a podcast.</p>`,
      show: kotlin(
        'Several in a row',
        `player.play(listOf(first, second, third))
player.setRepeat(Repeat.All)

player.next()
player.skipTo(0)
player.updateQueue { queue -> queue.items + fourth }`,
      ),
    },
    system: {
      say: `<p>With this state, the video goes into a small window when the viewer leaves the app while it plays. In the manifest, set <code>supportsPictureInPicture</code> of the activity to <code>true</code>. Call <code>pip.enter()</code> from a button of your own.</p>
        <p>Android puts the whole activity into that window. Show nothing but the video while <code>pip.isActive</code>.</p>
        <p>Sound that goes on without the app needs a service, a notification and a media session. <code>PlaybackSession</code> of <code class="whole">xvp-android-session</code> has all three. The lock screen, headphones, watches and cars control the player through it.</p>`,
      show:
        kotlin(
          'Picture in Picture',
          `val pip = rememberPictureInPictureState(player)

VideoPlayer(player, Modifier.pictureInPictureSource(pip))`,
        ) +
        more(
          'Let the sound go on in the background',
          `<p>By itself, a player waits while nobody can see the app. With a session, it plays on. Keep both in something that outlives a screen: a <code>ViewModel</code>, or the <code>Application</code> if the sound should go on after the viewer has closed the app.</p>
          ${code(
            'Podcasts.kt',
            `class Podcasts(context: Context) {
    val player = XvpPlayer(context)
    val session = PlaybackSession(
        context,
        player,
        buttons = listOf(
            SessionButton.seekBack(10.seconds),
            SessionButton.seekForward(30.seconds),
        ),
    )
}`,
          )}
          <p>The library brings the service and its permissions, so there is nothing to add to the manifest. For Google Play, declare the foreground service for media playback in the Play Console. With a <code>PlaybackLibrary</code>, people also choose in their car, and go on after a restart of the phone. If your app uses Media3, take <code class="whole">xvp-android-media3</code> and a <code>MediaSessionService</code> instead.</p>`,
          { wide: true },
        ),
    },
    formats: {
      say: `<p>The SDK decodes with the device and with decoders of its own, and has no FFmpeg in it. For WMV, MXF, ProRes, DTS and other rare formats there is an add-&NoBreak;on. The player finds it by itself.</p>
        <p>Without it, such a file gives <code>XvpException.Unsupported</code>. If only its sound has no decoder, it plays in silence.</p>
        <p><code>error.missing</code> names the codecs that XVP knows and cannot decode. For a file that it cannot read at all, such as WMV, the list is empty.</p>`,
      show:
        code('app/build.gradle.kts', latest.sdks.android.install.replace('-ui:', '-ffmpeg:')) +
        kotlin(
          'Ask why it does not play',
          `val error = player.state.value.error
if (error is XvpException.Unsupported) {
    error.missing // such as video/mp4; codecs="apcn"
}`,
        ) +
        `<p>FFmpeg is under the LGPL. The add-on brings the text of the license, and says how to replace the library with one that you built. <a href="/formats/">See who decodes which format</a></p>`,
    },
    inspect: {
      say: `<p>A snapshot is the picture on the screen in its full size, without subtitles. The statistics count what was loaded, waited for and dropped, and name the decoders.</p>
        <p>A <code>MediaInspector</code> looks into a file or a stream without playing it.</p>`,
      show:
        kotlin(
          'Snapshot and statistics',
          `val picture = player.snapshot() // a Bitmap

val statistics = player.statistics()
statistics.stallCount // how often it had to wait
statistics.stallTime // and for how long
statistics.videoDecoder // c2.android.avc.decoder, or xvp`,
        ) +
        kotlin(
          'Look into a file',
          `val inspector = MediaInspector(context)
val media = Media(uri.toString())

val info = inspector.inspect(media)
info.duration
info.chapters
val cover = inspector.thumbnail(media)`,
        ) +
        more(
          'Hear what happened',
          `<p>For your own statistics, a player tells when something starts, recovers and ends. It calls you on a thread of its own.</p>
          ${kotlin(
            'Events',
            `val player = XvpPlayer(context) { event ->
    when (event) {
        is PlayerEvent.Started -> log(event.delay)
        is PlayerEvent.Finished -> log(event.statistics)
    }
}`,
          )}`,
        ),
    },
    tests: {
      say: `<p><code class="whole">xvp-android-test</code> has a player that plays nothing and does everything else. It runs on the JVM, on the clock of the test, so a video of two hours is over at once.</p>
        <p>The status, the queue and the commands are those of the real player. The network and other apps do what the test says.</p>`,
      show: kotlin(
        'A test without a device',
        `@Test
fun aTunnelIsNoError() = runTest {
    val simulation = PlayerSimulation(this)
    val player = simulation.player
    player.play(Media("launch-day"))
    player.awaitReady()

    simulation.disconnect()
    advanceTimeBy(5.minutes)

    assertTrue(player.state.value.isWaiting)
    assertNull(player.state.value.error)
}`,
      ),
    },
    media3: {
      say: `<p>Stay with ExoPlayer for now if you need Widevine, Google Cast, ads from Google IMA, RTSP or devices with a 32-bit system. XVP for Android cannot do any of that yet. <a href="/platforms/features/?platform=android">See every feature</a></p>
        <p>Most names are close, and the player does more by itself: audio focus, headphones, the way into the background and the return.</p>
        <p>You can also move step by step. <code>asMedia3Player()</code> of <code class="whole">xvp-android-media3</code> makes an XVP player a <code>Player</code> of Media3 for the screens that you have, and <code>MediaItem.toMedia()</code> takes over your items.</p>`,
      show: facts([
        ['<code>ExoPlayer.<wbr>Builder</code>', '<code>XvpPlayer(context)</code>'],
        ['<code>MediaItem</code>', '<code>Media</code>'],
        ['<code>setMediaItem</code>, <code>prepare</code>', '<code>open(media)</code>'],
        ['<code>Player.Listener</code>', '<code>state</code>, a <code>StateFlow</code>'],
        ['<code>PlayerView</code>', '<code>XvpPlayerView</code>, or <code>VideoPlayer</code>'],
        ['<code>DataSource.<wbr>Factory</code>', '<code>MediaLoader</code>'],
        ['<code>TrackSelection<wbr>Parameters</code>', '<code>PlaybackPreferences</code>'],
        ['<code>release()</code>', '<code>close()</code>'],
      ]),
    },
    ship: {
      say: `<p>What to know before your app goes out.</p>`,
      show: facts([
        [
          'Devices',
          'So far, we have tested XVP in emulators with Android 8, 11 and 17. Try your app on the phones and TVs that your viewers have.',
        ],
        [
          'Processors',
          'The SDK runs on 64-bit systems, also with memory pages of 16 KB. Many TVs have a 32-bit system, and there the player says <code>XvpException.NativeLibrary</code>. Google’s <a href="https://developer.android.com/docs/quality-guidelines/tv-app-quality">rules for TV apps</a> ask for both.',
        ],
        [
          'Versions',
          'Until 1.0, a new version can change names. Stay on an exact one, and read the release notes before you take the next.',
        ],
        [
          'Permissions',
          'The library asks for <code>INTERNET</code> and <code>ACCESS_NETWORK_STATE</code>. For a server in the viewer’s own network, an app for Android 17 also has to ask for <code>ACCESS_LOCAL_NETWORK</code>.',
        ],
        [
          'Addresses without HTTPS',
          'Android blocks <code>http://</code> until the network security configuration of your app allows it. Name the server there.',
        ],
        [
          'Licenses',
          `XVP is under the MIT license. The libraries inside have their own. Their texts are in the <code>Licenses</code> folder of <code>XVP-Android.zip</code>, with <a href="${releases}">the release</a>.`,
        ],
      ]),
    },
    troubleshooting: {
      say: `<p>What people run into first.</p>`,
      show: answers([
        [
          'The video starts over when the screen turns',
          'Something made a new player. Get it from <code>retainXvpPlayer</code> or a <code>ViewModel</code>, and not from <code>remember</code>.',
        ],
        [
          'The sound stops when the viewer leaves the app',
          'That is what a player does by itself, and it goes on when the viewer is back. A <a href="#system">media session</a> lets it play on.',
        ],
        [
          'An address does not play, but the browser opens it',
          'Look at <code>state.error</code>. <code>Blocked</code> with the problem <code>ClearText</code> means that the address has no HTTPS. <code>Http</code> with 403 often means that a header is missing.',
        ],
        [
          'A video has no sound',
          'Look at <code>state.tracks.unsupported</code>. If the sound track is in there, nothing on the device decodes it. The <a href="#formats">add-on for rare formats</a> may help.',
        ],
        [
          'A seek goes nowhere',
          'The source has nothing to seek in, such as a radio station that has just begun. Check <code>progress().range</code> before you show a bar.',
        ],
      ]),
    },
    build: {
      say: `<p>${source}</p>
        <p>You need JDK 21, Gradle 9 and Rust with rustup. From the Android SDK you need platform 37, build tools 36.0.0, NDK 29.0.14206865 and <code>ANDROID_HOME</code>. The FFmpeg add-on also takes Meson, Ninja, NASM and pkg-config.</p>
        <p>Gradle builds the Rust code too. In Android Studio, open <code>packages/xvp-android</code>.</p>`,
      show:
        shell(
          'Run the Android player',
          `rustup target add aarch64-linux-android \\
  x86_64-linux-android
gradle -p packages/xvp-android :player:installDebug`,
        ) +
        shell('Build the library', `gradle -p packages/xvp-android publish`) +
        `<p>The artifacts land in <code>packages/xvp-android/build/repo</code>, a Maven folder that your project can use as a repository.</p>`,
    },
  },
}

const guides = { web, apple, android }

/** The guide's own contents. It stands beside the text, or folds above it. */
const contents = (id) => `<nav class="contents" aria-label="On this page">
      <div class="sdk-switch">${Object.entries(sdkNames)
        .map(
          ([key, name]) =>
            `<a href="/docs/${key}/"${key === id ? ' aria-current="page"' : ''}>${name}<span class="visually-hidden"> SDK</span></a>`,
        )
        .join('')}</div>
      ${chaptersOf(guides[id])
        .map(
          ([name, sections]) =>
            `<p class="part">${name}</p><ul>${sections.map(([key, title, short = title]) => `<li><a href="#${key}">${short}</a></li>`).join('')}</ul>`,
        )
        .join('')}
      <a class="go" href="/docs/${id}/reference/${versions(id)[0]}/">API reference</a>
      <a class="go out" href="${readme(id)}">More guides</a>
    </nav>`

const guide = (id) => {
  const { title, description, intro, sections } = guides[id]
  const names = chaptersOf(guides[id]).flatMap(([, list]) => list)
  const missing = names.filter(([key]) => !sections[key]).map(([key]) => key)
  if (missing.length) throw Error(`The ${title} guide has no ${missing}`)
  return {
    title,
    breadcrumb: title,
    description,
    styles: ['/pages/docs.css'],
    scripts: ['/sdk-docs.js'],
    className: 'docs-guide',
    body: `<div class="wrap">
  <div class="page-top">
    <a class="trail" href="/docs/">Docs</a>
    <h1>${title}</h1>
    <p>${intro}</p>
    ${asMarkdown}
  </div>
</div>
<details class="contents-fold"><summary class="wrap"><span>On this page</span><span class="now"></span></summary><div class="wrap">${contents(id)}</div></details>
<div class="guide wrap">
  <aside>${contents(id)}</aside>
  <div class="steps">
    ${names
      .map(
        ([key, name]) => `<section id="${key}" aria-labelledby="${key}-title" tabindex="-1">
      <div class="say"><h2 id="${key}-title">${name}</h2>${sections[key].say}</div>
      <div class="show">${sections[key].show}</div>
    </section>`,
      )
      .join('\n    ')}
  </div>
</div>`,
  }
}

// The landing page: choose an SDK, then see how alike they are.
const minimum = {
  web: 'A current browser',
  apple: 'macOS 15 on Apple silicon, iOS 18, tvOS 18 or later',
  android: 'Android 8 or later',
}
const task = {
  web: `import { createPlayer } from 'xvp-web'

const player = await createPlayer(stage)

await player.open(url)
player.play() // after a click
player.seek(60)`,
  apple: `import XVP

let player = Player()

try await player.open(url)
player.play()
try await player.seek(to: 60)`,
  android: `import com.xvpfoundation.xvp.*

val player = XvpPlayer(context)

player.open(Media(address))
player.play()
player.seekTo(1.minutes)`,
}
const calls = [
  ['Show it', 'embed', 'createPlayer(stage)', 'PlayerView(player)', 'VideoPlayer(player)'],
  ['Open', 'embed', 'await player.open(url)', 'try await player.open(url)', 'player.open(media)'],
  ['Pause', 'play', 'player.pause()', 'player.pause()', 'player.pause()'],
  ['Position', 'position', 'player.currentTime', 'player.currentTime', 'player.position()'],
  ['Duration', 'position', 'player.duration', 'player.duration', 'state.duration'],
  ['Seek', 'seek', 'player.seek(60)', 'try await player.seek(to: 60)', 'player.seekTo(1.minutes)'],
  ['Skip back', 'seek', 'player.skip(-10)', 'player.skip(by: -10)', 'player.seekBy(-10.seconds)'],
  ['Go live', 'live', 'player.goLive()', 'player.seekToLive()', 'player.seekToLive()'],
  ['Speed', 'play', 'player.playbackRate = 1.5', 'player.rate = 1.5', 'player.setSpeed(1.5f)'],
  [
    'Subtitles off',
    'subtitles',
    'player.subtitles.select(null)',
    'player.selectedSubtitleTrack = nil',
    'player.selectSubtitles(null)',
  ],
  ['Close', 'close', 'player.destroy()', 'player.close()', 'player.close()'],
]
const ids = Object.keys(sdkNames)

const start = {
  title: 'Docs',
  breadcrumb: 'Docs',
  description:
    'Add video playback to your app with the XVP SDKs for the web, Apple platforms and Android. A few lines play a video.',
  styles: ['/pages/docs.css'],
  scripts: [],
  className: 'docs-start',
  body: `<div class="wrap">
  <div class="page-top">
    <h1>Documentation</h1>
    <p>Choose your platform, add its SDK, and open an address or a file.</p>
  </div>
  <ul class="pick" id="sdks">
    <li><a href="/docs/agents/"><strong>Coding agents</strong><span>Skill and Markdown</span><span>For all three SDKs</span></a></li>
    ${ids
      .map(
        (id) =>
          `<li><a href="/docs/${id}/"><strong>${latest.sdks[id].name}</strong><span>${latest.sdks[id].language}</span><span>${minimum[id]}</span></a></li>`,
      )
      .join('\n    ')}
  </ul>
</div>

<section class="chapter wrap" aria-labelledby="task-title" id="compare">
  <div class="chapter-head split">
    <h2 id="task-title">The same task in each SDK</h2>
    <p>Open a video, play it, jump to one minute. The steps are the same everywhere, in the habits of each platform.</p>
  </div>
  <div class="tasks">
    ${ids
      .map(
        (id) =>
          `<div><h3>${sdkNames[id]}</h3>${sample(latest.sdks[id].language)('The same task', task[id])}</div>`,
      )
      .join('\n    ')}
  </div>
</section>

<section class="chapter wrap" aria-labelledby="calls-title" id="calls">
  <div class="chapter-head split">
    <h2 id="calls-title">Calls in each SDK</h2>
    <p>The ones you need most. Each opens the part of the guide that explains it.</p>
  </div>
  <table class="calls">
    <thead><tr><td></td>${ids.map((id) => `<th scope="col">${sdkNames[id]}</th>`).join('')}</tr></thead>
    <tbody>
    ${calls
      .map(
        ([name, anchor, ...three]) =>
          `<tr><th scope="row">${name}</th>${three.map((call, at) => `<td data-sdk="${sdkNames[ids[at]]}"><a href="/docs/${ids[at]}/#${anchor}"><code>${call}</code></a></td>`).join('')}</tr>`,
      )
      .join('\n    ')}
    </tbody>
  </table>
</section>

<section class="chapter wrap" aria-labelledby="reference-title" id="reference">
  <div class="chapter-head split">
    <h2 id="reference-title">API reference</h2>
    <p>Every public type, function and property. Each version keeps its own.</p>
  </div>
  <ul class="rows">
    ${ids.map((id) => `<li><a href="/docs/${id}/reference/${versions(id)[0]}/"><strong>${latest.sdks[id].name} reference</strong><span>${latest.sdks[id].language}, version ${versions(id)[0]}</span></a></li>`).join('\n    ')}
  </ul>
</section>

<section class="chapter wrap" aria-labelledby="next-title">
  <div class="chapter-head">
    <h2 id="next-title">Good to know</h2>
  </div>
  <ul class="next">
    <li id="playback"><h3>Try your own video first</h3><p>Drop it on the web player and see what XVP makes of it, before you write a line. It stays on your device.</p><a class="go" ${link(latest.players.web)}>Open the web player</a></li>
    <li><h3>See what each platform supports</h3><p>Every feature, and whether it is there in full, with limits or still to come.</p><a class="go" href="/platforms/features/">Compare the features</a></li>
    <li id="engine"><h3>Learn how a player works</h3><p>Follow one press of Play through the engine, the decoder and the clock.</p><a class="go" href="/articles/how-video-works/#architecture">Read the article</a></li>
    <li><h3>Find out why the sound is missing</h3><p>Play four versions of one clip and see which decoders your device has.</p><a class="go" href="/articles/how-video-works/#compare">Run the test</a></li>
    <li><h3>Ask or report</h3><p>Say which device, which version and which kind of file. Leave out private addresses.</p><a class="go out" href="${github}/issues">Open an issue</a></li>
  </ul>
</section>`,
}

// The text comes with the SDK, so the page always describes the files it serves.
const codecs = {
  title: 'Media codecs',
  breadcrumb: 'Media codecs',
  description: 'Licenses, notices and source archives for the codecs in the XVP Web SDK.',
  styles: ['/pages/docs.css'],
  className: 'docs-codecs',
  body: ({ notice }) => `<div class="wrap">
  <div class="page-top">
    <a class="trail" href="/docs/web/">Web SDK</a>
    <h1>Media codecs</h1>
    <p>The libraries that XVP decodes with in the browser, their licenses, and the source each one was built from.</p>
  </div>
  <div class="notices">
    <section aria-labelledby="notices-title">
      <h2 id="notices-title">Licenses and source</h2>
      <div class="prose">${notice.replace(/<h1[^>]*>[\s\S]*?<\/h1>/, '')}
      <p>XVP itself is under the <a href="/sdk/LICENSE">MIT license</a>.</p></div>
    </section>
    <section aria-labelledby="without-title" id="without">
      <h2 id="without-title">Leave FFmpeg out</h2>
      <div class="prose">
        <p>XVP reads common files and streams by itself and decodes them with the browser. If those are all you play, turn FFmpeg off before the first player opens anything.</p>
        ${ts('Turn FFmpeg off', `import { setFFmpeg } from 'xvp-web'\n\nsetFFmpeg(false)`)}
        <p>Then leave its files out of your site: 24 MB, or about 10 MB compressed. All the LGPL code goes with them.</p>
        ${shell('Terminal, after a Vite build', `rm dist/assets/{reader,ffmpeg,extra,av2}-*.{mjs,wasm}`)}
        <p>Of the 24 files in our format test, 12 still play whole in Chrome on a Mac, 3 play without sound and 9 do not play. <a href="${github}/blob/main/packages/xvp-web/docs/files.md#play-without-ffmpeg">The reference lists what needs FFmpeg</a>.</p>
      </div>
    </section>
  </div>
</div>`,
}

const agents = {
  title: 'Coding agents',
  breadcrumb: 'Coding agents',
  description:
    'Let a coding agent add XVP to your app: a skill for the SDKs, a prompt to start with, and every guide and API reference as Markdown.',
  styles: ['/pages/docs.css'],
  className: 'docs-guide',
  body: `<div class="wrap">
  <div class="page-top">
    <a class="trail" href="/docs/">Docs</a>
    <h1>Coding agents</h1>
    <p>Your agent has probably never seen XVP. Give it these pages, and it writes code for the version you use.</p>
    ${asMarkdown}
  </div>
</div>
<div class="wrap steps">
  <section id="skill" aria-labelledby="skill-title">
    <div class="say"><h2 id="skill-title">Add the skill</h2>
      <p>The skill tells an agent which guide to read, how to install each SDK, and what goes wrong most often. The agent loads it when you ask for a player.</p>
      <p>The command asks which agent you use and puts the skill into your project. You can also save <a href="/.well-known/agent-skills/xvp/SKILL.md">the file</a> in the skills folder of your agent yourself.</p></div>
    <div class="show">${code('Terminal', 'npx skills add xvpfoundation/xvp')}</div>
  </section>
  <section id="prompt" aria-labelledby="prompt-title">
    <div class="say"><h2 id="prompt-title">Ask for a player</h2>
      <p>Say what should play and where. This works without the skill too, because it names the documentation.</p></div>
    <div class="show">${code(
      'Prompt',
      `Add a video player to this project with XVP.

Read ${site}/llms.txt first, then the guide
for the platform of this project. Look up every name in
its API reference, and do not guess.

Use the finished player with its controls. Play this:
https://example.com/video.m3u8

Build the project, play the video, and show me what a
viewer sees when the address is wrong.`,
    )}</div>
  </section>
  <section id="markdown" aria-labelledby="markdown-title">
    <div class="say"><h2 id="markdown-title">Read the docs as Markdown</h2>
      <p>The guides, the API reference, the formats and the features are there as Markdown, without menus and scripts. Many agents ask for it by themselves and get it from the normal address.</p></div>
    <div class="show">${facts([
      ['Every page', 'Add <code>index.md</code> to its address'],
      ['A request', 'With the header <code>Accept: text/markdown</code>'],
      ['All pages', '<a href="/llms.txt">llms.txt</a>, with one line about each'],
      [
        'Skills',
        '<a href="/.well-known/agent-skills/index.json">The index</a>, for tools that look for skills on a website',
      ],
    ])}${code(
      'Terminal',
      `curl ${site}/docs/web/index.md

curl -H 'Accept: text/markdown' \\
  ${site}/docs/web/`,
    )}</div>
  </section>
  <section id="check" aria-labelledby="check-title">
    <div class="say"><h2 id="check-title">Check what it wrote</h2>
      <p>An agent can build a player that never plays. Look at these yourself.</p></div>
    <div class="show">${facts([
      [
        'Version',
        `The project uses ${latest.version}. The web SDK comes from npm as <code>xvp-web</code>, the Android one from Maven Central as <code>com.xvpfoundation.xvp</code>, and the Apple one from <a href="${releases}">GitHub</a>.`,
      ],
      ['Playback', 'The picture moves, and there is sound after a click or a tap.'],
      ['Errors', 'A wrong address shows a message, and no empty player.'],
      ['Leaving', 'The sound stops when the player goes away.'],
    ])}</div>
  </section>
</div>`,
}

export default {
  docs: start,
  'docs/agents': agents,
  'docs/web': guide('web'),
  'docs/apple': guide('apple'),
  'docs/android': guide('android'),
  'docs/web/codecs': codecs,
}
