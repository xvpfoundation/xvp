// macOS API-level picture comparison. One media engine per process, no app UI.
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, lstatSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const fixtures = [
  'mp4-h264-none.mp4',
  'mkv-hevc-none.mkv',
  'webm-vp9-none.webm',
  'mp4-av1-none.mp4',
]
// Midpoints of mark intervals, away from quarter-second transitions.
const targets = [0, 3375, 1375, 4375]
const engines = ['xvp', 'libvlc', 'libmpv']
const vlc = '/Applications/VLC.app/Contents/MacOS'
const iina = '/Applications/IINA.app/Contents'
const limits = { timeout: 20000, killSignal: 'SIGKILL', maxBuffer: 1024 * 1024 }

function run(name, args) {
  return execFileSync(name, args, limits).toString().trim()
}

function sha256(file) {
  return createHash('sha256').update(readFileSync(file)).digest('hex')
}

function build(dir, arch) {
  const bridge = resolve('packages/xvp-apple/XVPBridge.xcframework/macos-' + arch)
  const frameworks =
    'AVFoundation VideoToolbox CoreFoundation CoreMedia CoreVideo CoreText CoreGraphics Foundation Security AudioToolbox'
  const libraries = {
    xvp: bridge + '/libxvp_apple.a',
    libvlc: vlc + '/lib/libvlc.5.dylib',
    libmpv: iina + '/Frameworks/libmpv.2.dylib',
  }
  const flags = {
    xvp: [
      '-DXVP',
      '-I',
      bridge + '/Headers',
      ...frameworks.split(' ').flatMap((f) => ['-framework', f]),
      '-liconv',
      '-lc++',
    ],
    libvlc: ['-DVLC', '-I', vlc + '/include'],
    libmpv: ['-DMPV'],
  }
  for (const [engine, lib] of Object.entries(libraries)) {
    const rpath = engine === 'xvp' ? [] : ['-Wl,-rpath,' + dirname(lib)]
    run('xcrun', [
      'clang',
      '-O2',
      '-Wall',
      '-Wextra',
      '-Werror',
      'lab/apple/apple-pictures.c',
      ...flags[engine],
      lib,
      ...rpath,
      '-o',
      dir + '/' + engine,
    ])
  }
  return Object.fromEntries(engines.map((name) => [name, sha256(libraries[name])]))
}

// Same 5x5 luma averages as the C API adapters.
function samples(gray) {
  return Array.from({ length: 77 }, (_, i) => {
    const x = i < 5 ? 12 + i * 24 : 20 + ((i - 5) % 12) * 40
    const y = i < 5 ? 13 : 54 + Math.floor((i - 5) / 12) * 36
    let sum = 0
    for (let row = y - 2; row <= y + 2; row++)
      for (let col = x - 2; col <= x + 2; col++) sum += gray[row * 480 + col]
    return Math.round(sum / 25)
  })
}

function stamp(pixels) {
  return pixels.slice(0, 5).reduce((n, v, i) => n + (v <= 64 ? 0 : v >= 192 ? 1 << i : NaN), 0)
}

function prepare(dir, corpus, cases, file) {
  const source = resolve(corpus, file)
  const info = lstatSync(source)
  const [container, video] = file.split('-')
  const entry = cases.find((c) => c.id === file.split('.')[0])
  if (
    !info.isFile() ||
    info.size > 8 * 1024 * 1024 ||
    entry?.path !== '/media/' + file ||
    entry.video !== video ||
    entry.container !== container ||
    entry.audio !== 'none' ||
    entry.protocol !== 'file' ||
    entry.stamped !== true
  )
    throw Error('Invalid stamped fixture ' + file)
  const path = dir + '/' + file
  copyFileSync(source, path)
  const base = ['-v', 'error', '-threads', '1', '-protocol_whitelist', 'file']
  const { streams, frames } = JSON.parse(
    run('ffprobe', [
      ...base,
      '-show_entries',
      'stream=codec_type,codec_name,pix_fmt,width,height:frame=best_effort_timestamp_time',
      '-of',
      'json',
      path,
    ]),
  )
  const s = streams[0]
  if (
    streams.length !== 1 ||
    s.codec_type !== 'video' ||
    s.codec_name !== video ||
    s.width !== 480 ||
    s.height !== 270 ||
    s.pix_fmt !== 'yuv420p' ||
    frames.length !== 144 ||
    frames.some((f, i) => !(Math.abs(Number(f.best_effort_timestamp_time) - i / 24) < 0.003))
  )
    throw Error('Unexpected stream or cadence ' + file)
  // Independent sequential reference; no seeks or player position metadata.
  const indexes = targets.map((ms) => (ms * 24) / 1000).sort((a, b) => a - b)
  const select = indexes.map((n) => 'eq(n\\,' + n + ')').join('+')
  const gray = execFileSync(
    'ffmpeg',
    [
      ...base,
      '-nostdin',
      '-filter_threads',
      '1',
      '-i',
      path,
      '-map',
      '0:v:0',
      '-vf',
      'select=' + select + ',format=gray',
      '-fps_mode',
      'passthrough',
      '-frames:v',
      '4',
      '-f',
      'rawvideo',
      '-',
    ],
    limits,
  )
  const size = 480 * 270
  if (gray.length !== size * targets.length) throw Error('Missing reference frames ' + file)
  const reference = targets.map((ms) => {
    const offset = size * indexes.indexOf((ms * 24) / 1000)
    const p = samples(gray.subarray(offset, offset + size))
    const body = p.slice(5)
    if (stamp(p) !== Math.floor(ms / 250) || Math.max(...body) - Math.min(...body) < 100)
      throw Error('Invalid reference ' + file + ' at ' + ms)
    return p
  })
  return { file, sha256: sha256(path), reference }
}

