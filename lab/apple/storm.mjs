// Play numbered films and live streams in an XVP window while the network fails.
//   node lab/apple/storm.mjs --sessions 9 --seed 1
import { execFile } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { parseArgs, promisify } from 'node:util'
import { SECONDS, faultOrigin } from '../../packages/xvp-web/tests/fault-origin.mjs'
import { KINDS, PICTURE, generator, judge, loss, weather } from '../shared/storm.mjs'
import { build } from './mac-films.mjs'

export function actions(seed, live = false) {
  const random = generator(seed)
  const choices = ['seek', 'seek', 'pause', 'play', 'play', 'speed', 'quality', 'automatic']
  if (live) choices.push('live')
  const viewer = []
  for (let at = 200 + random(1500); at < 12_000; at += 200 + random(1500)) {
    const choice = choices[random(choices.length)]
    viewer.push({ at, choice, place: random(1000) / 1000 })
  }
  return viewer
}

export function verdict(kind, space, result, lost) {
  const report = judge(0, kind, space, result)
  if (!report.checked) report.problems.push('no pictures checked')
  if (kind.live) {
    if (!(result.liveProgress > 1.5)) report.problems.push('it does not play live')
  } else if (!result.ended) report.problems.push('it does not end')
  else if (!lost?.last && !(result.last >= SECONDS / PICTURE - 3))
    report.problems.push(`it ended with picture ${result.last}`)
  return report
}

async function session(program, origin, seed) {
  const kind = KINDS[seed % KINDS.length]
  const space = origin.space('storm' + seed)
  const lost = loss(generator(seed + 2_000_000), kind)
  const storm = weather(generator(seed + 1_000_000), kind, lost)
  let calm = false
  space.weather = (server, file) => {
    if (server === 'viewer') {
      if (file === 'begins') space.start = Date.now()
      calm = file === 'waits'
      return { status: 204 }
    }
    if (!calm) return storm(server, file)
    return lost?.hits(file) ? lost.trouble : undefined
  }
  const viewer = actions(seed, kind.live)
  const args = [
    'storm',
    space.url,
    kind.path,
    String(kind.live ? 0 : SECONDS),
    JSON.stringify(viewer),
  ]
  let result
  try {
    const { stdout } = await promisify(execFile)(program, args, { timeout: 90_000 })
    result = JSON.parse(stdout)
    result.moments = result.moments.map(({ at, time, state, ahead, rate }) => [
      at,
      time,
      state,
      ahead,
      rate,
    ])
  } catch (error) {
    result = { pictures: [], moments: [], errors: [error.message], actions: viewer }
  }
  const report = verdict(kind, space, result, lost)
  const outcome = { seed, path: kind.path, without: lost?.trouble.name, ...report }
  if (report.problems.length) {
    const log = space.log.map(({ at, server, file, trouble }) => ({ at, server, file, trouble }))
    const trace = { ...outcome, ...result, log }
    writeFileSync(`.lab/proof/storm/macos-${seed}.json`, JSON.stringify(trace))
  }
  return outcome
}

async function main() {
  const { values } = parseArgs({
    options: { sessions: { type: 'string', default: '9' }, seed: { type: 'string', default: '1' } },
  })
  const seed = Number(values.seed)
  const count = Number(values.sessions)
  if (![seed, count, seed + count].every(Number.isSafeInteger) || seed < 0 || count < 1)
    throw Error('Use a nonnegative seed and a positive number of sessions.')
  mkdirSync('.lab/proof/storm', { recursive: true })
  const program = build('packages/xvp-apple', 'storm')
  const origin = await faultOrigin()
  try {
    const sessions = []
    let pictures = 0
    for (let at = seed; at < seed + count; at++) {
      const outcome = await session(program, origin, at)
      sessions.push(outcome)
      pictures += outcome.checked
      const { path, checked, stalled, problems } = outcome
      const status = problems.length ? 'FAILED ' + problems.join('; ') : 'ok'
      console.log(`macOS ${at} ${path}: ${checked} pictures, waited ${stalled} ms, ${status}`)
      if (problems.length) process.exitCode = 1
    }
    writeFileSync(
      '.lab/proof/storm-macos.json',
      JSON.stringify({ pictures, sessions }, null, 2) + '\n',
    )
  } finally {
    origin.close()
  }
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main()
