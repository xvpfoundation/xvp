// Reads the log of a run in lab/apple/mac-window and says how many pictures came late.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

const counter = (n) => Number.isSafeInteger(n) && n >= 0
const delta = (a, b) => (counter(a) && counter(b) && b >= a ? b - a : null)

function lead(samples) {
  const values = samples.map((r) => (r[1] - r[2]) / 1000).sort((a, b) => a - b)
  return {
    count: values.length,
    late: values.filter((v) => v < 0).length,
    minimumMS: values[0],
    medianMS: values[Math.floor((values.length - 1) / 2)],
    maxGapMS: Math.max(...samples.slice(1).map((r, i) => r[0] - samples[i][0])) / 1000,
  }
}

export function windowReport(log, expected) {
  assert.doesNotMatch(log, /^INVALID/m)
  const records = [...log.matchAll(/^XVP Trace (.+)$/gm)]
  assert.equal(records.length, 1, 'Expected one complete trace')
  const t = JSON.parse(records[0][1])
  const { ticks, samples, stalls, configuration } = t
  if (expected) assert.deepEqual(configuration, expected)
  const [index, layout, decoder, policy, stress, source] = configuration
  assert.ok(configuration.length === 6 && /^\d+$/.test(index))
  assert.ok(['side', 'screen', 'resize', 'switch'].includes(layout))
  assert.ok(['cpu', 'videotoolbox'].includes(decoder))
  assert.ok(['normal', 'reserve'].includes(policy))
  assert.ok(['clean', 'stall'].includes(stress) && ['live', 'uhd'].includes(source))
  const seconds = source === 'live' ? 12 : 120
  assert.equal(t.checks, seconds + 3, 'Missing visibility checks')
  assert.equal(t.overflow, false)
  assert.equal(t.wrongSize, false)
  const started = t.states.indexOf('playing')
  assert.ok(Array.isArray(t.states) && started >= 0, 'Missing playback state')
  const interruptions = t.states.slice(started + 1).filter((state) => state !== 'playing')
  assert.ok(counter(t.contrast) && t.contrast > 40 && t.contrast <= 255, 'Blank paused snapshot')
  assert.ok(t.ready > 0 && Number.isFinite(t.ready))
  assert.equal(ticks.length, seconds + 1)
  for (const [i, r] of ticks.entries()) {
    const last = ticks[i - 1]
    assert.equal(r.second, i)
    assert.ok([r.frames, r.drops, r.corrupt, r.reconnects, r.cpuNS, r.thermal].every(counter))
    assert.ok([r.width, r.height, r.refresh].every((n) => counter(n) && n > 0))
    assert.ok(r.drops <= r.frames && r.thermal <= 3)
    assert.ok(Number.isFinite(r.clock) && r.clock >= i - 0.1 && r.clock < i + 1)
    assert.ok(Number.isFinite(r.wall) && r.wall >= t.ready)
    if (last) {
      assert.ok(r.wall > last.wall && r.clock > last.clock)
      for (const field of ['frames', 'drops', 'corrupt', 'reconnects', 'cpuNS'])
        assert.ok(r[field] >= last[field], field)
    }
  }
  const first = ticks[0],
    end = ticks.at(-1)
  assert.ok(end.frames >= seconds * 60 - 20, 'Incomplete renderer output')
  if (layout === 'resize') assert.ok(ticks[4].width < first.width && ticks[6].width === first.width)
  assert.ok(samples.length <= seconds * 165)
  for (const [i, r] of samples.entries()) {
    assert.ok(r.length === 11 && r.every(Number.isSafeInteger))
    assert.ok(r[0] >= (samples[i - 1]?.[0] ?? 0) && r[0] <= end.wall * 1e6 + 1000)
    assert.ok(
      r[3] > 0 && [0, decoder === 'cpu' ? 1 : 2].includes(r[4]),
      'Wrong decoder or duration',
    )
    assert.ok([0, 1].includes(r[5]) && [0, 1].includes(r[6]))
    const limits = [8, 24 * 1024 * 1024, 12, 36 * 1024 * 1024]
    assert.ok(
      r.slice(7).every((n, j) => counter(n) && n <= (policy === 'reserve' ? limits[j] : 0)),
      'Invalid extra surface count or byte charge',
    )
  }
  const playing = samples.filter((r) => r[5] === 1)
  const pictures = playing.filter((r) => r[4] !== 0),
    sound = playing.filter((r) => r[4] === 0)
  assert.ok(pictures.length > 55 * seconds && sound.length > 33 * seconds, 'Incomplete submissions')
  assert.deepEqual(
    stalls.map((s) => s[0]),
    stress === 'stall' ? [3, 8] : [],
  )
  const pauses = stalls.map((s) => {
    assert.ok(s.length === 6 && s.every(Number.isSafeInteger))
    const [second, n, wall, resume, before, after] = s
    assert.ok(n > 0 && n < samples.length && samples[n - 1][0] <= wall && samples[n][0] >= resume)
    assert.ok(wall >= ticks[second].wall * 1e6 - 1 && resume < ticks[second + 1].wall * 1e6)
    assert.ok(resume - wall >= 187000, 'Short main actor stall')
    const picture = samples.slice(0, n).findLast((r) => r[4] !== 0)
    assert.ok(picture && picture[5] === 1)
    return {
      second,
      wallMS: (resume - wall) / 1000,
      clockMS: (after - before) / 1000,
      coverageMS: (picture[1] + picture[3] - before) / 1000,
      newDrops: ticks[second + 1].drops - ticks[second].drops,
    }
  })
  const video = lead(pictures),
    audio = lead(sound)
  const stopped = samples.filter((r) => r[0] >= pictures[0][0] && (!r[5] || r[6])).length
  const peak = Math.max(...samples.map((r) => r[7]))
  const elapsed = end.wall - first.wall
  const pass =
    !end.drops &&
    !end.corrupt &&
    !end.reconnects &&
    !video.late &&
    !audio.late &&
    !stopped &&
    !interruptions.length &&
    end.clock - first.clock >= elapsed * 0.95 &&
    end.clock - first.clock <= elapsed + 0.1 &&
    (policy === 'normal' || peak > 0) &&
    pauses.every((p) => Math.abs(p.wallMS - p.clockMS) < 5)
  return {
    configuration,
    pass,
    readyMS: t.ready * 1000,
    elapsed,
    video,
    audio,
    stopped,
    interruptions,
    peak,
    burstBytes: Math.max(...samples.map((r) => r[8])),
    retained: Math.max(...samples.map((r) => r[9])),
    heldBytes: Math.max(...samples.map((r) => r[10])),
    pauses,
    frames: end.frames,
    drops: end.drops,
    corrupt: end.corrupt,
    reconnects: end.reconnects,
    screens: [...new Set(ticks.map((r) => [r.width, r.height, r.refresh].join('x')))],
    cpuSeconds: (end.cpuNS - first.cpuNS) / 1e9,
    peakBytes: ticks.every((r) => counter(r.footprint))
      ? Math.max(...ticks.map((r) => r.footprint))
      : null,
    energyNJ: end.energyNJ ? delta(first.energyNJ, end.energyNJ) : null,
    wakeups: delta(first.wakeups, end.wakeups),
    peakThermal: Math.max(...ticks.map((r) => r.thermal)),
  }
}