function validCallbacks(c, elapsedMs) {
  const nonnegative = (v) => Number.isFinite(v) && v >= 0
  return (
    c &&
    [c.stale, c.between, c.overlapping].every((n) => Number.isSafeInteger(n) && n >= 0) &&
    nonnegative(c.submittedMs) &&
    nonnegative(c.acceptedLockMs) &&
    c.submittedMs <= c.acceptedLockMs &&
    c.acceptedLockMs <= elapsedMs &&
    (!(c.stale + c.overlapping) || nonnegative(c.firstExcludedMs))
  )
}

export function score(reference, result, engine) {
  const lines = result.stdout?.trim().split('\n').filter(Boolean) ?? []
  const version = lines[0]?.startsWith('version ') ? lines.shift().slice(8) : undefined
  let error =
    result.error?.code ||
    result.signal ||
    (result.status !== 0 ? 'exit ' + result.status : undefined)
  const pictures = targets.map((targetMs, i) => {
    let row
    try {
      row = JSON.parse(lines[i] ?? 'null')
    } catch {
      return { targetMs, error: 'invalid JSON' }
    }
    if (!row) return { targetMs, error: 'missing picture' }
    const { elapsedMs, pixels, callbacks } = row
    if (row.targetMs === targetMs && row.timedOut === true)
      return { targetMs, callbacks, error: 'timed out' }
    if (
      row.targetMs !== targetMs ||
      !Number.isFinite(elapsedMs) ||
      elapsedMs < 0 ||
      elapsedMs > 4000 ||
      (engine === 'libvlc' && !validCallbacks(callbacks, elapsedMs)) ||
      !Array.isArray(pixels) ||
      pixels.length !== 77 ||
      pixels.some((v) => !Number.isInteger(v) || v < 0 || v > 255)
    )
      return { targetMs, callbacks, error: 'invalid observation' }
    const mark = stamp(pixels)
    const bodyMAE =
      pixels.slice(5).reduce((sum, v, j) => sum + Math.abs(v - reference[i][j + 5]), 0) / 72
    const mismatch =
      mark !== Math.floor(targetMs / 250)
        ? 'wrong or ambiguous stamp'
        : bodyMAE > 12
          ? 'image mismatch'
          : undefined
    return { targetMs, elapsedMs, mark, bodyMAE, callbacks, error: mismatch }
  })
  if (lines.length > targets.length) error ||= 'unexpected output'
  if (pictures.some((p) => p.error)) error ||= 'picture check failed'
  return { version, pictures, error, detail: error ? result.stderr?.trim().slice(-600) : undefined }
}

export function order(index) {
  const rotation = index % 3
  const names = engines.slice(rotation).concat(engines.slice(0, rotation))
  return index % 6 < 3 ? names : names.reverse()
}

// A failure removes this entire clip from all three timing distributions.
// Never pool a partial set of trials or silently summarize duplicated rows.
export function matchedMedians(rows, clips, count) {
  if (!Number.isSafeInteger(count) || count <= 0 || count % 6) return []
  const medians = []
  const sequence = Array.from({ length: count }, (_, i) => order(i)).flat()
  for (const { file } of clips) {
    const group = rows.filter((r) => r.file === file)
    if (
      group.length !== sequence.length ||
      group.some(
        (row, i) =>
          row.error ||
          row.engine !== sequence[i] ||
          row.trial !== Math.floor(i / engines.length) + 1 ||
          row.pictures?.length !== targets.length ||
          targets.some((ms, j) => {
            const p = row.pictures[j]
            return (
              p?.targetMs !== ms ||
              p.error ||
              p.mark !== Math.floor(ms / 250) ||
              !Number.isFinite(p.elapsedMs) ||
              p.elapsedMs < 0 ||
              p.elapsedMs > 4000 ||
              !Number.isFinite(p.bodyMAE) ||
              p.bodyMAE < 0 ||
              p.bodyMAE > 12
            )
          }),
      )
    )
      continue
    for (const engine of engines) {
      const runs = group.filter((r) => r.engine === engine)
      const milliseconds = targets.map((targetMs, i) => {
        const sorted = runs.map((r) => r.pictures[i].elapsedMs).sort((a, b) => a - b)
        return { targetMs, medianMs: (sorted[count / 2 - 1] + sorted[count / 2]) / 2 }
      })
      medians.push({ file, engine, milliseconds })
    }
  }
  return medians
}

