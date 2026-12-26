import assert from 'node:assert/strict'
import test from 'node:test'
import { receiverReport } from './mac-receiver.mjs'

const visible = 'XVP Mac display visibility=visible'
const first = 'XVP RECEIVER pause=3.004 clock=0.187'
const second = 'XVP RECEIVER pause=8.011 clock=0.189'
const loss = 'XVP RECEIVER second=9 newDrops=2 total=546'
const row =
  'XVP RECEIVER route=cpu background=true audio=5633 lateAudio=0 delivered=7210 late=0 worst=0.055 total=7210 drops=2 corrupt=0 checks=122 cpuNS=72500000000 peak=311000000 energyNJ=12400000000 wakeups=24556'
const end = 'XVP RECEIVER finished backgroundClean=false'
const raw = [visible, first, second, loss, row, end].join('\n')
const run = (log) => receiverReport(log, 'cpu', 'long')

test('receiver retains all drop intervals and separates losses at final sampling', () => {
  const failed = run(raw.replace('drops=2', 'drops=3'))
  assert.ok(!failed.pass)
  assert.equal(failed.runs[0].losses[0].newDrops, 2)
  assert.equal(failed.runs[0].afterLastTick, 1)
  const clean = run(
    raw.replace(loss, '').replace('drops=2', 'drops=0').replace('Clean=false', 'Clean=true'),
  )
  assert.ok(clean.pass)
})

test('receiver rejects route swaps, missing controls and inconsistent totals', () => {
  for (const changed of [
    raw.replace('route=cpu', 'route=vt'),
    raw.replace(second, ''),
    raw.replace('0.189', '0.001'),
    raw.replace('Clean=false', 'Clean=true'),
    raw.replace('checks=122', 'checks=120'),
    raw.replace('drops=2', 'drops=1'),
    raw.replace('total=7210', 'total=7250'),
    raw.replace('late=0', 'late=1'),
    raw.replace('peak=311000000', 'peak=NaN'),
    raw.replace(loss, loss + '\n' + loss),
    raw.replace('second=9', 'second=4'),
    raw + '\n' + end,
    raw.replace(visible, 'INVALID occluded'),
    raw.replace(end, ''),
  ])
    assert.throws(() => run(changed))
})

test('short receiver gate reports main-actor losses without crediting them as successes', () => {
  const sample = row
    .replace('checks=122', 'checks=14')
    .replace('5633', '565')
    .replaceAll('7210', '730')
  const trials = [false, true, true, false].map((bg) =>
    [
      visible,
      first,
      second,
      bg
        ? sample.replace('drops=2', 'drops=0')
        : sample.replace('background=true', 'background=false'),
    ].join('\n'),
  )
  const report = receiverReport(
    [...trials, end.replace('false', 'true')].join('\n'),
    'cpu',
    'short',
  )
  assert.ok(report.pass)
  assert.deepEqual(
    report.runs.map((r) => r.pass),
    [false, true, true, false],
  )
})

test('AVAssetReader requires sample coverage and cannot stand in for XVP output', () => {
  const apple = raw.replace(
    row,
    'XVP RECEIVER nativePCM=5761024\n' +
      row.replace('route=cpu', 'route=asset').replace('audio=5633', 'audio=1588'),
  )
  const check = (log) => receiverReport(log, 'asset', 'long')
  const result = check(apple)
  assert.equal(result.runs[0].nativePCM, 5761024)
  assert.equal(result.pass, false)
  assert.throws(() => check(apple.replace('5761024', '5759999')))
  assert.throws(() => check(apple.replace('audio=1588', 'audio=0')))
  assert.throws(() => check(apple.replace('nativePCM', 'other')))
  assert.throws(() => check(raw))
  assert.throws(() => run(apple))
  assert.throws(() => run(raw.replace('audio=5633', 'audio=1588')))
})
