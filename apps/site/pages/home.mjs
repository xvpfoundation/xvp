// The home page. Each chapter makes one claim and shows what proves it.
import { setups, standings } from '../benchmark.mjs'
import { coverage, featureCount } from '../features.mjs'
import { formatTest, untested } from '../formats.mjs'
import { qualities } from '../media.mjs'
import { platforms } from '../platforms.mjs'
import { faces } from '../contributors.mjs'
import { latest } from '../data/releases.mjs'
import { code } from '../lib/code.mjs'
import { bars, more, note, number, raceKey } from '../lib/ui.mjs'
import { everyScreen, poster, session } from '../lib/visuals.mjs'

// The player is <xvp-player> of the SDK. src/home.js adds what belongs to this page.
const player = `<div class="theater">
  <div id="player" class="lights-down">
    <xvp-player heading="Sample video" preload="none">
      ${qualities.map(({ height, file }) => `<source src="/${file}" height="${height}">`).join('')}
      <track kind="metadata" label="thumbnails" src="/previews.vtt">
      ${poster('(min-width: 1440px) 1314px, 92vw', 'alt="" fetchpriority="high"').replace('<picture', '<picture slot="poster"')}
    </xvp-player>
    <div class="drop-target" aria-hidden="true">Drop a video to play it<small>Nothing is uploaded</small></div>
  </div>
  <div class="file-tools" inert>
    <input id="video-file" type="file" hidden accept="video/*,.mkv,.webm,.mov,.mp4,.m4v,.avi,.wmv,.flv,.mpg,.mpeg,.ts,.m2ts,.ogv,.3gp,.mxf,.vob,.ivf,.asf,.dv,.y4m">
    <a id="open-mp4" href="/night-signal.mp4" hidden>Open the MP4</a>
    <span id="file-privacy">Your file stays on this device.</span>
    <button class="button quiet small" id="back-to-sample" hidden>Back to the sample</button>
    <button class="button quiet small" id="open-video" aria-describedby="file-privacy">Open your own video</button>
  </div>
</div>`

const languages = { web: 'TypeScript', apple: 'Swift', android: 'Kotlin' }
const order = ['web', 'ios', 'macos', 'tvos', 'android']
const screens = order
  .map((id) => platforms.find((platform) => platform.id === id))
  .map(({ id, name, sdk, minimum }) => {
    const count = coverage.find((entry) => entry.name === name)
    return `<li><a href="/platforms/${id}/"><strong>${name}</strong><span>${languages[sdk]}</span><span>${minimum}</span><span>${count.full + count.some} of ${featureCount} features</span></a></li>`
  })
  .join('')

// Formats: one mark for each test file, XVP against the best other player.
const { files, containers, results } = formatTest
const picks = results.map(({ id, name, players }) => {
  const [ours, ...others] = players.filter((one) => !one.name.includes('without'))
  const best = others.toSorted((a, b) => b.played - a.played)[0]
  return { id, name, ours, best }
})
const everywhere = picks.every(({ ours }) => ours.played === files.length)
const android = !untested.includes('android')
const marks = ({ name, outcomes, played }, ours) =>
  `<div class="marks${ours ? ' ours' : ''}"><span>${name}</span><span class="dots" aria-hidden="true">${outcomes.map((one) => `<i${one === 'Both' ? ' class="on"' : ''}></i>`).join('')}</span><b>${played}<span class="visually-hidden"> of ${files.length}</span></b></div>`
const unique = (at) => [...new Set(files.map(([, row]) => row[at]))]

// Startup, for a file and for both kinds of stream.
const races = [
  ['web', 'A file', 'an MP4 file'],
  ['web-hls', 'HLS', 'an HLS stream'],
  ['web-dash', 'DASH', 'a DASH stream'],
].map(([id, name, what]) => {
  const rows = standings(id, 'start')
  const ours = rows.find((row) => row.ours)
  const best = rows.filter((row) => !row.ours).toSorted((a, b) => a.value - b.value)[0]
  const other = best.name === 'Native video' ? 'native video' : best.name
  // Too close to tell apart is level, as on the benchmark page.
  const { verdict } = setups
    .find((setup) => setup.id === id)
    .outcomes.find((one) => one.id === 'start').best
  const result =
    verdict === 'tie'
      ? ['Level', `with ${other}`]
      : [(best.value / ours.value).toFixed(1) + '×', `faster than ${other}`]
  return { name, what, rows, result }
})
const size = standings('web', 'size')
const memory = standings('apple', 'memory')
const text = (rows, name) => rows.find((row) => row.name === name).text

