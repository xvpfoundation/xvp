import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { audit } from './ios-matrix.mjs'

const item = (id, expect, extra) => ({
  id,
  expect,
  video: 'h264',
  audio: 'aac',
  stamped: true,
  duration: 6,
  container: 'mp4',
  ...extra,
})
const cases = [
  item('movie', 'play'),
  item('audio', 'probe', { stamped: false, video: 'none' }),
  item('hls', 'play', { container: 'HLS' }),
  item('stall', 'recover', { stamped: false }),
  item('frozen-picture', 'freeze'),
  item('muted-track', 'mute'),
  ...['truncated', 'garbage', 'missing', 'oversize'].map((id) => item(id, 'reject')),
]
const catalogue = JSON.stringify({ key: '1234567890abcdef', cases, build: 'media' })
const picture = 'CPU video span 0.7083333333, stamps 0...2'
const audio = 'audio span 0.72, PCM 0.75s, peak 1500'
const av = picture + ', ' + audio
const movie = 'XVP SIGNAL movie ' + av + ', seek stamp 13'
const resumed = movie + ', resumed video 0.15 audio 0.1'
const audioSeek = 'XVP SIGNAL audio ' + audio + ', audio seek 0.1'
const native = (id) => 'XVP NATIVE ' + id + ' enabled tracks and clock'
const frozen = 'XVP CONTROL frozen-picture ' + av.replace('0...2', '0...0') + ', seek stamp 0'
const muted = 'XVP CONTROL muted-track ' + av.replace('1500', '0') + ', seek stamp 13'
const live = 'XVP SIGNAL stall ' + av + ', rejoined ' + av
const end = '✔ Test codecMatrix() passed after 14.234 seconds.'
const log = (rows) => [...rows, end].join('\r\n')
const run = (selection, rows, options) =>
  audit(catalogue, log(rows), { mode: 'forced', selection, ...options })
const header = (mode = 'forced', count = 1, bytes = catalogue) => {
  const hash = createHash('sha256').update(bytes).digest('hex')
  return `XVP MATRIX mode=${mode} cases=${count} key=1234567890abcdef sha256=${hash}`
}

test('strict mode binds the observed mode and selection to the exact response bytes', () => {
  const options = { mode: 'forced', selection: 'movie', strict: true }
  const line = header()
  const text = log(['2026-12-19 test: \x1b[32m' + line + '\x1b[0m', resumed])
  const report = audit(Buffer.from(catalogue), Buffer.from(text), options)
  assert.equal(report.ok, true)
  assert.equal(report.hasHeader, true)
  assert.equal(audit(catalogue + '\n', text, options).ok, false)
  assert.equal(audit(catalogue, text, { ...options, mode: 'automatic' }).ok, false)
  for (const rows of [
    [resumed],
    [line, line, resumed],
    [resumed, line],
    [resumed, end, line],
    [line.replace('cases=1', 'cases=2'), resumed],
    [line.replace('key=1', 'key=f'), resumed],
    [line.slice(0, -1), resumed],
  ]) {
    const invalid = run('movie', rows, options)
    assert.equal(invalid.complete, false)
    assert.ok(invalid.errors.length)
  }
  assert.equal(run('movie', [movie]).ok, true)
  assert.equal(run('movie', [header('automatic'), resumed]).ok, false)
})

test('strict mode rejects repeated Swift outcomes, restarts and issues in the matrix test', () => {
  const start = '◇ Test codecMatrix() started.'
  const issue = '✘ Test codecMatrix() recorded an issue at StreamingTests.swift:537:9'
  const check = (lines) => run('movie', lines, { strict: true })
  const rows = [start, header(), resumed]
  assert.equal(check([...rows, issue.replace('codecMatrix', 'otherTest')]).ok, true)
  for (const lines of [
    [...rows, end],
    [start, ...rows],
    [...rows, start],
    [...rows, end, start],
    [...rows, issue],
    [start, header(), issue, resumed],
  ]) {
    const report = check(lines)
    assert.equal(report.ok, false)
    assert.equal(report.complete, false)
    assert.ok(report.errors.length)
  }
})

test('a requested host must match the SDK header, including the simulator or device distinction', () => {
  for (const host of ['ios-simulator', 'ios-device', 'macos', 'tvos-simulator', 'tvos-device']) {
    const rows = [header() + ' host=' + host, resumed]
    const report = run('movie', rows, { strict: true, host })
    assert.equal(report.ok, true)
    assert.equal(report.host, host)
    assert.equal(run('movie', rows).host, host)
  }
  const options = { host: 'tvos-device', target: 'tvos-device' }
  assert.equal(run('movie', [header() + ' host=tvos-simulator', resumed], options).ok, false)
  for (const rows of [[resumed], [header(), resumed]]) {
    const legacy = run('movie', rows, { target: 'tvos-device' })
    assert.equal(legacy.ok, true)
    assert.equal(legacy.host, null)
    assert.equal(run('movie', rows, options).ok, false)
  }
  for (const tag of ['tvos', '', 'other', 'macos host=tvos-device']) {
    assert.equal(run('movie', [header() + ' host=' + tag, resumed]).ok, false)
  }
  assert.equal(run('movie', [header() + ' host=other', resumed], { host: 'other' }).ok, false)
})

