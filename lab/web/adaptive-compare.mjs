// Optional local comparison. All players get the same browser, viewport,
// uncached origin, media and passive video frame observer. No npm dependency
// on another player in XVP or in the regular lab.
import { createHash } from 'node:crypto'
import { readFileSync, readdirSync } from 'node:fs'
import { loadavg } from 'node:os'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { chromium } from 'playwright'
import { corpus } from '../shared/generate.mjs'
import { serve } from '../shared/server.mjs'

const {
  values: { sdk, peers, repeat, baseline, protocol: only, stamped, 'audio-control': audioControl },
} = parseArgs({
  options: {
    'audio-control': { type: 'boolean', default: false },
    stamped: { type: 'boolean', default: false },
    sdk: { type: 'string', default: 'dist-web' },
    peers: { type: 'string', default: '.lab/peers/node_modules' },
    baseline: { type: 'string' },
    protocol: { type: 'string' },
    repeat: { type: 'string', default: '6' },
  },
})
const rounds = Number(repeat)
if (!Number.isInteger(rounds) || rounds < 1 || rounds > 60) throw Error('Use 1–60 rounds')
if (only !== undefined && !['hls', 'dash'].includes(only)) throw Error('Use --protocol hls or dash')
if (baseline === '') throw Error('Provide the baseline SDK directory')
if (audioControl && (baseline || !stamped))
  throw Error('Use --audio-control with --stamped and no --baseline')
const files = []
function addSdk(prefix, dir) {
  files.push([prefix + 'index.js', join(dir, 'index.js')])
  for (const name of readdirSync(join(dir, 'assets'))) {
    if (/\.(?:m?js|wasm)$/.test(name))
      files.push([prefix + 'assets/' + name, join(dir, 'assets', name)])
  }
}
addSdk('/bench/', sdk)
if (baseline) {
  // Resolve workers and WASM relative to their own version of index.js.
  addSdk('/bench/baseline/', baseline)
} else if (!audioControl) {
  files.push(
    ['/bench/hls.js', join(peers, 'hls.js/dist/hls.min.js')],
    ['/bench/shaka.js', join(peers, 'shaka-player/dist/shaka-player.compiled.js')],
  )
}
const digest = (data) => createHash('sha256').update(data).digest('hex')
const assets = Object.fromEntries(files.map(([url, path]) => [url, digest(readFileSync(path))]))
// The fixed DASH corpus has one 24 Hz representation and stereo AAC.
// Reference exactly those init and media bytes from the two HLS playlists.
const routes = new Map()
const media = {}
if (stamped) {
  function playlist(path, body) {
    const data = ['#EXTM3U', '#EXT-X-VERSION:7', ...body, ''].join('\n')
    media[path] = digest(data)
    routes.set(path, (_, res) =>
      res.writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' }).end(data),
    )
  }
  playlist('/matched.m3u8', [
    '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",NAME="Stereo",DEFAULT=YES,AUTOSELECT=YES,URI="sound.m3u8"',
    '#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=480x270,CODECS="avc1.640015,mp4a.40.2",AUDIO="sound"',
    'picture.m3u8',
  ])
  // Read only the two known templates from the local lab generator.
  // Never reuse timings after a change in the encoder or fixture.
  const xml = readFileSync(join(corpus().dir, 'vod.mpd'), 'utf8')
  const tracks = [...xml.matchAll(/<Representation (.*?)>([\s\S]*?)<\/Representation>/g)].map(
    ([, description, template], id) => {
      const codec = ['avc1.640015', 'mp4a.40.2'][id]
      if (
        !codec ||
        !description.includes('codecs="' + codec + '"') ||
        !description.includes('id="' + id + '"')
      )
        throw Error('Unexpected comparison representation')
      const scale = Number(template.match(/timescale="(\d+)"/)?.[1])
      const durations = [
        ...template.matchAll(/<S (?:t="0" )?d="(\d+)"(?: r="(\d+)")?\s*\/>/g),
      ].flatMap(([, duration, repeats = '0']) => {
        if (+repeats > 8) throw Error('Unexpected segment count')
        return Array(1 + Number(repeats)).fill(Number(duration) / scale)
      })
      const length = durations.reduce((a, b) => a + b, 0)
      if (!durations.every((n) => n > 0 && n < 2.5) || !(length >= 6 && length < 6.1))
        throw Error('Unexpected comparison duration')
      return durations
    },
  )
  if (tracks.length !== 2) throw Error('Expected two comparison tracks')
  for (const [id, durations] of tracks.entries()) {
    const init = '/media/init-stream' + id + '.m4s'
    const names = durations.map(
      (_, i) => '/media/chunk-stream' + id + '-' + String(i + 1).padStart(5, '0') + '.m4s',
    )
    for (const name of [init, ...names]) media[name] = null
    playlist(id ? '/sound.m3u8' : '/picture.m3u8', [
      '#EXT-X-TARGETDURATION:2',
      '#EXT-X-PLAYLIST-TYPE:VOD',
      '#EXT-X-MAP:URI="' + init + '"',
      ...durations.flatMap((duration, i) => ['#EXTINF:' + duration.toFixed(9) + ',', names[i]]),
      '#EXT-X-ENDLIST',
    ])
  }
}
const streams = { hls: stamped ? '/matched.m3u8' : '/master.m3u8', dash: '/media/vod.mpd' }
const protocols = only ? [only] : Object.keys(streams)

