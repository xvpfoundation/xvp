// Judge actual delivery separately from the Core Animation preference.
// Neither result proves the screen changed its physical refresh mode.
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

const phases = [
  ['rate-1.0', 3, 3, 48],
  ['rate-1.25', 6, 6.75, 60],
  ['rate-2.0', 9, 12.75, 48],
  ['paused', 9.3, 24, 0],
  ['resumed', 12.3, 27, 48],
  ['disabled', 13.3, 28, 0],
]
export function auditRefresh(bytes) {
  const rows = bytes
    .toString()
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
  const failures = []
  const unmatched = []
  const hint = rows[0]?.matched
  if (rows.length !== phases.length || typeof hint !== 'boolean') failures.push('Incomplete run')
  for (const [index, [phase, wall, position, preferred]] of phases.entries()) {
    const row = rows[index]
    if (
      row?.phase !== phase ||
      row.matched !== hint ||
      row.foreground !== true ||
      row.ready !== true ||
      row.dropped !== 0 ||
      !Number.isInteger(row.submitted) ||
      row.submitted < 1 ||
      !Number.isFinite(row.wall) ||
      Math.abs(row.wall - wall) > 0.25 ||
      !Number.isFinite(row.position) ||
      Math.abs(row.position - position) > (phase === 'paused' ? 0.001 : 0.35)
    ) {
      failures.push(phase + ' playback')
    }
    if (!row) continue
    if (hint && preferred) {
      if (
        row.source !== 24 ||
        row.preferred !== preferred ||
        !Number.isInteger(row.callbacks) ||
        row.callbacks < 2 ||
        !Number.isFinite(row.longest) ||
        row.longest <= 0 ||
        row.longest > 0.05 ||
        !Number.isFinite(row.observed) ||
        row.observed <= 0
      )
        failures.push(phase + ' callbacks')
      if (!Number.isFinite(row.observed) || Math.abs(row.observed - preferred) > preferred * 0.01)
        unmatched.push(phase)
    } else if (
      row.callbacks !== 0 ||
      row.preferred !== undefined ||
      row.observed !== undefined ||
      row.source !== undefined ||
      row.longest !== undefined
    )
      failures.push(phase + ' stale hint')
  }
  return {
    sha256: createHash('sha256').update(bytes).digest('hex'),
    hint,
    failures,
    unmatched,
    ok: failures.length === 0 && unmatched.length === 0,
  }
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv.length < 3) throw Error('Provide one or more xvp-refresh JSONL files')
  for (const file of process.argv.slice(2)) {
    const report = auditRefresh(readFileSync(file))
    console.log(JSON.stringify({ file, ...report }))
    if (!report.ok) process.exitCode = 1
  }
}