test('strict seeks require fresh video and PCM, including audio-only fixtures', () => {
  const valid = run('movie,audio', [header('forced', 2), resumed, audioSeek], { strict: true })
  assert.equal(valid.ok, true)
  assert.equal(valid.seekChecks, 2)
  assert.deepEqual(valid.results[0].resumed, { video: 0.15, audio: 0.1 })
  assert.equal(valid.results[1].audioSeek, 0.1)
  for (const [id, row] of [
    ['movie', movie],
    ['movie', resumed.replace('video 0.15', 'video 0.149')],
    ['movie', resumed.replace('audio 0.1', 'audio 0')],
    ['movie', resumed.replace('video 0.15', 'video 1e999')],
    ['movie', resumed.replace('audio 0.1', 'audio 1e999')],
    ['audio', 'XVP SIGNAL audio ' + audio],
    ['audio', audioSeek.replace('seek 0.1', 'seek 0.099')],
    ['audio', audioSeek.replace('seek 0.1', 'seek 1e999')],
  ]) {
    assert.equal(run(id, [header(), row], { strict: true }).counts.invalid, 1, row)
  }
})

test('a sparse picture needs a full interval and absent audio must stay absent', () => {
  for (const id of ['one-fps', 'audio-ends-first', 'video-only']) {
    const videoOnly = id === 'video-only'
    const sample = item(id, 'probe', videoOnly ? { audio: 'none' } : {})
    const data = JSON.stringify({ key: '1234567890abcdef', cases: [sample] })
    const check = (v, a, stamp = 12) => {
      const row = `XVP SIGNAL ${id} ${videoOnly ? picture : av}, seek stamp ${stamp}, resumed video ${v} audio ${a}`
      return audit(data, log([header('forced', 1, data), row]), {
        mode: 'forced',
        selection: id,
        strict: true,
      }).ok
    }
    if (id === 'one-fps') {
      assert.equal(check(0.9, 0.1), true)
      assert.equal(check(0.89, 0.1), false)
      assert.equal(check(1, 0.1, 13), false)
    } else {
      assert.equal(check(0.2, 0), true)
      assert.equal(check(0.2, 0.1), false)
    }
  }
})

test('automatic reader rejections must match the cause in current runs', () => {
  const options = { mode: 'automatic', strict: true }
  for (const [id, code] of [
    ['truncated', -3],
    ['garbage', -4],
    ['oversize', -1],
    ['missing', -1100],
  ]) {
    const line = `XVP REJECT ${id} `
    assert.equal(run(id, [header('automatic'), line + code], options).ok, true)
    if (id !== 'missing')
      assert.equal(run(id, [header('automatic'), line + '-1001'], options).ok, false)
  }
  assert.equal(run('garbage', ['XVP REJECT garbage -11800'], { mode: 'automatic' }).ok, true)
})

test('one result per fixture, with separate replay, recovery and probe evidence', () => {
  const rows = [
    movie.replace('CPU', 'VideoToolbox'),
    'XVP SIGNAL audio ' + audio,
    native('hls'),
    live,
    native('frozen-picture'),
    frozen,
    muted,
    'XVP REJECT truncated -3',
    'XVP REJECT garbage -4',
    'XVP REJECT missing -1100',
    'XVP REJECT oversize -1',
  ]
  const report = run('all', rows, { mode: 'automatic' })
  assert.equal(report.ok, true)
  assert.equal(report.total, 10)
  assert.equal(report.counts.signal, 3)
  assert.equal(report.counts.control, 2)
  assert.equal(report.counts.native, 1)
  assert.equal(report.counts.reject, 4)
  assert.equal(report.probes.signal, 1)
  assert.equal(report.recovered, 1)
  assert.equal(report.seekChecks, 3)
  assert.equal(report.results[0].video.decoder, 'VideoToolbox')
  assert.equal(report.results[0].fixture.video, 'h264')
  assert.equal(report.results[2].video, undefined)
  assert.equal(report.results[2].audio, undefined)
  assert.equal(report.results[0].seekStamp, 13)
  assert.equal(report.results[1].audio.peak, 1500)
  assert.equal(report.results[3].rejoined.video.first, undefined)
  assert.equal(report.results[4].nativeCheck, true)
  assert.equal(report.build, undefined)
})