// Supply the raw logs in launch order. Keep the two policies separate and
// include every valid trial, including runs that miss the zero-loss gate.
export function windowComparison(logs) {
  const order = ['normal', 'reserve', 'reserve', 'normal', 'normal', 'reserve']
  assert.equal(logs.length, order.length)
  const traces = logs.map((log) => log.match(/^XVP Trace .+$/m)?.[0])
  assert.equal(new Set(traces).size, logs.length, 'Repeated window trace')
  const first = windowReport(logs[0])
  const [index, layout, decoder, , stress, source] = first.configuration
  assert.equal(stress, 'stall')
  const runs = logs.map((log, i) => {
    const report = windowReport(log, [index, layout, decoder, order[i], stress, source])
    assert.deepEqual(report.screens, first.screens, 'Mismatched display geometry')
    return report
  })
  const summary = (policy) => {
    const group = runs.filter((r) => r.configuration[3] === policy)
    const sum = (f) => group.reduce((n, r) => n + f(r), 0)
    const optional = (key) => (group.every((r) => counter(r[key])) ? sum((r) => r[key]) : null)
    const pauses = group.flatMap((r) => r.pauses)
    const during = pauses.reduce((n, p) => n + p.newDrops, 0)
    return {
      passed: group.filter((r) => r.pass).length,
      frames: sum((r) => r.frames),
      drops: sum((r) => r.drops),
      dropsInStallIntervals: during,
      dropsElsewhere: sum((r) => r.drops) - during,
      lateVideo: sum((r) => r.video.late),
      lateAudio: sum((r) => r.audio.late),
      minimumCoverageMS: Math.min(...pauses.map((p) => p.coverageMS)),
      cpuSeconds: sum((r) => r.cpuSeconds),
      peakBytes: group.every((r) => counter(r.peakBytes))
        ? Math.max(...group.map((r) => r.peakBytes))
        : null,
      energyNJ: optional('energyNJ'),
      wakeups: optional('wakeups'),
      peakThermal: Math.max(...group.map((r) => r.peakThermal)),
    }
  }
  return {
    pass: runs.every((r) => r.pass),
    normal: summary('normal'),
    reserve: summary('reserve'),
    runs,
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [file, ...expected] = process.argv.slice(2)
  const report =
    file === '--compare'
      ? windowComparison(expected.map((name) => readFileSync(name, 'utf8')))
      : windowReport(readFileSync(file, 'utf8'), expected.length ? expected : undefined)
  console.log(JSON.stringify(report))
  if (!report.pass) process.exitCode = 1
}
