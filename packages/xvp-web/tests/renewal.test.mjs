// What happens to a track when the decoder of the browser fails.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { setTimeout as pause } from 'node:timers/promises'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const load = (path) => server.ssrLoadModule('/packages/xvp-web/' + path)
const { default: init } = await load('generated/xvp.js')
const { default: initFiles } = await load('generated/files.js')
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
await initFiles({ module_or_path: await readFile('packages/xvp-web/generated/files_bg.wasm') })
const { decodeTrack, Flow } = await load('src/decode.ts')
await server.close()

const COUNT = 200
const GROUP = 25
const STEP = 40000

/** Decode a track of eight seconds with a key every second. `fails(index, decoder)` says
 * whether a decoder ends at a sample. Decoders count from 0. */
async function decode({
  fails,
  last = () => true,
  room = () => true,
  reason,
  stop,
  count = COUNT,
}) {
  const flow = new Flow()
  const output = []
  const decoders = []
  const signal = AbortSignal.any([AbortSignal.timeout(5000), ...(stop ? [stop] : [])])
  const read = (from) => {
    let next = Math.max(0, Math.floor((from * 1e6) / STEP / GROUP) * GROUP)
    return new ReadableStream(
      {
        pull(controller) {
          if (next >= count) return controller.close()
          const type = next % GROUP ? 'delta' : 'key'
          controller.enqueue({ type, timestamp: next++ * STEP })
        },
      },
      { highWaterMark: 0 },
    )
  }
  const open = (hardware) => {
    const number = decoders.length
    let started = false
    const decoder = {
      hardware,
      state: 'configured',
      decodeQueueSize: 0,
      decode({ type, timestamp }) {
        assert.equal(decoder.state, 'configured')
        assert.ok(started || type === 'key', 'A decoder began in the middle')
        started = true
        if (fails(timestamp / STEP, number)) {
          decoder.state = 'closed'
          const error = Object.assign(new Error('Decoding failed.'), { name: reason ?? 'Error' })
          return queueMicrotask(() => flow.fail(error))
        }
        queueMicrotask(() => {
          if (decoder.state === 'closed' || flow.repeats(timestamp)) return
          flow.produced(timestamp)
          output.push(timestamp / STEP)
        })
      },
      async flush() {},
      close: () => (decoder.state = 'closed'),
    }
    decoders.push(decoder)
    return decoder
  }
  const waking = setInterval(() => flow.wake(), 5)
  try {
    await decodeTrack(0, read, open, signal, room, flow, last)
  } catch (error) {
    return { error, output, decoders }
  } finally {
    clearInterval(waking)
  }
  return { output, decoders }
}
const all = Array.from({ length: COUNT }, (_, index) => index)

test('a new decoder goes on where a lost one stopped', async () => {
  const { output, decoders } = await decode({ fails: (at, decoder) => at === 60 + 40 * decoder })
  assert.deepEqual(output, all)
  assert.equal(decoders.length, 5)
  assert.ok(decoders.every(({ hardware }) => !hardware))
})

test('a damaged sample costs the rest of its group and no more', async () => {
  const { output, decoders } = await decode({ fails: (at) => at === 60 })
  assert.deepEqual(output, [...all.slice(0, 60), ...all.slice(75)])
  assert.deepEqual(
    decoders.map(({ hardware }) => hardware),
    [false, false, true, false],
  )
})

test('damage over several groups ends as well', async () => {
  const { output } = await decode({ fails: (at) => at >= 60 && at < 110 })
  assert.deepEqual(output, [...all.slice(0, 60), ...all.slice(125)])
})

test('damage at the end ends the track there', async () => {
  const { output, error } = await decode({ fails: (at) => at >= 180 })
  assert.equal(error, undefined)
  assert.deepEqual(output, all.slice(0, 180))
})

test('a decoder in hardware gets a chance and then stays', async () => {
  const { output, decoders } = await decode({ fails: (at, decoder) => decoder !== 2 })
  assert.deepEqual(output, all)
  assert.deepEqual(
    decoders.map(({ hardware }) => hardware),
    [false, false, true],
  )
})

test('a track that nothing decodes fails after a few tries', async () => {
  const { error, output, decoders } = await decode({ fails: () => true, count: 60 * GROUP })
  assert.match(error.message, /Decoding failed/)
  assert.deepEqual(output, [])
  assert.ok(decoders.length < 9, decoders.length + ' decoders')
})

test('another kind of decoder takes over at once if there is one', async () => {
  const { error, decoders } = await decode({ fails: (at) => at === 60, last: () => false })
  assert.match(error.message, /Decoding failed/)
  assert.equal(decoders.length, 1)
})

test('a decoder that the browser took back is no reason for another kind', async () => {
  const reason = 'QuotaExceededError'
  const lost = await decode({ fails: (at, i) => at === 60 && !i, last: () => false, reason })
  assert.deepEqual(lost.output, all)
  const broken = await decode({ fails: (at) => at === 60, last: () => false, reason })
  assert.match(broken.error.message, /Decoding failed/)
})

test('a full queue needs no new decoder', async () => {
  let full = false
  const stop = new AbortController()
  const fails = (at) => at === 60 && (full = true)
  const job = decode({ fails, room: () => !full, stop: stop.signal })
  await pause(100)
  stop.abort()
  const { decoders } = await job
  assert.equal(decoders.length, 1)
})

test('a failure does not wait for a slow source', async () => {
  const flow = new Flow()
  const silent = () => new ReadableStream({ pull: () => new Promise(() => {}) })
  const decoder = { state: 'configured', decodeQueueSize: 0, close() {} }
  const { signal } = new AbortController()
  const job = decodeTrack(
    0,
    silent,
    () => decoder,
    signal,
    () => true,
    flow,
    () => false,
  )
  await pause(10)
  flow.fail(new Error('Gone.'))
  const late = pause(1000).then(() => assert.fail('Still waiting'))
  await assert.rejects(Promise.race([job, late]), /Gone/)
})
