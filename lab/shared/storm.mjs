// The weather of a storm: what goes wrong with the servers and the network at random, and
// how to tell whether a player got through it. The players of every platform meet the same.
import { EPOCH, SECONDS, noise } from '../../packages/xvp-web/tests/fault-origin.mjs'

export const PICTURE = 1 / 25

// `spare` streams have a second server that never fails, only slows down.
export const KINDS = [
  { path: 'ok/mirrored.m3u8', spare: true },
  { path: 'ok/mirrored.mpd', spare: true },
  { path: 'ok/whole.mpd', spare: true },
  { path: 'ok/master.m3u8' },
  { path: 'ok/long.m3u8' },
  { path: 'ok/dated.m3u8' },
  { path: 'ok/secret.m3u8' },
  { path: 'live/master.m3u8', live: () => EPOCH },
  { path: 'ok/live.mpd', live: (space) => space.start - 18_000 },
]

// Numbers below a limit that look random and are the same in every run.
export function generator(seed) {
  let state = BigInt.asUintN(64, BigInt(seed) * 0x9e3779b97f4a7c15n)
  return (below) => {
    state ^= BigInt.asUintN(64, state << 13n)
    state ^= state >> 7n
    state ^= BigInt.asUintN(64, state << 17n)
    return Number(state % BigInt(below))
  }
}

const pick = (random, all) => all[random(all.length)]

// Two seconds of some films are lost or broken on every server. Playback goes on
// behind them.
export function loss(random, kind) {
  if (kind.live || random(3)) return
  const slot = random(SECONDS / 2)
  const [picture, sound] = pick(random, [
    [true, false],
    [false, true],
    [true, true],
  ])
  const trouble = pick(random, [
    { name: 'lost', status: 404 },
    { name: 'broken', damage: noise },
  ])
  const hits = (file) => {
    const [, kept, long] = /[st]_(\d)_(\d+)\./.exec(file) ?? []
    const [, dash, number] = /^chunk-stream(\d)-(\d+)/.exec(file) ?? []
    const track = Number(kept ?? dash)
    // A transport stream has six seconds in a segment, and the sound as well.
    if (file.endsWith('.ts')) return Number(long) === Math.floor(slot / 3)
    const at = dash ? Number(number) - 1 : Number(long)
    return at === slot && (track === 3 ? sound : picture)
  }
  const last = SECONDS / 2 - 1
  const long = kind.path === 'ok/long.m3u8'
  return {
    trouble,
    hits,
    last: long ? Math.floor(slot / 3) === Math.floor(last / 3) : slot === last,
  }
}

export function weather(random, kind, lost) {
  const tries = new Map()
  let rate = 2_000_000
  // The quality that lacks some of its segments, while the others have them.
  const poor = random(3)
  return (server, file) => {
    const count = (tries.get(server + file) ?? 0) + 1
    tries.set(server + file, count)
    if (lost?.hits(file)) return lost.trouble
    if (random(8) === 0) rate = pick(random, [70_000, 250_000, 1_000_000, 4_000_000, 20_000_000])
    const usual = { rate, wait: random(3) ? random(120) : random(900) }
    // Without another server, nothing fails four times in a row.
    const safe = kind.spare && server !== 'ok' ? server === 'b' : count % 4 === 0
    if (safe || random(5)) return usual
    const quality = /^(?:[st]_|chunk-stream)(\d)/.exec(file)?.[1]
    const missing = server === 'a' || Number(quality) === poor
    return pick(random, [
      { ...usual, name: 'unavailable', status: 503 },
      missing ? { ...usual, name: 'missing', status: 404 } : usual,
      { ...usual, name: 'cut', cut: random(10) / 10 },
      { ...usual, name: 'silent', silent: true },
      // A login page of some hotel, or half a file from a broken cache.
      {
        ...usual,
        name: 'other page',
        damage: () => Buffer.from('<!doctype html><title>Welcome</title>'),
      },
      // Nobody can tell half a playlist from a short one.
      file.endsWith('m3u8')
        ? usual
        : { ...usual, name: 'half', damage: (body) => body.subarray(0, body.length >> 1) },
    ])
  }
}

// What was wrong with the pictures and with the course of playback. A real mistake stays, so
// `odd` wrong pictures in a row can be let go. Pictures may come `patience` seconds late.
//   pictures: [milliseconds, position, number of the picture, date at the start, since when]
//     Who cannot tell when exactly a picture was on the screen says the position before as well.
//   moments: [milliseconds, position, state, seconds that are loaded ahead, speed]
export function judge(odd, kind, space, { pictures, moments, errors }, patience = 0) {
  const problems = errors.map((error) => 'error ' + error)
  const origin = kind.live?.(space)
  let [checked, unread, late] = [0, 0, 0]
  const wrong = []
  let row = 0
  for (const [, position, number, zero, since = position] of pictures) {
    if (number === null || (kind.live && zero === null)) {
      unread++
      continue
    }
    checked++
    const shown = kind.live ? (origin - zero) / 1000 + number * PICTURE : number * PICTURE
    const off = shown - Math.min(Math.max(shown, since), position)
    const isOff = Math.abs(off) > 2.5 * PICTURE
    // The sound of a device that has no time stops for a moment. The next pictures are on
    // their way to the display by then.
    const isLate = isOff && off >= -patience && off <= Math.min(patience, 5 * PICTURE)
    if (isLate) late++
    row = isOff && !isLate ? row + 1 : 0
    if (row > odd) wrong.push(`${position.toFixed(2)} s: ${off.toFixed(2)} s`)
  }
  if (wrong.length)
    problems.push(`${wrong.length} wrong pictures, the first at ${wrong.slice(0, 3).join(', ')}`)
  if (unread > 5 + checked / 20) problems.push(`${unread} pictures without a number`)
  // Playback that says it runs has to move, and may not wait for what it has.
  const span = (from, holds) => {
    let to = from
    while (to < moments.length && holds(moments[to])) to++
    return to
  }
  let stalled = 0
  for (let at = 0; at < moments.length;) {
    const [since, , state] = moments[at]
    const to = span(at, (moment) => moment[2] === state)
    const [until, , , ,] = moments[to - 1]
    if (state === 'buffering') stalled += until - since
    if (state === 'playing')
      for (let from = at; from < to; from++) {
        const next = span(from, ([time]) => time < moments[from][0] + 3000)
        if (next >= to) break
        const parts = moments.slice(from, next)
        const moved = parts.slice(1).reduce((sum, m, i) => sum + Math.abs(m[1] - parts[i][1]), 0)
        if (moved < 0.6) {
          problems.push(`it stood still at ${parts[0][1].toFixed(2)} s and said that it plays`)
          break
        }
      }
    if (state === 'buffering') {
      const full = span(at, (moment) => moment[2] === state && moment[3] > 6)
      if (full > at && moments[full - 1][0] - since > 4000)
        problems.push(`it waited at ${moments[at][1].toFixed(2)} s with six seconds in hand`)
    }
    at = to
  }
  return { problems, checked, unread, late, stalled: Math.round(stalled) }
}
