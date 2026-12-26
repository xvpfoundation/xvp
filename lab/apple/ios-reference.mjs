// Compare Apple renderer submissions or headless samples to a separate, sequential
// FFmpeg decode. Keep sampled media in a private, short-lived directory.
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'
import { conformanceClips, optionalClips } from './ios-coverage.mjs'
import { matchAudio, pictureError } from '../shared/reference-metrics.mjs'
import { appleSimulator } from './apple-simulator.mjs'

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')
const json = (file) => JSON.parse(readFileSync(file, 'utf8'))
function referenceCommand(row, file, command, args, options) {
  const result = spawnSync(command, args, options)
  if (result.error) throw result.error
  if (result.stderr.length) {
    const lines = result.stderr.toString().trim().split(/\r?\n/)
    const diagnostics = (row.diagnostics ??= [])
    diagnostics.push({
      command,
      count: lines.length,
      first: lines[0].replaceAll(file, basename(file)).slice(0, 250),
    })
    process.stderr.write(row.id + ' ' + command + '\n' + result.stderr.toString())
  }
  assert.equal(result.status, 0, 'Reference decoding failed')
  return result.stdout
}

const native = (row, file, args) =>
  referenceCommand(
    row,
    file,
    'ffmpeg',
    [
      '-nostdin',
      '-v',
      'error',
      '-threads',
      '1',
      '-filter_threads',
      '1',
      '-protocol_whitelist',
      'file',
      '-noautorotate',
      '-i',
      file,
      ...args,
      'pipe:1',
    ],
    { timeout: 30000, maxBuffer: 64 << 20 },
  )

export function comparePictures({ width, height, step, pictures }, raw) {
  assert.ok([1, 2, 4].includes(step))
  assert.equal(pictures.length, 3, 'Expected three submitted pictures')
  const stride = width * step
  const size = step === 4 ? stride * height : stride * height * 1.5
  assert.ok(Number.isSafeInteger(size) && size > 0)
  assert.equal(raw.length, size * 3, 'Unexpected reference dimensions')
  return pictures.map((frame, index) => {
    const reference = Array.from({ length: 192 }, (_, i) => {
      const x = Math.floor((((i % 16) * 2 + 1) * width) / 32)
      const y = Math.floor(((Math.floor(i / 16) * 2 + 1) * height) / 24)
      return raw[index * size + stride * y + step * x + Number(step !== 1)]
    })
    return pictureError(frame, reference)
  })
}

export function compareAudio({ rate, left }, pcm) {
  assert.ok(Number.isInteger(rate) && rate >= 4000 && rate <= 192000)
  assert.ok(left.length >= 512 && left.length <= rate * 0.6)
  assert.ok(left.every((x) => Number.isInteger(x) && x >= -32768 && x <= 32767))
  // Pick the highest-energy complete window, independently of the reference.
  let start = 0,
    power = 0
  for (let i = 0; i + 512 <= left.length; i += 512) {
    let energy = 0
    for (let j = i; j < i + 512; ++j) energy += left[j] ** 2
    if (energy > power) {
      power = energy
      start = i
    }
  }
  assert.ok(power > 512 * 32 ** 2, 'No audible PCM window')
  const clock = start / rate
  return { clock, ...matchAudio(left.slice(start, start + 512), pcm, 0, rate, clock) }
}

