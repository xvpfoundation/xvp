import { chromium } from 'playwright'
import { readFileSync as file, readdirSync, existsSync, writeFileSync, mkdirSync } from 'node:fs'
import { resolve as absolutePath } from 'node:path'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { performance } from 'node:perf_hooks'
import assert from 'node:assert/strict'
import { serve, sustainedFixture } from '../shared/server.mjs'
import { reportOutput } from './web-output-report.mjs'
import { watchLifetime } from './browser-lifetime.mjs'
import { delayLocalPackets } from './web-packets.mjs'
import { instrument } from './probe.mjs'

// Run a separate, instrumented stall control. Never mix those traces
// with steady playback. Use the same SDK and real bytes for every route.
const [label, resolution = '2160', mode = 'regular', ...extra] = process.argv.slice(2)
assert.ok(process.platform === 'darwin', 'Requires macOS process accounting')
assert.match(label ?? '', /^[a-z0-9-]{1,60}$/)
assert.deepEqual(extra, [])
assert.ok(['720', '1080', '2160'].includes(resolution))
assert.ok(['regular', 'stall', 'packets'].includes(mode))
const packets = mode === 'packets'
if (packets) assert.equal(resolution, '2160')
const viewport = { width: (Number(resolution) * 16) / 9, height: Number(resolution) }
// 720 tests compositor scaling from 4K. 1080 uses a separate native HD file.
const profile = resolution === '1080' ? '1080p60' : '4k60'
const duration = packets ? 14 : mode === 'regular' ? 130 : 9
const players = packets ? ['sdk', 'sdk'] : ['element', 'sdk', 'native', 'native', 'sdk', 'element']
const path = '.lab/output-' + label
assert.ok(!existsSync(path), 'Choose a fresh output label.')
const sampler = path + '/usage'
mkdirSync(path)
execFileSync('clang', [
  '-O2',
  '-Wall',
  '-Wextra',
  '-Werror',
  'lab/web/browser-usage.c',
  '-o',
  sampler,
])
const sdk = 'dist-web'
const files = [
  'index.js',
  ...readdirSync(sdk + '/assets')
    .filter((n) => /\.(?:m?js|wasm)$/.test(n))
    .map((n) => 'assets/' + n),
]
const extraFiles = files.map((n) => ['/bench/' + n, sdk + '/' + n])
const sha = (b) => createHash('sha256').update(b).digest('hex')
const assets = Object.fromEntries(files.map((n) => [n, sha(file(sdk + '/' + n))]))
const clip = await sustainedFixture(profile)
const revision = execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim()
const dirty = !!execFileSync('git', ['status', '--porcelain'], { encoding: 'utf8' }).trim()
const power = () => execFileSync('pmset', ['-g', 'batt'], { encoding: 'utf8' }).split('\n')[0]
const installed = (_, res) =>
  res
    .writeHead(200, { 'Content-Type': 'text/html' })
    .end(
      '<!doctype html><meta charset="utf-8"><style>body{margin:0}main,video{width:100vw;height:100vh;overflow:hidden;display:block}</style><main></main><input type=file hidden>',
    )
const engine = process.env.XVP_BROWSER ?? 'chromium'
assert.ok(['chrome', 'chromium'].includes(engine))
const flags = ['--enable-gpu', '--mute-audio']
const precise = (n) => Math.round(n * 1000) / 1000
const now = () => performance.now()
const delay = (ms) => new Promise((r) => setTimeout(r, ms))

