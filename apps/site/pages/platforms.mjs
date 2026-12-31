// The platforms: one page that compares them, and one page for each. Every number
// comes from the recorded runs or from features.json. A page names the features it
// talks about, and the build stops when one of them no longer has that state.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { icon } from '../components.mjs'
import { platforms } from '../platforms.mjs'
import { setups, standings, webBuild } from '../benchmark.mjs'
import { downloadGroups } from '../downloads.mjs'
import { areas, checked, coverage, featureCount, featureTable as data } from '../features.mjs'
import { formatTest } from '../formats.mjs'
import { parseRuns, readTable } from '../results.mjs'
import { latest, releases } from '../data/releases.mjs'
import { code } from '../lib/code.mjs'
import { github } from '../lib/layout.mjs'
import { bars, link, more, note, number } from '../lib/ui.mjs'
import {
  appWindow,
  browserWindow,
  fileIcons,
  poster,
  screen,
  streams,
  webDrop,
} from '../lib/visuals.mjs'

const order = platforms.map(({ id, name }) => [id, name])
const kits = Object.fromEntries(platforms.map(({ id, sdk }) => [id, sdk]))
const kit = (id) => latest.sdks[kits[id]]
const names = Object.fromEntries(order)

// What features.json says about one feature on one platform.
const statuses = new Map(
  data.sections.flatMap(({ rows }) => rows.map(([name, ...all]) => [name, all])),
)
function status(id, feature) {
  assert.ok(statuses.has(feature), `features.json has no “${feature}”`)
  return statuses.get(feature)[data.platforms.indexOf(names[id])]
}
/** Hold the copy of a page to the feature table. */
function check(id, { works: expected = [], planned = [] }) {
  for (const feature of expected)
    assert.ok(
      typeof status(id, feature) === 'string' && status(id, feature) !== 'Planned',
      `${id} does not have “${feature}”`,
    )
  for (const feature of planned)
    assert.equal(status(id, feature), 'Planned', `${id} now has “${feature}”`)
}

const counts = Object.fromEntries(
  coverage.map((one) => [one.name.toLowerCase(), { ...one, works: one.full + one.some }]),
)
const { groups } = JSON.parse(
  readFileSync(new URL('../data/formats.json', import.meta.url), 'utf8'),
)
const { files } = formatTest
const tested = Object.fromEntries(
  formatTest.results.map(({ id, players }) => {
    const [ours, ...others] = players.filter(({ name }) => !name.includes('without'))
    const best = others.toSorted((a, b) => b.played - a.played)[0]
    return [id, { ours, best }]
  }),
)
const row = (test, metric, name) => standings(test, metric).find((one) => one.name === name)
const host = (test) => setups.find(({ id }) => id === test).host

/* Parts that the pages share. */

const switcher = (current) =>
  `<nav class="switch" aria-label="Platforms"><a href="/platforms/">All</a>${order
    .map(
      ([id, name]) =>
        `<a href="/platforms/${id}/"${id === current ? ' aria-current="page"' : ''}>${name}</a>`,
    )
    .join('')}</nav>`

const viewReleases = `<a class="go" href="${releases}">View releases</a>`
const macDownload = { ...latest.players.macos, label: 'Download for Mac' }
const actionButton = (action) => `<a class="button quiet" ${link(action)}>${action.label}</a>`

function intro(id, text, action) {
  const sdk = kits[id]
    ? '<a class="go" href="#start">Get the SDK</a>'
    : '<a class="go" href="/platforms/web/#start">Get the Web SDK</a>'
  return `<div class="wrap page-top">
    ${switcher(id)}
    <h1>XVP for ${id === 'web' ? 'the web' : names[id]}</h1>
    <p>${text}</p>
    <div class="actions">${actionButton(action)}${sdk}</div>
  </div>`
}

function inDevelopment(id, devices, tool) {
  return intro(id, `XVP is still in development for ${devices}.`, {
    label: `Build with ${tool}`,
    url: `${github}/blob/main/apps/${id}/README.md#run-it`,
  })
}

const guide = (id) => `/docs/${kits[id]}/`

const head = (id, title, text, split = true) =>
  `<div class="chapter-head${split ? ' split' : ''}"><h2 id="${id}-title">${title}</h2><p>${text}</p></div>`

/** What a person does, and what happens. */
const moves = (list) =>
  `<ol class="rows pairs">${list.map(([what, then]) => `<li><h3>${what}</h3><p>${then}</p></li>`).join('')}</ol>`

/** One mark for each test file. */
const marks = ({ name, outcomes, played }, ours) =>
  `<div class="tally${ours ? ' ours' : ''}"><span>${name}</span><span class="files" aria-hidden="true">${outcomes.map((one) => `<i${one === 'Both' ? ' class="on"' : ''}></i>`).join('')}</span><b>${played}<span class="visually-hidden"> of ${files.length}</span></b></div>`
const formats = (id, text, other = tested[id].best) => `<figure class="tallies">
    <figcaption>${text}</figcaption>
    ${marks(tested[id].ours, true)}${marks(other)}
    <p>Each mark is one file. A lit mark played with picture and sound. <a href="/benchmarks/#formats-title">See every file</a></p>
  </figure>`

const chart = (title, rows, text = '') =>
  `<figure><figcaption>${title}</figcaption>${bars(rows)}${text ? `<p>${text}</p>` : ''}</figure>`

/** How much works, by area. */
function works(id) {
  const name = names[id]
  const count = counts[id]
  const unsure = count.unchecked
    ? ` ${count.unchecked} more still ${count.unchecked === 1 ? 'waits' : 'wait'} for a check and ${count.unchecked === 1 ? 'is' : 'are'} not counted.`
    : ''
  const summary = `${count.works} of ${featureCount} features`
  const details = `${count.full} work without limits. ${count.some} have limits. The rest is on the roadmap.${note('counts', 'About these counts', `Checked against the code on ${checked}.${unsure} A feature with limits works for some sources, formats or devices. The feature table says which.`)}`
  const heading =
    id === 'macos'
      ? `<div class="chapter-head split">
          <div>
            <h2 id="works-title">This is just the start</h2>
            <p class="lead">We’re building the best video player for Mac.</p>
          </div>
          <p><strong>${summary}</strong><br>${details}</p>
        </div>`
      : head('works', summary, details)
  return `<section class="chapter wrap" id="works" aria-labelledby="works-title">
  ${heading}
  <ul class="areas">${areas(name)
    .map(
      ({ id: area, title, total, full, some }) =>
        `<li><a href="/platforms/features/?platform=${id}#${area}"><span>${title}</span><span class="share" aria-hidden="true"><i style="--share:${full / total}"></i><i class="some" style="--share:${some / total}"></i></span><b>${full + some}<span> of ${total}</span></b></a></li>`,
    )
    .join('')}</ul>
  <p class="share-key"><span><i></i>Without limits</span> <span><i class="some"></i>With limits</span></p>
  ${id === 'macos' ? '' : `<a class="go" href="/platforms/features/?platform=${id}">See every ${name} feature</a>`}
</section>`
}

/** The SDK in a few lines. */
function build(id, { title, text, sample, needs, written }) {
  const { name, language, file, install, shell } = kit(id)
  return `<section class="chapter wrap build" id="start" aria-labelledby="start-title">
  <div>
    <h2 id="start-title">${title}</h2>
    <p class="lead">${text}</p>
    <dl class="spec"><div><dt>Language</dt><dd>${language}</dd></div><div><dt>File</dt><dd><a href="${releases}">${file}</a></dd></div><div><dt>Needs</dt><dd>${needs}</dd></div><div><dt>License</dt><dd>MIT</dd></div></dl>
    <a class="go" href="${guide(id)}">${name} guide</a>
  </div>
  <div class="samples">${code(shell, install)}${code(written ?? language, sample)}</div>
</section>`
}

