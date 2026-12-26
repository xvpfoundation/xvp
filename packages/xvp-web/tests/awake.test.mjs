import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { Awake } = await server.ssrLoadModule('/packages/xvp-web/src/awake.ts')
await server.close()

const settle = () => new Promise((resolve) => setImmediate(resolve))
const film = { playing: true, media: { video: {} } }

function device(t, request) {
  const page = Object.assign(new EventTarget(), { hidden: false })
  const locks = []
  const wakeLock = {
    async request(type) {
      await request?.()
      const lock = { type, released: false, release: async () => (lock.released = true) }
      locks.push(lock)
      return lock
    },
  }
  for (const [name, value] of [
    ['document', page],
    ['navigator', { wakeLock }],
  ]) {
    const before = Object.getOwnPropertyDescriptor(globalThis, name)
    Object.defineProperty(globalThis, name, { value, configurable: true })
    t.after(() =>
      before ? Object.defineProperty(globalThis, name, before) : delete globalThis[name],
    )
  }
  return { page, locks, held: () => locks.filter((lock) => !lock.released).length }
}

test('a moving picture holds one screen lock and a pause drops it', async (t) => {
  const { locks, held } = device(t)
  const awake = new Awake()
  awake.update({ ...film, playing: false })
  awake.update({ playing: true, media: {} })
  await settle()
  assert.equal(locks.length, 0, 'Paused video and playing music leave the screen alone')
  for (let i = 0; i < 5; i++) awake.update(film)
  await settle()
  assert.equal(locks.length, 1)
  assert.equal(locks[0].type, 'screen')
  awake.update({ ...film, playing: false })
  await settle()
  assert.equal(held(), 0)
})

test('a page that returns takes the lock again', async (t) => {
  const { page, locks, held } = device(t)
  const awake = new Awake()
  awake.update(film)
  await settle()
  // The browser drops the lock of a hidden page.
  page.hidden = true
  locks[0].released = true
  page.dispatchEvent(new Event('visibilitychange'))
  await settle()
  assert.equal(locks.length, 1)
  page.hidden = false
  page.dispatchEvent(new Event('visibilitychange'))
  await settle()
  assert.equal(held(), 1)
  awake.release()
  await settle()
  page.dispatchEvent(new Event('visibilitychange'))
  await settle()
  assert.equal(held(), 0)
  assert.equal(locks.length, 2)
})

test('a lock granted after the pause is returned, and a refusal is harmless', async (t) => {
  let grant
  const { held, locks } = device(t, () => new Promise((resolve) => (grant = resolve)))
  const awake = new Awake()
  awake.update(film)
  awake.release()
  grant()
  await settle()
  assert.equal(locks.length, 1)
  assert.equal(held(), 0)

  navigator.wakeLock.request = async () => {
    throw new DOMException('Low battery', 'NotAllowedError')
  }
  awake.update(film)
  await settle()
  awake.release()
})
