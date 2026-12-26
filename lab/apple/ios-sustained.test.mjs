import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { audit } from './ios-sustained.mjs'

const header =
  'XVP 4K60 simulator open=0.292s requestedHardware=true offscreen, no physical decoder, display or power verification. CPU 100% = one core.'
const first =
  'XVP 4K60 wall=1.04 clock=0.961 state=playing video=61 VT=0 CPUframes=61 PCM=50 ends=1.017/1.066 maxSkew=0.049 errors=0/0 renderer=61 dropped=0 corrupted=0 processCPU=41.5% footprint=110000000 thermal=0'
const last =
  'XVP 4K60 wall=5.127 clock=5.047 state=playing video=307 VT=246 CPUframes=61 PCM=242 ends=5.117/5.162 maxSkew=0.052 errors=0/0 renderer=305 dropped=3 corrupted=0 processCPU=139.7% footprint=100000000 thermal=1'
const end = '✔ Test sustained4K60Playback() passed after 6.037 seconds.'
const log = [header, first, last, end].join('\r\n')
const run = (text) => audit(text, { seconds: 5 })
const hostLog = (decoder, text = log, host = 'macos') =>
  text.replace(
    'simulator open=0.292s requestedHardware=true',
    `host=${host} decoder=${decoder} open=0.292s requestedHardware=${decoder !== 'cpu'}`,
  )
const cpu = log.replace('VT=246 CPUframes=61', 'VT=0 CPUframes=307')
const vt = log
  .replace('VT=0 CPUframes=61', 'VT=61 CPUframes=0')
  .replace('VT=246 CPUframes=61', 'VT=307 CPUframes=0')
const measured = hostLog('automatic')
  .replace(first, first + ' processEnergyNJ=1000000000 interruptWakeups=5')
  .replace(last, last + ' processEnergyNJ=6000000000 interruptWakeups=34')

test('cumulative samples stay separate from renderer and test-process measurements', () => {
  const report = run('\x1b[32m' + log + '\x1b[0m')
  assert.equal(report.ok, true)
  assert.equal(report.openSeconds, 0.292)
  assert.equal(report.host, 'ios-simulator')
  assert.equal(report.decoder, 'automatic')
  assert.equal(report.observedDecoder, 'mixed')
  assert.equal(report.samples, 2)
  assert.deepEqual(report.thermalStates, ['nominal', 'fair'])
  assert.deepEqual(report.summary, {
    wallSeconds: 5.127,
    clockSeconds: 5.047,
    clockRatio: 5.047 / 5.127,
    submissions: { videoFrames: 307, videoToolboxFrames: 246, cpuFrames: 61, pcmBuffers: 242 },
    renderer: { totalFrames: 305, droppedFrames: 3, corruptedFrames: 0 },
    maxSubmittedSkewSeconds: 0.052,
    sampledMaxFootprintBytes: 110000000,
    finalProcessCPUPercent: 139.7,
  })
})

test('offscreen macOS logs report both requested and observed paths', () => {
  for (const [decoder, text, observed] of [
    ['cpu', cpu, 'cpu'],
    ['videotoolbox', vt, 'videotoolbox'],
    ['automatic', log, 'mixed'],
    ['automatic', cpu, 'cpu'],
  ]) {
    const report = audit(hostLog(decoder, text), { seconds: 5, host: 'macos', decoder })
    assert.equal(report.ok, true)
    assert.equal(report.host, 'macos')
    assert.equal(report.decoder, decoder)
    assert.equal(report.observedDecoder, observed)
    assert.match(report.scope, /Offscreen macOS host/)
    assert.ok(!report.scope.includes('Simulator'))
    assert.ok(!('processEnergyNanojoules' in report.summary))
    assert.ok(!('processInterruptWakeups' in report.summary))
  }
  const sim = hostLog('automatic', cpu).replace('host=macos', 'host=ios-simulator')
  assert.equal(run(sim).ok, true)
  assert.equal(run(sim).host, 'ios-simulator')
})

