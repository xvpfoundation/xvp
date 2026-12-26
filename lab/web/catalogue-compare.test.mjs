import { strict as assert } from 'node:assert'
import test from 'node:test'
import { compareCatalogue } from './catalogue-compare.mjs'

const index = {
  key: 'fixed',
  cases: [
    { id: 'video', video: 'h264' },
    { id: 'sound', video: 'none' },
  ],
}

function trials() {
  return ['a', 'b', 'b', 'a'].map((build, i) => ({
    build,
    mode: 'full',
    browser: 'test',
    version: '1',
    jobs: 1,
    repeat: 1,
    key: 'fixed',
    total: 3,
    started: new Date(100 * i).toISOString(),
    finished: new Date(100 * i + 99).toISOString(),
    results: [
      {
        id: 'video',
        expect: 'play',
        status: 'pass',
        decoder: 'test',
        readyMs: 10,
        frames: 18,
        motion: true,
        drops: 0,
        staleSeekFrames: 0,
        size: [128, 64],
        firstFrameMs: [1, 6, 8, 3][i],
        seekMs: 6,
      },
      {
        id: 'sound',
        readyMs: 6,
        peak: 0.1,
        expect: 'play',
        status: 'pass',
        seekMs: [9, 3, 5, 7][i],
      },
      { id: 'negative', expect: 'freeze', status: 'control', seekMs: 1100 },
    ],
  }))
}

test('pair each case across the same measured routes and exclude negative controls', () => {
  const {
    trials: runs,
    paired: [startup, seek],
  } = compareCatalogue(trials(), index)
  assert.equal(runs[0].seekMs.p95, 9)
  assert.equal(runs[1].firstFrameMs.n, 1)
  assert.deepEqual(startup.largestIncreases, [{ id: 'video', deltaMs: 5 }])
  assert.deepEqual(seek.largestDecreases, [{ id: 'sound', deltaMs: -4 }])
  assert.equal(seek.tied, 1)
})

test('incomplete, overlapping, unsuccessful or unmatched comparisons are invalid', () => {
  for (const change of [
    (r) => r.results.pop(),
    (r) => r.results.reverse(),
    (r) => r.jobs++,
    (r) => (r.key = 'other'),
    (r) => (r.version = '2'),
    (r) => (r.started = new Date(0).toISOString()),
    (r) => (r.results[0].drops = 1),
    (r) => (r.results[0].decoder = 'other'),
    (r) => (r.results[0].firstFrameMs = NaN),
    (r) => delete r.results[0].seekMs,
    (r) => (r.results[1].status = 'fail'),
    (r) => (r.results[2].status = 'pass'),
  ]) {
    const series = trials()
    change(series[2])
    assert.throws(() => compareCatalogue(series, index))
  }
})

test('matching measurement omissions cannot hide lost video or audio evidence', () => {
  for (const erase of [
    (r) => delete r.results[0].drops,
    (r) => delete r.results[0].firstFrameMs,
    (r) => delete r.results[1].peak,
  ]) {
    const series = trials()
    series.forEach(erase)
    assert.throws(() => compareCatalogue(series, index))
  }
  assert.throws(() => compareCatalogue(trials(), { ...index, key: 'wrong' }))
})
