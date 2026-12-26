// Inspect all decoded timestamps on the four inputs with reference diagnostics.
// This companion check leaves the strict reference result intact.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { appleSimulator } from './apple-simulator.mjs'

const files = [
  ['atrac3p-wave.wav', 277, 0],
  ['cook.rm', 718, 0],
  ['rv30.rm', 286, 61],
  ['msmpeg4v1.avi', 0, 50],
]
const pins = JSON.parse(readFileSync(new URL('../shared/conformance.json', import.meta.url)))
function reference([name, sound, pictures]) {
  const path = resolve('.lab/conformance/clips', name)
  const bytes = readFileSync(path)
  const sha256 = createHash('sha256').update(bytes).digest('hex')
  const pin = pins.find(
    (p) => p.codec + (p.variant ? '-' + p.variant : '') + '.' + p.container === name,
  )
  assert.equal(sha256, pin.sha256)
  const args = ['-v', 'error', '-threads', '1', '-protocol_whitelist', 'file']
  if (name === 'atrac3p-wave.wav') {
    // Match the XVP WAV demuxer's one-block reads. Grouped packets
    // cause missing PTS on alternate frames in the ordinary reference.
    const fmt = bytes.indexOf('fmt ')
    assert.ok(fmt >= 12)
    const alignment = bytes.readUInt16LE(fmt + 20)
    assert.equal(alignment, 280)
    args.push('-max_size', String(alignment))
  }
  const proc = spawnSync(
    'ffprobe',
    [...args, '-show_entries', 'frame=media_type,pts_time,nb_samples', '-of', 'json', path],
    { encoding: 'utf8', timeout: 30000 },
  )
  if (proc.error) throw proc.error
  if (proc.stderr) console.error(name, proc.stderr.trim())
  assert.equal(proc.status, 0)
  const { frames } = JSON.parse(proc.stdout)
  const times = (kind) =>
    frames
      .filter((f) => f.media_type === kind)
      .map((f) => {
        const time = Number(f.pts_time)
        assert.ok(Number.isFinite(time))
        return { time, samples: f.nb_samples ?? 0 }
      })
  const video = times('video'),
    audio = times('audio')
  assert.equal(video.length, pictures)
  assert.equal(audio.length, sound)
  return { path, sha256, video, audio }
}
const television = process.argv[2] === '--tvos'
const target = television ? appleSimulator('tvOS') : undefined
const pkg = resolve(process.argv[television ? 3 : 2] ?? 'packages/xvp-apple')
const dir = mkdtempSync(join(tmpdir(), 'xvp-timeline-'))
try {
  const path = join(dir, 'timelines.json')
  writeFileSync(path, JSON.stringify(files.map(reference)))
  const test = spawnSync(
    'xcrun',
    television
      ? [
          'xcodebuild',
          '-scheme',
          'XVP',
          '-destination',
          target.destination,
          '-derivedDataPath',
          resolve(pkg, '.build/tvos-network'),
          '-parallel-testing-enabled',
          'NO',
          '-jobs',
          '3',
          'SWIFT_TREAT_WARNINGS_AS_ERRORS=YES',
          '-only-testing:XVPTests/CodecTests/fullReferenceTimelines()',
          'test',
        ]
      : [
          'swift',
          'test',
          '--package-path',
          pkg,
          '--jobs',
          '3',
          '--no-parallel',
          '-Xswiftc',
          '-warnings-as-errors',
          '--filter',
          'CodecTests.fullReferenceTimelines',
        ],
    {
      cwd: pkg,
      env: { ...process.env, [television ? 'TEST_RUNNER_XVP_TIMELINES' : 'XVP_TIMELINES']: path },
      encoding: 'utf8',
      timeout: 180000,
      maxBuffer: 32 * 1024 * 1024,
    },
  )
  if (test.error) throw test.error
  process.stdout.write(test.stdout)
  process.stderr.write(test.stderr)
  assert.equal(test.status, 0)
  assert.match(test.stdout, /Test fullReferenceTimelines\(\) passed after/)
} finally {
  rmSync(dir, { recursive: true, force: true })
}
