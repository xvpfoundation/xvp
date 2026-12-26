import { execFileSync } from 'node:child_process'
import { readdirSync } from 'node:fs'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chromium, firefox, webkit } from './browsers.mjs'
import { serve } from '../shared/server.mjs'

test(
  'archive seeks preserve every pixel and drain the final video packet',
  { timeout: 60000 },
  async (t) => {
    const { base, key, server } = await serve()
    t.after(() => {
      server.close()
      server.closeAllConnections()
    })
    const engine = process.env.XVP_BROWSER ?? 'chrome'
    const browser = await { chrome: chromium, firefox, webkit }[engine].launch(
      engine === 'chrome' ? { channel: 'chrome' } : {},
    )
    t.after(() => browser.close())
    const page = await browser.newPage()
    await page.goto(base + '/player')
    const movie = 'mov-rpza-pcm_s16be.mov'
    // FFmpeg tolerates a noncanonical RPZA chunk signature. Our optimized
    // seek must refuse to trust it and recover with a clean sequential decode.
    const packets = JSON.parse(
      execFileSync('ffprobe', [
        '-v',
        'error',
        '-select_streams',
        'v:0',
        '-show_entries',
        'packet=pos',
        '-of',
        'json',
        '.lab/' + key + '/' + movie,
      ]),
    ).packets
    const entry = readdirSync('dist/assets').find((name) => /^codec-worker-.*\.js$/.test(name))
    const result = await page.evaluate(
      async ({ worker, rpza, offset: signature }) => {
        async function read(file, start, remember = false, seek) {
          const decoder = new Worker('/assets/' + worker, { type: 'module' })
          const frames = new Map()
          // Both seek routes suppress earlier pictures. Observe reads from the
          // start of the file to distinguish an actual reopen from a fast seek.
          const channel = seek && new MessageChannel()
          try {
            return await new Promise((resolve, reject) => {
              decoder.onerror = (event) => reject(Error(event.message))
              decoder.onmessage = async ({ data }) => {
                if (data.error) return reject(Error(data.error))
                if (data.done) return resolve(frames)
                // Progress renews the deadline. The outstanding pull is still pending.
                if (data.progress === true) return
                const frame = data.value
                if (!(frame instanceof VideoFrame)) return reject(Error('Unexpected worker reply'))
                try {
                  if (seek && !frames.size) seek.previous = data.previous
                  if (frames.has(frame.timestamp))
                    throw Error('Repeated picture timestamp ' + frame.timestamp)
                  let pixels
                  if (remember) {
                    pixels = new Uint8Array(frame.allocationSize())
                    await frame.copyTo(pixels)
                  }
                  frames.set(frame.timestamp, pixels)
                  decoder.postMessage(null)
                } catch (error) {
                  reject(error)
                } finally {
                  frame.close()
                }
              }
              const job = { file, start, track: 'video', software: true }
              if (!channel) return decoder.postMessage(job)
              const { port1, port2 } = channel
              port1.onmessage = async ({ data: { offset, count } }) => {
                try {
                  if (offset === 0) seek.opens++
                  const bytes = new Uint8Array(
                    await file.slice(offset, offset + count).arrayBuffer(),
                  )
                  port1.postMessage(bytes, [bytes.buffer])
                } catch (error) {
                  reject(error)
                }
              }
              decoder.postMessage({ ...job, file: { size: file.size, port: port2 } }, [port2])
            })
          } finally {
            channel?.port1.close()
            decoder.terminate()
          }
        }
        const load = async (name) => (await fetch('/media/' + name)).blob()
        const file = await load(rpza)
        const full = await read(file, 0, true)
        async function verify(input, reference = full, start = 4) {
          const seek = { opens: 0 }
          const frames = await read(input, start, true, seek)
          for (const [timestamp, actual] of frames) {
            const expected = reference.get(timestamp)
            if (
              !expected ||
              expected.length !== actual.length ||
              actual.some((value, i) => value !== expected[i])
            )
              throw Error(
                'Incorrect reconstructed picture after seek to ' + start + 's at ' + timestamp,
              )
          }
          return { ...seek, times: Array.from(frames.keys()) }
        }
        const bytes = new Uint8Array(await file.arrayBuffer())
        if (bytes[signature] !== 0xe1) throw Error('Missing RPZA signature')
        bytes[signature] = 0xe2
        // SMC can retain unchanged blocks across a MOV sync sample.
        // Check the whole picture, including the frame before the requested time.
        const graphics = await load('graphics.mov')
        const sequential = await read(graphics, 0, true)
        return {
          graphics: await verify(graphics, sequential, 3.25),
          graphicsEnd: await verify(graphics, sequential, 6),
          full: full.size,
          optimized: await verify(file),
          fallback: await verify(new Blob([bytes])),
          gxf: (await read(await load('archive.gxf'), 0)).size,
          wtv: (await read(await load('dvr.wtv'), 0)).size,
        }
      },
      { worker: entry, rpza: movie, offset: Number(packets[25].pos) },
    )
    assert.equal(result.full, 144)
    const times = Array.from({ length: 144 }, (_, i) => Math.round((i * 1e6) / 24))
    // The verified block history may become complete at the target itself.
    // A sequential reopen also has the predecessor and the time before it.
    assert.equal(result.optimized.opens, 1)
    const first = result.optimized.times[0] === times[96] ? 96 : 95
    assert.deepEqual(result.optimized.times, times.slice(first))
    assert.deepEqual(result.fallback, { opens: 2, previous: times[94], times: times.slice(95) })
    assert.deepEqual(result.graphics.times, times.slice(77))
    assert.deepEqual(result.graphicsEnd.times, times.slice(-1))
    assert.equal(result.gxf, 150)
    assert.equal(result.wtv, 144)
  },
)
