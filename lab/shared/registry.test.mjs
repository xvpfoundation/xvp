import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { selectMatrix } from './codec-matrix.mjs'

const cli = fileURLToPath(new URL('registry.mjs', import.meta.url))
const digest = (value) => createHash('sha256').update(value).digest('hex')
const key = 'abcd1234abcd1234'
const build = digest('demo' + 'recipe').slice(0, 12)

function reference(file, codec, format, audioOnly) {
  const checks = [0, 5.5].map((target) =>
    audioOnly
      ? { target, time: target, score: 1, matchedTime: target, nodes: 5, peak: 0.1 }
      : { target, time: target, clock: target, latency: 0, draws: 2, error: 1 },
  )
  return {
    file,
    codec,
    expected: codec,
    format,
    audioOnly,
    checks,
    sha256: digest(file),
    duration: 10,
    fps: 24,
    change: 10,
    decoder: 'FFmpeg · WASM',
    openMs: 10,
    seekMs: 20,
    status: 'pass',
  }
}

function fixture(t) {
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-registry-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  const put = (path, data) =>
    writeFileSync(join(cwd, path), typeof data === 'string' ? data : JSON.stringify(data))
  for (const dir of ['demo/codecs', 'sdk/assets', '.lab/' + key])
    mkdirSync(join(cwd, dir), { recursive: true })
  put('demo/index.html', 'demo')
  put('demo/codecs/build.txt', 'recipe')
  put('sdk/index.js', 'entry')
  const sdk = { 'index.js': digest('entry') }
  const modules = ['ffmpeg', 'reader', 'extra', 'av2'].flatMap((name) => [
    name + '.mjs',
    name + '.wasm',
  ])
  for (const name of modules) {
    put('demo/codecs/' + name, name)
    put('sdk/assets/' + name, name)
    sdk['assets/' + name] = digest(name)
  }
  const enabled = [
    'LIBDAV1D_DECODER',
    'MP3FLOAT_DECODER',
    'MOV_DEMUXER',
    'MP3_DEMUXER',
    'MATROSKA_DEMUXER',
  ]
  const config =
    enabled.map((name) => '#define CONFIG_' + name + ' 1').join('\r\n') +
    '\r\n#define CONFIG_VP3_DECODER 0\r\n'
  put('config.h', config)
  const cases = ['mp4', 'mkv'].map((container) => ({
    id: container,
    container,
    expect: 'play',
    protocol: 'file',
    video: 'av1',
    audio: 'aac',
    streams: [
      { codec_name: 'av1', codec_type: 'video' },
      { codec_name: 'aac', codec_type: 'audio' },
    ],
  }))
  put('.lab/' + key + '/index.json', { key, cases })
  const lab = {
    key,
    build,
    total: 2,
    browser: 'chrome',
    finished: true,
    mode: 'selection',
    results: cases.map(({ id, expect }) => ({
      id,
      expect,
      status: 'pass',
      decoder: id === 'mp4' ? 'WASM video + WebCodecs' : 'WebCodecs',
      motion: true,
      frames: 3,
      peak: 0.5,
      seekPeak: 0.1,
      seekClockMs: 10,
      seekMs: 20,
    })),
  }
  const ref = {
    sdk,
    browser: 'safari',
    finished: true,
    planned: 2,
    passed: 2,
    failed: 0,
    results: [
      reference('audio.mp3', 'mp3', 'mp3', true),
      reference('video.mov', 'av1', 'mov,mp4,m4a,3gp,3g2,mj2', false),
    ],
  }
  function run(...options) {
    put('lab.json', lab)
    put('ref.json', ref)
    return spawnSync(
      process.execPath,
      [
        cli,
        '--demo',
        'demo',
        '--sdk',
        'sdk',
        '--config',
        'config.h',
        '--json',
        'ref.json',
        'lab.json',
        ...options,
      ],
      { cwd, encoding: 'utf8' },
    )
  }
  return { run, lab, ref, put, config }
}

test('the registry counts each FFmpeg implementation once and credits a native file only for reading', (t) => {
  const { run } = fixture(t)
  const { status, stdout, stderr } = run('--strict')
  assert.equal(status, 0, stderr)
  const { decoders, demuxers, failures } = JSON.parse(stdout)
  assert.deepEqual(Object.keys(decoders.evidence).sort(), ['libdav1d', 'mp3float'])
  assert.equal(decoders.evidence.libdav1d.id, 'mp4')
  assert.equal(decoders.evidence.mp3float.file, 'audio.mp3')
  assert.deepEqual(Object.keys(demuxers.evidence).sort(), ['matroska', 'mov', 'mp3'])
  assert.deepEqual(failures, [])
})

