// Exercise public APIs in separate processes so each reader uses its own
// codec libraries, configuration and media handles. No UI or speaker output.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { basename, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { pathToFileURL } from 'node:url'

if (process.platform !== 'darwin') throw Error('This probe requires macOS')
const {
  values: { corpus, 'check-seeks': checkSeeks },
} = parseArgs({ options: { corpus: { type: 'string' }, 'check-seeks': { type: 'boolean' } } })
const pkg = resolve('packages/xvp-apple')
const fixtures = pkg + '/Tests/XVPTests/Fixtures'
const vlc = '/Applications/VLC.app/Contents/MacOS'
const iina = '/Applications/IINA.app/Contents/Frameworks'

function run(name, args, options) {
  return execFileSync(name, args, { encoding: 'utf8', timeout: 30000, ...options }).trim()
}

const arch = run('uname', ['-m'])
const bridge = pkg + '/XVPBridge.xcframework/macos-' + arch

function build(dir) {
  const cc = ['clang', '-Wall', '-Wextra', '-Werror', 'lab/apple/apple-metadata.c']
  const frameworks = [
    'AVFoundation',
    'VideoToolbox',
    'CoreFoundation',
    'CoreMedia',
    'CoreVideo',
    'CoreText',
    'CoreGraphics',
    'Foundation',
    'Security',
    'AudioToolbox',
  ]
  run('xcrun', [
    ...cc,
    '-DXVP',
    '-I',
    bridge + '/Headers',
    bridge + '/libxvp_apple.a',
    ...frameworks.flatMap((name) => ['-framework', name]),
    '-liconv',
    '-lc++',
    '-o',
    dir + '/xvp',
  ])
  run('xcrun', [
    ...cc,
    '-DVLC',
    '-I',
    vlc + '/include',
    vlc + '/lib/libvlc.5.dylib',
    '-Wl,-rpath,' + vlc + '/lib',
    '-o',
    dir + '/vlc',
  ])
  run('xcrun', [...cc, '-DMPV', iina + '/libmpv.2.dylib', '-Wl,-rpath,' + iina, '-o', dir + '/mpv'])
  writeFileSync(
    dir + '/native.swift',
    `import AVFoundation
let source = AVURLAsset(url: URL(fileURLWithPath: CommandLine.arguments[1]))
let duration = try await source.load(.duration)
print(duration.seconds)
`,
  )
  run('xcrun', ['swiftc', dir + '/native.swift', '-o', dir + '/asset'])
}

function fingerprint(file) {
  return createHash('sha256').update(readFileSync(file)).digest('hex')
}

// Keep failures visible in the report while collecting the other readers.
function attempt(read) {
  try {
    return read()
  } catch (error) {
    return { error: error.code ?? error.signal ?? 'exit ' + error.status }
  }
}

function measure(dir) {
  const env = {
    PATH: process.env.PATH,
    HOME: dir,
    CFFIXED_USER_HOME: dir,
    XDG_CONFIG_HOME: dir,
    XDG_CACHE_HOME: dir,
    XDG_DATA_HOME: dir,
    TMPDIR: dir,
    LC_ALL: 'C',
    VLC_PLUGIN_PATH: vlc + '/plugins',
  }
  const reader = (name, ...args) => run(dir + '/' + name, args, { cwd: dir, env })
  const results = []
  const paths = readdirSync(fixtures)
    .sort()
    .filter((name) => /\.(mp4|mkv)$/.test(name))
    .map((name) => resolve(fixtures, name))
  if (corpus) {
    const { cases } = JSON.parse(readFileSync(resolve(corpus, 'index.json'), 'utf8'))
    for (const id of [
      'qcif-h261',
      'custom-h263p',
      'sorenson',
      'dvd-lpcm',
      'bluray-lpcm',
      'pts-wrap',
      'audio-ima-wav',
      'audio-ima-qt',
      'audio-f64be',
      'audio-f64le',
    ]) {
      const item = cases.find((c) => c.id === id)
      if (!item) throw Error('Missing corpus case ' + id)
      paths.push(resolve(corpus, basename(item.path)))
    }
  }
  for (const path of paths) {
    const name = basename(path)
    const url = pathToFileURL(path).href
    const { frames, format } = JSON.parse(
      run('ffprobe', [
        '-v',
        'error',
        '-select_streams',
        'v:0',
        '-show_frames',
        '-show_entries',
        'format=duration:frame=best_effort_timestamp_time,duration_time',
        '-of',
        'json',
        path,
      ]),
    )
    const last = frames.at(-1)
    const xvp = attempt(() => {
      const { duration, tracks } = JSON.parse(reader('xvp', url))
      const counts = ['video', 'audio', 'subtitle'].map(
        (kind) => tracks.filter((t) => t.kind === kind).length,
      )
      return { duration, tracks: counts.join('/') }
    })
    const peer = (id) => {
      const [version, seconds, count] = reader(id, path).split('\t')
      if (!Number.isFinite(Number(seconds)) || !/^\d+\/\d+\/\d+$/.test(count))
        throw Error('Invalid result from ' + id)
      return { version, duration: Number(seconds), tracks: count }
    }
    const result = {
      name,
      sha256: fingerprint(path),
      ffprobe: {
        duration: Number(format.duration),
        frames: frames.length,
        lastPTS: last && Number(last.best_effort_timestamp_time),
        span: last && Number(last.duration_time),
      },
      avAssetDuration: name.endsWith('.mp4') ? Number(reader('asset', path)) : undefined,
      xvp,
      libvlc: attempt(() => peer('vlc')),
      libmpv: attempt(() => peer('mpv')),
    }
    // Mirror the Swift seek clamp, then bypass it to separate a duration
    // disagreement from a decoder that cannot reach the requested picture.
    if (name === 'Variable.mp4')
      result.seek = attempt(() => {
        const seek = JSON.parse(
          reader('xvp', url, String(xvp.duration), last.best_effort_timestamp_time),
        )
        // The target is the known last frame's start, not a container
        // duration. Tolerate one microsecond of output time conversion.
        const atTarget = (frame) => Math.abs(frame.pts - result.ffprobe.lastPTS) <= 1e-6
        return {
          ...seek,
          reachedLastFrame: {
            startup: atTarget(seek.startup.frames.at(-1)),
            navigation: atTarget(seek.navigation.frames[0]),
            direct: atTarget(seek.direct.frames[0]),
          },
        }
      })
    results.push(result)
  }
  if (!results.some((r) => r.seek)) throw Error('Missing Variable.mp4')
  return {
    macOS: run('sw_vers', ['-productVersion']),
    arch,
    iina: run('plutil', [
      '-extract',
      'CFBundleShortVersionString',
      'raw',
      '-o',
      '-',
      iina + '/../Info.plist',
    ]),
    bridge: fingerprint(bridge + '/libxvp_apple.a'),
    ffprobe: run('ffprobe', ['-version']).split('\n')[0],
    results,
  }
}

const temp = mkdtempSync('/tmp/xvp-metadata-')
try {
  build(temp)
  const report = measure(temp)
  console.log(JSON.stringify(report, null, 2))
  if (report.results.some((r) => r.xvp.error || r.libvlc.error || r.libmpv.error || r.seek?.error))
    process.exitCode = 1
  for (const result of report.results) {
    for (const [mode, ok] of Object.entries(result.seek?.reachedLastFrame ?? {})) {
      if (ok) continue
      console.error(result.name, mode, 'missed the last picture at', result.ffprobe.lastPTS, 's')
      if (checkSeeks) process.exitCode = 1
    }
  }
} finally {
  rmSync(temp, { force: true, recursive: true })
}
