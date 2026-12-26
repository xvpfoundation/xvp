// What is measured, in which order, and what counts. The reasons are in METHOD.md.
import { RATE } from './films.mjs'

/** The connection of all players. */
export const LINK = { delay: 40, rate: 20_000_000 }
export const ROUNDS = 6
/** Where a local film lies on the device. */
export const LOCAL = '/data/local/tmp/xvp-compare.mp4'

/** The app and the configuration of each contestant. */
export const SETUPS = {
  xvp: { app: 'xvp', label: 'XVP' },
  media3: { app: 'media3', label: 'Media3' },
  'media3-tuned': { app: 'media3', setup: 'tuned', label: 'Media3, tuned' },
}

/** A film number, the picture of `second`, and how long to wait for it. Up to two seconds later is still that place. */
const see = (film, second, patience) => {
  const number = second * RATE
  return `see ${film} ${Math.max(0, number - 1)} ${number + 2 * RATE} ${patience}`
}
const start = `play; ${see(0, 0, 20)}`

/** The steps that the app does, see Stage.kt, and about how many seconds a run takes with its preparation. */
export const SCENES = {
  'start-local': { source: 'local', steps: `${start}; moves 10; wait 1500; look`, seconds: 9 },
  'start-http': { source: 'http', steps: `${start}; moves 10; wait 1500; look`, seconds: 9 },
  'start-hls': { source: 'hls', steps: `${start}; moves 10; wait 1500; look`, seconds: 9 },
  'start-dash': { source: 'dash', steps: `${start}; moves 10; wait 1500; look`, seconds: 9 },
  'seek-http': { source: 'http', steps: seeks(), seconds: 20 },
  'seek-hls': { source: 'hls', steps: seeks(), seconds: 20 },
  queue: {
    source: 'queue',
    steps: `play; ${see(1, 0, 20)}; ${see(2, 0, 20)}; wait 5000; next; ${see(3, 0, 20)}; wait 1500; look`,
    seconds: 25,
  },
  'memory-http': {
    source: 'http',
    steps: `${start}; wait 30000; mark memory; wait 60000; mark later; wait 4000; look`,
    seconds: 102,
  },
  'memory-hls': {
    source: 'hls',
    steps: `${start}; wait 30000; mark memory; wait 4000; look`,
    seconds: 42,
  },
  play: {
    source: 'http',
    steps: `${start}; wait 4000; mark begin; wait 60000; mark end; wait 1500; look`,
    seconds: 75,
  },
  pause: {
    source: 'http',
    steps: `${start}; wait 5000; pause; wait 19000; look; wait 1000; mark begin; wait 60000; mark end; look`,
    seconds: 95,
  },
}

/** The same scene with shorter waits, to try the harness. Its numbers do not count. */
export function briefly({ steps, seconds, ...scene }) {
  const waits = { 60000: 20000, 30000: 10000, 19000: 9000 }
  let saved = 0
  const short = steps.replace(/wait (\d+)/g, (_, time) => {
    const less = waits[time] ?? Number(time)
    saved += time - less
    return `wait ${less}`
  })
  return { ...scene, steps: short, seconds: seconds - saved / 1000 }
}

function seeks() {
  const seek = (second) => `seek ${second * 1000}; ${see(0, second, 20)}`
  return `${start}; wait 4000; ${seek(12)}; wait 2000; ${seek(80)}; wait 2000; ${seek(20)}; wait 1500; look`
}

/** Which contestants meet in a scene. Tuning is about starts, seeks and the queue, and costs memory. */
export const contestants = (scene) =>
  ['play', 'pause'].includes(scene) ? ['xvp', 'media3'] : Object.keys(SETUPS)

const time = { unit: 'ms', better: -1, least: 100 }
const cost = (unit) => ({ unit, better: -1, share: 0.1 })
/** Without a rule of its own a row only explains the others. */
const note = (unit) => ({ unit })