/** What is still missing, in the words of the roadmap. */
function next(id, title, list) {
  return `<section class="chapter wrap" id="next" aria-labelledby="next-title">
  <div class="chapter-head"><h2 id="next-title">${title}</h2></div>
  ${moves(list)}
  <a class="go" href="/platforms/roadmap/?platform=${id}">See the ${names[id]} roadmap</a>
</section>`
}

/* All of them, side by side. */

const rowAction = (id) => {
  if (id === 'macos') return actionButton(macDownload)
  const label =
    id === 'web'
      ? 'Web player'
      : `On GitHub<span class="visually-hidden">, XVP for ${names[id]}</span>`
  return `<a class="go" ${link(latest.players[id])}>${label}</a>`
}
const line = ([id, name]) => {
  const title = `<th scope="row" role="rowheader"><a id="${id}-title" href="/platforms/${id}/">${name}</a></th>`
  if (!kits[id])
    return `<tr id="${id}" role="row">${title}<td role="cell" class="later" colspan="3">Planned. Until then, the web player works there.</td><td role="cell" class="act"><a class="go" ${link(latest.players.web)}>Web player<span class="visually-hidden"> on ${name}</span></a></td></tr>`
  const { works: sum, full, some } = counts[id]
  const needs = id === 'web' ? 'A current browser' : latest.players[id].detail.split(',')[0]
  return `<tr id="${id}" role="row">${title}
    <td role="cell" data-label="Runs on">${needs}</td>
    <td role="cell" data-label="SDK">${kit(id).language}</td>
    <td role="cell" data-label="Features">${sum} of ${featureCount}<span class="share" aria-hidden="true"><i style="--share:${full / featureCount}"></i><i class="some" style="--share:${some / featureCount}"></i></span></td>
    <td role="cell" class="act">${rowAction(id)}</td></tr>`
}

// Rows of the comparison: what to call it, and its name in features.json.
const shared = [
  ['Files on the device', 'Local files and bundled media'],
  ['MKV and WebM files', 'Matroska and WebM'],
  ['AVI, WMV and FLV files', 'AVI, ASF, WMV and FLV'],
  ['HLS streams', 'HLS on demand and live'],
  ['DASH streams', 'DASH on demand and live'],
  ['Reconnects by itself', 'Reconnect after stalls or disconnects'],
  ['Speed from 0.25× to 3×', 'Playback rate from 0.25× to 3×'],
  ['Subtitle files', 'External SRT, WebVTT and ASS'],
  ['Picture in Picture', 'Picture in Picture'],
  ['AirPlay or Google Cast', 'AirPlay and Google Cast controls'],
  ['Frame by frame', 'Step forward one frame'],
  ['Repeat a section', 'A–B section repeat'],
  ['Queues', 'Queue edits, next and previous'],
  ['Several players in sync', 'Multiple synchronized players'],
]
// What the controls of each player are made for.
const controls = {
  web: 'Keyboard and touch',
  ios: 'Touch',
  macos: 'Keyboard and trackpad',
  tvos: 'Remote',
  android: 'Touch, keys and remote',
}
function word(value) {
  assert.equal(typeof value, 'string', 'An unchecked feature is not for this table')
  return value === 'Limited' ? 'With limits' : value
}
const strength = { Planned: 'none', 'With limits': 'some' }
const five = order.filter(([id]) => kits[id])
const comparison = `<table class="compare" role="table" aria-labelledby="compare-title">
    <thead role="rowgroup"><tr role="row"><th role="columnheader" scope="col"><span class="visually-hidden">Feature</span></th>${five.map(([id, name]) => `<th role="columnheader" scope="col"><a href="/platforms/${id}/">${name}</a></th>`).join('')}</tr></thead>
    <tbody role="rowgroup">${[
      ['Controls made for', (id) => controls[id]],
      ...shared.map(([label, feature]) => [label, (id) => word(status(id, feature))]),
    ]
      .map(
        ([label, say]) =>
          `<tr role="row"><th role="rowheader" scope="row">${label}</th>${five
            .map(([id]) => {
              const text = say(id)
              // Five columns on a small phone have no room for the longest word.
              const shown = text.replace('Keyboard', 'Key&shy;board')
              return `<td role="cell"${strength[text] ? ` class="${strength[text]}"` : ''}>${shown}</td>`
            })
            .join('')}</tr>`,
      )
      .join('')}</tbody>
  </table>`

const hub = {
  title: 'Platforms',
  description:
    'XVP plays on the web, iPhone, iPad, Mac, Apple TV and Android. See what each player needs, what works there and how to get it. Windows and Linux are planned.',
  styles: ['/pages/platforms.css'],
  className: 'platforms',
  body: `<div class="wrap page-top">
  <h1>Platforms</h1>
  <p>Five players, three SDKs to build on and one engine inside. Windows and Linux are planned.</p>
</div>

<section class="wrap" aria-label="All platforms">
  <table class="lineup" role="table">
    <thead role="rowgroup"><tr role="row"><th role="columnheader" scope="col">Platform</th><th role="columnheader" scope="col">Runs on</th><th role="columnheader" scope="col">SDK</th><th role="columnheader" scope="col">Features that work</th><th role="columnheader" scope="col"><span class="visually-hidden">Get it</span></th></tr></thead>
    <tbody role="rowgroup">${order.map(line).join('')}</tbody>
  </table>
  <p class="share-key"><span><i></i>Without limits</span> <span><i class="some"></i>With limits${note('features', 'About the features', `We track ${featureCount} features, and checked them against the code on ${checked}. The feature table names every limit.`)}</span></p>
</section>

<section class="chapter wrap" id="compare" aria-labelledby="compare-title">
  ${head('compare', 'Compare platforms', `What people ask for most. On Windows and Linux, the Web column is yours.${note('words', 'What the words mean', '<b>Yes</b>: an app can use it today, whether XVP, the browser or the system does the work. <b>With limits</b>: for some sources, formats or devices.')}`)}
  ${comparison}
  <div class="actions"><a class="go" href="/platforms/features/">Compare all ${featureCount} features</a><a class="go" href="/benchmarks/">See the benchmarks</a></div>
</section>

<section class="chapter wrap" aria-labelledby="inside-title">
  ${head('inside', 'One engine in all of them', 'One core runs every stream, keeps time, seeks and recovers. All five platforms have the same one.')}
  ${streams(order.map(([id, name]) => ({ name, next: !kits[id] })))}
  <a class="go" href="/platforms/roadmap/">See the roadmap</a>
</section>`,
}

const wide = '(min-width: 77rem) 70rem, 91vw'
const half = '(min-width: 77rem) 41rem, (min-width: 60rem) 54vw, 91vw'

const spoken = {
  '⌘': 'Command',
  '←': 'Left arrow',
  '→': 'Right arrow',
  '↑': 'Up arrow',
  '↓': 'Down arrow',
  ',': 'Comma',
  '.': 'Period',
  '?': 'Question mark',
  '[': 'Left bracket',
  ']': 'Right bracket',
  '=': 'Equals',
}
function shortcut([all, what]) {
  const command = all[0] === '⌘'
  const label = all.map((key) => spoken[key] ?? key).join(command ? ' plus ' : ' or ')
  const caps = all
    .map((key) => `<kbd aria-hidden="true" data-key="${command ? all.join('') : key}">${key}</kbd>`)
    .join(command ? '<span aria-hidden="true">+</span>' : '<span aria-hidden="true">or</span>')
  return `<div><dt><span class="visually-hidden">${label}</span>${caps}</dt><dd>${what}</dd></div>`
}

function fileSamples(examples, other = []) {
  return `${fileIcons(new Set([...examples, ...other].map(([, symbol]) => symbol)))}
  <ul class="file-samples">${examples
    .map(
      ([end, symbol]) =>
        `<li><a href="/formats/?q=.${end}"><svg aria-hidden="true"><use href="#file-${symbol}"/></svg>.${end}</a></li>`,
    )
    .join('')}</ul>`
}

