// Every container, codec, subtitle and stream that XVP knows. data/formats.json was
// made from the build recipes and the code. The test results are the benchmark's own.
import { strict as assert } from 'node:assert'
import { readFileSync } from 'node:fs'
import { latest } from '../data/releases.mjs'
import { formatTest, untested } from '../formats.mjs'
import { getButton, list, more, note } from '../lib/ui.mjs'

const { groups } = JSON.parse(
  readFileSync(new URL('../data/formats.json', import.meta.url), 'utf8'),
)
const { files, results } = formatTest

/** Who does the work, as the tables name it. */
const doers = {
  browser: 'Browser',
  system: 'System',
  'xvp-rust': 'XVP',
  // On Android, some devices decode it and XVP does it for the others.
  either: 'System or XVP',
  ffmpeg: 'FFmpeg',
  // On Android, FFmpeg is one more dependency.
  addon: 'FFmpeg add-on',
  dav1d: 'dav1d',
  avm: 'AVM',
  uavs3d: 'uavs3d',
  libopenmpt: 'libopenmpt',
  libgme: 'Game Music Emu',
  tinysoundfont: 'TinySoundFont',
  libass: 'libass',
  gateway: 'Gateway',
  webrtc: 'WebKit',
}
const states = { f: 'works', l: 'limited', p: 'planned' }
const words = { works: 'Works', limited: 'Works with limits', planned: 'Planned' }

const kinds = [
  { id: 'container', title: 'Files', noun: 'file type', verb: 'reads' },
  { id: 'video', title: 'Video', noun: 'video codec', verb: 'decodes' },
  { id: 'audio', title: 'Sound', noun: 'sound codec', verb: 'decodes' },
  { id: 'subtitle', title: 'Subtitles', noun: 'subtitle format', verb: 'reads' },
  { id: 'stream', title: 'Streaming', noun: 'protocol and playlist', verb: 'runs' },
].map((kind) => ({ ...kind, groups: groups.filter((group) => group.kind === kind.id) }))

const slug = (text) =>
  text
    .toLowerCase()
    .replace(/[μ]/g, 'mu')
    .replaceAll('+', '-plus')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')

// The test names a few things its own way.
const alias = { 'ASF (WMV)': 'WMV', 'WMA 2': 'WMA' }
const column = { container: 0, video: 1, audio: 2 }
const matched = new Set()
function testsOf(item, kind) {
  if (!item.tested) return []
  const names = [item.name, item.short, ...(item.also ?? [])]
  const found = files.filter(([, row]) =>
    names.includes(alias[row[column[kind]]] ?? row[column[kind]]),
  )
  assert(found.length, `No test file for ${item.name}`)
  for (const [, row] of found) matched.add(kind + row[column[kind]])
  return found
}

const seen = new Set()
const items = kinds.flatMap((kind) =>
  kind.groups.flatMap((group) =>
    group.items.map((item) => {
      let id = `${kind.id}-${slug(item.short ?? item.name)}`
      if (seen.has(id)) id = `${kind.id}-${slug(item.name)}`
      assert(!seen.has(id), `Two formats share ${id}`)
      seen.add(id)
      const [web, ios, macos, tvos, android] = item.support
      return {
        ...item,
        id,
        kind,
        group: group.id,
        tests: testsOf(item, kind.id),
        everywhere: !item.support.includes('p'),
        here: { web, apple: [ios, macos, tvos].sort().at(0), android },
      }
    }),
  ),
)
for (const [, row] of files)
  for (const [kind, at] of Object.entries(column))
    assert(matched.has(kind + row[at]), `The test has ${row[at]}, which data/formats.json lacks`)

const plural = (count, noun) => `${count} ${noun}${count === 1 ? '' : 's'}`