const samples = [
  [
    'web',
    'Web',
    'HTML',
    `<script type="module">
  import 'xvp-web/player'
</script>

<xvp-player
  src="https://example.com/live.m3u8"
></xvp-player>`,
  ],
  [
    'apple',
    'Apple',
    'Swift',
    `import SwiftUI
import XVP

struct MovieView: View {
    let url: URL
    @State private var player = Player()

    var body: some View {
        PlayerView(player)
            .task { try? await player.open(url, autoplay: true) }
    }
}`,
  ],
  [
    'android',
    'Android',
    'Kotlin',
    `@Composable
fun Movie(address: String) {
    val player = retainXvpPlayer(Media(address), playing = true)

    VideoPlayer(player, Modifier.aspectRatio(16f / 9))
}`,
  ],
]

// From the test lab's own reports, .lab/proof, of 23 December 2026: random.json
// and storm-*.json. Three random tests of 60,000 sessions each, sixteen readers
// with a million damaged inputs each, and 84 sessions in three browser engines.
const lab = { sessions: 180_000, damaged: '16 million', pictures: 27_579, wrong: 0 }

const goals = [
  ['Reliability', 'Long sessions, changing networks and changing audio routes, on every platform.'],
  [
    'Smaller',
    'XVP reads and decodes the common formats itself, so an app can leave FFmpeg out. On Android it already does.',
  ],
  ['Android, level with the rest', 'Android has the most features still to come.'],
  [
    'Windows and Linux',
    'Native ports, starting with the display, the audio clock and one local file.',
  ],
]

const trace = session()