function tour(app, label, panels) {
  return `<div class="tour" data-tabs>
      <div class="segments" role="tablist" aria-label="${label}" hidden>${panels.map(([id, name]) => `<button type="button" role="tab" id="tab-${id}" aria-controls="part-${id}">${name}</button>`).join('')}</div>
      ${panels
        .map(
          ([id, , text, alt]) =>
            `<div id="part-${id}" role="tabpanel" tabindex="0" aria-labelledby="tab-${id}"><p class="lead">${text}</p>${appWindow(id, wide, alt, { app, panel: true })}</div>`,
        )
        .join('\n      ')}
    </div>`
}

/* The web player and the SDK behind it. */

const webFiles = [
  ['mkv', 'Film'],
  ['mp4', 'Play'],
  ['mov', 'Clapperboard'],
  ['webm', 'Film'],
  ['avi', 'Clapperboard'],
  ['flac', 'AudioLines'],
  ['mp3', 'Music2'],
  ['srt', 'Captions'],
]
const nativeVideo = formatTest.results
  .find(({ id }) => id === 'web')
  .players.find(({ name }) => name === 'Native video')

const webPanels = [
  [
    'playlist',
    'Playlist',
    'Drop a folder to play its files in order. Part 2 comes before Part 10.',
    'Six videos in a playlist with the current one checked.',
  ],
  [
    'subtitles',
    'Subtitles',
    'Drop a subtitle file onto a playing video, or open both together. Adjust the timing in the menu.',
    'Two subtitle files and controls for size, color, background, delay and screen readers.',
  ],
  [
    'chapters',
    'Chapters',
    'Jump to a chapter by name. The marks on the timeline show where each one starts.',
    'Six chapters with start times and a matching set of marks on the timeline.',
  ],
  [
    'speed',
    'Speed',
    'Slow a passage to quarter speed or catch up at 3×.',
    'The speed menu with 1.25× selected.',
  ],
]

const webKeys = [
  [['Space', 'K'], 'Play or pause'],
  [['←', '→'], 'Back or forward 5 seconds'],
  [['J', 'L'], 'Back or forward 10 seconds'],
  [[',', '.'], 'Previous or next frame'],
  [['↑', '↓'], 'Volume up or down'],
  [['M'], 'Mute or unmute'],
  [['C'], 'Show or hide subtitles'],
  [['F'], 'Full screen'],
  [['I'], 'Picture in Picture when available'],
  [['P', 'N'], 'Previous or next video'],
  [['O'], 'Open another file'],
  [['?'], 'Show keyboard shortcuts'],
]

const own = downloadGroups(parseRuns(readTable('downloads.csv'))).filter(
  ({ player }) => player === 'XVP',
)
const megabytes = (bytes) => (bytes / 1e6).toFixed(2) + ' MB'
const [core] = own
const heaviest = own.at(-1)
// From “Play without FFmpeg” in packages/xvp-web/docs/files.md, in Chrome on a Mac.
const light = 12
const hls = standings('web-hls', 'start')
const quickest = hls.filter(({ ours }) => !ours).toSorted((a, b) => a.value - b.value)[0]
const stream = (test) => standings(test, 'start').find(({ ours }) => ours).text
const rival = (test) =>
  standings(test, 'start')
    .filter(({ ours }) => !ours)
    .toSorted((a, b) => a.value - b.value)[0]
const seek = (name) => row('web-hls', 'seek', name).text

check('web', {
  works: [
    'Local files and bundled media',
    'HLS on demand and live',
    'M3U and PLS channel lists',
    'Matroska and WebM',
    'AVI, ASF, WMV and FLV',
    'External SRT, WebVTT and ASS',
    'Chapter list and chapter jumps',
    'Playback rate from 0.25× to 3×',
    'Queue edits, next and previous',
  ],
  planned: ['Bitstream passthrough to receivers'],
})
const web = {
  title: 'XVP for the web',
  breadcrumb: 'Web',
  description: `Play MKV, MP4, AVI and FLAC in your browser. Nothing to install or upload. Add the same player to your site with the XVP Web SDK.`,
  styles: ['/pages/platforms.css'],
  scripts: ['/platforms.js'],
  className: 'platform web',
  body: `<div class="app-overview">
  ${intro('web', 'Play MKV, MP4 and FLAC files. Nothing to install or upload.', latest.players.web)}
  <div class="wrap web-hero">
    ${browserWindow(appWindow('player', wide, 'An MKV playing on xvp.app with a timeline, volume, Picture in Picture and full screen controls.', { app: 'web', first: true }))}
  </div>
</div>

<section class="chapter wrap app-pair" id="open" aria-labelledby="open-title">
  ${head('open', 'Your files stay on your device.', 'Drop a video on xvp.app or choose a file from your phone. It plays right in the tab, without an account.', false)}
  ${webDrop(half)}
</section>

<section class="chapter wrap" id="extensions" aria-labelledby="extensions-title">
  ${head('extensions', 'Beyond MP4', 'Watch an old AVI or listen to a lossless album without converting it. If the browser needs help, XVP loads a decoder for that file.')}
  ${fileSamples(webFiles)}
  <a class="go" href="/formats/">Check a format or codec</a>
  ${formats('web', 'XVP and the built-in player in Chrome', nativeVideo)}
</section>

<section class="band" id="panel" aria-labelledby="panel-title">
  <div class="wrap">
    ${head('panel', 'While you watch', 'Open Settings to see the tracks, chapters and playback controls available for your video.')}
    ${tour('web', 'Web player settings', webPanels)}
  </div>
</section>

<section class="chapter wrap app-pair reverse" id="touch" aria-labelledby="touch-title">
  ${head('touch', 'From laptop to phone', 'Open xvp.app in Chrome, Edge, Firefox or Safari. On a touch screen, double-tap either side to skip ten seconds. Press and hold to watch at twice the speed.', false)}
  <div class="web-touch">
    ${appWindow('touch', half, 'The touch controls place pause and skip buttons in the middle of the video.', { app: 'web' })}
  </div>
</section>

<section class="chapter wrap" id="keys" aria-labelledby="keys-title">
  ${head('keys', 'Keyboard shortcuts', 'Press the question mark key while a video is open to see the shortcuts in the player.')}
  <dl class="keys">${webKeys.map(shortcut).join('')}</dl>
</section>

<section class="chapter wrap" id="accessibility" aria-labelledby="accessibility-title">
  ${head('accessibility', 'Accessibility', 'Adjust the size, color and background of subtitles. Turn on “Read by screen readers” in the Subtitles menu to hear text captions as they appear.')}
</section>

<section class="chapter wrap run" id="use" aria-labelledby="use-title">
  <div>
    <h2 id="use-title">Powered by the Web SDK</h2>
    <p class="lead">Use the same player as xvp.app on your site, or build your own controls. The SDK also plays HLS and DASH streams.</p>
    ${code(
      'JavaScript',
      `import { createPlayer } from 'xvp-web'

const player = await createPlayer(stage)
await player.open('/video.mp4')
player.play() // after a click`,
    )}
    <div class="run-bar"><button type="button" class="button" id="run" hidden>Run this code</button><p id="run-result" role="status">Here, <code>stage</code> is the element with the picture.</p></div>
  </div>
  <div class="run-stage"><div id="stage"></div>${poster('(min-width: 60rem) 628px, 92vw', 'loading="lazy" alt="The sample video, before it plays"')}</div>
</section>