const cell = (state, by, extra = '') => {
  const name = states[state]
  return `<td data-state="${name}"${by ? ` data-by="${doers[by]}"` : ''}><span class="state ${name}">${name === 'planned' ? 'Planned' : `<span class="visually-hidden">${words[name]}: </span>${doers[by]}${extra}`}</span></td>`
}
const row = (item) => {
  const { id, name, short, also = [], ends = [], here, by, except, note: remark, tests } = item
  const other = except
    ? Object.entries(except)
        .map(([where, doer]) => `, ${where}: ${doers[doer]}`)
        .join('')
    : ''
  const [web, apple, android] = by
  return `<tr id="${id}"${also.length ? ` data-also="${also.join('|').replaceAll('"', '&quot;')}"` : ''}${ends.length ? ` data-ends="${ends.join(' ')}"` : ''}${short ? ` data-short="${short}"` : ''}${item.then ? ` data-then="${doers[item.then]}"` : ''} data-tier="${item.tier}"${except ? ` data-except="${Object.entries(except).map(([where, doer]) => `${where}:${doers[doer]}`)}"` : ''}><th scope="row"><b>${name}</b>${
    ends.length
      ? `<span class="ends">${ends
          .slice(0, 5)
          .map((end) => '.' + end)
          .join(' ')}</span>`
      : ''
  }${remark ? `<span class="remark">${remark}</span>` : ''}</th>${cell(here.web, web)}${cell(here.apple, apple, other)}${cell(here.android, android)}<td${tests.length ? ` data-tests="${tests.map(([, parts]) => parts.join('|')).join(';')}"` : ''}>${tests.length ? plural(tests.length, 'file') : ''}</td></tr>`
}

const table = (kind) =>
  kind.groups
    .map(
      (group) => `<h4 id="${group.id}">${group.title}</h4>
  <div class="table-frame" tabindex="0" role="region" aria-labelledby="${group.id}"><table class="table catalog" data-kind="${kind.id}">
    <thead><tr><th scope="col">Format</th><th scope="col">Web</th><th scope="col">iOS, macOS, tvOS</th><th scope="col">Android</th><th scope="col">In our test</th></tr></thead>
    <tbody>${items
      .filter((item) => item.group === group.id)
      .map(row)
      .join('')}</tbody>
  </table></div>`,
    )
    .join('\n')

// Files go by their endings, because that is what people see.
const shown = ({ kind, name, short, ends }) =>
  kind.id === 'container' && ends ? '.' + ends[0] : (short ?? name)
const wall = (all, size = '') => {
  const names = new Map(all.toReversed().map((item) => [shown(item), item]))
  return `<ul class="wall${size ? ' ' + size : ''}">${[...names]
    .toReversed()
    .map(
      ([label, { id, name }]) =>
        `<li><a href="#${id}"${label === name ? '' : ` title="${name}"`}>${label}</a></li>`,
    )
    .join('')}</ul>`
}

const block = (kind) => {
  const all = items.filter((item) => item.kind.id === kind.id)
  const everywhere = all.filter((item) => item.everywhere)
  const tested = everywhere.filter(({ tests }) => tests.length)
  const built = everywhere.filter(({ tests }) => !tests.length)
  // Subtitles and streams were no part of the file test, so the everyday ones lead.
  const daily = tested.length
    ? []
    : built.filter(({ tier, group }) => tier !== 'rare' && group !== 'playlists')
  const waiting = all.filter((item) => !item.everywhere && item.here.apple !== 'p')
  const web = all.filter(({ here }) => here.apple === 'p' && here.android === 'p')
  const android = all.filter(({ here }) => here.apple === 'p' && here.android !== 'p')
  const added = everywhere.filter(({ by }) => by[2] === 'addon')
  const part = (label, some, size) =>
    some.length ? `<div><p class="tier">${label}</p>${wall(some, size)}</div>` : ''
  const counts = [
    `${everywhere.length} on all five platforms${added.length ? `, ${added.length} of them on Android with the FFmpeg <span class="whole">add-on</span>` : ''}.`,
    waiting.length && `${waiting.length} on all but Android.`,
    android.length &&
      `${list(android.map(({ name }) => name))} ${android.length === 1 ? 'is' : 'are'} on the web and Android.`,
    web.length === 1
      ? `${web[0].name} is on the web for now.`
      : web.length && `${web.length} more are on the web for now.`,
  ]
  return `<section class="kind" id="${kind.id}" aria-labelledby="${kind.id}-title">
  <div class="kind-head"><h3 id="${kind.id}-title">${kind.title}</h3>
  <p>${counts.filter(Boolean).join(' ')}</p></div>
  <div class="tiers">
    ${part('Played in our test', tested, 'large')}
    ${part('On all five', daily, 'large')}
    ${part(
      tested.length
        ? 'Also on all five'
        : kind.id === 'stream'
          ? 'Playlists, on all five'
          : 'Older formats, on all five',
      built.filter((item) => !daily.includes(item)),
    )}
    ${part('Planned for Android', waiting)}
    ${part('On the web and Android', android)}
  </div>
  ${more(`All ${all.length}, and what ${kind.verb} each`, table(kind), { wide: true })}
