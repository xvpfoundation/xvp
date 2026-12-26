// How far a played picture or sound is from the one that FFmpeg decodes.
import assert from 'node:assert/strict'

function vector(values) {
  return Array.isArray(values) || values instanceof Float32Array || values instanceof Uint8Array
}

export function pictureError(a, b) {
  for (const frame of [a, b]) {
    assert.ok(vector(frame) && frame.length === 192, 'Expected a 16×12 reference picture')
    for (const value of frame)
      assert.ok(Number.isFinite(value) && value >= 0 && value <= 255, 'Invalid picture luma')
  }
  return a.reduce((sum, value, i) => sum + Math.abs(value - b[i]), 0) / a.length
}

function checkSamples(values) {
  // JSON can turn non-finite samples into null, which arithmetic treats as zero.
  for (const value of values) {
    if (!Number.isFinite(value) || !Number.isFinite(Math.fround(value)))
      assert.fail('Expected finite PCM samples')
  }
}

// Validate the browser measurements before using them to request native PCM.
export function validateAudio(samples, rate, clock) {
  assert.ok(
    vector(samples) && samples.length >= 128 && samples.length <= 1536,
    'Invalid audio block',
  )
  assert.ok(Number.isInteger(rate) && rate > 0 && rate <= 192000, 'Invalid sample rate')
  // The audio clock can lag at startup and a scheduled final buffer can
  // extend a little past the two-minute clip limit.
  assert.ok(Number.isFinite(clock) && clock >= -0.5 && clock <= 121, 'Invalid audio clock')
  checkSamples(samples)
}

// Compare one scheduled channel with sequential native PCM. Allow sub-frame
// timing differences between the audio and media clocks. A silence match
// must never count as a successful decode.
export function matchAudio(samples, pcm, start, rate, clock) {
  validateAudio(samples, rate, clock)
  assert.ok(Number.isFinite(start) && start >= 0 && start <= 121, 'Invalid reference start')
  assert.ok(vector(pcm) && pcm.length >= samples.length, 'Missing reference PCM')
  checkSamples(pcm)
  let power = 0
  for (const sample of samples) power += sample * sample
  if (!power) return { score: 0, matchedTime: undefined }
  let score = 0,
    time
  const first = Math.max(0, Math.floor((clock - start - 0.18) * rate))
  const last = Math.min(pcm.length - samples.length, Math.ceil((clock - start + 0.18) * rate))
  for (let offset = first; offset <= last; offset++) {
    let dot = 0,
      energy = 0
    // Compare the entire bounded block. Sampling every nth value can give
    // perfect scores to decoded audio that repeats each sample n times.
    for (let i = 0; i < samples.length; i++) {
      const value = pcm[offset + i]
      dot += samples[i] * value
      energy += value * value
    }
    if (!energy) continue
    const match = Math.min(1, dot / Math.sqrt(power * energy))
    if (match > score) {
      score = match
      time = start + offset / rate
    }
  }
  return { score, matchedTime: time }
}