<section class="chapter wrap" id="measured" aria-labelledby="measured-title">
  ${head('measured', 'Startup and download size', `Measured with an HLS stream, after every player had loaded.${note('speed', 'How we measured', `We tested ${webBuild}. Middle value of six runs in ${host('web-hls')}, with every download delayed by 40 ms and all of them limited to 50 Mbit/s. The clock starts when a loaded player opens the stream. The code is counted before compression.`)}`)}
  <div class="charts">
    ${chart('First picture of an HLS stream', hls, `${(quickest.value / hls.find(({ ours }) => ours).value).toFixed(1)} times faster than ${quickest.name}, the next one.`)}
    ${chart('Code that a page loads', standings('web-hls', 'size'), `${megabytes(core.gzip)} compressed. That is enough for ${core.files.length} of our ${files.length} test files: MP4, MKV and WebM with common codecs.`)}
  </div>
  <div class="details">${more(
    'Files, DASH and seeking',
    `<p>XVP shows the first picture of an MP4 file after ${stream('web')} and of a DASH stream after ${stream('web-dash')}. The next fastest take ${rival('web').text} (${rival('web').name}) and ${rival('web-dash').text} (${rival('web-dash').name}).</p>
    <p>A jump in a paused HLS stream takes ${seek('XVP')}, against ${seek('Video.js')} for Video.js and ${seek('hls.js')} for hls.js. We count a difference of less than 100 ms as level. See <a href="/benchmarks/#motion">seeks during playback</a> in Chrome and WebKit.</p>`,
  )}${more(
    'When a page loads more',
    `<p>The first ${megabytes(core.gzip)} hold the engine and the readers for MP4, MKV and WebM. Sound and picture decoders arrive only when a file needs them. ${files.length - light} of our ${files.length} test files need FFmpeg, which brings the total to as much as ${megabytes(heaviest.gzip)}.</p><p>An app can leave FFmpeg out and still play the other ${light}, with picture and sound.</p>`,
  )}</div>
</section>

${works('web')}

${build('web', {
  title: 'Get the Web SDK',
  text: 'Add one HTML element for the player, its controls and a subtitle track. The JavaScript example above uses the engine on its own.',
  needs: 'A bundler, or a folder on your server',
  written: 'HTML',
  sample: `<script type="module">
  import 'xvp-web/player'
</script>

<xvp-player src="/video.mp4" poster="/video.jpg">
  <track kind="subtitles" src="/video.en.vtt"
    srclang="en" label="English">
</xvp-player>`,
})}

${next('web', 'Next on the web', [
  ['Less that needs FFmpeg', 'XVP reads more formats by itself, so a page loads less.'],
  ['8K files', 'Played by XVP itself. Some browsers can already play an 8K MP4 on their own.'],
  ['Surround sound, untouched', 'The original Dolby or DTS signal, passed on to a receiver.'],
])}`,
}

/* macOS: the app itself, window by window. */

const keys = [
  [['Space', 'K'], 'Play or pause'],
  [['←', '→'], 'Back or forward 5 seconds'],
  [['J', 'L'], 'Back or forward 10 seconds'],
  [[',', '.'], 'Previous or next frame'],
  [['↑', '↓'], 'Volume up or down'],
  [['M'], 'Mute or unmute'],
  [['[', ']'], 'Slower or faster'],
  [['='], 'Return to normal speed'],
  [['C'], 'Show or hide subtitles'],
  [['F'], 'Enter or leave full screen'],
  [['⌘', 'O'], 'Open files or a folder'],
  [['⌘', 'L'], 'Open Location'],
]
// Match the Mac column in the format guide. A file can have more than one reader.
const extensions = (ids, states = 'fl') =>
  groups
    .filter(({ id }) => ids.includes(id))
    .flatMap(({ items }) =>
      items.filter(({ support }) => states.includes(support[2])).flatMap(({ ends }) => ends ?? []),
    )

const examples = [
  ['mp4', 'Play'],
  ['mkv', 'Film'],
  ['mov', 'Clapperboard'],
  ['flac', 'AudioLines'],
  ['mp3', 'Music2'],
  ['srt', 'Captions'],
  ['m3u8', 'Radio'],
  ['m3u', 'ListMusic'],
]
const audio = ['mka', 'wma', 'oga', 'ogg', 'opus', 'spx', 'ra', ...extensions(['containers-audio'])]
const containers = extensions([
  'containers-everyday',
  'containers-pro',
  'containers-raw',
  'video-everyday',
  'video-editing',
  'video-web-era',
])
const types = [
  ['Video and containers', 'Film', [...containers.filter((end) => !audio.includes(end)), 'ogm']],
  ['Audio', 'AudioLines', audio],
  [
    'Subtitles',
    'Captions',
    [...extensions(['subtitles-text', 'subtitles-broadcast', 'subtitles-legacy']), 'mpl2', 'mpsub'],
  ],
  ['Streams', 'Radio', extensions(['streams'])],
  ['Playlists', 'ListMusic', extensions(['playlists'], 'f')],
  ['Playlists by URL only', 'ListMusic', extensions(['playlists'], 'l')],
  ['Saved sessions', 'History', ['xvpsession']],
]
const endings = new Set(types.flatMap(([, , ends]) => ends))
for (const [end] of examples) assert.ok(endings.has(end), end)

const directory = types
  .map(
    ([title, symbol, ends]) =>
      `<div><dt>${title}</dt><dd><ul>${[...new Set(ends)]
        .sort()
        .map(
          (end) =>
            `<li data-extension="${end}"><svg aria-hidden="true"><use href="#file-${symbol}"/></svg>.${end}</li>`,
        )
        .join('')}</ul></dd></div>`,
  )
  .join('')

const moreOnMac = [
  [
    'PilcrowLeft',
    'Excellent RTL support',
    'Arabic subtitles keep English names, numbers and punctuation in the right place.',
  ],
  [
    'Languages',
    'Subtitle translation',
    'Pause on a line and translate it from the Subtitles menu.',
  ],
  [
    'Captions',
    'Saved subtitle timing',
    'With history on, XVP remembers the timing of each track in a local movie.',
  ],
  [
    'FolderOpen',
    'Folder playlists',
    'Drop a folder into XVP to play its videos and music, subfolders included.',
  ],
  [
    'ListVideo',
    'Saved sessions',
    'Reopen a local playlist at the exact moment you stopped watching.',
  ],
  [
    'Moon',
    'Sleep timer',
    'Pause after a set time, at the end of a chapter or when the movie ends.',
  ],
  ['Repeat', 'Adjustable loops', 'Repeat a scene and drag either end of the loop to fine-tune it.'],
  [
    'MoveHorizontal',
    'Fine scrubbing',
    'Drag above or below the timeline for finer control as you seek.',
  ],
  ['Undo2', 'Undo a jump', 'Press Option-Command-J to go back to where you were.'],
  ['Headphones', 'Audio output', 'Choose speakers or headphones for XVP in the Audio panel.'],
  [
    'Clock',
    'Time remaining',
    'Click the time on the right to switch between total duration and time left.',
  ],
  [
    'MonitorPlay',
    'Playback statistics',
    'Check the resolution, bitrate and dropped frames as you watch.',
  ],
  [
    'SlidersHorizontal',
    'Custom controls',
    'Move the playback bar and choose which buttons stay in view.',
  ],
  [
    'Link',
    'Play in XVP',
    'Select a video link in another app and open it from the Mac Services menu.',
  ],
  ['Pin', 'Float on top', 'Keep a video above your other windows at any size.'],
]

const panels = [
  [
    'chapters',
    'Chapters',
    'Browse chapters by thumbnail. Press Command-B to save a bookmark of your own.',
    'Two named bookmarks above four chapter thumbnails, with the current chapter highlighted.',
  ],
  [
    'subtitles',
    'Subtitles',
    'Search for a line of dialogue. Jump to it, play it again or sync it with the picture.',
    'The Subtitles panel shows English and Arabic tracks, separate timing controls and a field to find a line.',
  ],
  [
    'playlist',
    'Playlist',
    'Drop a folder to make a playlist. Save the session to keep your place.',
    'Four videos in the playlist, with the current one marked and controls to shuffle or repeat.',
  ],
  [
    'sound',
    'Audio',
    'Save your own equalizer presets. Adjust audio timing in 10 ms steps for local files.',
    'The Audio panel with a saved Cinema preset and ten equalizer bands.',
  ],
  [
    'picture',
    'Video',
    'Rotate a clip, mirror the image or zoom in for a closer look.',
    'The Video panel with controls for playback speed, rotation, zoom and color.',
  ],
]

for (const test of ['apple', 'apple-hls'])
  assert.ok(
    Math.round(row(test, 'start', 'XVP').value) < Math.round(row(test, 'start', 'AVPlayer').value),
    'Revisit the Mac startup comparison',
  )

const dial = `<figure class="mac-dial">
  <svg aria-hidden="true" viewBox="0 0 360 260" fill="none">
    <g stroke="currentColor">
      ${Array.from(
        { length: 51 },
        (_, i) =>
          `<path transform="rotate(${(i * 24) / 5 - 120} 180 170)" d="M180 4v${i % 5 ? 7 : 13}" stroke-width="${i % 5 ? 1 : 2}"/>`,
      ).join('')}
    </g>
    <path d="M58.76 240a140 140 0 1 1 242.48 0" stroke="var(--chart-ours)" stroke-linecap="round" stroke-width="14"/>
    <g class="needle" fill="var(--text-primary)">
      <path d="M179 11a1 1 0 0 1 2 0l8 181a9 9 0 0 1-18 0Z" stroke="var(--surface-page)" stroke-width="3" paint-order="stroke"/>
      <path d="M180 10q1 0 1 1l8 181a9 9 0 0 1-9 9Z" fill="var(--surface-page)" opacity=".22"/>
      <circle cx="180" cy="170" r="15" stroke="var(--surface-page)" stroke-width="3"/>
      <circle cx="180" cy="170" r="7" stroke="var(--surface-page)" stroke-width="2" opacity=".65"/>
    </g>
  </svg>
  <figcaption><strong>Fast</strong> from the start</figcaption>