</section>`
}

// ---- The test ----
const on = (id, name) =>
  results.find((one) => one.id === id).players.find((one) => one.name === name)
assert.deepEqual(on('ios', 'AVPlayer').outcomes, on('tvos', 'AVPlayer').outcomes)
const android = !untested.includes('android')
// XVP has one column for all platforms where it did the same.
const ours = [...Map.groupBy(results, ({ id }) => on(id, 'XVP').outcomes.join()).values()].map(
  (places) => ({
    ...on(places[0].id, 'XVP'),
    ours: true,
    where:
      places.length === 5
        ? 'All five'
        : places.length === 4 && !places.some(({ id }) => id === 'android')
          ? 'All but Android'
          : list(places.map(({ name }) => name)),
  }),
)
const whole = ours.length === 1 && ours[0].played === files.length
const players = [
  ...ours,
  { name: 'Browser', where: 'Web', ...on('web', 'Native video'), label: 'Browser' },
  { name: 'Shaka Player', where: 'Web', ...on('web', 'Shaka Player') },
  { name: 'Video.js', where: 'Web', ...on('web', 'Video.js') },
  { name: 'AVPlayer', where: 'macOS', ...on('macos', 'AVPlayer') },
  { name: 'AVPlayer', where: 'iOS, tvOS', ...on('ios', 'AVPlayer') },
  ...(android ? [{ name: 'ExoPlayer', where: 'Android', ...on('android', 'ExoPlayer') }] : []),
].map((one) => ({ ...one, name: one.label ?? one.name }))
const marks = {
  Both: ['works', 'Picture and sound'],
  'Picture only': ['limited', 'Picture only'],
  'Sound only': ['limited', 'Sound only'],
  Neither: ['none', 'Does not play'],
}
const test = `<div class="table-frame" tabindex="0" role="region" aria-label="Which player plays which file"><table class="table test">
  <thead><tr><th scope="col">File</th>${players.map(({ name, where, ours: own }) => `<th scope="col"${own ? ' class="ours"' : ''}>${name}<span>${where}</span></th>`).join('')}</tr></thead>
  <tbody>${files
    .map(
      ([, [container, video, audio]], at) =>
        `<tr><th scope="row">${container}<span>${video}, ${audio}</span></th>${players
          .map(({ outcomes, ours: own }) => {
            const [state, text] = marks[outcomes[at]]
            const short = state === 'limited' ? text.replace(' only', '') : ''
            return `<td${own ? ' class="ours"' : ''}><span class="state ${state}"><span class="visually-hidden">${text}</span>${short ? `<span aria-hidden="true">${short}</span>` : ''}</span></td>`
          })
          .join('')}</tr>`,
    )
    .join('')}</tbody>
  <tfoot><tr><th scope="row">Played in full</th>${players.map(({ played, ours: own }) => `<td${own ? ' class="ours"' : ''}>${played}<span class="visually-hidden"> of ${files.length}</span></td>`).join('')}</tr></tfoot>
</table></div>`

const tries = ['.mkv', '.wmv', 'HEVC', 'DTS', 'ProRes', 'HLS']

const page = {
  title: 'Formats',
  description:
    'Look up a file ending or a codec and see where XVP plays it and what decodes it: containers, video, sound, subtitles and streaming on the web, iOS, macOS, tvOS and Android.',
  styles: ['/pages/formats.css'],
  scripts: ['/matrix.js'],
  className: 'formats-page',
  body: `<div class="page-top wrap">
  <h1>Formats</h1>
  <p>Look up a file ending or a codec. See where it plays, and what decodes it.</p>
  <form class="lookup" role="search" data-lookup data-files="${files.length}" data-tested="${android ? 'on all five platforms' : 'on the web, iOS, macOS and tvOS'}">
    <input class="field large" type="search" name="q" aria-label="File ending or format" placeholder="Try .mkv or HEVC" autocomplete="off" autocapitalize="off" spellcheck="false" enterkeyhint="search">
    <p class="tries">${tries.map((one) => `<a href="?q=${encodeURIComponent(one)}">${one}</a>`).join(' ')}</p>
    <p class="visually-hidden" role="status"></p>
    <div class="answer" hidden></div>
  </form>
