import assert from 'node:assert/strict'
import test from 'node:test'
import { scoreMotion } from './mac-window/score.mjs'

const schedule = (targets) => targets.map((target, i) => ({ target, at: i + 5 }))
const paused = {
  mode: 'paused',
  launch: 0,
  stop: 9,
  seeks: schedule([180, 60, 240, 0]),
  frames: [
    [0, 1],
    [180, 5.25],
    [180, 5.3],
    [60, 6.1],
    [240, 7.1],
    [0, 8.05],
  ],
}

test('marks distinguish exact paused arrival from stale, blank and late regressions', () => {
  const score = scoreMotion(paused)
  assert.ok(score.seeks.every((s) => s.clean))
  assert.equal(score.seeks[0].exactMs, 250)
  for (const observation of [
    [7, 5.1],
    [-1, 5.1],
    [0, 5.8],
  ]) {
    const frames = [...paused.frames, observation].sort((a, b) => a[1] - b[1])
    const [first] = scoreMotion({ ...paused, frames }).seeks
    assert.equal(first.clean, false)
    assert.equal(first.exactMs, 250)
  }
  const frames = paused.frames.filter(([n]) => n !== 180)
  assert.equal(scoreMotion({ ...paused, frames }).seeks[0].exactMs, null)
})

test('motion counts independent missed marks and scales process time using mach clock units', () => {
  const trace = {
    mode: 'playing',
    launch: 0,
    stop: 9,
    seeks: schedule([60, 180, 0, 240]),
    frames: [
      [0, 0.2],
      ...Array.from({ length: 181 }, (_, i) => [60 + i, 1 + i / 60]),
      [61, 5.1],
      [180, 6.2],
      [0, 7.1],
      [240, 8.1],
    ],
    costs: [
      [1, 0, 0, 524288, 0],
      [4, 72e6, 12e6, 1048576, 9],
    ],
    timebase: [125, 3],
  }
  trace.frames[2][0] = -1
  trace.frames[5][0] = 62
  const result = scoreMotion(trace)
  assert.equal(result.seeks[0].exactMs, null)
  assert.equal(result.motion.backwards, 1)
  assert.equal(result.motion.unreadable, 1)
  assert.deepEqual(result.motion.unseen, [61, 64])
  assert.equal(result.motion.cpuPercent, 100)
  assert.equal(result.motion.estimatedMilliwatts, 4)
  assert.equal(result.motion.peakMiB, 1)
  assert.equal(result.motion.wakeupsPerSecond, 3)
  assert.throws(() => scoreMotion({ ...trace, costs: [] }))
  assert.throws(() => scoreMotion({ ...trace, frames: trace.frames.toReversed() }))
  assert.throws(() => scoreMotion({ ...trace, frames: trace.frames.slice(0, 170) }))
})

test('two-minute comparison counts every wrap and refuses a missing cycle', () => {
  const trace = {
    mode: 'sustained',
    launch: 0,
    stop: 123,
    seeks: [],
    frames: Array.from({ length: 7320 }, (_, i) => [i % 360, i / 60]),
    costs: Array.from({ length: 122 }, (_, i) => [i, i * 1000, i * 30, 2048, i * 2]),
    timebase: [1, 1],
  }
  const clean = scoreMotion(trace).motion
  assert.deepEqual(clean.range, [60, 7260])
  assert.equal(clean.seconds, 120)
  assert.deepEqual(clean.unseen, [])
  assert.equal(clean.backwards, 0)
  assert.equal(trace.frames[360][0], 0)
  const missing = trace.frames.filter((_, i) => i !== 3600)
  assert.deepEqual(scoreMotion({ ...trace, frames: missing }).motion.unseen, [3600])
  const gap = trace.frames.filter((_, i) => i < 3600 || i >= 3960)
  assert.throws(() => scoreMotion({ ...trace, frames: gap }), /ambiguous/)
})
