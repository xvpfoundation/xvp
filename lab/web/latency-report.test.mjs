import assert from 'node:assert/strict'
import test from 'node:test'
import { distribution, latencyReport } from './latency-report.mjs'

test('nearest rank preserves zero and rejects invalid timings', () => {
  assert.equal(distribution([]), null)
  assert.deepEqual(distribution([0, 5, 4, 8]), { n: 4, p50: 4, p95: 8, p99: 8 })
  assert.deepEqual(distribution(Array.from({ length: 100 }, (_, i) => 100 - i)), {
    n: 100,
    p50: 50,
    p95: 95,
    p99: 99,
  })
  for (const n of [null, -1, Infinity, NaN]) assert.throws(() => distribution([n]))
})
test('paired runs keep failures, count missing timings and reject duplicates', () => {
  const header = {
    chrome: 'test',
    rounds: 1,
    stamped: true,
    manifests: { dash: 'hash' },
    versions: {},
  }
  const row = {
    protocol: 'dash',
    name: 'xvp',
    round: 1,
    totalMs: 50,
    openMs: 32,
    seeks: [{ seekMs: 8 }, { seekMs: 4 }],
    error: 'Motion check failed',
  }
  const other = { protocol: 'dash', name: 'baseline', round: 1, error: 'timeout' }
  const [a, b] = latencyReport([header, row, other])
  assert.equal(a.failed, 1)
  assert.equal(a.open.p95, 32)
  assert.equal(b.failed, 1)
  assert.equal(b.open, null)
  assert.throws(() => latencyReport([header, row]))
  assert.throws(() => latencyReport([header, row, row]))
})
test('channel changes require both directions, balanced load and clean shutdown', () => {
  const rows = [
    { name: 'test', rounds: 1 },
    ...Array.from({ length: 5 }, (_, i) => ({
      first: i === 0,
      id: i % 2,
      load: i % 4 >= 2,
      samples: [[i], [i + 10]],
    })),
    { forcedWorkers: 0 },
  ]
  const [, control, busy] = latencyReport(rows)
  assert.equal(control.picture.p95, 4)
  assert.equal(busy.motion.p95, 13)
  assert.throws(() => latencyReport(rows.slice(0, -1)))
  rows[2].load = true
  assert.throws(() => latencyReport(rows))
})
