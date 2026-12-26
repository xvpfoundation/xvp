import assert from 'node:assert/strict'
import test from 'node:test'
import { matchedMedians, order, score } from './apple-pictures.mjs'

const expected = [0, 3375, 1375, 4375].map((targetMs) => ({
  targetMs,
  elapsedMs: 5,
  pixels: Array.from({ length: 77 }, (_, i) =>
    i < 5 ? (Math.floor(targetMs / 250) & (1 << i) ? 255 : 0) : i * 3,
  ),
}))
const reference = expected.map((r) => r.pixels)
function measure(rows, result = {}, engine) {
  const stdout = ['version example', ...rows.map((row) => JSON.stringify(row))].join('\n')
  return score(reference, { stdout, status: 0, ...result }, engine)
}

test('all six permutations occur once, each engine occupies each position twice', () => {
  const orders = Array.from({ length: 6 }, (_, i) => order(i))
  assert.equal(new Set(orders.map((o) => o.join())).size, 6)
  for (const name of ['xvp', 'libvlc', 'libmpv']) {
    for (let i = 0; i < 3; i++) assert.equal(orders.filter((o) => o[i] === name).length, 2)
  }
  assert.deepEqual(order(6), order(0))
})

test('open, forward, backward and forward pictures are checked against the reference', () => {
  const result = measure(expected)
  assert.equal(result.version, 'example')
  assert.equal(result.error, undefined)
  assert.deepEqual(
    result.pictures.map((p) => p.mark),
    [0, 13, 5, 17],
  )
  const stale = structuredClone(expected)
  stale[1].pixels = stale[0].pixels
  assert.match(measure(stale).pictures[1].error, /stamp/)
  const gray = structuredClone(expected)
  gray[2].pixels[0] = 127
  assert.match(measure(gray).pictures[2].error, /stamp/)
  const black = structuredClone(expected)
  black[0].pixels.fill(0)
  assert.match(measure(black).pictures[0].error, /image/)
})

test('partial, malformed and failed attempts remain failures even with good stamps', () => {
  const partial = measure(expected.slice(0, 2), { signal: 'SIGKILL', error: { code: 'ETIMEDOUT' } })
  assert.equal(partial.error, 'ETIMEDOUT')
  assert.deepEqual(
    partial.pictures.map((p) => p.mark),
    [0, 13, undefined, undefined],
  )
  assert.equal(measure(expected, { status: 1 }).error, 'exit 1')
  assert.ok(measure([...expected, expected[0]]).error)
  for (const bad of [
    { targetMs: 123 },
    { elapsedMs: -1 },
    { elapsedMs: Infinity },
    { pixels: [0] },
  ]) {
    const changed = structuredClone(expected)
    Object.assign(changed[0], bad)
    assert.ok(measure(changed).error)
  }
})

test('callback eligibility is based on lock time, with stale diagnostics retained even at timeout', () => {
  const callbacks = {
    submittedMs: 0.2,
    between: 2,
    stale: 1,
    overlapping: 2,
    firstExcludedMs: 0.05,
    acceptedLockMs: 4,
  }
  const rows = expected.map((row) => ({ ...row, callbacks: { ...callbacks } }))
  const good = measure(rows, {}, 'libvlc')
  assert.equal(good.error, undefined)
  assert.deepEqual(good.pictures[1].callbacks, callbacks)
  // Matching pixels can never rescue an ineligible callback.
  rows[2].callbacks.acceptedLockMs = 0.1
  assert.ok(measure(rows, {}, 'libvlc').pictures[2].error)
  const timeout = { ...callbacks, acceptedLockMs: undefined }
  rows[2] = { targetMs: 1375, timedOut: true, callbacks: timeout }
  const partial = measure(rows.slice(0, 3), { status: 1 }, 'libvlc')
  assert.equal(partial.pictures[2].error, 'timed out')
  assert.equal(partial.pictures[2].callbacks.stale, 1)
  assert.equal(partial.pictures[3].error, 'missing picture')
})

test('medians include all engines for complete files and none for failed or unbalanced files', () => {
  const clips = [{ file: 'one' }, { file: 'two' }]
  const rows = Array.from({ length: 6 }, (_, i) =>
    clips.flatMap(({ file }) =>
      order(i).map((engine) => ({
        trial: i + 1,
        file,
        engine,
        ...measure(expected.map((p) => ({ ...p, elapsedMs: i + 1 }))),
      })),
    ),
  ).flat()
  assert.equal(matchedMedians(rows, clips, 1).length, 0)
  const all = matchedMedians(rows, clips, 6)
  assert.equal(all.length, 6)
  assert.equal(all[1].milliseconds[2].medianMs, 3.5)
  for (const damage of [
    (a) => a.shift(),
    (a) => a.push(a[0]),
    (a) => a[0].trial++,
    (a) => (a[0].engine = 'libmpv'),
    (a) => (a[0].error = 'exit 1'),
    (a) => a[0].pictures.pop(),
    (a) => (a[0].pictures[2].elapsedMs = NaN),
    (a) => (a[0].pictures[2].targetMs = 0),
    (a) => (a[0].pictures[2].mark = 0),
  ]) {
    const changed = structuredClone(rows)
    damage(changed)
    const remaining = matchedMedians(changed, clips, 6)
    assert.deepEqual(
      remaining.map((r) => r.file),
      ['two', 'two', 'two'],
    )
  }
})
