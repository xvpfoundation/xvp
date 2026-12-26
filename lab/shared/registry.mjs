// Audit a single set of codec assets from original lab and SDK reference reports.
// The supplied generated header defines the registry for the selected build.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { verifyBitmapEvidence } from '../web/bitmap-evidence.mjs'
import { coverage } from './coverage.mjs'

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    config: { type: 'string' },
    browser: { type: 'string' },
    demo: { type: 'string', default: 'dist' },
    sdk: { type: 'string', default: 'dist-web' },
    json: { type: 'boolean' },
    strict: { type: 'boolean' },
  },
})
assert.ok(values.config, 'Supply --config path/to/config_components.h')
const config = readFileSync(values.config, 'utf8')
function hash(...paths) {
  const digest = createHash('sha256')
  for (const path of paths) digest.update(readFileSync(path))
  return digest.digest('hex')
}
const { demo } = values
const build = hash(join(demo, 'index.html'), join(demo, 'codecs/build.txt')).slice(0, 12)
const assets = readdirSync(join(values.sdk, 'assets')).map((name) => 'assets/' + name)
const sdk = Object.fromEntries(
  ['index.js', ...assets].map((name) => [name, hash(join(values.sdk, name))]),
)
const modules = ['ffmpeg', 'reader', 'extra', 'av2'].flatMap((name) => [
  name + '.wasm',
  name + '.mjs',
])
for (const file of modules) {
  const digest = hash(join(demo, 'codecs', file))
  assert.equal(digest, sdk['assets/' + file], 'Different demo and SDK ' + file)
}

