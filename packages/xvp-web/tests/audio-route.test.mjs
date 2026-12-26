import assert from 'node:assert/strict'
import test from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
const { AudioRoute } = await server.ssrLoadModule('/packages/xvp-web/src/audio-route.ts')
await server.close()

function fixture(t) {
  const sink = Object.assign(new EventTarget(), {
    sinkId: '',
    onsinkchange: null,
    async setSinkId(id) {
      this.sinkId = id
      this.dispatchEvent(new Event('sinkchange'))
    },
  })
  const scans = []
  const devices = Object.assign(new EventTarget(), {
    ondevicechange: null,
    enumerateDevices() {
      const scan = Promise.withResolvers()
      scans.push(scan)
      return scan.promise
    },
  })
  const before = Object.getOwnPropertyDescriptor(navigator, 'mediaDevices')
  Object.defineProperty(navigator, 'mediaDevices', { value: devices, configurable: true })
  t.after(() => {
    if (before) Object.defineProperty(navigator, 'mediaDevices', before)
    else delete navigator.mediaDevices
  })
  let pauses = 0
  const route = new AudioRoute(() => pauses++)
  return {
    route,
    sink,
    scans,
    choose: (id) => route.select(sink, id, true, () => sink),
    pauses: () => pauses,
    notify: () => devices.dispatchEvent(new Event('devicechange')),
  }
}

test('device changes coalesce and only a current missing output pauses', async (t) => {
  const { choose, notify, scans, pauses, route } = fixture(t)
  await choose('A')
  for (let i = 0; i < 100; i++) notify()
  assert.equal(scans.length, 1)
  scans[0].resolve([])
  await setImmediate()
  assert.equal(scans.length, 2)
  scans[1].resolve([{ kind: 'audiooutput', deviceId: 'A' }])
  await setImmediate()
  assert.equal(pauses(), 0)
  notify()
  await choose('B')
  scans[2].resolve([])
  await setImmediate()
  assert.equal(pauses(), 0)
  notify()
  scans[3].resolve([{ kind: 'audioinput', deviceId: 'B' }])
  await setImmediate()
  assert.equal(pauses(), 1)
  assert.equal(route.lost, true)
  notify()
  assert.equal(scans.length, 4)
  await choose('C')
  assert.equal(route.lost, false)
  notify()
  scans[4].reject(Error('permission withdrawn'))
  await setImmediate()
  assert.equal(pauses(), 2)
})

test('source changes retire selectors and device listeners', async (t) => {
  const { choose, sink, route, notify, scans, pauses } = fixture(t)
  await choose('A')
  notify()
  route.reset()
  scans[0].resolve([])
  sink.dispatchEvent(new Event('sinkchange'))
  const wait = Promise.withResolvers()
  sink.setSinkId = () => wait.promise
  const pending = choose('B')
  await assert.rejects(choose('C'), /pending/)
  route.reset()
  wait.resolve()
  await assert.rejects(pending, { name: 'AbortError' })
  assert.equal(pauses(), 0)
  assert.equal(route.watching, false)
})

test('replacing a protected renderer pauses once and a failed selection leaves protection in place', async (t) => {
  const { choose, sink, route, pauses } = fixture(t)
  await choose('')
  sink.setSinkId = async () => {
    throw Error('refused')
  }
  await assert.rejects(choose('B'), /refused/)
  route.check(sink)
  assert.equal(pauses(), 0)
  route.check(new EventTarget())
  route.check(new EventTarget())
  assert.equal(pauses(), 1)
})