function measure(input, capture, row) {
  const { path, video, audio } = input
  assert.equal(sha256(readFileSync(path)), input.sha256, 'Input changed during capture')
  const { streams } = JSON.parse(
    referenceCommand(
      row,
      path,
      'ffprobe',
      [
        '-v',
        'error',
        '-protocol_whitelist',
        'file',
        '-show_entries',
        'stream=codec_name,codec_type,width,height,profile,pix_fmt,color_range,sample_rate:stream_disposition=attached_pic',
        '-of',
        'json',
        path,
      ],
      { timeout: 15000 },
    ),
  )
  const v = streams.find((s) => s.codec_type === 'video' && !s.disposition?.attached_pic)
  const a = streams.find((s) => s.codec_type === 'audio')
  row.streams = [v, a].filter(Boolean)
  assert.equal(v?.codec_name ?? 'none', video)
  assert.equal(a?.codec_name ?? 'none', audio)
  if (input.profile) assert.equal(v?.profile, input.profile, 'Wrong bitstream profile')
  if (v) {
    const { width, height, step } = capture
    assert.deepEqual([width, height], [v.width, v.height])
    const format = { 1: 'nv12', 2: 'p010le', 4: 'bgra' }[step]
    assert.ok(format)
    const range = v.color_range === 'pc' ? 'full' : 'limited'
    const filter =
      step === 4
        ? 'format=bgra'
        : 'scale=iw:ih:flags=bilinear:in_range=' +
          range +
          ':out_range=' +
          range +
          ',format=' +
          format
    row.pictureErrors = comparePictures(
      capture,
      native(row, path, [
        '-map',
        '0:V:0',
        '-frames:v',
        '3',
        '-fps_mode',
        'passthrough',
        '-vf',
        filter,
        '-f',
        'rawvideo',
      ]),
    )
  } else assert.equal(capture.pictures.length, 0)
  if (a) {
    const { rate, channels } = capture
    assert.equal(rate, Number(a.sample_rate))
    assert.ok([2, 6].includes(channels))
    const data = native(row, path, [
      '-map',
      '0:a:0',
      '-t',
      '0.8',
      '-ac',
      String(channels),
      '-f',
      's16le',
    ])
    const pcm = Float32Array.from({ length: Math.floor(data.length / (channels * 2)) }, (_, i) =>
      data.readInt16LE(i * channels * 2),
    )
    row.audioMatch = compareAudio(capture, pcm)
  } else assert.equal(capture.left.length, 0)
  if (v)
    assert.ok(
      row.pictureErrors.every((error) => error < 18),
      'Picture differs from sequential decode',
    )
  if (a) assert.ok(row.audioMatch.score > 0.8, 'PCM differs from sequential decode')
}

function inputsFor({ catalogue, lab, vvc, ape }, folder) {
  const { key, cases } = json(catalogue)
  assert.match(key, /^[a-f0-9]{16}$/)
  const root = resolve(lab, key)
  const clips = cases
    .filter((c) => c.expect === 'probe')
    .map(({ id, path, video, audio }) => {
      assert.match(path, /^\/media\/[\w.-]+\.[\w]+$/)
      return { id, path: join(root, basename(path)), video, audio }
    })
  assert.equal(clips.length, 162, 'Review changed probe inventory')
  for (const { group, file, video, audio } of conformanceClips)
    clips.push({ id: group + '/' + file, path: resolve(lab, group, 'clips', file), video, audio })
  for (const { file, video, audio } of optionalClips.filter((c) => c.method === 'optionalSpeech()'))
    clips.push({ id: 'speech/' + file, path: resolve('samples/speech', file), video, audio })
  const ogg = cases.find((c) => c.id === 'audio-vorbis')
  assert.equal(ogg?.container, 'ogg')
  clips.push({ id: ogg.id, path: join(root, basename(ogg.path)), video: 'none', audio: 'vorbis' })
  const hd = join(folder, 'dnxhd-720p25.mov')
  execFileSync(
    'ffmpeg',
    [
      '-nostdin',
      '-v',
      'error',
      '-n',
      '-f',
      'lavfi',
      '-i',
      'testsrc2=size=1280x720:rate=25:duration=2',
      '-pix_fmt',
      'yuv422p',
      '-c:v',
      'dnxhd',
      '-profile:v',
      'dnxhd',
      '-b:v',
      '90M',
      '-threads',
      '3',
      hd,
    ],
    { timeout: 30000 },
  )
  clips.push(
    { id: 'dnxhd', path: hd, video: 'dnxhd', audio: 'none', profile: 'DNXHD' },
    {
      id: 'dnxhr-lb',
      path: join(root, 'mov-dnxhd-pcm_s16le.mov'),
      video: 'dnxhd',
      audio: 'pcm_s16le',
      profile: 'DNXHR LB',
    },
  )
  if (vvc) clips.push({ id: 'vvc', path: resolve(vvc), video: 'vvc', audio: 'none' })
  if (ape) clips.push({ id: 'ape', path: resolve(ape), video: 'none', audio: 'ape' })
  assert.equal(new Set(clips.map((c) => c.id)).size, clips.length)
  return clips.map((c) => ({ ...c, sha256: sha256(readFileSync(c.path)) }))
}

