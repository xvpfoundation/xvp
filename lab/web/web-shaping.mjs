// Pace actual HTTP bodies. A connection reset is a transport fault, not a
// simulation of individual lost IP packets or TCP congestion control.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { chromium, firefox, webkit } from './browsers.mjs'
import { corpus } from '../shared/generate.mjs'
import { serve } from '../shared/server.mjs'

const name = process.env.XVP_BROWSER ?? 'chrome'
const engine = new Map([
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(name)
if (!engine) throw Error('Use chrome, firefox or webkit')
const sdk = process.env.XVP_SDK ?? 'dist-web'
const assets = ['index.js', ...readdirSync(join(sdk, 'assets')).map((n) => 'assets/' + n)]
const { dir, key } = corpus()
const routes = new Map()
const requests = []
const html = `<!doctype html><meta charset="utf-8"><main style="width:640px;height:360px"></main>
<script type="module">
import {createPlayer} from '/bench/index.js'
window.player=await createPlayer(document.querySelector('main'))
window.player.volume = 0
</script>`

for (const mode of ['steady', 'variable', 'reset']) {
  for (const file of ['adaptive.m3u8', 'low.m3u8', 'high.m3u8']) {
    const body = readFileSync(join(dir, file))
    routes.set('/' + mode + '/' + file, (_, res) =>
      res.writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' }).end(body),
    )
  }
  for (const height of ['low', 'high'])
    for (const index of [0, 1, 2]) {
      const file = height + index + '.ts'
      const body = readFileSync(join(dir, file))
      let reads = 0
      routes.set('/' + mode + '/' + file, (_, res) => {
        const cut = mode === 'reset' && index === 1 && !reads
        reads++
        const rate = mode === 'variable' && index === 1 ? 2450000 : 12000000
        const record = { file, rate, cut, bytes: 0, ms: 0, gap: 0 }
        requests.push(record)
        const at = performance.now()
        let last = at
        res.writeHead(200, { 'Content-Type': 'video/mp2t', 'Content-Length': body.length })
        async function send() {
          while (record.bytes < body.length) {
            const end = Math.min(record.bytes + 8192, body.length)
            // Absolute pacing prevents scheduler overhead accumulating into
            // an unintended bandwidth change. Some chunks arrive in bursts.
            const jitter = mode === 'variable' ? [0, 35, 5, 18][(record.bytes / 8192) % 4] : 0
            await sleep(Math.max(0, at + (end * 8000) / rate + jitter - performance.now()))
            if (res.destroyed) return
            const now = performance.now()
            record.gap = Math.max(record.gap, Math.round(now - last))
            last = now
            record.ms = Math.round(now - at)
            res.write(body.subarray(record.bytes, end))
            record.bytes = end
            if (cut && end >= 32768) {
              await sleep(20)
              res.destroy()
              return
            }
          }
          res.end()
        }
        send().catch(() => res.destroy())
      })
    }
}

async function observe(mode) {
  const p = window.player
  await p.open('/' + mode + '/adaptive.m3u8', { protocol: 'hls' })
  const v = document.querySelector('video')
  const widths = []
  const times = []
  const events = []
  let waits = 0
  let callback
  const frames = []
  const ctx = new OffscreenCanvas(48, 27).getContext('2d', { willReadFrequently: true })
  const tick = (_, m) => {
    times.push(m.mediaTime)
    if (widths.at(-1) !== v.videoWidth) widths.push(v.videoWidth)
    const interval = Math.floor(m.mediaTime)
    if (interval < 6 && !frames[interval] && m.mediaTime - interval > 0.25) {
      ctx.drawImage(v, 0, 0, 48, 27)
      frames[interval] = ctx.getImageData(0, 0, 48, 27).data
    }
    callback = v.requestVideoFrameCallback(tick)
  }
  callback = v.requestVideoFrameCallback(tick)
  const start = performance.now()
  for (const type of ['waiting', 'playing', 'stalled', 'ended']) {
    v.addEventListener(type, () => {
      events.push([
        type,
        Math.round(performance.now() - start),
        Math.round(v.currentTime * 1000),
        v.readyState,
        v.buffered.length ? Math.round(v.buffered.end(v.buffered.length - 1) * 1000) : 0,
      ])
    })
  }
  v.addEventListener('waiting', () => {
    if (v.currentTime > 0 && !v.ended) waits++
  })
  p.play()
  while (!v.ended && p.playback.state !== 'error' && performance.now() - start < 14000)
    await new Promise((resolve) => setTimeout(resolve, 25))
  v.cancelVideoFrameCallback(callback)
  const q = v.getVideoPlaybackQuality()
  const motion = Array.from({ length: 5 }, (_, i) =>
    frames[i] && frames[i + 1]
      ? frames[i].reduce((sum, value, j) => sum + Math.abs(value - frames[i + 1][j]), 0)
      : 0,
  )
  return {
    state: p.playback.state,
    ended: v.ended,
    time: v.currentTime,
    widths,
    waits,
    retries: p.playback.retries,
    events,
    total: q.totalVideoFrames,
    dropped: q.droppedVideoFrames,
    callbacks: times.length,
    distinct: new Set(times).size,
    motion,
  }
}

const { base, server } = await serve(0, {
  mediaOnly: true,
  captionRoutes: routes,
  extraFiles: assets.map((n) => ['/bench/' + n, join(sdk, n)]),
  installed: (_, res) => res.writeHead(200, { 'Content-Type': 'text/html' }).end(html),
})
let browser
try {
  browser = await engine.launch(name === 'chrome' ? { channel: 'chrome' } : {})
  console.log(
    name,
    browser.version(),
    key,
    createHash('sha256')
      .update(readFileSync(join(sdk, 'index.js')))
      .digest('hex'),
  )
  for (const mode of ['steady', 'variable', 'reset']) {
    requests.length = 0
    const page = await browser.newPage()
    try {
      await page.goto(base + '/installed')
      await page.waitForFunction(() => window.player !== undefined, null, { timeout: 5000 })
      const r = await page.evaluate(observe, mode)
      console.log(mode, JSON.stringify({ requests, ...r }))
      const expected =
        mode === 'variable'
          ? ['low0.ts', 'high1.ts', 'low2.ts']
          : ['low0.ts', 'high1.ts', 'high2.ts']
      if (mode === 'reset') expected.splice(1, 0, 'high1.ts')
      assert.deepEqual(
        requests.map((request) => request.file),
        expected,
      )
      for (const req of requests) {
        if (req.cut) assert.equal(req.bytes, 32768)
        else assert.equal(req.bytes, readFileSync(join(dir, req.file)).length)
        assert.ok(req.ms >= (req.bytes * 8000) / req.rate - 2)
      }
      if (mode === 'variable') assert.ok(requests[1].gap >= 50)
      assert.deepEqual(r.widths, mode === 'variable' ? [480, 1280, 480] : [480, 1280])
      assert.ok(r.ended && r.time >= 5.95 && r.distinct >= 120 && r.motion.every((n) => n > 500))
      assert.equal(r.total, 144)
      assert.equal(r.dropped, 0)
      assert.equal(r.waits, 0)
      assert.equal(r.retries, 0)
    } catch (e) {
      console.error(mode, e.message, JSON.stringify(requests))
      process.exitCode = 1
    } finally {
      await page.close()
    }
  }
} finally {
  await browser?.close()
  server.close()
  server.closeAllConnections()
}
