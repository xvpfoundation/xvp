import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { chromium } from 'playwright'
import { instrument } from './probe.mjs'
import { serve } from '../shared/server.mjs'
import { observeTones } from './tone-counter.mjs'

// A 650 ms block straddles the third tone (2.50–2.66). The audio thread
// must honor the endpoint even when the page cannot handle the loop yet.
async function measure({ end, action }) {
  const player = document.querySelector('xvp-player')
  const loop = document.querySelector('#repeat-section')
  const boundary = document.querySelector('#repeat-end')
  const deadline = performance.now() + 8000
  async function until(predicate) {
    while (!predicate()) {
      if (performance.now() > deadline) throw Error('Playback did not reach the control')
      await new Promise(requestAnimationFrame)
    }
  }
  player.play()
  await until(() => player.currentTime >= 2)
  if (end) {
    boundary.valueAsNumber = end
    boundary.dispatchEvent(new Event('input'))
    loop.click()
    if (loop.ariaPressed !== 'true') throw Error('Loop was not enabled')
    if (action === 'clear') {
      await until(() => player.currentTime >= 2.1)
      loop.click()
      if (loop.ariaPressed !== 'false') throw Error('Loop was not cleared')
    }
  }
  await until(() => player.currentTime >= 2.18)
  if (player.currentTime >= 2.4) throw Error('Missed the injection window')
  if (action === 'seek') {
    // Seek between tones, so stale audio from the old timeline is observable.
    player.currentTime = 5.85
  }
  const start = performance.now()
  while (performance.now() - start < 650) {
    /* Deliberately keep the main thread busy. */
  }
  await until(() => {
    if (action === 'seek') return player.currentTime >= 5.95
    if (action === 'clear') return player.currentTime >= 3
    return player.currentTime > 0.05 && player.currentTime < 0.45
  })
  player.pause()
  return window.finishTones()
}

test('section boundaries and seeks cancel only the affected audio', async (t) => {
  const root = mkdtempSync(join(tmpdir(), 'xvp-section-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const dir = join(root, 'clip')
  execFileSync('sh', ['script/lab.sh', 'sync-clip', dir, '12'])
  const { base, server } = await serve()
  t.after(() => {
    server.close()
    server.closeAllConnections()
  })
  for (const [action, end, expected] of [
    ['loop', 2.4, 0],
    ['loop', 2.56, 60],
    ['loop', 2.7, 160],
    ['clear', 2.4, 160],
    ['seek', null, 0],
  ]) {
    await t.test(action + (end ? ' at ' + end : ''), async (trial) => {
      const browser = await chromium.launch({ channel: 'chrome' })
      trial.after(() => browser.close())
      const page = await browser.newPage()
      await page.addInitScript(instrument)
      await page.goto(base + '/player')
      await page.waitForFunction(
        () => document.querySelector('#state').textContent === 'paused',
        null,
        { timeout: 8000 },
      )
      await page.locator('#stats').click()
      await page.locator('#file').setInputFiles(join(dir, 'sync.mp4'))
      await page.locator('#name').filter({ hasText: 'sync.mp4' }).waitFor()
      await page.locator('#state').filter({ hasText: 'paused' }).waitFor()
      await observeTones(page)
      const { widths } = await page.evaluate(measure, { end, action })
      trial.diagnostic('Tone widths in ms ' + widths.map((value) => value.toFixed(2)).join(', '))
      assert.equal(widths.length, expected ? 3 : 2)
      for (const width of widths.slice(0, 2)) assert.ok(Math.abs(width - 160) <= 20)
      if (expected) assert.ok(Math.abs(widths[2] - expected) < 2)
    })
  }
})