function run() {
  const { values } = parseArgs({
    options: {
      host: { type: 'string', default: 'ios-simulator' },
      headless: { type: 'boolean', default: false },
      catalogue: { type: 'string' },
      lab: { type: 'string', default: '.lab' },
      package: { type: 'string', default: 'packages/xvp-apple' },
      derived: { type: 'string' },
      vvc: { type: 'string' },
      ape: { type: 'string' },
      log: { type: 'string' },
      revision: { type: 'string' },
    },
  })
  assert.ok(
    ['ios-simulator', 'tvos-simulator', 'macos'].includes(values.host),
    'Unsupported reference host',
  )
  const mac = values.host === 'macos'
  const tv = values.host === 'tvos-simulator'
  const method = values.headless ? 'referenceHeadless' : 'referencePlayback'
  const target = mac ? undefined : appleSimulator(tv ? 'tvOS' : 'iOS')
  assert.ok(
    values.catalogue && values.log && values.revision,
    'Supply --catalogue, --log and --revision',
  )
  const folder = mkdtempSync(join(tmpdir(), 'xvp-ios-reference-'))
  try {
    const inputs = inputsFor(values, folder)
    writeFileSync(join(folder, 'inputs.json'), JSON.stringify(inputs))
    const log = openSync(values.log, 'wx')
    let test
    try {
      test = spawnSync(
        mac ? 'xcrun' : 'xcodebuild',
        mac
          ? [
              'swift',
              'test',
              '--no-parallel',
              '--filter',
              'CodecTests.' + method,
              '-Xswiftc',
              '-warnings-as-errors',
            ]
          : [
              '-scheme',
              'XVP',
              '-destination',
              target.destination,
              '-derivedDataPath',
              resolve(values.derived ?? (tv ? 'target/tvos-reference' : 'target/ios-reference')),
              '-parallel-testing-enabled',
              'NO',
              'SWIFT_TREAT_WARNINGS_AS_ERRORS=YES',
              '-only-testing:XVPTests/CodecTests/' + method + '()',
              'test',
            ],
        {
          cwd: resolve(values.package),
          env: {
            ...process.env,
            ...(mac
              ? { XVP_REFERENCE: folder, XVP_AUDIO_PROBE: '1' }
              : { TEST_RUNNER_XVP_REFERENCE: folder, TEST_RUNNER_XVP_AUDIO_PROBE: '1' }),
          },
          stdio: ['ignore', log, log],
          timeout: 1800000,
        },
      )
    } finally {
      closeSync(log)
    }
    const logBytes = readFileSync(values.log)
    const report = {
      revision: values.revision,
      host: values.host,
      observation: values.headless ? 'headless' : 'renderer',
      simulator: target?.selector,
      catalogueSHA256: sha256(readFileSync(values.catalogue)),
      logSHA256: sha256(logBytes),
      ffmpeg: execFileSync('ffmpeg', ['-version'], { encoding: 'utf8' }).split('\n')[0],
      missingOptional: ['vvc', 'ape'].filter((k) => !values[k]),
      suite: test.status === 0 && logBytes.includes('Test ' + method + '() passed after'),
      results: [],
    }
    for (const [index, input] of inputs.entries()) {
      const { path, ...row } = input
      try {
        const capture = json(join(folder, index + '.json'))
        measure(input, capture, row)
        row.ok = true
      } catch (error) {
        row.ok = false
        row.failure =
          error.code === 'ENOENT'
            ? 'Missing capture'
            : String(error.message).replaceAll(path, basename(path)).slice(0, 250)
      }
      report.results.push(row)
    }
    report.passed = report.results.filter((r) => r.ok).length
    report.diagnostics = report.results.filter((r) => r.diagnostics?.length).map((r) => r.id)
    report.ok = report.passed === inputs.length && report.suite && !report.diagnostics.length
    console.log(JSON.stringify(report, null, 2))
    if (!report.ok) process.exitCode = 1
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) run()