async function measure({ name, url, targets, width, verify }) {
  const stage = document.querySelector('main')
  const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
  const now = () => performance.now()
  const pixels =
    verify && new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
  const started = now()
  // Charge the extra context to startup. The SDK and media remain identical.
  const context = name === 'audio-first' ? new AudioContext() : undefined
  const contextMs = context ? now() - started : undefined
  let player, video, open
  const isSdk = name === 'audio-first' || name === 'xvp' || name === 'baseline'
  if (isSdk) {
    const { createPlayer } = await import(
      name === 'baseline' ? '/bench/baseline/index.js' : '/bench/index.js'
    )
    player = await createPlayer(stage)
    player.volume = 0
    open = () => player.open(url)
  } else {
    video = document.createElement('video')
    video.muted = true
    stage.append(video)
    const script = document.createElement('script')
    script.src = '/bench/' + name + '.js'
    await new Promise((resolve, reject) => {
      script.onload = resolve
      script.onerror = () => reject(Error('Failed to load ' + name))
      document.head.append(script)
    })
    if (name === 'hls') {
      player = new window.Hls()
      player.attachMedia(video)
      open = () => player.loadSource(url)
    } else {
      window.shaka.polyfill.installAll()
      player = new window.shaka.Player()
      await player.attach(video)
      open = () => player.load(url)
    }
  }

  // Observe the actual media element as soon as XVP inserts it. Do not
  // substitute loadedmetadata, a seeked event or the library's ready state.
  function readStamp() {
    pixels.drawImage(video, 0, 0, 100, 50)
    const rgb = pixels.getImageData(0, 0, 100, 50).data
    // A black canvas also has five zero bits at the first picture.
    if (!rgb.subarray(4000).some((value, index) => index % 4 !== 3 && value > 100)) return -1
    let bits = 0
    for (let i = 0; i < 5; i++) if (rgb[4 * (202 + 5 * i)] > 128) bits |= 1 << i
    return bits / 4
  }
  function picture(seconds) {
    return new Promise((resolve) => {
      function watch() {
        video ??= stage.querySelector('video')
        if (!video) return false
        video.requestVideoFrameCallback(function frame(_, meta) {
          if (seconds !== undefined && Math.abs(meta.mediaTime - seconds) > 0.05)
            return video.requestVideoFrameCallback(frame)
          const time = now()
          resolve({
            time,
            pts: meta.mediaTime,
            width: meta.width,
            stamp: verify ? readStamp() : undefined,
          })
        })
        return true
      }
      if (!watch()) {
        const observer = new MutationObserver(() => {
          if (watch()) observer.disconnect()
        })
        observer.observe(stage, { childList: true, subtree: true })
      }
    })
  }
  try {
    const first = picture()
    const source = now()
    const [opening] = await Promise.all([first, open()])
    if (opening.width !== width || opening.pts < -0.05 || opening.pts > 0.25 || !video.paused)
      throw Error('Unexpected opening frame ' + JSON.stringify(opening))
    if (verify && opening.stamp !== 0)
      throw Error('Wrong opening time code ' + JSON.stringify(opening))
    await delay(500)
    const seeks = []
    for (const target of targets) {
      const buffered = video.buffered
      const ranges = Array.from({ length: buffered.length }, (_, i) => [
        buffered.start(i),
        buffered.end(i),
      ])
      const next = picture(target)
      const seek = now()
      if (isSdk) player.seek(target)
      else video.currentTime = target
      const landed = await next
      if (landed.width !== width || !video.paused || Math.abs(video.currentTime - target) > 0.05)
        throw Error('Unexpected paused seek ' + JSON.stringify(landed))
      if (verify && landed.stamp !== Math.floor(target * 4) / 4)
        throw Error('Wrong seek time code ' + JSON.stringify({ target, landed }))
      seeks.push({
        stamp: landed.stamp,
        ranges,
        target,
        buffered: ranges.some(([a, b]) => a <= target && target < b),
        seekMs: landed.time - seek,
        seekPTS: landed.pts,
      })
    }
    let motion
    if (verify) {
      const samples = []
      let waits = 0
      const start = now()
      video.addEventListener('playing', () => video.addEventListener('waiting', () => waits++), {
        once: true,
      })
      const playing = new Promise((resolve) => {
        video.requestVideoFrameCallback(function frame(_, meta) {
          samples.push([meta.mediaTime, readStamp()])
          if (meta.mediaTime >= 4.125) resolve()
          else video.requestVideoFrameCallback(frame)
        })
      })
      if (isSdk) player.play()
      else await video.play()
      await playing
      if (isSdk) player.pause()
      else video.pause()
      const wrong = samples.filter(([pts, stamp]) => Math.abs(pts - stamp) > 0.26)
      const gaps = samples.slice(1).map(([time], i) => time - samples[i][0])
      motion = {
        waits,
        elapsed: now() - start,
        count: samples.length,
        first: samples[0],
        last: samples.at(-1),
        dropped: video.getVideoPlaybackQuality().droppedVideoFrames,
        maxGap: Math.max(...gaps),
        minGap: Math.min(...gaps),
        wrong: wrong.slice(0, 4),
      }
    }
    return {
      motion,
      firstStamp: opening.stamp,
      contextMs,
      totalMs: opening.time - started,
      openMs: opening.time - source,
      firstPTS: opening.pts,
      seeks,
    }
  } finally {
    await player.destroy()
    await context?.close()
  }
}