function registry(kind, aliases) {
  const enabled = new Set()
  for (const [, name, group] of config.matchAll(/^#define CONFIG_(\w+)_(DECODER|DEMUXER) 1\r?$/gm))
    if (kind === group) enabled.add(name.toLowerCase())
  assert.ok(enabled.size, 'No enabled ' + kind + ' entries')
  const evidence = new Map()
  return {
    add(name, witness) {
      // Only resolve aliases to a unique implementation in this build.
      const options = [name, aliases[name]].filter((id) => enabled.has(id))
      assert.equal(options.length, 1, 'Unknown or ambiguous ' + kind + ' ' + name)
      const [id] = options
      if (!evidence.has(id)) evidence.set(id, witness)
    },
    summary() {
      const missing = [...enabled].filter((name) => !evidence.has(name)).sort()
      return {
        enabled: enabled.size,
        observed: evidence.size,
        missing,
        evidence: Object.fromEntries(evidence),
      }
    },
  }
}
const decoder = registry('DECODER', {
  hdmv_pgs_subtitle: 'pgssub',
  dvd_subtitle: 'dvdsub',
  dvb_subtitle: 'dvbsub',
  av1: 'libdav1d',
  dts: 'dca',
  flv1: 'flv',
  mp1: 'mp1float',
  mp2: 'mp2float',
  mp3: 'mp3float',
  amr_nb: 'amrnb',
  amr_wb: 'amrwb',
})
const demuxer = registry('DEMUXER', {
  mp4: 'mov',
  m4a: 'mov',
  '3gp': 'mov',
  webm: 'matroska',
  mkv: 'matroska',
  wmv: 'asf',
  mpg: 'mpegps',
  vob: 'mpegps',
  mpeg: 'mpegps',
  ts: 'mpegts',
  opus: 'ogg',
  y4m: 'yuv4mpegpipe',
  vc1test: 'vc1t',
})

const read = (file) => JSON.parse(readFileSync(file, 'utf8'))
const reports = positionals.map(read)
const runs = reports.filter((run) => !run.sdk)
let target
if (values.browser != null) {
  assert.ok(values.browser && runs.length, 'Supply a browser name and lab report')
  const { version, installed } = runs[0]
  assert.ok(
    typeof version === 'string' && version && version !== 'unknown',
    'Missing browser version',
  )
  target = { browser: values.browser, version, installed: Boolean(installed) }
  for (const report of reports) {
    assert.equal(report.browser, target.browser, 'Different browser')
    assert.equal(report.version, target.version, 'Different browser version')
    assert.equal(Boolean(report.installed), target.installed, 'Different browser runner')
  }
}
const key = runs[0]?.key
assert.match(key ?? '', /^[a-f0-9]{16}$/, 'Supply at least one original lab report')
assert.equal(runs[0].build, build, 'Different demo build')
const catalogue = read(join('.lab', key, 'index.json'))
const { evidence } = coverage(catalogue, runs)
for (const [name, { automatic, forced }] of Object.entries(evidence)) {
  const witness = automatic ?? forced
  if (witness) decoder.add(name, witness)
}

// Both WebCodecs and software file playback use the FFmpeg reader. A file
// demonstrates its container only, never a raw reader for one of its tracks.
const failures = []
const files = new Map(
  catalogue.cases
    .filter((c) => c.protocol === 'file' && ['play', 'probe'].includes(c.expect))
    .map((c) => [c.id, c]),
)
const finite = Number.isFinite
for (const { browser, results, software } of runs) {
  for (const row of results) {
    const file = files.get(row.id)
    if (!file || file.expect !== row.expect) continue
    if (row.status !== 'pass') {
      failures.push({ browser, id: row.id, reason: row.reason })
      continue
    }
    if (software && row.decoder !== 'FFmpeg · WASM') continue
    const { seekClockMs, seekMs, motion, frames, peak, seekPeak } = row
    if (!finite(seekClockMs) || !finite(seekMs) || seekClockMs < 0 || seekMs < seekClockMs) continue
    const picture =
      file.video !== 'none' &&
      motion === true &&
      Number.isInteger(frames) &&
      frames >= 2 &&
      (!file.stamped || (finite(row.pictureSeconds) && Math.abs(row.pictureSeconds - 3.25) <= 0.25))
    const sound = file.audio !== 'none' && [peak, seekPeak].every((n) => finite(n) && n > 0.001)
    if (picture || sound) demuxer.add(file.container, { browser, id: row.id })
  }
}

function verify(row) {
  const { file, codec, duration, fps, audioOnly, checks, change } = row
  assert.match(row.sha256, /^[a-f0-9]{64}$/)
  assert.equal(row.decoder, 'FFmpeg · WASM', file)
  assert.equal(codec, row.expected, file)
  assert.equal(typeof audioOnly, 'boolean', file)
  assert.ok(
    [duration, fps, row.seekMs, row.openMs].every((n) => finite(n) && n >= 0),
    file,
  )
  assert.ok(duration > 0 && duration <= 120, file)
  assert.equal(checks.length, 2, file)
  for (const [i, t] of checks.entries()) {
    const clock = audioOnly ? t.time : t.clock
    assert.equal(t.target, i ? duration * 0.55 : 0, file)
    assert.ok(finite(clock) && clock >= t.target - 0.5 && clock <= t.target + 2, file)
    if (audioOnly) {
      assert.ok([t.score, t.matchedTime, t.peak, t.nodes].every(finite), file)
      assert.ok(t.score > 0.8 && t.peak > 0.001 && t.nodes > 0, file)
      // The reference search spans ±180 ms, rounded out to full samples.
      assert.ok(Math.abs(t.matchedTime - clock) <= 0.181, file)
    } else {
      assert.ok([t.draws, t.time, t.latency, t.error, change].every(finite), file)
      assert.ok(t.draws >= 2 && t.error >= 0 && t.error < 18 && change > 0.5, file)
      assert.ok(Math.abs(clock - t.time - t.latency) <= Math.max(0.1, 1.5 / (fps || 15)), file)
    }
  }
}

for (const report of reports.filter((run) => run.sdk)) {
  assert.deepEqual(report.sdk, sdk, 'Different reference SDK')
  const { browser, planned, results } = report
  assert.ok(
    report.finished && planned > 0 && planned === results.length,
    'Incomplete reference report',
  )
  assert.equal(report.passed, results.filter((row) => row.status === 'pass').length)
  assert.equal(report.failed, results.filter((row) => row.status === 'fail').length)
  for (const row of results) {
    const witness = { browser, file: row.file, sha256: row.sha256 }
    if (row.status !== 'pass') {
      failures.push({ ...witness, reason: row.reason })
      continue
    }
    verify(row)
    if (row.subtitles !== undefined) {
      assert.equal(row.file, 'bitmap-subtitles.mkv')
      assert.equal(row.codec, 'h264')
      assert.equal(row.format.split(',')[0], 'matroska')
      verifyBitmapEvidence(row.subtitles)
      for (const track of row.subtitles)
        decoder.add(track.codec, { ...witness, time: track.time, clearedAt: track.clearedAt })
    }
    decoder.add(row.codec, witness)
    demuxer.add(row.format.split(',')[0], witness)
  }
}
const decoders = decoder.summary()
const demuxers = demuxer.summary()
if (values.json)
  console.log(JSON.stringify({ key, build, target, sdk, decoders, demuxers, failures }, null, 2))
else {
  for (const [name, { enabled, observed, missing }] of Object.entries({ decoders, demuxers }))
    console.log(name, observed + '/' + enabled, 'missing', missing.join(', ') || 'none')
  if (failures.length) console.log({ failures })
}
if (values.strict && (decoders.missing.length || demuxers.missing.length || failures.length))
  process.exitCode = 1
