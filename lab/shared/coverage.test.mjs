import assert from 'node:assert/strict'
import { test } from 'node:test'
import { coverage } from './coverage.mjs'

const key = 'sample-catalogue'
const stream = (codec_type, codec_name) => ({ codec_type, codec_name })

function file(id, video, audio, extra = {}) {
  const streams = []
  if (video !== 'none') streams.push(stream('video', video))
  if (audio !== 'none') streams.push(stream('audio', audio))
  return {
    id,
    video,
    audio,
    streams,
    protocol: 'file',
    expect: 'play',
    stamped: video !== 'none',
    ...extra,
  }
}

function pass(id, extra = {}) {
  return {
    id,
    iteration: 1,
    expect: 'play',
    status: 'pass',
    decoder: 'FFmpeg · WASM',
    seekClockMs: 40,
    seekMs: 60,
    motion: true,
    frames: 18,
    pictureSeconds: 3.25,
    peak: 0.1,
    seekPeak: 0.2,
    ...extra,
  }
}

const report = (results, extra = {}) => ({
  key,
  build: 'sample-build',
  browser: 'chrome',
  mode: 'selection',
  total: results.length,
  finished: '2026-12-19T15:10:00.000Z',
  results,
  ...extra,
})

test('mixed playback credits only the software track and forced runs can overlap automatic evidence', () => {
  const cases = [file('one', 'av1', 'aac'), file('two', 'vp8', 'dts'), file('song', 'none', 'mp3')]
  const auto = report(
    [
      pass('one', { decoder: 'WASM video + WebCodecs' }),
      pass('two', { decoder: 'WebCodecs + WASM audio' }),
      pass('song', { decoder: 'WebCodecs' }),
    ],
    { mode: 'full' },
  )
  const forced = report([pass('one'), pass('song')], { browser: 'firefox', software: true })
  const again = report([pass('one')], { browser: 'webkit', software: true })
  const result = coverage({ key, cases }, [auto, forced, again])
  assert.equal(result.automatic, 2)
  assert.equal(result.forced, 3)
  assert.equal(result.observed, 4)
  assert.deepEqual(result.missing, ['vp8'])
  const { av1, aac, dts, mp3 } = result.evidence
  assert.equal(av1.automatic.kind, 'video')
  assert.equal(av1.automatic.browser, 'chrome')
  assert.equal(av1.forced.browser, 'firefox')
  assert.equal(dts.automatic.kind, 'audio')
  assert.equal(dts.automatic.id, 'two')
  assert.equal(aac.automatic, undefined)
  assert.equal(mp3.automatic, undefined)
  assert.equal(mp3.forced.id, 'song')
})

test('the selected audio track is Opus and cover art supplies no video evidence', () => {
  const switched = file('audio-tracks', 'h264', 'aac', { expect: 'probe', extraAudio: ['opus'] })
  switched.streams.push(stream('audio', 'opus'))
  const cover = file('audio-cover', 'none', 'mp3')
  cover.streams.push({ ...stream('video', 'mjpeg'), disposition: { attached_pic: 1 } })
  const cases = [switched, cover, file('primary', 'none', 'aac')]
  const result = coverage({ key, cases }, [
    report(
      [
        pass(switched.id, { expect: 'probe' }),
        pass(cover.id, { frames: 0, motion: undefined, pictureSeconds: undefined }),
      ],
      { software: false },
    ),
  ])
  assert.equal(result.automatic, 3)
  assert.equal(result.evidence.opus.automatic.id, switched.id)
  assert.equal(result.evidence.mp3.automatic.kind, 'audio')
  assert.deepEqual(result.missing, ['aac'])
})

test("XVP's own decoders are no evidence for those of FFmpeg", () => {
  const cases = [file('film', 'mpeg4', 'wavpack'), file('talk', 'mpeg4', 'ac3')]
  const run = report([
    pass('film', { decoder: 'XVP video + WASM audio' }),
    pass('talk', { decoder: 'XVP video + XVP audio' }),
  ])
  const result = coverage({ key, cases }, [run])
  assert.equal(result.automatic, 1)
  assert.equal(result.evidence.wavpack.automatic.kind, 'audio')
  assert.deepEqual(result.missing, ['ac3', 'mpeg4'])
})

test('a forced run requires the full software decoder label', () => {
  const cases = [file('mixed', 'av1', 'opus')]
  const run = report([pass('mixed', { decoder: 'WASM video + WebCodecs' })], { software: true })
  const result = coverage({ key, cases }, [run])
  assert.equal(result.forced, 0)
  assert.deepEqual(result.missing, ['av1', 'opus'])
})

test('failed or partial rows, controls and streams supply no file decoder evidence', () => {
  const cases = [
    file('picture', 'vp9', 'none'),
    file('sound', 'none', 'mp3'),
    file('good', 'none', 'flac'),
    file('freeze', 'h264', 'none', { expect: 'freeze' }),
    file('mute', 'none', 'aac', { expect: 'mute' }),
    file('live', 'hevc', 'ac3', { protocol: 'hls' }),
  ]
  const run = report(
    [
      pass('picture', { status: 'fail' }),
      pass('sound', { status: 'partial' }),
      pass('good'),
      pass('freeze', { expect: 'freeze', status: 'control' }),
      pass('mute', { expect: 'mute', status: 'control' }),
      pass('live', { decoder: 'Browser + WASM audio' }),
    ],
    { mode: 'full' },
  )
  const result = coverage({ key, cases }, [run])
  assert.equal(result.observed, 1)
  assert.deepEqual(result.missing, ['mp3', 'vp9'])
})

test('a passing label cannot replace a measured seek, moving picture or audible output', () => {
  for (const invalid of [
    { motion: false },
    { frames: 1 },
    { pictureSeconds: undefined },
    { pictureSeconds: 2.75 },
    { seekMs: undefined },
    { seekClockMs: undefined },
    { seekMs: 20, seekClockMs: 40 },
  ]) {
    const cases = [file('video', 'av1', 'none')]
    const result = coverage({ key, cases }, [report([pass('video', invalid)])])
    assert.deepEqual(result.missing, ['av1'])
  }
  for (const invalid of [
    { peak: 0 },
    { seekPeak: 0.001 },
    { seekPeak: undefined },
    { seekMs: undefined },
  ]) {
    const cases = [file('audio', 'none', 'mp3')]
    const result = coverage({ key, cases }, [report([pass('audio', invalid)])])
    assert.deepEqual(result.missing, ['mp3'])
  }
  const cases = [file('plain', 'vp9', 'none', { stamped: false })]
  const result = coverage({ key, cases }, [report([pass('plain', { pictureSeconds: undefined })])])
  assert.equal(result.observed, 1)
})

test('reports must belong to one catalogue and build and be complete', () => {
  const catalogue = { key, cases: [file('song', 'none', 'mp3')] }
  const rows = [pass('song')]
  for (const [change, reason] of [
    [{ key: 'other' }, /catalogue/],
    [{ build: 'other' }, /build/],
    [{ total: 2 }, /Incomplete/],
    [{ finished: undefined }, /Incomplete/],
  ])
    assert.throws(() => coverage(catalogue, [report(rows), report(rows, change)]), reason)
})
