// Recompute statistics from observer timestamps and indices, including all
// failed attempts. Rotate short trials and reverse the second long run.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { scoreMotion } from './score.mjs'

const [mode, folder] = process.argv.slice(2)
assert.ok(['playing', 'paused', 'sustained'].includes(mode))
const routes = ['cpu', 'mpv', 'videotoolbox', 'iina', 'avplayer']
if (mode !== 'paused') routes.push('vlc')
const rows = []
function distribution(values) {
  const ordered = values.filter(Number.isFinite).sort((a, b) => a - b)
  const p = (q) => ordered[Math.ceil(q * ordered.length) - 1] ?? null
  return { n: ordered.length, p50: p(0.5), p95: p(0.95), p99: p(0.99) }
}
let sha256,
  last = 0
for (let round = 0; round < (mode === 'sustained' ? 2 : routes.length); round++) {
  const order =
    mode === 'sustained' && round === 1
      ? routes.toReversed()
      : routes.slice(round).concat(routes.slice(0, round))
  for (const route of order) {
    const file = folder + '/' + (round + 1) + '-' + mode + '-' + route + '.json'
    const trace = JSON.parse(readFileSync(file, 'utf8'))
    assert.equal(trace.route, route)
    assert.equal(trace.mode, mode)
    assert.ok(trace.launch > last)
    last = trace.stop ?? trace.launch
    sha256 ??= trace.sha256
    assert.ok(/^[a-f0-9]{64}$/.test(sha256) && trace.sha256 === sha256)
    if (trace.error) {
      rows.push({ route, round: round + 1, error: trace.error })
      continue
    }
    const score = scoreMotion(trace)
    assert.deepEqual(score, trace.score)
    rows.push({ route, round: round + 1, ...score, vlc: trace.vlc })
  }
}
const results = routes.map((route) => {
  const trials = rows.filter((row) => row.route === route)
  const errors = trials.filter((row) => row.error)
  const successful = trials.filter((row) => !row.error)
  const seeks = successful.flatMap((row) => row.seeks)
  const motion = successful.flatMap((row) => (row.motion ? [row.motion] : []))
  const missed = seeks.filter((s) => s.exactMs === null)
  const dirty = seeks.filter((s) => s.clean === false)
  const unseen = motion.reduce((sum, m) => sum + m.unseen.length, 0)
  const backwards = motion.reduce((sum, m) => sum + m.backwards, 0)
  const unreadable = motion.reduce((sum, m) => sum + m.unreadable, 0)
  if (errors.length || missed.length || dirty.length || unseen || backwards || unreadable)
    process.exitCode = 1
  return {
    route,
    attempts: trials.length,
    errors,
    firstMs: distribution(successful.map((s) => s.startupMs)),
    seeks: seeks.length,
    missed: missed.length,
    dirty: dirty.length,
    exactMs: distribution(seeks.map((s) => s.exactMs)),
    ...(mode !== 'paused'
      ? {
          unseen,
          backwards,
          unreadable,
          intervals: motion.length,
          cpu: distribution(motion.map((m) => m.cpuPercent)),
          powerMW: distribution(motion.map((m) => m.estimatedMilliwatts)),
          wakeups: distribution(motion.map((m) => m.wakeupsPerSecond)),
          peakMiB: motion.length ? Math.max(...motion.map((m) => m.peakMiB)) : null,
        }
      : {}),
    ...(route === 'vlc' ? { diagnostics: successful.map((s) => s.vlc) } : {}),
  }
})
console.log(JSON.stringify({ mode, sha256, results }, null, 2))