test('a browser-specific audit rejects pooled engines, versions and runners', (t) => {
  const { run, ref, lab } = fixture(t)
  const audit = () => run('--strict', '--browser', 'safari')
  assert.match(audit().stderr, /Missing browser version/)
  lab.version = '27.3'
  assert.match(audit().stderr, /Different browser/)
  lab.browser = 'safari'
  ref.version = '27.2'
  assert.match(audit().stderr, /Different browser version/)
  ref.version = '27.3'
  ref.installed = true
  assert.match(audit().stderr, /Different browser runner/)
  lab.installed = true
  const result = audit()
  assert.equal(result.status, 0, result.stderr)
  assert.deepEqual(JSON.parse(result.stdout).target, {
    browser: 'safari',
    version: '27.3',
    installed: true,
  })
})

test('the codec matrix runs a fixed software selection without changing ordinary runs', () => {
  const normal = { case: ['audio-mp3'] }
  selectMatrix(normal)
  assert.deepEqual(normal, { case: ['audio-mp3'] })
  const options = { 'codec-matrix': true }
  selectMatrix(options)
  assert.equal(options.software, true)
  assert.equal(options.case.length, 54)
  assert.equal(new Set(options.case).size, options.case.length)
  for (const option of ['case', 'full', 'cadence', 'soak'])
    assert.throws(() => selectMatrix({ 'codec-matrix': true, [option]: true }), /separately/)
})

test('incomplete measurements and failed samples give no credit and fail strict coverage', (t) => {
  const { run, lab, ref } = fixture(t)
  delete lab.results[1].seekClockMs
  ref.results[0] = { file: 'audio.mp3', status: 'fail', reason: 'No sound' }
  ref.passed = ref.failed = 1
  const { status, stdout, stderr } = run()
  assert.equal(status, 0, stderr)
  const { decoders, demuxers, failures } = JSON.parse(stdout)
  assert.deepEqual(decoders.missing, ['mp3float'])
  assert.deepEqual(demuxers.missing, ['matroska', 'mp3'])
  assert.equal(failures[0].reason, 'No sound')
  assert.equal(run('--strict').status, 1)
})

test('changing any build, catalogue or SDK identity rejects the reports', (t) => {
  const { run, lab, ref, put } = fixture(t)
  lab.build = 'older'
  assert.match(run().stderr, /Different demo build/)
  lab.build = build
  ref.sdk['index.js'] = digest('other')
  assert.match(run().stderr, /Different reference SDK/)
  ref.sdk['index.js'] = digest('entry')
  put('.lab/' + key + '/index.json', { key: 'other', cases: [] })
  assert.match(run().stderr, /Different catalogue/)
  put('demo/codecs/ffmpeg.wasm', 'different')
  assert.match(run().stderr, /Different demo and SDK/)
})

test('a pass label alone never bypasses reference measurements or identity checks', (t) => {
  const { run, ref } = fixture(t)
  const [audio, video] = ref.results
  for (const [object, field, value] of [
    [ref, 'finished', false],
    [audio, 'decoder', 'WebCodecs'],
    [audio, 'expected', 'aac'],
    [audio.checks[1], 'score', 0.8],
    [audio.checks[0], 'peak', 0],
    [audio.checks[1], 'target', 0],
    [video, 'change', 0],
    [video.checks[1], 'clock', 7],
    [video.checks[0], 'error', null],
  ]) {
    const original = object[field]
    object[field] = value
    assert.notEqual(run().status, 0, field)
    object[field] = original
  }
})

test('multiple possible implementations for a codec cannot identify a decoder', (t) => {
  const { run, put, config } = fixture(t)
  put('config.h', config + '#define CONFIG_AV1_DECODER 1\n')
  assert.match(run().stderr, /ambiguous DECODER av1/)
})

test('bitmap decoder credit needs three observed palettes, clears and playback', (t) => {
  const { run, ref, put, config } = fixture(t)
  const enabled = ['H264', 'PGSSUB', 'DVDSUB', 'DVBSUB']
  put('config.h', config + enabled.map((c) => '#define CONFIG_' + c + '_DECODER 1\n').join(''))
  const row = reference('bitmap-subtitles.mkv', 'h264', 'matroska,webm', false)
  ref.results.push(row)
  ref.planned++
  ref.passed++
  assert.equal(run('--strict').status, 1)
  const valid = ['hdmv_pgs_subtitle', 'dvd_subtitle', 'dvb_subtitle'].map((codec) => ({
    codec,
    time: 1.45,
    width: 120,
    height: 32,
    samples: [255, 255, 255, 255, 0, 0, 0, 0, 255, 0, 0, 255],
    clearedAt: 2.23,
    cleared: true,
  }))
  row.subtitles = valid
  const ok = run('--strict')
  assert.equal(ok.status, 0, ok.stderr)
  assert.equal(JSON.parse(ok.stdout).decoders.observed, 6)
  for (const entry of [
    { cleared: false },
    { clearedAt: 1.9 },
    { time: 2.5 },
    { codec: 'dvb_subtitle' },
    { samples: Array(12).fill(255) },
  ]) {
    row.subtitles = [{ ...valid[0], ...entry }, ...valid.slice(1)]
    assert.notEqual(run('--strict').status, 0)
  }
  row.subtitles = valid
  row.change = 0
  assert.notEqual(run('--strict').status, 0)
})
