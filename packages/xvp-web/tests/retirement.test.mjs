import { after, test } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
const { Shutdown, VideoRetirement, stopWorker } = await server.ssrLoadModule(
  '/packages/xvp-web/src/shutdown.ts',
)
const timers = new Map()
const clear = globalThis.clearTimeout
globalThis.window = {
  setTimeout(fn, ms) {
    timers.set(fn, ms)
    return fn
  },
}
globalThis.clearTimeout = (timer) => {
  if (!timers.delete(timer)) clear(timer)
}
globalThis.VideoFrame = class {
  closed = 0
  close() {
    this.closed++
  }
}
after(() => {
  globalThis.clearTimeout = clear
})
function reader() {
  return {
    requests: [],
    stops: 0,
    postMessage(data) {
      this.requests.push(data)
    },
    terminate() {
      this.stops++
    },
  }
}
test('retirement closes transferred pictures through acknowledgement only', () => {
  const retired = new VideoRetirement()
  const worker = reader()
  let reason
  retired.replace((signal) => {
    reason = signal
    stopWorker(worker, signal, true)
  })
  assert.deepEqual(worker.requests, ['shutdown'])
  assert.deepEqual([...timers.values()], [150])
  const frame = new VideoFrame()
  const extra = Array.from({ length: 3 }, () => new VideoFrame())
  worker.onmessage({ data: { value: frame, extra, more: true } })
  const second = Array.from({ length: 3 }, () => new VideoFrame())
  worker.onmessage({ data: { value: second[0], extra: second.slice(1) } })
  assert.deepEqual(
    second.map((f) => f.closed),
    [1, 1, 1],
  )
  assert.deepEqual(
    extra.map((f) => f.closed),
    [1, 1, 1],
  )
  assert.equal(frame.closed, 1)
  assert.equal(worker.stops, 0)
  worker.onmessage({ data: 'stopped' })
  retired.close()
  assert.equal(worker.stops, 1)
  const posted = new VideoFrame()
  worker.onmessage({ data: { value: posted } })
  assert.equal(posted.closed, 1)
  assert.equal(worker.stops, 1)
  assert.equal(timers.size, 0)
  const late = reader()
  stopWorker(late, reason, true)
  assert.equal(late.stops, 1)
  assert.deepEqual(late.requests, [])
})
test('an additional seek, deadline, close and worker error bound retirement', () => {
  const retired = new VideoRetirement()
  const begin = () => {
    const worker = reader()
    retired.replace((reason) => stopWorker(worker, reason, true))
    return worker
  }
  const old = begin()
  const pending = begin()
  assert.equal(old.stops, 1)
  assert.equal(timers.size, 1)
  const timer = [...timers.keys()][0]
  timer()
  assert.equal(pending.stops, 1)
  const error = begin()
  error.onmessageerror()
  assert.equal(error.stops, 1)
  const interrupted = begin()
  retired.close()
  assert.equal(interrupted.stops, 1)
  const empty = reader()
  retired.replace((reason) => stopWorker(empty, reason, false))
  assert.equal(empty.stops, 1)
  assert.deepEqual(empty.requests, [])
  assert.equal(timers.size, 0)
})
test('shutdown accounts for forced and acknowledged workers independently', async () => {
  const shutdown = new Shutdown(true)
  const ack = reader(),
    silent = reader(),
    broken = reader()
  broken.postMessage = () => {
    throw Error('Closed')
  }
  for (const worker of [ack, silent, broken]) stopWorker(worker, shutdown.reason, true)
  shutdown.finish()
  ack.onmessage({ data: 'stopped' })
  const expired = [...timers].find(([, delay]) => delay === 1500)
  expired[0]()
  assert.deepEqual(await shutdown.done, { acknowledgedWorkers: 1, forcedWorkers: 2 })
  assert.deepEqual([ack.stops, silent.stops, broken.stops], [1, 1, 1])
  assert.equal(timers.size, 0)
})