test('tvOS labels separate devices and simulators and preserve offscreen and decoder limits', () => {
  for (const host of ['tvos-simulator', 'tvos-device']) {
    for (const [decoder, text, observed] of [
      ['automatic', log, 'mixed'],
      ['automatic', cpu, 'cpu'],
      ['cpu', cpu, 'cpu'],
      ['videotoolbox', vt, 'videotoolbox'],
    ]) {
      const report = audit(hostLog(decoder, text, host), { seconds: 5, host, decoder })
      assert.equal(report.ok, true)
      assert.equal(report.host, host)
      assert.equal(report.observedDecoder, observed)
      assert.match(
        report.scope,
        host === 'tvos-device' ? /Offscreen tvOS device/ : /Offscreen tvOS Simulator/,
      )
      assert.ok(!('processEnergyNanojoules' in report.summary))
    }
    assert.equal(run(hostLog('videotoolbox', cpu, host)).ok, false)
    assert.equal(run(hostLog('cpu', vt, host)).ok, false)
    assert.equal(run(hostLog('cpu', cpu, host).replace('offscreen,', 'window,')).ok, false)
    assert.equal(run(measured.replace('host=macos', 'host=' + host)).ok, false)
    assert.equal(audit(log, { seconds: 5, host }).ok, false)
  }
  assert.equal(run(hostLog('cpu', cpu, 'tvos')).ok, false)
})

test('a windowed result requires a matching Mac test and a completed run', () => {
  const windowed = measured.replace('offscreen,', 'window,')
  const options = { seconds: 5, surface: 'window' }
  const report = audit(windowed, options)
  assert.equal(report.ok, true)
  assert.match(report.scope, /Windowed macOS host/)
  assert.equal(audit(measured, options).ok, false)
  assert.equal(audit(windowed.replace(end, ''), options).ok, false)
  assert.equal(
    audit(
      hostLog('cpu', cpu)
        .replace('offscreen,', 'window,')
        .replace('host=macos', 'host=ios-simulator'),
      options,
    ).ok,
    false,
  )
})

test('macOS reports final test-process deltas and preserves unavailable values', () => {
  const report = run(measured)
  assert.equal(report.ok, true)
  assert.equal(report.summary.processEnergyNanojoules, 6_000_000_000)
  assert.equal(report.summary.processInterruptWakeups, 34)
  assert.match(report.scope, /test-process counter deltas/)
  assert.match(report.scope, /do not measure whole-machine energy/)
  const partial = run(
    measured
      .replace('6000000000', 'unavailable')
      .replaceAll(/interruptWakeups=\d+/g, 'interruptWakeups=0'),
  )
  assert.equal(partial.summary.processEnergyNanojoules, null)
  assert.equal(partial.summary.processInterruptWakeups, 0)
  const missing = run(
    measured.replaceAll(/(processEnergyNJ|interruptWakeups)=\d+/g, '$1=unavailable'),
  )
  assert.equal(missing.summary.processEnergyNanojoules, null)
  assert.equal(missing.summary.processInterruptWakeups, null)
})

test('reject mixed, invalid and decreasing process counters', () => {
  for (const text of [
    measured.replace('host=macos', 'host=ios-simulator'),
    measured.replace(' interruptWakeups=34', ''),
    measured.replace(' processEnergyNJ=6000000000 interruptWakeups=34', ''),
    measured.replace(' processEnergyNJ=1000000000 interruptWakeups=5', ''),
    measured.replace('6000000000', '9007199254740992'),
    measured.replace('6000000000', '999999999'),
    measured.replace('interruptWakeups=34', 'interruptWakeups=4'),
    measured.replace('interruptWakeups=34', 'interruptWakeups=5.1'),
    measured.replace('interruptWakeups=34', 'interruptWakeups=-1'),
  ])
    assert.equal(run(text).ok, false, text)
})

test('pinned runs reject fallback or conflicting metadata', () => {
  for (const text of [
    hostLog('cpu'),
    hostLog('videotoolbox'),
    hostLog('cpu', vt),
    hostLog('videotoolbox', cpu),
    hostLog('cpu', cpu).replace('requestedHardware=false', 'requestedHardware=true'),
    hostLog('automatic').replace('offscreen', 'onscreen'),
    hostLog('unknown'),
  ])
    assert.equal(run(text).ok, false, text)
  assert.equal(audit(log, { seconds: 5, host: 'macos' }).ok, false)
  assert.equal(audit(hostLog('automatic', vt), { seconds: 5, decoder: 'videotoolbox' }).ok, false)
})

