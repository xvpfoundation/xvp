import { after, test } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'vite'
import { presentationIssue, rampIssue } from './video-output-probe.js'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
const { inspectVideo, inspectAudio } = await server.ssrLoadModule(
  '/packages/xvp-web/src/output-query.ts',
)
const query = Object.freeze({
  codec: 'hvc1.2.4.L30.90',
  width: 3840,
  height: 2160,
  bitrate: 25000000,
  framerate: 60,
  colorGamut: 'rec2020',
  transferFunction: 'pq',
  hdrMetadataType: 'smpteSt2086',
})
const type = 'video/mp4; codecs="hvc1.2.4.L30.90"'
globalThis.document = {
  createElement: () => ({ canPlayType: (mime) => (mime === type ? 'maybe' : '') }),
}
globalThis.matchMedia = (feature) => ({
  matches: [
    '(dynamic-range: standard)',
    '(color-gamut: p3)',
    '(color-gamut: srgb)',
    '(video-dynamic-range: high)',
  ].includes(feature),
})
test('inspect graphics, video, container and prediction independently', async () => {
  const results = []
  globalThis.MediaSource = { isTypeSupported: () => false }
  const prediction = { supported: true, powerEfficient: false, smooth: true }
  Object.defineProperty(navigator, 'mediaCapabilities', {
    configurable: true,
    value: {
      decodingInfo: async (input) => {
        results.push(input)
        return prediction
      },
    },
  })
  const file = await inspectVideo(query)
  assert.deepEqual(file, {
    graphics: { highDynamicRange: false, p3: true, rec2020: false },
    video: { highDynamicRange: true, p3: undefined, rec2020: undefined },
    container: true,
    prediction,
  })
  const { codec: _codec, ...video } = query
  assert.deepEqual(results, [{ type: 'file', video: { ...video, contentType: type } }])
  assert.equal((await inspectVideo({ ...query, type: 'media-source' })).container, false)
  assert.equal(results[1].type, 'media-source')
  navigator.mediaCapabilities.decodingInfo = async () => {
    throw new TypeError()
  }
  assert.equal((await inspectVideo(query)).prediction, undefined)
  delete navigator.mediaCapabilities
  delete globalThis.MediaSource
  const unsupported = await inspectVideo({ ...query, type: 'media-source' })
  assert.equal(unsupported.container, undefined)
  assert.equal(unsupported.prediction, undefined)
})
test('reject invalid configurations and pre-cancelled work', async () => {
  for (const entry of [
    { codec: 'hvc1" ' },
    { codec: 'vp9, av1' },
    { codec: '' },
    { width: 0 },
    { height: 1.5 },
    { bitrate: 2 ** 32 },
    { framerate: NaN },
    { type: 'stream' },
    { colorGamut: 'hdr' },
    { transferFunction: 'hdr10' },
    { hdrMetadataType: 'dv' },
  ]) {
    await assert.rejects(inspectVideo({ ...query, ...entry }), /Expected|Invalid/)
  }
  await assert.rejects(inspectVideo(query, AbortSignal.abort()), { name: 'AbortError' })
})
const audio = {
  codec: 'mhm1.0x0D',
  channels: 6,
  bitrate: 384000,
  sampleRate: 48000,
  spatialRendering: true,
}

test('audio predictions use a separate MIME type, explicit units and spatial request', async () => {
  const calls = []
  const contentType = 'audio/mp4; codecs="mhm1.0x0D"'
  const prediction = { supported: true, powerEfficient: false, smooth: true }
  Object.defineProperty(navigator, 'mediaCapabilities', {
    configurable: true,
    value: {
      decodingInfo: async (config) => {
        calls.push(config)
        return prediction
      },
    },
  })
  globalThis.MediaSource = { isTypeSupported: (mime) => mime === contentType }
  assert.deepEqual(await inspectAudio({ ...audio, type: 'media-source' }), {
    container: true,
    prediction,
  })
  assert.deepEqual(calls, [
    {
      type: 'media-source',
      audio: {
        contentType,
        channels: '6',
        samplerate: 48000,
        bitrate: 384000,
        spatialRendering: true,
      },
    },
  ])
  for (const entry of [
    { codec: 'ac-4" ' },
    { channels: 0 },
    { channels: 256 },
    { channels: 1.5 },
    { bitrate: 0 },
    { sampleRate: Infinity },
    { spatialRendering: 1 },
  ]) {
    await assert.rejects(inspectAudio({ ...audio, ...entry }), /Expected|Invalid/)
  }
  await assert.rejects(inspectAudio(audio, AbortSignal.abort()), { name: 'AbortError' })
  assert.equal(calls.length, 1)
  delete globalThis.MediaSource
  delete navigator.mediaCapabilities
})
test('advisory deadline and cancellation keep outstanding predictions bounded', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const calls = []
  Object.defineProperty(navigator, 'mediaCapabilities', {
    configurable: true,
    value: { decodingInfo: () => new Promise((resolve) => calls.push(resolve)) },
  })
  const source = new AbortController()
  const abort = inspectVideo(query, source.signal)
  source.abort()
  await assert.rejects(abort, { name: 'AbortError' })
  const expired = Promise.all(Array.from({ length: 3 }, () => inspectVideo(query)))
  t.mock.timers.tick(3000)
  for (const report of await expired) assert.equal(report.prediction, undefined)
  await assert.rejects(inspectVideo(query), { name: 'QuotaExceededError' })
  await assert.rejects(inspectAudio(audio), { name: 'QuotaExceededError' })
  assert.equal(calls.length, 4)
  for (const done of calls) done({})
  await Promise.resolve()
  const next = inspectVideo(query)
  calls[4]({ supported: false, powerEfficient: false, smooth: false })
  assert.equal((await next).prediction.supported, false)
})

test('HDR observation needs ten distinct times even with an extra preview callback', () => {
  const times = Array.from({ length: 10 }, (_, i) => i / 12)
  assert.equal(presentationIssue(times), undefined)
  assert.equal(presentationIssue([0, ...times]), undefined)
  assert.equal(presentationIssue([0, ...times.slice(0, 9)]), 'sparse')
  assert.equal(presentationIssue([]), 'sparse')
  assert.equal(presentationIssue([0, 0, ...times]), 'repeat')
  assert.equal(presentationIssue([...times, 9 / 12]), 'repeat')
  assert.equal(presentationIssue([...times, 8 / 12]), 'reverse')
  for (const time of [-1, NaN, Infinity])
    assert.equal(presentationIssue([...times, time]), 'invalid')
})

test('HDR readback separates missing, stale and changed pictures', () => {
  const expected = [[12, 14, 16, 255]]
  const prior = [[34, 36, 38, 255]]
  assert.equal(rampIssue([[0, 0, 0, 0]], expected, prior), 'alpha')
  assert.equal(rampIssue([[0, 0, 0, 255]], expected, prior), 'black')
  assert.equal(rampIssue([[35, 38, 36, 255]], expected, prior), 'stale')
  assert.equal(rampIssue([[35, 39, 36, 255]], expected, prior), 'delta 25')
  assert.equal(rampIssue(prior), 'order')
})
