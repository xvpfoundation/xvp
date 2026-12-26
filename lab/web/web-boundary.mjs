// Plays a stream that changes its codec, next to plain Media Source Extensions, and one whose
// new codec the browser refuses. XVP_BROWSER names the browser, and --refusal leaves out the
// comparison.
import { boundaryMedia } from '../shared/boundary-media.mjs'
import { readdirSync } from 'node:fs'
import { chromium, firefox, webkit } from './browsers.mjs'
import { serve } from '../shared/server.mjs'

async function checkBoundary(page, codecs, plain) {
  const supported = await page.evaluate(
    (types) =>
      typeof window.SourceBuffer?.prototype.changeType === 'function' &&
      types.every((type) => MediaSource.isTypeSupported(type)),
    codecs,
  )
  if (!supported) throw Error('Unsupported codec or changeType')
  await page.evaluate(
    async ({ types, control }) => {
      const stage = document.querySelector('main')
      let video
      if (control) {
        video = document.createElement('video')
        video.muted = true
        stage.append(video)
        const source = new MediaSource()
        const once = (node, event) =>
          new Promise((resolve, reject) => {
            node.addEventListener(event, resolve, { once: true })
            node.addEventListener('error', () => reject(Error('Media error')), { once: true })
          })
        const opened = once(source, 'sourceopen')
        video.src = URL.createObjectURL(source)
        await opened
        URL.revokeObjectURL(video.src)
        const buffer = source.addSourceBuffer(types[0])
        const ready = once(video, 'canplay')
        for (const [index, type] of types.entries()) {
          if (index) {
            buffer.abort()
            buffer.changeType(type)
          }
          for (const extension of ['mp4', 'm4s']) {
            const data = await (await fetch('/boundary-' + index + '.' + extension)).arrayBuffer()
            buffer.timestampOffset = extension === 'mp4' ? 0 : index * 2
            const end = once(buffer, 'updateend')
            buffer.appendBuffer(data)
            await end
          }
        }
        source.endOfStream()
        await ready
        document.querySelector('#play').onclick = () => video.play()
      } else {
        const { createPlayer } = await import('/bench/index.js')
        const p = (window.player = await createPlayer(stage))
        p.volume = 0
        await p.open(new URL('/boundary.m3u8', location.href), { protocol: 'hls' })
        video = document.querySelector('video')
        document.querySelector('#play').onclick = () => p.play()
      }
      const ctx = new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
      const frames = (window.boundaries = [])
      window.waits = 0
      window.nextRefresh = []
      video.addEventListener('waiting', () => window.waits++)
      window.readPixel = () => {
        ctx.drawImage(video, 0, 0, 100, 50)
        const pixels = ctx.getImageData(0, 0, 100, 50).data
        const color = pixels.subarray(4 * 2550, 4 * 2550 + 3)
        let bits = 0
        for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
        return [color.indexOf(Math.max(...color)), bits / 4]
      }
      const seen = (_, meta) => {
        const [view, stamp] = window.readPixel()
        frames.push([meta.mediaTime, view, stamp])
        if (view !== Math.floor(meta.mediaTime / 2))
          requestAnimationFrame(() =>
            window.nextRefresh.push([meta.mediaTime, video.currentTime, ...window.readPixel()]),
          )
        if (frames.length < 200) video.requestVideoFrameCallback(seen)
      }
      video.requestVideoFrameCallback(seen)
    },
    { types: codecs, control: plain },
  )
  await page.click('#play')
  await page.waitForFunction(
    () =>
      ['error', 'ended'].includes(window.player?.playback.state) ||
      document.querySelector('video')?.currentTime > 5.6,
    null,
    { timeout: 10000 },
  )
  const result = await page.evaluate(() => {
    const p = window.player
    const video = document.querySelector('video')
    if (p) p.pause()
    else video.pause()
    const { state, currentTime, retries, dropped } = p?.playback ?? {
      state: 'paused',
      currentTime: video.currentTime,
      retries: 0,
      dropped: video.getVideoPlaybackQuality().droppedVideoFrames,
    }
    const frames = window.boundaries
    const intervals = [2, 4].map((t) => {
      const before = frames.filter(([at]) => at < t)
      const after = frames.filter(([at]) => at >= t)
      return [before.at(-1), after[0]]
    })
    const wrong = frames.filter(
      ([at, color, stamp]) => color !== Math.floor(at / 2) || Math.abs(stamp - at) > 0.26,
    )
    return {
      state,
      currentTime,
      retries,
      dropped,
      waits: window.waits,
      count: frames.length,
      intervals,
      wrong: wrong.slice(0, 4),
      followUp: window.nextRefresh.slice(0, 4),
    }
  })
  console.log(plain ? 'MSE' : 'XVP', JSON.stringify(result))
  if (!plain) {
    // A buffered seek across both codec changes must still present the
    // requested segment and media time without replacing the element.
    for (const time of [2.4, 0.4, 4.4]) {
      await page.evaluate((t) => window.player.seek(t), time)
      await page.waitForFunction(
        (t) => {
          const state = window.player.playback
          const [view, stamp] = window.readPixel()
          return (
            state.state === 'paused' &&
            Math.abs(state.currentTime - t) < 0.05 &&
            view === Math.floor(t / 2) &&
            Math.abs(stamp - t) < 0.26
          )
        },
        time,
        { timeout: 4000 },
      )
    }
    const clean = await page.evaluate(async () => {
      const p = window.player
      const ok = !p.playback.retries
      return !(await p.shutdown()).forcedWorkers && ok
    })
    if (!clean) throw Error('Reader did not retire')
  }
  if (
    result.state === 'error' ||
    result.currentTime < 5.6 ||
    result.count < 120 ||
    result.retries ||
    result.dropped ||
    result.waits ||
    result.wrong.length ||
    result.intervals.some(([last, first]) => !first || !last || first[0] - last[0] > 0.05)
  )
    throw Error('Discontinuous picture')
}
// A capability refusal after preroll is permanent. Do not retry it as a
// transient lost network reader or forget it during the next play request.
async function refuse(page, playing) {
  const gate = Promise.withResolvers()
  let reads = 0
  await page.route('**/boundary-1.mp4', async (route) => {
    reads++
    await gate.promise
    await route.continue()
  })
  try {
    await page.evaluate(async () => {
      const { createPlayer } = await import('/bench/index.js')
      const player = (window.player = await createPlayer(document.querySelector('main')))
      player.volume = 0
      const change = SourceBuffer.prototype.changeType
      window.refusals = 0
      SourceBuffer.prototype.changeType = function (type) {
        if (type.includes('vp09')) {
          window.refusals++
          throw new DOMException('Refused test codec', 'NotSupportedError')
        }
        change.call(this, type)
      }
      document.querySelector('#play').onclick = () => player.play()
      void player.open(new URL('/boundary.m3u8', location.href), { protocol: 'hls' })
    })
    await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
      timeout: 5000,
    })
    if (playing) {
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 0.3, null, {
        timeout: 3000,
      })
    }
    gate.resolve()
    await page.waitForFunction(
      () => window.player.playback.state === 'error' || window.player.playback.retries > 0,
      null,
      { timeout: 2500 },
    )

    const result = await page.evaluate(async () => {
      const p = window.player
      const { state, retries, message } = p.playback
      await p.open(new URL('/media/mp4-h264-aac.mp4', location.href), { protocol: 'file' })
      if (p.playback.state !== 'paused' || !p.playback.presented)
        throw Error('Failed to replace refused stream')
      const report = await p.shutdown()
      return { state, retries, message, refusals: window.refusals, forced: report.forcedWorkers }
    })
    console.log('Refused', playing ? 'playing' : 'paused', reads, JSON.stringify(result))
    if (
      result.state !== 'error' ||
      result.retries ||
      result.refusals !== 1 ||
      reads !== 1 ||
      result.forced ||
      result.message !== 'The browser cannot switch stream codecs.'
    )
      throw Error('Codec refusal recovery failed')
  } finally {
    gate.resolve()
  }
}

