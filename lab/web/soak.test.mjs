import test from 'node:test'
import assert from 'node:assert/strict'
import { strictSoak } from './soak.mjs'

const sample = {
  observedMs: 30000,
  drops: 0,
  retries: 0,
  playheadMs: 29950,
  bufferingEvents: 0,
  elementReplacements: 0,
}
const run = {
  status: 'pass',
  observedMs: 60001,
  drops: 0,
  bufferingEvents: 0,
  elementReplacements: 0,
  samples: [sample, { ...sample, observedMs: 60001 }],
}

test('strict soak reports the first affected sample even when the last is clean', () => {
  assert.equal(strictSoak(run, 60), run)
  assert.equal(strictSoak({ ...run, firstDrop: [{ elapsedMs: 540 }] }, 60).status, 'fail')
  for (const key of ['drops', 'retries', 'bufferingEvents', 'elementReplacements']) {
    const bad = { ...run, samples: [{ ...sample, [key]: 1 }, run.samples[1]] }
    const result = strictSoak(bad, 60)
    assert.equal(result.status, 'fail')
    assert.ok(result.reason.includes(key + ' at 30000 ms'))
    assert.equal(result.samples, bad.samples)
    assert.equal(strictSoak({ ...run, [key]: 1 }, 60).status, 'fail')
  }
})
test('strict soak rejects incomplete metrics and preserves prior failures and raw TS', () => {
  for (const patch of [
    { observedMs: 59000 },
    { samples: [] },
    { samples: [{ ...sample, drops: undefined }] },
    { drops: NaN },
  ])
    assert.equal(strictSoak({ ...run, ...patch }, 60).status, 'fail')
  const failed = { ...run, status: 'fail', reason: 'Missing sound during live soak' }
  assert.equal(strictSoak(failed, 60), failed)
  const ts = {
    status: 'pass',
    drops: 0,
    observedMs: 60000,
    samples: [{ observedMs: 60000, drops: 0, retries: 0 }],
  }
  assert.equal(strictSoak(ts, 60), ts)
})
