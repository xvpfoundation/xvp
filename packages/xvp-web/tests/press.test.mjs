import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { Player } = await server.ssrLoadModule('/packages/xvp-web/src/player.ts')
await server.close()

const APPLE = 'Apple Computer, Inc.'
/** A player that shall play while the browser holds its sound. `after` moves the clock. */
function start(t, vendor, { used, active = false, context = false }) {
  const { navigator, window } = globalThis
  const userActivation = { hasBeenActive: used, isActive: active }
  Object.defineProperty(globalThis, 'navigator', {
    value: { vendor, userActivation },
    configurable: true,
  })
  t.mock.timers.enable({ apis: ['setTimeout'] })
  globalThis.window = globalThis
  t.after(() => {
    Object.defineProperty(globalThis, 'navigator', { value: navigator, configurable: true })
    globalThis.window = window
    t.mock.timers.reset()
  })
  const player = Object.create(Player.prototype, {
    playing: { value: true, writable: true },
    toggle: {
      value() {
        this.playing = false
      },
    },
  })
  Object.assign(player, {
    device: { context: { state: 'suspended', currentTime: 0 } },
    pressed: context,
    live: false,
    message: '',
    wake() {},
  })
  player.awaitSound()
  return {
    after(ms) {
      t.mock.timers.tick(ms)
      return [player.playing, Boolean(player.message)]
    },
  }
}

for (const [name, vendor, page] of [
  ['nobody has used the page', 'Google Inc.', { used: false }],
  ['nobody has used the page in Safari', APPLE, { used: false, context: true }],
  ['a file is dropped in Safari', APPLE, { used: true }],
])
  test(`playback stops and says why when ${name}`, (t) => {
    const player = start(t, vendor, page)
    assert.deepEqual(player.after(299), [true, false])
    assert.deepEqual(player.after(1), [false, true])
  })

for (const [name, vendor, page] of [
  ['a page that was used', 'Google Inc.', { used: true }],
  ['a press in Safari', APPLE, { used: true, active: true }],
  ['a context that a press has started', APPLE, { used: true, context: true }],
])
  test(`a slow sound device gets its time after ${name}`, (t) => {
    const player = start(t, vendor, page)
    assert.deepEqual(player.after(2999), [true, false])
    // It says what may be wrong. Sound that comes even later still starts playback.
    assert.deepEqual(player.after(1), [true, true])
  })