</div>

<section class="wrap" aria-labelledby="wall-title">
  <div class="chapter-head split">
    <h2 id="wall-title">All formats</h2>
    <p>What was in our test files played ${android ? 'on all five platforms' : 'on the web, iOS, macOS and tvOS'}, with picture and sound. ${android ? 'The rest is supported too, but not yet tested on each of them.' : 'The rest is supported too, but not yet tested on each of them. On Android, this test is still to come.'}</p>
  </div>
  ${kinds.map(block).join('\n')}
</section>

<section class="chapter wrap" aria-labelledby="ways-title">
  <div class="chapter-head split">
    <h2 id="ways-title">Three ways to decode</h2>
    <p>XVP takes the best one for your file. If it fails, the next one takes over.</p>
  </div>
  <ol class="rows pairs">
    <li><h3>Your device</h3><p>The decoders of the browser or the system, often in hardware.</p></li>
    <li><h3>XVP’s own</h3><p>Decoders we wrote ourselves. On the web they play AC-3, <span class="whole">E-AC-3</span> and <span class="whole">MPEG-4 Part 2</span>, and on Android also <span class="whole">MPEG-1</span>, <span class="whole">MPEG-2</span>, Motion JPEG, FLAC, Apple Lossless and more.</p></li>
    <li><h3>FFmpeg</h3><p>For everything else. On the web, it loads only when a file needs it. On Android, it is an <span class="whole">add-on</span>, one more dependency for apps that need rare formats.</p></li>
  </ol>
</section>

<section class="chapter wrap" aria-labelledby="test-title">
  <div class="chapter-head split">
    <h2 id="test-title">${whole ? `All ${files.length} test files played` : `${files.length} test files`}</h2>
    <p>Each row is one file, of the kinds that people meet most. The other columns are players you could use instead.${note('test', 'How we tested', `Every player opened every file three times, and a file counts only when picture and sound were right each time. ${android ? 'iOS and tvOS ran in a simulator and Android in an emulator' : 'iOS and tvOS ran in a simulator'}, not on devices. We chose the files ourselves.`)}${android ? '' : ' We have not run this test with the Android SDK yet.'}</p>
  </div>
  ${test}
  <p class="key"><span class="state works">Picture and sound</span> <span class="state limited">One of the two</span> <span class="state none">Does not play</span></p>
  <a class="go" href="/benchmarks/#formats-title">See every run and the method</a>
</section>

<section class="chapter wrap" aria-labelledby="know-title">
  <div class="chapter-head"><h2 id="know-title">Good to know</h2></div>
  <dl class="facts">
    <div><dt>Android</dt><dd>The SDK has no FFmpeg in it, and neither has our app. WMV, MXF, ProRes, DTS and other rare formats need the <span class="whole">add-on</span>. <a href="/docs/android/#formats">Add it to your app</a>.</dd></div>
    <div><dt>The web</dt><dd>The web player can load a second, larger set of decoders for rare files. The apps do not have that set yet, so those formats are listed as planned there.</dd></div>
    <div><dt>AV2</dt><dd>Plays on the web at standard definition. At 720p, expect it to drop frames on most computers.</dd></div>
    <div><dt>HDR</dt><dd>The browser, the system and the screen decide together. <a href="/platforms/features/?q=HDR">HDR on each platform</a>.</dd></div>
    <div><dt>Protected video</dt><dd>The license comes from your service, and not every platform has it yet. <a href="/platforms/features/?q=DRM">DRM on each platform</a>.</dd></div>
  </dl>
</section>

<section class="chapter wrap" aria-labelledby="own-title">
  <div class="chapter-head split">
    <h2 id="own-title">Try your own file</h2>
    <p>Open it in the web player. It stays on your device, and nothing is uploaded.</p>
  </div>
  ${getButton(latest.players.web)}
</section>`,
}

export default { formats: page }
