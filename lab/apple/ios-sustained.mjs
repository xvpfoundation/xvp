// One sustained4K60Playback run. All counters are cumulative.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { parseArgs, stripVTControlCharacters } from 'node:util'

const thermal = ['nominal', 'fair', 'serious', 'critical']
const hosts = new Map([
  ['macos', 'macOS host'],
  ['ios-simulator', 'iOS Simulator'],
  ['tvos-simulator', 'tvOS Simulator'],
  ['tvos-device', 'tvOS device'],
])
const fields =
  'wall clock state video VT CPUframes PCM ends maxSkew errors renderer dropped corrupted processCPU footprint thermal'
const macFields = fields + ' processEnergyNJ interruptWakeups'
const cumulative = 'clock video vt cpu pcm videoEnd audioEnd maxSkew renderer dropped'.split(' ')

function number(text) {
  const value = Number(text)
  assert.ok(
    /^\d+(?:\.\d+)?(?:e[+-]?\d+)?$/i.test(text) && Number.isFinite(value),
    'Invalid measurement',
  )
  return value
}

function count(text) {
  const value = number(text)
  assert.ok(Number.isSafeInteger(value), 'Invalid counter')
  return value
}

const optional = (text) => (text === 'unavailable' ? null : count(text))

function sample(text, previous, host) {
  const pairs = text.split(' ').map((field) => field.split('='))
  const keys = pairs.map(([key]) => key).join(' ')
  const counters = host === 'macos' && keys === macFields
  assert.ok(
    pairs.every((pair) => pair.length === 2) && (keys === fields || counters),
    'Malformed sample',
  )
  const row = Object.fromEntries(pairs)
  const ends = row.ends.split('/').map(number)
  assert.equal(ends.length, 2, 'Invalid submission times')
  assert.ok(['playing', 'buffering'].includes(row.state), 'Unexpected state ' + row.state)
  assert.equal(row.errors, '0/0', 'Invalid video or audio submissions')
  assert.ok(row.processCPU.endsWith('%'), 'Missing CPU percentage')
  const result = {
    wall: number(row.wall),
    clock: number(row.clock),
    video: count(row.video),
    vt: count(row.VT),
    cpu: count(row.CPUframes),
    pcm: count(row.PCM),
    videoEnd: ends[0],
    audioEnd: ends[1],
    maxSkew: number(row.maxSkew),
    renderer: optional(row.renderer),
    dropped: optional(row.dropped),
    corrupted: optional(row.corrupted),
    processCPU: number(row.processCPU.slice(0, -1)),
    footprint: optional(row.footprint),
    thermal: thermal[count(row.thermal)],
  }
  if (counters) {
    result.processEnergyNJ = optional(row.processEnergyNJ)
    result.interruptWakeups = optional(row.interruptWakeups)
  }
  assert.ok(result.thermal, 'Invalid thermal state')
  assert.equal(result.video, result.vt + result.cpu, 'Inconsistent decoder totals')
  assert.ok(result.corrupted == null || result.corrupted === 0, 'Corrupted frames')
  if (previous) {
    assert.equal(counters, 'processEnergyNJ' in previous, 'Mixed process counter formats')
    for (const key of cumulative) {
      if (result[key] != null && previous[key] != null)
        assert.ok(result[key] >= previous[key], 'Decreasing ' + key)
    }
  }
  return result
}

function summary(rows) {
  const last = rows.at(-1)
  const { wall, clock, video, vt, cpu, pcm, videoEnd, audioEnd, maxSkew } = last
  const { renderer, dropped, corrupted, processCPU } = last
  assert.ok(clock >= wall * 0.95 && clock <= wall + 0.1, 'Clock outside real-time tolerance')
  assert.ok(pcm > 0 && video >= clock * 60 - 3, 'Insufficient submissions')
  assert.ok(
    Math.min(videoEnd, audioEnd) >= clock - 0.05 && maxSkew < 0.5,
    'Submission timing failure',
  )
  assert.ok(renderer == null || renderer >= clock * 60 - 30, 'Insufficient renderer frames')
  assert.ok(dropped == null || dropped <= (renderer ?? video) / 100, 'Excessive renderer drops')
  const footprints = rows.map((row) => row.footprint).filter((value) => value != null)
  // Deltas since playback started. An unavailable final sample cannot be replaced
  // with an earlier value, and missing samples must not mask counter resets.
  function finalCounter(key) {
    let prior = 0
    for (const row of rows) {
      if (row[key] == null) continue
      assert.ok(row[key] >= prior, 'Decreasing ' + key)
      prior = row[key]
    }
    return last[key]
  }
  return {
    wallSeconds: wall,
    clockSeconds: clock,
    clockRatio: clock / wall,
    submissions: { videoFrames: video, videoToolboxFrames: vt, cpuFrames: cpu, pcmBuffers: pcm },
    renderer: { totalFrames: renderer, droppedFrames: dropped, corruptedFrames: corrupted },
    maxSubmittedSkewSeconds: maxSkew,
    sampledMaxFootprintBytes: footprints.length ? Math.max(...footprints) : null,
    finalProcessCPUPercent: processCPU,
    ...('processEnergyNJ' in last && {
      processEnergyNanojoules: finalCounter('processEnergyNJ'),
      processInterruptWakeups: finalCounter('interruptWakeups'),
    }),
  }
}

