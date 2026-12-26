import assert from 'node:assert/strict'
import test from 'node:test'
import { startupReport } from './ios-startup.mjs'

const measurements = []
for (const path of ['plain', 'native', 'reader']) {
  for (const load of [false, true]) {
    for (const lower of [85, 100, 70, 80, 40]) {
      measurements.push(
        `XVP FIRST path=${path} load=${load} lowerMs=${lower} upperMs=${lower + 150} samples=11 cores=${load ? 2.3 : 0.4}`,
      )
    }
  }
}
const log = measurements.join('\n') + '\n** TEST SUCCEEDED **'
test('startup keeps the interval and sample count for every route', () => {
  const results = startupReport(log)
  assert.equal(results.length, 6)
  for (const sample of results) {
    assert.equal(sample.n, 5)
    assert.equal(sample.medianLowerMs, 80)
    assert.equal(sample.medianUpperMs, 230)
    assert.equal(sample.worstUpperMs, 250)
  }
})
test('startup refuses missing, repeated, failed, unmeasured and unloaded trials', () => {
  for (const bad of [
    log.slice(log.indexOf('\n')),
    measurements[0] + '\n' + log,
    log.replace('SUCCEEDED', 'FAILED'),
    log.replace('cores=2.3', 'cores=0.9'),
    log.replace('lowerMs=85', 'lowerMs=NaN'),
    log.replace('upperMs=235', 'upperMs=40'),
    log + '\n: error: assertion failed',
  ]) {
    assert.throws(() => startupReport(bad))
  }
})
