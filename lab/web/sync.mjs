// The browser only observes the outputs. Rust creates the reference signal
// and checks the timestamp series so a missing pulse cannot look like success.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { chromium, firefox, webkit } from './browsers.mjs'
import { instrument } from './probe.mjs'
import { observeTones } from './tone-counter.mjs'
import { serve } from '../shared/server.mjs'

const { values } = parseArgs({
  options: {
    seconds: { type: 'string', default: '60' },
    delay: { type: 'string', default: '0' },
    software: { type: 'boolean' },
    'stall-ms': { type: 'string', default: '0' },
    browser: { type: 'string', default: 'chromium' },
    capture: { type: 'string' },
  },
})
const seconds = Number(values.seconds)
const delay = Number(values.delay)
const stallMs = Number(values['stall-ms'])
const engine = new Map([
  ['chromium', chromium],
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(values.browser)
if (!engine) throw Error('Choose chromium, chrome, firefox or webkit')
if (!Number.isInteger(stallMs) || stallMs < 0 || stallMs > 1000)
  throw Error('Use 0–1000 ms for the renderer stall control')
if (!Number.isInteger(delay) || delay % 10 || Math.abs(delay) > 200)
  throw Error('Use an audio delay from -200 to 200 ms in 10 ms increments')

async function measure({ duration, pauseMs }) {
  const video = []
  const meter = window.meter
  const player = document.querySelector('xvp-player')
  const context = player.shadowRoot.querySelector('#screen canvas').getContext('2d')
  const state = document.querySelector('#state')
  let bright = false
  let stall
  const deadline = performance.now() + duration * 1100 + 10000
  player.play()
  while (state.textContent !== 'ended') {
    await new Promise(requestAnimationFrame)
    if (performance.now() > deadline || state.textContent === 'error')
      throw Error('Sync playback did not finish: ' + state.textContent)
    const now = meter.context.currentTime * 1000
    const flash = context.getImageData(160, 90, 1, 1).data[0] > 128
    if (flash && !bright) video.push(now)
    bright = flash
    if (pauseMs && !stall && player.currentTime >= 2.18) {
      // Opt-in negative control. Hold the renderer across the next marker.
      const position = player.currentTime
      const start = performance.now()
      const until = start + pauseMs
      while (performance.now() < until) {
        /* deliberate test load */
      }
      stall = { position, elapsedMs: performance.now() - start }
    }
  }
  if (pauseMs && !stall) throw Error('Stall control did not run')
  return { ...(await window.finishTones()), video, stall }
}

const root = mkdtempSync(join(tmpdir(), 'xvp-sync-'))
const dir = join(root, 'clip')
let browser, server
try {
  execFileSync('sh', ['script/lab.sh', 'sync-clip', dir, String(seconds)], { stdio: 'inherit' })
  const lab = await serve()
  server = lab.server
  browser = await engine.launch({
    channel: values.browser === 'chrome' ? 'chrome' : undefined,
    args: engine === chromium ? ['--mute-audio'] : [],
  })
  const page = await browser.newPage()
  await page.addInitScript(instrument)
  await page.goto(lab.base + '/player')
  // The stats toggle becomes visible before its click handler is installed.
  await page.waitForFunction(
    () => document.querySelector('#state').textContent === 'paused',
    null,
    {
      timeout: 8000,
    },
  )
  await page.locator('#stats').click()
  const paused = page.locator('#state').filter({ hasText: 'paused' })
  await paused.waitFor()
  if (values.software) await page.locator('#decode-mode').selectOption('software')
  await page.locator('#file').setInputFiles(join(dir, 'sync.mp4'))
  await page.locator('#name').filter({ hasText: 'sync.mp4' }).waitFor()
  await paused.waitFor()
  if (delay) {
    await page.locator('xvp-player').evaluate(({ player }, offset) => {
      player.sound.setDelay(offset / 1000)
    }, delay)
    await paused.waitFor()
  }
  const decoder = await page.locator('#decoder').textContent()
  console.log(
    values.browser,
    browser.version(),
    decoder,
    seconds,
    'seconds, audio delay',
    delay,
    'ms',
  )
  await observeTones(page)
  const markers = await page.evaluate(measure, {
    duration: seconds,
    pauseMs: stallMs,
  })
  const finalDecoder = await page.locator('#decoder').textContent()
  // Persist the raw inputs even when the scorer rejects a trace.
  if (values.capture) {
    const report = {
      build: lab.build,
      key: lab.key,
      sha256: createHash('sha256')
        .update(readFileSync(join(dir, 'sync.mp4')))
        .digest('hex'),
      browser: values.browser,
      version: browser.version(),
      decoder,
      finalDecoder,
      software: Boolean(values.software),
      seconds,
      delay,
      stallMs,
      markers,
    }
    writeFileSync(values.capture, JSON.stringify(report) + '\n', { flag: 'wx' })
  }
  if (values.software && (decoder !== 'FFmpeg · WASM' || finalDecoder !== decoder))
    throw Error('Forced software playback did not stay on the requested decoder')
  console.log('Audio clock discontinuities', markers.clockChanges)
  execFileSync('sh', ['script/lab.sh', 'sync-check', String(seconds), String(delay)], {
    input: JSON.stringify(markers),
    stdio: ['pipe', 'inherit', 'inherit'],
  })
} finally {
  await browser?.close()
  server?.close()
  server?.closeAllConnections()
  rmSync(root, { recursive: true, force: true })
}
