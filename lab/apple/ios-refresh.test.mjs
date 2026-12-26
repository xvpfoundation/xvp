import assert from 'node:assert/strict'
import test from 'node:test'
import { auditRefresh } from './ios-refresh.mjs'

const run = (hint = true) =>
  ['rate-1.0', 'rate-1.25', 'rate-2.0', 'paused', 'resumed', 'disabled'].map((phase, i) => {
    const preferred = hint ? [48, 60, 48, 0, 48, 0][i] : 0
    return {
      phase,
      matched: hint,
      wall: [3, 6, 9, 9.3, 12.3, 13.3][i],
      position: [3, 6.75, 12.75, 24, 27, 28][i],
      ready: true,
      foreground: true,
      submitted: 70,
      dropped: 0,
      callbacks: preferred * 2,
      ...(preferred ? { source: 24, preferred, observed: preferred, longest: 1 / preferred } : {}),
    }
  })
const audit = (rows) => auditRefresh(Buffer.from(rows.map((row) => JSON.stringify(row)).join('\n')))
test('refresh audit separates a granted preference from a clean control', () => {
  assert.equal(audit(run()).ok, true)
  assert.equal(audit(run(false)).ok, true)
  const rows = run()
  rows[0].observed = 60
  const report = audit(rows)
  assert.equal(report.ok, false)
  assert.deepEqual(report.unmatched, ['rate-1.0'])
  assert.deepEqual(report.failures, [])
})
test('refresh audit requires all phases, foreground clocks, counters and hint teardown', () => {
  for (const [index, patch] of [
    [0, { longest: 0.11 }],
    [0, { ready: false }],
    [1, { wall: 10 }],
    [1, { observed: null }],
    [2, { position: 9 }],
    [2, { dropped: 1 }],
    [3, { callbacks: 1 }],
    [4, { foreground: false }],
    [5, { preferred: 48 }],
  ]) {
    const rows = run()
    Object.assign(rows[index], patch)
    assert.equal(audit(rows).ok, false)
  }
  assert.equal(audit(run().slice(1)).ok, false)
})
