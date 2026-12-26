// One pairedLocalPlayback run. A missing pair at the end must not turn a
// truncated run into a shorter successful benchmark.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { parseArgs, stripVTControlCharacters } from 'node:util'

const timings = ['openMs', 'clock200Ms', 'pausedSeekMs', 'seekErrorMs', 'processCPUMs']
const footprints = ['footprintBefore', 'footprintAfter']
const fields = new Set([
  'pair',
  'order',
  'path',
  'host',
  'submissions',
  'thermalState',
  ...timings,
  ...footprints,
])
const thermal = ['nominal', 'fair', 'serious', 'critical']
const hosts = new Map([
  ['macos', 'macOS host'],
  ['ios-simulator', 'iOS Simulator'],
  ['ios-device', 'iOS device'],
  ['tvos-simulator', 'tvOS Simulator'],
  ['tvos-device', 'tvOS device'],
])

function trial(text, index) {
  const row = JSON.parse(text)
  const pair = Math.floor(index / 2)
  const order = index % 2
  assert.ok(row.pair === pair && row.order === order, 'Missing, duplicate or out-of-order attempt')
  if ('host' in row) assert.ok(hosts.has(row.host), 'Unknown playback host')
  if (pair % 2 === order) {
    const vt = row.path === 'rust-videotoolbox'
    const instrumented = vt || row.host === 'macos' || row.host?.startsWith('tvos-')
    assert.ok(vt || row.path === 'rust-cpu', 'Wrong reader path')
    // Older iOS logs and release builds have no submission hook.
    if ('submissions' in row || instrumented) {
      const { cpuFrames, videoToolboxFrames } = row.submissions ?? {}
      const observed = vt ? videoToolboxFrames : cpuFrames
      assert.ok(
        row.host && Number.isSafeInteger(observed) && observed > 0,
        'Missing decoder submissions',
      )
      assert.equal(vt ? cpuFrames : videoToolboxFrames, 0, 'Unexpected decoder fallback')
    }
  } else {
    assert.equal(row.path, 'avplayer', 'Wrong path for this order')
    assert.ok(!('submissions' in row), 'Unobservable AVPlayer decoder counts')
  }
  assert.ok(
    Object.keys(row).every((key) => fields.has(key)),
    'Unexpected trial fields',
  )
  for (const key of timings) assert.ok(Number.isFinite(row[key]) && row[key] >= 0, 'Invalid ' + key)
  assert.ok(row.openMs <= row.clock200Ms && row.seekErrorMs < 100, 'Invalid clock or seek error')
  assert.ok(
    Number.isInteger(row.thermalState) && thermal[row.thermalState],
    'Invalid thermal state',
  )
  for (const key of footprints) {
    if (key in row) assert.ok(Number.isSafeInteger(row[key]) && row[key] >= 0, 'Invalid ' + key)
  }
  if (footprints.every((key) => key in row)) {
    row.processFootprintChangeBytes = row.footprintAfter - row.footprintBefore
  }
  return row
}

function median(values) {
  if (!values.length) return null
  values.sort((a, b) => a - b)
  const mid = Math.floor(values.length / 2)
  return values.length % 2 ? values[mid] : values[mid - 1] / 2 + values[mid] / 2
}

function distribution(rows, key) {
  const values = rows.map((row) => row[key]).sort((a, b) => a - b)
  const rank = (p) => values[Math.ceil(p * values.length) - 1]
  return { count: values.length, p50: median(values), p95: rank(0.95), p99: rank(0.99) }
}

function summarize(reader, native, key) {
  // Use only matched readings, including when task_info was unavailable.
  const rust = [],
    apple = [],
    deltas = []
  for (const [i, row] of reader.entries()) {
    if (row[key] == null || native[i][key] == null) continue
    rust.push(row[key])
    apple.push(native[i][key])
    deltas.push(row[key] - native[i][key])
  }
  return {
    pairs: deltas.length,
    [reader[0].path]: median(rust),
    avplayer: median(apple),
    pairedDelta: median(deltas),
  }
}

