import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { audit } from './ios-benchmark.mjs'

const rows = Array.from({ length: 8 }, (_, index) => {
  const pair = Math.floor(index / 2)
  const order = index % 2
  const cpu = pair % 2 === order
  return {
    pair,
    order,
    path: cpu ? 'rust-cpu' : 'avplayer',
    openMs: (cpu ? [4, 5, 80, 81] : [1, 2, 3, 100])[pair],
    clock200Ms: 350,
    pausedSeekMs: 12,
    seekErrorMs: 0.4,
    processCPUMs: 800,
    thermalState: pair,
  }
})
const end = '✔ Test pairedLocalPlayback() passed after 8.500 seconds.'
const log = (trials, footer = end) =>
  [...trials.map((row) => 'XVP BENCH ' + JSON.stringify(row)), footer].join('\r\n')
const run = (trials, footer) => audit(log(trials, footer), { pairs: 4 })
const instrumentedRows = (decoder, host = 'macos') =>
  rows.map((row) => {
    if (row.path === 'avplayer') return { ...row, host }
    const cpu = decoder === 'cpu'
    return {
      ...row,
      host,
      path: 'rust-' + decoder,
      submissions: { cpuFrames: cpu ? 15 : 0, videoToolboxFrames: cpu ? 0 : 17 },
    }
  })

test('paired deltas are calculated before sorting either path', () => {
  const report = run(rows)
  assert.equal(report.ok, true)
  assert.equal(report.host, null)
  assert.equal(report.submissions, null)
  assert.deepEqual(report.medians.openMs, {
    pairs: 4,
    'rust-cpu': 42.5,
    avplayer: 2.5,
    pairedDelta: 3,
  })
  assert.equal(report.medians.processCPUMs.avplayer, 800)
  assert.deepEqual(report.timings.openMs, {
    'rust-cpu': { count: 4, p50: 42.5, p95: 81, p99: 81 },
    avplayer: { count: 4, p50: 2.5, p95: 100, p99: 100 },
  })
  assert.equal(run(rows.slice(1)).timings, undefined)
  assert.equal(report.medians.footprintBefore.pairs, 0)
  assert.equal(report.medians.footprintBefore.pairedDelta, null)
  assert.deepEqual(report.thermalStates['rust-cpu'], ['nominal', 'fair', 'serious', 'critical'])
  assert.match(report.scope, /test process/)
})

test('host and reader path follow each measured pair, independently of CLI labels', () => {
  for (const decoder of ['cpu', 'videotoolbox']) {
    const report = audit(log(instrumentedRows(decoder)), { pairs: 4, host: 'macos', decoder })
    assert.equal(report.ok, true)
    assert.equal(report.host, 'macos')
    assert.equal(report.decoder, decoder)
    assert.deepEqual(report.submissions, {
      cpuFrames: decoder === 'cpu' ? 60 : 0,
      videoToolboxFrames: decoder === 'videotoolbox' ? 68 : 0,
    })
    assert.equal(report.medians.openMs['rust-' + decoder], 42.5)
    assert.equal(report.medians.openMs.pairedDelta, 3)
    assert.match(report.scope, /Offscreen macOS host/)
    assert.ok(!report.scope.includes('Simulator'))
  }
  const ios = rows.map((r) => ({ ...r, host: 'ios-device' }))
  assert.equal(run(ios).ok, true)
  assert.equal(run(ios).submissions, null)
  assert.equal(audit(log(rows), { pairs: 4, host: 'macos' }).ok, false)
  assert.equal(audit(log(instrumentedRows('cpu')), { pairs: 4, decoder: 'videotoolbox' }).ok, false)
})

test('iOS VideoToolbox trials require per-frame evidence on the selected host', () => {
  for (const host of ['ios-simulator', 'ios-device']) {
    const trials = instrumentedRows('videotoolbox', host)
    const check = (samples) => audit(log(samples), { pairs: 4, host, decoder: 'videotoolbox' })
    assert.equal(check(trials).ok, true)
    assert.equal(check(trials.map((row) => ({ ...row, submissions: undefined }))).ok, false)
    const mixed = { cpuFrames: 1, videoToolboxFrames: 16 }
    assert.equal(check([{ ...trials[0], submissions: mixed }, ...trials.slice(1)]).ok, false)
    assert.equal(check(instrumentedRows('cpu', host)).ok, false)
    assert.equal(check(instrumentedRows('videotoolbox', 'macos')).ok, false)
  }
})

test('tvOS pairs distinguish simulator and device and require the decoder on every trial', () => {
  for (const host of ['tvos-simulator', 'tvos-device']) {
    const other = host === 'tvos-device' ? 'tvos-simulator' : 'tvos-device'
    for (const decoder of ['cpu', 'videotoolbox']) {
      const trials = instrumentedRows(decoder, host)
      const report = audit(log(trials), { pairs: 4, host, decoder })
      assert.equal(report.ok, true)
      assert.equal(report.host, host)
      assert.equal(report.decoder, decoder)
      assert.match(
        report.scope,
        host === 'tvos-device' ? /Offscreen tvOS device/ : /Offscreen tvOS Simulator/,
      )
      assert.equal(
        report.submissions.cpuFrames + report.submissions.videoToolboxFrames,
        decoder === 'cpu' ? 60 : 68,
      )
      assert.equal(audit(log(trials), { pairs: 4, host: other }).ok, false)
      assert.equal(run([{ ...trials[0], host: other }, ...trials.slice(1)]).ok, false)
      assert.equal(run([{ ...trials[0], submissions: undefined }, ...trials.slice(1)]).ok, false)
      assert.equal(run(trials.map((row) => ({ ...row, submissions: undefined }))).ok, false)
    }
  }
})

