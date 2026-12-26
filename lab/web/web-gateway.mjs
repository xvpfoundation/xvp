// Plays what a gateway sends over each transport, or over those named, with the packed SDK.
import { chromium, webkit, firefox } from './browsers.mjs'
import { serve } from '../shared/server.mjs'
import { instrument } from './probe.mjs'
import { transports, publish } from '../shared/gateway-feeds.mjs'
import { readFileSync, readdirSync } from 'node:fs'
import { setTimeout as delay } from 'node:timers/promises'
import assert from 'node:assert/strict'

const selected = process.argv.slice(2)
const name = process.env.XVP_BROWSER ?? 'chrome'
const engine = new Map([
  ['chrome', chromium],
  ['chromium', chromium],
  ['webkit', webkit],
  ['firefox', firefox],
]).get(name)
assert.ok(engine)
assert.ok(selected.every((kind) => transports.includes(kind)))
assert.ok(
  readFileSync('dist-web/assets/xvp_bg.wasm').equals(
    readFileSync('packages/xvp-web/generated/xvp_bg.wasm'),
  ),
  'SDK and generated WASM differ. Run npm run pack:web before measuring.',
)
const assets = ['index.js', ...readdirSync('dist-web/assets').map((s) => 'assets/' + s)]
const extraFiles = assets.map((s) => ['/bench/' + s, 'dist-web/' + s])
const installed = (_, res) =>
  res
    .writeHead(200, { 'Content-Type': 'text/html' })
    .end('<link rel="icon" href="data:,"><main style="width:480px;height:270px"></main>')
for (const kind of selected.length ? selected : transports) {
  let browser, transfer
  const stop = new AbortController()
  const route = (_, res) => {
    if (transfer) return res.writeHead(409).end()
    transfer = publish(kind, res, stop.signal).catch((e) => {
      console.error(e.message)
      process.exitCode = 1
    })
  }
  const { base, server } = await serve(0, {
    mediaOnly: true,
    extraFiles,
    installed,
    captionRoutes: new Map([['/contribution.ts', route]]),
  })
  try {
    browser = await engine.launch(name === 'chrome' ? { channel: 'chrome' } : {})
    const page = await browser.newPage()
    const errors = []
    page.on('pageerror', (e) => errors.push(e.message))
    await page.addInitScript(instrument)
    await page.goto(base + '/installed')
    const result = await page.evaluate(async (transport) => {
      const { createPlayer } = await import('/bench/index.js')
      const p = await createPlayer(document.querySelector('main'))
      // Compare the decoder timestamps with canvas submissions. Count
      // losses during initial priming separately from later presentation.
      const draws = []
      const draw = CanvasRenderingContext2D.prototype.drawImage
      CanvasRenderingContext2D.prototype.drawImage = function (source, ...args) {
        if (typeof VideoFrame !== 'undefined' && source instanceof VideoFrame)
          draws.push(source.timestamp)
        return draw.call(this, source, ...args)
      }
      let released = 0,
        timer
      try {
        await Promise.race([
          p.open({
            feed: { id: 'lab', transport },
            gateway: (feed, signal) => {
              if (feed.id !== 'lab' || feed.transport !== transport) throw Error('Feed mismatch')
              signal.addEventListener('abort', () => released++, { once: true })
              return { url: new URL('/contribution.ts', location.origin), protocol: 'ts' }
            },
          }),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(Error('Feed open timed out')), 15000)
          }),
        ])
        if (p.playback.state !== 'paused' || !p.playback.live)
          throw Error('Missing paused live state')
        const screen = document.querySelector('main canvas')
        const scratch = document
          .createElement('canvas')
          .getContext('2d', { willReadFrequently: true })
        const image = () => {
          scratch.drawImage(screen, 0, 0, 48, 27)
          return scratch.getImageData(0, 0, 48, 27).data
        }
        const first = image()
        const initial = { presented: p.playback.presented, dropped: p.playback.dropped }
        const begin = performance.now()
        let motion = 0,
          peak = 0
        p.play()
        while (p.playback.currentTime < 1.5 || motion < 500 || peak < 0.001) {
          if (performance.now() - begin > 6500 || p.playback.state === 'error')
            throw Error(
              'No sustained signal ' +
                JSON.stringify([p.playback.state, p.playback.currentTime, motion, peak]),
            )
          const meter = window.meter
          if (meter) {
            const samples = new Float32Array(meter.fftSize)
            meter.getFloatTimeDomainData(samples)
            peak = Math.max(peak, ...samples)
          }
          motion = Math.max(
            motion,
            image().reduce((s, v, i) => s + Math.abs(v - first[i]), 0),
          )
          await new Promise((resolve) => setTimeout(resolve, 50))
        }
        p.pause()
        const { decoder, presented, dropped, retries } = p.playback
        if (retries || presented < 2 || released) throw Error('Unexpected feed restart or release')
        const closed = await p.shutdown()
        if (released !== 1 || closed.forcedWorkers) throw Error('Incomplete gateway release')
        return {
          decoder,
          initial,
          presented,
          dropped,
          peak,
          motion,
          first: draws.slice(0, 3),
          gaps: draws.filter((time, index) => index && time - draws[index - 1] > 60000),
        }
      } finally {
        CanvasRenderingContext2D.prototype.drawImage = draw
        clearTimeout(timer)
        p.destroy()
      }
    }, kind)
    for (let i = 0; i < 40 && page.workers().length; i++) await delay(50)
    assert.equal(page.workers().length, 0)
    assert.deepEqual(errors, [])
    console.log(name, browser.version(), kind, 'pass', result)
  } catch (e) {
    console.error(name, kind, 'fail', e.message)
    process.exitCode = 1
  } finally {
    stop.abort()
    await browser?.close()
    await transfer
    server.closeAllConnections()
    server.close()
  }
}
