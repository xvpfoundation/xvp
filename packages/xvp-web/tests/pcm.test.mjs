import assert from 'node:assert/strict'
import test from 'node:test'
import { PcmReader } from '../src/pcm.ts'

function pcm(offset, count = 40, channels = 6, rate = 48000, origin = 1234567.25) {
  const samples = new Float32Array(count * channels + 3).subarray(3)
  for (let channel = 0; channel < channels; channel++)
    for (let i = 0; i < count; i++) samples[channel * count + i] = channel * 100000 + offset + i
  return { samples, channels, rate, timestamp: origin + Math.round((offset * 1e6) / rate) }
}

function reader(...inputs) {
  const stream = new PcmReader()
  let pulls = 0
  return {
    read: () => stream.read(async () => inputs[pulls++] ?? 'end'),
    pulls: () => pulls,
  }
}

test('TrueHD delivers 100 planar buffers per second and flushes its exact tail once', async () => {
  const source = reader(...Array.from({ length: 1207 }, (_, i) => pcm(i * 40)))
  for (let i = 0; i < 100; i++) {
    const block = await source.read()
    assert.deepEqual(block, pcm(i * 480, 480))
    assert.equal(source.pulls(), (i + 1) * 12)
  }
  assert.deepEqual(await source.read(), pcm(48000, 280))
  assert.equal(source.pulls(), 1208)
  assert.equal(await source.read(), undefined)
  assert.equal(source.pulls(), 1208)
})

test('a cut retains one new block and never merges a gap, overlap or format change', async () => {
  const gap = pcm(121, 80)
  const overlap = pcm(200)
  const stereo = pcm(240, 40, 2)
  const newRate = pcm(0, 40, 2, 44100, stereo.timestamp + 40e6 / 48000)
  const source = reader(pcm(0), pcm(40, 80), gap, overlap, stereo, newRate)
  assert.deepEqual(await source.read(), pcm(0, 120))
  assert.equal(source.pulls(), 3)
  for (const block of [gap, overlap, stereo, newRate]) assert.equal(await source.read(), block)
  assert.equal(await source.read(), undefined)
})

test('decoder damage splits contiguous time and a regular block transfers unchanged', async () => {
  const regular = pcm(160, 1024)
  const source = reader('damage', pcm(0), pcm(40), 'damage', pcm(80), pcm(120), regular)
  assert.deepEqual(await source.read(), pcm(0, 80))
  assert.equal(source.pulls(), 4)
  assert.deepEqual(await source.read(), pcm(80, 80))
  assert.equal(source.pulls(), 7)
  assert.equal(await source.read(), regular)
  assert.equal(source.pulls(), 7)
  assert.equal(await source.read(), undefined)
})

test('large channel counts and tiny packets bound retained bytes and work per pull', async () => {
  const wide = [pcm(0, 1200, 8, 192000), pcm(1200, 1200, 8, 192000)]
  const source = reader(...wide)
  for (const block of wide) assert.equal(await source.read(), block)
  const tiny = reader(...Array.from({ length: 65 }, (_, i) => pcm(i, 1)))
  assert.deepEqual(await tiny.read(), pcm(0, 64))
  assert.equal(tiny.pulls(), 64)
  assert.deepEqual(await tiny.read(), pcm(64, 1))
})
