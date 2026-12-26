// Repeat the consumer's two-document and delayed file reader checks against
// a built SDK. Preserve both failed runs and transferred-frame warnings.
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { minuteMovie } from '../../packages/xvp-web/tests/minute-movie.mjs'
import { checkSync } from '../../packages/xvp-web/tests/test-sync.mjs'
import { chromium, firefox, webkit } from './browsers.mjs'
import { corpus } from '../shared/generate.mjs'
import { serve } from '../shared/server.mjs'

const {
  values: { browser, sdk, stress },
} = parseArgs({
  options: {
    browser: { type: 'string', default: 'chrome' },
    sdk: { type: 'string', default: 'dist-web' },
    stress: { type: 'boolean', default: false },
  },
})
const engine = new Map([
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(browser)
if (!engine) throw Error('Use chrome, firefox or webkit')
const file = join(corpus().dir, 'mp4-h264-aac.mp4')
const folder = mkdtempSync(join(tmpdir(), 'xvp-join-'))
const assets = ['index.js', ...readdirSync(join(sdk, 'assets')).map((name) => 'assets/' + name)]
const hash = (path) => createHash('sha256').update(readFileSync(path)).digest('hex')
const { base, server } = await serve(0, {
  mediaOnly: true,
  extraFiles: [
    ['/bench/stamped-raw.mp4', file],
    ['/bench/minute.mp4', minuteMovie(file, join(folder, 'minute.mp4'))],
    ...assets.map((name) => ['/bench/' + name, join(sdk, name)]),
  ],
  installed: (_, res) =>
    res.writeHead(200, { 'Content-Type': 'text/html' }).end(`<!doctype html>
    <meta charset="utf-8"><main style="width:480px;height:270px;position:relative"></main>
    <button id="play">Play</button>
    <script type="module">
    import {createPlayer} from '/bench/index.js'
    window.player = await createPlayer(document.querySelector('main'))
    document.querySelector('#play').onclick = () => window.player.play()
    </script>`),
})
let app
try {
  app = await engine.launch(browser === 'chrome' ? { channel: 'chrome' } : {})
  console.log(browser, app.version(), {
    stress,
    file: hash(file),
    sdk: hash(join(sdk, 'index.js')),
  })
  for (const delayed of [false, true]) {
    const page = await app.newPage()
    console.log('Delayed display', delayed)
    page.on('console', (message) => {
      if (/VideoFrame.*without.*clos/i.test(message.text())) {
        console.error('Unclosed VideoFrame')
        process.exitCode = 1
      }
    })
    page.on('pageerror', (error) => {
      console.error(error)
      process.exitCode = 1
    })
    try {
      await page.goto(base + '/installed')
      await page.waitForFunction(() => !!window.player, null, { timeout: 5000 })
      await checkSync(page, base + '/bench', delayed, stress)
      console.log('Start timings ms', JSON.stringify(await page.evaluate(() => window.coldTiming)))
    } catch (error) {
      console.error(error)
      process.exitCode = 1
    } finally {
      await page.close()
    }
  }
} finally {
  await app?.close()
  server.closeAllConnections()
  server.close()
  rmSync(folder, { recursive: true })
}