async function prepare({ kind, width }) {
  const stage = document.querySelector('main')
  const input = document.querySelector('input').files[0]
  const start = performance.now()
  const record = (window.record = {
    frames: [],
    clock: [],
    events: [],
    wallMs: performance.timeOrigin,
    actions: [],
    states: [],
    nativeQuality: [],
    formats: [],
    audio: [],
    teardown: {},
  })
  const t = () => Math.round(performance.now() * 1000)
  const pause = HTMLMediaElement.prototype.pause
  HTMLMediaElement.prototype.pause = function () {
    record.actions.push([t(), 'pause-call', this.currentTime])
    return pause.call(this)
  }
  document.addEventListener('visibilitychange', () =>
    record.actions.push([t(), document.visibilityState]),
  )
  record.prepare = t()
  let video, player, object
  const frames = record.frames
  if (kind === 'sdk') {
    const { createPlayer } = await import('/bench/index.js')
    player = window.player = await createPlayer(stage)
    record.decode = []
    // Observe the JS boundary. Retaining frames to count lifetimes would
    // change the very resource pressure this test is trying to measure.
    const decoded = new WeakMap()
    const counts = (record.surfaces = {
      peak: 0,
      closed: 0,
      directlyDrawn: 0,
      repeated: 0,
      copied: 0,
      cloned: 0,
      doubleClose: 0,
      readback: 0,
    })
    const framesApi = VideoFrame.prototype
    const close = framesApi.close
    framesApi.close = function () {
      const row = decoded.get(this)
      if (row) {
        if (row.closed) counts.doubleClose++
        else counts.closed++
        row.closed = true
      }
      return close.call(this)
    }
    for (const [method, key] of [
      ['copyTo', 'copied'],
      ['clone', 'cloned'],
    ]) {
      const original = framesApi[method]
      framesApi[method] = function (...params) {
        if (decoded.has(this)) counts[key]++
        return original.apply(this, params)
      }
    }
    window.VideoDecoder = new Proxy(window.VideoDecoder, {
      construct(Target, args) {
        const o = args[0],
          deliver = o.output
        return new Target({
          ...o,
          output(frame) {
            record.decode.push([t(), frame.timestamp, frame.displayWidth, frame.displayHeight])
            decoded.set(frame, { closed: false, drawn: false })
            counts.peak = Math.max(counts.peak, record.decode.length - counts.closed)
            return deliver(frame)
          },
        })
      },
    })
    const proto = CanvasRenderingContext2D.prototype
    const read = proto.getImageData
    proto.getImageData = function (...params) {
      if (stage.contains(this.canvas)) counts.readback++
      return read.apply(this, params)
    }
    const draw = proto.drawImage
    proto.drawImage = function (source, ...args) {
      const value = draw.call(this, source, ...args)
      if (
        source instanceof VideoFrame &&
        stage.contains(this.canvas) &&
        source.displayWidth === width
      ) {
        const row = decoded.get(source)
        if (row && !row.closed) {
          if (row.drawn) counts.repeated++
          row.drawn = true
          counts.directlyDrawn++
        }
        frames.push([t(), source.timestamp])
        if (!record.formats.includes(source.format)) record.formats.push(source.format)
      }
      return value
    }
    record.open = t()
    await player.open(input)
    record.ready = t()
    record.before = player.playback
    record.size = [stage.querySelector('canvas').width, stage.querySelector('canvas').height]
  } else {
    const attach = (element) => {
      video = window.v = element
      for (const name of [
        'loadedmetadata',
        'loadeddata',
        'canplay',
        'play',
        'playing',
        'waiting',
        'error',
        'stalled',
        'ended',
        'pause',
      ]) {
        video.addEventListener(name, () => record.events.push([t(), name, video.currentTime]))
      }
      const callback = (_, m) => {
        frames.push([
          t(),
          Math.round(m.mediaTime * 1e6),
          m.presentedFrames,
          Math.round(m.expectedDisplayTime * 1e3),
          Math.round(m.presentationTime * 1e3),
          m.width,
          m.height,
        ])
        if (!video.ended) window.cb = video.requestVideoFrameCallback(callback)
      }
      window.cb = video.requestVideoFrameCallback(callback)
    }
    if (kind === 'element') {
      const { createPlayer } = await import('/bench/index.js')
      player = window.player = await createPlayer(stage)
      const observer = new MutationObserver(() => {
        const current = stage.querySelector('video')
        if (current && !video) attach(current)
      })
      observer.observe(stage, { childList: true, subtree: true })
      record.open = t()
      await player.open(input, { protocol: 'file', output: 'browser' })
      record.ready = t()
      observer.disconnect()
      record.before = player.playback
    } else {
      const created = document.createElement('video')
      attach(created)
      video.playsInline = true
      video.preload = 'auto'
      stage.append(video)
      record.open = t()
      const ready = new Promise((resolve, reject) => {
        video.addEventListener('loadeddata', resolve, { once: true })
        video.addEventListener('error', () => reject(Error('media error ' + video.error?.code)), {
          once: true,
        })
      })
      video.src = object = URL.createObjectURL(input)
      await ready
      record.ready = t()
      record.before = { duration: video.duration, paused: video.paused }
    }
    record.size = [video.videoWidth, video.videoHeight]
  }
  while (!frames.length) {
    if (performance.now() - start > 12000) throw Error('Missing paused preview')
    await new Promise(requestAnimationFrame)
  }
  const rectangle = (video ?? stage.querySelector('canvas')).getBoundingClientRect()
  record.viewport = [rectangle.width, rectangle.height]
  window.dispose = async () => {
    const teardown = record.teardown
    if (player) {
      video?.cancelVideoFrameCallback(window.cb)
      player.destroy()
      window.player = null
      window.v = null
    } else {
      video.cancelVideoFrameCallback(window.cb)
      video.pause()
      video.removeAttribute('src')
      video.load()
      video.remove()
      URL.revokeObjectURL(object)
      window.v = null
    }
    teardown.remaining = stage.children.length
    teardown.at = t()
  }
  return { first: frames[0], ready: record.ready, dimensions: record.size }
}