/** One row of the table each: the scene, the value in its result, its name, and when a difference counts. */
export const MEASURES = [
  ['start-local', 'first', 'First picture, local MP4', time],
  ['start-http', 'first', 'First picture, MP4 over HTTP', time],
  ['start-hls', 'first', 'First picture, HLS', time],
  ['start-dash', 'first', 'First picture, DASH', time],
  ['start-local', 'under', 'On the surface, covered or not, local MP4', note('ms')],
  ['start-http', 'under', 'On the surface, covered or not, MP4 over HTTP', note('ms')],
  ['start-hls', 'under', 'On the surface, covered or not, HLS', note('ms')],
  ['start-dash', 'under', 'On the surface, covered or not, DASH', note('ms')],
  ['start-local', 'moves', 'It moves, local MP4', time],
  ['start-http', 'moves', 'It moves, MP4 over HTTP', time],
  ['start-hls', 'moves', 'It moves, HLS', time],
  ['start-dash', 'moves', 'It moves, DASH', time],
  ['start-hls', 'height', 'Height of the first picture, HLS', note('lines')],
  ['start-dash', 'height', 'Height of the first picture, DASH', note('lines')],
  ['seek-http', 'near', 'Seek into the buffer, MP4', time],
  ['seek-http', 'far', 'Seek beyond the buffer, MP4', time],
  ['seek-http', 'back', 'Seek back, MP4', time],
  ['seek-hls', 'near', 'Seek into the buffer, HLS', time],
  ['seek-hls', 'far', 'Seek beyond the buffer, HLS', time],
  ['seek-hls', 'back', 'Seek back, HLS', time],
  ['queue', 'next', 'Next item on request', time],
  ['queue', 'gap', 'Pause between two items', time],
  ['play', 'shown', 'Pictures shown in a minute', { unit: '', better: 1, share: 0.1 }],
  ['play', 'missing', 'Pictures missing in a minute', note('')],
  ['play', 'speed', 'Speed of the film', note('%')],
  ['play', 'uneven', 'Distance from an even rhythm', note('ms')],
  ['play', 'late', 'Pictures more than half a picture late', note('')],
  ['play', 'cpu', 'Processor, playing', cost('ms/min')],
  ['play', 'helped', 'Processor of the helpers, playing', note('ms/min')],
  ['play', 'all', 'Processor of app and helpers, playing', cost('ms/min')],
  ['play', 'wakings', 'Wakings, playing', cost('1/min')],
  ['pause', 'cpu', 'Processor, paused', cost('ms/min')],
  ['pause', 'wakings', 'Wakings, paused', cost('1/min')],
  ['memory-http', 'pss', 'Memory (PSS), MP4', cost('KB')],
  ['memory-hls', 'pss', 'Memory (PSS), HLS', cost('KB')],
  ['memory-http', 'later', 'Memory (PSS) a minute later, MP4', cost('KB')],
  ['memory-http', 'java', 'Java heap, MP4', note('KB')],
  ['memory-http', 'native', 'Native heap, MP4', note('KB')],
  ['memory-http', 'code', 'Code, MP4', note('KB')],
  ['memory-http', 'graphics', 'Graphics, MP4', note('KB')],
  ['memory-http', 'other', 'Other private memory, MP4', note('KB')],
  ['memory-http', 'decoders', 'Memory of the helpers, MP4', note('KB')],
  ['memory-http', 'peak', 'Most memory at once (RSS), MP4', cost('KB')],
  ['memory-hls', 'peak', 'Most memory at once (RSS), HLS', cost('KB')],
  ['memory-http', 'threads', 'Threads, MP4', cost('')],
]

/** All runs of a round. The six orders of three contestants take turns, so nobody is always first or after the same one. */
export function planRound(round, scenes = Object.keys(SCENES), setups = Object.keys(SETUPS)) {
  return scenes.flatMap((scene, place) => {
    const orders = permutations(contestants(scene).filter((it) => setups.includes(it)))
    return orders[(round + place) % orders.length].map((setup) => ({ round, scene, setup }))
  })
}

function permutations(list) {
  if (list.length < 2) return [list]
  return list.flatMap((first, i) =>
    permutations(list.toSpliced(i, 1)).map((rest) => [first, ...rest]),
  )
}

export const nameOf = ({ round, scene, setup }) => `${round} ${scene} ${setup}`