</figure>`

check('macos', {
  works: [
    'Step forward one frame',
    'Step backward one frame',
    'Caption font, size, background and contrast',
    'Picture in Picture',
    'Ten-band EQ and presets',
    'App-selected audio output device',
    'Manual audio delay',
    'Rotation, mirroring, zoom and pan',
    'Brightness, contrast and saturation',
    'Chapter list and chapter jumps',
    'Bookmarks and persistent resume',
    'Subtitle delay',
    'Lock screen and system media commands',
  ],
  planned: ['HDR10 and HLG output validation'],
})
const macos = {
  title: 'XVP for macOS',
  breadcrumb: 'macOS',
  description: `Play videos and streams on your Mac. Search dialogue, watch with two subtitle tracks and pick up where you left off. ${latest.players.macos.detail}.`,
  styles: ['/pages/platforms.css'],
  scripts: ['/platforms.js'],
  className: 'platform macos',
  body: `<div class="app-overview">
  ${intro('macos', 'Play files and streams on a Mac with Apple silicon and macOS 15 or later.', macDownload)}
  <div class="wrap mac-hero">
    ${appWindow('player', wide, 'A skier on a snowy slope, with playback controls and two bookmarks along the timeline.', { first: true })}
  </div>
</div>

<section class="chapter wrap app-pair" id="windows" aria-labelledby="windows-title">
  ${head('windows', 'Pick up where you left off', 'Preview a video in Recents and see how much is left. Open a private window to watch without saving your history.', false)}
  ${appWindow('welcome', half, 'Four recent videos with preview images, progress bars and time remaining.')}
</section>

<section class="chapter wrap app-pair reverse" id="open" aria-labelledby="open-title">
  ${head('open', 'Drop in your subtitles', 'Drag a subtitle file onto a video as it plays. If both files share a name and a folder, XVP pairs them automatically.', false)}
  <div class="mac-drop">
    ${appWindow('drop', half, 'A dotted outline marks the drop area for subtitles.')}
    <img src="/macos/beacon.avif" draggable="false" alt="" width="1280" height="720" loading="lazy">
    <svg aria-hidden="true" viewBox="0 0 64 80"><use href="#file-paper" fill="#102e2a"/><use href="#file-Captions"/></svg>
  </div>
</section>

<section class="band" id="panel" aria-labelledby="panel-title">
  <div class="wrap">
    ${head('panel', 'One panel, five views', 'Find a scene, fine-tune the sound or choose what plays next. Your video stays the same size.')}
    ${tour('macos', 'Parts of the panel', panels)}
  </div>
</section>

<section class="chapter wrap app-pair" id="pip" aria-labelledby="pip-title">
  ${head('pip', 'Picture in Picture', 'Keep watching while you take notes. Your subtitles come along, even in two languages.', false)}
  <div class="mac-pip">
    ${appWindow('inline', half, 'The main player shows the Return to Window button.')}
    ${appWindow('pip', '(min-width: 60rem) 18rem, 40vw', 'The floating player shows two subtitle tracks while the main window offers a way back.')}
  </div>
</section>

<section class="chapter wrap app-pair reverse" id="languages" aria-labelledby="languages-title">
  ${head('languages', 'One video, two languages', 'Read the original dialogue and its translation together. Sync each track separately.', false)}
  ${appWindow('dialogue', half, 'Arabic at the top and English at the bottom, each on a translucent dark background.')}
</section>

<section class="chapter wrap app-pair" id="timeline" aria-labelledby="timeline-title">
  ${head('timeline', 'Down to the frame', 'Step through a shot one frame at a time. On supported local videos, click the elapsed time to see the frame number.', false)}
  ${appWindow('frames', half, 'The timeline shows frame 900 of 2,018 in place of elapsed time and duration.')}
</section>

<section class="chapter wrap app-pair reverse" id="music" aria-labelledby="music-title">
  ${head('music', 'Keep your music close', 'Skip a track or scrub to your favorite part in the floating Mini&nbsp;Player. You can also control playback from the menu bar.', false)}
  <div class="mac-music">
    ${appWindow('music', half, 'The music player shows the cover art, title, artist and timeline.')}
    ${appWindow('mini', '(min-width: 30rem) 22.75rem, 80vw', 'The same track in the Mini Player, with cover art and playback controls.')}
  </div>
</section>

<section class="chapter wrap app-pair" id="finder" aria-labelledby="finder-title">
  ${head('finder', 'Quick Look in Finder', 'Select an MKV file and press Space. Play it silently or scrub to a scene without adding the video to Recents.', false)}
  ${appWindow('finder', half, 'The Quick Look preview of Waterfall.mkv with a play button and timeline.')}
</section>

<section class="chapter wrap" id="trackpad" aria-labelledby="trackpad-title">
  ${head('trackpad', 'Trackpad gestures', 'Swipe left or right with two fingers to seek. Feel a tap as you reach a chapter or bookmark.')}
  <ul class="gestures">
    <li><h3>Resize and zoom</h3><p>Pinch to resize the window or zoom in on the video in full screen.</p></li>
    <li><h3>Fast-forward</h3><p>Hold the forward button to play faster. Release to return to your previous speed.</p></li>
    <li><h3>Largest size</h3><p>Double-tap with two fingers to make the window as large as the screen. Do it again for its normal size.</p></li>
  </ul>
</section>

<section class="chapter wrap" id="more" aria-labelledby="more-title">
  ${head('more', 'Video tools', 'Pause to copy text from a frame or share a still image.')}
  <div class="mac-utilities">
    <figure>${appWindow('address', '(min-width: 48rem) 30rem, 91vw', 'The Open Location window accepts a stream address or a file URL.')}<figcaption><b>Open Location.</b> Press Command-L and paste an HLS, DASH or Smooth Streaming URL.</figcaption></figure>
    <figure>${appWindow('inspector', '(min-width: 48rem) 20rem, 76vw', 'Inspector shows video and audio formats, playback statistics and memory use.')}<figcaption><b>Inspector.</b> See dropped frames or check the last minute of network and buffer activity for a stream.</figcaption></figure>
  </div>
</section>

