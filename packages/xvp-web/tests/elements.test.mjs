import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { default: init } = await server.ssrLoadModule('/packages/xvp-web/generated/xvp.js')
const { StreamPlayer } = await server.ssrLoadModule('/packages/xvp-web/src/streams.ts')
const { Elements } = await server.ssrLoadModule('/packages/xvp-web/src/elements.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })

class Video extends EventTarget {
  attributes = new Set()
  loads = 0
  paused = true
  // iPhone ignores a new volume.
  get volume() {
    return 1
  }
  set volume(_) {}
  getAttributeNames() {
    return [...this.attributes]
  }
  removeAttribute(name) {
    this.attributes.delete(name)
  }
  load() {
    this.loads++
  }
  async play() {}
  pause() {}
  remove() {}
}

function setup(t, vendor, isActive = false) {
  const created = []
  const navigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator')
  const value = { vendor, userActivation: { isActive } }
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value })
  globalThis.document = {
    createElement() {
      created.push(new Video())
      return created.at(-1)
    },
  }
  t.after(() => {
    Object.defineProperty(globalThis, 'navigator', navigator)
    delete globalThis.document
  })
  return { created, elements: new Elements() }
}

const APPLE = 'Apple Computer, Inc.'
const stream = (elements, options) =>
  new StreamPlayer('hls', () => {}, 'movie.m3u8', { after() {} }, {}, { elements, ...options })

test('Safari continues with the element that a tap started', (t) => {
  const { created, elements } = setup(t, APPLE)
  const first = stream(elements)
  const video = first.videoElement ?? created[0]
  video.attributes.add('style').add('playsinline')
  first.close()
  assert.equal(video.attributes.size, 0)
  const second = stream(elements)
  assert.equal(created.length, 1)
  second.close()
})

test('a protected stream keeps its element to itself', (t) => {
  const { created, elements } = setup(t, APPLE)
  stream(elements, { drm: {} }).close()
  stream(elements).close()
  assert.equal(created.length, 2)
})

test('other browsers get a new element for every stream', (t) => {
  const { created, elements } = setup(t, 'Google Inc.', true)
  elements.unlock()
  stream(elements).close()
  stream(elements).close()
  assert.equal(created.length, 2)
})

test('a tap unlocks an element for the next source, and only a tap does', (t) => {
  const { created, elements } = setup(t, APPLE)
  elements.unlock()
  assert.equal(created.length, 0)
  navigator.userActivation.isActive = true
  elements.unlock()
  assert.equal(created[0].loads, 1)
  assert.equal(elements.take(), created[0])
})

test('a refused start pauses the stream and says why', async (t) => {
  const { created, elements } = setup(t, APPLE)
  const player = stream(elements)
  t.after(() => player.close())
  created[0].play = async () => {
    throw new DOMException('Not allowed.', 'NotAllowedError')
  }
  player.apply(player.session.loaded(performance.now()))
  player.toggle()
  assert.equal(player.playing, true)
  await new Promise(setImmediate)
  assert.equal(player.playing, false)
  assert.notEqual(player.state, 'error')
  assert.match(player.message, /user gesture/)
})
