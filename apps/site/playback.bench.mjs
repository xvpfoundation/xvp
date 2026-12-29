// Run from apps/site. See bench/README.md for the pinned SDKs and marked test file.
// node playback.bench.mjs <clip.mp4> [rounds] [file|hls|dash|motion]
import { chromium, webkit } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { readFileSync, readdirSync } from 'node:fs'
import { strict as assert } from 'node:assert'

const mode = process.argv[4] || 'file'
assert(['file', 'hls', 'dash', 'motion'].includes(mode))
const targets = [3375, 1375, 4625, 2125]
const files = new Map([
  ['/fixture.mp4', readFileSync(process.argv[2])],
  ['/video.js', readFileSync('.cache/bench/video.js')],
  ['/shaka.js', readFileSync('.cache/bench/shaka.js')],
  ['/', '<!doctype html><body style="margin:0">'],
])
// The stream is the same clip in 0.8 s CMAF fragments, one rendition. Its
// requests pass a fixed link: a delay per request and one shared bit rate.
const LINK_DELAY_MS = 40
const LINK_KBPS = 50000
if (mode !== 'file') {
  files.set('/hls.js', readFileSync('.cache/bench/hls/hls.js'))
  files.set('/dash.js', readFileSync('.cache/bench/dash/dash.js'))
  for (const name of readdirSync('.cache/bench/stream'))
    files.set('/stream/' + name, readFileSync('.cache/bench/stream/' + name))
}
let linkFree = 0
async function pace(bytes) {
  const now = performance.now()
  const at = Math.max(linkFree, now)
  linkFree = at + (bytes * 8) / LINK_KBPS
  if (at > now) await new Promise((resolve) => setTimeout(resolve, at - now))
}
const sdk = '../../dist-web'
files.set('/index.js', readFileSync(sdk + '/index.js'))
for (const name of readdirSync(sdk + '/assets')) {
  files.set('/assets/' + name, readFileSync(sdk + '/assets/' + name))
}
const requested = new Set()
const types = {
  wasm: 'application/wasm',
  js: 'text/javascript',
  mjs: 'text/javascript',
  mp4: 'video/mp4',
  m4s: 'video/iso.segment',
  m3u8: 'application/vnd.apple.mpegurl',
  mpd: 'application/dash+xml',
}
const server = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://localhost').pathname
  if (!files.has(path)) return res.writeHead(404).end()
  const type = types[path.split('.').pop()] ?? 'text/html'
  if (type.includes('javascript') || type.includes('wasm')) requested.add(path)
  const body = files.get(path)
  if (!path.startsWith('/stream/')) return res.writeHead(200, { 'Content-Type': type }).end(body)
  await new Promise((resolve) => setTimeout(resolve, LINK_DELAY_MS))
  res.writeHead(200, { 'Content-Type': type, 'Content-Length': body.length })
  for (let at = 0; at < body.length && !res.destroyed; at += 65536) {
    const part = body.subarray(at, at + 65536)
    await pace(part.length)
    res.write(part)
  }
  res.end()
})
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))

