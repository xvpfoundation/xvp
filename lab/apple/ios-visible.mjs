// Supplement the submission-level test with the foreground example's counters.
// A ready renderer and an active app do not prove physical display or sound.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

export function audit(bytes) {
  const rows = bytes
    .toString()
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
  const failures = []
  const dropIntervals = []
  if (rows.length !== 120) failures.push('Expected 120 one-second observations')
  let previous
  for (const [index, row] of rows.entries()) {
    try {
      const second = index + 1
      for (const field of ['wall', 'position', 'videoPTS', 'audioPTS']) {
        assert.ok(Number.isFinite(row[field]), 'Missing ' + field)
      }
      for (const field of [
        'submitted',
        'audio',
        'renderer',
        'dropped',
        'corrupted',
        'retries',
        'thermal',
      ]) {
        assert.ok(Number.isSafeInteger(row[field]) && row[field] >= 0, 'Invalid ' + field)
      }
      const lastDrops = previous?.dropped ?? 0
      assert.ok(row.dropped >= lastDrops, 'Drop counter reset')
      if (row.dropped > lastDrops) {
        dropIntervals.push({ second, additionalDrops: row.dropped - lastDrops })
      }
      assert.ok(
        row.foreground === true && row.ready === true && row.state === 'playing',
        'Not foreground, ready and playing',
      )
      assert.equal(typeof row.videoToolbox, 'boolean')
      assert.ok(row.thermal <= 3 && row.retries === 0, 'Invalid thermal state or reconnect')
      assert.ok(row.wall >= second && row.wall <= second + 0.5, 'Late or early observation')
      assert.ok(
        row.position >= row.wall * 0.95 && row.position <= row.wall + 0.1,
        'Clock outside real-time tolerance',
      )
      assert.ok(row.audio > 0 && row.submitted >= row.position * 60 - 3, 'Missing submissions')
      assert.ok(
        Math.min(row.videoPTS, row.audioPTS) >= row.position - 0.05 &&
          Math.abs(row.videoPTS - row.audioPTS) < 0.5,
        'Submission timing failure',
      )
      assert.ok(row.renderer >= row.position * 60 - 30, 'Insufficient renderer frames')
      assert.ok(row.dropped === 0 && row.corrupted === 0, 'Renderer drops or corruption')
      if (previous) {
        for (const key of ['position', 'videoPTS', 'audioPTS', 'submitted', 'audio', 'renderer'])
          assert.ok(row[key] > previous[key], 'Stalled or reset ' + key)
        assert.equal(row.videoToolbox, previous.videoToolbox, 'Decoder changed')
      }
    } catch (error) {
      failures.push({ second: index + 1, error: error.message })
    }
    previous = row
  }
  return {
    sha256: createHash('sha256').update(bytes).digest('hex'),
    samples: rows.length,
    dropIntervals,
    ok: failures.length === 0,
    failures,
    first: rows[0],
    last: rows.at(-1),
    scope:
      'Foreground simulator, one-second samples. Confirm visible motion separately. Physical display, sound and power are unverified.',
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const report = audit(readFileSync(process.argv[2]))
  console.log(JSON.stringify(report, null, 2))
  if (!report.ok) process.exitCode = 1
}