function runHeader(text) {
  // The original simulator probe always requested acceleration, allowing fallback.
  const legacy = /^simulator open=(\S+)s requestedHardware=true offscreen, /.exec(text)
  if (legacy)
    return {
      host: 'ios-simulator',
      surface: 'offscreen',
      decoder: 'automatic',
      openSeconds: number(legacy[1]),
    }
  const match =
    /^host=(\S+) decoder=(automatic|cpu|videotoolbox) open=(\S+)s requestedHardware=(true|false) (offscreen|window), /.exec(
      text,
    )
  if (!match) return null
  const [, host, decoder, seconds, hardware, surface] = match
  assert.ok(hosts.has(host), 'Unknown playback host')
  assert.ok(host === 'macos' || surface === 'offscreen', 'Unexpected playback window')
  assert.equal(hardware, String(decoder !== 'cpu'), 'Inconsistent decoder request')
  return { host, decoder, surface, openSeconds: number(seconds) }
}

export function audit(
  log,
  {
    seconds = 120,
    target,
    revision,
    host: expectedHost,
    decoder: expectedDecoder,
    surface: expectedSurface,
  } = {},
) {
  assert.ok(
    Number.isInteger(seconds) && seconds >= 5 && seconds <= 120,
    'Supply --seconds from 5 to 120',
  )
  // Swift samples at one second, each five-second boundary and the final deadline.
  const deadlines = [1]
  for (let t = 5; t < seconds; t += 5) deadlines.push(t)
  deadlines.push(seconds)
  const failures = []
  const rows = []
  let run = null
  let passed = false
  for (const line of stripVTControlCharacters(log.toString()).split(/\r?\n/)) {
    const outcome =
      /\bsustained4K60Playback(?:\(\))?['\]]*\s+(passed|failed|skipped|recorded an issue)\b/.exec(
        line,
      )
    if (outcome?.[1] === 'passed') passed = true
    else if (outcome) failures.push('sustained4K60Playback ' + outcome[1])
    const match = /\bXVP 4K60\b(.*)$/.exec(line)
    if (!match) continue
    try {
      assert.ok(!passed, 'Output after Swift test completion')
      const text = match[1].trim()
      const header = runHeader(text)
      if (header) {
        assert.equal(run, null, 'Duplicate playback run')
        run = header
        continue
      }
      assert.ok(run, 'Missing playback header')
      const row = sample(text, rows.at(-1), run.host)
      if (run.decoder === 'cpu') assert.equal(row.vt, 0, 'Unexpected VideoToolbox submissions')
      if (run.decoder === 'videotoolbox') assert.equal(row.cpu, 0, 'Unexpected CPU fallback')
      const index = rows.length
      assert.ok(
        row.wall >= deadlines[index] && row.wall < (deadlines[index + 1] ?? seconds + 1),
        'Missing or out-of-order sample',
      )
      rows.push(row)
    } catch (error) {
      failures.push(error.message)
    }
  }
  if (!passed) failures.push('Missing sustained4K60Playback() pass')
  const { host = null, decoder = null, surface = null, openSeconds = null } = run ?? {}
  if (expectedSurface != null && expectedSurface !== surface)
    failures.push('Unexpected playback surface')
  if (expectedHost != null && expectedHost !== host) failures.push('Unexpected playback host')
  if (expectedDecoder != null && expectedDecoder !== decoder)
    failures.push('Unexpected decoder request')
  if (rows.length !== deadlines.length)
    failures.push(`Expected ${deadlines.length} samples, received ${rows.length}`)
  let metrics
  if (!failures.length) {
    try {
      metrics = summary(rows)
    } catch (error) {
      failures.push(error.message)
    }
  }
  const platform = hosts.get(host) ?? 'unknown host'
  const last = rows.at(-1)
  const accounting =
    last && 'processEnergyNJ' in last
      ? ' Darwin energy and interrupt wakeups are test-process counter deltas since playback started. They exclude separate media services and do not measure whole-machine energy.'
      : ''
  return {
    target,
    revision,
    host,
    surface,
    decoder,
    observedDecoder: metrics ? (last.vt ? (last.cpu ? 'mixed' : 'videotoolbox') : 'cpu') : null,
    seconds,
    openSeconds,
    samples: rows.length,
    thermalStates: rows.map((row) => row.thermal),
    ok: !failures.length,
    failures,
    logSHA256: createHash('sha256').update(log).digest('hex'),
    scope: `${surface === 'window' ? 'Windowed' : 'Offscreen'} ${platform}. CPU (100% per core) and footprint cover only the test process.${accounting} Null counters are unavailable. VideoToolbox submissions cannot establish physical acceleration. Screen, speakers and electrical power were not measured.`,
    summary: metrics,
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      seconds: { type: 'string', default: '120' },
      host: { type: 'string' },
      surface: { type: 'string' },
      decoder: { type: 'string' },
      target: { type: 'string' },
      revision: { type: 'string' },
    },
  })
  assert.equal(positionals.length, 1, 'Supply one sustained playback log')
  const report = audit(readFileSync(positionals[0]), { ...values, seconds: Number(values.seconds) })
  console.log(JSON.stringify(report, null, 2))
  if (!report.ok) process.exitCode = 1
}
