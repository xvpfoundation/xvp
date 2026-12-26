// Summarize one direct-join Apple live probe. Check the original test result
// separately from the sampled trace. A failed trial still has useful data.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

function distribution(values) {
  const sorted = values.toSorted((a, b) => a - b)
  const rank = (p) => sorted[Math.ceil(sorted.length * p) - 1]
  return { min: sorted[0], p50: rank(0.5), p95: rank(0.95), p99: rank(0.99), max: sorted.at(-1) }
}

export function directSoak(raw, route, seconds = 7200) {
  assert.ok(['ordinary', 'reserve'].includes(route))
  assert.ok(Number.isSafeInteger(seconds) && seconds >= 120)
  const lines = raw.split(/\r?\n/).filter((line) => line.startsWith('XVP SOAK '))
  const shutdown = /^XVP SOAK shutdown bytes=(\d+) seconds=(\d+)$/.exec(lines.pop())
  assert.ok(
    shutdown && +shutdown[2] === seconds && +shutdown[1] > 0,
    'Missing shutdown or wrong duration',
  )
  const qoe = /^XVP SOAK stalls=(\d+) stalledMs=(\d+)$/.exec(lines.pop())
  assert.ok(qoe, 'Missing QoE totals')
  const samples = lines.map((line) => {
    const row = Object.create(null)
    for (const token of line.slice(9).split(' ')) {
      const match = /^(\w+)=(\S+)$/.exec(token)
      assert.ok(match && !Object.hasOwn(row, match[1]), token)
      const [, name, value] = match
      if (['gaps', 'worst', 'state'].includes(name)) row[name] = value
      else {
        assert.ok(Number.isFinite(+value), token)
        row[name] = +value
      }
    }
    return row
  })
  const first = samples[0]
  const last = samples.at(-1)
  assert.ok(
    first?.seconds > 0 &&
      first.seconds < 30 &&
      last.seconds >= seconds &&
      last.seconds < seconds + 5,
    'Incomplete trial',
  )
  let previous
  let clean = true
  for (const row of samples) {
    assert.ok(
      row.baseline === first.baseline && row.baseline > 0 && row.peak >= row.bytes && row.bytes > 0,
    )
    for (const key of ['video', 'audio', 'peak', 'baseline', 'bytes', 'stagnant', 'buffering']) {
      assert.ok(Number.isSafeInteger(row[key]) && row[key] >= 0, 'Invalid count ' + key)
    }
    const gaps = row.worst?.split('/').map(Number)
    assert.ok(gaps?.length === 2 && gaps.every((value) => Number.isFinite(value) && value >= 0))
    assert.ok(row.peak >= row.baseline && row.skew >= 0)
    assert.ok(Math.abs(row.edge - row.position - row.delay) < 1e-6)
    assert.ok(
      Math.abs(row.seconds - (row.position - 63)) <= row.drift + 1e-6,
      'Wrong join point or drift',
    )
    assert.ok(
      row.peakInterval > 0 && Number.isFinite(row.videoLead) && Number.isFinite(row.audioLead),
    )
    assert.ok(
      Number.isInteger(row.peakReserve) &&
        row.peakReserve >= 0 &&
        row.peakReserve <= (route === 'reserve' ? 24 : 0),
    )
    if (previous) {
      assert.ok(
        row.seconds > previous.seconds && row.seconds - previous.seconds < 35,
        'Missing checkpoint',
      )
      for (const key of [
        'video',
        'audio',
        'peak',
        'peakReserve',
        'peakInterval',
        'skew',
        'drift',
        'buffering',
        'stagnant',
      ]) {
        assert.ok(row[key] >= previous[key], 'Decreasing counter ' + key)
      }
    }
    clean &&=
      row.state === 'playing' &&
      row.gaps === '0/0' &&
      row.vt === 0 &&
      row.buffering === 0 &&
      row.stagnant === 0 &&
      row.drops === 0 &&
      row.corrupt === 0
    previous = row
  }
  if (route === 'reserve') assert.ok(last.peakReserve > 0, 'Reserve inactive')
  const passed =
    clean &&
    +qoe[1] === 0 &&
    +qoe[2] === 0 &&
    last.video >= (seconds - 2) * 24 &&
    last.audio >= (seconds - 2) * 40 &&
    last.drift <= 2 &&
    last.skew <= 0.5 &&
    last.peak - first.baseline <= 64 * 1024 * 1024 &&
    /Test rollingLiveSoak\(\) passed after /.test(raw) &&
    /Test run with 1 test in 1 suite passed after /.test(raw) &&
    !/recorded an issue|failed after|skipped\./.test(raw)
  return {
    route,
    passed,
    samples: samples.length,
    elapsed: last.seconds,
    video: last.video,
    audio: last.audio,
    buffering: last.buffering,
    stagnant: last.stagnant,
    stalls: +qoe[1],
    stalledMs: +qoe[2],
    maxSubmittedSkew: last.skew,
    maxElapsedDrift: last.drift,
    maxVideoSubmitInterval: last.peakInterval,
    peakReserve: last.peakReserve,
    peakGrowth: last.peak - first.baseline,
    shutdownGrowth: +shutdown[1] - first.baseline,
    sampledEdgeDelay: distribution(samples.map((row) => row.delay)),
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [, , route, file] = process.argv
  const report = directSoak(readFileSync(file, 'utf8'), route)
  console.log(JSON.stringify(report, null, 2))
  if (!report.passed) process.exitCode = 1
}
