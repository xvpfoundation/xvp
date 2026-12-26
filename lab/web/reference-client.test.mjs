import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { runInNewContext } from 'node:vm'

for (const lazy of [true, false])
  test('reference startup and watchdog with ' + (lazy ? 'lazy' : 'eager') + ' audio', async () => {
    // Run the browser module in isolation with only the SDK and meter imports replaced.
    const source = readFileSync(new URL('./reference-client.mjs', import.meta.url), 'utf8')
    const probe = Promise.withResolvers()
    const deadline = Promise.withResolvers()
    const events = []
    const button = { dataset: { index: '0', total: '2' } }
    const canvas = { width: 640, height: 360 }
    const window = new EventTarget()
    const nodes = { button, 'main canvas': canvas, main: {}, output: {} }
    class Surface {
      drawImage() {}
      start() {}
    }
    const { drawImage, start } = Surface.prototype
    const activate = () => {
      window.meter = {
        context: {
          resume() {
            events.push('resume')
          },
        },
      }
    }
    const host = {
      Blob,
      TextEncoder,
      window,
      document: { querySelector: (key) => nodes[key] },
      AudioNode: Surface,
      HTMLMediaElement: Surface,
      CanvasRenderingContext2D: Surface,
      AudioBufferSourceNode: Surface,
      AbortController,
      performance,
      clearTimeout,
      setTimeout: (expire, ms) => deadline.resolve({ expire, ms }),
      instrument() {
        if (!lazy) activate()
      },
      createPlayer: () => ({
        probe(_, signal) {
          signal.addEventListener('abort', () => events.push('abort'))
          return probe.promise
        },
        async open(input, options) {
          assert.equal(lazy, true)
          assert.equal(options.protocol, 'file')
          assert.equal(options.software, true)
          assert.equal(input.type, 'audio/wav')
          const wav = Buffer.from(await input.arrayBuffer())
          assert.equal(wav.toString('ascii', 0, 4), 'RIFF')
          assert.equal(wav.readUInt32LE(4), wav.length - 8)
          assert.equal(wav.toString('ascii', 8, 16), 'WAVEfmt ')
          assert.equal(wav.readUInt32LE(16), 16)
          assert.equal(wav.readUInt32LE(24), 8000)
          assert.equal(wav.toString('ascii', 36, 40), 'data')
          assert.equal(wav.readUInt32LE(40), 1600)
          assert.deepEqual(wav.subarray(44), Buffer.alloc(1600))
          events.push('prime')
          activate()
        },
        destroy: () => events.push('destroy'),
      }),
      async fetch(path, { body }) {
        events.push(path)
        if (!body) return new Response('clip')
        events.push(JSON.parse(body).error)
        return Response.json({ failed: 1 })
      },
    }
    await runInNewContext('(async () => {\n' + source.replace(/^import .*$/gm, '') + '\n})()', host)
    assert.deepEqual(events, lazy ? ['prime'] : [])
    events.length = 0
    const pending = button.onclick()
    const { expire, ms } = await deadline.promise
    assert.equal(ms, 30000)
    expire()
    await pending
    probe.resolve({ audioOnly: false })
    await setImmediate()
    assert.deepEqual(events, [
      'resume',
      '/clip/0',
      'abort',
      'destroy',
      '/result/0',
      'Clip watchdog expired',
    ])
    assert.equal(button.textContent, 'Next batch')
    assert.equal(canvas.width + canvas.height, 0)
    assert.equal(window.meter, undefined)
    assert.equal(Surface.prototype.drawImage, drawImage)
    assert.equal(Surface.prototype.start, start)
  })