test('reject mixed hosts, incorrect decoder counts, and inferred AVPlayer internals', () => {
  const vt = instrumentedRows('videotoolbox')
  const cpu = instrumentedRows('cpu')
  for (const record of [
    cpu[0],
    { ...vt[0], host: 'unknown' },
    { ...vt[0], submissions: undefined },
    { ...vt[0], submissions: { cpuFrames: 1, videoToolboxFrames: 20 } },
    { ...vt[0], submissions: { cpuFrames: 0, videoToolboxFrames: 0 } },
    { ...vt[0], submissions: { cpuFrames: 0, videoToolboxFrames: 0.1 } },
  ])
    assert.equal(run([record, ...vt.slice(1)]).ok, false)
  assert.equal(run([vt[0], rows[1], ...vt.slice(2)]).ok, false)
  assert.equal(run([vt[0], { ...vt[1], submissions: vt[0].submissions }, ...vt.slice(2)]).ok, false)
})

test('footprint changes allow decreases and exclude incomplete pair readings', () => {
  const trials = structuredClone(rows)
  Object.assign(trials[0], { footprintBefore: 4200, footprintAfter: 4100 })
  Object.assign(trials[1], { footprintBefore: 1000, footprintAfter: 1100 })
  Object.assign(trials[2], { footprintBefore: 1200, footprintAfter: 9000 })
  trials[3].footprintBefore = 1200
  const { medians } = run(trials)
  assert.equal(medians.footprintBefore.pairs, 2)
  assert.equal(medians.footprintAfter.pairs, 1)
  assert.equal(medians.processFootprintChangeBytes.pairedDelta, -200)
})

test('require every attempt in alternating order and a successful test conclusion', () => {
  for (const result of [
    run(rows.slice(2)),
    run(rows.slice(0, -4)),
    run([...rows, rows[0]]),
    run([rows[1], rows[0], ...rows.slice(2)]),
    run([rows[0], rows[0], ...rows.slice(2)]),
    run(rows, ''),
    run(rows, end.replace('passed', 'failed')),
    run(rows, 'XVP BENCH ERROR timeout\n' + end),
    run(rows, 'Test pairedLocalPlayback() recorded an issue\n' + end),
  ]) {
    assert.equal(result.ok, false)
    assert.ok(result.failures.length)
    assert.equal(result.medians, undefined)
  }
  for (const pairs of [undefined, 0, 3, 42]) assert.throws(() => audit('', { pairs }), /--pairs/)
})

test('invalid fields and failed attempts cannot contribute timings', () => {
  for (const patch of [
    { path: 'avplayer' },
    { error: 'timed out' },
    { clock200Ms: 1 },
    { pausedSeekMs: -1 },
    { openMs: null },
    { seekErrorMs: 100 },
    { processCPUMs: undefined },
    { thermalState: 4 },
    { footprintAfter: -1 },
  ])
    assert.equal(run([{ ...rows[0], ...patch }, ...rows.slice(1)]).ok, false)
  const infinite = log(rows).replace('"openMs":4', '"openMs":1e999')
  assert.equal(audit(infinite, { pairs: 4 }).ok, false)
})

test('CLI preserves labels and exits nonzero for partial logs', (t) => {
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-bench-'))
  t.after(() => rmSync(cwd, { force: true, recursive: true }))
  const cli = fileURLToPath(new URL('ios-benchmark.mjs', import.meta.url))
  const args = [cli, '--pairs', '4', '--target', 'Test Phone', '--revision', 'sample', 'bench.log']
  const invoke = (text, ...extra) => {
    writeFileSync(join(cwd, 'bench.log'), text)
    const { stdout, status } = spawnSync(process.execPath, [...args, ...extra], {
      cwd,
      encoding: 'utf8',
    })
    return { status, report: JSON.parse(stdout) }
  }
  const pass = invoke(log(rows, "Test case 'CodecTests.pairedLocalPlayback()' passed"))
  assert.equal(pass.status, 0)
  assert.equal(pass.report.target, 'Test Phone')
  assert.equal(pass.report.revision, 'sample')
  assert.match(pass.report.logSHA256, /^[a-f0-9]{64}$/)
  assert.equal(invoke(log(rows.slice(1))).status, 1)
  assert.equal(
    invoke(log(instrumentedRows('videotoolbox')), '--host', 'macos', '--decoder', 'videotoolbox')
      .status,
    0,
  )
  assert.equal(invoke(log(instrumentedRows('cpu')), '--decoder', 'videotoolbox').status, 1)
  const tv = log(instrumentedRows('cpu', 'tvos-simulator'))
  assert.equal(invoke(tv, '--host', 'tvos-simulator', '--decoder', 'cpu').status, 0)
  assert.equal(invoke(tv, '--host', 'tvos-device').status, 1)
})
