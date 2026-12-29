// The benchmark page. First every result in one view, then one section for each question,
// then how it was measured. All numbers, verdicts and headlines come from the runs in src/,
// so a new recording changes the page by itself.
import {
  metrics,
  motion,
  motionRuns,
  playbackRuns,
  rounds,
  setups,
  webBuild,
} from '../benchmark.mjs'
import { downloadGroups } from '../downloads.mjs'
import { formatResults, formatRounds, formatRuns, formatTest, untested } from '../formats.mjs'
import { github } from '../lib/layout.mjs'
import { code } from '../lib/code.mjs'
import { escape, list, more, note, number } from '../lib/ui.mjs'
import { networkStandings, readNetwork } from '../network.mjs'
import { parseRuns, readTable, times } from '../results.mjs'
import { interval, median } from '../../../lab/compare/report.mjs'

const words = ['no', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten']
const count = (value) => words[value] ?? number(value)
const capital = (text) =>
  /^(macOS|iOS|tvOS)/.test(text) ? text : text[0].toUpperCase() + text.slice(1)
const megabytes = (bytes) => (bytes / 1e6).toFixed(2) + ' MB'

/* What was tested where. `short` is for a narrow screen. */
const places = {
  web: { name: 'Web file', short: 'File', at: 'with a web file' },
  'web-hls': { name: 'Web HLS', short: 'HLS', at: 'with web HLS' },
  'web-dash': { name: 'Web DASH', short: 'DASH', at: 'with web DASH' },
  apple: { name: 'macOS file', short: 'Mac', at: 'with a file on macOS' },
  'apple-hls': { name: 'macOS HLS', short: 'Mac HLS', at: 'with HLS on macOS' },
}
const web = Object.keys(places).filter((id) => id.startsWith('web'))
const mac = Object.keys(places).filter((id) => id.startsWith('apple'))
/* Results that a headline can name together. */
const scopes = [
  ['', Object.keys(places)],
  [' on the web', web],
  [' in streams', ['web-hls', 'web-dash', 'apple-hls']],
  [' in web streams', ['web-hls', 'web-dash']],
  [' on macOS', mac],
  ...['web', 'apple', 'apple-hls'].map((id) => [' ' + places[id].at, [id]]),
]

const warmUp =
  'While it gets ready, XVP starts the browser’s video decoder with one built-in picture. That saves time in this test, and an app that creates the player early saves it too.'
const link =
  'The test server adds 40 ms to every request and limits all of them together to 50 Mbps.'
const questions = {
  start: {
    name: 'First picture',
    topic: 'at startup',
    title: 'measured',
    prefix: 'bench',
    text: 'We opened a video and timed its first picture, with each player loaded and ready.',
    wins: 'was faster',
    counts: '100 ms',
    more: 'faster to the first picture than',
    less: 'slower to the first picture than',
    notes: {
      web: `The clip is opened from memory. ${warmUp}`,
      'web-hls': `One 1080p quality in segments of 0.8 seconds. ${link} ${warmUp}`,
      'web-dash': `One 1080p quality in segments of 0.8 seconds. ${link} ${warmUp}`,
      apple: 'A local file, from the start of a new process. We did not measure iOS or tvOS.',
      'apple-hls': `From the start of a new process. One 1080p quality in segments of 0.8 seconds. ${link}`,
    },
  },
  seek: {
    name: 'Seeking',
    topic: 'on seeking',
    prefix: 'seek',
    text: 'We jumped to four places in a paused video and timed each until the right picture was there. We also tested <a href="#motion">seeking during playback</a> in XVP.',
    wins: 'was faster',
    counts: '100 ms',
    more: 'faster to the right picture than',
    less: 'slower to the right picture than',
    notes: {
      web: 'The clip is in memory. A run counts with the middle of its four jumps.',
      'web-hls': `Most jumps land where nothing is downloaded yet, so the time includes the network. ${link}`,
      'web-dash': `Most jumps land where nothing is downloaded yet, so the time includes the network. ${link}`,
      apple: 'A local file. A run counts with the middle of its four jumps.',
      'apple-hls': `AVPlayer keeps more of what it has loaded and is faster on the two jumps back. XVP is faster on the two jumps ahead, to what is not there yet. A run counts with the middle of all four. ${link}`,
    },
  },
  memory: {
    name: 'Memory',
    topic: 'on memory',
    prefix: 'memory',
    text: 'After the last jump, we read how much memory the player and everything around it use.',
    wins: 'used less',
    counts: '10%',
    notes: {
      web: 'The memory of all of Chrome’s page processes. The browser itself is most of it.',
      'web-hls': 'The memory of all of Chrome’s page processes. The browser itself is most of it.',
      'web-dash': 'The memory of all of Chrome’s page processes. The browser itself is most of it.',
      apple: 'The memory of the process, with the small program that ran the test.',
      'apple-hls': 'The memory of the process, with the small program that ran the test.',
    },
  },
  size: {
    name: 'Code size',
    topic: 'on code size',
    prefix: 'size',
    text: 'XVP brings its own file readers and its own streaming engine, and they take room.',
    notes: {
      web: 'All scripts and WebAssembly that the page loads for this video, before compression.',
      'web-hls':
        'All scripts and WebAssembly that the page loads for this video, before compression.',
      'web-dash':
        'All scripts and WebAssembly that the page loads for this video, before compression.',
      apple:
        'What each player adds to an app. AVPlayer is part of macOS. libVLC is counted with all of its plugins, and with fewer it is smaller.',
      'apple-hls': 'What each player adds to an app. AVPlayer is part of macOS.',
    },
  },
}
const metric = (id) => metrics.find((one) => one.id === id)
/* Below 100 ms a decimal, or two times that are alike could look different. */
const shown = ({ id, show }) =>
  id === 'start' || id === 'seek'
    ? (value) => (value < 100 ? value.toFixed(1) + ' ms' : show(value))
    : show

/* Level because nobody could notice the difference, or only because the runs do not tell. */
const uneven = ({ verdict, sure, alike }) => verdict === 'tie' && !sure && !alike

/* One outcome for each question and setup, with XVP against the best other player. */
function outcomes(id) {
  return setups.map((setup) => {
    const outcome = setup.outcomes.find((one) => one.id === id)
    const { ours, best } = outcome
    const unclear = uneven(best)
    const wins = ours.pairs.filter(([, value], round) => value < best.pairs[round][1]).length
    return { ...outcome, show: shown(outcome), setup, verdict: best.verdict, unclear, wins }
  })
}

const order = ['better', 'tie', 'worse']
const verdicts = { better: 'Ahead', tie: 'Level', worse: 'Behind' }
/** The verdict that most deserves the headline, and for which setups it holds. */
function headline(topic, all) {
  const holds = (verdict) =>
    scopes.find(([, ids]) =>
      ids.every((id) => all.some((one) => one.setup.id === id && one.verdict === verdict)),
    )
  const verdict = ['better', 'worse', 'tie'].find((one) => holds(one))
  return { verdict, text: `${verdicts[verdict]} ${topic}${holds(verdict)[0]}` }
}

/* A chart: a bar for the middle of the runs and a thin line for each run. It starts at
   zero. The table below it has every number. */
function ticks(most) {
  const rough = most / 4
  const power = 10 ** Math.floor(Math.log10(rough))
  const step = [1, 2, 2.5, 5, 10].map((one) => one * power).find((one) => one >= rough)
  return Array.from({ length: Math.floor(most / step) + 1 }, (_, index) => index * step)
}
const short = (id, value) => {
  if (!value) return '0'
  if (id === 'finished') return String(value)
  if (id === 'start' || id === 'seek')
    return value < 1000 ? +value.toFixed(2) + ' ms' : value / 1000 + ' s'
  return +(value / 1e6).toFixed(2) + ' MB'
}
/** "186 to 221 ms": the unit once, if both have the same. */
const span = (show, low, high) => {
  const b = show(high)
  // Both ends with the same precision.
  const a = b.includes('.') ? show(low) : show(low).replace(/[\d.]+/, Math.round)
  return `${a.split(' ')[1] === b.split(' ')[1] ? a.split(' ')[0] : a} to ${b}`
}
function plot(rows, id, show, { most, descending } = {}) {
  most ??= Math.max(...rows.flatMap(({ value, runs = [] }) => [value, ...runs]))
  const at = (value) => (value / most).toFixed(4)
  return `<div class="plot">
    <div class="grid" aria-hidden="true">${ticks(most)
      .map((value) => `<span style="--at:${at(value)}">${short(id, value)}</span>`)
      .join('')}</div>
    <ol>${rows
      .toSorted((a, b) => (a.value - b.value) * (descending ? -1 : 1))
      .map(({ name, detail, value, runs = [], ours, text = show(value) }) => {
        const range = runs.length
          ? `<small>${span(show, Math.min(...runs), Math.max(...runs))}</small>`
          : ''
        return `<li${ours ? ' class="ours"' : ''} style="--at:${at(value)};--end:${at(Math.max(value, ...runs))}"><span class="name">${name}${detail ? `<small>${detail}</small>` : ''}</span><span class="track"><i aria-hidden="true"></i>${runs.map((run) => `<b aria-hidden="true" style="--at:${at(run)}"></b>`).join('')}<span class="value">${text}${range}</span></span></li>`
      })
      .join('')}</ol>
  </div>`
}

/** A player's name inside a sentence. */
const inside = (name) => (name === 'Native video' ? 'native video' : name)

/** The result as one large phrase, with the sentence that finishes it. */
function finding(id, { ours, best, against, show, verdict, unclear, wins }) {
  const { more: fast, less: slow, wins: won, counts } = questions[id]
  const among = 'the best of the others'
  const [low, high] = [ours.median, best.median].toSorted((a, b) => a - b)
  const smaller = ours.median < best.median
  if (id === 'size') {
    if (best.median)
      return [
        times(high / low),
        `${smaller ? 'less code than' : 'the code of'} ${inside(best.name)}, the smallest of the others.`,
      ]
    const rest = against.filter((one) => one.median).toSorted((a, b) => a.median - b.median)
    return [
      show(ours.median),
      best.name === 'AVPlayer'
        ? 'on top of the system, where AVPlayer is built in.'
        : 'on top of the browser, whose own player adds nothing.',
      rest.length &&
        `${list(rest.map(({ name, median: size }) => `${inside(name)} adds ${show(size)}`))}.`,
    ]
  }
  const rule = `XVP ${won} in ${wins} of ${rounds} runs.${verdict === 'tie' ? ` A difference counts from ${counts}.` : ''}`
  if (unclear)
    return [
      show(ours.median),
      `against ${show(best.median)} for ${inside(best.name)}. The runs vary too much to tell.`,
      rule,
    ]
  if (verdict === 'tie')
    return [
      show(ours.median),
      `level with ${inside(best.name)} at ${show(best.median)}, ${among}.`,
      rule,
    ]
  if (id === 'memory')
    return [
      Math.round(100 * Math.abs(1 - ours.median / best.median)) + '%',
      `${smaller ? 'less' : 'more'} memory than ${inside(best.name)}, ${among}.`,
      rule,
    ]
  return [times(high / low), `${smaller ? fast : slow} ${inside(best.name)}, ${among}.`, rule]
}

const anchor = (id, setup) => `${questions[id].prefix}-${setup}`

const layout = ([large, text, rule], chart, attributes = '', after = '') =>
  `<div class="finding"${attributes}>
  <div class="outcome"><p><strong>${large}</strong> <span>${text}</span></p>${rule ? `<p class="rule">${rule}</p>` : ''}</div>
  ${chart}
  ${after}
</div>`

function panel(id, outcome) {
  const { setup, show } = outcome
  const runs = id !== 'size'
  const rows = setup.results.map(({ name, values }) => ({
    name,
    ours: name === 'XVP',
    value: median(values[id]),
    runs: runs ? values[id] : [],
    text: median(values[id]) ? undefined : 'Built in',
  }))
  const about = `${questions[id].name}, ${places[setup.id].name}`
  return layout(
    finding(id, outcome),
    `<figure>
    <figcaption><strong>${places[setup.id].name}</strong> ${capital(setup.host).replace(/^macOS (\S+) on (.+)$/, 'On $2 with macOS $1')}. ${{ memory: 'Less', size: 'Smaller' }[id] ?? 'Shorter'} is better.${note(anchor(id, setup.id), about, questions[id].notes[setup.id])}</figcaption>
    ${plot(rows, id, show)}
    ${runs ? `<p class="legend">A bar is the middle of ${count(rounds)} runs. Each thin line is one run.</p>` : ''}
  </figure>`,
    ` id="${anchor(id, setup.id)}" data-setup="${setup.id}"`,
  )
}

const frame = (label, table) =>
  `<div class="numbers" role="region" aria-label="${escape(label)}" tabindex="0">${table}</div>`

/** Every number behind the charts of one question. */
function numbers(id) {
  const runs = id !== 'size'
  const { title } = metric(id)
  const show = shown(metric(id))
  const plain = (value) =>
    id === 'memory' ? (value / 1e6).toFixed(1) : value.toFixed(value < 100 ? 1 : 0)
  const head = [
    'Player',
    runs ? 'Middle' : 'Size',
    ...(runs ? ['Fastest to slowest', 'Each run'] : []),
    'Against XVP',
    'XVP is',
  ]
  if (id === 'memory') head[2] = 'Least to most'
  const body = outcomes(id).map(({ setup, ours, against }) => {
    const lines = setup.results.map(({ name, values }) => {
      const value = median(values[id])
      const [low, high] = interval(values[id]) ?? []
      const other = against.find((one) => one.name === name)
      const cells = [
        value ? show(value) : 'Built in',
        ...(runs ? [span(show, low, high), values[id].map(plain).join(', ')] : []),
        other && value ? (value / ours.median).toFixed(2) + '×' : '',
        other ? (uneven(other) ? 'Too uneven to tell' : verdicts[other.verdict]) : '',
      ]
      return `<tr${other ? '' : ' class="ours"'}><th scope="row">${name}</th>${cells.map((cell) => `<td>${cell}</td>`).join('')}</tr>`
    })
    return `<tbody><tr class="group"><th scope="rowgroup" colspan="${head.length}">${places[setup.id].name}</th></tr>${lines.join('')}</tbody>`
  })
  return frame(
    `${title}: every number`,
    `<table class="figures"><thead><tr>${head.map((name) => `<th scope="col">${name}</th>`).join('')}</tr></thead>${body.join('')}</table>`,
  )
}

/* How much code crosses the network for each kind of file, after compression. */
function downloads() {
  const text = readTable('downloads.csv')
  if (!text) return ''
  const groups = downloadGroups(parseRuns(text))
  const [core, ...rest] = groups.filter(({ player }) => player === 'XVP')
  const rivals = groups.filter(({ player, gzip }) => player !== 'XVP' && gzip)
  const parts = {
    ffmpeg: 'FFmpeg',
    'sound-worker': 'sound decoder',
    'picture-worker': 'picture decoder',
    reader: 'file reader',
  }
  const extra = (own) => {
    const found = Object.keys(parts).filter((name) => own.some((part) => part.startsWith(name)))
    // FFmpeg brings the reader along.
    return found
      .filter((name) => name !== 'reader' || !found.includes('ffmpeg'))
      .map((name) => ' + ' + parts[name])
      .join('')
  }
  const files = (all) => `${all.length} ${all.length === 1 ? 'file' : 'files'}`
  const rows = [
    ...rivals.map(({ player, gzip }) => ({ name: player, value: gzip })),
    { name: 'XVP', detail: files(core.files), value: core.gzip, ours: true },
    ...rest.map((group) => ({
      name: 'XVP' + extra(group.parts),
      detail: files(group.files),
      value: group.gzip,
      ours: true,
    })),
  ]
  const loads = rivals
    .toSorted((a, b) => b.gzip - a.gzip)
    .map(({ player, gzip }) => `${player} loads ${megabytes(gzip)}`)
  return `<div class="downloads">
  <h3 id="downloads-title">What a page downloads</h3>
  ${layout(
    [
      megabytes(core.gzip),
      `is what XVP loads for the files that most sites play. ${list(loads)}.`,
      'More arrives only when a file needs it.',
    ],
    `<figure>
    <figcaption><strong>On the web</strong> After compression with gzip, for the ${formatTest.files.length} files of the format test. Smaller is better.${note('downloads', 'How we counted downloads', 'We opened each file once in a new browser and added up every script and WebAssembly file that the page asked for. The browser’s own player needs none.')}</figcaption>
    ${plot(rows, 'size', megabytes)}
  </figure>`,
  )}
  ${more(
    'Which files need what',
    `<ul class="needs">${[core, ...rest]
      .map(
        ({ files: names, gzip, parts: own }) =>
          `<li><strong>${megabytes(gzip)}</strong><div><p>${capital(list(names))}.</p><p class="parts">${own.map((part) => `<code>${part}</code>`).join(' ')}</p></div></li>`,
      )
      .join('')}</ul>`,
    { wide: true },
  )}
</div>`
}

function question(id) {
  const { name, topic, text, title = `${id}-title` } = questions[id]
  const all = outcomes(id)
  const { verdict, text: head } = headline(topic, all)
  return {
    id,
    verdict,
    html: `<section class="chapter wrap" data-question="${id}" aria-labelledby="${title}">
  <div class="chapter-head split">
    <h2 id="${title}">${head}</h2>
    <p>${text}</p>
  </div>
  ${all.map((outcome) => panel(id, outcome)).join('')}
  <div class="details">${more(`${name}: every number`, numbers(id), { wide: true })}</div>
  ${id === 'size' ? downloads() : ''}
</section>`,
  }
}
const sections = Object.keys(questions)
  .map(question)
  .toSorted((a, b) => order.indexOf(a.verdict) - order.indexOf(b.verdict))

const picker = `<div class="setup" role="group" aria-labelledby="setup-title"><div class="wrap">
  <p id="setup-title">Setup</p>
  <div class="segments">${setups
    .map(({ id }, index) => {
      const { name, short: brief } = places[id]
      const full = `<span class="wide">${name}</span><span class="narrow">${brief}</span>`
      return `<label><input type="radio" name="setup" value="${id}"${index ? '' : ' checked'}>${full}</label>`
    })
    .join('')}</div>
</div></div>`

/* Formats: every file as one column, the same one for every player. */
const { files, containers, results } = formatTest
const kinds = { Both: 'both', 'Picture only': 'picture', 'Sound only': 'sound', Neither: 'none' }
const formatPlaces = {
  web: 'Web',
  macos: 'macOS',
  ios: 'iOS Simulator',
  tvos: 'tvOS Simulator',
  android: 'Android emulator',
}
const ending = (file) => file.split('.').pop().toUpperCase().replace('WEBM', 'WebM')
const marks = (row) => row.map((one) => `<i class="${kinds[one]}"></i>`).join('')
const isOurs = ({ name }) => name.startsWith('XVP')
const android = !untested.includes('android')

/** What the other players did with one file, in words. */
function trouble(index) {
  const said = {
    'Picture only': 'Picture without sound',
    'Sound only': 'Sound without picture',
    Neither: 'Does not play',
  }
  const found = Object.keys(said).map((outcome) => {
    const names = results.flatMap(({ id, players }) =>
      players
        .filter((one) => !isOurs(one) && one.outcomes[index] === outcome)
        .map(({ name }) =>
          id === 'web' || id === 'android' ? name : `${name} on ${formatPlaces[id].split(' ')[0]}`,
        ),
    )
    return names.length ? `${said[outcome]}: ${list(names)}.` : ''
  })
  return found.filter(Boolean).join(' ') || 'Every player plays it.'
}
const titles = files.map(([file, [, video, audio]]) => `${ending(file)} with ${video} and ${audio}`)
const said = files.map((_, index) => [titles[index], trouble(index)])
// Start with the first file that XVP plays and no other player on the web does.
const first = Math.max(
  0,
  files.findIndex((_, index) =>
    results[0].players.every((one) => isOurs(one) || one.outcomes[index] !== 'Both'),
  ),
)

// The row is right below the one of XVP, and the marks need the room.
const below = (name) =>
  name.replace(/^XVP (?=without)/, '<span class="visually-hidden">XVP </span>')

function formats() {
  const ours = results.map(({ players }) => players[0].played)
  const all = ours.every((played) => played === files.length)
  const best = formatResults.toSorted((a, b) => b.theirs - a.theirs)[0]
  const verdict = formatResults.every((one) => one.verdict === 'better')
    ? 'better'
    : formatResults.some((one) => one.verdict === 'worse')
      ? 'worse'
      : 'tie'
  const groups = []
  for (const [file] of files) {
    if (groups.at(-1)?.name === ending(file)) groups.at(-1).size++
    else groups.push({ name: ending(file), size: 1 })
  }
  const chart = `<figure class="played" style="--files:${files.length}" data-files="${escape(JSON.stringify(said))}">
    <figcaption>The top half of a mark is the picture, the lower half the sound.${note('marks', 'How we tested formats', `A file counts only when picture and sound were right in all ${count(formatRounds)} runs. ${android ? 'iOS, tvOS and Android ran in Apple’s simulators and Google’s emulator' : 'iOS and tvOS ran in Apple’s simulators'}, not on devices.`)}</figcaption>
    <div class="matrix">
      <p class="containers" aria-hidden="true">${groups.map(({ name, size }) => `<span style="--size:${size}"${size > 1 ? '' : ' class="single"'}>${name}</span>`).join('')}</p>
      ${results
        .map(
          ({ id, players }) => `<div class="place"><h3>${formatPlaces[id]}</h3>
      <ul>${players
        .map(
          (one) =>
            `<li${isOurs(one) ? ' class="ours"' : ''}><span>${below(one.name)}</span><span class="cells" aria-hidden="true">${marks(one.outcomes)}</span><strong>${one.played}<span class="visually-hidden"> of ${files.length}</span></strong></li>`,
        )
        .join('')}</ul></div>`,
        )
        .join('')}
      <i class="cursor" style="--file:${first}" aria-hidden="true" hidden></i>
    </div>
    <div class="scrub" hidden>
      <input type="range" min="1" max="${files.length}" value="${first + 1}" aria-label="File">
    </div>
  </figure>`
  const columns = results.flatMap(({ id, players }) => players.map((player) => ({ id, ...player })))
  const table = `<table class="figures files">
    <thead><tr><th scope="col" rowspan="2">File</th>${results.map(({ id, players }) => `<th scope="colgroup" colspan="${players.length}">${formatPlaces[id]}</th>`).join('')}</tr>
    <tr>${columns.map(({ name }) => `<th scope="col">${name}</th>`).join('')}</tr></thead>
    <tbody>${files
      .map(
        (_, index) =>
          `<tr><th scope="row">${titles[index]}</th>${columns.map((one) => `<td data-result="${one.outcomes[index]}"${isOurs(one) ? ' class="ours"' : ''}><i class="${kinds[one.outcomes[index]]}" aria-hidden="true"></i><span class="visually-hidden">${one.outcomes[index]}</span></td>`).join('')}</tr>`,
      )
      .join('')}</tbody>
    <tfoot><tr><th scope="row">Files with picture and sound</th>${columns.map((one) => `<td>${one.played}</td>`).join('')}</tr></tfoot>
  </table>`
  return `<section class="chapter wrap" aria-labelledby="formats-title">
  <div class="chapter-head split">
    <h2 id="formats-title">${verdicts[verdict]} on formats</h2>
    <p>We played ${files.length} short files in ${containers} containers, the kinds that people commonly meet, and checked what came out of each player.${android ? '' : ' We have not run this test with the Android SDK yet.'}</p>
  </div>
  ${layout(
    [
      all ? `${files.length} of ${files.length}` : `${Math.min(...ours)} to ${Math.max(...ours)}`,
      `${all ? '' : `of ${files.length} `}files played with picture and sound, ${all ? `in all ${count(ours.length)} places` : 'depending on the platform'}. The best of the others is ${best.other} on ${/^Android|^Web/.test(best.label) ? 'the ' + best.label.replace('Web', 'web') : best.label}, with ${best.theirs}.`,
    ],
    chart,
    '',
    `<p class="file" hidden><strong>${titles[first]}</strong> <span>${said[first][1]}</span></p>`,
  )}
  <div class="details">${more('Formats: every file and every player', frame('Formats: every file', table), { wide: true })}</div>
</section>`
}

/* Streams under network trouble. While nobody has recorded them, readNetwork() returns
   nothing and the page says nothing. The rules are in lab/compare/METHOD.md. */
const conditions = {
  steady: 'Everything works',
  slow: 'Slow all the time',
  changing: 'Speed goes up and down',
  collapse: 'Almost gone for 15 seconds',
  errors: 'One in ten requests fails',
  cut: 'One in ten downloads breaks off',
  silent: 'One in twenty requests gets no answer',
  outage: 'Servers down for 8 seconds',
  backup: 'First server down for good',
  missing: 'Two seconds are missing',
  broken: 'Two seconds are damaged',
}
const seconds = (value) =>
  value === Infinity ? 'Never' : (value / 1000).toFixed(value < 9950 ? 1 : 0) + ' s'
const views = {
  finished: ['Reaches the end', (value) => String(value)],
  waiting: ['Waiting', seconds],
  seen: ['Video seen', (value) => +(value / 10).toFixed(1) + '%'],
  first: ['First picture', seconds],
  height: ['Picture height', (value) => `${Math.round(value)} lines`],
}

function networkPart() {
  const found = readNetwork()
  if (!found) return { html: '', glance: '', data: [] }
  const { about, results: tests } = found
  const formatsHere = [...new Set(tests.map(({ format }) => format))]
  const score = (all) =>
    Object.fromEntries(
      order.map((verdict) => [verdict, all.reduce((sum, one) => sum + one[verdict], 0)]),
    )
  const standings = formatsHere.map((format) => networkStandings(found, format))
  const total = score(standings.flatMap((one) => Object.values(one)))
  const played = tests.flatMap(({ players }) => players)
  const sessions = played.reduce((sum, one) => sum + one.sessions, 0)
  const each = Math.max(...played.map((one) => one.sessions))
  const preview =
    about.madeUp || about.trial
      ? '<p class="preview" role="note">Preview: these numbers do not count.</p>'
      : ''
  const ends = formatsHere.map((format) => {
    const name = format.toUpperCase()
    const own = Map.groupBy(
      tests.filter((one) => one.format === format).flatMap(({ players }) => players),
      ({ player }) => player,
    )
    const rows = [...own].map(([player, all]) => {
      const finished = all.reduce((sum, one) => sum + one.finished, 0)
      const of = all.reduce((sum, one) => sum + one.sessions, 0)
      return {
        name: player,
        ours: player === 'XVP',
        value: finished,
        of,
        text: `${finished} of ${of}`,
      }
    })
    const share = ({ value, of }) => Math.floor((100 * value) / of) + '%'
    const [ours, best] = [
      rows.find((one) => one.ours),
      rows.filter((one) => !one.ours).toSorted((a, b) => b.value - a.value)[0],
    ]
    return layout(
      [
        share(ours),
        `of ${name} sessions reached the end of the video. The best of the others is ${best.name}, with ${share(best)}.`,
      ],
      `<figure><figcaption><strong>${name}</strong> Sessions that reached the end, in all conditions together. Longer is better.</figcaption>${plot(rows, 'finished', String, { most: ours.of, descending: true })}</figure>`,
    )
  })
  const verdictTable = `<table class="figures"><thead><tr><th scope="col">Question</th>${formatsHere.map((format) => order.map((verdict) => `<th scope="col">${format.toUpperCase()} ${verdicts[verdict].toLowerCase()}</th>`).join('')).join('')}</tr></thead><tbody>${Object.entries(
    views,
  )
    .map(
      ([id, [name]]) =>
        `<tr><th scope="row">${name}</th>${standings.map((one) => order.map((verdict) => `<td>${one[id][verdict]}</td>`).join('')).join('')}</tr>`,
    )
    .join('')}</tbody></table>`
  const everything = formatsHere
    .map((format) => {
      const bodies = Object.keys(conditions).flatMap((condition) =>
        tests
          .filter((one) => one.format === format && one.condition === condition)
          .map(({ players }) => {
            const lines = players.map(({ player, sessions: of, finished, measures }) => {
              const cells = Object.entries(views).map(([id, [, show]]) => {
                const { median: middle, ours } = measures[id]
                const value = id === 'finished' ? `${finished} of ${of}` : show(middle)
                return `<td>${value}${ours ? ` <small>${verdicts[ours.verdict].toLowerCase()}</small>` : ''}</td>`
              })
              return `<tr${player === 'XVP' ? ' class="ours"' : ''}><th scope="row">${player}</th>${cells.join('')}</tr>`
            })
            return `<tbody><tr class="group"><th scope="rowgroup" colspan="6">${format.toUpperCase()}, ${conditions[condition].toLowerCase()}</th></tr>${lines.join('')}</tbody>`
          }),
      )
      return bodies.join('')
    })
    .join('')
  const { machine } = about
  return {
    glance: `<p class="trouble"><a href="#network-title">When the network fails</a> <span><strong>${total.better}</strong> ahead</span> <span><strong>${total.tie}</strong> level</span> <span><strong>${total.worse}</strong> behind</span></p>`,
    data: [
      ['network.csv', `${number(sessions)} sessions`, 'Streams under network trouble'],
      ['network.json', 'Versions', 'Digests, versions and the load of the computer'],
      ['network-method.txt', 'Method', 'Written before the first measurement'],
    ],
    html: `<section class="chapter wrap" aria-labelledby="network-title">
  <div class="chapter-head split">
    <h2 id="network-title">When the network fails</h2>
    <p>The same video in every player, while we broke the connection, the servers and the file in ${count(Object.keys(conditions).length - 1)} ways. We read from the screen what a viewer saw.${note('network', 'How we tested network trouble', `Each player played ${each} times in each condition with its default settings, in random order. In one round, all players met the same trouble.`)}</p>
  </div>
  ${preview}
  ${ends.join('')}
  <div class="details">
  ${more('How often XVP is ahead, level and behind', `<p>XVP against the best other player in each condition.</p>${frame('Ahead, level and behind under network trouble', verdictTable)}`, { wide: true })}
  ${more(
    'Network trouble: every number',
    `<p>The middle of ${each} sessions. The small word says how XVP did against that player.</p>${frame(
      'Network trouble: every number',
      `<table class="figures"><thead><tr><th scope="col">Player</th>${Object.values(views)
        .map(([name]) => `<th scope="col">${name}</th>`)
        .join('')}</tr></thead>${everything}</table>`,
    )}`,
    { wide: true },
  )}
  ${more(
    'Full method: network trouble',
    `<p>A server on the same computer sent the video over a link with a fixed bit rate and delay, and caused the trouble. Every session was a new ${about.browser} with an empty cache. Each picture carries its number in black and white, and the test read it from the video element.</p>
    <p>Players are compared in pairs within a round. XVP is ahead or behind only if the interval of these differences excludes zero, if that holds up among all comparisons that we made, and if a viewer could notice. A session without a picture counts as infinitely late. No session is left out.</p>
    <p>These are faults that XVP was built for, and its own tests produce similar ones. That is a bias in the choice of questions. It was one browser, one computer and one video, and the test did not check the sound.</p>
    <p>Measured on an ${machine.processor} with ${machine.memory} and ${machine.system}. <a href="/network-method.txt">Read the method</a>, which was written before the first measurement.</p>`,
    { id: 'method-network' },
  )}
  </div>
</section>`,
  }
}

/* The view of everything at once. */
const sparkline = (ours, theirs) => {
  const most = Math.max(ours, theirs)
  return `<span class="pair" aria-hidden="true"><i style="--at:${(ours / most).toFixed(4)}"></i><i style="--at:${(theirs / most).toFixed(4)}"></i></span>`
}
const network = networkPart()
const every = [
  ...formatResults.map(({ id, verdict, ours, theirs, other }) => ({
    group: `Files played, of ${files.length}`,
    href: '#formats-title',
    name: formatPlaces[id],
    verdict,
    values: [ours, theirs],
    texts: [ours, theirs],
    other,
  })),
  ...Object.keys(questions).flatMap((id) =>
    outcomes(id).map(({ setup, ours, best, show, verdict, unclear }) => ({
      group: questions[id].name,
      href: '#' + (questions[id].title ?? `${id}-title`),
      own: '#' + anchor(id, setup.id),
      name: places[setup.id].name,
      verdict,
      unclear,
      values: [ours.median, best.median],
      texts: [show(ours.median), best.median ? show(best.median) : 'Built in'],
      other: best.name,
    })),
  ),
]
const line = ({ href, own = href, name, values, texts, other }) =>
  `<li><a href="${own}"><span>${name}</span>${sparkline(...values)}<b>${texts[0]}<span class="visually-hidden"> for XVP, </span></b><span class="other">${texts[1]}<span class="visually-hidden"> for ${other}</span></span></a></li>`

// Uneven runs prove nothing, so they count for neither side.
const certain = every.filter((one) => !one.unclear)
const unclear = every.filter((one) => one.unclear)

function glance() {
  const column = (verdict) => {
    const own = certain.filter((one) => one.verdict === verdict)
    const clear = Map.groupBy(own, ({ group }) => group)
    const open = verdict === order.at(-1) ? unclear : []
    const groups = [...clear].map(
      ([name, all]) =>
        `<h4><a href="${all[0].href}">${name}</a></h4><ul>${all.map(line).join('')}</ul>`,
    )
    if (open.length) {
      // Usually all of them are from one setup, which then moves to the heading.
      const names = new Set(open.map(({ name }) => name))
      const one = names.size === 1
      groups.push(
        `<h3 class="open"><strong>${open.length}</strong> too uneven to tell</h3><h4>${one ? [...names][0] : 'Different setups'}</h4><ul>${open.map((each) => line({ ...each, name: one ? each.group : `${each.group}, ${each.name}` })).join('')}</ul>`,
      )
    }
    return `<div><h3><strong>${own.length}</strong> ${verdicts[verdict].toLowerCase()}</h3>${groups.join('') || '<p>No result.</p>'}</div>`
  }
  return `<section class="glance wrap" aria-labelledby="glance-title">
  <h2 class="visually-hidden" id="glance-title">All results at a glance</h2>
  <div class="columns">${order.map(column).join('')}</div>
  ${network.glance}
  <p class="legend"><span><i class="ours"></i>XVP</span> <span><i></i>The best other player in the same test${note('glance', 'What ahead, level and behind mean', `Ahead and behind need the same direction in all ${count(rounds)} runs, and a difference that a person could notice: 100 ms for times, 10% for memory and size. Everything else is level.${unclear.length ? ' Too uneven to tell means that the runs prove neither a difference nor that there is none.' : ''}`)}</span></p>
</section>`
}

const moving = `<section class="chapter wrap motion" aria-labelledby="motion">
  <div class="chapter-head split">
    <h2 id="motion">Seeking during playback</h2>
    <p>We jumped four times while XVP played a muted stream. We timed each jump to the target picture and to the next mark, 125 ms further into the video.</p>
  </div>
  ${frame(
    'XVP playing through seeks',
    `<table class="figures"><thead><tr><th scope="col">Setup</th><th scope="col">Target picture</th><th scope="col">Next mark</th><th scope="col">Frames dropped</th></tr></thead>
    <tbody>${motion.map(({ name, picture, next, dropped, total }) => `<tr><th scope="row">${name}</th><td>${picture}</td><td>${next}</td><td>${number(dropped)} of ${number(total)}</td></tr>`).join('')}</tbody></table>`,
  )}
  <p class="legend">Times are medians. Frame counts cover all ${count(rounds)} runs. Browsers count frames differently and can miss skips on the display.</p>
  <div class="details">${more(
    'How we checked motion',
    `<p>We used ${webBuild} in Chrome 159 and Playwright WebKit 27.2 on an Apple M4 Pro. Each browser played the same 1080p stream as in the paused test. ${link}</p>
    <p>After the first change of mark we jumped to 3.375, 1.375, 4.625 and 2.125 seconds. We read the marks from the picture and waited for playback to continue before each new jump. Some jumps can land in the buffer.</p>
    <p>Times are the middle of ${count(rounds)} runs, using the middle of each run’s four jumps. Frame counts are totals across those runs. This test is separate from the player rankings.</p>`,
  )}</div>
</section>`

/* How it was measured. */
const versions = [
  webBuild,
  'XVP Apple 0.3.1',
  'Shaka Player 5.3.9',
  'Video.js 8.24.2',
  'hls.js 1.7.5',
  'dash.js 5.3.0',
  'libVLC 3.0.24',
  android && 'Media3 ExoPlayer 1.11.1',
  'the AVPlayer of macOS 27.3',
].filter(Boolean)
const pairs = (rows) =>
  `<dl class="terms">${rows
    .filter(([, detail]) => detail)
    .map(([name, detail]) => `<div><dt>${name}</dt><dd>${detail}</dd></div>`)
    .join('')}</dl>`
const comparisons = setups.flatMap((setup) =>
  setup.outcomes.flatMap(({ against }) => against),
).length

const data = [
  ['playback.csv', `${number(playbackRuns)} runs`, 'First picture, each jump, memory and size'],
  ['motion.csv', `${number(motionRuns)} runs`, 'XVP jumps during playback and dropped frames'],
  [
    'formats.csv',
    `${number(formatRuns.all)} runs`,
    'Picture and sound of every file in every player',
  ],
  formatRuns.light && [
    'formats-without-ffmpeg.csv',
    `${number(formatRuns.light)} runs`,
    'The same files in XVP without FFmpeg',
  ],
  readTable('downloads.csv') && [
    'downloads.csv',
    `${number(parseRuns(readTable('downloads.csv')).length)} counts`,
    'What each player downloads for each file',
  ],
  ...network.data,
].filter(Boolean)

const method = `<section class="chapter wrap method" aria-labelledby="method">
  <div class="chapter-head split">
    <h2 id="method">How we test</h2>
    <p>Enough to repeat every number on this page, or to find our mistake.</p>
  </div>
  ${pairs([
    [
      'Machines',
      `${[...new Map(setups.map(({ host }) => [host, host])).keys()].map((host) => capital(host)).join('. ')}. We never compare numbers from different machines.`,
    ],
    ['Players', `${list(versions)}. The web players stream with their default settings.`],
    [
      'Video',
      'One clip in 1080p with 60 pictures a second, in H.264 without B-frames and AAC. A mark in the picture changes every 250 ms, so the test sees whether a jump landed on the right one.',
    ],
    [
      'Runs',
      `${capital(count(rounds))} for each player and setup, each in a new process. The players take turns in a changing order.`,
    ],
    [
      'Calling a winner',
      `XVP is ahead or behind only if all ${count(rounds)} runs point the same way and a person could notice: 100 ms for times, 10% for memory and size. We judge all ${comparisons} comparisons together, so that luck does not find a winner among many.`,
    ],
  ])}
  <h3 id="doubt">Before you trust this</h3>
  ${pairs([
    [
      'We are not neutral',
      'XVP is ours, and so are these tests. That is why every run is here to download.',
    ],
    ['The clock starts late', `Startup begins when a player is loaded and ready. ${warmUp}`],
    [
      'Our choice of files',
      `The ${files.length} formats are a selection. XVP does not play everything: on the web it has no decoder of its own for AC-4, MPEG-H or AVS2.`,
    ],
    [
      'Few devices',
      `Nothing here ran on a phone, a tablet or a television. ${android ? 'The simulators and the emulator' : 'The simulators'} use the decoders of a Mac, and we have not measured speed on iOS or tvOS.`,
    ],
    [
      'Android is missing',
      android
        ? 'Only the format test is here. We have compared speed, memory and size with ExoPlayer only in an emulator, which says nothing about phones.'
        : 'None of these tests has run with the Android SDK yet. Its results will be here as soon as we have them.',
    ],
    [
      'Hardware decides',
      'The Mac of the format test decodes AV1 in hardware. On a Mac without that, AVPlayer showed no AV1 picture.',
    ],
  ])}
  <h3 id="run">Run it yourself</h3>
  ${code(
    'Terminal',
    `# In the repository: build the player and start the test server
npm run pack:web
node lab/shared/server.mjs --media-only

# In apps/site, with the clip and the other players in place
node playback.bench.mjs .cache/bench/clip.mp4 6
node playback.bench.mjs .cache/bench/clip.mp4 6 hls
node playback.bench.mjs .cache/bench/clip.mp4 6 dash
node playback.bench.mjs .cache/bench/clip.mp4 6 motion
node formats.bench.mjs 3
node formats.bench.mjs downloads`,
  )}
  <a class="go" href="${github}/blob/main/apps/site/bench/README.md">All steps, for every platform</a>
  <h3 id="data">Every run, to download</h3>
  <ul class="rows data">${data.map(([file, size, about]) => `<li><a href="/${file}" download><strong>${file}</strong><span>${about}</span><span>${size}</span></a></li>`).join('')}</ul>
  <div class="details">
  ${setups
    .map(({ id, method: how, scope }) =>
      more(
        `Full method: ${places[id].name}`,
        `<p>${how}</p><p>${scope}</p><p>To check a number, take the rows of <code>playback.csv</code> with the platform <code>${id}</code> and the player, and the middle of the column. For seeking, take the middle of the four jumps of each run first.</p>`,
        { id: 'method-' + id },
      ),
    )
    .join('')}
  ${more(
    'Full method: formats',
    `<p>Every file is three seconds of video that shows a red, then a green, then a blue block over a tone. It counts when the picture showed the three colors in order and the sound carried the tone, in every run. We made the files with FFmpeg 9.0.2.</p>${results.map(({ id, method: how }) => `<p><strong>${formatPlaces[id]}.</strong> ${how}</p>`).join('')}`,
    { id: 'method-formats' },
  )}
  </div>
</section>`

/* The test lab, on 28 December 2026: the tests of lab:prove, which stops at the session that
   fails, and storm-*.json in .lab/proof. Firefox and the last full run of the planted mistakes
   are of 23 December. */
const storm = [
  { browser: 'Chrome 159', sessions: 36, pictures: 12_226 },
  { browser: 'WebKit 27.2', sessions: 24, pictures: 8388 },
  { browser: 'Firefox 162', sessions: 24, pictures: 7719 },
]
const sum = (key) => storm.reduce((all, one) => all + one[key], 0)

/** A picture of the test video as the lab reads it: white, black, then ten bits. */
function stamped(value) {
  const bits = Array.from({ length: 10 }, (_, bit) => (value >> bit) & 1)
  const cells = [1, 0, ...bits, 0, 0, 0, 0]
  return `<figure><svg viewBox="0 0 320 180" aria-hidden="true"><rect width="320" height="180" fill="#2a4c46"/> <circle cx="${124 + 24 * (value % 4)}" cy="82" r="26" fill="#67f9d1"/><rect y="165" width="320" height="15" fill="#000"/>${cells.map((on, index) => (on ? `<rect x="${index * 20}" y="165" width="20" height="15" fill="#fff"/>` : '')).join('')}</svg><figcaption>${value}</figcaption></figure>`
}

const lab = `<section class="band lab" id="lab" aria-labelledby="lab-title">
  <div class="wrap">
    <div class="chapter-head split">
      <h2 id="lab-title">The test lab</h2>
      <p>A benchmark shows a good day. Our test lab makes the bad ones: connections that drop, servers that send half a file, media that is damaged.</p>
    </div>
    <ul class="proofs">
      <li><strong>180,000</strong><div><h3>Simulated sessions</h3><p>The engine plays videos and live streams while the network and the viewer do random things. The test checks every command that it gives. All but one passed. In that one, the engine gave up on a badly damaged live stream.</p></div></li>
      <li><strong>16 million</strong><div><h3>Damaged inputs</h3><p>Playlists, subtitles and media, changed at random and handed to 16 readers. A reader may refuse one. It may not crash, hang or return a time that makes no sense.</p></div></li>
      <li><strong>${number(sum('pictures'))}</strong><div><h3>Pictures read from the screen, none wrong</h3><p>${sum('sessions')} sessions in three browser engines, with servers that refuse, stall and cut off. Every picture carries its number, and the test reads it back.</p>
        <div class="stamps" role="img" aria-label="Four pictures in a row. A strip of black and white columns at the bottom of each spells its number.">${[417, 418, 419, 420].map(stamped).join('')}</div></div></li>
      <li><strong>189 of 191</strong><div><h3>Planted mistakes noticed</h3><p>We put mistakes into the engine, one at a time, to see whether a test notices. The two that got through changed nothing that the engine does, so we took them off the list.</p></div></li>
    </ul>
    <div class="details">
    ${more(
      'What happened in each browser',
      `${frame(
        'The storm test in each browser',
        `<table class="figures"><thead><tr><th scope="col">Browser</th><th scope="col">Sessions</th><th scope="col">Pictures read</th><th scope="col">Wrong or unread</th></tr></thead><tbody>${storm.map(({ browser, sessions, pictures }) => `<tr><th scope="row">${browser}</th><td>${sessions}</td><td>${number(pictures)}</td><td>0</td></tr>`).join('')}</tbody></table>`,
      )}
      <p>In 31 of the sessions, two seconds of the video were lost or broken on every server. 16 were live. A session also fails if the player stands still while it says that it plays, or does not reach the end. Chrome and WebKit ran with XVP 0.3.0, and Firefox on December 23 with an older version.</p>
      <p>Around a jump, WebKit and Firefox can hand over a few pictures with the time of a later one. The test allows two of them in a row in WebKit and six in Firefox, and none in Chrome.</p>`,
      { wide: true },
    )}
    ${more(
      'How to run the lab',
      `<p>The random sessions and the damaged inputs above take about 20 minutes. Each one follows from a number, so a failure on one machine is the same failure on every other. The one that fails is live session 11400.</p>
      ${code(
        'Terminal',
        `XVP_SESSIONS=60000 XVP_INPUTS=1000000 npm run lab:prove
npm run lab:storm -- --browser chrome --sessions 36 --seed 90000
npm run lab:storm -- --browser webkit,firefox --sessions 24 --seed 90000
npm run lab:plant`,
      )}
      <p><a href="${github}/blob/main/docs/testing.md">How XVP is tested</a></p>`,
    )}
    </div>
  </div>
</section>`

/* What each SDK has built in. This is from their documentation and is no measurement. */
const sdks = ['XVP', 'libVLC', 'AVPlayer', 'Media3 ExoPlayer', 'Shaka Player', 'Video.js 8']
const homes = [
  '/docs/',
  'https://github.com/videolan/vlc#libvlc',
  'https://developer.apple.com/documentation/avfoundation/avplayer',
  'https://developer.android.com/media/media3/exoplayer',
  'https://github.com/shaka-project/shaka-player#readme',
  'https://legacy.videojs.org/guides/tech/',
]
const features = [
  ['Web', 'TypeScript', '', '', '', 'JavaScript', 'JavaScript'],
  ['Apple', 'Swift', 'VLCKit', 'Swift', '', '', ''],
  ['Android', 'Kotlin', 'LibVLC', '', 'Media3', '', ''],
  ['HLS', 'Yes', 'Yes', 'Yes', 'Yes', 'Yes', 'Yes'],
  ['DASH', 'Yes', 'Yes', '', 'Yes', 'Yes', 'Limited'],
  ['Jump to live', 'Yes', '', 'Yes', 'Yes', 'Yes', 'Yes'],
  ['Frame by frame', 'Yes', 'Forward only', 'Yes', '', '', ''],
  ['Reverse playback', 'Web and Apple', '', 'Yes', '', 'By seeking', ''],
  ['Audio offset', 'Yes', 'Yes', '', '', '', ''],
  ['Skip silence', 'Web and Apple', '', '', 'Automatic', '', ''],
  [
    'Recovery',
    '<a href="/platforms/features/?q=ETag#matrix">File version checks</a> and shared retries',
    'State and error events',
    '<a href="https://developer.apple.com/documentation/avfoundation/avplayeritem/playbackstallednotification">Stall alerts and auto-resume</a>',
    '<a href="https://developer.android.com/reference/androidx/media3/exoplayer/upstream/LoadErrorHandlingPolicy">Load error policies</a>',
    '<a href="https://shaka-player-demo.appspot.com/docs/api/tutorial-network-and-buffering-config.html">Retries for each request</a>',
    '<a href="https://legacy.videojs.org/api/player#error">Player error events</a>',
  ],
]
const sources = `<p>We compared the built-in features of each SDK for media that it can play. Apple covers macOS, iOS and tvOS. Mobile browsers count as web. A dash means that we could not verify direct support. Apps and plugins can extend an SDK.</p>
  <p>On the web, XVP can retry a stale file range once and check that it belongs to the original file. On WebKit, XVP can also restart a frozen picture in a visible, buffered stream at normal speed. This check is for on-demand video without DRM.</p>
  <p>XVP plays DASH streams without DRM on Apple devices and on Android. On the web it can also play protected ones, through the browser. We tested that with Clear Key, not with a commercial DRM service. XVP can step through a supported file frame by frame on every platform. It can shift the audio by up to 200 ms on the web and on Apple devices, and by up to 500 ms on Android. On Apple devices, an app can allow up to 5 seconds for local files. On the web and on Apple devices, it can also play a file backward without sound, and skip silence jumps over one quiet passage at a time.</p>
  <ul>
    <li>libVLC: <a href="https://github.com/videolan/vlc/blob/master/modules/demux/adaptive/adaptive.cpp">adaptive streaming</a>, <a href="https://videolan.videolan.me/vlc/master/group__libvlc__media__player.html">next frame</a>, <a href="https://videolan.videolan.me/vlc/master/group__libvlc__audio.html">audio delay</a></li>
    <li>AVPlayer: <a href="https://developer.apple.com/documentation/avfoundation/avplayeritem/configuredtimeoffsetfromlive">live position</a>, <a href="https://developer.apple.com/documentation/avfoundation/avplayeritem/step(bycount:)">frame steps</a>, <a href="https://developer.apple.com/documentation/avfoundation/avplayeritem/canplayreverse">reverse playback</a></li>
    <li>Media3: <a href="https://developer.android.com/media/media3/exoplayer/supported-formats">formats</a>, <a href="https://developer.android.com/media/media3/exoplayer/live-streaming">live playback</a>, <a href="https://developer.android.com/reference/kotlin/androidx/media3/exoplayer/ExoPlayer">silence skipping</a></li>
    <li>Shaka Player: <a href="https://github.com/shaka-project/shaka-player#readme">streaming formats</a>, <a href="https://github.com/shaka-project/shaka-player/blob/main/lib/player.js">live and reverse controls</a></li>
    <li>Video.js 8: <a href="https://legacy.videojs.org/guides/faqs/">HLS and limited DASH support</a>, <a href="https://docs.legacy.videojs.org/livetracker">live position</a></li>
  </ul>`
const builtIn = `<section class="chapter wrap" aria-labelledby="compare">
  <div class="chapter-head split">
    <h2 id="compare">Features of each SDK</h2>
    <p>From the documentation of each player. For what XVP can do on each platform, see <a href="/platforms/features/">all features</a>.</p>
  </div>
  ${frame(
    'Built-in features of each SDK',
    `<table class="figures sdks" id="playback-table"><thead><tr><th scope="col">Feature</th>${sdks.map((name, index) => `<th scope="col"${index ? '' : ' class="ours"'}><a href="${homes[index]}">${name}</a></th>`).join('')}</tr></thead><tbody>${features.map(([name, ...cells]) => `<tr><th scope="row">${name}</th>${cells.map((cell, index) => `<td${index ? '' : ' class="ours"'}>${cell || '<span class="absent" role="img" aria-label="Not verified">–</span>'}</td>`).join('')}</tr>`).join('')}</tbody></table>`,
  )}
  <div class="details">${more('Limits and sources', sources)}</div>
</section>`

/** Keeps a number and its unit on one line. */
const whole = (html) => html.replace(/(\d) (ms|MB|Mbps|million)\b/g, '$1\u00a0$2')
const score = Object.fromEntries(
  order.map((verdict) => [verdict, certain.filter((one) => one.verdict === verdict).length]),
)

export default {
  benchmarks: {
    title: 'Benchmarks',
    description: `XVP next to the players people use today, in ${every.length} tests: ahead in ${score.better}, level in ${score.tie}, behind in ${score.worse}${unclear.length ? ` and too uneven to tell in ${unclear.length}` : ''}. With the method and every run to download.`,
    styles: ['/pages/benchmarks.css'],
    scripts: ['/benchmarks.js'],
    className: 'benchmarks',
    body: whole(`<div class="page-top wrap">
  <h1>Benchmarks</h1>
  <div>
    <p>XVP next to the players that people use today, with the same videos on the same machines. Every run is here to check, including the ones XVP lost.</p>
    <div class="actions"><a class="go" href="#method">How we test</a><a class="go" href="#data">Get the data</a></div>
  </div>
</div>
${glance()}
${formats()}
${network.html}
<div class="setups">
${picker}
${sections.map(({ html }) => html).join('\n')}
</div>
${moving}
${method}
${lab}
${builtIn}
`),
  },
}
