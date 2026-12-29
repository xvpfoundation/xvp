// Startup, seeking, memory and size on each platform, from src/playback.csv.
import assert from 'node:assert/strict'
import { compare, judge, median } from '../../lab/compare/report.mjs'
import { readRuns } from './results.mjs'

const rows = readRuns('playback.csv')
const ROUNDS = 6
const SEEKS = ['seek_3375_ms', 'seek_1375_ms', 'seek_4625_ms', 'seek_2125_ms']
export const webBuild = 'XVP Web 0.3.1'
// These ship with the browser or the system and add no code.
const builtIn = ['AVPlayer', 'Native video']

const ms = (value) => (value < 1000 ? value.toFixed(0) + ' ms' : (value / 1000).toFixed(2) + ' s')
const megabytes = (value) => (value / 1e6).toFixed(1) + ' MB'
/** `least` is the smallest difference that a viewer could notice, and `share` the same
 * as a part of the other player's value. Less is better in all of them. */
const metrics = [
  {
    id: 'start',
    title: 'Startup',
    name: 'startup',
    rule: { better: -1, least: 100 },
    show: ms,
  },
  {
    id: 'seek',
    title: 'Seeking',
    name: 'seeking',
    rule: { better: -1, least: 100 },
    show: ms,
  },
  {
    id: 'memory',
    title: 'Memory usage',
    name: 'memory',
    rule: { better: -1, share: 0.1 },
    show: megabytes,
  },
  {
    id: 'size',
    title: 'SDK size',
    name: 'code size',
    rule: { better: -1, share: 0.1 },
    show: (value) => (value ? (value / 1e6).toFixed(2) + ' MB' : '0 B · built in'),
  },
]

/** The runs of one player as one value for each round and metric. */
function measurements(platform, name) {
  const runs = rows.filter((row) => row.platform === platform && row.sdk === name)
  assert.deepEqual(
    runs.map(({ round }) => Number(round)),
    Array.from({ length: ROUNDS }, (_, i) => i + 1),
  )
  const number = (row, column) => {
    const value = Number(row[column])
    const none = column === 'sdk_bytes' && builtIn.includes(name)
    assert.ok(Number.isFinite(value) && (none ? value === 0 : value > 0))
    return value
  }
  const each = (column) => runs.map((row) => number(row, column))
  const seeks = runs.map((row) => SEEKS.map((column) => number(row, column)))
  assert.equal(new Set(each('sdk_bytes')).size, 1)
  // Four jumps of one run depend on each other, so a run counts once.
  const values = {
    start: each('startup_ms'),
    seek: seeks.map(median),
    memory: each('memory_bytes'),
    size: each('sdk_bytes'),
  }
  return { name, values, samples: { ...values, seek: seeks.flat() } }
}

// These runs use the same targets, but playback continues between jumps.
const playing = readRuns('motion.csv')
export const motionRuns = playing.length
export const motion = ['Chrome', 'WebKit'].flatMap((browser) =>
  ['HLS', 'DASH'].map((stream) => {
    const runs = playing.filter((row) => row.browser === browser && row.stream === stream)
    assert.deepEqual(
      runs.map((row) => Number(row.round)),
      Array.from({ length: ROUNDS }, (_, i) => i + 1),
    )
    let dropped = 0
    let total = 0
    const times = runs.map((row) => {
      assert(row.dropped?.trim() && row.total?.trim(), 'Missing playback quality counters')
      const lost = Number(row.dropped)
      const frames = Number(row.total)
      assert(
        Number.isSafeInteger(lost) && Number.isSafeInteger(frames) && lost >= 0 && lost < frames,
      )
      dropped += lost
      total += frames
      const picture = SEEKS.map((key) => Number(row[key]))
      const next = SEEKS.map((key) => Number(row[key.replace('seek_', 'next_')]))
      assert(picture.every((value, i) => value > 0 && next[i] > value && Number.isFinite(next[i])))
      return { picture: median(picture), next: median(next) }
    })
    return {
      name: browser + ' ' + stream,
      picture: ms(median(times.map((run) => run.picture))),
      next: ms(median(times.map((run) => run.next))),
      dropped,
      total,
    }
  }),
)
assert.equal(motionRuns, motion.length * ROUNDS)

const webScope =
  'After the last seek, we added up resident memory (RSS) across Chrome’s renderer processes. This includes browser overhead and may count shared pages more than once. We counted each requested JavaScript and WebAssembly file once, before compression. XVP never loaded its optional FFmpeg reader and decoder.'

const stream = (format, engine) =>
  `Each run opened the clip as ${format === 'HLS' ? 'an' : 'a'} ${format} stream over local HTTP in a new headless Chrome 159.0.8154.113 process. The stream has one 1080p rendition in 0.8-second fragmented MP4 segments, with video and audio in separate tracks. The test server delayed each stream request by 40 ms and limited all stream responses together to 50 Mbps. ${webBuild}, ${engine}, Shaka Player 5.3.9 and Video.js 8.24.2 ran with default settings and played through Media Source Extensions in a video element. We checked frames on a canvas. Startup excludes player setup and includes the stream downloads. Each seek started as soon as the previous frame appeared, usually before its target had been downloaded, so seek times include fetching media.`

