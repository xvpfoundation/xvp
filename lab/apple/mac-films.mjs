// Compares XVP with AVPlayer, or two copies of the SDK with each other, in what a viewer of a
// film notices: the first picture, seeks, dragging along the timeline, dropped pictures, and
// what playing costs. It needs a Mac with its screen on and unlocked, and FFmpeg.
//
//   node lab/apple/mac-films.mjs [--rounds 5] [--sdk before=PATH] [--films hd,uhd] [MODE...]
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, renameSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const RATE = 60
const BITS = 14
const AVC = ['-c:v', 'libx264', '-preset', 'veryfast', '-b:v', '12M', '-g', '60']
const HEVC = ['-c:v', 'hevc_videotoolbox', '-tag:v', 'hvc1', '-b:v', '33M', '-g', '120']
const CINEMA = '-c:v libx264 -preset ultrafast -b:v 33M -g 240 -bf 3 -b_strategy 0'.split(' ')
export const films = {
  hd: { size: '1920x1080', seconds: 64, codec: [...AVC, '-bf', '0'] },
  bframes: { size: '1920x1080', seconds: 64, codec: [...AVC, '-bf', '3', '-b-pyramid', 'normal'] },
  uhd: { size: '3840x2160', seconds: 64, codec: HEVC },
  // As films are made: few key pictures, and many pictures that no other one needs.
  cinema: { size: '3840x2160', seconds: 64, codec: CINEMA },
  // Too large to stay in memory.
  long: { size: '1920x1080', seconds: 192, codec: [...AVC, '-bf', '0'] },
}
/// What to measure, and which films tell something about it.
export const modes = {
  start: { films: ['hd'], measure: ['start'] },
  warm: { films: ['hd'], measure: ['start', '400'] },
  seeks: { films: ['hd', 'bframes', 'uhd', 'cinema'], measure: ['seeks'] },
  // To where a picture begins, and not to its middle. Rounding can miss it there.
  exact: { films: ['hd', 'bframes'], measure: ['seeks', '0'] },
  jumps: { films: ['hd', 'bframes', 'uhd'], measure: ['jumps'] },
  drag: { films: ['hd', 'bframes', 'uhd'], measure: ['drag'] },
  play: { films: ['hd', 'bframes', 'uhd'], measure: ['play', '1'] },
  double: { films: ['hd', 'bframes', 'uhd'], measure: ['play', '2'] },
  fourfold: { films: ['hd', 'bframes', 'uhd'], measure: ['play', '4'] },
  memory: { films: ['long'], measure: ['memory'] },
}

/// Each picture has its number in its lower edge, one box for each bit.
export function numbered() {
  const box = (x, y, w, h, color) =>
    `drawbox=x=iw*${x}:y=ih*${y}:w=iw*${w}:h=ih*${h}:color=${color}:t=fill`
  const boxes = Array.from({ length: BITS }, (_, bit) => {
    const x = (0.04 + 0.065 * bit).toFixed(3)
    return `${box(x, 0.88, 0.05, 0.1, 'white')}:enable='gte(mod(n,${2 ** (bit + 1)}),${2 ** bit})'`
  })
  return [box(0, 0.86, 1, 0.14, 'black'), ...boxes].join(',')
}

function run(program, args, options = {}) {
  const done = spawnSync(program, args, { encoding: 'utf8', maxBuffer: 1 << 26, ...options })
  if (done.error) throw done.error
  assert.equal(done.status, 0, `${program} ${args.join(' ')} failed: ${done.stderr?.slice(-2000)}`)
  return done.stdout
}

function make(name, folder) {
  const path = join(folder, `${name}.mp4`)
  if (existsSync(path)) return path
  const { size, seconds, codec } = films[name]
  const picture = `testsrc2=size=${size}:rate=${RATE}:duration=${seconds},noise=alls=12:allf=t,${numbered()},format=yuv420p`
  const sound = `sine=frequency=440:sample_rate=48000:duration=${seconds}`
  const sources = ['-f', 'lavfi', '-i', picture, '-f', 'lavfi', '-i', sound]
  const part = join(folder, `${name}.part.mp4`)
  const all = [
    '-v',
    'error',
    '-y',
    ...sources,
    ...codec,
    '-c:a',
    'aac',
    '-movflags',
    '+faststart',
    part,
  ]
  run('ffmpeg', all, { stdio: ['ignore', 'pipe', 'pipe'] })
  renameSync(part, path)
  return path
}

export function build(sdk, name) {
  const source = resolve(import.meta.dirname, 'mac-films')
  const out = resolve('.lab/mac-films/build', name)
  const args = [
    'swift',
    'build',
    '-c',
    'release',
    '-Xswiftc',
    '-enable-testing',
    '--package-path',
    source,
    '--scratch-path',
    out,
  ]
  const env = { ...process.env, XVP_PACKAGE: resolve(sdk) }
  run('xcrun', args, { env })
  return join(run('xcrun', [...args, '--show-bin-path'], { env }).trim(), 'MacFilms')
}

export function middle(values) {
  const sorted = [...values].sort((a, b) => a - b)
  return sorted[Math.floor((sorted.length - 1) / 2)]
}

/// One line for each number that a mode gives, from the results of all rounds.
export function summary(results) {
  if (Array.isArray(results[0])) {
    const jumps = results.flat()
    const times = (key) => jumps.map((jump) => jump[key]).sort((a, b) => a - b)
    const late = (list) => list[Math.ceil(list.length * 0.95) - 1]
    return {
      picture: middle(times('picture')),
      picture95: late(times('picture')),
      landed: middle(times('landed')),
      wrong: jumps.filter((jump) => jump.wrong.length > 0).length,
      of: jumps.length,
      furthest: Math.max(0, ...jumps.flatMap((jump) => jump.wrong)),
    }
  }
  const keys = Object.keys(results[0])
  return Object.fromEntries(keys.map((key) => [key, middle(results.map((result) => result[key]))]))
}

function main() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      rounds: { type: 'string', default: '5' },
      sdk: { type: 'string', multiple: true, default: ['XVP=packages/xvp-apple'] },
      films: { type: 'string' },
    },
  })
  const folder = resolve('.lab/mac-films')
  mkdirSync(folder, { recursive: true })
  const players = values.sdk.map((sdk) => {
    const [name, path] = sdk.split('=')
    return { name, program: build(path, name), kind: 'xvp' }
  })
  players.push({ name: 'AVPlayer', program: players[0].program, kind: 'avplayer' })
  const chosen = positionals.length > 0 ? positionals : Object.keys(modes)
  for (const mode of chosen) {
    assert.ok(modes[mode], `There is no mode ${mode}`)
    const names = values.films?.split(',') ?? modes[mode].films
    for (const film of names) {
      const path = make(film, folder)
      const results = new Map(players.map(({ name }) => [name, []]))
      for (let round = 0; round < Number(values.rounds); round++) {
        // Nobody is always the first one, or always behind the same one.
        const order = players.map((_, at) => players[(at + round) % players.length])
        if (round % 2) order.reverse()
        for (const { name, program, kind } of order) {
          const line = run(program, [kind, path, ...modes[mode].measure], { timeout: 120_000 })
          results.get(name).push(JSON.parse(line.trim().split('\n').at(-1)))
        }
      }
      for (const [player, list] of results)
        console.log(JSON.stringify({ mode, film, player, rounds: list.length, ...summary(list) }))
    }
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main()
