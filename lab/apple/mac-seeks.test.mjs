import assert from 'node:assert/strict'
import { test } from 'node:test'
import { compareSeeks, markedSeeks } from './mac-seeks.mjs'

function trial() {
  const lines = []
  for (const name of ['avc.mp4', 'bframes.mp4']) {
    for (let round = 0; round < 6; round++) {
      const order = ['cpu', 'vt', 'native']
      const rotate = Math.floor(round / 2)
      const block = [...order.slice(rotate), ...order.slice(0, rotate)]
      if (round % 2) block.reverse()
      for (const path of block) {
        for (let i = 0; i < 20; i++) {
          const n = round * 20 + i
          const id = (n * 47 + 81) % 120
          lines.push(
            'XVP SEEK ' +
              name +
              ' ' +
              path +
              ' round=' +
              round +
              ' target=' +
              id +
              ' picture=' +
              id +
              ' seekMS=' +
              (n + 1) +
              ' pictureMS=' +
              (n + 2),
          )
        }
      }
    }
  }
  lines.push(
    'Test pairedMarkedSeeks() passed after 8 seconds.',
    'Test run with 1 test in 1 suite passed after 8 seconds.',
  )
  return lines.join('\n')
}

test('marked seek percentiles keep independent paths and all presentation indices', () => {
  const results = markedSeeks(trial())
  assert.equal(results.length, 6)
  for (const row of results) {
    assert.deepEqual(row.seekMS, { n: 120, p50: 60, p95: 114, p99: 119 })
    assert.deepEqual(row.pictureMS, { n: 120, p50: 61, p95: 115, p99: 120 })
  }
})

test('inaccurate pictures, missing, reordered or invalid timings cannot pass', () => {
  const text = trial()
  for (const bad of [
    text.replace('picture=81', 'picture=80'),
    text.replace('cpu', 'native'),
    text.replace('seekMS=1 ', 'seekMS=3 '),
    text.replace('pictureMS=2', 'pictureMS=Infinity'),
    text.replace('passed', 'skipped'),
    text.split('\n').slice(1).join('\n'),
    text + '\nTest run failed',
  ])
    assert.throws(() => markedSeeks(bad))
})

test('Mac seek costs require all 36 blocks and preserve unavailable counters', () => {
  const withCost = { requireCosts: true }
  assert.throws(() => markedSeeks(trial(), withCost))
  let i = 0
  const log = trial().replace(/^XVP SEEK (\S+ \w+ round=\d+) .+$/gm, (line, group) => {
    i += 1
    return i % 20
      ? line
      : line +
          '\nXVP COST ' +
          group +
          ' cpuNS=' +
          i +
          ' processEnergyNJ=unavailable interruptWakeups=5'
  })
  const rows = markedSeeks(log, withCost)
  for (const row of rows) assert.equal(row.blocksOf20.length, 6)
  assert.deepEqual(rows[0].blocksOf20[0], { cpuNS: 20, energyNJ: null, wakeups: 5 })
  assert.throws(() => markedSeeks(log.replace('XVP COST avc.mp4 cpu', 'XVP COST avc.mp4 vt')))
  assert.throws(() => markedSeeks(log.replace('cpuNS=20 ', 'cpuNS=0 ')))
  assert.throws(() => markedSeeks(log.replace('XVP COST ', '')))
  const group = Array.from({ length: 6 }, (_, run) =>
    log.replaceAll('interruptWakeups=5', 'interruptWakeups=' + run),
  )
  const { before, after } = compareSeeks(group)
  assert.equal(before[0].pictureMS.n, 360)
  assert.equal(before[0].wakeups, 42)
  assert.equal(after[0].wakeups, 48)
  assert.equal(after[0].energyNJ, null)
  assert.throws(() => compareSeeks(group.slice(1)))
  assert.throws(() => compareSeeks(group.with(4, group[0])))
})
