// Treat a failed observation as a failure even if its timings are available.
// Never report an incomplete series as a successful run.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

export function distribution(values) {
  if (!values.length) return null
  assert(
    values.every((n) => Number.isFinite(n) && n >= 0),
    'Invalid latency',
  )
  const sorted = values.toSorted((a, b) => a - b)
  const percentile = (p) => Math.round(10 * sorted[Math.ceil((p * sorted.length) / 100) - 1]) / 10
  return { n: values.length, p50: percentile(50), p95: percentile(95), p99: percentile(99) }
}

export function latencyReport([header, ...rows]) {
  assert(Number.isInteger(header.rounds) && header.rounds > 0)
  const groups = []
  const summarize = (name, entries, metrics) => {
    const failed = entries.filter((row) => row.error).length
    const timings = entries.filter((row) => !row.error || row.samples || row.seeks)
    const group = { name, total: entries.length, failed }
    for (const [metric, get] of Object.entries(metrics))
      group[metric] = distribution(timings.map(get))
    groups.push(group)
  }
  if (header.chrome) {
    assert(header.rounds <= 60)
    assert(header.stamped, 'Use the stamped comparison')
    const expected = new Set()
    for (const protocol of Object.keys(header.manifests)) {
      assert(['hls', 'dash'].includes(protocol))
      const players = header.audioControl
        ? ['audio-first', 'xvp']
        : header.versions['shaka-player']
          ? protocol === 'hls'
            ? ['xvp', 'hls', 'shaka']
            : ['xvp', 'shaka']
          : ['xvp', 'baseline']
      for (const player of players) {
        for (let i = 1; i <= header.rounds; i++) expected.add([protocol, player, i].join('/'))
        summarize(
          protocol + '/' + player,
          rows.filter((r) => r.name === player && r.protocol === protocol),
          {
            ...(player === 'audio-first' ? { context: (r) => r.contextMs } : {}),
            startup: (r) => r.totalMs,
            open: (r) => r.openMs,
            forward: (r) => r.seeks[0].seekMs,
            backward: (r) => r.seeks[1].seekMs,
          },
        )
      }
    }
    assert(groups.length)
    for (const row of rows)
      assert(
        expected.delete([row.protocol, row.name, row.round].join('/')),
        'Unexpected or duplicate comparison',
      )
    assert(!expected.size, 'Incomplete comparison')
  } else {
    const end = rows.pop()
    assert.equal(end.forcedWorkers, 0, 'Missing clean shutdown')
    assert.equal(rows.length, header.rounds * 4 + 1, 'Incomplete channel series')
    for (const [i, row] of rows.entries()) {
      assert.equal(row.first, i === 0)
      assert.equal(row.id, i % 2)
      assert.equal(row.load, i % 4 >= 2)
    }
    summarize(header.name + '/startup', [rows.shift()], { picture: (r) => r.samples[0][0] })
    for (const load of [false, true])
      summarize(
        header.name + (load ? '/busy' : '/unforced'),
        rows.filter((r) => r.load === load),
        {
          picture: (r) => r.samples[0][0],
          motion: (r) => r.samples[1][0],
        },
      )
  }
  return groups
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  assert(process.argv.length > 2, 'Pass one or more JSONL results')
  for (const file of process.argv.slice(2)) {
    const lines = readFileSync(file, 'utf8')
      .trim()
      .split('\n')
      .map((line) => JSON.parse(line))
    for (const row of latencyReport(lines)) {
      console.log(JSON.stringify(row))
      if (row.failed) process.exitCode = 1
    }
  }
}
