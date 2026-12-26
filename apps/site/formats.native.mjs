// Run from apps/site. See bench/README.md for what each platform needs.
// node formats.native.mjs macos [rounds]
// node formats.native.mjs ios <simulator id> [rounds]
// node formats.native.mjs tvos <simulator id> [rounds]
// ANDROID_SERIAL=emulator-5554 node formats.native.mjs android [rounds]
//
// Plays the files that formats.bench.mjs makes through the XVP SDK and, on Apple
// platforms, AVPlayer, and prints rows for src/formats.csv. The pass rule
// is the one the browser run uses: a red, then a green, then a blue block in
// the picture, and the 1 kHz tone in the sound.
import { spawnSync } from 'node:child_process'
import { cpSync, mkdtempSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fixtures, makeFixtures } from './formats.bench.mjs'

const [platform, ...rest] = process.argv.slice(2)
const simulator = ['ios', 'tvos'].includes(platform) ? rest.shift() : ''
const rounds = Number(rest[0] ?? 1)
const known = ['macos', 'ios', 'tvos', 'android'].includes(platform)
if (!known || !(rounds >= 1) || simulator === undefined) {
  console.error('Usage: node formats.native.mjs macos|ios <id>|tvos <id>|android [rounds]')
  process.exit(1)
}
// In the order in which a test plays a file with them.
const players = platform === 'android' ? ['XVP'] : ['XVP', 'XVP without FFmpeg', 'AVPlayer']

makeFixtures()
// Simulators and test hosts cannot read every folder, so play copies.
const folder = mkdtempSync(join(tmpdir(), 'xvp-formats-'))
cpSync('.cache/bench/formats', folder, { recursive: true })

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { encoding: 'utf8', maxBuffer: 1 << 28, ...options })
  return result.stdout + result.stderr
}

// The lines a test process prints, one flat JSON object per file and player.
// System logging can land on the same line, before or after the object.
function lines(output, mark) {
  const found = []
  for (const text of output.split('\n')) {
    if (!text.includes(mark)) continue
    const line = text.slice(text.indexOf(mark))
    let quoted = false
    let end = mark.length
    for (; end < line.length; end++) {
      if (line[end] === '\\') end++
      else if (line[end] === '"') quoted = !quoted
      else if (line[end] === '}' && !quoted) break
    }
    found.push(JSON.parse(line.slice(mark.length, end + 1)))
  }
  return found
}

// The opt-in formatSupport test in packages/xvp-apple. The simulator runs use
// the package and build that `cargo xtask ios-sim-check` or `tvos-sim-check` left.
function apple(names) {
  const env = { XVP_FORMATS: folder, XVP_FORMAT_FILES: names.join() }
  if (platform === 'macos') {
    const args = ['swift', 'test', '--package-path', '../../packages/xvp-apple']
    return lines(
      run('xcrun', args.concat('--filter', 'formatSupport'), { env: { ...process.env, ...env } }),
      'XVP FORMAT ',
    )
  }
  const [system, build] = platform === 'ios' ? ['iOS', 'ios-sim'] : ['tvOS', 'tvos-sim']
  const args = ['-scheme', 'XVP', '-destination', `platform=${system} Simulator,id=${simulator}`]
    .concat('-derivedDataPath', resolve('../../target', build), '-parallel-testing-enabled', 'NO')
    .concat('-only-testing:XVPTests/CodecTests/formatSupport()', 'test-without-building')
  return lines(
    run('xcodebuild', args, {
      cwd: `../../target/xvp-apple/${platform === 'ios' ? 'sim' : 'tvos-sim'}-package`,
      env: {
        ...process.env,
        ...Object.fromEntries(
          Object.entries(env).map(([key, value]) => ['TEST_RUNNER_' + key, value]),
        ),
      },
    }),
    'XVP FORMAT ',
  )
}

// FormatSupport.kt in packages/xvp-android, on a disposable emulator.
const adb = (...args) =>
  run(process.env.ANDROID_HOME + '/platform-tools/adb', ['-s', process.env.ANDROID_SERIAL, ...args])
const test = 'com.xvpfoundation.xvp.test'
function android(names) {
  const target = ['-e', 'class', 'com.xvpfoundation.xvp.FormatSupport#formats']
  const runner = test + '/androidx.test.runner.AndroidJUnitRunner'
  return lines(
    adb('shell', 'am', 'instrument', '-w', ...target, '-e', 'files', names.join(), runner),
    'XvpFormat ',
  )
}
function prepareAndroid() {
  if (!process.env.ANDROID_SERIAL?.startsWith('emulator-')) throw new Error('Set ANDROID_SERIAL')
  const outputs = '../../packages/xvp-android/core/build/outputs/apk/androidTest/debug'
  const apk = readdirSync(outputs).find((name) => name.endsWith('.apk'))
  console.error(adb('install', '-t', '-r', join(outputs, apk)).trim())
  // The test app can read only its own files. Copy the fixtures there
  // through the folder that the shell can write.
  adb('shell', 'rm', '-rf', '/data/local/tmp/xvp-formats')
  adb('push', folder, '/data/local/tmp/xvp-formats')
  adb('shell', 'chmod', '-R', 'a+rX', '/data/local/tmp/xvp-formats')
  const copy =
    'rm -rf files/formats; mkdir -p files; cp -R /data/local/tmp/xvp-formats files/formats'
  console.error(adb('shell', `run-as ${test} sh -c '${copy}; ls files/formats | wc -l'`).trim())
}

try {
  if (platform === 'android') prepareAndroid()
  const play = platform === 'android' ? android : apple
  for (let round = 1; round <= rounds; round++) {
    const results = new Map()
    let left = fixtures.map(([name]) => name)
    // A file that takes the process down is tried again with the files after
    // it, then counted as not playing.
    for (let attempt = 0; left.length && attempt < 3; attempt++) {
      for (const result of play(left)) results.set(result.file + '|' + result.player, result)
      left = left.filter((name) => !results.has(name + '|' + players.at(-1)))
    }
    for (const [name, container, video, audio] of fixtures)
      for (const player of players) {
        const result = results.get(name + '|' + player) ?? { note: 'no result' }
        console.error(name, player, JSON.stringify(result))
        const row = [platform, name, container, video, audio, player, round]
        console.log(row.concat(+!!result.picture, +!!result.sound).join())
      }
  }
} finally {
  rmSync(folder, { recursive: true })
}
