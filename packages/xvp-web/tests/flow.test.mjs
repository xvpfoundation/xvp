import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { feed, Flow } = await server.ssrLoadModule('/packages/xvp-web/src/decode.ts')
await server.close()

const packets = (count) =>
  new ReadableStream({
    start(controller) {
      for (let i = 0; i < count; i++) controller.enqueue({ timestamp: i * 40000 })
      controller.close()
    },
  }).getReader()

// Playback wakes the feeder on every display frame.
function display(t, flow) {
  const timer = setInterval(() => flow.wake(), 8)
  t.after(() => clearInterval(timer))
}

test('a decoder that takes packets and returns nothing is reported', async (t) => {
  const flow = new Flow()
  display(t, flow)
  let taken = 0
  const decoder = { decodeQueueSize: 0, decode: () => taken++, flush: async () => {} }
  await feed(packets(200), decoder, AbortSignal.timeout(5000), () => true, flow)
  assert.match(flow.failure.error.message, /stopped producing output/)
  assert.equal(taken, 64)
})

test('a decoder that answers late receives every packet in bounded runs', async (t) => {
  const flow = new Flow()
  display(t, flow)
  const held = []
  let most = 0
  let returned = 0
  const decoder = {
    decodeQueueSize: 0,
    decode(packet) {
      held.push(packet)
      most = Math.max(most, held.length)
      // Return pictures in bursts, as WebKit does.
      if (held.length === 20)
        setTimeout(() => {
          for (const { timestamp } of held.splice(0)) {
            returned++
            flow.produced(timestamp)
          }
        }, 5)
    },
    async flush() {
      returned += held.splice(0).length
    },
  }
  await feed(packets(200), decoder, AbortSignal.timeout(5000), () => true, flow)
  assert.equal(returned, 200)
  assert.ok(most <= 32, 'Held ' + most)
})