export function audit(
  log,
  { pairs, target, revision, host: expectedHost, decoder: expectedDecoder },
) {
  assert.ok(
    Number.isInteger(pairs) && pairs >= 2 && pairs <= 40 && pairs % 2 === 0,
    'Supply --pairs with an even count from 2 to 40',
  )
  const failures = []
  const reader = []
  const native = []
  let attempts = 0
  let passed = false
  for (const line of stripVTControlCharacters(log.toString()).split(/\r?\n/)) {
    const outcome =
      /\bpairedLocalPlayback(?:\(\))?['\]]*\s+(passed|failed|skipped|recorded an issue)\b/.exec(
        line,
      )
    if (outcome?.[1] === 'passed') passed = true
    else if (outcome) failures.push('pairedLocalPlayback ' + outcome[1])
    const match = /\bXVP BENCH\b(.*)$/.exec(line)
    if (!match) continue
    try {
      const index = attempts++
      assert.ok(!passed && index < 2 * pairs, 'Unexpected additional attempt')
      const row = trial(match[1], index)
      if (row.path === 'avplayer') native.push(row)
      else reader.push(row)
    } catch (error) {
      failures.push('Attempt ' + attempts + ': ' + error.message)
    }
  }
  if (!passed) failures.push('Missing pairedLocalPlayback() pass')
  if (attempts !== pairs * 2)
    failures.push('Expected ' + pairs * 2 + ' attempts, received ' + attempts)
  const host = reader[0]?.host ?? null
  const path = reader[0]?.path
  const decoder = path?.slice('rust-'.length) ?? null
  if ([...reader, ...native].some((row) => (row.host ?? null) !== host))
    failures.push('Mixed playback hosts')
  if (reader.some((row) => row.path !== path || !!row.submissions !== !!reader[0].submissions))
    failures.push('Mixed decoder paths or missing submissions')
  if (expectedHost != null && expectedHost !== host) failures.push('Unexpected playback host')
  if (expectedDecoder != null && (decoder !== expectedDecoder || !reader[0]?.submissions))
    failures.push('Expected decoder not verified')
  const thermalStates = { avplayer: native.map((r) => thermal[r.thermalState]) }
  if (path) thermalStates[path] = reader.map((r) => thermal[r.thermalState])
  const report = {
    target,
    revision,
    host,
    decoder,
    pairs,
    attempts,
    ok: !failures.length,
    failures,
    thermalStates,
    logSHA256: createHash('sha256').update(log).digest('hex'),
    scope: `Offscreen ${hosts.get(host) ?? 'run without host metadata'}. Rust video submissions identify the decoder path when available. They cannot establish physical acceleration. AVPlayer reports clock and seek timing only. CPU and footprint cover only the test process. Media services can run elsewhere. Display and energy were not measured.`,
  }
  if (report.ok) {
    report.submissions = reader[0].submissions
      ? {
          cpuFrames: reader.reduce((n, r) => n + r.submissions.cpuFrames, 0),
          videoToolboxFrames: reader.reduce((n, r) => n + r.submissions.videoToolboxFrames, 0),
        }
      : null
    report.delta = `Median of within-pair differences, ${path} minus avplayer`
    report.percentiles = 'Median p50 and nearest-rank p95 and p99 per path, including cold trials'
    report.timings = Object.fromEntries(
      timings.map((key) => [
        key,
        { [path]: distribution(reader, key), avplayer: distribution(native, key) },
      ]),
    )
    report.medians = {}
    for (const key of [...timings, ...footprints, 'processFootprintChangeBytes']) {
      report.medians[key] = summarize(reader, native, key)
    }
  }
  return report
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      pairs: { type: 'string' },
      host: { type: 'string' },
      decoder: { type: 'string' },
      target: { type: 'string' },
      revision: { type: 'string' },
    },
  })
  assert.equal(positionals.length, 1, 'Supply one benchmark log')
  const report = audit(readFileSync(positionals[0]), { ...values, pairs: Number(values.pairs) })
  console.log(JSON.stringify(report, null, 2))
  if (!report.ok) process.exitCode = 1
}
