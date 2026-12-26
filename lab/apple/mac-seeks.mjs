// Reads the log of the Swift test pairedMarkedSeeks and compares how fast each decoder seeks.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { stripVTControlCharacters } from 'node:util'

const orders = [
  'cpu vt native',
  'native vt cpu',
  'vt native cpu',
  'cpu native vt',
  'native cpu vt',
  'vt cpu native',
]
function distribution(values) {
  const sorted = [...values].sort((a, b) => a - b)
  const rank = (q) => sorted[Math.ceil(sorted.length * q) - 1]
  return { n: sorted.length, p50: rank(0.5), p95: rank(0.95), p99: rank(0.99) }
}

// The log contains one row per requested picture, in actual execution order.
// Validate the two media and all permutations before reporting percentiles.
function readSeeks(log, requireCosts) {
  const text = stripVTControlCharacters(log)
  assert.doesNotMatch(text, /recorded an issue|Test .* failed|Test pairedMarkedSeeks\(\) skipped/)
  assert.match(text, /Test pairedMarkedSeeks\(\) passed after/)
  assert.match(text, /Test run with 1 test in 1 suite passed after/)
  const lines = text.split('\n').filter((line) => line.startsWith('XVP SEEK '))
  assert.equal(lines.length, 720)
  const costs = text.split('\n').filter((line) => line.startsWith('XVP COST '))
  if (requireCosts || costs.length) assert.equal(costs.length, 36, 'Missing resource counters')
  const results = []
  let cursor = 0
  for (const name of ['avc.mp4', 'bframes.mp4']) {
    const routes = new Map()
    for (const [round, order] of orders.entries()) {
      for (const path of order.split(' ')) {
        if (!routes.has(path)) routes.set(path, { seek: [], picture: [], costs: [] })
        const r = routes.get(path)
        for (let i = 0; i < 20; i++) {
          const index = ((round * 20 + i) * 47 + 81) % 120
          const prefix =
            'XVP SEEK ' +
            name +
            ' ' +
            path +
            ' round=' +
            round +
            ' target=' +
            index +
            ' picture=' +
            index +
            ' '
          const line = lines[cursor++]
          assert.ok(
            line.startsWith(prefix),
            'Missing, out-of-order or incorrect marked picture at ' + cursor,
          )
          const times = /^seekMS=(\S+) pictureMS=(\S+)$/.exec(line.slice(prefix.length))
          assert.ok(times)
          const [seek, picture] = times.slice(1).map(Number)
          assert.ok(
            Number.isFinite(seek) && seek > 0 && Number.isFinite(picture) && picture >= seek,
          )
          r.seek.push(seek)
          r.picture.push(picture)
        }
        if (costs.length) {
          const line = costs[cursor / 20 - 1]
          const prefix = 'XVP COST ' + name + ' ' + path + ' round=' + round + ' '
          assert.ok(line.startsWith(prefix), 'Wrong cost group')
          const values =
            /^cpuNS=(\d+) processEnergyNJ=(\d+|unavailable) interruptWakeups=(\d+|unavailable)$/.exec(
              line.slice(prefix.length),
            )
          assert.ok(values, 'Invalid resource counters')
          const [cpuNS, energyNJ, wakeups] = values.slice(1).map((v) => {
            if (v === 'unavailable') return null
            assert.ok(Number.isSafeInteger(Number(v)))
            return Number(v)
          })
          assert.ok(cpuNS > 0)
          r.costs.push({ cpuNS, energyNJ, wakeups })
        }
      }
    }
    for (const [path, r] of routes) {
      results.push({ name, path, ...r })
    }
  }
  return results
}

export function markedSeeks(log, { requireCosts = false } = {}) {
  return readSeeks(log, requireCosts).map(({ name, path, seek, picture, costs }) => ({
    name,
    path,
    seekMS: distribution(seek),
    pictureMS: distribution(picture),
    ...(costs.length ? { blocksOf20: costs } : {}),
  }))
}

// Each run uses every decoder permutation. Alternate builds across runs.
// Pool the 360 individual observations per clip, build and decoder.
export function compareSeeks(logs) {
  assert.equal(logs.length, 6)
  const runs = logs.map((log) => readSeeks(log, true))
  assert.equal(new Set(runs.map((run) => JSON.stringify(run))).size, 6, 'Repeated seek trace')
  const combine = (indices) =>
    runs[0].map(({ name, path }, i) => {
      const trials = indices.map((index) => runs[index][i])
      const blocks = trials.flatMap((r) => r.costs)
      const total = (key) =>
        blocks.some((b) => b[key] === null) ? null : blocks.reduce((sum, b) => sum + b[key], 0)
      return {
        name,
        path,
        seekMS: distribution(trials.flatMap((r) => r.seek)),
        pictureMS: distribution(trials.flatMap((r) => r.picture)),
        cpuNS: total('cpuNS'),
        energyNJ: total('energyNJ'),
        wakeups: total('wakeups'),
      }
    })
  return { before: combine([0, 3, 4]), after: combine([1, 2, 5]) }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2)
  const compare = args[0] === '--compare'
  assert.ok(compare || args.length === 1 || (args.length === 2 && args[1] === '--costs'))
  const result = compare
    ? compareSeeks(args.slice(1).map((file) => readFileSync(file, 'utf8')))
    : markedSeeks(readFileSync(args[0], 'utf8'), { requireCosts: args.length === 2 })
  console.log(JSON.stringify(result, null, 2))
}
