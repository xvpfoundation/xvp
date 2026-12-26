import assert from 'node:assert/strict'
import test from 'node:test'
import { compareAudio, comparePictures } from './ios-reference.mjs'

test('renderer checks distinguish a frozen output on NV12, P010 and BGRA', () => {
  for (const step of [1, 2, 4]) {
    const size = 16 * 12 * step * (step === 4 ? 1 : 1.5)
    const raw = Buffer.alloc(3 * size)
    const pictures = [40, 110, 180].map((level, i) => {
      const pixels = Array.from({ length: 192 }, (_, j) => level + (j % 16))
      for (const [j, value] of pixels.entries())
        raw[size * i + j * step + Number(step !== 1)] = value
      return pixels
    })
    const capture = { step, width: 16, height: 12, pictures }
    assert.deepEqual(comparePictures(capture, raw), [0, 0, 0])
    capture.pictures = Array(3).fill(pictures[0])
    assert.deepEqual(comparePictures(capture, raw), [0, 70, 140])
    assert.throws(() => comparePictures(capture, raw.subarray(1)), /dimensions/)
  }
})

test('highest energy PCM window requires matching, non-silent waveform', () => {
  let seed = 21
  const samples = Array.from({ length: 512 }, () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    return (seed >>> 16) - 32768
  })
  const capture = { rate: 8000, left: [...Array(512).fill(0), ...samples] }
  const exact = compareAudio(capture, [...Array(560).fill(0), ...samples])
  assert.equal(exact.clock, 512 / 8000)
  assert.equal(exact.matchedTime, 560 / 8000)
  assert.ok(exact.score > 0.999)
  assert.ok(compareAudio(capture, samples.toReversed()).score < 0.8)
  assert.throws(() => compareAudio({ ...capture, left: Array(512).fill(0) }, samples), /audible/)
  assert.throws(() => compareAudio({ ...capture, left: [...samples, null] }, samples))
})