async function trial(name, source = mode, engine) {
  requested.clear()
  const browser =
    engine === 'WebKit' ? await webkit.launch() : await chromium.launch({ channel: 'chrome' })
  try {
    const page = await browser.newPage()
    page.on('pageerror', console.error)
    await page.goto('http://127.0.0.1:' + server.address().port)
    const script = {
      'Video.js': '/video.js',
      'Shaka Player': '/shaka.js',
      'hls.js': '/hls.js',
      'dash.js': '/dash.js',
    }[name]
    if (script) await page.addScriptTag({ url: script })
    const times = await page.evaluate(
      async ([which, kind, moving, jumps]) => {
        const stream = kind !== 'file'
        const file = stream
          ? undefined
          : new File([await (await fetch('/fixture.mp4')).blob()], 'fixture.mp4', {
              type: 'video/mp4',
            })
        const url = stream
          ? location.origin + (kind === 'hls' ? '/stream/master.m3u8' : '/stream/manifest.mpd')
          : URL.createObjectURL(file)
        const mime = {
          file: 'video/mp4',
          hls: 'application/x-mpegURL',
          dash: 'application/dash+xml',
        }
        const mount = document.createElement('div')
        mount.style.cssText = 'width:640px;height:360px'
        document.body.append(mount)
        let open, seek, picture
        if (which === 'XVP') {
          const { createPlayer } = await import('/index.js')
          const player = await createPlayer(mount)
          open = () => player.open(stream ? url : file, { protocol: stream ? kind : 'file' })
          seek = (t) => player.seek(t)
          // A stream plays in the SDK's own video element.
          picture = () => {
            if (!stream) return player.playback.presented && mount.querySelector('canvas')
            const video = mount.querySelector('video')
            return video && video.readyState >= 2 && !video.seeking && video
          }
          window.sessionPlayer = player
        } else {
          const video = document.createElement('video')
          video.muted = true
          video.width = 640
          video.height = 360
          video.preload = 'auto'
          mount.append(video)
          picture = () => video.readyState >= 2 && !video.seeking && video
          if (which === 'Video.js') {
            const player = window.videojs(video, { controls: false, preload: 'auto' })
            await new Promise((resolve) => player.ready(resolve))
            open = () => player.src({ src: url, type: mime[kind] })
            seek = (t) => player.currentTime(t)
            window.sessionPlayer = player
          } else {
            seek = (t) => {
              video.currentTime = t
            }
            if (which === 'Shaka Player') {
              const player = new window.shaka.Player()
              await player.attach(video)
              open = () => (stream ? player.load(url) : player.load(url, 0, 'video/mp4'))
              window.sessionPlayer = player
            } else if (which === 'hls.js') {
              const player = new window.Hls()
              player.attachMedia(video)
              open = () =>
                new Promise((_, reject) => {
                  player.on(window.Hls.Events.ERROR, (_event, data) => {
                    if (data.fatal) reject(Error('hls.js ' + data.details))
                  })
                  player.loadSource(url)
                })
              window.sessionPlayer = player
            } else if (which === 'dash.js') {
              const player = window.dashjs.MediaPlayer().create()
              player.initialize(video, null, false)
              open = () =>
                new Promise((_, reject) => {
                  player.on('error', (event) => reject(Error('dash.js ' + event.error?.message)))
                  player.attachSource(url)
                })
              window.sessionPlayer = player
            } else {
              // The browser's own player, with no library.
              open = () => {
                video.src = url
              }
              window.sessionPlayer = video
            }
          }
        }
        const canvas = document.createElement('canvas')
        canvas.width = 100
        canvas.height = 100
        const ctx = canvas.getContext('2d', { willReadFrequently: true })
        function stamp() {
          const source = picture()
          if (!source) return -1
          ctx.drawImage(source, 0, 0, 100, 100)
          const pixels = ctx.getImageData(0, 0, 100, 100).data
          if (!pixels.some((v, i) => i % 4 !== 3 && v > 64)) return -1
          let value = 0
          for (let bit = 0; bit < 5; bit++) {
            let total = 0
            for (let x = 1; x <= 4; x++)
              for (let y = 1; y <= 4; y++) {
                const i = 4 * (200 * y + 5 * bit + x)
                total += (77 * pixels[i] + 150 * pixels[i + 1] + 29 * pixels[i + 2]) >> 8
              }
            if (total > 96 * 16) value |= 1 << bit
          }
          return value
        }
        if (moving) {
          const player = window.sessionPlayer
          player.muted = true
          let failure
          const until = async (start, marker, playing) => {
            for (;;) {
              if (failure) throw failure
              if (performance.now() - start > 10000) throw Error('Missed marker ' + marker)
              if ((!playing || player.state === 'playing') && stamp() === marker)
                return +(performance.now() - start).toFixed(2)
              await new Promise((resolve) => setTimeout(resolve, 5))
            }
          }
          const begin = performance.now()
          Promise.all([open(), player.play()]).catch((err) => {
            failure = err
          })
          await until(begin, 1, true)
          const pictures = []
          const next = []
          const video = picture()
          for (const ms of jumps) {
            const marker = Math.floor(ms / 250)
            const start = performance.now()
            seek(ms / 1000)
            pictures.push(await until(start, marker, false))
            next.push(await until(start, marker + 1, true))
          }
          if (picture() !== video) throw Error('Frame counter changed during playback')
          const { droppedVideoFrames, totalVideoFrames } = video.getVideoPlaybackQuality()
          return [...pictures, ...next, droppedVideoFrames, totalVideoFrames]
        }
        const values = []
        for (const ms of [0, ...jumps]) {
          const start = performance.now()
          let failure
          Promise.resolve(ms ? seek(ms / 1000) : open()).catch((err) => {
            failure = err
          })
          while (stamp() !== Math.floor(ms / 250)) {
            if (failure) throw failure
            if (performance.now() - start > 10000)
              throw Error(which + ' timed out at ' + ms + ' stamp ' + stamp())
            await new Promise((resolve) => setTimeout(resolve, 1))
          }
          values.push(+(performance.now() - start).toFixed(2))
        }
        return values
      },
      [name, source, Boolean(engine), targets],
    )
    if (engine) {
      console.error(engine, browser.version(), source)
      return times
    }
    const cdp = await browser.newBrowserCDPSession()
    const { processInfo } = await cdp.send('SystemInfo.getProcessInfo')
    const ids = processInfo.filter((p) => p.type === 'renderer').map((p) => p.id)
    assert(ids.length)
    const rss = execFileSync('ps', ['-o', 'rss=', '-p', ids.join(',')], { encoding: 'utf8' })
      .trim()
      .split(/\s+/)
      .reduce((s, k) => s + Number(k) * 1024, 0)
    console.error(browser.version(), name, ids.length, [...requested])
    return [...times, rss, [...requested].reduce((s, path) => s + files.get(path).length, 0)]
  } finally {
    await browser.close()
  }
}
async function motion(rounds) {
  const columns = (name) => targets.map((at) => `${name}_${at}_ms`)
  console.log(
    ['browser', 'stream', 'round', ...columns('seek'), ...columns('next'), 'dropped', 'total'].join(
      ',',
    ),
  )
  const cases = [
    ['Chrome', 'hls'],
    ['WebKit', 'hls'],
    ['Chrome', 'dash'],
    ['WebKit', 'dash'],
  ]
  for (let n = 0; n < rounds; n++) {
    for (const [engine, source] of n % 2 ? cases.toReversed() : cases) {
      const values = await trial('XVP', source, engine)
      console.log([engine, source.toUpperCase(), n + 1, ...values].join(','))
    }
  }
}

async function compare(rounds) {
  const players = {
    file: ['XVP', 'Video.js', 'Shaka Player', 'Native video'],
    hls: ['XVP', 'hls.js', 'Shaka Player', 'Video.js'],
    dash: ['XVP', 'dash.js', 'Shaka Player', 'Video.js'],
  }[mode]
  const platform = mode === 'file' ? 'web' : 'web-' + mode
  for (let n = 0; n < rounds; n++) {
    const order = n % 2 ? [...players].reverse() : players
    for (let i = 0; i < players.length; i++) {
      const name = order[(i + Math.floor(n / 2)) % players.length]
      console.log([platform, name, n + 1, ...(await trial(name))].join(','))
    }
  }
}
try {
  const rounds = Number(process.argv[3] || 6)
  if (mode === 'motion') await motion(rounds)
  else await compare(rounds)
} finally {
  server.close()
}
