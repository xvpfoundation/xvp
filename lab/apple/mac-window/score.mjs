// ScreenCaptureKit can coalesce updates. Count marks the observer missed,
// without attributing them to either a decoder or the physical display.
import assert from 'node:assert/strict'

export function scoreMotion({ mode, frames, costs, timebase, launch, seeks, stop }) {
  assert.ok(['paused', 'playing', 'sustained'].includes(mode))
  const sustained = mode === 'sustained'
  assert.deepEqual(
    seeks.map((s) => s.target),
    sustained ? [] : mode === 'paused' ? [180, 60, 240, 0] : [60, 180, 0, 240],
  )
  assert.ok(
    frames.every(
      ([n, t], i) =>
        Number.isInteger(n) &&
        n >= -1 &&
        n < 360 &&
        Number.isFinite(t) &&
        t >= (i ? frames[i - 1][1] : launch),
    ),
  )
  const initial = frames.find(([n]) => n >= 0)
  assert.ok(initial && initial[1] < (seeks[0]?.at ?? stop))
  const result = {
    first: initial[0],
    startupMs: (initial[1] - launch) * 1000,
    seeks: seeks.map(({ target, at }, i) => {
      const end = seeks[i + 1]?.at ?? stop
      assert.ok(at < end)
      const before = frames.findLast(([, t]) => t < at)?.[0]
      const observations = frames.filter(([, t]) => t >= at && t < end)
      const hit = observations.find(([n]) => n === target)
      const changed = observations
        .filter(([n], j) => n !== (j ? observations[j - 1][0] : before))
        .map(([n]) => n)
      const expected = i ? seeks[i - 1].target : 0
      return {
        target,
        before,
        changed,
        exactMs: hit ? (hit[1] - at) * 1000 : null,
        clean:
          mode === 'paused'
            ? before === expected && changed.length === 1 && changed[0] === target
            : null,
      }
    }),
  }
  if (mode === 'paused') return result
  const motion = frames.filter(([, t]) => t < (seeks[0]?.at ?? stop))
  const target = sustained ? 7260 : 240
  if (sustained) {
    // The test file concatenates 21 identical six-second sequences.
    // Reject gaps long enough to make wrap counting ambiguous.
    let last,
      time,
      offset = 0
    for (let i = 0; i < motion.length; i++) {
      const [n, t] = motion[i]
      if (n < 0) continue
      if (last !== undefined) {
        assert.ok(t - time < 3 && n - last < 180, 'ambiguous motion sample')
        if (last - n > 180) offset += 360
      }
      motion[i] = [offset + n, t]
      last = n
      time = t
    }
  }
  const left = motion.findIndex(([n]) => n >= 60)
  const right = motion.findIndex(([n]) => n >= target)
  assert.ok(
    left >= 0 && right > left && motion[left][0] < 65 && motion[right][0] < target + 5,
    'missing motion boundaries',
  )
  const segment = motion.slice(left, right + 1)
  const valid = segment.filter(([n]) => n >= 0)
  const indices = new Set(valid.map(([n]) => n))
  const start = segment[0][1],
    end = segment.at(-1)[1]
  assert.ok(end > start)
  if (sustained) assert.ok(Math.abs(end - start - 120) < 0.5, 'sustained playback duration')
  const counters = costs.filter(([t]) => t >= start && t <= end)
  assert.ok(counters.length >= 2)
  const first = counters[0],
    last = counters.at(-1)
  const seconds = last[0] - first[0]
  assert.ok(seconds > 0 && seconds >= 0.8 * (end - start))
  assert.ok(timebase.length === 2 && timebase.every((n) => n > 0))
  assert.ok(
    counters.every(
      (row, i) =>
        row.length === 5 &&
        row.every(Number.isFinite) &&
        (!i || [0, 1, 2, 4].every((k) => row[k] >= counters[i - 1][k])),
    ),
  )
  result.motion = {
    seconds: end - start,
    range: [segment[0][0], segment.at(-1)[0]],
    unseen: Array.from({ length: target - 59 }, (_, i) => 60 + i).filter((n) => !indices.has(n)),
    backwards: valid.filter(([n], i) => i && n < valid[i - 1][0]).length,
    unreadable: segment.length - valid.length,
    costSeconds: seconds,
    cpuPercent: ((last[1] - first[1]) * timebase[0]) / timebase[1] / 1e7 / seconds,
    estimatedMilliwatts: (last[2] - first[2]) / 1e6 / seconds,
    wakeupsPerSecond: (last[4] - first[4]) / seconds,
    peakMiB: Math.max(...counters.map((row) => row[3])) / 1048576,
  }
  return result
}
