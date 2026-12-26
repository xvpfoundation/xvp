// Compares XVP with Media3 on one Android device. METHOD.md says how and why.
//
//   node lab/android/compare/compare.mjs films
//   node lab/android/compare/compare.mjs measure [options]
//   node lab/android/compare/compare.mjs report [FILE]
//   node lab/android/compare/compare.mjs size
//
//   --out FILE      where the results go, one line for each run
//   --rounds N      instead of six
//   --scenes A,B    only these, see plan.mjs
//   --setups A,B    only these contestants
//   --seconds N     begin no run that would end later than this. The same command goes on
//   --trial         measure on a busy computer as well. Such results do not count
//   --brief         a trial with shorter waits
//
// ANDROID_SERIAL names the device and ANDROID_HOME the SDK. Build the apps first:
//   gradle -p lab/android/compare/app assembleRelease
import { createHash } from 'node:crypto'
import { appendFileSync, existsSync, mkdirSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { busiest, otherLoad, stayAwake, watchLoad } from '../../compare/machine.mjs'
import { open, workBetween } from './device.mjs'
import { makeFilms } from './films.mjs'
import { answers, problem, rhythm } from './judge.mjs'
import { openLink } from './link.mjs'
import { briefly, LINK, LOCAL, nameOf, planRound, ROUNDS, SCENES, SETUPS } from './plan.mjs'
import { printReport, printSizes } from './report.mjs'

const here = dirname(fileURLToPath(import.meta.url))
const folder = join(here, '../../../.lab/android-compare')
const apk = (app) => join(here, `app/build/outputs/apk/${app}/release/compare-${app}-release.apk`)
const packageOf = (app) => `com.xvpfoundation.compare.${app}`
/** An emulator computes here, and the films come from here. Nobody else may need more than this. */
const BUSY = 0.15

const { positionals, values: options } = parseArgs({
  allowPositionals: true,
  options: {
    out: { type: 'string', default: join(folder, 'results.jsonl') },
    rounds: { type: 'string', default: String(ROUNDS) },
    scenes: { type: 'string' },
    setups: { type: 'string' },
    seconds: { type: 'string', default: 'Infinity' },
    trial: { type: 'boolean', default: false },
    brief: { type: 'boolean', default: false },
  },
})
const isTrial = options.trial || options.brief
const scenes = options.brief
  ? Object.fromEntries(Object.entries(SCENES).map(([name, it]) => [name, briefly(it)]))
  : SCENES

/** The player did not do what it should. That is a result. Any other error ends the measurement. */
class Failure extends Error {}

const commands = {
  films: () => makeFilms(folder),
  measure,
  report: () => printReport(read(positionals[1] ?? options.out)),
  size: () => printSizes(apk),
}
const command = commands[positionals[0]]
if (!command) throw Error(`Say one of ${Object.keys(commands).join(', ')}`)
await command()

function read(file) {
  if (!existsSync(file)) return []
  const lines = readFileSync(file, 'utf8').split('\n').filter(Boolean)
  return lines.map((it) => JSON.parse(it))
}

async function measure() {
  const begun = Date.now()
  const device = open(process.env.ANDROID_SERIAL)
  const about = await device.about()
  const setups = options.setups?.split(',') ?? Object.keys(SETUPS)
  if (!isTrial) {
    stayAwake()
    const load = await otherLoad(5)
    if (load > BUSY) throw Error(`The computer is ${Math.round(load * 100)}% busy:\n${busiest()}`)
  }
  const { digest, versions } = await prepare(device, new Set(setups.map((it) => SETUPS[it].app)))

  const past = read(options.out)
  const isLikeNow = (row) =>
    row.about.print === about.print &&
    row.trial === isTrial &&
    Object.keys(digest).every((app) => [undefined, digest[app]].includes(row.digest[app]))
  if (!past.every(isLikeNow))
    throw Error(`${options.out} is about another app, device or kind of run. Take another file.`)
  // A failure is a result too, and nobody gets a second chance.
  const done = new Set(past.map(nameOf))

  mkdirSync(dirname(options.out), { recursive: true })
  const link = await openLink(folder, LINK)
  await device.run('reverse', `tcp:${link.port}`, `tcp:${link.port}`)
  try {
    for (let round = 0; round < Number(options.rounds); round++) {
      for (const one of planRound(round, options.scenes?.split(','), setups)) {
        if (done.has(nameOf(one))) continue
        const { seconds } = scenes[one.scene]
        if ((Date.now() - begun) / 1000 + seconds > Number(options.seconds))
          return console.log('More is left. Say it again.')
        const result = await perform(device, link, one)
        const at = new Date().toISOString()
        const row = { ...one, ...result, at, trial: isTrial, about, versions, digest }
        appendFileSync(options.out, JSON.stringify(row) + '\n')
        const { ok, why, ...rest } = result
        const isLong = (name) => ['words', 'threads', 'helpers', 'steps', 'layer'].includes(name)
        const numbers = Object.fromEntries(Object.entries(rest).filter(([name]) => !isLong(name)))
        console.log(nameOf(one), ok ? '' : `FAILED: ${why}`, JSON.stringify(numbers))
      }
    }
    console.log('All rounds are done.')
  } finally {
    await device.run('reverse', '--remove', `tcp:${link.port}`)
    link.close()
  }
}

/** Installs what is not there yet, compiled as a phone does it over night, and the local film. */
async function prepare(device, apps) {
  const digest = {}
  const versions = {}
  for (const app of apps) {
    const name = packageOf(app)
    digest[app] = createHash('sha256')
      .update(readFileSync(apk(app)))
      .digest('hex')
    const note = `/data/local/tmp/xvp-compare-${app}`
    const there = await device.shell(`cat ${note} 2>/dev/null; pm path ${name}`)
    if (!there.startsWith(`${digest[app]}\npackage:`)) {
      await device.run('install', '-r', apk(app))
      await device.shell(`cmd package compile -m speed -f ${name} && echo ${digest[app]} > ${note}`)
    }
    versions[app] = await device.version(name)
  }
  const film = join(folder, 'long-1080.mp4')
  const size = String(readFileSync(film).length)
  if ((await device.shell(`stat -c %s ${LOCAL} 2>/dev/null`)).trim() !== size) {
    await device.run('push', film, LOCAL)
    await device.shell(`chmod 644 ${LOCAL}`)
  }
  return { digest, versions }
}

/** One run in a process of its own. */
async function perform(device, link, { scene, setup }) {
  const { source, steps } = scenes[scene]
  const app = SETUPS[setup].app
  const name = packageOf(app)
  const at = (file) => `http://127.0.0.1:${link.port}/${file}`
  const addresses = {
    local: [`file://${LOCAL}`],
    http: [at('long-1080.mp4')],
    hls: [at('master.m3u8')],
    dash: [at('manifest.mpd')],
    queue: [1, 2, 3].map((it) => at(`short${it}.mp4`)),
  }[source]

  const apps = new Set(Object.values(SETUPS).map((it) => packageOf(it.app)))
  await device.shell([...apps].map((it) => `am force-stop ${it}`).join(';'))
  link.requests.length = 0
  const seen = []
  let tell
  const stop = device.listen((line) => {
    seen.push(line)
    tell?.()
  })
  /** The first line that fits. The app gives up by itself, so this ends. */
  const wait = async (fits, seconds) => {
    const end = Date.now() + seconds * 1000
    while (true) {
      const failure = seen.find(({ step }) => step === 'failed')
      if (failure) throw new Failure(failure.why, { cause: failure.words })
      const found = seen.find(fits)
      if (found) return found
      if (Date.now() > end) throw new Failure('The app says nothing any more')
      await Promise.race([new Promise((next) => (tell = next)), sleep(200)])
    }
  }
  const mark = (word) => wait((it) => it.step === 'mark' && it.name === word, 120)
  /** Whether Android plays a sound of the app, asked until it does or something else begins. */
  const hears = async () => {
    while (!(await device.sounds(name))) {
      if (seen.some(({ step }) => ['mark', 'pause', 'done', 'failed'].includes(step))) return false
      await sleep(300)
    }
    return true
  }

  const result = {}
  const load = watchLoad()
  try {
    await sleep(300) // until the log is open
    const extras = { steps, addresses: addresses.join(' '), setup: SETUPS[setup].setup }
    const words = Object.entries(extras).flatMap(([key, value]) =>
      value ? `--es ${key} '${value}'` : [],
    )
    await device.shell(`am start -n ${name}/com.xvpfoundation.compare.Stage ${words.join(' ')}`)
    for (let tries = 0; !seen.length; tries++) {
      if (tries > 100) throw Error('The app did not begin. Is the device awake and unlocked?')
      await sleep(200)
    }
    // Nobody asks the device anything while a start is measured.
    await wait(({ step }) => step === (scene.startsWith('start') ? 'moves' : 'see'), 60)
    result.sounds = await hears()
    const pid = Number((await device.shell(`pidof ${name}`)).trim())

    if (scene.startsWith('memory')) {
      await mark('memory')
      Object.assign(result, await device.memory(name))
      if (steps.includes('mark later')) {
        await mark('later')
        result.later = (await device.memory(name)).pss
      }
    }
    if (scene === 'play' || scene === 'pause') {
      const { at: begin } = await mark('begin')
      const layer = await device.layer(name)
      const before = await device.work(name)
      const pictures = new Set()
      while (!seen.some((it) => it.name === 'end')) {
        const { times, refresh } = await device.presents(layer)
        result.refresh = refresh
        times.forEach((it) => pictures.add(it))
        await Promise.race([mark('end'), sleep(2000)])
      }
      const { at: end } = await mark('end')
      Object.assign(result, workBetween(before, await device.work(name), pid), { layer })
      result.all = result.cpu + result.helped
      if (scene === 'play') Object.assign(result, rhythm(pictures, begin, end))
    }

    const { words: said } = await wait(({ step }) => step === 'done', 120)
    const why = problem(scene, seen, result.sounds)
    Object.assign(result, answers(scene, seen), { ok: !why, why, words: said })
  } catch (error) {
    if (!(error instanceof Failure)) throw error
    Object.assign(result, { ok: false, why: error.message, words: error.cause })
  } finally {
    stop()
    await device.shell(`am force-stop ${name}`)
  }
  result.busy = Math.round(load() * 100) / 100
  result.received = link.requests.reduce((sum, { bytes }) => sum + bytes, 0)
  result.requests = link.requests.length
  result.steps = seen
  return result
}