<section class="chapter wrap" id="extensions" aria-labelledby="extensions-title">
  ${head('extensions', 'Supported file types', 'Select a file type to check which codecs XVP can play.')}
  ${fileSamples(examples, types)}
  ${more(
    `All ${endings.size} extensions`,
    `<dl class="mac-extensions">${directory}</dl>
    <p>If a file is missing from a folder playlist, open it with Command-O. Add .txt and .xml subtitles in the Subtitles panel. TTML support covers text, timing and basic styles.</p>
    <a class="go" href="/formats/">Check a format or codec</a>`,
    { wide: true },
  )}
</section>

<section class="chapter wrap" id="use" aria-labelledby="use-title">
  ${head('use', 'Keyboard shortcuts', 'Change shortcuts and skip intervals in Settings. See the full list in Help › Keyboard Shortcuts.')}
  <dl class="keys">${keys.map(shortcut).join('')}</dl>
</section>

<section class="chapter wrap" id="accessibility" aria-labelledby="accessibility-title">
  ${head('accessibility', 'Accessibility', 'XVP follows your Mac’s settings for captions, contrast and motion.')}
  ${moves([
    [
      'VoiceOver',
      'Hear elapsed and total time as you move along the timeline, or how far you are behind a live stream.',
    ],
    [
      'Switch Control',
      'Controls stay visible when Switch Control or VoiceOver is on, giving you time to make a selection.',
    ],
    [
      'Caption style',
      'Use your Mac’s caption style or set the size, color and position in the Subtitles panel.',
    ],
    [
      'Contrast and transparency',
      'Turn on Increase Contrast or Reduce Transparency for a solid background behind the panel controls.',
    ],
    [
      'Reduce Motion',
      'Limit animations when opening the panel, revealing controls or dropping files.',
    ],
  ])}
</section>

<section class="chapter wrap" id="extras" aria-labelledby="extras-title">
  <div class="chapter-head"><h2 id="extras-title">And there’s more</h2></div>
  <ul class="gestures" role="list">
    ${moreOnMac.map(([symbol, title, text]) => `<li>${icon(symbol)}<h3>${title}</h3><p>${text}</p></li>`).join('')}
  </ul>
  <a class="go" href="/platforms/features/?platform=macos">See every macOS feature</a>
</section>

<section class="chapter wrap mac-install" id="install" aria-labelledby="install-title">
  <div>
    <h2 id="install-title">Install with Homebrew</h2>
    <a class="go" href="${releases}/latest">Release notes</a>
  </div>
  ${code('Terminal', latest.players.macos.brew)}
</section>

<section class="chapter wrap" id="measured" aria-labelledby="measured-title">
  <div class="mac-performance">
    <div class="chapter-head">
      <h2 id="measured-title">Powered by the XVP SDK</h2>
      <p>In our tests, XVP showed the first frame sooner than AVPlayer for both local files and HLS streams.${note('speed', 'How we measured', `Median time to the first frame over six runs on ${host('apple')}. Each player opened the same H.264 file in a new process. We used XVP Apple 0.3.1. For HLS, we used a 50 Mbps connection with 40 ms added per request. The libVLC 3.0.24 size includes all plugins.`)}</p>
    </div>
    ${dial}
  </div>
  <div class="charts">
    ${chart('Time to first frame for a local file', standings('apple', 'start'))}
    ${chart('Time to first frame over HLS', standings('apple-hls', 'start'))}
    ${chart('Memory during local playback', standings('apple', 'memory'))}
    ${chart(
      'Added app size',
      standings('apple', 'size').map((one) =>
        one.value ? one : { ...one, text: 'Part of macOS' },
      ),
    )}
  </div>
  ${formats('macos', 'Files played with video and audio')}
  <a class="go" href="/benchmarks/#bench-apple">Explore the benchmarks</a>
</section>

${build('macos', {
  title: 'Build with the Apple SDK',
  text: 'Add <code>PlayerView</code> to a SwiftUI app or build custom controls with <code>Player</code>. One package supports Mac, iPhone, iPad and Apple TV.',
  needs: 'Swift 6.2, macOS 15, Apple silicon',
  sample: `import SwiftUI
import XVP

struct PlayerWindow: View {
    let video: URL
    @State private var player = Player()

    var body: some View {
        PlayerView(player)
            .task { try? await player.open(video, autoplay: true) }
    }
}`,
})}

${works('macos')}

${next('macos', 'Next on macOS', [
  ['HDR playback', 'Verify HDR10 and HLG output on compatible displays.'],
  [
    'A smaller SDK option',
    'Play common formats with XVP’s file readers and Apple’s decoders, without bundling FFmpeg.',
  ],
])}`,
}

/* iOS: the picture comes along. */

check('ios', {
  works: [
    'Picture in Picture',
    'AirPlay and Google Cast controls',
    'Step forward one frame',
    'Step backward one frame',
    'A–B section repeat',
    'Rotation, mirroring, zoom and pan',
    'Simultaneous subtitle tracks',
    'Ten-band EQ and presets',
    'Background audio and playback restoration',
  ],
  planned: ['HDR10 and HLG output validation'],
})
const extra = (id) => tested[id].ours.played - tested[id].best.played
const unmeasured = (what) =>
  `We have not measured speed on ${what} yet. <a href="/platforms/macos/#measured">On the Mac</a>, the same SDK starts streams sooner than AVPlayer.`
const ios = {
  title: 'XVP for iOS',
  breadcrumb: 'iOS',
  description: `A video player for iPhone and iPad with Picture in Picture, background audio and controls made for touch. It opens ${extra('ios')} test files that AVPlayer does not. ${latest.players.ios.detail}.`,
  styles: ['/pages/platforms.css'],
  className: 'platform ios',
  body: `${inDevelopment('ios', 'iPhone and iPad with iOS 18 or later', 'Xcode')}

<div class="wrap sizes">
  <figure>${screen('pocket', 'A phone on its side. The video fills it.')}<figcaption>Full screen</figcaption></figure>
  <figure>${screen('phone', 'An upright phone. The controls sit below the video.')}<figcaption>Upright</figcaption></figure>
  <figure>${screen('corner', 'The same phone with a chat open. The video plays on in the corner.')}<figcaption>Picture in Picture</figcaption></figure>
</div>

<section class="chapter wrap" id="use" aria-labelledby="use-title">
  ${head('use', 'Touch controls', 'The timeline and the menus sit at the lower edge, where a thumb reaches them. With VoiceOver, a swipe moves the timeline.')}
  ${moves([
    ['Drag the timeline', 'See where you would land. Let go, and the video jumps once.'],
    ['Skip', 'Ten seconds back or forward. Several taps add up.'],
    ['Pinch', 'Fill the whole screen, or see the whole picture again.'],
    ['Open the menu', 'Subtitles, sound, quality, chapters and speed are in one place.'],
    ['Bring your subtitles', 'Add a file, and it is on the picture at once.'],
    ['Choose where to listen', 'Headphones, a speaker or a TV.'],
    ['Come back later', 'A video goes on where you stopped.'],
  ])}
  ${viewReleases}
</section>

<section class="chapter wrap" id="measured" aria-labelledby="measured-title">
  ${head('measured', `${extra('ios')} more files than AVPlayer`, `AVPlayer opened ${tested.ios.best.played} of our ${files.length} test files on iOS. XVP reads each of them itself, also Matroska, WebM, AVI and WMV.${note('formats', 'How we tested', 'A file counts only when picture and sound were right in every run. This ran in the iPhone 17e simulator with iOS 27.3. A phone has other decoders, so AVPlayer can do better or worse there.')}`)}
  ${formats('ios', 'Test files that play in the iOS simulator')}
  <p class="aside">${unmeasured('an iPhone')}</p>
</section>

${build('ios', {
  title: 'Add it to your app',
  text: 'One Swift package for iPhone, iPad, the Mac and Apple TV. Keep our controls or draw your own.',
  needs: 'Swift 6.2, iOS 18',
  sample: `import SwiftUI
import XVP

struct MovieView: View {
    let url: URL
    @State private var player = Player()

    var body: some View {
        PlayerView(player)
            .task {
                // For the lock screen and Control Center
                player.nowPlaying = NowPlaying(title: "Launch day")
                try? await player.open(url, autoplay: true)
            }
    }
}`,
})}

