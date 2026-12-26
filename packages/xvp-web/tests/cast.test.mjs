import { after, test } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
const { Cast, castFile } = await server.ssrLoadModule('/packages/xvp-web/src/cast.ts')
const { isSecure } = await server.ssrLoadModule('/packages/xvp-web/src/requests.ts')

test('a receiver gets no address that others on the way can change', (t) => {
  globalThis.document = { baseURI: 'https://example.test/' }
  t.after(() => delete globalThis.document)
  for (const url of ['http://example.test/clip.mp4', 'http://192.168.0.2/clip.mp4'])
    assert.throws(() => castFile(url), /public HTTPS/)
})

test('only this computer may do without HTTPS', () => {
  const secure = (url) => isSecure(new URL(url))
  for (const url of ['https://example.test', 'http://localhost:8', 'http://[::1]', 'http://127.1'])
    assert.equal(secure(url), true, url)
  for (const url of ['http://localhost.test', 'http://10.0.0.1', 'ftp://localhost', 'blob:x'])
    assert.equal(secure(url), false, url)
})

test('a late watch registration is cancelled without removing its replacement', async () => {
  const source = new AbortController()
  const cancelled = []
  const callbacks = []
  const pending = []
  const remote = Object.assign(new EventTarget(), {
    state: 'disconnected',
    prompt: async () => {},
    watchAvailability(fn) {
      callbacks.push(fn)
      return new Promise((resolve) => pending.push(resolve))
    },
    async cancelWatchAvailability(id) {
      cancelled.push(id)
    },
  })
  let changes = 0
  const cast = new Cast({ remote }, source.signal, () => changes++)
  assert.equal(callbacks.length, 0)
  const prior = cast.discover(true)
  await assert.rejects(cast.discover(true), /Already/)
  await cast.discover(false)
  const next = cast.discover(true)
  pending[1](6)
  await next
  pending[0](5)
  await assert.rejects(prior, { name: 'AbortError' })
  callbacks[1](true)
  callbacks[0](false)
  assert.equal(cast.available, true)
  assert.deepEqual(cancelled, [5])
  remote.state = 'connected'
  remote.dispatchEvent(new Event('connect'))
  assert.equal(cast.state, 'connected')
  assert.equal(changes, 3)
  source.abort()
  assert.deepEqual(cancelled, [5, 6])
  callbacks[1](true)
  remote.dispatchEvent(new Event('disconnect'))
  assert.equal(changes, 3)
  assert.equal(cast.available, undefined)
  assert.equal(cast.state, undefined)
})

test('only one receiver prompt may be pending and replacement retires its result', async () => {
  const source = new AbortController()
  let finish
  const remote = Object.assign(new EventTarget(), {
    prompt: () =>
      new Promise((resolve) => {
        finish = resolve
      }),
  })
  const cast = new Cast({ remote }, source.signal, () => {})
  const opened = cast.prompt()
  await assert.rejects(cast.prompt(), /already/)
  source.abort()
  finish()
  await assert.rejects(opened, { name: 'AbortError' })
  await assert.rejects(cast.prompt(), { name: 'AbortError' })
})

test('WebKit picker events follow explicit discovery and stop on source cancellation', async () => {
  const source = new AbortController()
  let opened = 0
  const video = Object.assign(new EventTarget(), {
    webkitShowPlaybackTargetPicker() {
      opened++
    },
  })
  const cast = new Cast(video, source.signal, () => {})
  const available = () =>
    video.dispatchEvent(
      Object.assign(new Event('webkitplaybacktargetavailabilitychanged'), {
        availability: 'available',
      }),
    )
  available()
  assert.equal(cast.available, undefined)
  await cast.discover(true)
  available()
  assert.equal(cast.available, true)
  await cast.prompt()
  assert.equal(opened, 1)
  assert.equal(cast.state, 'disconnected')
  video.webkitCurrentPlaybackTargetIsWireless = true
  assert.equal(cast.state, 'connected')
  await cast.discover(false)
  available()
  assert.equal(cast.available, undefined)
  source.abort()
})
