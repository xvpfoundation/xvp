import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { Worker } = await server.ssrLoadModule('/packages/xvp-web/src/worker.ts')
await server.close()

const started = []
globalThis.origin = 'https://page.test'
globalThis.Worker = class {
  constructor(script, options) {
    started.push([String(script), options])
  }
}
const options = { type: 'module' }

test('a worker from the origin of the page starts as it is', (t) => {
  const made = t.mock.method(URL, 'createObjectURL')
  const script = new URL('https://page.test/xvp/assets/sound-worker.js')
  assert.ok(new Worker(script, options) instanceof globalThis.Worker)
  assert.deepEqual(started.splice(0), [[script.href, options]])
  assert.equal(made.mock.callCount(), 0)
})

test('a worker from another origin starts through one of the page', async () => {
  const script = new URL('https://cdn.test/xvp/assets/sound-worker.js?no-inline')
  assert.ok(new Worker(script, options) instanceof globalThis.Worker)
  new Worker(script, options)
  const [[first, given], [second]] = started.splice(0)
  assert.match(first, /^blob:/)
  assert.equal(given, options)
  assert.equal(second, first, 'The same worker needs no second address')
  assert.equal(await (await fetch(first)).text(), `import ${JSON.stringify(script.href)}`)
})
