// A headed local control. Move only our disposable, muted test window.
// Do not change the user's screen modes or request capture permission.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync, readdirSync } from 'node:fs'
import { chromium } from 'playwright'
import { corpus } from '../shared/generate.mjs'
import { serve } from '../shared/server.mjs'

assert.equal(process.platform, 'darwin')
const displays = JSON.parse(
  execFileSync(
    'swift',
    [
      '-e',
      `
import AppKit
let top = NSScreen.screens.first?.frame.maxY ?? 0
let displays = NSScreen.screens.map { s -> [String:Double] in
    let frame = s.visibleFrame
    return ["left":frame.minX,"top":top-frame.maxY,"width":frame.width,"height":frame.height,
            "hz":Double(s.maximumFramesPerSecond),
            "headroom":s.maximumExtendedDynamicRangeColorComponentValue,
            "potential":s.maximumPotentialExtendedDynamicRangeColorComponentValue]
}
print(String(decoding:try JSONSerialization.data(withJSONObject: displays),as:UTF8.self))
`,
    ],
    { encoding: 'utf8', timeout: 15000 },
  ),
)
const reverse = process.argv[2] === '--reverse'
assert.deepEqual(process.argv.slice(2), reverse ? ['--reverse'] : [])
const eligible = displays.filter((s) => s.width >= 600 && s.height >= 420 && s.hz > 0)
const primary = eligible[0]
const secondary = eligible.find((s) => s.hz !== primary.hz)
const [a, b] = reverse ? [secondary, primary] : [primary, secondary]
assert.ok(
  a && b && a.hz > 0 && b.hz > 0 && a.hz !== b.hz,
  'Requires two active displays with different refresh rates',
)
const bounds = (s) => ({
  left: Math.floor(s.left + s.width - 575),
  top: Math.floor(s.top + s.height - 405),
  width: 540,
  height: 360,
})
const sdk = 'dist-web'
const files = ['index.js', ...readdirSync(sdk + '/assets').map((n) => 'assets/' + n)]
const hash = (file) => createHash('sha256').update(readFileSync(file)).digest('hex')
const clip = corpus().dir + '/mp4-h264-aac.mp4'
const html = `<!doctype html><meta charset="utf-8"><title>XVP screen timing</title>
<style>body{background:#12171c;color:white;font:14px system-ui}main{width:320px;height:180px;margin:auto}canvas{width:100%;height:100%}</style>
<main></main><button>Play muted</button>
<script type="module">
import {createPlayer,queryVideoOutput} from '/bench/index.js'
window.hints=queryVideoOutput
const p=window.player=await createPlayer(document.querySelector('main'))
p.volume=0
await p.open('/media/mp4-h264-aac.mp4',{protocol:'file'})
document.querySelector('button').onclick=()=>p.play()
window.ready=true
</script>`
const { server, base } = await serve(0, {
  mediaOnly: true,
  extraFiles: files.map((name) => ['/bench/' + name, sdk + '/' + name]),
  installed(_, res) {
    res.writeHead(200, { 'Content-Type': 'text/html' }).end(html)
  },
})
const first = bounds(a)
let browser
try {
  browser = await chromium.launch({
    channel: 'chrome',
    headless: false,
    args: [
      '--mute-audio',
      '--window-position=' + first.left + ',' + first.top,
      '--window-size=540,360',
    ],
  })
  console.log(
    JSON.stringify({
      version: browser.version(),
      displays,
      media: hash(clip),
      sdk: hash(sdk + '/index.js'),
    }),
  )
  const page = await browser.newPage({ viewport: null })
  const session = await page.context().newCDPSession(page)
  const { windowId } = await session.send('Browser.getWindowForTarget')
  page.setDefaultTimeout(5000)
  await page.addInitScript(() => {
    const api = CanvasRenderingContext2D.prototype
    const draw = api.drawImage
    const frames = (window.presentations = [])
    api.drawImage = function (source, ...args) {
      const value = draw.call(this, source, ...args)
      if (source instanceof VideoFrame && this.canvas.closest('main') && frames.length < 256)
        frames.push([performance.now(), source.timestamp])
      return value
    }
  })
  await page.goto(base + '/installed')
  await page.waitForFunction(() => window.ready)
  // Inactive windows can suspend callbacks even during an evaluation.
  const deadline = setTimeout(() => void page.close().catch(() => {}), 20000)
  page.once('close', () => clearTimeout(deadline))
  const rows = []
  for (const display of [a, b, a]) {
    const target = bounds(display)
    await session.send('Browser.setWindowBounds', { windowId, bounds: target })
    await page.waitForFunction(
      (d) =>
        !document.hidden &&
        window.screenX >= d.left &&
        window.screenY >= d.top &&
        window.screenX + outerWidth <= d.left + d.width &&
        window.screenY + outerHeight <= d.top + d.height,
      display,
    )
    if (!rows.length) await page.click('button')
    const row = await page.evaluate(async (firstRun) => {
      const hints = await window.hints({
        codec: 'hvc1.2.4.L30.90',
        width: 256,
        height: 96,
        bitrate: 38000,
        framerate: 12,
        colorGamut: 'rec2020',
        transferFunction: 'pq',
      })
      const intervals = []
      const start = performance.now()
      let last
      do {
        const stamp = await new Promise(requestAnimationFrame)
        if (last !== undefined) intervals.push(stamp - last)
        last = stamp
      } while (performance.now() - start < (firstRun ? 2350 : 1100))
      const p = window.player.playback
      const canvas = document.querySelector('canvas')
      const ctx = new OffscreenCanvas(100, 50).getContext('2d')
      ctx.drawImage(canvas, 0, 0, 100, 50)
      const pixels = ctx.getImageData(0, 0, 100, 50).data
      let bits = 0
      for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
      const sorted = intervals.slice(-32).sort((x, y) => x - y)
      return {
        x: screenX,
        y: screenY,
        width: screen.width,
        height: screen.height,
        visible: !document.hidden,
        graphics: hints.graphics,
        video: hints.video,
        medianMs: sorted[16],
        maxMs: Math.max(...intervals),
        samples: intervals.length,
        observed: p.refreshHz,
        source: p.contentFps,
        stamp: bits / 4,
        time: p.currentTime,
        decoder: p.decoder,
        state: p.state,
        drops: p.dropped,
        shown: p.presented,
        retries: p.retries,
      }
    }, !rows.length)
    console.log(JSON.stringify(row))
    rows.push(row)
  }
  const frames = await page.evaluate(() => {
    const logged = window.presentations.slice()
    return window.player.shutdown().then(() => logged)
  })
  clearTimeout(deadline)
  console.log(JSON.stringify({ frames }))
  assert.ok(frames.length >= 100)
  assert.ok(
    frames.every(([, us], index) => Math.round((us * 24) / 1e6) === index),
    'Missing or repeated source picture',
  )
  for (const [i, row] of rows.entries()) {
    const display = [a, b, a][i]
    assert.ok(row.visible && row.samples >= 32 && row.state === 'playing')
    assert.equal(row.decoder, 'WebCodecs')
    assert.equal(row.source, 24)
    assert.ok(Math.abs(row.stamp - row.time) <= 0.35)
    assert.ok(
      Math.abs(row.medianMs - 1000 / display.hz) < 1.5,
      'Browser callbacks differ from screen rate',
    )
    assert.ok(
      Math.abs(1000 / row.observed - row.medianMs) < 1.5,
      'SDK rate differs from browser callbacks',
    )
    assert.equal(row.drops, 0)
    assert.equal(row.retries, 0)
    if (i) assert.ok(row.shown > rows[i - 1].shown)
  }
} finally {
  await browser?.close()
  server.closeAllConnections()
  server.close()
}
