import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const load = (path) => server.ssrLoadModule('/packages/xvp-web/' + path)
const { default: init, QualityMeter } = await load('generated/xvp.js')
const { Quality } = await load('src/quality.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })

test('the WASM event boundary accepts only the playback vocabulary', () => {
  const meter = new QualityMeter()
  try {
    assert.equal(meter.ready_ms(), undefined)
    assert.equal(meter.startup_ms(), undefined)
    assert.throws(() => meter.record(0, 'private'), /^Error: Invalid playback event\.$/)
    const events = [
      'open',
      'ready',
      'paused',
      'play',
      'buffering',
      'playing',
      'reconnecting',
      'buffering',
      'playing',
      'seek',
      'switch',
      'ended',
      'error',
      'closed',
    ].map((kind, i) => [i * 125, kind])
    for (const [time, kind] of events) meter.record(time, kind)
    meter.record(10000, 'play')
    assert.deepEqual(meter.events(), events)
    assert.equal(meter.ready_ms(), 125)
    assert.equal(meter.startup_ms(), 250)
    assert.equal(meter.stalls(), 1)
    assert.equal(meter.stalled_ms(10000), 250)
    assert.equal(meter.played_ms(10000), 250)
    assert.equal(meter.seeks(), 1)
    assert.equal(meter.discarded(), 0)
  } finally {
    meter.free()
  }
})

test('a report covers every connection of a source, and only that source', (t) => {
  let now = 0
  t.mock.method(performance, 'now', () => now)
  let player
  const quality = new Quality(() => player)
  quality.open()
  assert.equal(quality.report().bandwidth, undefined)
  player = { dropped: 0, bandwidth: undefined }
  quality.record('play')
  quality.observe('playing')
  now = 2000
  player = { dropped: 3, bandwidth: 5e6 }
  assert.deepEqual([quality.report().droppedFrames, quality.report().playedMs], [3, 2000])
  now = 3000
  player.dropped = 4
  quality.observe('reconnecting')
  // The next connection knows nothing yet.
  player = { dropped: 0, bandwidth: undefined }
  now = 4000
  quality.observe('playing')
  now = 5000
  player.dropped = 2
  const { droppedFrames, playedMs, bandwidth } = quality.report()
  assert.deepEqual([droppedFrames, playedMs, bandwidth], [6, 4000, 5e6])
  player = undefined
  quality.close()
  assert.equal(quality.report().droppedFrames, 6)
  quality.open()
  assert.deepEqual([quality.report().droppedFrames, quality.report().bandwidth], [0, undefined])
})
