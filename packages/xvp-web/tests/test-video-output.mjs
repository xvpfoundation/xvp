import { inspectFormats } from './format-probe.js'
import { hdrPair } from './hdr-plus.mjs'
import { hdrFixture } from './test-hdr.mjs'
import {
  inspectHdrRoute,
  dynamicDifference,
  presentationIssue,
  rampIssue,
} from './video-output-probe.js'

async function installRouteProbe(page) {
  await page.addScriptTag({
    content:
      'window.inspectHdrRoute=(()=>{' +
      presentationIssue.toString() +
      rampIssue.toString() +
      ';return ' +
      inspectHdrRoute.toString() +
      '})()',
  })
}

// Measure from open to an immediate pixel read. A test callback here
// would itself affect the preview timing that we are trying to observe.
export async function checkPreviewHdr(page) {
  const results = []
  for (const transfer of ['arib-std-b67', 'smpte2084']) {
    const samples = await page.evaluate(
      async (bytes) => {
        const file = new File([bytes], 'preview.mp4', { type: 'video/mp4' })
        const ctx = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
        const entries = []
        for (let i = 0; i < 10; i++) {
          const at = performance.now()
          await window.player.open(file, { protocol: 'file', output: 'browser' })
          const v = document.querySelector('video')
          ctx.clearRect(0, 0, 256, 96)
          ctx.drawImage(v, 0, 0)
          const dark = ctx.getImageData(16, 48, 1, 1).data
          const light = ctx.getImageData(176, 48, 1, 1).data
          entries.push({
            ms: Math.round(performance.now() - at),
            valid:
              v.paused &&
              v.videoWidth === 256 &&
              dark[3] === 255 &&
              light[3] === 255 &&
              dark[0] <= 20 &&
              light[0] >= 200,
          })
        }
        return entries
      },
      hdrFixture(transfer, true),
    )
    console.log('Preview', transfer, JSON.stringify(samples))
    results.push(...samples)
  }
  if (results.some((item) => !item.valid)) throw Error('Missing native preview')
}

export async function checkNativeHdr(page) {
  await installRouteProbe(page)
  await page.evaluate(() => (window.player.volume = 0))
  for (const transfer of ['smpte2084', 'arib-std-b67']) {
    const clip = hdrFixture(transfer, true)
    const result = await page.evaluate(
      async ({ bytes, pq }) =>
        window.inspectHdrRoute(window.player, window.queryVideoOutput, bytes, pq),
      { bytes: clip, pq: transfer === 'smpte2084' },
    )
    console.log(transfer, JSON.stringify(result))
  }
}

export async function checkOutputHints(page) {
  await page.evaluate(async () => {
    const p = window.player
    const before = p.playback.state
    const query = { codec: 'avc1.42E01E', width: 320, height: 180, bitrate: 250000, framerate: 24 }
    const mime = 'video/mp4; codecs="avc1.42E01E"'
    const file = await window.queryVideoOutput(query)
    const mse = await window.queryVideoOutput({ ...query, type: 'media-source' })
    if (
      file.container !== Boolean(document.createElement('video').canPlayType(mime)) ||
      mse.container !== window.MediaSource?.isTypeSupported(mime) ||
      before !== p.playback.state
    )
      throw Error('Incorrect container query')
    const cancelled = await window.queryVideoOutput(query, AbortSignal.abort()).then(
      () => false,
      (e) => e.name === 'AbortError',
    )
    if (!cancelled) throw Error('Ignored abort')
  })
  console.log('Passed MP4 and MSE predictions and cancellation before playback')
  // An older comparison archive may precede the audio query export.
  // test-package also imports the named export into the typed consumer.
  if (!(await page.evaluate(() => typeof window.queryAudioOutput === 'function'))) {
    console.log('Skipped format comparison for archive without queryAudioOutput')
    return
  }
  await page.addScriptTag({ content: 'window.inspectFormats=' + inspectFormats.toString() })
  const formats = await page.evaluate(() =>
    window.inspectFormats(window.queryAudioOutput, window.queryVideoOutput),
  )
  console.log('Codec hints', formats)
}

// A seeked event alone does not establish that a paused browser surface
// now contains the target picture. Do not install a test video-frame
// callback here, because that can mask the failure in WebKit.
export async function checkPausedHdr(page) {
  const failures = []
  for (const transfer of ['arib-std-b67', 'smpte2084']) {
    const report = await page.evaluate(
      async (bytes) => {
        const player = window.player
        player.volume = 0
        const file = new File([bytes], 'sample.mp4', { type: 'video/mp4' })
        await player.open(file, { protocol: 'file', output: 'browser' })
        const video = document.querySelector('video')
        const canvas = document.createElement('canvas')
        const context = canvas.getContext('2d', { willReadFrequently: true })
        const read = () => {
          context.clearRect(0, 0, 256, 96)
          context.drawImage(video, 0, 0)
          const { data } = context.getImageData(16, 48, 1, 1)
          return data[3] === 255 ? data[0] : -1
        }
        const seek = (target) =>
          new Promise((resolve, reject) => {
            const timeout = setTimeout(() => reject(Error('Missing seeked event')), 3000)
            video.addEventListener(
              'seeked',
              () => {
                clearTimeout(timeout)
                resolve(read())
              },
              { once: true },
            )
            player.seek(target)
          })
        const results = []
        for (let i = 0; i < 20; i++) {
          if (i) await seek(1.05)
          player.play()
          const start = performance.now()
          while (video.currentTime < 1.25) {
            if (performance.now() - start > 3000) throw Error('Missing motion')
            await new Promise((resolve) => setTimeout(resolve, 8))
          }
          player.pause()
          const before = read()
          const at = performance.now()
          const first = await seek(0.375)
          const ms = Math.round(performance.now() - at)
          for (let tick = 0; tick < 8; tick++)
            await new Promise((resolve) => requestAnimationFrame(resolve))
          const later = read()
          results.push({
            before,
            first,
            later,
            ms,
            state: player.playback.state,
            time: video.currentTime,
          })
        }
        return results
      },
      hdrFixture(transfer, true),
    )
    const misses = report.filter(
      ({ before, first, later, state, time }) =>
        before <= 20 ||
        first !== 0 ||
        later !== 0 ||
        state !== 'paused' ||
        Math.abs(time - 0.375) > 0.01,
    )
    console.log(
      transfer,
      'paused seeks',
      report.length,
      'misses',
      misses.length,
      'ms',
      report.map((r) => r.ms).join('/'),
    )
    if (misses.length) failures.push({ transfer, misses })
  }
  if (failures.length) throw Error('Stale paused video ' + JSON.stringify(failures))
}

export async function checkDynamicHdr(page) {
  const clips = hdrPair(hdrFixture('smpte2084', true))
  await installRouteProbe(page)
  const results = [],
    errors = []
  for (const [index, clip] of clips.entries()) {
    try {
      const result = await page.evaluate(
        async ({ bytes, dynamic }) => {
          const p = window.player
          p.volume = 0
          return window.inspectHdrRoute(p, window.queryVideoOutput, bytes, true, undefined, dynamic)
        },
        { bytes: clip, dynamic: index === 1 },
      )
      console.log(index ? 'ST 2094-40' : 'Static control', JSON.stringify(result))
      results.push(result)
    } catch (error) {
      errors.push(error)
    }
  }
  if (errors.length) throw new AggregateError(errors, 'HDR10+ comparison failed')
  for (const route of ['bare', 'xvp']) {
    const delta = dynamicDifference(results, route)
    console.log(route, 'maximum SDR difference with dynamic metadata', delta)
  }
}
