// Alternate between two local, rolling channels on one player. A sample is
// the first callback with the correct channel color, never just a play event.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs'
import { loadavg, tmpdir } from 'node:os'
import { join } from 'node:path'
import { chromium, firefox, webkit } from './browsers.mjs'
import { corpus } from '../shared/generate.mjs'
import { serve } from '../shared/server.mjs'

const name = process.env.XVP_BROWSER ?? 'chrome'
const engine = new Map([
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(name)
if (!engine) throw Error('Choose chrome, firefox or webkit')
const rounds = Number(process.argv[2] ?? 25)
if (!Number.isInteger(rounds) || rounds < 1 || rounds > 100) throw Error('Use 1–100 rounds')
const digest = (data) => createHash('sha256').update(data).digest('hex')
const routes = new Map()
const hashes = {}
const dir = mkdtempSync(join(tmpdir(), 'xvp-channel-'))
try {
  for (const [id, color] of ['red', 'blue'].entries()) {
    const root = '/tune-' + id
    execFileSync('ffmpeg', [
      '-v',
      'error',
      '-i',
      join(corpus().dir, 'mp4-h264-aac.mp4'),
      '-t',
      '6',
      '-vf',
      'drawbox=x=120:y=70:w=240:h=130:c=' + color + ':t=fill',
      '-c:v',
      'libx264',
      '-preset',
      'veryfast',
      '-threads',
      '1',
      '-bf',
      '0',
      '-g',
      '48',
      '-sc_threshold',
      '0',
      '-c:a',
      'copy',
      '-hls_time',
      '2',
      '-hls_playlist_type',
      'vod',
      join(dir, color + '.m3u8'),
    ])
    for (let i = 0; i < 3; i++) {
      const data = readFileSync(join(dir, color + i + '.ts'))
      const path = root + '-' + i + '.ts'
      hashes[path] = digest(data)
      routes.set(path, (_, res) => res.writeHead(200, { 'Content-Type': 'video/mp2t' }).end(data))
    }
    routes.set(root + '.m3u8', (_, res) => {
      const first = Math.floor((performance.now() - epoch) / 2000)
      const list = [
        '#EXTM3U',
        '#EXT-X-VERSION:3',
        '#EXT-X-TARGETDURATION:2',
        '#EXT-X-MEDIA-SEQUENCE:' + first,
        '#EXT-X-DISCONTINUITY-SEQUENCE:' + Math.floor(first / 3),
      ]
      for (let i = first; i < first + 6; i++) {
        if (i !== first && !(i % 3)) list.push('#EXT-X-DISCONTINUITY')
        list.push('#EXTINF:2,', root + '-' + (i % 3) + '.ts')
      }
      res
        .writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' })
        .end(list.join('\n') + '\n')
    })
  }
} finally {
  rmSync(dir, { recursive: true })
}
const epoch = performance.now()
const files = ['index.js', ...readdirSync('dist-web/assets').map((file) => 'assets/' + file)]
const extraFiles = files.map((file) => ['/bench/' + file, 'dist-web/' + file])
for (const [url, path] of extraFiles) hashes[url] = digest(readFileSync(path))
const installed = (_, res) =>
  res
    .writeHead(200, { 'Content-Type': 'text/html' })
    .end(
      '<!doctype html><link rel="icon" href="data:,"><main style="width:480px;height:270px"></main><button>Play</button>',
    )
const { server, base } = await serve(0, {
  mediaOnly: true,
  captionRoutes: routes,
  extraFiles,
  installed,
})
async function setup() {
  const { createPlayer } = await import('/bench/index.js')
  const stage = document.querySelector('main')
  const player = await createPlayer(stage)
  player.volume = 0
  const items = [0, 1].map((id) => ({
    source: new URL('/tune-' + id + '.m3u8', location.href),
    protocol: 'hls',
  }))
  document.querySelector('button').onclick = () => player.play()
  const ctx = new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
  window.finish = () => player.shutdown()
  window.tune = async ({ id, load, first }) => {
    const old = stage.querySelector('video')
    const started = performance.now()
    const samples = []
    let blocks = 0
    let waits = 0
    function busy() {
      const until = performance.now() + 20
      while (performance.now() < until) {
        /* Controlled main-thread load. */
      }
      blocks++
    }
    let timer
    let interval
    let observer
    const deadline = new Promise((_, reject) => {
      timer = setTimeout(
        () =>
          reject(
            Error('No output ' + JSON.stringify({ id, state: player.playback.state, samples })),
          ),
        3000,
      )
    })
    const pictures = new Promise((resolve) => {
      observer = new MutationObserver(() => {
        const video = stage.querySelector('video')
        if (!video || video === old) return
        observer.disconnect()
        video.addEventListener('playing', () => video.addEventListener('waiting', () => waits++), {
          once: true,
        })
        video.requestVideoFrameCallback(function frame(_, meta) {
          const elapsed = performance.now() - started
          ctx.drawImage(video, 0, 0, 100, 50)
          const data = ctx.getImageData(0, 0, 100, 50).data
          const color = data.slice(2550 * 4, 2550 * 4 + 3)
          const match = color[id * 2] > 180 && color[2 - 2 * id] < 70
          let code = 0
          for (let bit = 0; bit < 5; bit++) if (data[4 * (202 + 5 * bit)] > 128) code |= 1 << bit
          samples.push([elapsed, meta.mediaTime, code / 4, match])
          if (samples.length === (first ? 1 : 9)) resolve()
          else video.requestVideoFrameCallback(frame)
        })
      })
      observer.observe(stage, { childList: true, subtree: true })
    })
    try {
      const changed = first ? player.queue.replace(items, id) : player.queue.goTo(id)
      if (load) {
        busy()
        interval = setInterval(busy, 50)
      }
      await Promise.race([Promise.all([pictures, changed]), deadline])
      const { state, dropped, retries, live } = player.playback
      const result = { id, first, load, blocks, waits, state, live, dropped, retries, samples }
      if (
        player.queue.index !== id ||
        !live ||
        dropped ||
        retries ||
        waits ||
        state !== (first ? 'paused' : 'playing') ||
        samples[0][0] > 1500 ||
        (!first && (samples[1][0] > 1750 || samples.at(-1)[2] <= samples[0][2])) ||
        samples.some(
          ([, pts, , ok], i) =>
            !ok || (i > 0 && (pts <= samples[i - 1][1] || pts - samples[i - 1][1] > 0.05)),
        )
      )
        result.error = 'Unclean change'
      return result
    } finally {
      observer.disconnect()
      clearTimeout(timer)
      clearInterval(interval)
    }
  }
}
let browser
try {
  browser = await engine.launch(name === 'chrome' ? { channel: 'chrome' } : {})
  console.log(JSON.stringify({ name, version: browser.version(), rounds, hashes }))
  const page = await browser.newPage()
  page.on('pageerror', (error) => {
    console.error(error.message)
    process.exitCode = 1
  })
  await page.goto(base + '/installed')
  await page.evaluate(setup)
  for (let i = 0; i <= rounds * 4; i++) {
    const result = await page.evaluate((args) => window.tune(args), {
      first: i === 0,
      id: i % 2,
      load: i % 4 === 2 || i % 4 === 3,
    })
    console.log(JSON.stringify({ ...result, host: loadavg() }))
    if (result.error) process.exitCode = 1
    if (i === 0) {
      await page.click('button')
      await page.waitForFunction(
        () =>
          !document.querySelector('video').paused &&
          document.querySelector('video').getVideoPlaybackQuality().totalVideoFrames > 6,
      )
    }
  }
  const done = await page.evaluate(() => window.finish())
  console.log(JSON.stringify(done))
  if (done.forcedWorkers) process.exitCode = 1
} finally {
  await browser?.close()
  server.closeAllConnections()
  server.close()
}