const home = {
  title: 'XVP: the open source video engine',
  description:
    'XVP plays files and live streams on every screen. One engine written in Rust, with players and SDKs for the web, iOS, macOS, tvOS and Android. Free and open source.',
  styles: ['/pages/home.css'],
  scripts: ['/sdk/player.js', '/home.js'],
  className: 'home',
  body: ({ contributors }) => `<section class="hero wrap">
  <h1>The open source<br>video engine</h1>
  <div class="hero-words">
    <p>XVP plays files and live streams on the web, Apple devices and Android. Watch with it, or build on it.</p>
    <p id="first-picture" role="status">This is XVP, running in your browser. Press play.</p>
    <noscript><style>#first-picture{display:none}</style><p>The player needs JavaScript. <a href="/night-signal.mp4">Open the sample video</a></p></noscript>
  </div>
  ${player}
</section>

<section class="chapter wrap" aria-labelledby="engine-title">
  <div class="chapter-head split">
    <h2 id="engine-title"><span id="architecture"></span>One engine<br>for every screen</h2>
    <p>One core, written in Rust, keeps the time, handles every seek and runs every stream. It is the same one in your browser, on your phone and on your TV.</p>
  </div>
  ${everyScreen()}
  <ul class="screens">${screens}<li><a href="/platforms/roadmap/"><strong>Windows and Linux</strong><span></span><span>Planned</span><span></span></a></li></ul>
</section>

<section class="chapter wrap" aria-labelledby="formats-title">
  <div class="chapter-head split">
    <h2 id="formats-title"><span id="coverage-title"></span>${everywhere ? `All ${files.length} test files<br>played` : `${files.length} test files`}</h2>
    <p>They come in ${containers} containers, from AV1 in Matroska to MPEG-&NoBreak;1. Each one had to show its picture and play its sound.${android ? '' : ' Android has not been through this test yet.'}${note('formats', 'How we tested formats', `A file counts only when picture and sound were right in every run. ${android ? 'iOS and tvOS ran in a simulator and Android in an emulator' : 'iOS and tvOS ran in a simulator'}, not on devices. The files are our own selection of formats people commonly meet.`)}</p>
  </div>
  <div class="formats" data-chart>${picks.map(({ name, ours, best }) => `<div><h3>${name}</h3>${marks(ours, true)}${marks(best)}</div>`).join('')}<p class="key">A lit mark is a file that played. The second row is the next best player on that platform.</p></div>
  <p class="codecs"><span class="visually-hidden">Formats in the test: </span>${[...unique(1), ...unique(2), ...unique(0)].map((name) => `<span>${name}</span>`).join(' ')}</p>
  <div class="actions"><a class="go" href="/benchmarks/#formats-title">See every file</a><a class="go" href="/platforms/features/">Compare all ${featureCount} features</a></div>
</section>

<section class="chapter wrap" aria-labelledby="speed-title">
  <div class="chapter-head split">
    <h2 id="speed-title"><span id="measured-title"></span>Time to the first picture</h2>
    <p>We timed the wait from opening a video to seeing it, in a browser, next to other players.${note('speed', 'How we measured startup', `Middle value of six runs in ${setups[0].host}. Time to the first picture once each player is loaded and ready. Less is better.`)}</p>
  </div>
  <div class="results" data-chart>${races
    .map(
      ({ name, result: [large, against], rows }) =>
        `<figure class="result"><figcaption><span>${name}</span><strong>${large}</strong><span>${against}</span></figcaption>${bars(rows)}</figure>`,
    )
    .join('')}</div>
  ${raceKey}
  <div class="details">
  ${more(
    'Where XVP is behind',
    `<p>XVP loads ${text(size, 'XVP')} of code on the web. Video.js loads ${text(size, 'Video.js')} and Shaka Player ${text(size, 'Shaka Player')}.</p>
    <p>On macOS, XVP takes ${text(memory, 'XVP')} of memory to play a file, and AVPlayer ${text(memory, 'AVPlayer')}.</p>
    <p>On Android, more features are still to come than on any other platform. Protected video is one of them. XVP also adds more to the size of an app than ExoPlayer. We have compared the speed only in an emulator, which says nothing about phones.</p>`,
  )}
  </div>
  <a class="go" href="/benchmarks/">See all benchmarks</a>
</section>

<section class="band lights-down" aria-labelledby="trust-title"><div class="wrap">
  <div class="chapter-head split">
    <h2 id="trust-title">Tested on bad networks</h2>
    <p>One minute of video, from our test lab. The connection slows to a crawl, then it is gone for ${trace.lost} seconds. The picture gets softer. It never stops.${note('session', 'About this recording', 'The real engine plays a DASH stream in the lab’s simulator, where we decide what the connection does. The last two numbers come from real browsers, which load the video from a test server that fails on purpose.')}</p>
  </div>
  ${trace.html}
  <dl class="stats">
    <div><dt>simulated sessions in one run of the lab, each with its own trouble</dt><dd>${number(lab.sessions)}</dd></div>
    <div><dt>damaged files, playlists and subtitles in the same run</dt><dd>${lab.damaged}</dd></div>
    <div><dt>pictures read back from the screen in Chrome, WebKit and Firefox while the network failed</dt><dd>${number(lab.pictures)}</dd></div>
    <div><dt>of those pictures were wrong or missing</dt><dd>${lab.wrong}</dd></div>
  </dl>
</div></section>

<section class="chapter wrap" aria-labelledby="sdk-title">
  <div class="chapter-head split">
    <h2 id="sdk-title">An SDK for your app</h2>
    <p>Each SDK follows the habits of its platform. Use the controls we built, or connect your own.</p>
  </div>
  <div class="sdk" data-tabs>
    <div class="segments" role="tablist" aria-label="SDK" hidden>${samples.map(([id, name]) => `<button type="button" role="tab" id="tab-${id}" aria-controls="sample-${id}">${name}</button>`).join('')}</div>
    ${samples.map(([id, name, language, source]) => `<div id="sample-${id}" role="tabpanel" aria-labelledby="tab-${id}">${code(latest.sdks[id].shell, latest.sdks[id].install)}${code(language, source)}<a class="go" href="/docs/${id}/">${name} SDK guide</a></div>`).join('')}
  </div>
</section>

<section class="chapter wrap" aria-labelledby="goals-title">
  <div class="chapter-head split">
    <h2 id="goals-title">What comes next</h2>
    <p>This is the order we work in. A step is done when the tests say so, on every platform it is for.</p>
  </div>
  <ol class="rows pairs">${goals.map(([name, detail]) => `<li><h3>${name}</h3><p>${detail}</p></li>`).join('')}</ol>
  <a class="go" href="/platforms/roadmap/">See the full roadmap</a>
</section>

<section class="chapter wrap" aria-labelledby="foundation-title">
  <div class="chapter-head split">
    <h2 id="foundation-title">The foundation</h2>
    <p>XVP Foundation looks after the engine and shares it with anyone who wants to build on it. It publishes the results it is proud of, and the ones it is not.</p>
  </div>
  <h3>Contributors on GitHub</h3>
  <ul class="people" data-contributors>${faces(contributors)}</ul>
  <div class="actions"><a class="go" href="/about/">About the foundation</a><a class="go" href="/news/">Read the news</a></div>
</section>

<section class="chapter wrap" aria-labelledby="get-title">
  <div class="chapter-head split">
    <h2 id="get-title"><span id="players-title"></span>The XVP player</h2>
    <p>The same engine as an app, for the videos you already have. No account and no ads.</p>
  </div>
  <ul class="rows">${['macos', 'ios', 'tvos', 'android']
    .map((id) => latest.players[id])
    .map(
      ({ label, url, detail }) =>
        `<li><a href="${url}"><strong>${label}</strong><span>${detail}</span></a></li>`,
    )
    .join('')}</ul>
  <a class="go" href="/downloads/">All downloads</a>
</section>`,
}

export default { '': home }
