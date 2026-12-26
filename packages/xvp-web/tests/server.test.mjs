// A page that is rendered on a server imports the package there, too.
import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
test.after(() => server.close())
const load = (name) => server.ssrLoadModule(`/packages/xvp-web/src/${name}.ts`)

test('a server can import the engine and the finished player', async () => {
  // Node has a navigator without a vendor.
  assert.equal(typeof document, 'undefined')
  assert.equal(typeof (await load('sdk')).createPlayer, 'function')
  assert.equal(typeof (await load('ui/player')).XvpPlayerElement, 'function')
})
