import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { SystemControls } = await server.ssrLoadModule('/packages/xvp-web/src/system-controls.ts')
const { Display } = await server.ssrLoadModule('/packages/xvp-web/src/display.ts')
await server.close()

test('system controls follow the clock and publish a short seek just once', (t) => {
  const states = []
  const positions = []
  const mediaSession = {
    setActionHandler() {},
    set playbackState(value) {
      states.push(value)
    },
    setPositionState(value) {
      positions.push(value?.position)
    },
  }
  t.mock.getter(globalThis, 'navigator', () => ({ mediaSession }))
  globalThis.MediaMetadata = class {}
  const controls = new SystemControls({}, t.mock.fn(), () => 1)
  t.after(() => {
    controls.release()
    delete globalThis.MediaMetadata
  })
  controls.enable({ title: 'Film' })
  let now = 0
  t.mock.method(performance, 'now', () => now)
  const movie = { state: 'playing', position: 0, duration: 60, live: false }
  const update = (state, position, rate = 1) =>
    controls.update({ ...movie, state, position }, rate, false)
  controls.update(movie, 1, true)
  controls.update({ ...movie, state: 'paused' }, 1, true)
  controls.update({ ...movie, state: 'loading', position: 5 }, 1, true)
  controls.update({ ...movie, state: 'paused', position: 5 }, 1, true)
  controls.update(movie, 1, true)
  assert.deepEqual(states.splice(0), ['playing', 'paused', 'playing'])
  assert.deepEqual(positions, [], 'the foreground video has its own timeline')
  update('playing', 0)
  now = 2000
  update('playing', 2)
  update('buffering', 15)
  now += 45
  update('playing', 15)
  assert.deepEqual(states, [])
  assert.deepEqual(positions, [0, 15])
  update('playing', 15, 2)
  now += 1000
  update('playing', 17, 2)
  update('buffering', 30)
  now += 500
  update('buffering', 30)
  update('paused', 30)
  update('paused', 29)
  assert.deepEqual(states, ['none', 'paused'])
  assert.deepEqual(positions, [0, 15, 15, 30, 30, 29])
  controls.update(movie, 1, true)
  assert.equal(positions.at(-1), undefined)
})

test('paused video hands off its timeline and late media keys cannot control a previous owner', async (t) => {
  const handlers = new Map()
  const positions = []
  const mediaSession = {
    setActionHandler(action, handler) {
      if (handler) handlers.set(action, handler)
      else handlers.delete(action)
    },
    setPositionState(value) {
      positions.push(value?.position)
    },
  }
  t.mock.getter(globalThis, 'navigator', () => ({ mediaSession }))
  t.mock.timers.enable({ apis: ['setTimeout'] })
  globalThis.MediaMetadata = class {
    constructor({ title }) {
      this.title = title
    }
  }
  globalThis.document = Object.assign(new EventTarget(), { hidden: false })
  globalThis.requestAnimationFrame = (fn) => setTimeout(() => fn(0), 16)
  globalThis.cancelAnimationFrame = clearTimeout
  const play = t.mock.fn()
  const seek = t.mock.fn()
  const first = new SystemControls({}, play, () => 1)
  const second = new SystemControls({ seek }, t.mock.fn(), () => 1)
  const movie = { state: 'paused', position: 15, duration: 60, live: false }
  const display = new Display(() => first.update(movie, 1, !document.hidden))
  t.after(() => {
    display.detach()
    first.release()
    second.release()
    delete globalThis.document
    delete globalThis.MediaMetadata
    delete globalThis.requestAnimationFrame
    delete globalThis.cancelAnimationFrame
  })
  first.enable({ title: 'One' })
  display.flush()
  const visibility = (hidden) => {
    document.hidden = hidden
    document.dispatchEvent(new Event('visibilitychange'))
    t.mock.timers.tick(100)
  }
  visibility(true)
  visibility(false)
  assert.deepEqual(positions, [15, undefined])
  display.detach()
  visibility(true)
  assert.deepEqual(positions, [15, undefined])
  const late = handlers.get('play')
  second.enable({ title: 'Two' })
  first.release()
  await late({})
  assert.equal(play.mock.callCount(), 0)
  assert.equal(mediaSession.metadata.title, 'Two')
  await handlers.get('seekto')({ seekTime: 31 })
  assert.deepEqual(seek.mock.calls[0].arguments, [31])
  second.release()
  assert.equal(handlers.size, 0)
  assert.equal(mediaSession.metadata, null)
})
