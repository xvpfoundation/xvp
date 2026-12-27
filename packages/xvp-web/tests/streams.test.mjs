import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { createServer } from 'vite'

// Load the actual adapter and its WASM bindings in one module graph. No
// browser, network requests or real-time waits are needed to drive the clock.
const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { default: init, StreamSession } = await server.ssrLoadModule(
  '/packages/xvp-web/generated/xvp.js',
)
const { default: initFiles } = await server.ssrLoadModule('/packages/xvp-web/generated/files.js')
const { StreamPlayer } = await server.ssrLoadModule('/packages/xvp-web/src/streams.ts')
const { NeedsFFmpeg } = await server.ssrLoadModule('/packages/xvp-web/src/codecs.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
await initFiles({ module_or_path: await readFile('packages/xvp-web/generated/files_bg.wasm') })

class Video extends EventTarget {
  style = {}
  currentTime = 0
  duration = 120
  canPlayType() {
    return 'probably'
  }
  async play() {}
  pause() {}
  load() {}
  remove() {}
  removeAttribute() {}
}

test('adaptive buffers preserve local gaps and never include remote seekable history', (t) => {
  globalThis.document = { createElement: () => new Video() }
  const player = new StreamPlayer('hls', () => {}, 'movie.m3u8', { after() {} })
  t.after(() => {
    player.close()
    delete globalThis.document
  })
  const video = player.videoElement
  video.seekable = { length: 1, start: () => 0, end: () => 120 }
  video.buffered = { length: 2, start: (i) => 10 + i * 5, end: (i) => 12 + i * 5 }
  const first = player.buffered
  assert.deepEqual(first, [
    { start: 10, end: 12 },
    { start: 15, end: 17 },
  ])
  video.buffered = { length: 10000, start: (i) => i * 2, end: (i) => i * 2 + 1 }
  video.currentTime = 5000
  assert.equal(player.buffered.length, 128)
  assert.deepEqual(player.buffered[0], { start: 5000, end: 5001 })
  assert.equal(first[0].start, 10)
  player.close()
  assert.deepEqual(player.buffered, [])
})

test('on-demand reconnects reset backoff only after sustained playhead progress', async (t) => {
  let now = 0
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout'] })
  t.mock.method(performance, 'now', () => now)
  const observations = t.mock.method(StreamSession.prototype, 'stalled').mock
  globalThis.window = { setTimeout, setInterval }
  globalThis.document = { createElement: () => new Video() }
  globalThis.MediaError = { MEDIA_ERR_DECODE: 3 }
  const player = new StreamPlayer('hls', () => {}, 'movie.m3u8', { after() {}, style: {} })
  t.after(() => {
    player.close()
    delete globalThis.window
    delete globalThis.document
    delete globalThis.MediaError
  })

  const emit = (event) => player.videoElement.dispatchEvent(new Event(event))
  const tick = (milliseconds) => {
    now += milliseconds
    t.mock.timers.tick(milliseconds)
    player.tick()
  }
  const ready = () => {
    emit('loadeddata')
    if (!player.playing) player.toggle()
    emit('playing')
    assert.equal(player.state, 'playing')
  }
  await player.open()
  ready()
  emit('error')
  tick(1000)
  assert.equal(player.retries, 1)
  ready()
  for (let i = 0; i < 22; i++) {
    player.videoElement.currentTime += 0.5
    tick(500)
  }
  emit('error')
  tick(1000)
  assert.equal(player.retries, 2)

  // A motionless finite playhead neither triggers a live reconnect nor
  // earns a reset. Its next reader error must still wait two seconds.
  ready()
  for (let i = 0; i < 22; i++) tick(500)
  assert.equal(player.state, 'playing')
  emit('error')
  tick(1000)
  assert.equal(player.retries, 2)
  tick(1000)
  assert.equal(player.retries, 3)
  ready()
  player.videoElement.ended = true
  emit('ended')
  const count = observations.callCount()
  tick(1000)
  assert.equal(observations.callCount(), count)
})

test('a broadcast that needs FFmpeg while it is off does not connect again', async (t) => {
  globalThis.window = { setTimeout, setInterval }
  globalThis.document = { createElement: () => new Video() }
  t.after(() => {
    delete globalThis.window
    delete globalThis.document
  })
  for (const [error, state] of [
    [new Error('The broadcast ended.'), 'reconnecting'],
    [new NeedsFFmpeg('stream'), 'error'],
  ]) {
    const output = { state: 'playing', error }
    for (const name of ['openBroadcast', 'setVolume', 'changeRate', 'toggle', 'tick', 'close'])
      output[name] = () => {}
    const player = new StreamPlayer('ts-wasm', () => {}, 'live.ts', {}, output)
    await player.open()
    player.tick()
    player.toggle()
    player.tick()
    assert.equal(player.state, 'playing')
    output.state = 'error'
    player.tick()
    assert.equal(player.state, state)
    if (state === 'error') assert.equal(player.error, error)
    player.close()
  }
})

test('a server that is silent hands over to a backup, and one that refuses does not', async (t) => {
  let now = 0
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout'] })
  t.mock.method(performance, 'now', () => now)
  globalThis.window = { setTimeout, setInterval }
  globalThis.document = { createElement: () => new Video() }
  globalThis.MediaError = { MEDIA_ERR_DECODE: 3 }
  t.after(() => {
    delete globalThis.window
    delete globalThis.document
    delete globalThis.MediaError
  })
  const tick = (milliseconds) => {
    now += milliseconds
    t.mock.timers.tick(milliseconds)
  }
  const open = async () => {
    const endpoints = [{ address: 'first.m3u8' }, { address: 'second.m3u8' }]
    const canvas = { after() {}, style: {} }
    const player = new StreamPlayer('hls', () => {}, 'first.m3u8', canvas, undefined, { endpoints })
    await player.open()
    assert.equal(player.videoElement.src, 'first.m3u8')
    return player
  }
  const player = await open()
  tick(20_000)
  assert.deepEqual([player.state, player.endpointIndex], ['reconnecting', 0])
  tick(1000)
  assert.deepEqual([player.endpointIndex, player.retries], [1, 1])
  assert.equal(player.videoElement.src, 'second.m3u8')
  // It has as much time as the first one, and nobody comes after it.
  tick(19_999)
  assert.equal(player.state, 'reconnecting')
  tick(1)
  assert.deepEqual([player.state, player.error.code], ['error', 'timeout'])

  const refused = await open()
  refused.videoElement.dispatchEvent(new Event('error'))
  assert.deepEqual([refused.state, refused.error.code], ['error', 'network'])
  assert.deepEqual([refused.endpointIndex, refused.retries], [0, 0])
})

test('whoever leaves in the moment of the end goes on watching', async (t) => {
  t.mock.timers.enable({ apis: ['setInterval', 'setTimeout'] })
  globalThis.window = { setTimeout, setInterval }
  globalThis.document = { createElement: () => new Film() }
  /** It ends as the element of a browser does. The events come later. */
  class Film extends Video {
    paused = true
    get ended() {
      return this.currentTime >= this.duration
    }
    async play() {
      this.paused = false
    }
    pause() {
      this.paused = true
    }
  }
  const player = new StreamPlayer('hls', () => {}, 'movie.m3u8', { after() {}, style: {} })
  t.after(() => {
    player.close()
    delete globalThis.window
    delete globalThis.document
  })
  const video = player.videoElement
  const emit = (...events) => events.forEach((event) => video.dispatchEvent(new Event(event)))
  await player.open()
  emit('durationchange', 'loadeddata')
  player.toggle()
  emit('playing')
  video.currentTime = 120
  video.pause()
  player.seek(30)
  emit('pause', 'ended')
  assert.deepEqual([player.state, player.playing, video.paused], ['playing', true, false])
  assert.equal(video.currentTime, 30)
})
