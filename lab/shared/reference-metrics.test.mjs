import assert from 'node:assert/strict'
import { test } from 'node:test'
import { matchAudio, pictureError, validateAudio } from './reference-metrics.mjs'

test('picture error distinguishes a duplicate, a small level shift and a wrong frame', () => {
  const frame = Buffer.from(Array.from({ length: 192 }, (_, i) => (i % 2 ? 200 : 20)))
  const captured = Array.from(frame)
  assert.equal(pictureError(captured, frame), 0)
  assert.equal(pictureError(captured, captured.slice()), 0)
  assert.equal(
    pictureError(
      Float32Array.from(frame, (v) => v + 1.5),
      frame,
    ),
    1.5,
  )
  // The wrong picture has exactly the same mean brightness.
  assert.equal(pictureError(captured.reverse(), frame), 180)
})

test('both pictures must have 192 finite luma values in range', () => {
  const valid = Buffer.alloc(192, 255)
  for (const invalid of [Buffer.alloc(191), Buffer.alloc(193), Array(192), '0'.repeat(192)]) {
    assert.throws(() => pictureError(invalid, valid), /picture/)
    assert.throws(() => pictureError(valid, invalid), /picture/)
  }
  for (const bad of [NaN, Infinity, null, '1', -1, 256]) {
    const invalid = Array.from(valid)
    invalid[191] = bad
    assert.throws(() => pictureError(invalid, valid), /luma/)
    assert.throws(() => pictureError(valid, invalid), /luma/)
  }
})

const rate = 8000
// A chirp gives the match a unique position. A steady tone could align
// equally well a full period earlier or later.
const samples = Float32Array.from({ length: 512 }, (_, i) => Math.sin((i * i) / 500))

test('audio correlation recovers a known shift relative to a nonzero reference start', () => {
  const pcm = new Float32Array(rate)
  pcm.set(samples, 1600)
  const measured = Array.from(samples, (v) => v * 0.5)
  const { score, matchedTime } = matchAudio(measured, pcm, 5, rate, 5.1)
  assert.ok(score > 0.999)
  assert.equal(matchedTime, 5.2)
})

test('a duplicate audio block outside the clock window cannot satisfy a seek', () => {
  const pcm = new Float32Array(rate)
  pcm.set(samples, 0)
  assert.ok(matchAudio(samples, pcm, 0, rate, 0).score > 0.999)
  assert.deepEqual(matchAudio(samples, pcm, 0, rate, 0.55), { score: 0, matchedTime: undefined })
})

test('silence on either or both sides and inverted polarity do not match', () => {
  const silent = new Float32Array(samples.length)
  for (const [actual, expected] of [
    [silent, silent],
    [samples, silent],
    [silent, samples],
    [samples.map((v) => -v), samples],
  ])
    assert.deepEqual(matchAudio(actual, expected, 0, rate, 0), { score: 0, matchedTime: undefined })
})

test('a block that repeats every other sample fails even when all even samples match', () => {
  const repeated = samples.map((_, i) => samples[i - (i % 2)])
  assert.ok(matchAudio(repeated, samples, 0, rate, 0).score < 0.8)
  const oddOnly = samples.map((v, i) => (i % 2 ? v : 0))
  assert.ok(matchAudio(oddOnly, oddOnly, 0, rate, 0).score > 0.999)
})

test('browser block, rate and clock bounds are checked before requesting a reference', () => {
  validateAudio(Buffer.alloc(128), rate, -0.5)
  validateAudio(new Float32Array(1536), 192000, 121)
  for (const block of [
    null,
    '0'.repeat(128),
    { length: 128 },
    Buffer.alloc(127),
    Buffer.alloc(1537),
  ])
    assert.throws(() => validateAudio(block, rate, 0), /block/)
  for (const hz of [0, -1, 1.5, 192001, Infinity, NaN, '8000'])
    assert.throws(() => validateAudio(samples, hz, 0), /rate/)
  for (const time of [-0.501, 121.001, NaN, Infinity, null, '1']) {
    assert.throws(() => validateAudio(samples, rate, time), /clock/)
    assert.throws(() => matchAudio(samples, samples, time, rate, 0), /start/)
  }
  assert.throws(() => matchAudio(samples, samples, -0.001, rate, 0), /start/)
})

test('missing PCM and single invalid samples on either side are rejected', () => {
  assert.throws(() => matchAudio(samples, samples.subarray(1), 0, rate, 0), /reference PCM/)
  for (const value of [null, '1', undefined, Infinity, -Infinity, NaN, Number.MAX_VALUE]) {
    const invalid = Array.from(samples)
    invalid[1] = value
    assert.throws(() => validateAudio(invalid, rate, 0), /finite PCM/)
    assert.throws(() => matchAudio(invalid, samples, 0, rate, 0), /finite PCM/)
    assert.throws(() => matchAudio(samples, invalid, 0, rate, 0), /finite PCM/)
  }
})