function attempt(dir, engine, clip, settleMs) {
  const home = mkdtempSync(dir + '/home-')
  const env = {
    PATH: process.env.PATH,
    HOME: home,
    CFFIXED_USER_HOME: home,
    XDG_CONFIG_HOME: home,
    XDG_CACHE_HOME: home,
    XDG_DATA_HOME: home,
    TMPDIR: home,
    LC_ALL: 'C',
    VLC_PLUGIN_PATH: vlc + '/plugins',
  }
  const path = dir + '/' + clip.file
  const address = engine === 'xvp' ? pathToFileURL(path).href : path
  const result = spawnSync(
    dir + '/' + engine,
    [address, String(settleMs), ...targets.map(String)],
    {
      ...limits,
      cwd: home,
      env,
      encoding: 'utf8',
    },
  )
  return score(clip.reference, result, engine)
}

function measure(dir) {
  if (process.platform !== 'darwin') throw Error('This probe requires macOS')
  const {
    values: { corpus, smoke, trials, 'settle-ms': settle },
  } = parseArgs({
    options: {
      corpus: { type: 'string' },
      smoke: { type: 'boolean' },
      trials: { type: 'string' },
      'settle-ms': { type: 'string', default: '0' },
    },
  })
  if (!/^(0|[1-9]\d{0,2})$/.test(settle) || Number(settle) > 500)
    throw Error('--settle-ms accepts integers 0–500')
  const settleMs = Number(settle)
  if (!corpus || (smoke ? trials !== undefined : !/^(6|12|18|24|30)$/.test(trials)))
    throw Error('Use --corpus .lab/<key> with --smoke or --trials 6 (or a multiple up to 30)')
  const count = smoke ? 1 : Number(trials)
  const { key, cases } = JSON.parse(readFileSync(resolve(corpus, 'index.json'), 'utf8'))
  if (!/^[a-f0-9]{16}$/.test(key)) throw Error('Missing corpus key')
  const arch = run('uname', ['-m'])
  const libraries = build(dir, arch)
  const clips = (smoke ? fixtures.slice(0, 1) : fixtures).map((file) =>
    prepare(dir, corpus, cases, file),
  )
  const rows = []
  for (let trial = 0; trial < count; trial++) {
    for (const clip of clips) {
      for (const engine of order(trial))
        rows.push({
          trial: trial + 1,
          file: clip.file,
          engine,
          ...attempt(dir, engine, clip, settleMs),
        })
    }
  }
  const failed = rows.filter((r) => r.error).length
  const medians = matchedMedians(rows, clips, count)
  return {
    mode: smoke ? 'smoke' : 'balanced',
    settleMs,
    trials: count,
    key,
    arch,
    macOS: run('sw_vers', ['-productVersion']),
    iina: run('plutil', [
      '-extract',
      'CFBundleShortVersionString',
      'raw',
      '-o',
      '-',
      iina + '/Info.plist',
    ]),
    ffmpeg: run('ffmpeg', ['-version']).split('\n')[0],
    libraries,
    clips,
    scope: [
      'First sampled picture at open and each paused seek. Require a matching 250 ms marker and mean absolute luma error <= 12 on 72 interior patches against sequential FFmpeg.',
      'Fresh processes, software video only, warm files. Time from media request through pixel sampling, excluding process and engine setup.',
      'libVLC opens playing and pauses on the first frame. The first pixel timestamp excludes pause acknowledgement. All subsequent requests run paused.',
      'libVLC uses the first lock begun after the command returns. Callback counts distinguish extra frames between requests, stale pre-request locks and locks overlapping the command.',
      settleMs
        ? 'Each engine waits ' + settleMs + ' ms before every seek, outside the timer.'
        : 'All engines issue rapid seeks without an added settling interval.',
      'Per-file medians require every trial in the balanced sequence to pass across all three engines. All failed and partial attempts remain in rows.',
      'Different output costs: XVP pull bridge NV12 without a presentation clock, libVLC RV32 callbacks, IINA bundled libmpv screenshot-raw BGR0. No app UI, display, audio, CPU or energy conclusions.',
    ],
    attempted: rows.length,
    passed: rows.length - failed,
    failed,
    medians,
    rows,
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const dir = mkdtempSync('/tmp/xvp-pictures-')
  try {
    const report = measure(dir)
    console.log(JSON.stringify(report, null, 2))
    if (report.failed) process.exitCode = 1
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}
