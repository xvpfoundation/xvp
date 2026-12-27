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
const { default: initFiles, Transport } = await server.ssrLoadModule(
  '/packages/xvp-web/generated/files.js',
)
const { Player } = await server.ssrLoadModule('/packages/xvp-web/src/player.ts')
const { Segment } = await server.ssrLoadModule('/packages/xvp-web/src/segment.ts')
await server.close()
await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })
await initFiles({ module_or_path: await readFile('packages/xvp-web/generated/files_bg.wasm') })

for (const [fps, last, pauseAt, expected] of [
  [25, 11, 0.5946667, 560000],
  [30000 / 1001, 9, 0.416, 400400],
]) {
  test(`pause paints the due ${fps.toFixed(2)} fps picture before returning without moving the clock`, (t) => {
    const transport = new Transport(2)
    const wake = () => {}
    const segment = new Segment(transport.seek(0), 0, wake, 0)
    t.after(() => {
      segment.dispose()
      transport.free()
    })
    // Replace browser devices only. Leave the real pause, refresh and queue
    // paths in charge, without a display callback to hide a stale snapshot.
    const audio = { currentTime: 0, state: 'running' }
    const drawn = []
    const player = Object.assign(Object.create(Player.prototype), {
      device: { context: audio },
      transport,
      segment,
      wake,
      live: false,
      media: { video: {} },
      dropped: 0,
      draw(frame) {
        drawn.push(frame.timestamp)
      },
    })
    const enqueue = (index) => {
      const timestamp = Math.round((index * 1e6) / fps)
      segment.queue.picture(timestamp, { timestamp, close() {} })
    }
    segment.queue.finish_audio()
    for (let i = 0; i < 6; i++) enqueue(i)
    transport.toggle(0)
    for (let i = 0; i <= last; i++) {
      audio.currentTime = i / fps
      player.tick()
      enqueue(i + 6)
    }
    assert.equal(player.state, 'playing')
    assert.equal(drawn.at(-1), Math.round((last * 1e6) / fps))

    // The device clock advances during a main-thread stall. Pause before
    // the next animation frame and immediately inspect the displayed picture.
    audio.currentTime = pauseAt
    const before = player.position
    assert.equal(before, pauseAt)
    player.toggle()
    assert.equal(player.state, 'paused')
    assert.equal(player.position, before)
    assert.equal(drawn.at(-1), expected)
    assert.equal(player.dropped, 2)

    const count = drawn.length
    audio.currentTime += 1
    player.tick()
    assert.equal(transport.position(audio.currentTime), before)
    assert.equal(drawn.length, count)
  })
}