async function trial(browser, base, protocol, name) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } })
  let timer
  try {
    await page.goto(base + '/installed')
    return await Promise.race([
      page.evaluate(measure, {
        name,
        url: base + streams[protocol],
        verify: stamped,
        targets: stamped ? [4.375, 1.375] : protocol === 'hls' ? [4.25, 50.25] : [4.25],
        width: !stamped && protocol === 'hls' ? 1920 : 480,
      }),
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error('No result in 15 s')), 15000)
      }),
    ])
  } finally {
    clearTimeout(timer)
    await page.close()
  }
}

const installed = (_, res) =>
  res
    .writeHead(200, { 'Content-Type': 'text/html' })
    .end(
      '<!doctype html><style>body{margin:0}main,video{width:1280px;height:720px}</style><main></main>',
    )
const { server, base, key } = await serve(0, {
  mediaOnly: true,
  installed,
  extraFiles: files,
  captionRoutes: stamped ? routes : undefined,
})
let browser
try {
  for (const name of Object.keys(media)) {
    if (media[name]) continue
    const response = await fetch(base + name)
    if (!response.ok) throw Error('Missing media ' + name)
    media[name] = digest(await response.bytes())
  }
  const manifests = {}
  for (const protocol of protocols) {
    const response = await fetch(base + streams[protocol])
    if (!response.ok) throw Error('No manifest ' + streams[protocol])
    manifests[protocol] = digest(await response.bytes())
  }
  const versions =
    baseline || audioControl
      ? {}
      : Object.fromEntries(
          ['hls.js', 'shaka-player'].map((pkg) => [
            pkg,
            JSON.parse(readFileSync(join(peers, pkg, 'package.json'), 'utf8')).version,
          ]),
        )
  let chrome
  for (let round = 0; round < rounds; round++) {
    for (const protocol of protocols) {
      const players = audioControl
        ? ['audio-first', 'xvp']
        : baseline
          ? ['baseline', 'xvp']
          : protocol === 'hls'
            ? ['xvp', 'hls', 'shaka']
            : ['xvp', 'shaka']
      for (let i = 0; i < players.length; i++) {
        const name = players[(i + round) % players.length]
        const id = { round: round + 1, protocol, name, load: loadavg() }
        // Never charge just the first player for a cold renderer. If a
        // browser exits it can invalidate only its own trial.
        browser = await chromium.launch({ channel: 'chrome' })
        if (!chrome) {
          chrome = browser.version()
          console.log(
            JSON.stringify({
              chrome,
              rounds,
              key,
              versions,
              assets,
              manifests,
              stamped,
              media,
              audioControl,
            }),
          )
        }
        if (browser.version() !== chrome) throw Error('Chrome version changed during comparison')
        try {
          const data = await trial(browser, base, protocol, name)
          if (stamped) {
            const m = data.motion
            if (
              m.waits ||
              m.dropped ||
              m.wrong.length ||
              m.count < 66 ||
              m.minGap < 0.035 ||
              m.first[0] < 1.375 ||
              m.maxGap > 0.05 ||
              m.first[0] > 1.425 ||
              m.elapsed > 3500
            ) {
              data.error = 'Motion check failed'
              process.exitCode = 1
            }
          }
          console.log(JSON.stringify({ ...id, ...data }))
        } catch (error) {
          console.log(JSON.stringify({ ...id, error: String(error.message) }))
          process.exitCode = 1
        } finally {
          await browser.close()
          browser = undefined
        }
      }
    }
  }
} finally {
  server.close()
  await browser?.close()
}
