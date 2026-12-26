import assert from 'node:assert/strict'
import { test } from 'node:test'
import { directSoak } from './apple-soak.mjs'

const trace = [1, 31, 61, 91, 120].map((s, i) =>
  [
    'XVP SOAK seconds=' + s,
    'position=' + (63 + s),
    'edge=' + (64 + s + i),
    'delay=' + (1 + i),
    'state=playing stagnant=0 buffering=0',
    'video=' + 24 * s,
    'audio=' + 47 * s,
    'gaps=0/0 worst=0/0 skew=0.01 drift=0.22 peakReserve=22 peakInterval=0.31',
    'audioLead=0.8 videoLead=0.8 bytes=8000 baseline=7000 peak=9100 vt=0 drops=0 corrupt=0',
  ].join(' '),
)
const raw = [
  ...trace,
  'XVP SOAK stalls=0 stalledMs=0',
  'XVP SOAK shutdown bytes=7400 seconds=120',
  'Test rollingLiveSoak() passed after 120 seconds.',
  'Test run with 1 test in 1 suite passed after 120 seconds.',
].join('\n')
const check = (text) => directSoak(text, 'reserve', 120)

test('Apple direct join separates interval maxima, sampled edge and retained memory', () => {
  const r = check(raw)
  assert.equal(r.passed, true)
  assert.equal(r.peakGrowth, 2100)
  assert.equal(r.shutdownGrowth, 400)
  assert.equal(r.maxVideoSubmitInterval, 0.31)
  assert.deepEqual(r.sampledEdgeDelay, { min: 1, p50: 3, p95: 5, p99: 5, max: 5 })
  assert.equal(
    directSoak(raw.replaceAll('peakReserve=22', 'peakReserve=0'), 'ordinary', 120).passed,
    true,
  )
})

test('incomplete Apple trials, repeated checkpoints and mislabeled routes cannot pass', () => {
  for (const bad of [
    raw.replace(trace[2], ''),
    raw.replace(trace[2], trace[1]),
    raw.replace('delay=1', 'delay=99'),
    raw.replace('seconds=31', 'seconds=NaN'),
    raw.replace('bytes=8000', 'bytes=8000 bytes=12'),
    raw.replace('peakReserve=22', 'peakReserve=25'),
    raw.replaceAll('peakReserve=22', 'peakReserve=0'),
    raw.replace('stalls=0', 'unknown=0'),
    raw.replace('shutdown', 'truncated'),
  ])
    assert.throws(() => check(bad))
  assert.throws(() => directSoak(raw, 'ordinary', 120))
  assert.throws(() => directSoak(raw, 'reserve'))
})

test('a later good checkpoint never clears a stall, loss or failed test', () => {
  for (const [key, value] of [
    ['drops', '1'],
    ['stalledMs', '8'],
    ['gaps', '1/0'],
    ['corrupt', '1'],
    ['state', 'buffering'],
    ['vt', '1'],
  ]) {
    const bad = raw.replace(new RegExp(key + '=\\S+'), key + '=' + value)
    assert.equal(check(bad).passed, false)
  }
  assert.equal(check(raw.replace('passed', 'failed')).passed, false)
  assert.equal(check(raw.split('Test run with')[0]).passed, false)
})
