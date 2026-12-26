import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chromium } from 'playwright'
import { serve } from '../shared/server.mjs'
import { probe, instrument } from './probe.mjs'

for (const id of ['1080p60', 'uhd']) {
  test(
    id + ' cadence detects a repeated timestamp independently of the player counters',
    async (t) => {
      const { base, cases, server } = await serve()
      t.after(() => {
        server.close()
        server.closeAllConnections()
      })
      const browser = await chromium.launch({ channel: 'chrome' })
      t.after(() => browser.close())
      const page = await browser.newPage()
      await page.addInitScript(instrument)
      await page.goto(base + '/player')
      await page.locator('#stats').click()
      await page.locator('#state').filter({ hasText: 'paused' }).waitFor({ timeout: 8000 })
      await page.evaluate(() => {
        const { shadowRoot } = document.querySelector('xvp-player')
        const ctx = shadowRoot.querySelector('#screen canvas').getContext('2d')
        const draw = ctx.drawImage
        let count = 0
        // Corrupt only the timestamp seen by the lab after the second real draw.
        // The production clock, draw count and dropped frame count stay untouched.
        ctx.drawImage = function (source, ...args) {
          draw.call(this, source, ...args)
          if (source instanceof VideoFrame && ++count === 2)
            Object.defineProperty(source, 'timestamp', { value: 0 })
        }
      })
      const item = cases.find((x) => x.id === id)
      const result = await page.evaluate(probe, { ...item, cadence: true })
      assert.ok(result.idleCallbackHz > 0)
      assert.ok(result.playbackCallbackHz > 0)
      assert.equal(result.status, 'fail')
      assert.equal(result.reason, 'Expected frame 1, drew 0')
    },
  )
}
