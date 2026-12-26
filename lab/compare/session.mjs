// Runs one player in one condition: a new browser, a link of its own, and a record of
// everything that was asked for and shown.
import { execFileSync } from 'node:child_process'
import { readFileSync, readdirSync } from 'node:fs'
import { createServer } from 'node:http'
import { gzipSync } from 'node:zlib'
import { faultOrigin } from '../../packages/xvp-web/tests/fault-origin.mjs'
import { chromium } from '../web/browsers.mjs'
import { watchLoad } from './machine.mjs'
import { LIMIT } from './measure.mjs'
import { Link, weather } from './trouble.mjs'

const STREAMS = {
  hls: { usual: 'ok/master.m3u8', backup: 'ok/mirrored.m3u8' },
  dash: { usual: 'ok/clip.mpd', backup: 'ok/mirrored.mpd' },
}
const read = (...names) =>
  names.map((name) => [name.split(' ')[0], readFileSync(name.split(' ')[1])])

/** The code of every player, as it is published. */
const vendor = 'apps/site/.cache/bench/'
export const code = new Map([
  ...read(
    `hls.js ${vendor}hls/hls.js`,
    `dash.js ${vendor}dash/dash.js`,
    `shaka.js ${vendor}shaka.js`,
    `video.js ${vendor}video.js`,
    'index.js dist-web/index.js',
  ),
  ...readdirSync('dist-web/assets')
    .sort()
    .map((file) => ['assets/' + file, readFileSync('dist-web/assets/' + file)]),
])
const packed = new Map([...code].map(([file, body]) => [file, gzipSync(body, { level: 9 })]))
const page = new Map([
  [
    '',
    '<!doctype html><meta charset="utf-8"><title>Player</title>' +
      '<div id="stage" style="width:1280px;height:720px"></div>' +
      '<script type="module" src="/page.js"></script>',
  ],
  ['page.js', readFileSync('lab/compare/page.js')],
  ['picture-number.mjs', readFileSync('packages/xvp-web/tests/picture-number.mjs')],
])
const type = (file) =>
  file.endsWith('wasm') ? 'application/wasm' : file.endsWith('js') ? 'text/javascript' : 'text/html'
const sleep = (seconds) => new Promise((resolve) => setTimeout(resolve, seconds * 1000))

const launch = (mark) =>
  chromium.launch({
    ...(process.env.XVP_CHROME
      ? { executablePath: process.env.XVP_CHROME }
      : { channel: 'chrome' }),
    args: ['--autoplay-policy=no-user-gesture-required', '--session=' + mark],
    timeout: 60_000,
  })

async function close(browser, mark) {
  await Promise.race([browser.close().catch(() => {}), sleep(10)])
  try {
    // A browser that did not close. Nothing else has this mark.
    execFileSync('pkill', ['-9', '-f', 'session=' + mark])
  } catch {
    // Nothing was left.
  }
}

/** The servers for the page, the code of the players and the streams. */
export async function openLab() {
  // The code that each session loads goes over its own link.
  const spaces = new Map()
  const server = createServer(async (req, res) => {
    const path = new URL(req.url, 'http://localhost').pathname.slice(1)
    if (page.has(path))
      return res.writeHead(200, { 'Content-Type': type(path) }).end(page.get(path))
    const [, key, file] = /^code\/([^/]+)\/(.+)$/.exec(path) ?? []
    const session = spaces.get(key)
    if (!session || !code.has(file)) return res.writeHead(404).end()
    session.files.add(file)
    const body = packed.get(file)
    await session.link.delay()
    res.writeHead(200, {
      'Content-Type': type(file),
      'Content-Encoding': 'gzip',
      'Content-Length': body.length,
    })
    await session.link.send(res, body)
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  const address = `http://127.0.0.1:${server.address().port}/`
  const origin = await faultOrigin()

  /** One session. `broke` says why it is not a result of the player. */
  async function run({ format, condition, round, player }, { seed, attempt }) {
    const key = [format, condition, round, player.replace(/\W/g, ''), attempt, process.pid].join(
      '-',
    )
    const trouble = weather(condition, seed, round)
    const link = new Link(trouble)
    const files = new Set()
    spaces.set(key, { link, files })
    const requests = []
    const space = origin.space(key)
    space.link = link
    // As in real manifests. dash.js ignores a second server with a relative address.
    space.hosts = true
    space.weather = (host, file) => {
      // The film and its trouble begin with the request for the manifest.
      if (!requests.length) link.restart()
      const wrong = trouble.meet(link.time, host, file)
      requests.push({ at: link.time, server: host, file, ...wrong, damage: wrong?.damage && true })
      return wrong
    }
    const browser = await launch(key)
    const pictures = []
    let [state, broke] = [{}, undefined]
    const at = new Date().toISOString()
    const load = watchLoad()
    const opened = performance.now()
    try {
      const tab = await browser.newPage({ viewport: { width: 1280, height: 720 } })
      tab.on('crash', () => (broke ??= 'The page crashed'))
      browser.on('disconnected', () => (broke ??= 'The browser stopped'))
      // Chrome does not measure connections to its own computer and would report a guess
      // of 1.7 Mbit/s for ever. Video.js and Shaka Player use that value.
      const network = await tab.context().newCDPSession(tab)
      await network.send('Network.overrideNetworkState', {
        offline: false,
        latency: trouble.delay,
        downloadThroughput: trouble.known,
        uploadThroughput: trouble.known,
      })
      await tab.goto(address)
      await tab.waitForFunction(() => Boolean(window.run))
      const manifest = space.url + STREAMS[format][condition === 'backup' ? 'backup' : 'usual']
      link.restart()
      const began = performance.now()
      await tab.evaluate(
        ([name, base, url, kind]) => void window.run(name, base, url, kind),
        [player, `${address}code/${key}/`, manifest, format],
      )
      while (!broke && state.ended === undefined && performance.now() - began < LIMIT) {
        const before = Date.now()
        await sleep(0.5)
        const look = await Promise.race([
          tab.evaluate((known) => window.look(known), pictures.length),
          sleep(20),
        ])
        if (Date.now() - before > 10_000) broke = 'The page or the computer stood still'
        if (!look) break
        pictures.push(...look.pictures)
        state = look
      }
    } catch (error) {
      broke ??= error.message.split('\n')[0]
    }
    const result = {
      ...state,
      pictures,
      requests: [...requests],
      answers: [...link.log],
      files: [...files],
      at,
      took: (performance.now() - opened) / 1000,
      busy: load(),
      broke,
    }
    await close(browser, key)
    spaces.delete(key)
    return result
  }

  /** The bytes of these files, as the page gets them and before compression. */
  const size = (files) => {
    const sum = (from) => files.reduce((bytes, file) => bytes + from.get(file).length, 0)
    return { code: sum(code), gzip: sum(packed) }
  }

  /** What the browser and the players say about their versions. */
  async function versions() {
    const key = 'versions-' + process.pid
    const link = new Link({ rate: () => 1e9, delay: 0 })
    spaces.set(key, { link, files: new Set() })
    const browser = await launch(key)
    try {
      const tab = await browser.newPage()
      await tab.goto(address)
      await tab.waitForFunction(() => Boolean(window.versions))
      const players = await tab.evaluate((base) => window.versions(base), `${address}code/${key}/`)
      return { browser: browser.version(), players }
    } finally {
      await close(browser, key)
      spaces.delete(key)
    }
  }

  return {
    run,
    size,
    versions,
    close() {
      origin.close()
      server.close()
      server.closeAllConnections()
    },
  }
}