async function play({ seconds, mode: control }) {
  const r = window.record,
    p = window.player,
    v = window.v
  const t = () => Math.round(performance.now() * 1000)
  const quality = () => {
    const q = v.getVideoPlaybackQuality()
    return [
      t(),
      q.totalVideoFrames,
      q.droppedVideoFrames,
      q.corruptedVideoFrames,
      v.webkitDecodedFrameCount,
    ]
  }
  const meter = () => (v ? window.videoMeter?.(v) : window.meter)
  const qa = () => {
    const s = p?.playback
    if (s) return { position: s.currentTime, state: s.state, shown: s.presented, missed: s.dropped }
    return {
      position: v.currentTime,
      state: v.error
        ? 'error'
        : v.ended
          ? 'ended'
          : v.paused
            ? 'paused'
            : v.readyState < 3
              ? 'buffering'
              : 'playing',
    }
  }
  r.play = t()
  r.previewCount = r.frames.length
  if (v) r.nativeQuality.push(quality())
  const playing = p ? p.play() : v.play()
  await playing
  r.returned = t()
  const analyser = meter()
  const pcm = analyser ? new Float32Array(analyser.fftSize) : null
  let next = r.play + 1000000,
    peak = 0,
    previous,
    idx = 0

  for (;;) {
    const raf = await new Promise(requestAnimationFrame)
    const wall = t()
    const { position, state, shown, missed } = qa()
    if (previous !== state) {
      r.states.push([wall, state, position])
      previous = state
    }
    if (state === 'error') throw Error('playback error')
    const elapsed = (wall - r.play) / 1e6
    if (elapsed > seconds + 8) throw Error('playback timeout')
    r.clock.push([
      wall,
      Math.round(raf * 1000),
      Math.round(position * 1e6),
      shown ?? null,
      missed ?? null,
    ])
    if (analyser && idx++ % 3 === 0) {
      analyser.getFloatTimeDomainData(pcm)
      for (let i = 0; i < pcm.length; i += 8) peak = Math.max(peak, Math.abs(pcm[i]))
    }
    if (control === 'stall' && !r.stall && position > 3.1) {
      const begin = t()
      while (t() - begin < 450000) {}
      r.stall = [begin, t()]
    }
    const end = state === 'ended' || (seconds !== 130 && elapsed >= seconds)
    if (wall >= next || end) {
      if (analyser) r.audio.push([wall, Math.round(peak * 100000) / 100000, analyser.context.state])
      if (v) r.nativeQuality.push(quality())
      peak = 0
      next += 1e6
    }
    if (end) break
  }
  r.finished = t()
  r.atFinish = qa()
  if (seconds !== 130) {
    if (p) p.pause()
    else v.pause()
  }
  await new Promise(requestAnimationFrame)
  await new Promise(requestAnimationFrame)
  if (v) r.finalQuality = quality()
  r.settled = qa()
  return {
    elapsed: r.finished - r.play,
    frames: r.frames.length,
    state: r.atFinish,
    quality: r.finalQuality,
  }
}

