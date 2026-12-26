// Watch films and live shows in real browsers while the network and the servers
// fail at random. A viewer pauses, seeks and changes speed and quality at random
// too. Every picture on the screen has to be the right one for its time.
//
//   npm run lab:storm -- --browser chrome,webkit,firefox --sessions 12 --seed 1
//
// XVP_CHROME names another Chrome than the installed one. --only ok/long.m3u8 keeps
// to the sessions of one stream.
//
// A session follows from its seed. The time that a browser takes does not, so a
// failure can need a few tries to come back. Its trace is in .lab/proof/storm.
import { mkdirSync, writeFileSync } from 'node:fs'
import { parseArgs } from 'node:util'
import { build, preview } from 'vite'
import { chromium, firefox, webkit } from './browsers.mjs'
import { SECONDS, faultOrigin } from '../../packages/xvp-web/tests/fault-origin.mjs'
import { KINDS, PICTURE, generator, judge, loss, weather } from '../shared/storm.mjs'

const { values: options } = parseArgs({
  options: {
    browser: { type: 'string', default: 'chrome' },
    sessions: { type: 'string', default: '12' },
    seed: { type: 'string', default: '1' },
    jobs: { type: 'string', default: '2' },
    only: { type: 'string' },
  },
})
const REPORT = '.lab/proof'
// Around a jump, other browsers can hand over a picture with the time of a later one, and
// then step back to the right time. So many in a row are no mistake.
const ODD = { chrome: 0, webkit: 2, firefox: 6 }
const CHROME = process.env.XVP_CHROME
const launch = {
  chrome: () => chromium.launch(CHROME ? { executablePath: CHROME } : { channel: 'chrome' }),
  webkit: () => webkit.launch(),
  firefox: () => firefox.launch(),
}

if (options.only && !KINDS.some(({ path }) => path === options.only))
  throw Error(`Unknown stream ${options.only}. Use one of ${KINDS.map(({ path }) => path)}`)

const sleep = (time) => new Promise((resolve) => setTimeout(resolve, time))
// One thing that a viewer does. It returns what to call it in the trace.
async function act(page, random, kind) {
  const where = random(1000) / 1000
  const what = random(12)
  return page.evaluate(
    ([choice, place, live, seconds]) => {
      const { player } = window
      const range = player.playback.liveWindow
      const [start, end] = live ? [range?.start ?? 0, range?.end ?? 0] : [0, seconds]
      const go = (name, run) => {
        try {
          // A later action can replace this one, which is not a failure.
          Promise.resolve(run()).catch(() => {})
        } catch (error) {
          window.errors.push(`${name}: ${error.message}`)
        }
        return name
      }
      const at = Math.min(start + place * (end - start), end - 0.5)
      if (choice < 3) return go(`seek ${at.toFixed(2)}`, () => player.seek(Math.max(start, at)))
      if (choice === 3) return go('pause', () => player.pause())
      if (choice === 4) {
        const rate = [0.5, 1.25, 1.5, 2][Math.floor(place * 4)]
        return go(`speed ${rate}`, () => (player.playbackRate = rate))
      }
      if (choice === 5) {
        const all = player.tracks.list.filter((track) => track.kind === 'video')
        const track = all[Math.floor(place * (all.length + 1))]
        const index = track?.index ?? null
        return go(`quality ${track?.label ?? 'auto'}`, () => player.tracks.select('video', index))
      }
      if (choice === 6 && live) return go('go live', () => player.goLive())
      if (choice === 7) return go(`thumbnail ${at.toFixed(2)}`, () => player.thumbnail(at, 160))
      return go('play', () => player.play())
    },
    [what, where, Boolean(kind.live), SECONDS],
  )
}

