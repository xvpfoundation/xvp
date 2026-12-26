import assert from 'node:assert/strict'
import test from 'node:test'
import { audit } from './ios-visible.mjs'

const rows = Array.from({ length: 120 }, (_, i) => ({
  wall: i + 1.01,
  position: i + 1,
  videoPTS: i + 1.25,
  audioPTS: i + 1.3,
  foreground: true,
  ready: true,
  videoToolbox: false,
  state: 'playing',
  submitted: (i + 1) * 60 + 15,
  audio: (i + 1) * 47,
  retries: 0,
  renderer: (i + 1) * 60,
  dropped: 0,
  corrupted: 0,
  thermal: 0,
}))
const log = (samples) => Buffer.from(samples.map((row) => JSON.stringify(row)).join('\n'))

test('cumulative drops are attributed to the first affected intervals', () => {
  const result = audit(log(rows.map((r, i) => ({ ...r, dropped: i < 2 ? 0 : i < 99 ? 3 : 5 }))))
  assert.equal(result.ok, false)
  assert.deepEqual(result.dropIntervals, [
    { second: 3, additionalDrops: 3 },
    { second: 100, additionalDrops: 2 },
  ])
})

test('foreground 4K60 needs all 120 observations with clean progress', () => {
  assert.equal(audit(log(rows)).ok, true)
  assert.equal(audit(log(rows.slice(0, -1))).ok, false)
  for (const patch of [
    { foreground: false },
    { ready: false },
    { videoToolbox: true },
    { retries: 1 },
    { dropped: 1 },
    { corrupted: 1 },
    { audio: 1 },
    { position: null },
    { renderer: undefined },
    { wall: 102 },
    { submitted: 100 },
    { videoPTS: 0 },
    { state: 'buffering' },
  ]) {
    const report = audit(log(rows.map((row, i) => (i === 99 ? { ...row, ...patch } : row))))
    assert.equal(report.ok, false)
    assert.equal(report.failures[0].second, 100)
  }
})