${works('ios')}

${next('ios', 'Next on iOS', [
  ['HDR, proven', 'HDR10 and HLG, checked on the screen.'],
  [
    'Every picture over AirPlay',
    'Today, AVPlayer has to play a video to send its picture to a TV.',
  ],
  ['A package without FFmpeg', 'A smaller download for apps that need the common formats only.'],
])}`,
}

/* tvOS: the remote. */

// From packages/xvp-apple/Sources/XVP/RemoteScan.swift: thirty seconds from the
// fourth quick press, one minute from the eighth.
const presses = Array.from({ length: 12 }, (_, at) => (at < 3 ? 10 : at < 7 ? 30 : 60))
const reach = presses.reduce((sum, seconds) => sum + seconds)
const plain = presses.length * 10
const minutes = (seconds) =>
  `${Math.floor(seconds / 60)} min${seconds % 60 ? ` ${seconds % 60} s` : ''}`
const track = (list) =>
  `<span class="presses" aria-hidden="true" style="--share:${list.reduce((a, b) => a + b) / reach}">${list.map((seconds) => `<i style="--seconds:${seconds}" data-step="${seconds}"></i>`).join('')}</span>`

check('tvos', {
  works: [
    'TV focus and directional navigation',
    'Display refresh matching',
    'Chapter list and chapter jumps',
  ],
  planned: ['AirPlay and Google Cast controls', 'HDR10 and HLG output validation'],
})
const tvos = {
  title: 'XVP for tvOS',
  breadcrumb: 'tvOS',
  description: `A video player for Apple TV that is made for the remote. Quick presses take longer steps, and twelve of them cross ${minutes(reach)}. ${latest.players.tvos.detail}.`,
  styles: ['/pages/platforms.css'],
  className: 'platform tvos',
  body: `${inDevelopment('tvos', 'Apple TV with tvOS 18 or later', 'Xcode')}

<div class="wrap theater">${screen('tv', 'A television that plays a video')}</div>

<section class="chapter wrap" id="use" aria-labelledby="use-title">
  ${head('use', 'Longer jumps with each press', `One press moves ten seconds. Keep pressing and the steps grow, first to thirty seconds and then to a minute. Stop or turn around, and they are small again.${note('scan', 'When the steps grow', 'The fourth quick press jumps 30 seconds in anything longer than 5 minutes. The eighth jumps a minute in anything longer than 10. Quick means less than 0.4 seconds apart. For your own timeline, the SDK has the same steps as a small type, which can also start with 5, 15 or 30 seconds.')}`)}
  <figure class="distance">
    <div class="ours"><span>12 quick presses</span>${track(presses)}<b>${minutes(reach)}</b></div>
    <div><span>12 slow presses</span>${track(presses.map(() => 10))}<b>${minutes(plain)}</b></div>
    <figcaption>Each block is one press, as wide as the time it jumps.</figcaption>
  </figure>
  ${moves([
    ['Left or right', 'Skips, even while the controls are hidden.'],
    ['Play/Pause', 'Works at any moment, with or without the controls.'],
    ['Down', 'Goes to the menu with subtitles, sound, quality, chapters and speed.'],
    ['Back', 'Takes the controls away first, and leaves the video with the next press.'],
  ])}
  ${viewReleases}
</section>

<section class="chapter wrap" aria-labelledby="match-title">
  ${head('match', 'The screen follows the video', 'XVP can tell Apple TV the frame rate and the format of a video. If Match Content is on and the television can do it, the screen then changes to them for as long as the video lasts.')}
</section>

<section class="chapter wrap" id="measured" aria-labelledby="measured-title">
  ${head('measured', `${extra('tvos')} more files than AVPlayer`, `AVPlayer opened ${tested.tvos.best.played} of our ${files.length} test files on tvOS. XVP reads each of them itself.`)}
  ${formats('tvos', 'Test files that play in the Apple TV simulator')}
  <p class="aside">${unmeasured('an Apple TV')}</p>
</section>

${build('tvos', {
  title: 'Add it to your app',
  text: 'The Swift package for iPhone and the Mac also builds for Apple TV. The view comes with the controls for the remote.',
  needs: 'Swift 6.2, tvOS 18',
  sample: `import SwiftUI
import XVP

struct TheaterView: View {
    let video: URL
    @State private var player = Player()

    var body: some View {
        PlayerView(player)
            .matchesDisplayMode()
            .ignoresSafeArea()
            .task { try? await player.open(video, autoplay: true) }
    }
}`,
})}

${works('tvos')}

${next('tvos', 'Next on tvOS', [
  ['HDR, proven', 'HDR10 and HLG, checked on the screen.'],
  ['Picture in Picture for every video', 'Today, AVPlayer has to play the video.'],
  ['A package without FFmpeg', 'A smaller app that plays the common formats.'],
])}`,
}

/* Android: one app for phone and TV, and who decodes what. */

/** Names of formats. The build stops when somebody else does the work on Android. */
const by = (doers, kind, wanted) => {
  const all = groups.filter((group) => group.kind === kind).flatMap(({ items }) => items)
  for (const name of wanted) {
    const found = all.find((one) => one.name === name || one.short === name)
    assert.ok(found && doers.includes(found.by[2]), `${doers} on Android does not have “${name}”`)
  }
  // A name such as MPEG-TS stays on one line.
  return wanted.map((name) => name.replaceAll('-', '-&NoBreak;')).join(', ')
}
const inside = ['xvp-rust', 'either']
const hands = [
  [
    'Your device',
    'It decodes what it was built for, through Android’s MediaCodec. If one of its decoders fails, XVP tries the next.',
    [
      ['Video', by(['system'], 'video', ['H.264', 'H.265', 'AV1', 'VP9', 'VP8', 'H.263'])],
      ['Sound', by(['system'], 'audio', ['AAC', 'MP3', 'Opus', 'Vorbis', 'AMR-NB', 'AMR-WB'])],
    ],
  ],
  [
    'XVP',
    'It opens the file and decodes what many devices leave out. All of it is written in Rust.',
    [
      [
        'Files',
        by(inside, 'container', ['MP4', 'MOV', 'MKV', 'WebM', 'AVI', 'MPEG-TS', 'FLV', 'Ogg']),
      ],
      ['Video', by(inside, 'video', ['MPEG-4', 'MPEG-2', 'MPEG-1', 'MJPEG'])],
      ['Sound', by(inside, 'audio', ['AC-3', 'E-AC-3', 'FLAC', 'ALAC', 'PCM', 'MP2'])],
    ],
  ],
  [
    'The FFmpeg add-on',
    'For apps that need rare formats. It is one more line in the build file, and the player finds it by itself.',
    [
      ['Files', by(['addon'], 'container', ['WMV', 'MXF', 'RM'])],
      ['Video', by(['addon'], 'video', ['VC-1', 'ProRes', 'DNx', 'Theora', 'H.266'])],
      ['Sound', by(['addon'], 'audio', ['DTS', 'TrueHD', 'WMA', 'WavPack'])],
    ],
  ],
]
const spec = (rows) =>
  `<dl class="spec">${rows.map(([what, text]) => `<div><dt>${what}</dt><dd>${text}</dd></div>`).join('')}</dl>`

check('android', {
  works: [
    'Picture in Picture',
    'Background audio and playback restoration',
    'Audio focus and interruption handling',
    'Pause on audio route loss',
    'Reconnect after stalls or disconnects',
    'Bookmarks and persistent resume',
    'TV focus and directional navigation',
    'Lock screen and system media commands',
  ],
  planned: [
    'Commercial DRM and license renewal',
    'AirPlay and Google Cast controls',
    'HDR10 and HLG output validation',
  ],
})
const { artifacts, size } = kit('android')
const android = {
  title: 'XVP for Android',
  breadcrumb: 'Android',
  description: `A video player for Android phones, tablets and TVs, and a Kotlin SDK with Compose controls. It plays files, streams and radio with one engine. ${latest.players.android.detail}.`,
  styles: ['/pages/platforms.css'],
  className: 'platform android',
  body: `${inDevelopment('android', '64-&NoBreak;bit devices on Android 8 or later', 'Android Studio')}