const appleScope =
  'We measured the macOS physical footprint after the last seek, including the Swift or C test harness and its frame buffers. For XVP, we compared stripped release executables with and without the SDK. For libVLC, we counted all libraries and plugins. Bundling fewer plugins would change the result. AVPlayer ships with macOS and adds zero bytes. We tested macOS only.'

const platforms = [
  {
    id: 'web',
    label: 'Web',
    host: 'Chrome 159 on an Apple M4 Pro',
    machine: 'an Apple M4 Pro',
    players: ['XVP', 'Shaka Player', 'Video.js', 'Native video'],
    start: 'Time to the first picture once the player is loaded and ready',
    memory: 'Chrome renderer memory',
    size: 'Code loaded',
    method: `Each run opened an MP4 from memory in a new headless Chrome 159.0.8154.113 process. ${webBuild} opened the File object. Shaka Player 5.3.9, Video.js 8.24.2 and a plain video element with no library read blob URLs. We checked frames on a canvas. Startup excludes the video download and player setup. During setup, XVP starts the browser’s video decoder with one built-in picture.`,
    scope: webScope,
  },
  {
    id: 'web-hls',
    label: 'Web HLS',
    host: 'Chrome 159 on an Apple M4 Pro',
    machine: 'an Apple M4 Pro',
    players: ['XVP', 'hls.js', 'Shaka Player', 'Video.js'],
    start: 'Time to the first picture once the player is loaded and ready',
    memory: 'Chrome renderer memory',
    size: 'Code loaded',
    method: stream('HLS', 'hls.js 1.7.5'),
    scope: webScope,
  },
  {
    id: 'web-dash',
    label: 'Web DASH',
    host: 'Chrome 159 on an Apple M4 Pro',
    machine: 'an Apple M4 Pro',
    players: ['XVP', 'dash.js', 'Shaka Player', 'Video.js'],
    start: 'Time to the first picture once the player is loaded and ready',
    memory: 'Chrome renderer memory',
    size: 'Code loaded',
    method: stream('DASH', 'dash.js 5.3.0'),
    scope: webScope,
  },
  {
    id: 'apple',
    label: 'macOS',
    host: 'macOS 27.3 on an Apple M4 Pro',
    machine: 'an Apple M4 Pro',
    players: ['XVP', 'AVPlayer', 'libVLC'],
    memory: 'Process memory',
    size: 'Bundled code',
    method:
      'Each run opened a local file in a new arm64 process. XVP Apple 0.3.1 and AVPlayer played in a window, and a time ended when the system had the right picture on display. libVLC 3.0.24 gave its pictures to the test before they reached a screen, so its times leave the last step out. VLC paused after its first frame. We excluded the 100 ms wait before each seek.',
    scope: appleScope,
  },
  {
    id: 'apple-hls',
    label: 'macOS HLS',
    host: 'macOS 27.3 on an Apple M4 Pro',
    machine: 'an Apple M4 Pro',
    players: ['XVP', 'AVPlayer'],
    memory: 'Process memory',
    size: 'Bundled code',
    method:
      'Each run opened the clip as an HLS stream over local HTTP in a new arm64 process. The stream has one 1080p rendition in 0.8-second fragmented MP4 segments, with video and audio in separate tracks. The test server delayed each request by 40 ms and limited all responses together to 50 Mbps. XVP Apple 0.3.1 and AVPlayer ran with default settings in a window, and a time ended when the system had the right picture on display. Each seek started 100 ms after the picture of the one before, so seek times include fetching media. We did not run libVLC with streams.',
    scope: appleScope,
  },
]

/** Compare XVP with each other player, and find the best of them. */
function compareAll(results, { id, rule }) {
  const [ours, ...others] = results.map(({ name, values }) => {
    const own = values[id]
    return { name, pairs: own.map((value, round) => [round, value]), median: median(own) }
  })
  const against = others.map((other) => ({
    ...other,
    ...compare(rule, ours.pairs, other.pairs),
    rule,
  }))
  return { ours, against, best: against.toSorted((a, b) => a.median - b.median)[0] }
}

const measured = platforms.map((platform) => {
  const results = platform.players.map((name) => measurements(platform.id, name))
  const outcomes = metrics.map((metric) => ({ ...metric, ...compareAll(results, metric) }))
  return { ...platform, results, outcomes }
})
judge(
  measured.flatMap(({ outcomes }) =>
    outcomes.flatMap(({ against }) => against.map((other) => [other.rule, other])),
  ),
)

assert.equal(
  rows.length,
  platforms.reduce((sum, { players }) => sum + players.length * ROUNDS, 0),
)
/** Every player's middle value for one metric of one test, for charts. */
export const standings = (test, metric) => {
  const { results } = measured.find(({ id }) => id === test)
  const { show } = metrics.find(({ id }) => id === metric)
  return results.map(({ name, values }) => {
    const value = median(values[metric])
    return { name, value, text: show(value), ours: name === 'XVP' }
  })
}
/** All results of each platform, how XVP compares, and how it was measured. */
export { measured as setups, metrics, ROUNDS as rounds }
export const playbackRuns = rows.length