test('unavailable readings remain null and cannot imply zero drops', () => {
  const report = run(
    log.replaceAll(/(renderer|dropped|corrupted|footprint)=\d+/g, '$1=unavailable'),
  )
  assert.equal(report.ok, true)
  assert.equal(report.summary.sampledMaxFootprintBytes, null)
  assert.deepEqual(report.summary.renderer, {
    totalFrames: null,
    droppedFrames: null,
    corruptedFrames: null,
  })
  assert.match(report.scope, /physical acceleration/)
})

test('reject incomplete, mixed and unsuccessful tests even with a passing footer', () => {
  for (const text of [
    log.replace(header, ''),
    log.replace(first, ''),
    log.replace(last, ''),
    log.replace(end, ''),
    log.replace('passed', 'failed'),
    log.replace('passed', 'skipped'),
    'Test sustained4K60Playback() recorded an issue\n' + log,
    log + '\n' + first,
    header + '\n' + log,
    log.replace(first, first + '\n' + first),
    log.replace('wall=5.127', 'wall=4.9'),
    log.replace('wall=5.127', 'wall=10'),
  ]) {
    const report = run(text)
    assert.equal(report.ok, false, text)
    assert.equal(report.summary, undefined)
    assert.ok(report.failures.length)
  }
  assert.equal(audit(log).ok, false)
  for (const seconds of [0, 4, 5.1, 121]) assert.throws(() => audit(log, { seconds }), /--seconds/)
})

test('reject inconsistent counters, invalid measurements and missed playback thresholds', () => {
  for (const [field, invalid] of [
    ['VT=246', 'VT=245'],
    ['PCM=242', 'PCM=49'],
    ['errors=0/0', 'errors=0/1'],
    ['state=playing', 'state=failed'],
    ['clock=5.047', 'clock=4.7'],
    ['5.117/5.162', '5.117/4.5'],
    ['maxSkew=0.052', 'maxSkew=0.5'],
    ['dropped=3', 'dropped=4'],
    ['renderer=305', 'renderer=205'],
    ['corrupted=0', 'corrupted=1'],
    ['thermal=1', 'thermal=4'],
    ['139.7%', '1e999%'],
    ['footprint=100000000', 'footprint=-1'],
    ['wall=5.127', 'wall=NaN'],
  ])
    assert.equal(run(log.replace(last, last.replace(field, invalid))).ok, false, invalid)
})

test('a non-multiple of five needs both the periodic and final checkpoints', () => {
  const tail = last
    .replace('5.127', '6.127')
    .replace('5.047', '6.047')
    .replace('307', '367')
    .replace('246', '306')
    .replace('242', '289')
    .replace('5.117/5.162', '6.117/6.162')
    .replace('305', '365')
  const text = log.replace(last, last + '\n' + tail)
  assert.equal(audit(text, { seconds: 6 }).ok, true)
  assert.equal(audit(text.replace(last, ''), { seconds: 6 }).ok, false)
})

test('CLI retains the run labels and fails on a short log under the 120 second default', (t) => {
  const cli = fileURLToPath(new URL('ios-sustained.mjs', import.meta.url))
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-sustained-'))
  t.after(() => rmSync(cwd, { force: true, recursive: true }))
  writeFileSync(join(cwd, 'run.log'), log)
  const invoke = (...args) =>
    spawnSync(process.execPath, [cli, ...args, 'run.log'], { cwd, encoding: 'utf8' })
  const pass = invoke('--seconds', '5', '--target', 'Test Simulator', '--revision', 'sample')
  assert.equal(pass.status, 0, pass.stderr)
  const report = JSON.parse(pass.stdout)
  assert.equal(report.target, 'Test Simulator')
  assert.equal(report.revision, 'sample')
  assert.match(report.logSHA256, /^[a-f0-9]{64}$/)
  const fail = invoke()
  assert.equal(fail.status, 1)
  assert.equal(JSON.parse(fail.stdout).seconds, 120)
  writeFileSync(join(cwd, 'run.log'), hostLog('videotoolbox', vt))
  assert.equal(invoke('--seconds', '5', '--host', 'macos', '--decoder', 'videotoolbox').status, 0)
  assert.equal(invoke('--seconds', '5', '--decoder', 'cpu').status, 1)
  writeFileSync(join(cwd, 'run.log'), hostLog('videotoolbox', vt, 'tvos-device'))
  assert.equal(
    invoke('--seconds', '5', '--host', 'tvos-device', '--decoder', 'videotoolbox').status,
    0,
  )
  assert.equal(invoke('--seconds', '5', '--host', 'tvos-simulator').status, 1)
})