<div class="wrap sizes">
  <figure>${screen('tv', 'A television that plays a video')}<figcaption>On the TV</figcaption></figure>
  <figure>${screen('phone', 'An upright phone. The controls sit below the video.')}<figcaption>In your hand</figcaption></figure>
  <figure>${screen('corner', 'The same phone with a chat open. The video plays on in the corner.')}<figcaption>In a small window</figcaption></figure>
</div>

<section class="chapter wrap" id="use" aria-labelledby="use-title">
  ${head('use', 'Turn the phone while it plays', 'The video fills the screen and goes on. The audio track and the subtitles stay as they were.')}
  ${moves([
    [
      'Go Home',
      'The video goes on in a small window. If you only want to listen, let the sound play on without it.',
    ],
    ['Take a call', 'XVP waits, and goes on when you hang up.'],
    ['Unplug your headphones', 'The video pauses, and waits for you.'],
    [
      'Ride through a tunnel',
      'XVP waits for the network and connects again by itself. A video goes on where it was. A live stream goes on live.',
    ],
    ['Open it from another app', 'Tap a video or share a link, and choose XVP.'],
    [
      'Come back tomorrow',
      'What you watched last is on the first screen, and goes on where you stopped.',
    ],
    [
      'Sit down at the TV',
      'The remote does everything. The TV needs a 64-&NoBreak;bit system, and many still have a 32-&NoBreak;bit one.',
    ],
  ])}
  ${viewReleases}
</section>

<section class="chapter wrap" id="decoders" aria-labelledby="decoders-title">
  ${head('decoders', 'Who decodes what', 'Android devices differ in what they can decode. XVP uses the decoders it finds and fills the gaps with its own.')}
  <div class="wall">${hands
    .map(([title, text, rows]) => `<section><h3>${title}</h3><p>${text}</p>${spec(rows)}</section>`)
    .join('')}</div>
  <a class="go" href="/formats/">See every format</a>
</section>

<section class="chapter wrap" id="measured" aria-labelledby="measured-title">
  ${head('measured', 'Not measured on a phone yet', 'So far, XVP for Android has run in Google’s emulator, on Android 8, 11 and 17. That shows what works. It says nothing about the speed of a phone or how long its battery lasts, so we print no numbers for them.')}
  ${tested.android ? formats('android', 'Test files that play in the emulator, without the FFmpeg add-on') : '<a class="go" href="/benchmarks/">See what we have measured</a>'}
</section>

${build('android', {
  title: 'Add it to your app',
  text: 'One composable is a whole player, with a timeline, subtitles, qualities and languages. The same player is there as a view for XML layouts.',
  needs: 'Android 8, ARM64 or x86-64, compileSdk 35',
  sample: `@Composable
fun MovieScreen(address: String) {
    // It plays on when the phone turns.
    val player = retainXvpPlayer(
        Media(address, title = "Launch day"),
        playing = true,
    )

    VideoPlayer(player, Modifier.fillMaxSize())
}`,
})}

<section class="chapter wrap" id="artifacts" aria-labelledby="artifacts-title">
  ${head('artifacts', 'Take what you need', `The SDK adds ${size} to an app for each type of processor. With an app bundle, a device downloads only its own.`)}
  ${moves(artifacts.map(([name, text]) => [`<code>${name}</code>`, text]))}
  <a class="go" href="/docs/android/#media3">Coming from ExoPlayer</a>
</section>

${works('android')}

${next('android', 'Next on Android', [
  ['Protected video', 'Streams with Widevine, for services that need it.'],
  ['Google Cast', 'Send the video from your phone to a TV.'],
  ['HDR, proven', 'HDR10 and HLG, checked on the screen of a real device.'],
])}`,
}

/* Windows: the order of the work. */

const windows = {
  title: 'XVP for Windows',
  breadcrumb: 'Windows',
  description:
    'A native XVP player for Windows is planned. See what comes first, and play local files on Windows today with the web player.',
  styles: ['/pages/platforms.css'],
  className: 'platform windows',
  body: `${intro('windows', 'A native Windows app is planned. For now, watch in your browser.', latest.players.web)}

<section class="wrap" id="next" aria-labelledby="next-title">
  <h2 id="next-title" class="visually-hidden">What comes first</h2>
  <ol class="steps">
    <li><strong>A picture</strong><span>on the display, at the moment it is due.</span></li>
    <li><strong>A sound</strong><span>and its clock, which the picture follows.</span></li>
    <li><strong>One file</strong><span>from your disk, from the first second to the last.</span></li>
  </ol>
  <p class="aside">Everything else builds on these three. We do not give a date. Reliability, smaller apps and Android come before Windows in <a href="/platforms/roadmap/">the order of our work</a>.</p>
</section>

<section class="chapter wrap duo" id="today" aria-labelledby="today-title">
  ${screen('laptop', 'A browser that plays a video')}
  <div>
    <h2 id="today-title">Watch in a browser today</h2>
    <p class="lead">Drop a video on the web player and it plays. There is nothing to install, and the file does not leave your PC. ${counts.web.works} of ${featureCount} features work there.</p>
    <a class="go" href="/platforms/web/">See XVP for the web</a>
  </div>
</section>`,
}

/* Linux: the engine is there, for anyone to run. */

const linux = {
  title: 'XVP for Linux',
  breadcrumb: 'Linux',
  description:
    'A native XVP player for Linux is planned. The engine already runs on Linux, and you can test it yourself. Until the player is here, use the web player.',
  styles: ['/pages/platforms.css'],
  className: 'platform linux',
  body: `${intro('linux', 'The engine runs on Linux. A native player is planned.', latest.players.web)}

<section class="wrap run" aria-labelledby="try-title">
  <div>
    <h2 id="try-title">Run the engine’s tests</h2>
    <p class="lead">These lines hand the engine thousands of damaged playlists, subtitles and videos. It has to read each one or refuse it. A crash or a hang fails the test.</p>
    <p class="lead">On ${number(1500)} random sessions, the engine made the same decisions on Linux, Windows and macOS.</p>
    <a class="go" href="${github}">See the source</a>
  </div>
  ${code('Terminal', `git clone "${github}"\ncd xvp\ncargo test -p xvp-core`)}
</section>

<section class="chapter wrap" id="next" aria-labelledby="next-title">
  ${head('next', 'What comes first', 'The display, the audio clock and one file, in this order. Then the package. We have not chosen the distributions yet, so tell us yours.')}
  ${moves([
    [
      'Your distribution',
      `Say what you use, and how you like to install a player. <a href="${github}/issues">Open an issue</a>`,
    ],
    [
      'No date',
      'Reliability, smaller apps and Android come first in <a href="/platforms/roadmap/">the order of our work</a>.',
    ],
  ])}
</section>

<section class="chapter wrap duo" id="today" aria-labelledby="today-title">
  ${screen('laptop', 'A browser that plays a video')}
  <div>
    <h2 id="today-title">Watch in a browser today</h2>
    <p class="lead">The web player opens files in your browser, with ${counts.web.works} of ${featureCount} features. Your files stay on your machine.</p>
    <a class="go" href="/platforms/web/">See XVP for the web</a>
  </div>
</section>`,
}

export default {
  platforms: hub,
  'platforms/web': web,
  'platforms/macos': macos,
  'platforms/ios': ios,
  'platforms/tvos': tvos,
  'platforms/android': android,
  'platforms/windows': windows,
  'platforms/linux': linux,
}