async function session(name, browser, address, origin, seed) {
  const random = generator(seed)
  const kind = KINDS[seed % KINDS.length]
  const space = origin.space('storm' + seed)
  const lost = loss(generator(seed + 2_000_000), kind)
  space.weather = weather(generator(seed + 1_000_000), kind, lost)
  const page = await browser.newPage()
  const actions = []
  const problems = []
  page.on('pageerror', (error) => problems.push('page error ' + error.message))
  // The engine has to play all of this by itself. With FFmpeg here, it would take over
  // what the engine cannot read, and only a machine without it would notice.
  await page.route(/\/(reader|ffmpeg|extra|av2)[^/]*\.(mjs|wasm)$/, (route) => route.abort())
  const read = () =>
    page.evaluate(() => {
      const { pictures, moments, errors, player } = window
      const { state, currentTime, liveWindow } = player.playback
      return { pictures, moments, errors, state, currentTime, liveWindow }
    })
  const until = (check, limit, value) => page.waitForFunction(check, value, { timeout: limit })
  let result = { pictures: [], moments: [], errors: [] }
  try {
    await page.goto(address)
    await until(() => Boolean(window.player), 10_000)
    await page.evaluate(() => (window.player.volume = 0.05))
    const settings = { requests: { timeoutMs: 3000 } }
    await page.evaluate(
      ([url, adjusted]) => window.player.open(url, adjusted),
      [space.url + kind.path, settings],
    )
    await page.click('#play')
    const end = Date.now() + 12_000
    while (Date.now() < end) {
      await sleep(200 + random(1500))
      actions.push([Date.now() - space.start, await act(page, random, kind)])
    }
    // The storm is over. The viewer wants to see the end.
    space.weather = (_, file) => (lost?.hits(file) ? lost.trouble : undefined)
    await page.evaluate(
      ([live, seconds]) => {
        const { player } = window
        player.playbackRate = 1
        void player.tracks.select('video', null)
        if (live) player.goLive()
        else void player.seek(seconds - 5)
        void player.play()
      },
      [Boolean(kind.live), SECONDS],
    )
    if (kind.live) {
      await until(() => window.player.playback.state === 'playing', 15_000)
      const from = await page.evaluate(() => window.player.playback.currentTime)
      await until((time) => window.player.playback.currentTime > time + 1.5, 10_000, from)
    } else await until(() => window.player.playback.state === 'ended', 25_000)
    result = await read()
    // Without the end of the film there may be no picture left.
    if (!kind.live && !lost?.last) {
      const last = await page.evaluate(() => window.shown())
      if (last < SECONDS / PICTURE - 3) problems.push(`it ended with picture ${last}`)
    }
    await page.evaluate(() => window.player.destroy())
    const left = await page.evaluate(() => document.querySelectorAll('#stage video').length)
    if (left) problems.push('a video stayed after the end')
  } catch (error) {
    result = await read().catch(() => result)
    const { state, currentTime } = result
    problems.push(`${error.message.split('\n')[0]} in ${state} at ${currentTime?.toFixed(2)} s`)
  } finally {
    await page.close()
  }
  const { problems: more, ...counts } = judge(ODD[name], kind, space, result)
  problems.push(...more)
  const log = space.log.map(
    ({ at, server, file, trouble = '' }) => `${at} ${server}/${file} ${trouble}`,
  )
  const without = lost?.trouble.name
  return { seed, path: kind.path, without, ...counts, problems, actions, log, ...result }
}

await build({
  root: 'lab/web/storm',
  logLevel: 'warn',
  publicDir: '../../../packages/xvp-web/public',
  build: { outDir: '../../../.lab/storm', emptyOutDir: true, target: 'es2023' },
})
const server = await preview({
  root: 'lab/web/storm',
  logLevel: 'warn',
  build: { outDir: '../../../.lab/storm' },
  preview: { host: '127.0.0.1', port: 0 },
})
const origin = await faultOrigin()
let failed = 0
try {
  mkdirSync(REPORT + '/storm', { recursive: true })
  for (const name of options.browser.split(',')) {
    if (!launch[name]) throw Error(`Unknown browser ${name}. Use ${Object.keys(launch)}`)
    const queue = []
    for (let seed = Number(options.seed); queue.length < Number(options.sessions); seed++)
      if (!options.only || KINDS[seed % KINDS.length].path === options.only) queue.push(seed)
    const outcomes = []
    let version = ''
    const worker = async () => {
      for (let seed = queue.shift(); seed !== undefined; seed = queue.shift()) {
        // One browser for each: Chrome can quit after many pages on a Mac.
        const browser = await launch[name]()
        version = browser.version()
        const all = await session(name, browser, server.resolvedUrls.local[0], origin, seed)
        await browser.close()
        const { actions, log, pictures, moments, errors, ...outcome } = all
        outcomes.push(outcome)
        const { path, without, checked, stalled, problems } = outcome
        const verdict = problems.length ? 'FAILED ' + problems.join('; ') : 'ok'
        console.log(
          `${name} ${seed} ${path}${without ? ` (${without})` : ''}: ` +
            `${checked} pictures, waited ${stalled} ms, ${verdict}`,
        )
        if (!problems.length) continue
        failed++
        const trace = { ...outcome, actions, log, errors, pictures, moments }
        writeFileSync(`${REPORT}/storm/${name}-${seed}.json`, JSON.stringify(trace))
      }
    }
    await Promise.all(Array.from({ length: Number(options.jobs) }, worker))
    outcomes.sort((a, b) => a.seed - b.seed)
    const sum = (key) => outcomes.reduce((total, outcome) => total + outcome[key], 0)
    const report = { browser: name, version, pictures: sum('checked'), sessions: outcomes }
    writeFileSync(`${REPORT}/storm-${name}.json`, JSON.stringify(report, null, 2) + '\n')
    console.log(`${name} ${version}: ${outcomes.length} sessions, ${sum('checked')} pictures`)
  }
} finally {
  origin.close()
  await new Promise((resolve) => server.httpServer.close(resolve))
}
if (failed) {
  console.error(`${failed} sessions failed. Their traces are in ${REPORT}/storm.`)
  process.exitCode = 1
}