test('a short video-only probe does not invent an audio observation or a seek', () => {
  const clip = item('short', 'probe', { audio: 'none', duration: 1.1 })
  const input = JSON.stringify({ key: '1234567890abcdef', cases: [clip] })
  const report = audit(input, log(['XVP SIGNAL short ' + picture]), {
    mode: 'forced',
    selection: 'short',
  })
  assert.equal(report.ok, true)
  assert.equal(report.seekChecks, 0)
  assert.equal(report.results[0].audio, undefined)
  assert.equal(report.results[0].video.decoder, 'CPU')
})

test('only marked probes may skip and strict reports never accept skips', () => {
  const rows = ['XVP SKIP audio decoder unavailable']
  assert.equal(run('audio', rows).probes.skip, 1)
  const strict = run('audio', [header(), ...rows], { strict: true })
  assert.equal(strict.complete, true)
  assert.equal(strict.ok, false)
  assert.equal(run('movie', ['XVP SKIP movie unavailable']).ok, false)
  assert.equal(run('audio', ['XVP SKIP audio']).ok, false)
  const failure = run('audio', ['↳ XVP FAIL audio timedOut at 0.0, video 0 audio 0'])
  assert.equal(failure.ok, false)
  assert.equal(failure.probes.fail, 1)
})

test('reject mixed, duplicate, missing, stale and incomplete runs', () => {
  assert.equal(run('movie', [movie, movie]).counts.invalid, 1)
  assert.equal(run('movie', [movie, 'XVP SIGNAL who ' + av]).ok, false)
  assert.equal(run('movie', ['XVP PASS movie 12 10']).ok, false)
  assert.equal(run('movie,audio', [movie]).counts.missing, 1)
  assert.equal(run('movie', [movie, end, movie]).ok, false)
  assert.equal(run('movie', [native('movie')]).ok, false)
  assert.equal(run('movie', [movie.replace('CPU', 'VideoToolbox')]).ok, false)
  const options = { mode: 'forced', selection: 'movie' }
  assert.equal(audit(catalogue, movie, options).complete, false)
  assert.equal(audit(catalogue, log([movie]).replace('passed', 'failed'), options).ok, false)
  assert.throws(() => run('movie,typo', [movie]), /Unknown selection/)
  assert.throws(() => run('movie,movie', [movie]), /Duplicate selection/)
  assert.throws(
    () => audit(catalogue.replace('muted-track', 'other'), '', { mode: 'forced' }),
    /Missing control/,
  )
})

test('sample evidence must match the declared tracks and expectations', () => {
  for (const [id, line] of [
    ['movie', movie.replace('13', '0')],
    ['movie', movie.replace('1500', '32')],
    ['movie', movie.replace('0...2', '0...0')],
    ['movie', movie.replace('0.7083333333', '1e999')],
    ['movie', movie.replace(audio + ', ', '')],
    ['movie', movie.replace('0.75s', '0.01s')],
    ['muted-track', muted.replace('peak 0', 'peak 1500')],
    ['frozen-picture', frozen.replace('0...0', '0...1')],
    ['stall', live.split(', rejoined')[0]],
    ['stall', live.replace('rejoined ' + av, 'rejoined ' + audio)],
    ['missing', 'XVP REJECT missing -3'],
  ])
    assert.equal(run(id, [line]).counts.invalid, 1, line)
  const automatic = { mode: 'automatic' }
  assert.equal(run('muted-track', [native('muted-track')], automatic).counts.missing, 1)
  assert.equal(run('stall', [native('stall')], automatic).ok, false)
})

test('CLI retains the hashes of both original inputs and prints failed reports', (t) => {
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-ios-'))
  t.after(() => rmSync(cwd, { force: true, recursive: true }))
  const cli = fileURLToPath(new URL('ios-matrix.mjs', import.meta.url))
  const args = [
    cli,
    '--catalogue',
    'cases.json',
    '--mode',
    'forced',
    '--selection',
    'movie',
    'test.log',
  ]
  writeFileSync(join(cwd, 'cases.json'), catalogue)
  const invoke = (text, ...options) => {
    writeFileSync(join(cwd, 'test.log'), text)
    const { stdout, status } = spawnSync(process.execPath, [...args, ...options], {
      cwd,
      encoding: 'utf8',
    })
    return { status, report: JSON.parse(stdout) }
  }
  const pass = invoke('\x1b[32m' + movie + "\x1b[0m\nTest case 'CodecTests.codecMatrix()' passed")
  const fail = invoke(movie)
  assert.equal(pass.status, 0)
  assert.equal(fail.status, 1)
  assert.equal(fail.report.test, 'unfinished')
  assert.match(pass.report.catalogueSHA256, /^[a-f0-9]{64}$/)
  assert.notEqual(fail.report.logSHA256, pass.report.logSHA256)
  const tv = log([header() + ' host=tvos-simulator', resumed])
  assert.equal(invoke(tv, '--host', 'tvos-simulator', '--strict').status, 0)
  const mismatch = invoke(tv, '--host', 'tvos-device', '--strict')
  assert.equal(mismatch.status, 1)
  assert.equal(mismatch.report.host, 'tvos-simulator')
})
