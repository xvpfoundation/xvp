// Watch films and live shows on Android while the network and the servers fail at random.
// A viewer pauses, seeks, changes speed and quality, and leaves the app and comes back, at
// random too. Every picture on the display has to be the right one for its time.
//
//   gradle -p packages/xvp-android :core:assembleDebugAndroidTest
//   node lab/android/storm.mjs --device emulator-5554 --sessions 27 --seed 1
//
// --only ok/long.m3u8 keeps to the sessions of one stream. Several devices share the work.
// An emulator decodes with the processor of this computer. If that is busy with something
// else, --patience 1 lets pictures be up to one second behind.
//
// A session follows from its seed. The time that a device takes does not, so a failure can
// need a few tries to come back. Its trace is in .lab/proof/storm.
import { execFile } from 'node:child_process'
import { existsSync, mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { parseArgs, promisify } from 'node:util'
import { SECONDS, faultOrigin } from '../../packages/xvp-web/tests/fault-origin.mjs'
import { KINDS, PICTURE, generator, judge, loss, weather } from '../shared/storm.mjs'

const { values: options } = parseArgs({
  options: {
    device: { type: 'string' },
    sessions: { type: 'string', default: '9' },
    seed: { type: 'string', default: '1' },
    only: { type: 'string' },
    apk: {
      type: 'string',
      default:
        'packages/xvp-android/core/build/outputs/apk/androidTest/debug/core-debug-androidTest.apk',
    },
    patience: { type: 'string', default: '0' },
    // Runs `wrapper DEVICE COMMAND` in a shell, for whoever shares devices with others.
    wrapper: { type: 'string' },
  },
})
const REPORT = '.lab/proof'
const PACKAGE = 'com.xvpfoundation.xvp.test'
if (!options.device) throw Error('Name a device, such as --device emulator-5554')
if (!existsSync(options.apk)) throw Error(`Build the tests first. There is no ${options.apk}`)
if (options.only && !KINDS.some(({ path }) => path === options.only))
  throw Error(`Unknown stream ${options.only}. Use one of ${KINDS.map(({ path }) => path)}`)

const adb = process.env.ANDROID_HOME ? join(process.env.ANDROID_HOME, 'platform-tools/adb') : 'adb'
const execute = promisify(execFile)

/** What a device says to some commands. They run one after the other, and nobody comes between. */
async function shell(device, commands) {
  const line = commands.map((command) => `adb ${command}`).join(' && ')
  const [program, ...words] = options.wrapper
    ? [options.wrapper, device, line]
    : ['/bin/sh', '-c', `adb() { "${adb}" -s ${device} "$@"; }; ${line}`]
  const limits = { timeout: 900_000, maxBuffer: 1 << 28 }
  return execute(program, words, limits).then(
    ({ stdout }) => stdout,
    (error) => `${error.stdout ?? ''}${error.stderr ?? ''}${error.message}`,
  )
}

async function session(device, origin, seed) {
  const kind = KINDS[seed % KINDS.length]
  const space = origin.space('storm' + seed)
  const lost = loss(generator(seed + 2_000_000), kind)
  const storm = weather(generator(seed + 1_000_000), kind, lost)
  let isCalm = false
  space.weather = (server, file) => {
    if (server === 'viewer') {
      // The show begins when the device is ready for it.
      if (file === 'begins') space.start = Date.now()
      isCalm = file === 'waits'
      return { status: 204 }
    }
    if (isCalm) return lost?.hits(file) ? lost.trouble : undefined
    return storm(server, file)
  }
  const extras = Object.entries({
    class: 'com.xvpfoundation.xvp.StormTest',
    storm: space.url,
    path: kind.path,
    seed,
    live: Boolean(kind.live),
    seconds: SECONDS,
  }).map(([name, value]) => `-e ${name} ${value}`)
  const output = await shell(device, [
    `install -r -t ${options.apk} > /dev/null`,
    `reverse tcp:${origin.port} tcp:${origin.port} > /dev/null`,
    `shell am instrument -w ${extras.join(' ')} ${PACKAGE}/androidx.test.runner.AndroidJUnitRunner`,
  ])
  const line = output.split('\n').find((one) => one.startsWith('XvpStorm '))
  const result = line
    ? JSON.parse(line.slice(9))
    : { pictures: [], moments: [], errors: [], actions: [], problem: 'no result: ' + why(output) }
  const { problems, ...counts } = judge(0, kind, space, result, Number(options.patience))
  if (result.problem) problems.push(result.problem)
  // Without the end of the film there may be no picture left.
  if (!kind.live && !lost?.last && !result.problem && !(result.last >= SECONDS / PICTURE - 3))
    problems.push(`it ended with picture ${result.last}`)
  const log = space.log.map(
    ({ at, server, file, trouble = '' }) => `${at} ${server}/${file} ${trouble}`,
  )
  return { seed, path: kind.path, without: lost?.trouble.name, ...counts, problems, log, result }
}

const why = (output) =>
  output
    .split('\n')
    .filter((line) => /Error|Exception|crash|busy|adb:/.test(line))
    .slice(0, 2)
    .join(' ') || output.slice(-300)

const origin = await faultOrigin()
let failed = 0
try {
  mkdirSync(REPORT + '/storm', { recursive: true })
  const queue = []
  for (let seed = Number(options.seed); queue.length < Number(options.sessions); seed++)
    if (!options.only || KINDS[seed % KINDS.length].path === options.only) queue.push(seed)
  const outcomes = []
  const watch = async (device) => {
    const version = (await shell(device, ['shell getprop ro.build.version.sdk'])).trim()
    for (let seed = queue.shift(); seed !== undefined; seed = queue.shift()) {
      const { log, result, ...outcome } = await session(device, origin, seed)
      outcomes.push({ ...outcome, version, statistics: result.statistics })
      const { path, without, checked, late, stalled, problems } = outcome
      const verdict = problems.length ? 'FAILED ' + problems.join('; ') : 'ok'
      console.log(
        `Android ${version}, ${seed} ${path}${without ? ` (${without})` : ''}: ` +
          `${checked} pictures${late ? `, ${late} late` : ''}, waited ${stalled} ms, ${verdict}`,
      )
      if (!problems.length) continue
      failed++
      const trace = JSON.stringify({ ...outcome, version, log, ...result })
      writeFileSync(`${REPORT}/storm/android-${version}-${seed}.json`, trace)
    }
  }
  await Promise.all(options.device.split(',').map(watch))
  outcomes.sort((a, b) => a.seed - b.seed)
  const pictures = outcomes.reduce((sum, { checked }) => sum + checked, 0)
  const report = { pictures, sessions: outcomes }
  writeFileSync(`${REPORT}/storm-android.json`, JSON.stringify(report, null, 2) + '\n')
  console.log(`${outcomes.length} sessions, ${pictures} pictures`)
} finally {
  origin.close()
}
if (failed) {
  console.error(`${failed} sessions failed. Their traces are in ${REPORT}/storm.`)
  process.exitCode = 1
}