const { base, key, server } = await serve(0, { mediaOnly: true, installed, extraFiles })
const manifest = {
  assets,
  revision,
  dirty,
  clip,
  profile,
  key,
  mode,
  engine,
  args: flags,
  seconds: duration,
  label,
  players,
  viewport,
  trackSurfaces: true,
  measured: mode === 'stall',
  power: power(),
}
writeFileSync(path + '/trials.json', JSON.stringify(manifest, null, 2))
async function boundedFailure(page) {
  let timer
  try {
    return await Promise.race([
      page.evaluate(() => {
        const video = window.v
        const playback = window.player?.playback
        return {
          trace: window.record,
          state: playback?.state,
          position: playback?.currentTime,
          element: video && {
            position: video.currentTime,
            duration: video.duration,
            paused: video.paused,
            seeking: video.seeking,
            ended: video.ended,
            ready: video.readyState,
            network: video.networkState,
            code: video.error?.code,
            ranges: Array.from({ length: video.buffered.length }, (_, i) => [
              video.buffered.start(i),
              video.buffered.end(i),
            ]),
          },
          devices: window.audioDevices?.map((device) => device.state),
        }
      }),
      new Promise((resolve) => {
        timer = setTimeout(() => resolve({ unavailable: true }), 3000)
      }),
    ])
  } finally {
    clearTimeout(timer)
  }
}

