// Run beside the Chromium soak. One plain element, no player, UI or media
// session handlers. Use the same launch arguments and silent audio meter.
import { chromium } from './browsers.mjs'
import { serve } from '../shared/server.mjs'
import { instrument } from './probe.mjs'
import { setTimeout as delay } from 'node:timers/promises'

const seconds = Number(process.argv[2] ?? 7200)
if (!Number.isInteger(seconds) || seconds < 5 || seconds > 86400)
  throw Error('Use 5–86400 seconds.')
const { base, server } = await serve(0, {
  mediaOnly: true,
  installed: (_, res) =>
    res
      .writeHead(200, { 'Content-Type': 'text/html' })
      .end(
        '<!doctype html><video width="480" height="270" loop src="/media/mp4-h264-aac.mp4"></video><button>Play</button>',
      ),
})
let browser
try {
  browser = await chromium.launch({ args: ['--mute-audio'] })
  console.log(browser.version(), base)
  const page = await browser.newPage()
  await page.addInitScript(instrument)
  await page.goto(base + '/installed')
  await page.evaluate(() => {
    const v = document.querySelector('video')
    window.events = []
    const record = (type) => {
      window.events.push({
        wallMs: Date.now(),
        type,
        visible: !document.hidden,
        time: v.currentTime,
      })
      if (window.events.length > 32) window.events.shift()
    }
    for (const name of ['pause', 'play', 'error', 'ended'])
      v.addEventListener(name, () => record(name))
    navigator.mediaDevices?.addEventListener('devicechange', () => record('devicechange'))
    document.addEventListener('visibilitychange', () => record('visibilitychange'))
    document.querySelector('button').onclick = () => {
      void v.play()
      const context = window.videoMeter(v).context
      context.addEventListener('sinkchange', () => record('sinkchange'))
      context.addEventListener('statechange', () => record('audio-' + context.state))
    }
  })
  await page.click('button')
  await page.waitForFunction(() => document.querySelector('video').currentTime > 0.3, null, {
    timeout: 5000,
  })
  const start = performance.now()
  let reportAt = 0
  do {
    const status = await page.evaluate(() => {
      const video = document.querySelector('video')
      return {
        wallMs: Date.now(),
        time: video.currentTime,
        paused: video.paused,
        ready: video.readyState,
        events: window.events,
      }
    })
    const elapsed = performance.now() - start
    if (status.paused || elapsed >= reportAt) {
      console.log(JSON.stringify({ elapsed, ...status }))
      reportAt += 30000
    }
    if (status.paused) {
      process.exitCode = 1
      break
    }
    await delay(500)
  } while (performance.now() - start < seconds * 1000)
} finally {
  await browser?.close()
  server.close()
  server.closeAllConnections()
}