const name = process.env.XVP_BROWSER ?? 'chrome'
const engine = new Map([
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(name)
if (!engine) throw Error('Choose chrome, firefox or webkit')
const routes = new Map()
const codecs = boundaryMedia(routes)
const assets = ['index.js', ...readdirSync('dist-web/assets').map((s) => 'assets/' + s)]
const extraFiles = assets.map((s) => ['/bench/' + s, 'dist-web/' + s])
const installed = (_, res) =>
  res
    .writeHead(200, { 'Content-Type': 'text/html' })
    .end(
      '<!doctype html><link rel="icon" href="data:,"><main style="width:480px;height:270px"></main><button id="play">Play</button>',
    )
const { server, base } = await serve(0, {
  mediaOnly: true,
  extraFiles,
  installed,
  captionRoutes: routes,
})
let browser
try {
  browser = await engine.launch(name === 'chrome' ? { channel: 'chrome' } : {})
  console.log(name, browser.version(), codecs)
  const trials = process.argv.includes('--refusal') ? [] : [false, true, true, false]
  for (const plain of [...trials, 'paused', 'playing']) {
    const page = await browser.newPage()
    page.on('pageerror', (error) => {
      console.error(error.message)
      process.exitCode = 1
    })
    let timer
    try {
      await page.goto(base + '/installed')
      await Promise.race([
        typeof plain === 'boolean'
          ? checkBoundary(page, codecs, plain)
          : refuse(page, plain === 'playing'),
        new Promise((_, reject) => {
          timer = setTimeout(() => reject(Error('Boundary trial timed out')), 30000)
        }),
      ])
    } catch (error) {
      console.error(error.message)
      process.exitCode = 1
    } finally {
      clearTimeout(timer)
      await page.close()
    }
  }
} finally {
  await browser?.close()
  server.closeAllConnections()
  server.close()
}