async function trial(name, index) {
  const r = {
    name,
    index,
    started: new Date().toISOString(),
    errors: [],
    decoders: [],
    samples: [],
  }
  let browser, page, pending, timeout, watch
  try {
    browser = await chromium.launch({
      channel: engine === 'chrome' ? 'chrome' : undefined,
      args: flags,
    })
    watch = watchLifetime(browser, r)
    r.version = browser.version()
    const session = await browser.newBrowserCDPSession()
    const { gpu } = await session.send('SystemInfo.getInfo')
    r.devices = {
      canvas: gpu.featureStatus['2d_canvas'],
      video: gpu.featureStatus.video_decode,
      compositing: gpu.featureStatus.gpu_compositing,
      model: gpu.devices.map((x) => x.deviceString),
    }
    page = await browser.newPage({ viewport, deviceScaleFactor: 1 })
    watch.page(page)
    page.setDefaultTimeout(16000)
    page.on('pageerror', (e) => r.errors.push(e.message))
    page.on('crash', () => r.errors.push('page crashed'))
    const media = await page.context().newCDPSession(page)
    media.on('Media.playerPropertiesChanged', ({ properties, playerId }) => {
      const props = properties.filter((x) =>
        [
          'kVideoDecoderName',
          'kIsPlatformVideoDecoder',
          'kVideoDecoderType',
          'kResolution',
          'kVideoTracks',
          'kVideoDecoderConfig',
          'kAudioDecoderName',
          'kAudioTracks',
        ].includes(x.name),
      )
      if (props.length && r.decoders.length < 80)
        r.decoders.push({ playerId, properties: props, wall: Date.now() })
    })
    await media.send('Media.enable')
    if (manifest.measured) await page.addInitScript(instrument)
    await page.addInitScript(() => {
      const devices = (window.audioDevices = [])
      window.AudioContext = new Proxy(window.AudioContext, {
        construct(Target, args) {
          const obj = new Target(...args)
          devices.push(obj)
          return obj
        },
      })
    })
    await page.goto(base + '/installed')
    if (packets) await page.evaluate(delayLocalPackets)
    await page.locator('input').setInputFiles(absolutePath(clip.file))
    const origin = now()
    const sample = async (phase) => {
      const at = precise(now() - origin)
      const { processInfo } = await session.send('SystemInfo.getProcessInfo')
      const processes = processInfo.filter((t) => t.id > 0)
      const usage = JSON.parse(
        execFileSync(
          sampler,
          processes.map((p) => String(p.id)),
          { encoding: 'utf8', timeout: 1500 },
        ),
      )
      r.samples.push({ phase, at, processes, usage, end: precise(now() - origin) })
    }
    await sample('empty')
    const bounded = async (promise, ms) => {
      try {
        return await Promise.race([
          promise,
          new Promise((_, reject) => {
            timeout = setTimeout(() => reject(Error('Trial timed out')), ms)
          }),
        ])
      } finally {
        clearTimeout(timeout)
      }
    }
    r.loaded = await bounded(
      page.evaluate(prepare, {
        kind: name,
        width: clip.streams.find((s) => s.codec_type === 'video').width,
      }),
      18000,
    )
    await delay(350)
    await sample('ready')
    r.playAt = precise(now() - origin)
    let active = true
    let next
    const stop = () => {
      active = false
      clearTimeout(next)
    }
    const sampleStep = async () => {
      if (!active) return
      try {
        await sample('running')
      } catch (e) {
        r.errors.push(String(e.message).slice(0, 200))
      }
      if (active)
        next = setTimeout(() => {
          pending = sampleStep()
        }, 2000)
    }
    next = setTimeout(() => {
      pending = sampleStep()
    }, 2000)
    try {
      r.result = await bounded(
        page.evaluate(play, { seconds: duration, mode }),
        (duration + 12) * 1000,
      )
    } finally {
      stop()
      await pending
    }
    r.endAt = precise(now() - origin)
    await sample('end')
    r.pixels = await page.evaluate(() => {
      const stage = document.querySelector('main')
      const src = stage.querySelector('video') ?? stage.querySelector('canvas')
      if (
        !src ||
        src.hidden ||
        !src.getBoundingClientRect().width ||
        !src.getBoundingClientRect().height ||
        getComputedStyle(src).visibility !== 'visible'
      )
        throw Error('Missing visible surface')
      const c = document.createElement('canvas')
      c.width = 32
      c.height = 18
      const x = c.getContext('2d', { willReadFrequently: true })
      x.drawImage(src, 0, 0, 32, 18)
      const array = x.getImageData(0, 0, 32, 18).data
      return Array.from(array.filter((_, i) => i % 4 === 0))
    })
    await page.evaluate(async () => {
      await window.dispose()
      if (window.videoMeter) {
        for (const context of window.audioDevices)
          if (context.state !== 'closed') await context.close()
      }
    })
    const teardownStart = now()
    for (;;) {
      const devices = await page.evaluate(() => window.audioDevices.map((a) => a.state))
      r.disposed = { devices, workers: page.workers().length, ms: precise(now() - teardownStart) }
      if ((!r.disposed.workers && devices.every((x) => x === 'closed')) || r.disposed.ms > 3000)
        break
      await delay(30)
    }
    await delay(1000)
    await sample('disposed')
    r.trace = await page.evaluate(() => window.record)
    if (packets) r.packets = await page.evaluate(() => window.packetDelay)
    r.power = power()
    r.finished = new Date().toISOString()
  } catch (e) {
    r.errors.push(String(e.message).split('Call log:')[0].slice(0, 350))
    // Preserve partial observations even if playback never ended. Keep
    // failures distinct from completed traces and retain the original error.
    if (page && !page.isClosed()) {
      try {
        r.failure = await boundedFailure(page)
      } catch {
        r.failure = { unavailable: true }
      }
    }
  } finally {
    watch?.close()
    await browser?.close().catch(() => {})
    writeFileSync(path + '/' + index + '-' + name + '.json', JSON.stringify(r) + '\n')
    console.log(index, name, r.result, r.disposed, r.errors)
  }
  if (r.errors.length) process.exitCode = 1
}
try {
  for (const [i, name] of players.entries()) {
    await trial(name, i + 1)
    assert.equal((await sustainedFixture(profile)).sha256, clip.sha256, 'Fixture changed')
    for (const asset of files)
      assert.equal(sha(file(sdk + '/' + asset)), assets[asset], 'SDK changed')
  }
  reportOutput(path)
} finally {
  server.closeAllConnections()
  server.close()
}
