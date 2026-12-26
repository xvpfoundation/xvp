import assert from 'node:assert/strict'
import { test } from 'node:test'
import { windowComparison, windowReport } from './mac-window.mjs'

const log = (t) => 'XVP Trace ' + JSON.stringify(t) + '\n'
function trial() {
  const ticks = Array.from({ length: 13 }, (_, second) => ({
    second,
    frames: second * 60 + 7,
    drops: 0,
    corrupt: 0,
    reconnects: 0,
    wall: second + 0.1,
    clock: second + 0.1,
    cpuNS: second * 1000,
    width: 400,
    height: 225,
    refresh: 60,
    thermal: 0,
  }))
  const samples = []
  for (let i = 0; i < 720; i++) {
    const wall = Math.round((i * 1e6) / 60)
    for (const track of [0, 2])
      samples.push([wall, wall + 125000, wall, 16667, track, 1, 0, 0, 0, 0, 0])
  }
  return {
    checks: 15,
    ready: 0.1,
    contrast: 75,
    ticks,
    samples,
    stalls: [],
    states: ['loading', 'buffering', 'playing'],
    overflow: false,
    wrongSize: false,
    configuration: ['0', 'side', 'videotoolbox', 'normal', 'clean', 'live'],
  }
}

test('Mac trace distinguishes late submission, renderer drops and a held clock', () => {
  const t = trial()
  const clean = windowReport(log(t))
  assert.ok(clean.pass)
  assert.equal(clean.energyNJ, null)
  assert.equal(clean.video.count, 720)
  t.states.push('buffering', 'playing')
  assert.ok(!windowReport(log(t)).pass)
  t.states.splice(-2)
  t.samples[3][1] = 1000
  const late = windowReport(log(t))
  assert.equal(late.video.late, 1)
  assert.equal(late.drops, 0)
  assert.ok(!late.pass)
  t.samples[3][1] = t.samples[2][1]
  t.ticks.at(-1).drops = 1
  const drop = windowReport(log(t))
  assert.equal(drop.video.late, 0)
  assert.ok(!drop.pass)
  t.ticks.at(-1).drops = 0
  t.samples[4][5] = 0
  assert.ok(!windowReport(log(t)).pass)
})

test('Mac trace requires visibility, motion input, route and surface evidence', () => {
  for (const change of [
    (t) => t.checks--,
    (t) => (t.overflow = true),
    (t) => (t.wrongSize = true),
    (t) => (t.contrast = 5),
    (t) => (t.samples[1][4] = 1),
    (t) => (t.samples[1][7] = 1),
    (t) => (t.samples[2][0] = -1),
    (t) => (t.configuration[4] = 'stall'),
    (t) => (t.samples.length = 400),
    (t) => (t.ticks[5].frames = 3),
    (t) => t.ticks.pop(),
    (t) => (t.samples[5][6] = 2),
    (t) => (t.configuration[5] = 'uhd'),
  ]) {
    const t = trial()
    change(t)
    assert.throws(() => windowReport(log(t)))
  }
  const t = trial()
  assert.throws(() => windowReport(log(t) + log(t)))
  assert.throws(() => windowReport('INVALID hidden\n' + log(t)))
  assert.throws(() => windowReport(log(t), ['0', 'side', 'cpu', 'normal', 'clean', 'live']))
  t.configuration[3] = 'reserve'
  assert.ok(!windowReport(log(t)).pass)
  t.samples[1][7] = 8
  assert.ok(windowReport(log(t)).pass)
  t.samples[1][7] = 9
  assert.throws(() => windowReport(log(t)))
  t.samples[1][7] = 8
  for (const [field, limit] of [
    [8, 24 * 1024 * 1024],
    [9, 12],
    [10, 36 * 1024 * 1024],
  ]) {
    t.samples[1][field] = limit + 1
    assert.throws(() => windowReport(log(t)))
    t.samples[1][field] = limit
  }
  assert.ok(windowReport(log(t)).pass)
})

function stalledTrial() {
  const t = trial()
  t.configuration[4] = 'stall'
  for (const second of [3, 8]) {
    const wall = second * 1e6 + 101000
    const n = t.samples.findIndex((r) => r[0] >= wall)
    t.stalls.push([second, n, wall, wall + 187000, wall, wall + 187000])
    for (const row of t.samples.slice(n)) row[0] = Math.max(row[0], wall + 187000)
  }
  return t
}

test('Mac stall evidence must span both pauses without intervening submissions', () => {
  const t = stalledTrial()
  const report = windowReport(log(t))
  assert.equal(report.pauses.length, 2)
  assert.ok(report.pass)
  t.stalls[0][3]--
  assert.throws(() => windowReport(log(t)))
  t.stalls[0][3] += 2
  assert.throws(() => windowReport(log(t)))
})

test('Mac paired report retains failed trials, separates intervals and rejects substitutions', () => {
  const group = Array.from({ length: 6 }, (_, i) => {
    const t = stalledTrial()
    t.contrast += i
    if ([1, 2, 5].includes(i)) {
      t.configuration[3] = 'reserve'
      t.samples[1][7] = 2
    }
    for (const tick of t.ticks) {
      tick.footprint = 100 + i
      tick.wakeups = tick.second * 2
    }
    return t
  })
  for (const tick of group[0].ticks)
    tick.drops = (tick.second >= 4 ? 1 : 0) + (tick.second >= 6 ? 2 : 0)
  const report = windowComparison(group.map(log))
  assert.equal(report.pass, false)
  assert.equal(report.normal.passed, 2)
  assert.equal(report.normal.dropsInStallIntervals, 1)
  assert.equal(report.normal.dropsElsewhere, 2)
  assert.equal(report.reserve.passed, 3)
  assert.equal(report.reserve.peakBytes, 105)
  assert.equal(report.reserve.energyNJ, null)
  assert.equal(report.normal.wakeups, 72)
  const logs = group.map(log)
  assert.throws(() => windowComparison(logs.slice(1)))
  assert.throws(() => windowComparison(logs.toReversed()))
  assert.throws(() => windowComparison(logs.with(2, logs[1])))
  group[4].ticks[1].refresh = 100
  assert.throws(() => windowComparison(group.map(log)))
})
