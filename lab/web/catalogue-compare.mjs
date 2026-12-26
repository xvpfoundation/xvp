// Pair two serial full runs per build in A B B A order. These comparisons
// cover page timings only. Keep the four independent distributions visible.
import { strict as assert } from 'node:assert'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import { distribution } from './latency-report.mjs'

const metrics = ['firstFrameMs', 'seekMs']
export function compareCatalogue(reports, index) {
  assert.equal(reports.length, 4, 'Supply four reports in A B B A order')
  const [a, b, c, d] = reports
  assert.ok(
    a.build && b.build && a.build !== b.build && a.build === d.build && b.build === c.build,
    'Expected two builds in A B B A order',
  )
  assert.ok(
    a.key && a.browser && a.version && a.total > 0,
    'Missing catalogue, browser or case count',
  )
  const ids = new Set(a.results.map((row) => row.id))
  assert.equal(ids.size, a.total, 'Duplicate or missing cases')
  assert.equal(index.key, a.key, 'Wrong fixture index')
  const audio = new Set()
  for (const item of index.cases) {
    assert.ok(ids.has(item.id), 'Missing fixture ' + item.id)
    if (item.video === 'none') audio.add(item.id)
  }
  const rows = []
  let last = -Infinity
  const trials = reports.map((report, i) => {
    const start = Date.parse(report.started)
    const end = Date.parse(report.finished)
    assert.ok(start >= last && end > start, 'Overlapping, incomplete or unordered reports')
    last = end
    for (const field of ['key', 'browser', 'version', 'total'])
      assert.equal(report[field], a[field], 'Unmatched ' + field)
    assert.ok(
      report.mode === 'full' && report.jobs === 1 && report.repeat === 1 && !report.software,
      'Expected serial, automatic full runs',
    )
    assert.equal(report.results.length, a.total, 'Incomplete report')
    const times = { firstFrameMs: [], seekMs: [] }
    let controls = 0
    for (const [j, row] of report.results.entries()) {
      const ref = a.results[j]
      assert.ok(
        row.id && row.expect && (row.status === 'pass' || row.status === 'control'),
        'Unsuccessful case ' + row.id,
      )
      for (const field of ['id', 'expect', 'status', 'decoder', 'size'])
        assert.deepEqual(row[field], ref[field], 'Case mismatch ' + row.id + ' ' + field)
      if (row.status === 'control') {
        controls++
        continue
      }
      assert.ok(Number.isFinite(row.readyMs) && row.readyMs >= 0, 'Missing readiness for ' + row.id)
      if (!audio.has(row.id)) {
        assert.ok(
          Number.isSafeInteger(row.frames) &&
            row.frames > 0 &&
            row.motion === true &&
            Number.isFinite(row.firstFrameMs) &&
            row.drops === 0,
          'Missing or failed frame evidence in ' + row.id,
        )
        if (row.seekMs !== undefined)
          assert.equal(row.staleSeekFrames, 0, 'Missing or stale seek in ' + row.id)
      } else {
        assert.ok(
          row.peak > 0 && row.firstFrameMs === undefined && row.drops === undefined,
          'Invalid audio-only evidence in ' + row.id,
        )
      }
      for (const field of metrics) {
        assert.equal(
          row[field] === undefined,
          ref[field] === undefined,
          'Changed measurement set for ' + row.id,
        )
        if (row[field] === undefined) continue
        const value = row[field]
        assert.ok(Number.isFinite(value) && value >= 0, 'Invalid timing in ' + row.id)
        times[field].push(value)
        if (i === 0)
          rows.push({ id: row.id, field, values: reports.map((r) => r.results[j]?.[field]) })
      }
    }
    assert.ok(times.firstFrameMs.length && times.seekMs.length, 'Missing timing measurements')
    return {
      build: report.build,
      controls,
      passed: report.total - controls,
      firstFrameMs: distribution(times.firstFrameMs),
      seekMs: distribution(times.seekMs),
    }
  })
  // Compare mean time per case to keep high-latency outliers attributable
  // to the actual case. Do not subtract independently ranked percentiles.
  const paired = metrics.map((field) => {
    const deltas = rows
      .filter((row) => row.field === field)
      .map(({ id, values: [a1, b1, b2, a2] }) => ({ id, deltaMs: (b1 + b2 - a1 - a2) / 2 }))
      .sort((l, r) => l.deltaMs - r.deltaMs)
    return {
      field,
      n: deltas.length,
      faster: deltas.filter((x) => x.deltaMs < 0).length,
      tied: deltas.filter((x) => x.deltaMs === 0).length,
      slower: deltas.filter((x) => x.deltaMs > 0).length,
      largestIncreases: deltas
        .filter((x) => x.deltaMs > 0)
        .reverse()
        .slice(0, 5),
      largestDecreases: deltas.filter((x) => x.deltaMs < 0).slice(0, 5),
    }
  })
  return { catalogue: a.key, browser: a.browser, version: a.version, trials, paired }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const reports = process.argv.slice(2).map((file) => JSON.parse(readFileSync(file, 'utf8')))
  const key = reports[0]?.key
  assert.match(key, /^[0-9a-f]{16}$/)
  const index = JSON.parse(readFileSync('.lab/' + key + '/index.json', 'utf8'))
  console.log(JSON.stringify(compareCatalogue(reports, index), null, 2))
}
